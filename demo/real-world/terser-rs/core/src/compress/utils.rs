//! What the compressor calls in the parser, the printer and the mangler (`parse`, `print_to_string`,
//! `compute_char_frequency`, `mangle_names`, `format_mangler_options`), taking and returning the
//! compressor's own option type.
use super::{Options, defaults, keep_name_fn};
use crate::node::Node;
use crate::output;
use crate::parse::{self, ParseOptions};
use crate::scope::{JsError, KeepName, MangleOptions};
use crate::val::Val;
use std::rc::Rc;

fn parse_error(e: parse::JsParseError) -> JsError {
    JsError::Parse {
        message: e.message,
        file: e.filename.map(|f| Rc::from(f.as_str())),
        line: e.line,
        col: e.col,
        pos: e.pos,
    }
}

/// `parse(code)`: a toplevel.
pub fn parse_toplevel(code: &str) -> Result<Node, JsError> {
    parse::parse(code, &ParseOptions::default()).map_err(parse_error)
}

/// `parse(code, { expression: true })`.
pub fn parse_expression(code: &str) -> Result<Node, JsError> {
    let opts = ParseOptions {
        expression: true,
        ..ParseOptions::default()
    };
    parse::parse(code, &opts).map_err(parse_error)
}

/// `node.print_to_string()`.
pub fn print_to_string(node: &Node) -> String {
    // `OutputStream()` with no options is a readonly stream: no comments are printed
    match output::OutputStream::new(None) {
        Ok(mut out) => {
            node.print(&mut out, false);
            out.get()
        }
        Err(_) => String::new(),
    }
}

/// `AST_BlockStatement.prototype._codegen.call(fun, fun, OutputStream())`, then `code.get()`: the
/// braced body of a function.
pub fn block_codegen_to_string(fun: &Node) -> String {
    match output::OutputStream::new(None) {
        Ok(mut out) => {
            output::block_codegen(fun, &mut out);
            out.get()
        }
        Err(_) => String::new(),
    }
}

fn keep_setting(v: Option<&Val>) -> KeepName {
    match v {
        Some(Val::Bool(true)) => KeepName::True,
        Some(Val::Regex(r)) => {
            let (src, flags) = (r.0.clone(), r.1.clone());
            KeepName::Regex(Rc::new(keep_name_fn(&src, &flags)))
        }
        _ => KeepName::False,
    }
}

/// The mangler options (already through `format_mangler_options`) as the scope module reads them.
pub fn mangle_options_of(options: &Options) -> MangleOptions {
    let truthy = |k: &str| options.get(k).is_some_and(Val::truthy);
    let mut o = MangleOptions {
        eval: truthy("eval"),
        ie8: truthy("ie8"),
        keep_classnames: keep_setting(options.get("keep_classnames")),
        keep_fnames: keep_setting(options.get("keep_fnames")),
        module: truthy("module"),
        toplevel: truthy("toplevel"),
        safari10: truthy("safari10"),
        properties: truthy("properties"),
        ..MangleOptions::default()
    };
    if let Some(Val::List(l)) = options.get("reserved") {
        for v in l.borrow().iter() {
            if let Some(s) = v.as_str() {
                o.reserved.insert(Rc::from(s));
            }
        }
    }
    o
}

/// `toplevel.compute_char_frequency(options)`.
pub fn compute_char_frequency(toplevel: &Node, options: &Options) {
    let o = mangle_options_of(options);
    crate::deps::install_definition_hook();
    toplevel.compute_char_frequency(&o, |hook| {
        let Ok(mut out) = output::OutputStream::new(None) else {
            return String::new();
        };
        out.printed_log = Some(Vec::new());
        toplevel.print(&mut out, false);
        for n in out.printed_log.take().unwrap_or_default() {
            hook(&n);
        }
        out.get()
    });
}

/// `toplevel.mangle_names(options)`.
pub fn mangle_names(toplevel: &Node, options: &Options) {
    toplevel.mangle_names(&mangle_options_of(options));
}

/// `format_mangler_options(options)` (`scope.js`). `nth_identifier` stays `Val::Undef` for the
/// default `base54`; `reserved` becomes a list holding each name once, with `"arguments"` added
/// (a JS `Set`).
pub fn format_mangler_options(options: &Options) -> Options {
    let defs: Vec<(&str, Val)> = vec![
        ("eval", Val::Bool(false)),
        ("nth_identifier", Val::Undef),
        ("ie8", Val::Bool(false)),
        ("keep_classnames", Val::Bool(false)),
        ("keep_fnames", Val::Bool(false)),
        ("module", Val::Bool(false)),
        ("reserved", Val::list(Vec::new())),
        ("toplevel", Val::Bool(false)),
    ];
    let mut o = defaults(Some(options), &defs, false).unwrap_or_default();
    if o.get("module").is_some_and(Val::truthy) {
        o.set("toplevel", Val::Bool(true));
    }
    let mut reserved: Vec<Val> = Vec::new();
    if let Some(Val::List(l)) = o.get("reserved") {
        for v in l.borrow().iter() {
            if !reserved
                .iter()
                .any(|r| r.as_str().is_some() && r.as_str() == v.as_str())
            {
                reserved.push(v.clone());
            }
        }
    }
    if !reserved.iter().any(|r| r.as_str() == Some("arguments")) {
        reserved.push(Val::str("arguments"));
    }
    o.set("reserved", Val::list(reserved));
    o
}
