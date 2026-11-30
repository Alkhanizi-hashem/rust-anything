//! The seam between the driver (`minify.rs`, `cli.rs`) and the stages other modules port:
//! `parse::parse`, `output::OutputStream`, `scope`, `propmangle` and (not yet) `compress::Compressor`.
//!
//! Each function takes the dynamic JS values the driver works with (`options.parse`,
//! `options.format`, `options.mangle`...), checks them with `defaults(options, {...}, true)` exactly
//! as the original stage does, and converts them to the typed options of the Rust module.
//! `compress` is the one stage still missing: it checks its options and then reports
//! "not ported".
use crate::jsvalue::{Defs, JsValue, MapRef, Obj, Thrown, defaults};
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::output::{OutputOptions, OutputStream, SymbolDefName};
use crate::parse::ParseOptions;
use crate::propmangle::{Debug, PropOptions};
use crate::scope::{
    Cache, JsError, KeepName, MangleOptions, OMap, PropCache, ScopeOptions, base54, val_def,
};
use crate::val::Val;
use std::collections::HashSet;
use std::rc::Rc;

pub use crate::parse::JsParseError;

pub enum DepsError {
    /// A `SyntaxError` from the parser.
    Syntax(JsParseError),
    /// Any other exception.
    Thrown(Thrown),
    /// A stage that is not ported yet.
    NotPorted(String),
}

impl From<Thrown> for DepsError {
    fn from(t: Thrown) -> DepsError {
        DepsError::Thrown(t)
    }
}

// ---------------------------------------------------------------------------------------------
// the `defaults()` tables of the stages (read from the original: `lib/parse.js`, `lib/output.js`,
// `lib/compress/index.js`, `lib/propmangle.js`)

fn b(v: bool) -> JsValue {
    JsValue::Bool(v)
}
fn n(v: f64) -> JsValue {
    JsValue::Num(v)
}
fn s(v: &str) -> JsValue {
    JsValue::str(v)
}
const NULL: JsValue = JsValue::Null;
const UNDEF: JsValue = JsValue::Undef;

pub fn parse_defs() -> Defs {
    Rc::new(vec![
        ("bare_returns", b(false)),
        ("ecma", NULL),
        ("expression", b(false)),
        ("filename", NULL),
        ("html5_comments", b(true)),
        ("module", b(false)),
        ("shebang", b(true)),
        ("strict", b(false)),
        ("toplevel", NULL),
        ("experimental_typescript", b(false)),
    ])
}

pub fn format_defs() -> Defs {
    Rc::new(vec![
        ("ascii_only", b(false)),
        ("beautify", b(false)),
        ("braces", b(false)),
        ("comments", s("some")),
        ("ecma", n(5.0)),
        ("ie8", b(false)),
        ("indent_level", n(4.0)),
        ("indent_start", n(0.0)),
        ("inline_script", b(true)),
        ("keep_numbers", b(false)),
        ("keep_quoted_props", b(false)),
        ("max_line_len", b(false)),
        ("preamble", NULL),
        ("preserve_annotations", b(false)),
        ("quote_keys", b(false)),
        ("quote_style", n(0.0)),
        ("safari10", b(false)),
        ("semicolons", b(true)),
        ("shebang", b(true)),
        ("shorthand", UNDEF),
        ("source_map", NULL),
        ("webkit", b(false)),
        ("width", n(80.0)),
        ("wrap_iife", b(false)),
        ("wrap_func_args", b(false)),
        ("_destroy_ast", b(false)),
    ])
}

