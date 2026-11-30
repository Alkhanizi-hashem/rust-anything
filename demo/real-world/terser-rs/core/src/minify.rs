//! `lib/minify.js`: the options of `minify()`, merged exactly as Terser merges them, and the
//! phases it runs (parse, compress, mangle, mangle properties, print). The phases themselves are
//! other modules' (`deps.rs` is the seam); everything that is the driver's own is here.
//!
//! Source maps are produced (`sourcemap.rs`), with an input map (`sourceMap.content`) read when it
//! has a string `mappings`; a map in `sections`, or one whose sources, names or `sourcesContent`
//! are not strings, is refused after everything else has run (`source maps are not supported by
//! terser-rs`), as are the `spidermonkey` AST options.
use crate::deps::{self, DepsError, JsParseError};
use crate::fxhash::HashMap;
use crate::jsvalue::{
    Defs, JsValue, Obj, Thrown, defaults, dump, json_stringify, map_from_object, map_to_object,
};
use crate::kinds::Kind;
use crate::node::Node;
use crate::sourcemap::SourceMap;
use std::cell::RefCell;
use std::rc::Rc;

/// What a failed `minify` reports: a parse error (with its position, for the caret the CLI
/// prints), any other exception, or a stage that is not ported.
pub enum MinifyError {
    Syntax(JsParseError),
    Thrown(Thrown),
    NotPorted(String),
}

impl From<Thrown> for MinifyError {
    fn from(t: Thrown) -> MinifyError {
        MinifyError::Thrown(t)
    }
}

impl From<DepsError> for MinifyError {
    fn from(e: DepsError) -> MinifyError {
        match e {
            DepsError::Syntax(p) => MinifyError::Syntax(p),
            DepsError::Thrown(t) => MinifyError::Thrown(t),
            DepsError::NotPorted(m) => MinifyError::NotPorted(m),
        }
    }
}

impl MinifyError {
    /// The message of the exception.
    pub fn message(&self) -> String {
        match self {
            MinifyError::Syntax(p) => p.message.clone(),
            MinifyError::Thrown(t) => t.message.clone(),
            MinifyError::NotPorted(m) => m.clone(),
        }
    }
}

/// `{ code, map, ast, timings }` of `minify()`, or the error it threw.
#[derive(Default)]
pub struct MinifyResult {
    pub code: Option<String>,
    /// The map as JSON text. With `asObject`, Terser's `map` is the object itself: that is `map_object`.
    pub map: Option<String>,
    pub map_object: Option<JsValue>,
    /// `result.ast` with `format.spidermonkey`: the tree as ESTree.
    pub moz_ast: Option<JsValue>,
    pub ast: Option<Node>,
    /// `result.timings`, in order: phase and seconds.
    pub timings: Option<Vec<(&'static str, f64)>>,
    pub error: Option<MinifyError>,
    /// What `console.warn` printed on the way (`inline source map not found`).
    pub warnings: Vec<String>,
}

/// The input of `minify`: a map of file name to source text (JS key order), or a parsed tree.
pub enum Files {
    Sources(Rc<RefCell<Obj>>),
    Toplevel(Node),
}

macro_rules! options_struct {
    ($($field:ident => $name:expr),* $(,)?) => {
        /// The options of `minify()` after `defaults(options, {...}, true)`. Each value is a JS
        /// value because that is what the original works with (`compress: true`, `mangle: {...}`).
        #[derive(Clone)]
        pub struct Options {
            $(pub $field: JsValue,)*
            /// The key order of the merged object (the caller's keys first, then the missing defaults).
            pub key_order: Vec<Rc<str>>,
        }
        impl Options {
            fn get(&self, name: &str) -> JsValue {
                match name { $($name => self.$field.clone(),)* _ => JsValue::Undef }
            }
            fn set(&mut self, name: &str, v: JsValue) {
                match name { $($name => self.$field = v,)* _ => {} }
            }
            /// The options as the plain object the original holds at this point.
            pub fn to_object(&self) -> JsValue {
                let mut o = Obj::new();
                for k in &self.key_order {
                    o.define(k, self.get(k));
                }
                JsValue::obj(o)
            }
        }
    };
}

options_struct! {
    compress => "compress",
    ecma => "ecma",
    enclose => "enclose",
    ie8 => "ie8",
    keep_classnames => "keep_classnames",
    keep_fnames => "keep_fnames",
    mangle => "mangle",
    module => "module",
    name_cache => "nameCache",
    output => "output",
    format => "format",
    parse => "parse",
    rename => "rename",
    safari10 => "safari10",
    source_map => "sourceMap",
    spidermonkey => "spidermonkey",
    timings => "timings",
    toplevel => "toplevel",
    warnings => "warnings",
    wrap => "wrap",
}

fn b(v: bool) -> JsValue {
    JsValue::Bool(v)
}

fn minify_defs() -> Defs {
    Rc::new(vec![
        ("compress", JsValue::empty_obj()),
        ("ecma", JsValue::Undef),
        ("enclose", b(false)),
        ("ie8", b(false)),
        ("keep_classnames", JsValue::Undef),
        ("keep_fnames", b(false)),
        ("mangle", JsValue::empty_obj()),
        ("module", b(false)),
        ("nameCache", JsValue::Null),
        ("output", JsValue::Null),
        ("format", JsValue::Null),
        ("parse", JsValue::empty_obj()),
        ("rename", JsValue::Undef),
        ("safari10", b(false)),
        ("sourceMap", b(false)),
        ("spidermonkey", b(false)),
        ("timings", b(false)),
        ("toplevel", b(false)),
        ("warnings", b(false)),
        ("wrap", b(false)),
    ])
}

fn mangle_defs(name_cache: &JsValue) -> Result<Defs, Thrown> {
    // cache: options.nameCache && (options.nameCache.vars || {})
    let cache = if name_cache.truthy() {
        let vars = name_cache.get_prop("vars")?;
        if vars.truthy() {
            vars
        } else {
            JsValue::empty_obj()
        }
    } else {
        name_cache.clone()
    };
    Ok(Rc::new(vec![
        ("cache", cache),
        ("eval", b(false)),
        ("ie8", b(false)),
        ("keep_classnames", b(false)),
        ("keep_fnames", b(false)),
        ("module", b(false)),
        ("nth_identifier", JsValue::Opaque(Rc::from("base54"))),
        ("properties", b(false)),
        ("reserved", JsValue::arr(vec![])),
        ("safari10", b(false)),
        ("toplevel", b(false)),
    ]))
}

fn source_map_defs() -> Defs {
    Rc::new(vec![
        ("asObject", b(false)),
        ("content", JsValue::Null),
        ("filename", JsValue::Null),
        ("includeSources", b(false)),
        ("root", JsValue::Null),
        ("url", JsValue::Null),
    ])
}

impl Options {
    /// `defaults(options, {...}, true)`: the first thing `minify` does with its options.
    pub fn merge(options: &JsValue) -> Result<Options, Thrown> {
        let merged = defaults(options, &minify_defs(), true)?;
        Ok(Options::from_defaults(&merged))
    }

