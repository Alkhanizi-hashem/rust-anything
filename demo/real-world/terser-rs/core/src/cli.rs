//! `lib/cli.js` (`run_cli`) and the wrapper of `bin/terser`: the options of the command line,
//! how they become the object `minify()` gets, reading input, and writing results, with the
//! original's exit codes and stderr text.
//!
//! Stack traces are the one thing not reproduced: where Node prints `ERROR: msg` followed by
//! `    at ...` frames of its own bundle, this prints the first line only.
use crate::commander::{Abort, CResult, Coerce, Command, Io};
use crate::deps::{self, DepsError};
use crate::js;
use crate::jsvalue::{
    JsValue, Obj, Thrown, dump, format_object, is_js_whitespace, json_parse, json_stringify,
};
use crate::kinds::{Kind, Prop};
use crate::minify::{self, Files, MinifyError};
use crate::node::Node;
use crate::val::Val;
use std::rc::Rc;

pub const NAME: &str = "terser";
pub const VERSION: &str = "5.51.4";

const AST_HELP: &str = include_str!("ast_help.txt");

// ---------------------------------------------------------------------------------------------
// Node's `fs` errors and POSIX `path`

fn errno_info(raw: i32) -> Option<(&'static str, i32, &'static str)> {
    Some(match raw {
        1 => ("EPERM", -1, "operation not permitted"),
        2 => ("ENOENT", -2, "no such file or directory"),
        13 => ("EACCES", -13, "permission denied"),
        17 => ("EEXIST", -17, "file already exists"),
        20 => ("ENOTDIR", -20, "not a directory"),
        21 => ("EISDIR", -21, "illegal operation on a directory"),
        22 => ("EINVAL", -22, "invalid argument"),
        24 => ("EMFILE", -24, "too many open files"),
        28 => ("ENOSPC", -28, "no space left on device"),
        30 => ("EROFS", -30, "read-only file system"),
        36 => ("ENAMETOOLONG", -36, "name too long"),
        40 => ("ELOOP", -40, "too many symbolic links encountered"),
        _ => return None,
    })
}

/// The `Error` Node's `fs` throws for a failed `syscall` on `path` (`path` empty: none).
pub fn fs_error(e: &std::io::Error, syscall: &str, path: Option<&str>) -> Thrown {
    let raw = e.raw_os_error().unwrap_or(match e.kind() {
        std::io::ErrorKind::NotFound => 2,
        std::io::ErrorKind::PermissionDenied => 13,
        std::io::ErrorKind::AlreadyExists => 17,
        _ => 0,
    });
    let (code, errno, desc) = errno_info(raw).unwrap_or(("EIO", -5, "i/o error"));
    let mut message = format!("{code}: {desc}, {syscall}");
    if let Some(path) = path {
        message.push_str(&format!(" '{path}'"));
    }
    let mut t = Thrown::error(message);
    t.props.push(("errno".into(), JsValue::Num(errno as f64)));
    t.props.push(("code".into(), JsValue::str(code)));
    t.props.push(("syscall".into(), JsValue::str(syscall)));
    if let Some(path) = path {
        t.props.push(("path".into(), JsValue::str(path)));
    }
    t
}

/// Node's `TypeError [ERR_INVALID_ARG_TYPE]`.
fn invalid_arg_type(message: String) -> Thrown {
    let mut t = Thrown::new("TypeError", message);
    t.props
        .push(("code".into(), JsValue::str("ERR_INVALID_ARG_TYPE")));
    t
}

/// `err.code` of a failed read.
fn read_error(e: &std::io::Error, path: &str) -> (Thrown, &'static str) {
    if e.raw_os_error() == Some(21) {
        // open succeeds on a directory, the read fails
        let t = fs_error(e, "read", None);
        return (t, "EISDIR");
    }
    let t = fs_error(e, "open", Some(path));
    let code = match e.raw_os_error() {
        Some(2) => "ENOENT",
        Some(36) => "ENAMETOOLONG",
        _ => "",
    };
    (t, code)
}