pub fn compress_defs() -> Defs {
    Rc::new(vec![
        ("arguments", b(false)),
        ("arrows", b(true)),
        ("booleans", b(true)),
        ("booleans_as_integers", b(false)),
        ("collapse_vars", b(true)),
        ("comparisons", b(true)),
        ("computed_props", b(true)),
        ("conditionals", b(true)),
        ("dead_code", b(true)),
        ("defaults", b(true)),
        ("directives", b(true)),
        ("drop_console", b(false)),
        ("drop_debugger", b(true)),
        ("ecma", n(5.0)),
        ("builtins_ecma", n(5.0)),
        ("builtins_pure", b(false)),
        ("evaluate", b(true)),
        ("expression", b(false)),
        ("global_defs", b(false)),
        ("hoist_funs", b(false)),
        ("hoist_props", b(true)),
        ("hoist_vars", b(false)),
        ("ie8", b(false)),
        ("if_return", b(true)),
        ("inline", b(true)),
        ("join_vars", b(true)),
        ("keep_classnames", b(false)),
        ("keep_fargs", b(true)),
        ("keep_fnames", b(false)),
        ("keep_infinity", b(false)),
        ("lhs_constants", b(true)),
        ("loops", b(true)),
        ("module", b(false)),
        ("negate_iife", b(true)),
        ("passes", n(1.0)),
        ("properties", b(true)),
        ("pure_getters", s("strict")),
        ("pure_funcs", NULL),
        ("pure_new", b(false)),
        ("reduce_funcs", b(true)),
        ("reduce_vars", b(true)),
        ("sequences", b(true)),
        ("side_effects", b(true)),
        ("switches", b(true)),
        ("top_retain", NULL),
        ("toplevel", b(false)),
        ("typeofs", b(true)),
        ("unsafe", b(false)),
        ("unsafe_arrows", b(false)),
        ("unsafe_comps", b(false)),
        ("unsafe_Function", b(false)),
        ("unsafe_math", b(false)),
        ("unsafe_symbols", b(false)),
        ("unsafe_methods", b(false)),
        ("unsafe_proto", b(false)),
        ("unsafe_regexp", b(false)),
        ("unsafe_undefined", b(false)),
        ("unused", b(true)),
        ("warnings", b(false)),
    ])
}

pub fn mangle_properties_defs() -> Defs {
    Rc::new(vec![
        ("builtins", b(false)),
        ("cache", NULL),
        ("debug", b(false)),
        ("keep_quoted", b(false)),
        ("nth_identifier", JsValue::Opaque(Rc::from("base54"))),
        ("only_cache", b(false)),
        ("regex", NULL),
        ("reserved", NULL),
        ("undeclared", b(false)),
        ("only_annotated", b(false)),
    ])
}

// ---------------------------------------------------------------------------------------------
// the stages

fn thrown_from(e: JsError) -> DepsError {
    match e {
        JsError::Error(m) => DepsError::Thrown(Thrown::error(m)),
        JsError::TypeError(m) => DepsError::Thrown(Thrown::type_error(m)),
        JsError::Parse {
            message,
            file,
            line,
            col,
            pos,
        } => DepsError::Syntax(JsParseError {
            message,
            filename: file.map(|f| f.to_string()),
            line,
            col,
            pos,
        }),
    }
}

fn prop(v: &JsValue, k: &str) -> JsValue {
    v.get_prop(k).unwrap_or(JsValue::Undef)
}

fn flag(v: &JsValue, k: &str) -> bool {
    prop(v, k).truthy()
}

/// `parse(text, options)`: `options` is the dynamic options object (`filename`, `toplevel`...).
pub fn parse_program(text: &str, options: &JsValue) -> Result<Node, DepsError> {
    let o = defaults(options, &parse_defs(), true)?;
    let ecma = prop(&o, "ecma");
    let opts = ParseOptions {
        bare_returns: flag(&o, "bare_returns"),
        ecma: match ecma {
            JsValue::Undef | JsValue::Null => None,
            ref v => Some(v.to_int32().max(0) as u32),
        },
        expression: flag(&o, "expression"),
        filename: match prop(&o, "filename") {
            JsValue::Undef | JsValue::Null => None,
            v => Some(v.to_js_string()),
        },
        html5_comments: flag(&o, "html5_comments"),
        module: flag(&o, "module"),
        shebang: flag(&o, "shebang"),
        strict: flag(&o, "strict"),
        toplevel: match prop(&o, "toplevel") {
            JsValue::Node(n) => Some(n),
            _ => None,
        },
    };
    crate::parse::parse(text, &opts).map_err(DepsError::Syntax)
}

/// `parse(text)` with the default options, for the wrappers of `wrap_commonjs` and `wrap_enclose`.
fn parse_default(text: &str) -> Result<Node, DepsError> {
    crate::parse::parse(text, &ParseOptions::default()).map_err(DepsError::Syntax)
}

/// The `TreeTransformer` of `wrap_commonjs` and `wrap_enclose`: every `"$ORIG"` directive of the
/// parsed wrapper (also one the caller put in an argument) becomes the statements of the program.
fn splice_orig(node: &Node, body: &[Val]) {
    for p in node.kind().props() {
        match node.get(*p) {
            Val::Node(child) => splice_orig(&child, body),
            Val::List(list) => {
                let items: Vec<Val> = list.borrow().clone();
                let mut out: Vec<Val> = Vec::with_capacity(items.len());
                for item in items {
                    match &item {
                        Val::Node(n) if is_orig_directive(n) => out.extend(body.iter().cloned()),
                        Val::Node(n) => {
                            splice_orig(n, body);
                            out.push(item.clone());
                        }
                        _ => out.push(item.clone()),
                    }
                }
                *list.borrow_mut() = out;
            }
            _ => {}
        }
    }
}