    fn from_defaults(merged: &JsValue) -> Options {
        let g = |k: &str| merged.get_prop(k).unwrap_or(JsValue::Undef);
        Options {
            key_order: merged.own_keys(),
            compress: g("compress"),
            ecma: g("ecma"),
            enclose: g("enclose"),
            ie8: g("ie8"),
            keep_classnames: g("keep_classnames"),
            keep_fnames: g("keep_fnames"),
            mangle: g("mangle"),
            module: g("module"),
            name_cache: g("nameCache"),
            output: g("output"),
            format: g("format"),
            parse: g("parse"),
            rename: g("rename"),
            safari10: g("safari10"),
            source_map: g("sourceMap"),
            spidermonkey: g("spidermonkey"),
            timings: g("timings"),
            toplevel: g("toplevel"),
            warnings: g("warnings"),
            wrap: g("wrap"),
        }
    }
}

/// `"name" in value`, with the TypeError JS throws for a primitive.
fn in_operator(name: &str, v: &JsValue) -> Result<bool, Thrown> {
    match v {
        JsValue::Obj(_)
        | JsValue::Arr(_)
        | JsValue::Map(_)
        | JsValue::Regex(_)
        | JsValue::Node(_)
        | JsValue::Opaque(_) => Ok(v.has_prop(name)),
        other => Err(Thrown::type_error(format!(
            "Cannot use 'in' operator to search for '{name}' in {}",
            other.to_js_string()
        ))),
    }
}

/// `a && b` where `b` is computed lazily.
fn and(a: &JsValue, b: impl FnOnce() -> Result<JsValue, Thrown>) -> Result<JsValue, Thrown> {
    if a.truthy() { b() } else { Ok(a.clone()) }
}

/// `a || b`.
fn or(a: JsValue, b: JsValue) -> JsValue {
    if a.truthy() { a } else { b }
}

fn set_shorthand(name: &str, options: &mut Options, keys: &[&str]) -> Result<(), Thrown> {
    let v = options.get(name);
    if v.truthy() {
        for key in keys {
            let mut target = options.get(key);
            if target.truthy() {
                if target.type_of() != "object" {
                    target = JsValue::empty_obj();
                    options.set(key, target.clone());
                }
                if !in_operator(name, &target)? {
                    target.set_prop(name, v.clone())?;
                }
            }
        }
    }
    Ok(())
}

fn init_cache(cache: &JsValue) -> Result<(), Thrown> {
    if !cache.truthy() {
        return Ok(());
    }
    if !in_operator("props", cache)? {
        cache.set_prop("props", JsValue::Map(Rc::new(RefCell::new(Vec::new()))))?;
    } else if !matches!(cache.get_prop("props")?, JsValue::Map(_)) {
        let converted = map_from_object(&cache.get_prop("props")?);
        cache.set_prop("props", converted)?;
    }
    Ok(())
}

fn cache_to_json(cache: &JsValue) -> Result<JsValue, Thrown> {
    let mut o = Obj::new();
    o.define("props", map_to_object(&cache.get_prop("props")?));
    Ok(JsValue::obj(o))
}

fn node_src(n: &Node) -> String {
    deps::print_to_string(n, true).unwrap_or_default()
}

/// What the debug log (`TERSER_DEBUG_DIR`) writes for a value, as `JSON.stringify` with the
/// replacer of `log_input` would.
/// What `JSON.stringify(node)` shows of an AST node (a `global_defs` value in the debug log): the own
/// properties in the order the class's constructor sets them, `undefined` ones left out, then `flags`.
fn node_json(n: &Node) -> JsValue {
    use crate::val::Val;
    fn value(v: &Val) -> JsValue {
        match v {
            Val::Undef => JsValue::Undef,
            Val::Null => JsValue::Null,
            Val::Bool(b) => JsValue::Bool(*b),
            Val::Num(x) => JsValue::Num(*x),
            Val::Str(s) => JsValue::Str(s.clone()),
            Val::Node(n) => node_json(n),
            Val::List(l) => JsValue::arr(l.borrow().iter().map(value).collect()),
            Val::Token(t) => {
                let mut o = Obj::new();
                // `TOK_FLAG_NLB` 1, `QUOTE_SINGLE` 2, `QUOTE_EXISTS` 4, `TEMPLATE_END` 8
                let quote = match &**t.quote.borrow() {
                    "'" => 6,
                    "\"" => 4,
                    _ => 0,
                };
                let flags =
                    u32::from(t.nlb.get()) + quote + if t.template_end.get() { 8 } else { 0 };
                o.define("flags", JsValue::Num(flags as f64));
                o.define("type", JsValue::str(&t.ty));
                o.define("value", value(&t.value));
                o.define("line", JsValue::Num(t.line as f64));
                o.define("col", JsValue::Num(t.col as f64));
                o.define("pos", JsValue::Num(t.pos as f64));
                for (name, c) in [
                    ("comments_before", &t.comments_before),
                    ("comments_after", &t.comments_after),
                ] {
                    let list = c.borrow();
                    o.define(
                        name,
                        JsValue::arr(
                            list.as_ref()
                                .map(|l| l.borrow().iter().map(value).collect())
                                .unwrap_or_default(),
                        ),
                    );
                }
                o.define(
                    "file",
                    t.file
                        .as_ref()
                        .map_or(JsValue::Null, |f| JsValue::Str(f.clone())),
                );
                JsValue::obj(o)
            }
            Val::Regex(r) => {
                let mut o = Obj::new();
                o.define("source", JsValue::Str(r.0.clone()));
                o.define("flags", JsValue::Str(r.1.clone()));
                JsValue::obj(o)
            }
            Val::Any(_) => JsValue::Undef,
        }
    }
    let mut o = Obj::new();
    for p in n.kind().ctor_props() {
        let v = value(&n.get(*p));
        if !v.is_undef() && !o.has(p.name()) {
            o.define(p.name(), v);
        }
    }
    if n.kind().ctor_sets_flags() {
        o.define("flags", JsValue::Num(n.flags() as f64));
    }
    JsValue::obj(o)
}

fn log_value(v: &JsValue, out: &mut String, indent: usize) {
    fn pad(out: &mut String, n: usize) {
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', n));
    }
    match v {
        JsValue::Regex(r) => {
            out.push_str(
                &json_stringify(&JsValue::str(&format!("[RegExp /{}/{}]", r.0, r.1)), 0)
                    .unwrap_or_default(),
            );
        }
        JsValue::Node(n) => {
            // `JSON.stringify` of an AST node: its own properties in the constructor's order, then `flags`
            log_value(&node_json(n), out, indent);
        }
        JsValue::Obj(o) => {
            let entries: Vec<_> = o
                .borrow()
                .entries()
                .into_iter()
                .filter(|(_, v)| !v.is_undef())
                .collect();
            if entries.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (i, (k, x)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                pad(out, indent + 4);
                out.push_str(&json_stringify(&JsValue::str(k), 0).unwrap_or_default());
                out.push_str(": ");
                log_value(x, out, indent + 4);
            }
            pad(out, indent);
            out.push('}');
        }
        JsValue::Arr(a) => {
            let a = a.borrow();
            if a.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                pad(out, indent + 4);
                if matches!(x, JsValue::Undef) {
                    out.push_str("null");
                } else {
                    log_value(x, out, indent + 4);
                }
            }
            pad(out, indent);
            out.push(']');
        }
        other => out.push_str(&json_stringify(other, 0).unwrap_or_else(|| "null".into())),
    }
}