mod path {
    /// `path.normalize` (POSIX).
    pub fn normalize(p: &str) -> String {
        if p.is_empty() {
            return ".".into();
        }
        let absolute = p.starts_with('/');
        let trailing = p.ends_with('/');
        let mut out: Vec<&str> = Vec::new();
        for seg in p.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    if out.last().is_some_and(|l| *l != "..") {
                        out.pop();
                    } else if !absolute {
                        out.push("..");
                    }
                }
                s => out.push(s),
            }
        }
        let mut r = out.join("/");
        if r.is_empty() && !absolute {
            r = ".".into();
        }
        if !r.is_empty() && r != "." && trailing {
            r.push('/');
        } else if r == "." && trailing {
            r = "./".into();
        }
        if absolute { format!("/{r}") } else { r }
    }

    /// `path.dirname`.
    pub fn dirname(p: &str) -> String {
        if p.is_empty() {
            return ".".into();
        }
        let b = p.as_bytes();
        let has_root = b[0] == b'/';
        let mut end: isize = -1;
        let mut matched_slash = true;
        let mut i = b.len() as isize - 1;
        while i >= 1 {
            if b[i as usize] == b'/' {
                if !matched_slash {
                    end = i;
                    break;
                }
            } else {
                matched_slash = false;
            }
            i -= 1;
        }
        if end == -1 {
            return if has_root { "/".into() } else { ".".into() };
        }
        if has_root && end == 1 {
            return "//".into();
        }
        p[..end as usize].to_string()
    }

    /// `path.basename`.
    pub fn basename(p: &str) -> String {
        let t = p.trim_end_matches('/');
        t.rsplit('/').next().unwrap_or("").to_string()
    }

    /// `path.join(a, b)`.
    pub fn join(a: &str, b: &str) -> String {
        normalize(&format!("{a}/{b}"))
    }

    fn resolve(p: &str) -> String {
        let cwd = std::env::current_dir()
            .map(|c| c.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "/".into());
        let full = if p.starts_with('/') {
            p.to_string()
        } else {
            format!("{cwd}/{p}")
        };
        let n = normalize(&full);
        if n.len() > 1 {
            n.trim_end_matches('/').to_string()
        } else {
            n
        }
    }

    /// `path.relative(from, to)`.
    pub fn relative(from: &str, to: &str) -> String {
        let (f, t) = (resolve(from), resolve(to));
        if f == t {
            return String::new();
        }
        let fs: Vec<&str> = f.split('/').filter(|s| !s.is_empty()).collect();
        let ts: Vec<&str> = t.split('/').filter(|s| !s.is_empty()).collect();
        let common = fs.iter().zip(&ts).take_while(|(a, b)| a == b).count();
        let mut parts: Vec<&str> = vec![".."; fs.len() - common];
        parts.extend(&ts[common..]);
        parts.join("/")
    }
}

/// `console.error(error)` for an exception nothing caught: the first line of its stack, and the
/// extra properties `util.inspect` shows after it.
fn console_error_text(t: &Thrown) -> String {
    let mut s = format!("{}: {}", t.name, t.message);
    if !t.props.is_empty() {
        s.push_str(" {\n");
        let lines: Vec<String> = t
            .props
            .iter()
            .map(|(k, v)| {
                let shown = match v {
                    JsValue::Str(x) => {
                        if x.contains('\'') && !x.contains('"') {
                            format!("\"{x}\"")
                        } else {
                            format!("'{x}'")
                        }
                    }
                    other => other.to_js_string(),
                };
                format!("  {k}: {shown}")
            })
            .collect();
        s.push_str(&lines.join(",\n"));
        s.push_str("\n}");
    }
    s
}

// ---------------------------------------------------------------------------------------------

struct Cli {
    io: Rc<Io>,
}

impl Cli {
    fn print_error(&self, msg: &str) {
        self.io.error(msg);
    }

    /// `fatal(message)`: print and `process.exit(1)`.
    fn fatal<T>(&self, message: &str) -> CResult<T> {
        self.print_error(message);
        Err(Abort::Exit(1))
    }

    /// `fatal(error)`: the error's stack with `Error:` replaced by `ERROR:` (frames are not kept).
    fn fatal_error<T>(&self, t: &Thrown) -> CResult<T> {
        self.fatal(&format!("ERROR: {}", t.message))
    }