fn is_orig_directive(n: &Node) -> bool {
    n.is(Kind::Directive) && n.str(Prop::value).as_deref() == Some("$ORIG")
}

fn put_body_in_wrapper(wrapped: &Node, body: Vec<Val>) -> Result<Node, DepsError> {
    splice_orig(wrapped, &body);
    Ok(wrapped.clone())
}

fn body_vals(toplevel: &Node) -> Vec<Val> {
    toplevel
        .nodes(Prop::body)
        .into_iter()
        .map(Val::Node)
        .collect()
}

/// `toplevel.wrap_commonjs(name)`.
pub fn wrap_commonjs(toplevel: &Node, name: &JsValue) -> Result<Node, DepsError> {
    let name = name.try_to_js_string()?;
    let text = format!(
        "(function(exports){{'$ORIG';}})(typeof {name}=='undefined'?({name}={{}}):{name});"
    );
    let wrapped = parse_default(&text)?;
    put_body_in_wrapper(&wrapped, body_vals(toplevel))
}

/// `toplevel.wrap_enclose(args_values)`.
pub fn wrap_enclose(toplevel: &Node, args_values: &JsValue) -> Result<Node, DepsError> {
    let args = match args_values {
        JsValue::Str(s) => s.to_string(),
        _ => String::new(),
    };
    let (params, values) = match args.find(':') {
        Some(i) => (&args[..i], &args[i + 1..]),
        None => (&args[..], ""),
    };
    let text = format!("(function({params}){{\"$ORIG\"}})({values})");
    let wrapped = parse_default(&text)?;
    put_body_in_wrapper(&wrapped, body_vals(toplevel))
}

/// The strings of a JS array. Other elements are left out: a `Set` of names holds them, but no name
/// equals a number or `null`.
fn js_strings(v: &JsValue) -> Vec<Rc<str>> {
    match v {
        JsValue::Arr(a) => a
            .borrow()
            .iter()
            .filter_map(|x| x.as_str().map(Rc::from))
            .collect(),
        _ => Vec::new(),
    }
}

/// `reserve_quoted_keys(toplevel, reserved)`: `reserved` is the JS array, extended in place.
pub fn reserve_quoted_keys(toplevel: &Node, reserved: &JsValue) -> Result<(), DepsError> {
    let mut list = js_strings(reserved);
    let before = list.len();
    crate::propmangle::reserve_quoted_keys(toplevel, &mut list);
    if let JsValue::Arr(a) = reserved {
        for k in &list[before..] {
            a.borrow_mut().push(JsValue::str(k));
        }
    }
    Ok(())
}

/// `find_annotated_props(toplevel)`: a JS array of the names (a `Set` in the original).
pub fn find_annotated_props(toplevel: &Node) -> Result<JsValue, DepsError> {
    let set = crate::propmangle::find_annotated_props(toplevel);
    Ok(JsValue::arr(set.iter().map(|k| JsValue::str(k)).collect()))
}

/// A JS option value as the compressor's [`Val`]. A `nth_identifier` object (`base54`) and a name
/// `cache` are not data the compressor reads: they become `undefined`.
fn js_to_val(v: &JsValue) -> Val {
    match v {
        JsValue::Undef | JsValue::Opaque(_) | JsValue::Map(_) => Val::Undef,
        JsValue::Null => Val::Null,
        JsValue::Bool(b) => Val::Bool(*b),
        JsValue::Num(n) => Val::Num(*n),
        JsValue::Str(s) => Val::Str(s.clone()),
        // an array that a script gave properties (`-d` on `global_defs=[...]`) is read as the object
        // `for (key in array)` sees: the indexes, then those properties
        JsValue::Arr(a) if !a.extra_entries().is_empty() => {
            let mut m: OMap<Val> = OMap::new();
            for (i, x) in a.borrow().iter().enumerate() {
                m.set(i.to_string(), js_to_val(x));
            }
            for (k, x) in a.extra_entries() {
                m.set(k, js_to_val(&x));
            }
            crate::compress::obj_val(&Rc::new(std::cell::RefCell::new(m)))
        }
        JsValue::Arr(a) => Val::list(a.borrow().iter().map(js_to_val).collect()),
        JsValue::Obj(o) => {
            let mut m: OMap<Val> = OMap::new();
            for (k, x) in o.borrow().entries() {
                m.set(k, js_to_val(&x));
            }
            crate::compress::obj_val(&Rc::new(std::cell::RefCell::new(m)))
        }
        JsValue::Regex(r) => Val::Regex(Rc::new((Rc::from(r.0.as_str()), Rc::from(r.1.as_str())))),
        JsValue::Node(n) => Val::Node(n.clone()),
    }
}