/// `files_str(ast)`: `Object.keys(node).map(key => key + ": " + files_str(node[key])).join("\n\n")`, down
/// the whole tree (the debug log of `-p acorn` and `-p spidermonkey`, whose `files` are an AST). A
/// `null` is an object without keys: `Object.keys(null)` throws.
fn node_files_str(n: &Node) -> Result<String, Thrown> {
    use crate::val::Val;
    fn val(v: &Val) -> Result<String, Thrown> {
        let null_error = || Thrown::type_error("Cannot convert undefined or null to object");
        Ok(match v {
            Val::Undef => "undefined".into(),
            Val::Null => return Err(null_error()),
            Val::Bool(b) => b.to_string(),
            Val::Num(x) => crate::jsvalue::number_to_string(*x),
            Val::Str(s) => format!("```\n{s}\n```"),
            Val::Node(n) => node_files_str(n)?,
            Val::List(l) => {
                let items: Result<Vec<String>, Thrown> = l
                    .borrow()
                    .iter()
                    .enumerate()
                    .map(|(i, x)| Ok(format!("{i}: {}", val(x)?)))
                    .collect();
                items?.join("\n\n")
            }
            Val::Token(t) => {
                let comments = |c: &std::cell::RefCell<Option<crate::val::List>>| {
                    let list = c.borrow();
                    let items: Result<Vec<String>, Thrown> = list
                        .as_ref()
                        .map(|l| {
                            l.borrow()
                                .iter()
                                .enumerate()
                                .map(|(i, x)| Ok(format!("{i}: {}", val(x)?)))
                                .collect()
                        })
                        .unwrap_or_else(|| Ok(Vec::new()));
                    items.map(|v| v.join("\n\n"))
                };
                let quote = match &**t.quote.borrow() {
                    "'" => 6,
                    "\"" => 4,
                    _ => 0,
                };
                let flags =
                    u32::from(t.nlb.get()) + quote + if t.template_end.get() { 8 } else { 0 };
                [
                    format!("flags: {flags}"),
                    format!("type: {}", val(&Val::Str(t.ty.clone()))?),
                    format!("value: {}", val(&t.value)?),
                    format!("line: {}", t.line),
                    format!("col: {}", t.col),
                    format!("pos: {}", t.pos),
                    format!("comments_before: {}", comments(&t.comments_before)?),
                    format!("comments_after: {}", comments(&t.comments_after)?),
                    format!(
                        "file: {}",
                        t.file
                            .as_ref()
                            .map_or("undefined".to_string(), |f| format!("```\n{f}\n```"))
                    ),
                ]
                .join("\n\n")
            }
            // a RegExp object has no own enumerable keys
            Val::Regex(_) => String::new(),
            Val::Any(_) => "undefined".into(),
        })
    }
    let mut parts = Vec::new();
    for p in n.kind().ctor_props() {
        parts.push(format!("{}: {}", p.name(), val(&n.get(*p))?));
    }
    if n.kind().ctor_sets_flags() {
        parts.push(format!("flags: {}", n.flags()));
    }
    Ok(parts.join("\n\n"))
}