    /// `read_file(path, default_value)`.
    fn read_file(&self, path: &str, default: Option<&str>) -> CResult<String> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
            Err(e) => {
                let (t, code) = read_error(&e, path);
                if (code == "ENOENT" || code == "ENAMETOOLONG") && default.is_some() {
                    return Ok(default.unwrap_or_default().to_string());
                }
                self.fatal_error(&t)
            }
        }
    }

    /// `parse_js(flag)`: the coercion of `-c`, `-m`, `-d` and the like. The sub-options are
    /// parsed as a JavaScript expression and evaluated, as Terser does.
    fn parse_js(&self, flag: Option<&'static str>) -> Coerce {
        let io = self.io.clone();
        Rc::new(move |value: &JsValue, prev: &JsValue| -> CResult<JsValue> {
            let cli = Cli { io: io.clone() };
            let options = if prev.truthy() {
                prev.clone()
            } else {
                JsValue::empty_obj()
            };
            let text = value.to_js_string();
            let outcome = deps::parse_expression(&text)
                .then_walk(|ast| walk_option(&ast, flag.is_some(), &options));
            match outcome {
                Ok(()) => {}
                Err(OptionError::NotPorted(m)) => {
                    return cli.fatal(&format!("ERROR: terser-rs: {m}"));
                }
                Err(OptionError::Caught) => {
                    if let Some(flag) = flag {
                        return cli.fatal(&format!("Error parsing arguments for '{flag}': {text}"));
                    }
                    options.set_prop(&text, JsValue::Null)?;
                }
            }
            Ok(options)
        })
    }

    fn setup(&self, argv: &[String]) -> Command {
        let mut program = Command::new(self.io.clone(), NAME);
        program.version(&format!("{NAME} {VERSION}"));
        // `program.parse = undefined` so that `--parse` can store its value there.
        program.values.set("parse", JsValue::Undef);
        if argv.iter().any(|a| a == "ast") {
            program.set_help_information(Rc::new(|| AST_HELP.to_string()));
        } else if argv.iter().any(|a| a == "options") {
            // `_default_options()` is `{}` (it awaits nothing), so the text is empty.
            program.set_help_information(Rc::new(String::new));
        }
        let pj = |flag| Some(self.parse_js(flag));
        program.option("-p, --parse <options>", "Specify parser options.", pj(None));
        program.option(
            "-c, --compress [options]",
            "Enable compressor/specify compressor options.",
            pj(None),
        );
        program.option(
            "-m, --mangle [options]",
            "Mangle names/specify mangler options.",
            pj(None),
        );
        program.option(
            "--mangle-props [options]",
            "Mangle properties/specify mangler options.",
            pj(None),
        );
        program.option("-f, --format [options]", "Format options.", pj(None));
        program.option("-b, --beautify [options]", "Alias for --format.", pj(None));
        program.option("-o, --output <file>", "Output file (default STDOUT).", None);
        program.option(
            "--comments [filter]",
            "Preserve copyright comments in the output.",
            None,
        );
        program.option(
            "--config-file <file>",
            "Read minify() options from JSON file.",
            None,
        );
        program.option(
            "-d, --define <expr>[=value]",
            "Global definitions.",
            pj(Some("define")),
        );
        program.option(
            "--ecma <version>",
            "Specify ECMAScript release: 5, 2015, 2016 or 2017...",
            None,
        );
        program.option(
            "-e, --enclose [arg[,...][:value[,...]]]",
            "Embed output in a big function with configurable arguments and values.",
            None,
        );
        program.option("--ie8", "Support non-standard Internet Explorer 8.", None);
        program.option("--keep-classnames", "Do not mangle/drop class names.", None);
        program.option(
            "--keep-fnames",
            "Do not mangle/drop function names. Useful for code relying on Function.prototype.name.",
            None,
        );
        program.option("--module", "Input is an ES6 module", None);
        program.option(
            "--name-cache <file>",
            "File to hold mangled name mappings.",
            None,
        );
        program.option("--rename", "Force symbol expansion.", None);
        program.option("--no-rename", "Disable symbol expansion.", None);
        program.option("--safari10", "Support non-standard Safari 10.", None);
        program.option(
            "--source-map [options]",
            "Enable source map/specify source map options.",
            pj(None),
        );
        program.option("--timings", "Display operations run time on STDERR.", None);
        program.option(
            "--toplevel",
            "Compress and/or mangle variables in toplevel scope.",
            None,
        );
        program.option(
            "--wrap <name>",
            "Embed everything as a function with \u{201c}exports\u{201d} corresponding to \u{201c}name\u{201d} globally.",
            None,
        );
        program.arguments("[files...]");
        program
    }

    /// `simple_glob`: `*` and `?` in the basename only.
    fn simple_glob(&self, glob: &JsValue) -> CResult<Vec<String>> {
        match glob {
            JsValue::Arr(items) => {
                let mut out = Vec::new();
                for g in items.borrow().iter() {
                    out.extend(self.simple_glob(g)?);
                }
                Ok(out)
            }
            JsValue::Str(g) => {
                if g.contains(['*', '?']) {
                    let dir = path::dirname(g);
                    if let Ok(rd) = std::fs::read_dir(&dir) {
                        let mut entries: Vec<String> = rd
                            .filter_map(|e| e.ok())
                            .map(|e| e.file_name().to_string_lossy().into_owned())
                            .collect();
                        entries.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
                        let pattern: Vec<char> = path::basename(g).chars().collect();
                        let results: Vec<String> = entries
                            .into_iter()
                            .filter(|n| glob_match(&pattern, &n.chars().collect::<Vec<_>>()))
                            .map(|n| path::join(&dir, &n))
                            .collect();
                        if !results.is_empty() {
                            return Ok(results);
                        }
                    }
                }
                Ok(vec![g.to_string()])
            }
            _ => Err(Abort::Throw(Thrown::type_error(
                "glob.match is not a function",
            ))),
        }
    }
}