/// An options object (`true`, `undefined` and `null` are `{}`) as the compressor's options.
fn js_to_options(v: &JsValue) -> Option<crate::compress::Options> {
    match v {
        JsValue::Obj(o) => {
            let mut m: crate::compress::Options = OMap::new();
            for (k, x) in o.borrow().entries() {
                m.set(k, js_to_val(&x));
            }
            Some(m)
        }
        _ => None,
    }
}

/// `new Compressor(options.compress, { mangle_options }).compress(toplevel)`.
pub fn compress(
    toplevel: &Node,
    options: &JsValue,
    mangle_options: &JsValue,
) -> Result<Node, DepsError> {
    // `new Compressor` checks the options and builds the table `Supported options:` prints
    compress_with(toplevel, options, mangle_options, false)
}

/// `new Compressor(options, { false_by_default, mangle_options }).compress(toplevel)`: what
/// `minify` and the test harness both do, the harness with `false_by_default`.
pub fn compress_with(
    toplevel: &Node,
    options: &JsValue,
    mangle_options: &JsValue,
    false_by_default: bool,
) -> Result<Node, DepsError> {
    install_definition_hook();
    let init = crate::compress::CompressorInit {
        false_by_default,
        mangle_options: if mangle_options.truthy() {
            Some(js_to_options(mangle_options).unwrap_or_default())
        } else {
            None
        },
    };
    let given = js_to_options(options);
    let mut compressor = crate::compress::Compressor::new(&given.unwrap_or_default(), init)
        .map_err(|e| compress_error(&e))?;
    compressor
        .compress(toplevel)
        .map_err(|e| compress_error(&e))
}

/// A scalar option default as the JS value `error.defs` holds.
fn val_to_js(v: &Val) -> JsValue {
    match v {
        Val::Null => JsValue::Null,
        Val::Bool(b) => JsValue::Bool(*b),
        Val::Num(n) => JsValue::Num(*n),
        Val::Str(s) => JsValue::str(s),
        _ => JsValue::Undef,
    }
}