fn files_str(file: &JsValue) -> String {
    match file {
        JsValue::Obj(_) => file
            .own_keys()
            .iter()
            .map(|k| {
                format!(
                    "{k}: {}",
                    files_str(&file.get_prop(k).unwrap_or(JsValue::Undef))
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n"),
        JsValue::Str(s) => format!("```\n{s}\n```"),
        other => other.to_js_string(),
    }
}

/// `log_input(files, options, fs, debug_folder)`.
fn log_input(files: &Files, options: &JsValue, folder: &str) -> Result<(), Thrown> {
    match std::fs::create_dir(folder) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => {
            return Err(crate::cli::fs_error(&e, "mkdir", Some(folder)));
        }
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64 ^ (d.as_secs() << 7))
        .unwrap_or(0);
    let log_path = format!("{folder}/terser-debug-{}.log", nanos % 9999999);
    let mut options_str = String::new();
    let opts = if options.truthy() {
        options.clone()
    } else {
        JsValue::empty_obj()
    };
    log_value(&opts, &mut options_str, 0);
    let files_text = match files {
        Files::Sources(o) => files_str(&JsValue::Obj(o.clone())),
        Files::Toplevel(n) => node_files_str(n)?,
    };
    let text = format!("Options: \n{options_str}\n\nInput files:\n\n{files_text}\n");
    std::fs::write(&log_path, text)
        .map_err(|e| crate::cli::fs_error(&e, "open", Some(&log_path)))?;
    Ok(())
}

/// `read_source_map(code)`: the source map an input file carries as a `data:` URL at its end.
/// `/(?:^|[^.])\/\/# sourceMappingURL=data:application\/json(;[\w=-]*)?;base64,([+/0-9A-Za-z]*=*)\s*$/`
fn read_source_map(code: &str) -> Option<String> {
    const MARK: &str = "//# sourceMappingURL=data:application/json";
    let end = code
        .trim_end_matches(crate::jsvalue::is_js_whitespace)
        .len();
    let mut from = 0;
    while let Some(i) = code[from..end].find(MARK) {
        let at = from + i;
        from = at + 1;
        // `(?:^|[^.])`: the start of the text or any character but a dot
        if code[..at].ends_with('.') {
            continue;
        }
        let rest = &code[at + MARK.len()..end];
        // `(;[\w=-]*)?;base64,`: parameters never contain `;` or `,`
        let rest = match rest.strip_prefix(";base64,") {
            Some(r) => Some(r),
            None => rest.strip_prefix(';').and_then(|r| {
                let k =
                    r.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '=' | '-')))?;
                r[k..].strip_prefix(";base64,")
            }),
        };
        let Some(data) = rest else { continue };
        let body = data.trim_end_matches('=');
        if body
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/')
        {
            return Some(base64_text(body));
        }
    }
    None
}