/// `^pattern$` with `*` as `[^/\\]*` and `?` as `[^/\\]`.
fn glob_match(pat: &[char], s: &[char]) -> bool {
    let ok = |c: char| c != '/' && c != '\\';
    match pat.first() {
        None => s.is_empty(),
        Some('*') => {
            let mut i = 0;
            loop {
                if glob_match(&pat[1..], &s[i..]) {
                    return true;
                }
                if i < s.len() && ok(s[i]) {
                    i += 1;
                } else {
                    return false;
                }
            }
        }
        Some('?') => !s.is_empty() && ok(s[0]) && glob_match(&pat[1..], &s[1..]),
        Some(c) => !s.is_empty() && s[0] == *c && glob_match(&pat[1..], &s[1..]),
    }
}

enum OptionError {
    /// The expression did not parse or was not an option list: `catch (ex)` of `parse_js`.
    Caught,
    NotPorted(String),
}

impl From<DepsError> for OptionError {
    fn from(e: DepsError) -> OptionError {
        match e {
            DepsError::NotPorted(m) => OptionError::NotPorted(m),
            _ => OptionError::Caught,
        }
    }
}

trait AndThenOpt {
    fn then_walk(self, f: impl FnOnce(Node) -> Result<(), OptionError>) -> Result<(), OptionError>;
}

impl AndThenOpt for Result<Node, DepsError> {
    fn then_walk(self, f: impl FnOnce(Node) -> Result<(), OptionError>) -> Result<(), OptionError> {
        match self {
            Ok(n) => f(n),
            Err(e) => Err(e.into()),
        }
    }
}

/// `to_string(value)` of `parse_js`.
fn option_to_string(value: &Node) -> Result<JsValue, OptionError> {
    if value.is(Kind::Constant) {
        return Ok(match value.kind() {
            Kind::String => JsValue::Str(value.str(Prop::value).unwrap_or_else(|| Rc::from(""))),
            Kind::Number => JsValue::Num(value.get(Prop::value).as_num().unwrap_or(f64::NAN)),
            Kind::BigInt => JsValue::Str(value.str(Prop::value).unwrap_or_else(|| Rc::from(""))),
            // `getValue()` of a RegExp node is the `{ source, flags }` object of the token
            Kind::RegExp => match value.get(Prop::value) {
                Val::Regex(r) => {
                    let mut o = Obj::new();
                    o.define("source", JsValue::str(&r.0));
                    o.define("flags", JsValue::str(&r.1));
                    JsValue::obj(o)
                }
                _ => JsValue::Undef,
            },
            Kind::Null => JsValue::Null,
            Kind::True => JsValue::Bool(true),
            Kind::False => JsValue::Bool(false),
            _ => JsValue::Undef,
        });
    }
    Ok(JsValue::str(&deps::print_to_string(value, true)?))
}

/// The `walk` callback of `parse_js`, depth first in the order the walk visits.
fn walk_option(node: &Node, flag: bool, options: &JsValue) -> Result<(), OptionError> {
    if node.is(Kind::Assign) {
        let left = node.node(Prop::left).ok_or(OptionError::Caught)?;
        let name = deps::print_to_string(&left, false)?;
        let value = node.node(Prop::right).ok_or(OptionError::Caught)?;
        let v = if flag {
            JsValue::Node(value)
        } else if value.is(Kind::Array) {
            let items: Result<Vec<JsValue>, OptionError> = value
                .nodes(Prop::elements)
                .iter()
                .map(option_to_string)
                .collect();
            JsValue::arr(items?)
        } else if value.is(Kind::RegExp) {
            match value.get(Prop::value) {
                Val::Regex(r) => JsValue::Regex(Rc::new((r.0.to_string(), r.1.to_string()))),
                _ => JsValue::Undef,
            }
        } else {
            option_to_string(&value)?
        };
        // `options[name] = v` can throw (a boolean `options`), which `parse_js` catches too
        options
            .set_prop(&name, v)
            .map_err(|_| OptionError::Caught)?;
        return Ok(());
    }
    if node.is(Kind::Symbol) || node.is(Kind::PropAccess) {
        let name = deps::print_to_string(node, false)?;
        options
            .set_prop(&name, JsValue::Bool(true))
            .map_err(|_| OptionError::Caught)?;
        return Ok(());
    }
    if node.is(Kind::Sequence) {
        for e in node.nodes(Prop::expressions) {
            walk_option(&e, flag, options)?;
        }
        return Ok(());
    }
    Err(OptionError::Caught)
}