fn compress_error(e: &crate::compress::CompressError) -> DepsError {
    match e {
        crate::compress::CompressError::Js(j) => thrown_from(j.clone()),
        crate::compress::CompressError::Defaults(d) => {
            // a `DefaultsError`: `defs` is the table `new Compressor` built, in the option order
            let defs: Vec<(&'static str, JsValue)> = compress_defs()
                .iter()
                .map(|(k, dflt)| {
                    let v = d.defs.iter().find(|(n, _)| **n == **k);
                    (*k, v.map_or_else(|| dflt.clone(), |(_, v)| val_to_js(v)))
                })
                .collect();
            let mut t = Thrown::new("DefaultsError", d.message.clone());
            t.defs = Some(Rc::new(defs));
            DepsError::Thrown(t)
        }
    }
}

/// The `SymbolDef` (or label) behind a symbol, for the printer.
fn definition_name(n: &Node) -> Option<SymbolDefName> {
    match n.get(Prop::thedef) {
        Val::Node(l) => Some(SymbolDefName {
            name: l.str(Prop::name).unwrap_or_else(|| Rc::from("")),
            mangled_name: l.x("mangled_name").as_str().map(Rc::from),
        }),
        v => val_def(&v).map(|d| {
            let d = d.borrow();
            SymbolDefName {
                name: d.name.clone(),
                mangled_name: d.mangled_name.clone(),
            }
        }),
    }
}

/// Registers the printer's reader of `SymbolDef.mangled_name` (idempotent); every printing path calls it.
pub fn install_definition_hook() {
    crate::output::set_definition_hook(Some(definition_name));
}

/// `toplevel.figure_out_scope(mangle_options)`.
pub fn figure_out_scope(toplevel: &Node, mangle_options: &JsValue) -> Result<(), DepsError> {
    let opts = ScopeOptions {
        ie8: flag(mangle_options, "ie8"),
        safari10: flag(mangle_options, "safari10"),
        module: flag(mangle_options, "module"),
    };
    toplevel
        .figure_out_scope(&opts, None, None)
        .map_err(thrown_from)
}

type KeptRegex = (Rc<(String, String)>, Rc<crate::jsregex::JsRegex>);

thread_local! {
    static KEEP_REGEXES: std::cell::RefCell<std::collections::HashMap<usize, KeptRegex>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn keep_name(v: &JsValue) -> Result<KeepName, Thrown> {
    Ok(match v {
        JsValue::Bool(true) => KeepName::True,
        JsValue::Regex(r) => {
            // one RegExp object serves every step of the run (`compute_char_frequency`, `mangle_names`, ...),
            // so a `g` or `y` one keeps its `lastIndex` from step to step; the map holds the `Rc`, so its
            // address is not reused
            let re = KEEP_REGEXES.with(|m| -> Result<Rc<crate::jsregex::JsRegex>, Thrown> {
                let mut m = m.borrow_mut();
                let key = Rc::as_ptr(r) as usize;
                if let Some((_, re)) = m.get(&key) {
                    return Ok(re.clone());
                }
                let re = Rc::new(crate::jsregex::JsRegex::new(&r.0, &r.1).map_err(Thrown::error)?);
                m.insert(key, (r.clone(), re.clone()));
                Ok(re)
            })?;
            KeepName::Regex(Rc::new(move |s: &str| re.test(s)))
        }
        // `keep_name(1, name)` is false, but `if (options.keep_fnames)` is true: the mangler still
        // collects the names it must avoid
        other if other.truthy() => KeepName::Regex(Rc::new(|_: &str| false)),
        _ => KeepName::False,
    })
}

/// The `cache` object (`{ props: Map }`) as the typed cache, plus the JS map it came from (to
/// write back what the mangler added).
type CacheLink = Option<(PropCache, MapRef)>;

fn cache_from_js(cache: &JsValue) -> CacheLink {
    if !cache.truthy() {
        return None;
    }
    match prop(cache, "props") {
        JsValue::Map(m) => {
            let mut o: OMap<Rc<str>> = OMap::new();
            for (k, v) in m.borrow().iter() {
                o.set(k.clone(), Rc::from(v.to_js_string().as_str()));
            }
            Some((Rc::new(std::cell::RefCell::new(o)), m))
        }
        _ => None,
    }
}

fn cache_sync(link: &CacheLink) {
    if let Some((typed, js)) = link {
        let old: Vec<(Rc<str>, JsValue)> = js.borrow().clone();
        let entries: Vec<(Rc<str>, JsValue)> = typed
            .borrow()
            .iter()
            .map(|(k, v)| {
                // a value the cache came with keeps its type (`2`, not `"2"`) unless the mangler changed it
                match old.iter().find(|(name, x)| {
                    name == k && (*x.to_js_string() == **v || (v.is_empty() && !x.truthy()))
                }) {
                    Some((_, x)) => (k.clone(), x.clone()),
                    None => (k.clone(), JsValue::str(v)),
                }
            })
            .collect();
        *js.borrow_mut() = entries;
    }
}

fn mangle_options(options: &JsValue) -> Result<(MangleOptions, CacheLink), DepsError> {
    let link = cache_from_js(&prop(options, "cache"));
    let cache = if prop(options, "cache").truthy() {
        Some(Cache {
            props: link.as_ref().map(|(c, _)| c.clone()),
        })
    } else {
        None
    };
    let o = MangleOptions {
        eval: flag(options, "eval"),
        nth_identifier: base54(),
        ie8: flag(options, "ie8"),
        keep_classnames: keep_name(&prop(options, "keep_classnames"))?,
        keep_fnames: keep_name(&prop(options, "keep_fnames"))?,
        module: flag(options, "module"),
        reserved: js_strings(&prop(options, "reserved")).into_iter().collect(),
        toplevel: flag(options, "toplevel"),
        safari10: flag(options, "safari10"),
        properties: flag(options, "properties"),
        cache,
    };
    Ok((o, link))
}

/// The `nth_identifier` a caller gave (JSON cannot carry the object with `get`, `reset`, `consider` and
/// `sort` that the option stands for): `None` for the default.
fn custom_nth_identifier(mangle_options_js: &JsValue) -> Option<JsValue> {
    match prop(mangle_options_js, "nth_identifier") {
        // (absent, when a harness passes its own table)
        JsValue::Opaque(_) | JsValue::Undef => None,
        other => Some(other),
    }
}

/// Whether any definition or label was given a mangled name that came from `nth_identifier.get(..)`
/// (a global whose name `cached` already holds is read from the cache instead).
fn any_name_mangled(toplevel: &Node, cached: &[Rc<str>]) -> bool {
    let found = std::cell::Cell::new(false);
    crate::utils::walk(toplevel, |node| {
        match node.get(Prop::thedef) {
            Val::Node(label) => {
                if label.x("mangled_name").as_str().is_some() {
                    found.set(true);
                }
            }
            v => {
                if val_def(&v).is_some_and(|d| {
                    let d = d.borrow();
                    d.mangled_name.is_some() && !(d.global && cached.contains(&d.name))
                }) {
                    found.set(true);
                }
            }
        }
        crate::utils::WalkAction::Continue
    });
    found.get()
}

/// `def.mangled_name = ""` (a falsy name from the cache) is no name at all.
fn clear_empty_mangled_names(toplevel: &Node) {
    crate::utils::walk(toplevel, |node| {
        if let Some(d) = val_def(&node.get(Prop::thedef)) {
            let mut d = d.borrow_mut();
            if d.mangled_name.as_deref() == Some("") {
                d.mangled_name = None;
            }
        }
        crate::utils::WalkAction::Continue
    });
}

fn has_private_names(toplevel: &Node) -> bool {
    crate::utils::walk(toplevel, |node| {
        if node.is(Kind::ClassPrivateProperty)
            || node.is(Kind::PrivateMethod)
            || node.is(Kind::PrivateGetter)
            || node.is(Kind::PrivateSetter)
            || node.is(Kind::PrivateIn)
            || node.is(Kind::DotHash)
        {
            crate::utils::WalkAction::Abort
        } else {
            crate::utils::WalkAction::Continue
        }
    })
}

/// `toplevel.compute_char_frequency(mangle_options)`.
pub fn compute_char_frequency(
    toplevel: &Node,
    mangle_options_js: &JsValue,
) -> Result<(), DepsError> {
    // `nth_identifier.reset` is read before anything else: `null` has no properties
    if let Some(JsValue::Null) = custom_nth_identifier(mangle_options_js) {
        return Err(Thrown::type_error("Cannot read properties of null (reading 'reset')").into());
    }
    let (opts, _) = mangle_options(mangle_options_js)?;
    // a value that has no `reset`, `consider` and `sort` (a string, a number, `true`: JSON carries no
    // functions) is an invariant mangler: "skip computing character frequency", and `base54` keeps
    // whatever order it had for the property mangler's own default
    if custom_nth_identifier(mangle_options_js).is_some() {
        return Ok(());
    }
    install_definition_hook();
    toplevel.compute_char_frequency(&opts, |hook| {
        // `this.print_to_string()` with `print` replaced: the nodes are logged as each print
        // ends, and the hook runs over them afterwards (it only adds to a frequency table).
        let Ok(mut out) = OutputStream::new(None) else {
            return String::new();
        };
        out.printed_log = Some(Vec::new());
        toplevel.print(&mut out, false);
        for n in out.printed_log.take().unwrap_or_default() {
            hook(&n);
        }
        out.get()
    });
    Ok(())
}

/// `toplevel.expand_names(mangle_options)` (`minify`'s `rename` step, dead there; the compress tests use it).
pub fn expand_names(toplevel: &Node, mangle_options_js: &JsValue) -> Result<(), DepsError> {
    let (opts, _) = mangle_options(mangle_options_js)?;
    toplevel.expand_names(&opts);
    Ok(())
}

/// `toplevel.mangle_names(mangle_options)`.
pub fn mangle_names(toplevel: &Node, mangle_options_js: &JsValue) -> Result<(), DepsError> {
    let (opts, link) = mangle_options(mangle_options_js)?;
    let cached: Vec<Rc<str>> = link
        .as_ref()
        .map(|(c, _)| c.borrow().iter().map(|(k, _)| k.clone()).collect())
        .unwrap_or_default();
    // a cached name that is falsy (`null`, `0`, ...) is the definition's `mangled_name`, and the printer
    // falls back to the plain name for it: it travels as "" and is taken off again below
    if let Some((typed, js)) = &link {
        for (k, v) in js.borrow().iter() {
            if !v.truthy() {
                typed.borrow_mut().set(k.clone(), Rc::from(""));
            }
        }
    }
    toplevel.mangle_names(&opts);
    clear_empty_mangled_names(toplevel);
    cache_sync(&link);
    // a value that is not an identifier generator has no `get`, and the first name asks for one
    if custom_nth_identifier(mangle_options_js).is_some() && any_name_mangled(toplevel, &cached) {
        return Err(Thrown::type_error("nth_identifier.get is not a function").into());
    }
    Ok(())
}

/// `mangle_private_properties(toplevel, mangle_options)`.
pub fn mangle_private_properties(
    toplevel: &Node,
    mangle_options_js: &JsValue,
) -> Result<Node, DepsError> {
    let (opts, link) = mangle_options(mangle_options_js)?;
    let r = crate::propmangle::mangle_private_properties(toplevel, &opts);
    cache_sync(&link);
    // every `#name` is given a name by `nth_identifier.get(..)`
    if custom_nth_identifier(mangle_options_js).is_some() && has_private_names(toplevel) {
        return Err(Thrown::type_error("nth_identifier.get is not a function").into());
    }
    Ok(r)
}

/// `mangle_properties(toplevel, options.mangle.properties, annotated_props)`.
pub fn mangle_properties(
    toplevel: &Node,
    options: &JsValue,
    annotated_props: &JsValue,
) -> Result<Node, DepsError> {
    let o = defaults(options, &mangle_properties_defs(), true)?;
    let link = cache_from_js(&prop(&o, "cache"));
    let regex = match prop(&o, "regex") {
        JsValue::Undef | JsValue::Null => None,
        v => {
            // `new RegExp(options.regex)`
            let (src, flags) = match &v {
                JsValue::Regex(r) => (r.0.clone(), r.1.clone()),
                other => (other.to_js_string(), String::new()),
            };
            // The engine's message is V8's whole text (`Invalid regular expression: /(/: ...`).
            let re = crate::jsregex::JsRegex::new(&src, &flags)
                .map_err(|m| DepsError::Thrown(Thrown::new("SyntaxError", m.to_string())))?;
            Some(Rc::new(move |s: &str| re.test(s)) as crate::propmangle::StrTest)
        }
    };
    let debug = match prop(&o, "debug") {
        JsValue::Bool(false) => Debug::False,
        JsValue::Bool(true) => Debug::True,
        v => Debug::Suffix(v.to_js_string()),
    };
    install_definition_hook();
    // a value that is not an identifier generator (`true`, a string): the first name that needs
    // `nth_identifier.get(..)` throws
    let poisoned = Rc::new(PoisonedNth::default());
    let opts = PropOptions {
        builtins: flag(&o, "builtins"),
        cache: link.as_ref().map(|(c, _)| c.clone()),
        debug,
        keep_quoted: flag(&o, "keep_quoted"),
        nth_identifier: match custom_nth_identifier(&o) {
            Some(_) => poisoned.clone(),
            None => base54(),
        },
        only_cache: flag(&o, "only_cache"),
        regex,
        // `if (!Array.isArray(reserved)) reserved = [reserved]`
        reserved: match prop(&o, "reserved") {
            JsValue::Str(one) => vec![one],
            other => js_strings(&other),
        },
        undeclared: flag(&o, "undeclared"),
        only_annotated: flag(&o, "only_annotated"),
        print_to_string: None,
    };
    let annotated: Option<HashSet<Rc<str>>> = match annotated_props {
        JsValue::Arr(_) => Some(js_strings(annotated_props).into_iter().collect()),
        _ => None,
    };
    let r =
        crate::propmangle::mangle_properties(toplevel, &opts, annotated).map_err(thrown_from)?;
    cache_sync(&link);
    if poisoned.asked.get() {
        return Err(Thrown::type_error("nth_identifier.get is not a function").into());
    }
    Ok(r)
}

/// An `nth_identifier` option that has no `get`: it hands out the default names so the walk can finish
/// and remembers that it was asked.
#[derive(Default)]
struct PoisonedNth {
    asked: std::cell::Cell<bool>,
}

impl crate::scope::NthIdentifier for PoisonedNth {
    fn get(&self, num: i64) -> String {
        self.asked.set(true);
        base54().get(num)
    }
}

/// What the JavaScript leaves to its garbage collector: see [`crate::scope::release_links`]. Run it on
/// a tree nobody will use again, after it is printed.
pub fn release_scopes(toplevel: &Node) {
    crate::scope::release_links(toplevel);
}

/// The `walk(toplevel, ...)` of `minify` that drops `variables`, `enclosed` and `parent_scope`.
pub fn destroy_scopes(toplevel: &Node) {
    crate::utils::walk(toplevel, |node| {
        if node.is(Kind::Scope) {
            node.set(Prop::variables, Val::Undef);
            node.set(Prop::enclosed, Val::Undef);
            node.set(Prop::parent_scope, Val::Undef);
        }
        if let Val::Node(bs) = node.get(Prop::block_scope) {
            bs.set(Prop::variables, Val::Undef);
            bs.set(Prop::enclosed, Val::Undef);
            bs.set(Prop::parent_scope, Val::Undef);
        }
        crate::utils::WalkAction::Continue
    });
}

fn json_of(v: &JsValue) -> serde_json::Value {
    use serde_json::Value;
    match v {
        JsValue::Undef | JsValue::Null => Value::Null,
        JsValue::Bool(b) => Value::Bool(*b),
        JsValue::Num(n) => serde_json::Number::from_f64(*n).map_or(Value::Null, Value::Number),
        JsValue::Str(s) => Value::String(s.to_string()),
        JsValue::Regex(r) => serde_json::json!({ "$regex": [r.0, r.1] }),
        _ => Value::Bool(true),
    }
}

/// A JS value as the JSON number the typed options take (`NaN` is `null`, which reads as 0).
fn number_json(v: &JsValue) -> serde_json::Value {
    serde_json::Number::from_f64(v.to_number())
        .map_or(serde_json::Value::Null, serde_json::Value::Number)
}

/// The merged `format` object as typed output options. The output stage reads some options as
/// numbers (`indent_level`, `width`, ...) and takes whatever JavaScript would coerce; `quote_style`
/// is compared with `===`, so any other value falls to the default; `source_map` and `spidermonkey`
/// have no effect on the text.
fn output_options(format: &JsValue) -> Result<OutputOptions, DepsError> {
    let mut m = serde_json::Map::new();
    for k in format.own_keys() {
        let v = prop(format, &k);
        let j = match &*k {
            "indent_level" | "indent_start" | "max_line_len" | "width" => number_json(&v),
            "quote_style" => match v {
                JsValue::Num(n) if n.fract() == 0.0 && (0.0..=3.0).contains(&n) => json_of(&v),
                _ => serde_json::json!(-1),
            },
            "source_map" | "spidermonkey" => continue,
            _ => json_of(&v),
        };
        m.insert(k.to_string(), j);
    }
    OutputOptions::from_json(&serde_json::Value::Object(m)).map_err(output_error)
}

/// An error of the output stage: a `RegExp` that does not construct is a `SyntaxError`.
fn output_error(e: String) -> DepsError {
    DepsError::Thrown(if e.starts_with("Invalid regular expression:") {
        Thrown::new("SyntaxError", e)
    } else {
        Thrown::error(e)
    })
}

/// `OutputStream(options)` (a bad `comments` `RegExp` throws there), then the toplevel's print, which
/// starts with `options.preamble.replace(...)`.
fn print_checked(
    node: &Node,
    opts: &OutputOptions,
    preamble: &JsValue,
) -> Result<String, DepsError> {
    install_definition_hook();
    let mut out = OutputStream::new(Some(opts)).map_err(output_error)?;
    if preamble.truthy() && !matches!(preamble, JsValue::Str(_)) {
        return Err(Thrown::type_error("preamble.replace is not a function").into());
    }
    node.print(&mut out, false);
    if let Some(e) = out.error() {
        return Err(DepsError::Thrown(Thrown::type_error(e)));
    }
    Ok(out.get())
}

/// `OutputStream(format_options)` + `toplevel.print(stream)` + `stream.get()`.
pub fn print_program(
    toplevel: &Node,
    options: &JsValue,
    sink: Option<std::rc::Rc<std::cell::RefCell<crate::sourcemap::SourceMap>>>,
) -> Result<String, DepsError> {
    let merged = defaults(options, &format_defs(), true)?;
    let mut opts = output_options(&merged)?;
    opts.sink = sink;
    print_checked(toplevel, &opts, &prop(&merged, "preamble"))
}

/// `parse(text, { expression: true })`, for `lib/cli.js`'s sub-options.
pub fn parse_expression(text: &str) -> Result<Node, DepsError> {
    let mut o = Obj::new();
    o.define("expression", JsValue::Bool(true));
    parse_program(text, &JsValue::obj(o))
}

/// `node.print_to_string({ quote_keys })` (`lib/cli.js` prints option names and values with it).
pub fn print_to_string(node: &Node, quote_keys: bool) -> Result<String, DepsError> {
    let mut o = Obj::new();
    if quote_keys {
        o.define("quote_keys", JsValue::Bool(true));
    }
    let merged = defaults(&JsValue::obj(o), &format_defs(), true)?;
    let opts = output_options(&merged)?;
    print_checked(node, &opts, &JsValue::Undef)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn print(src: &str) -> String {
        match parse_expression(src).and_then(|n| print_to_string(&n, true)) {
            Ok(s) => s,
            Err(DepsError::Syntax(e)) => format!("SYNTAX {}", e.message),
            Err(DepsError::NotPorted(m)) => format!("NOTPORTED {m}"),
            Err(DepsError::Thrown(t)) => format!("THROWN {t}"),
        }
    }

    #[test]
    fn prints_options_back() {
        assert_eq!(print("a = [b, c]"), "a=[b,c]");
        assert_eq!(print("(1+2)*3"), "(1+2)*3");
        assert_eq!(print("-1"), "-1");
        assert_eq!(print("a.b['c']"), "a.b[\"c\"]");
        assert_eq!(print("{a:1, 'b':x}"), "{\"a\":1,\"b\":x}");
        assert!(print("").starts_with("SYNTAX"));
    }
}