/// `Buffer.from(b64, "base64").toString()`.
fn base64_text(b64: &str) -> String {
    let mut bytes = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in b64.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            _ => 63,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// What `new SourceMapConsumer(content)` throws before it reads a mapping: the checks of the
/// `@jridgewell` wrapper and `TraceMap`'s constructor. (A map with `sections`, and mappings that do
/// not decode, are not looked at.)
fn precheck_source_map(content: &JsValue) -> Result<(), Thrown> {
    if !content.truthy() {
        return Ok(());
    }
    let parsed = match content {
        JsValue::Str(s) => crate::jsvalue::json_parse(s)?,
        other => other.clone(),
    };
    if !matches!(
        parsed,
        JsValue::Obj(_) | JsValue::Arr(_) | JsValue::Regex(_)
    ) {
        return Err(Thrown::type_error(format!(
            "Cannot use 'in' operator to search for 'sections' in {}",
            parsed.to_js_string()
        )));
    }
    if parsed.has_prop("sections") {
        return Ok(());
    }
    let source_root = parsed.get_prop("sourceRoot")?;
    if source_root.truthy() && !matches!(source_root, JsValue::Str(_)) {
        return Err(Thrown::type_error("input.startsWith is not a function"));
    }
    match parsed.get_prop("sources")? {
        JsValue::Arr(_) => {}
        v @ (JsValue::Undef | JsValue::Null) => {
            return Err(Thrown::type_error(format!(
                "Cannot read properties of {} (reading 'map')",
                v.to_js_string()
            )));
        }
        _ => return Err(Thrown::type_error("sources.map is not a function")),
    }
    match parsed.get_prop("mappings")? {
        v @ (JsValue::Undef | JsValue::Null) => Err(Thrown::type_error(format!(
            "Cannot read properties of {} (reading 'length')",
            v.to_js_string()
        ))),
        _ => Ok(()),
    }
}

/// `Buffer.from(bytes).toString("base64")`.
fn base64_encode(bytes: &[u8]) -> String {
    const CHARS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(CHARS[(n >> 18) as usize & 63] as char);
        out.push(CHARS[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            CHARS[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            CHARS[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// A tree built by `from_mozilla_ast` as the value `options.parse.toplevel` holds.
fn node_value(v: &crate::val::Val) -> JsValue {
    match v {
        crate::val::Val::Node(n) => JsValue::Node(n.clone()),
        _ => JsValue::Null,
    }
}

fn refuse_source_map<T>() -> Result<T, MinifyError> {
    Err(MinifyError::NotPorted(
        "source maps are not supported by terser-rs".into(),
    ))
}

/// `new Compressor(options.compress)` on a truthy value that is not an object: `defaults()` reads a
/// string's or an array's indices as unknown option names (a `DefaultsError`, so they are handed on as
/// an object), and `ret[i] = defs[i]` on a number throws.
fn compress_options(v: &JsValue) -> Result<JsValue, MinifyError> {
    match v {
        // a number takes no properties: this always throws
        JsValue::Num(_) => v
            .set_prop("arguments", JsValue::Undef)
            .map(|()| v.clone())
            .map_err(MinifyError::from),
        JsValue::Str(_) | JsValue::Arr(_) => {
            let o = JsValue::empty_obj();
            for k in v.own_keys() {
                o.set_prop(&k, v.get_prop(&k)?)?;
            }
            Ok(o)
        }
        _ => Ok(v.clone()),
    }
}

/// `minify(files, options, fs)`. `has_fs` is whether the caller passed the `fs` module
/// (the CLI does, and then `TERSER_DEBUG_DIR` is honored).
pub fn minify(files: Files, options: &JsValue, has_fs: bool) -> MinifyResult {
    let mut result = MinifyResult::default();
    match minify_inner(files, options, has_fs, &mut result) {
        Ok(()) => {}
        Err(e) => result.error = Some(e),
    }
    result
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

fn minify_inner(
    files: Files,
    options_in: &JsValue,
    has_fs: bool,
    result: &mut MinifyResult,
) -> Result<(), MinifyError> {
    if has_fs && let Ok(dir) = std::env::var("TERSER_DEBUG_DIR") {
        log_input(&files, options_in, &dir)?;
    }

    let mut options = Options::merge(options_in)?;

    let mut timings = options.timings.truthy().then(|| vec![("start", now_ms())]);
    let mark = |timings: &mut Option<Vec<(&'static str, f64)>>, name: &'static str| {
        if let Some(t) = timings {
            t.push((name, now_ms()));
        }
    };
    if matches!(options.keep_classnames, JsValue::Undef) {
        options.keep_classnames = options.keep_fnames.clone();
    }
    if matches!(options.rename, JsValue::Undef) {
        options.rename = and(&options.compress, || Ok(options.mangle.clone()))?;
    }
    if options.output.truthy() && options.format.truthy() {
        return Err(Thrown::error(
            "Please only specify either output or format option, preferrably format.",
        )
        .into());
    }
    options.format = or(
        or(options.format.clone(), options.output.clone()),
        JsValue::empty_obj(),
    );
    set_shorthand("ecma", &mut options, &["parse", "compress", "format"])?;
    set_shorthand("ie8", &mut options, &["compress", "mangle", "format"])?;
    set_shorthand("keep_classnames", &mut options, &["compress", "mangle"])?;
    set_shorthand("keep_fnames", &mut options, &["compress", "mangle"])?;
    set_shorthand("module", &mut options, &["parse", "compress", "mangle"])?;
    set_shorthand("safari10", &mut options, &["mangle", "format"])?;
    set_shorthand("toplevel", &mut options, &["compress", "mangle"])?;
    set_shorthand("warnings", &mut options, &["compress"])?; // legacy

    let mut quoted_props: Option<JsValue> = None;
    if options.mangle.truthy() {
        let defs = mangle_defs(&options.name_cache)?;
        options.mangle = defaults(&options.mangle, &defs, true)?;
        let props = options.mangle.get_prop("properties")?;
        if props.truthy() {
            if props.type_of() != "object" {
                options
                    .mangle
                    .set_prop("properties", JsValue::empty_obj())?;
            }
            let props = options.mangle.get_prop("properties")?;
            if props.get_prop("keep_quoted")?.truthy() {
                let mut q = props.get_prop("reserved")?;
                if !q.is_array() {
                    q = JsValue::arr(vec![]);
                }
                props.set_prop("reserved", q.clone())?;
                quoted_props = Some(q);
            }
            if options.name_cache.truthy() && !in_operator("cache", &props)? {
                let nc_props = options.name_cache.get_prop("props")?;
                props.set_prop("cache", or(nc_props, JsValue::empty_obj()))?;
            }
        }
        init_cache(&options.mangle.get_prop("cache")?)?;
        init_cache(&options.mangle.get_prop("properties")?.get_prop("cache")?)?;
    }
    if options.source_map.truthy() {
        options.source_map = defaults(&options.source_map, &source_map_defs(), true)?;
    }
    crate::jsvalue::trace_line(format!(
        "merged => {}",
        dump(&options.to_object(), &node_src)
    ));

    crate::scope::forget_defs();
    crate::js_builtins::forget_match_properties();
    // -- Parse phase --
    mark(&mut timings, "parse");
    let mut toplevel: Node;
    let files_were_tree = matches!(files, Files::Toplevel(_));
    match &files {
        Files::Toplevel(t) => toplevel = t.clone(),
        Files::Sources(sources) => {
            // `files` is already an object here, so `files = [files]` only applies to spidermonkey;
            // the read still throws for a null `parse`, as the original's does.
            options.parse.get_prop("spidermonkey")?;
            options.parse = or(options.parse.clone(), JsValue::empty_obj());
            options.parse.set_prop("toplevel", JsValue::Null)?;
            let names = JsValue::Obj(sources.clone()).own_keys();
            let spidermonkey = options.parse.get_prop("spidermonkey")?.truthy();
            options.parse.delete_prop("spidermonkey");
            if spidermonkey {
                // `files = [files]` puts the whole object where `from_mozilla_ast` expects a tree
                let tree = crate::mozilla::from_mozilla_ast(&JsValue::Obj(sources.clone()))?;
                options.parse.set_prop("toplevel", node_value(&tree))?;
            }
            for name in names.iter().filter(|_| !spidermonkey) {
                options.parse.set_prop("filename", JsValue::str(name))?;
                let text = sources.borrow().at(name);
                let text = text
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| text.to_js_string());
                let tl = deps::parse_program(&text, &options.parse)?;
                options.parse.set_prop("toplevel", JsValue::Node(tl))?;
                if options.source_map.truthy()
                    && options
                        .source_map
                        .get_prop("content")?
                        .loose_eq_str("inline")
                {
                    if names.len() > 1 {
                        return Err(Thrown::error(
                            "inline source map only works with singular input",
                        )
                        .into());
                    }
                    let map = read_source_map(&text);
                    if map.is_none() {
                        result.warnings.push("inline source map not found".into());
                    }
                    options.source_map.set_prop(
                        "content",
                        map.as_deref().map_or(JsValue::Null, JsValue::str),
                    )?;
                }
            }
            match options.parse.get_prop("toplevel")? {
                JsValue::Node(n) => toplevel = n,
                _ => return Err(Thrown::error("no source file given").into()),
            }
        }
    }
    if let Some(q) = &quoted_props {
        let strict = options
            .mangle
            .get_prop("properties")?
            .get_prop("keep_quoted")?;
        if !matches!(&strict, JsValue::Str(s) if &**s == "strict") {
            deps::reserve_quoted_keys(&toplevel, q)?;
        }
    }
    let mut annotated_props = JsValue::Undef;
    if options.mangle.truthy() && options.mangle.get_prop("properties")?.truthy() {
        annotated_props = deps::find_annotated_props(&toplevel)?;
    }
    // `parse.expression` leaves an expression where the stages below call methods of a toplevel
    let not_toplevel = |what: &str| -> Result<(), MinifyError> {
        Err(Thrown::type_error(format!("toplevel.{what} is not a function")).into())
    };
    if options.wrap.truthy() {
        if !toplevel.is(Kind::Toplevel) {
            return not_toplevel("wrap_commonjs");
        }
        toplevel = deps::wrap_commonjs(&toplevel, &options.wrap)?;
    }
    if options.enclose.truthy() {
        if !toplevel.is(Kind::Toplevel) {
            return not_toplevel("wrap_enclose");
        }
        toplevel = deps::wrap_enclose(&toplevel, &options.enclose)?;
    }
    mark(&mut timings, "rename");
    // `if (0 && options.rename)`: dead in Terser (the expand_names bug of UglifyJS2#2794).

    // -- Compress phase --
    mark(&mut timings, "compress");
    if options.compress.truthy() {
        if !toplevel.is(Kind::Toplevel) {
            return not_toplevel("resolve_defines");
        }
        let compress = compress_options(&options.compress)?;
        toplevel = deps::compress(&toplevel, &compress, &options.mangle)?;
    }

    // -- Mangle phase --
    mark(&mut timings, "scope");
    if options.mangle.truthy() {
        if !toplevel.is(Kind::Toplevel) {
            return not_toplevel("figure_out_scope");
        }
        deps::figure_out_scope(&toplevel, &options.mangle)?;
    }
    mark(&mut timings, "mangle");
    if options.mangle.truthy() {
        deps::compute_char_frequency(&toplevel, &options.mangle)?;
        deps::mangle_names(&toplevel, &options.mangle)?;
        toplevel = deps::mangle_private_properties(&toplevel, &options.mangle)?;
    }
    mark(&mut timings, "properties");
    if options.mangle.truthy() {
        let props = options.mangle.get_prop("properties")?;
        if props.truthy() {
            toplevel = deps::mangle_properties(&toplevel, &props, &annotated_props)?;
        }
    }

    // Format phase
    mark(&mut timings, "format");
    let format = options.format.clone();
    if format.get_prop("ast")?.truthy() {
        result.ast = Some(toplevel.clone());
    }
    if format.get_prop("spidermonkey")?.truthy() {
        result.ast = None;
        result.moz_ast = Some(crate::mozilla::to_mozilla_ast(&toplevel)?);
    }
    let mut format_source_map = false;
    let mut release_after_print = false;
    let mut sink: Option<Rc<RefCell<SourceMap>>> = None;
    let mut refuse_at_end = false;
    let has_code = matches!(&format, JsValue::Obj(o) if o.borrow().has("code"));
    if !has_code || format.get_prop("code")?.truthy() {
        // `format_options = {...options.format}`: a shallow copy, of whatever `format` is
        let copy = Obj::new().into_ref();
        match &format {
            JsValue::Obj(o) => *copy.borrow_mut() = o.borrow().clone(),
            JsValue::Str(_) | JsValue::Arr(_) => {
                for k in format.own_keys() {
                    copy.borrow_mut().set(&k, format.get_prop(&k)?);
                }
            }
            _ => {}
        }
        let format_options = JsValue::Obj(copy);
        if !format_options.get_prop("ast")?.truthy() {
            // Destroy stuff to save RAM. (unless the deprecated `ast` option is on)
            format_options.set_prop("_destroy_ast", JsValue::Bool(true))?;
            deps::destroy_scopes(&toplevel);
            release_after_print = true;
        }
        if options.source_map.truthy() {
            if options.source_map.get_prop("includeSources")?.truthy() && files_were_tree {
                return Err(Thrown::error("original source content unavailable").into());
            }
            // `new SourceMapConsumer(content)` runs before anything is printed
            let content = options.source_map.get_prop("content")?;
            precheck_source_map(&content)?;
            let mut orig = None;
            if content.truthy() {
                let parsed = match &content {
                    JsValue::Str(s) => crate::jsvalue::json_parse(s)?,
                    other => other.clone(),
                };
                // a map in sections, or one this port does not read: everything else runs, and then
                // `minify` refuses
                if parsed.has_prop("sections") {
                    refuse_at_end = true;
                } else {
                    match crate::sourcemap::Consumer::new(&parsed) {
                        Ok(c) => orig = Some(c),
                        Err(_) => refuse_at_end = true,
                    }
                }
            }
            if !refuse_at_end {
                let file = options.source_map.get_prop("filename")?;
                let root = options.source_map.get_prop("root")?;
                let include = options.source_map.get_prop("includeSources")?.truthy();
                let mut contents = HashMap::default();
                if include && let Files::Sources(sources) = &files {
                    for name in JsValue::Obj(sources.clone()).own_keys() {
                        let text = sources.borrow().at(&name);
                        contents.insert(
                            name.to_string(),
                            text.as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| text.to_js_string()),
                        );
                    }
                }
                let mut map = SourceMap::new(file, root, contents);
                if let Some(orig) = orig {
                    map = map.with_orig(orig, include);
                }
                sink = Some(Rc::new(RefCell::new(map)));
            }
        }
        // with `sourceMap` on, the printer's own map replaces the caller's `format.source_map`
        if sink.is_some() {
            format_options.delete_prop("source_map");
        }
        format_source_map =
            sink.is_none() && !refuse_at_end && format_options.get_prop("source_map")?.truthy();
        format_options.delete_prop("ast");
        format_options.delete_prop("code");
        format_options.delete_prop("spidermonkey");
        let mut code = deps::print_program(&toplevel, &format_options, sink.clone())?;
        if let Some(sink) = &sink {
            if let Some(message) = sink.borrow().error.clone() {
                return Err(Thrown::error(message).into());
            }
            let map = sink.borrow().get_encoded();
            let text = crate::jsvalue::json_stringify(&map, 0).unwrap_or_default();
            let url = options.source_map.get_prop("url")?;
            if url.loose_eq_str("inline") {
                code.push_str("\n//# sourceMappingURL=data:application/json;charset=utf-8;base64,");
                code.push_str(&base64_encode(text.as_bytes()));
            } else if url.truthy() {
                code.push_str("\n//# sourceMappingURL=");
                code.push_str(&url.to_js_string());
            }
            if options.source_map.get_prop("asObject")?.truthy() {
                result.map_object = Some(map);
            }
            result.map = Some(text);
        }
        result.code = Some(code);
        if release_after_print && crate::scope::release_enabled() {
            // nothing reads the scope graph once the code is printed: cut its cycles
            deps::release_scopes(&toplevel);
            crate::scope::release_all_defs();
        } else {
            crate::scope::forget_defs();
        }
    }
    if options.name_cache.truthy() && options.mangle.truthy() {
        let cache = options.mangle.get_prop("cache")?;
        if cache.truthy() {
            options
                .name_cache
                .set_prop("vars", cache_to_json(&cache)?)?;
        }
        let props = options.mangle.get_prop("properties")?;
        if props.truthy() {
            let pc = props.get_prop("cache")?;
            if pc.truthy() {
                options.name_cache.set_prop("props", cache_to_json(&pc)?)?;
            }
        }
    }
    if format_source_map {
        // `format_options.source_map.destroy()`: what a script can put there is not a source map
        return Err(
            Thrown::type_error("format_options.source_map.destroy is not a function").into(),
        );
    }
    if refuse_at_end {
        return refuse_source_map();
    }
    if let Some(mut t) = timings {
        t.push(("end", now_ms()));
        let at = |name: &str| t.iter().find(|(n, _)| *n == name).map_or(0.0, |(_, v)| *v);
        result.timings = Some(vec![
            ("parse", 1e-3 * (at("rename") - at("parse"))),
            ("rename", 1e-3 * (at("compress") - at("rename"))),
            ("compress", 1e-3 * (at("scope") - at("compress"))),
            ("scope", 1e-3 * (at("mangle") - at("scope"))),
            ("mangle", 1e-3 * (at("properties") - at("mangle"))),
            ("properties", 1e-3 * (at("format") - at("properties"))),
            ("format", 1e-3 * (at("end") - at("format"))),
            ("total", 1e-3 * (at("end") - at("start"))),
        ]);
    }
    Ok(())
}