fn typeof_is_object(v: &JsValue) -> bool {
    v.type_of() == "object"
}

/// JS `String.prototype.split(/\r?\n/)`.
fn split_lines(s: &str) -> Vec<String> {
    s.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect()
}

fn to_fixed3(v: f64) -> String {
    format!("{v:.3}")
}

/// Prints the options object the way the original's instrumented copy does, then exits 0.
/// A testing hook: `TERSER_RS_DUMP_OPTIONS=1`.
fn dump_options(io: &Io, options: &JsValue, files: &Obj) {
    let src = |n: &Node| deps::print_to_string(n, true).unwrap_or_default();
    io.log(&format!("OPTIONS {}", dump(options, &src)));
    let keys: Vec<JsValue> = JsValue::obj(files.clone())
        .own_keys()
        .iter()
        .map(|k| JsValue::str(k))
        .collect();
    io.log(&format!(
        "FILES {}",
        json_stringify(&JsValue::arr(keys), 0).unwrap_or_default()
    ));
}

fn run_cli_inner(io: &Rc<Io>, args: &[String]) -> CResult<()> {
    let cli = Cli { io: io.clone() };
    let mut argv = vec!["node".to_string(), NAME.to_string()];
    argv.extend(args.iter().cloned());

    let mut files = Obj::new();
    let mut options = {
        let mut o = Obj::new();
        o.define("compress", JsValue::Bool(false));
        o.define("mangle", JsValue::Bool(false));
        JsValue::obj(o)
    };
    let mut program = cli.setup(&argv);
    program.parse(&argv)?;
    let pv = |name: &str| program.get(name);

    if pv("configFile").truthy() {
        let text = cli.read_file(&pv("configFile").to_js_string(), None)?;
        options = json_parse(&text)?;
    }
    if !pv("output").truthy() && pv("sourceMap").truthy() {
        let url = pv("sourceMap").get_prop("url")?;
        if !matches!(&url, JsValue::Str(s) if &**s == "inline") {
            return cli.fatal("ERROR: cannot write source map to STDOUT");
        }
    }
    for name in [
        "compress",
        "enclose",
        "ie8",
        "mangle",
        "module",
        "safari10",
        "sourceMap",
        "toplevel",
        "wrap",
    ] {
        if program.has(name) {
            options.set_prop(name, pv(name))?;
        }
    }
    if program.has("ecma") {
        let ecma_v = pv("ecma");
        let as_int = ecma_v.to_int32();
        if ecma_v.to_number() != as_int as f64 {
            return cli.fatal("ERROR: ecma must be an integer");
        }
        let ecma = as_int;
        if ecma > 5 && ecma < 2015 {
            options.set_prop("ecma", JsValue::Num((ecma + 2009) as f64))?;
        } else {
            options.set_prop("ecma", JsValue::Num(ecma as f64))?;
        }
    }
    if pv("format").truthy() || pv("beautify").truthy() {
        let chosen = if pv("format").truthy() {
            pv("format")
        } else {
            pv("beautify")
        };
        options.set_prop(
            "format",
            if typeof_is_object(&chosen) {
                chosen
            } else {
                JsValue::empty_obj()
            },
        )?;
    }
    if pv("comments").truthy() {
        if !typeof_is_object(&options.get_prop("format")?) {
            options.set_prop("format", JsValue::empty_obj())?;
        }
        let c = pv("comments");
        let v = match &c {
            JsValue::Str(s) => {
                if &**s == "false" {
                    JsValue::Bool(false)
                } else {
                    c.clone()
                }
            }
            _ => JsValue::str("some"),
        };
        options.get_prop("format")?.set_prop("comments", v)?;
    }
    if pv("define").truthy() {
        if !typeof_is_object(&options.get_prop("compress")?) {
            options.set_prop("compress", JsValue::empty_obj())?;
        }
        let compress = options.get_prop("compress")?;
        if !typeof_is_object(&compress.get_prop("global_defs")?) {
            compress.set_prop("global_defs", JsValue::empty_obj())?;
        }
        let global_defs = compress.get_prop("global_defs")?;
        let define = pv("define");
        for expr in define.own_keys() {
            global_defs.set_prop(&expr, define.get_prop(&expr)?)?;
        }
    }
    if pv("keepClassnames").truthy() {
        options.set_prop("keep_classnames", JsValue::Bool(true))?;
    }
    if pv("keepFnames").truthy() {
        options.set_prop("keep_fnames", JsValue::Bool(true))?;
    }
    if pv("mangleProps").truthy() {
        let mut mp = pv("mangleProps");
        if mp.get_prop("domprops")?.truthy() {
            mp.delete_prop("domprops");
        } else {
            if !typeof_is_object(&mp) {
                mp = JsValue::empty_obj();
            }
            if !mp.get_prop("reserved")?.is_array() {
                mp.set_prop("reserved", JsValue::arr(vec![]))?;
            }
        }
        if !typeof_is_object(&options.get_prop("mangle")?) {
            options.set_prop("mangle", JsValue::empty_obj())?;
        }
        options.get_prop("mangle")?.set_prop("properties", mp)?;
    }
    if pv("nameCache").truthy() {
        let text = cli.read_file(&pv("nameCache").to_js_string(), Some("{}"))?;
        options.set_prop("nameCache", json_parse(&text)?)?;
    }
    let output = pv("output");
    let output_is = |s: &str| matches!(&output, JsValue::Str(o) if &**o == s);
    if output_is("ast") {
        let mut f = Obj::new();
        f.define("ast", JsValue::Bool(true));
        f.define("code", JsValue::Bool(false));
        options.set_prop("format", JsValue::obj(f))?;
    }
    if pv("parse").truthy() {
        let p = pv("parse");
        if !p.get_prop("acorn")?.truthy() && !p.get_prop("spidermonkey")?.truthy() {
            options.set_prop("parse", p)?;
        } else if pv("sourceMap").truthy()
            && matches!(pv("sourceMap").get_prop("content")?, JsValue::Str(ref s) if &**s == "inline")
        {
            return cli.fatal("ERROR: inline source map only works with built-in parser");
        }
    }
    if program.raw_args.iter().any(|a| a == "--rename") {
        options.set_prop("rename", JsValue::Bool(true))?;
    } else if !pv("rename").truthy() {
        options.set_prop("rename", JsValue::Bool(false))?;
    }

    let mut convert_base: Option<JsValue> = None;
    let sm = pv("sourceMap");
    if typeof_is_object(&sm) && sm.has_prop("base") {
        let base = sm.get_prop("base")?;
        options.get_prop("sourceMap")?.delete_prop("base");
        convert_base = Some(base);
    }
    let convert_path = |name: &str| -> CResult<String> {
        match &convert_base {
            None => Ok(name.to_string()),
            Some(JsValue::Str(base)) => Ok(path::relative(base, name)),
            Some(other) => Err(Abort::Throw(invalid_arg_type(format!(
                "The \"from\" argument must be of type string. Received {}",
                match other {
                    JsValue::Bool(b) => format!("type boolean ({b})"),
                    JsValue::Num(n) =>
                        format!("type number ({})", crate::jsvalue::number_to_string(*n)),
                    v => format!("type {}", v.type_of()),
                }
            )))),
        }
    };

    let mut files_list: Option<JsValue> = None;
    let opt_files = options.get_prop("files")?;
    if opt_files.truthy() && opt_files.get_prop("length")?.truthy() {
        files_list = Some(opt_files);
        options.delete_prop("files");
    } else if !program.args.is_empty() {
        files_list = Some(JsValue::arr(
            program.args.iter().map(|a| JsValue::str(a)).collect(),
        ));
    }

    if let Some(list) = files_list {
        for name in cli.simple_glob(&list)? {
            let key = convert_path(&name)?;
            let text = cli.read_file(&name, None)?;
            files.set(&key, JsValue::str(&text));
        }
    } else {
        let text = io.read_stdin();
        files = Obj::new();
        files.set("0", JsValue::str(&text));
    }

    if std::env::var_os("TERSER_RS_DUMP_OPTIONS").is_some() {
        // `run_cli` has not read the source map content or set `timings` yet in the original's
        // instrumented copy either: the dump is taken where it calls `minify`.
        let content = if pv("sourceMap").truthy() {
            pv("sourceMap").get_prop("content")?
        } else {
            pv("sourceMap")
        };
        if content.truthy() && !matches!(&content, JsValue::Str(s) if &**s == "inline") {
            let text = cli.read_file(&content.to_js_string(), Some(&content.to_js_string()))?;
            options
                .get_prop("sourceMap")?
                .set_prop("content", JsValue::str(&text))?;
        }
        if pv("timings").truthy() {
            options.set_prop("timings", JsValue::Bool(true))?;
        }
        dump_options(io, &options, &files);
        return Err(Abort::Exit(0));
    }

    // ---- run_cli() proper ----
    let content = if pv("sourceMap").truthy() {
        pv("sourceMap").get_prop("content")?
    } else {
        pv("sourceMap")
    };
    if content.truthy() && !matches!(&content, JsValue::Str(s) if &**s == "inline") {
        let text = cli.read_file(&content.to_js_string(), Some(&content.to_js_string()))?;
        options
            .get_prop("sourceMap")?
            .set_prop("content", JsValue::str(&text))?;
    }
    if pv("timings").truthy() {
        options.set_prop("timings", JsValue::Bool(true))?;
    }

    if pv("parse").truthy() {
        let p = pv("parse");
        if p.get_prop("acorn")?.truthy() {
            return cli.fatal("ERROR: terser-rs: the acorn parser option is not supported");
        } else if p.get_prop("spidermonkey")?.truthy() {
            return cli.fatal(
                "ERROR: terser-rs: spidermonkey AST input/output is not supported by terser-rs",
            );
        }
    }

    let files_ref = files.clone().into_ref();
    let result = minify::minify(Files::Sources(files_ref.clone()), &options, true);
    if let Some(err) = result.error {
        match &err {
            MinifyError::Syntax(ex) => {
                let filename = ex.filename.clone().unwrap_or_else(|| "null".into());
                cli.print_error(&format!(
                    "Parse error at {}:{},{}",
                    filename, ex.line, ex.col
                ));
                let mut col = ex.col as i64;
                let src = JsValue::Obj(files_ref.clone()).get_prop(&filename)?;
                let src = src
                    .get_prop("split")
                    .ok()
                    .and(Some(src))
                    .filter(|s| matches!(s, JsValue::Str(_)));
                let Some(src) = src else {
                    return Err(Abort::Throw(Thrown::type_error(
                        "Cannot read properties of undefined (reading 'split')",
                    )));
                };
                let lines = split_lines(&src.to_js_string());
                let get = |i: i64| -> Option<String> {
                    if i >= 0 {
                        lines.get(i as usize).cloned()
                    } else {
                        None
                    }
                };
                let mut line = get(ex.line as i64 - 1);
                if line.as_deref().is_none_or(str::is_empty) && col == 0 {
                    line = get(ex.line as i64 - 2);
                    match &line {
                        Some(l) => col = js::length(l) as i64,
                        None => {
                            return Err(Abort::Throw(Thrown::type_error(
                                "Cannot read properties of undefined (reading 'length')",
                            )));
                        }
                    }
                }
                if let Some(mut line) = line.filter(|l| !l.is_empty()) {
                    let limit = 70;
                    if col > limit {
                        line = js::slice(&line, (col - limit) as usize, usize::MAX);
                        col = limit;
                    }
                    cli.print_error(&js::slice(&line, 0, 80));
                    let caret: String = js::units(&js::slice(&line, 0, col.max(0) as usize))
                        .iter()
                        .map(|u| {
                            let c = char::from_u32(*u as u32);
                            if c.is_some_and(is_js_whitespace) {
                                js::from_units(&[*u])
                            } else {
                                " ".into()
                            }
                        })
                        .collect();
                    cli.print_error(&format!("{caret}^"));
                }
                return cli.fatal(&format!("ERROR: {}", ex.message));
            }
            MinifyError::Thrown(t) => {
                if let Some(defs) = &t.defs {
                    cli.print_error("Supported options:");
                    cli.print_error(&format_object(defs));
                }
                return cli.fatal_error(t);
            }
            MinifyError::NotPorted(m) => return cli.fatal(&format!("ERROR: terser-rs: {m}")),
        }
    }

    if output_is("ast") || output_is("spidermonkey") {
        return cli.fatal(&format!(
            "ERROR: terser-rs: `-o {}` is not supported yet",
            output.to_js_string()
        ));
    } else if output.truthy() {
        let out = output.to_js_string();
        let dir = path::dirname(&out);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return Err(Abort::Throw(fs_error(&e, "mkdir", Some(&dir))));
        }
        let Some(code) = &result.code else {
            return Err(Abort::Throw(invalid_arg_type(
                "The \"data\" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received undefined".into(),
            )));
        };
        if let Err(e) = std::fs::write(&out, js::encode(code)) {
            return Err(Abort::Throw(fs_error(&e, "open", Some(&out))));
        }
        // `result.map` is never set (source maps are refused in `minify`), so no `.map` file.
    } else {
        io.log(result.code.as_deref().unwrap_or("undefined"));
    }
    if pv("nameCache").truthy() {
        let cache = options.get_prop("nameCache")?;
        match json_stringify(&cache, 0) {
            Some(text) => {
                let path = pv("nameCache").to_js_string();
                if let Err(e) = std::fs::write(&path, js::encode(&text)) {
                    return Err(Abort::Throw(fs_error(&e, "open", Some(&path))));
                }
            }
            None => {
                return Err(Abort::Throw(invalid_arg_type(
                    "The \"data\" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received undefined".into(),
                )));
            }
        }
    }
    if let Some(timings) = &result.timings {
        for (phase, secs) in timings {
            cli.print_error(&format!("- {phase}: {}s", to_fixed3(*secs)));
        }
    }
    Ok(())
}

/// `run_cli` plus the `.catch` of `bin/terser`; returns the exit code.
pub fn run_cli(io: &Rc<Io>, args: &[String]) -> i32 {
    // The glue is a plain function, but the stack of `run` is deep in debug builds.
    match run_cli_inner(io, args) {
        Ok(()) => 0,
        Err(Abort::Exit(code)) => code,
        Err(Abort::Throw(t)) => {
            io.error(&console_error_text(&t));
            1
        }
    }
}

/// Splits stdin the way Node decodes it; kept here so the binary and tests share it.
pub fn argv_from_os() -> Vec<String> {
    std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str], stdin: &str) -> (i32, String, String) {
        let io = Io::buffered(std::io::Cursor::new(stdin.as_bytes().to_vec()));
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let code = run_cli(&io, &args);
        (code, io.take_out(), io.take_err())
    }

    #[test]
    fn version_and_unknown_option() {
        assert_eq!(
            run(&["--version"], ""),
            (0, "terser 5.51.4\n".into(), String::new())
        );
        assert_eq!(run(&["--nope"], "").0, 1);
    }

    #[test]
    fn help_is_the_original_text() {
        let (code, out, _) = run(&["--help"], "");
        assert_eq!(code, 0);
        assert!(out.starts_with("Usage: terser [options] [files...]\n\nOptions:\n  -V, --version"));
        assert!(
            out.ends_with("  -h, --help                               output usage information\n")
        );
    }

    #[test]
    fn unsupported_mangle_option_lists_the_table() {
        // mangle options are checked before the input is parsed
        let (code, _, err) = run(&["-m", "foo=bar"], "x=1");
        assert_eq!(code, 1);
        assert!(err.starts_with(
            "Supported options:\n  cache            null\n  eval             false\n"
        ));
        assert!(err.ends_with("ERROR: `foo` is not a supported option\n"));
    }

    // Expected values come from Terser 5.51.4 (`node bin/terser`) on the same input.
    const SRC: &str = "function f(alpha,beta){var gamma=alpha+beta;lbl:for(;;){break lbl}return gamma+\"x\"}\nvar zed=f(1,2);";

    #[test]
    fn mangle_runs_the_real_stages() {
        assert_eq!(
            run(&["-m", "--toplevel"], SRC).1,
            "function r(r,a){var n=r+a;r:for(;;){break r}return n+\"x\"}var a=r(1,2);\n"
        );
        assert_eq!(
            run(&["-m"], SRC).1,
            "function f(r,f){var a=r+f;r:for(;;){break r}return a+\"x\"}var zed=f(1,2);\n"
        );
    }

    #[test]
    fn wrap_and_enclose() {
        assert_eq!(
            run(&["--wrap", "X"], SRC).1,
            "(function(exports){function f(alpha,beta){var gamma=alpha+beta;lbl:for(;;){break lbl}return gamma+\"x\"}var zed=f(1,2)})(typeof X==\"undefined\"?X={}:X);\n"
        );
        assert_eq!(
            run(&["--enclose", "a:b"], SRC).1,
            "(function(a){function f(alpha,beta){var gamma=alpha+beta;lbl:for(;;){break lbl}return gamma+\"x\"}var zed=f(1,2)})(b);\n"
        );
    }

    #[test]
    fn parse_errors_print_the_caret() {
        let (code, out, err) = run(&["-m"], "var = ;");
        assert_eq!((code, out.as_str()), (1, ""));
        assert_eq!(
            err,
            "Parse error at 0:1,4\nvar = ;\n    ^\nERROR: Name expected\n"
        );
    }

    #[test]
    fn compress_runs_the_compressor() {
        let (code, out, _) = run(
            &["-c"],
            "function f(a){if(a)return 1;else return 2}x=f(1+2)",
        );
        assert_eq!(code, 0);
        assert_eq!(out, "function f(a){return a?1:2}x=f(3);\n");
    }

    #[test]
    fn glob_matches_wildcards() {
        let p: Vec<char> = "a*.?s".chars().collect();
        assert!(glob_match(&p, &"abc.js".chars().collect::<Vec<_>>()));
        assert!(!glob_match(&p, &"b.js".chars().collect::<Vec<_>>()));
    }

    #[test]
    fn posix_paths() {
        assert_eq!(path::dirname("a/b/*.js"), "a/b");
        assert_eq!(path::dirname("*.js"), ".");
        assert_eq!(path::join(".", "x.js"), "x.js");
        assert_eq!(path::normalize("a//b/../c/"), "a/c/");
    }
}
