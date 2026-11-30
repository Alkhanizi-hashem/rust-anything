//! `minify(files, options)` on JSON text: what the Node wrapper (`package/index.js`) sends and gets back.
//!
//! The wrapper encodes the values JSON cannot hold as one-key objects (`{"$$u":1}` for `undefined`,
//! `{"$$n":"NaN"}`, `{"$$re":[source, flags]}` for a RegExp, `{"$$map":[[key, value]]}` for a Map, and
//! `{"$$o":{...}}` around an object that has a key starting with `$$` itself); [`decode`] turns them back
//! into the values `terser-core` works with. The answer is one JSON text:
//! `{"code","map","map_object","ast","timings","name_cache","warnings","error"}`, strings written with
//! `json_stringify`, so a lone surrogate reaches JavaScript as the escape `\ud800` it was in the input.
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use terser_core::jsvalue::{JsValue, Obj, Thrown, json_parse, json_stringify};
use terser_core::minify::{Files, MinifyError, minify};

/// A JSON number or string as a JS value, for the wire's one-key objects.
fn tagged(key: &str, value: &JsValue) -> Option<JsValue> {
    Some(match (key, value) {
        ("$$u", _) => JsValue::Undef,
        ("$$n", JsValue::Str(s)) => JsValue::Num(match &**s {
            "NaN" => f64::NAN,
            "Infinity" => f64::INFINITY,
            "-Infinity" => f64::NEG_INFINITY,
            "-0" => -0.0,
            _ => return None,
        }),
        ("$$re", JsValue::Arr(a)) => {
            let a = a.borrow();
            let (Some(JsValue::Str(source)), Some(JsValue::Str(flags))) = (a.first(), a.get(1))
            else {
                return None;
            };
            JsValue::Regex(Rc::new((source.to_string(), flags.to_string())))
        }
        ("$$map", JsValue::Arr(a)) => {
            let mut entries = Vec::new();
            for pair in a.borrow().iter() {
                let JsValue::Arr(pair) = pair else {
                    return None;
                };
                let pair = pair.borrow();
                let (Some(JsValue::Str(k)), Some(v)) = (pair.first(), pair.get(1)) else {
                    return None;
                };
                entries.push((k.clone(), decode(v)));
            }
            JsValue::Map(Rc::new(RefCell::new(entries)))
        }
        ("$$o", JsValue::Obj(o)) => {
            let mut plain = Obj::new();
            for (k, v) in o.borrow().entries() {
                plain.define(&k, decode(&v));
            }
            JsValue::obj(plain)
        }
        _ => return None,
    })
}

/// The values the wrapper encoded as one-key objects, back as what they were.
pub fn decode(v: &JsValue) -> JsValue {
    match v {
        JsValue::Arr(a) => JsValue::arr(a.borrow().iter().map(decode).collect()),
        JsValue::Obj(o) => {
            let entries = o.borrow().entries();
            if let [(k, value)] = entries.as_slice()
                && k.starts_with("$$")
                && let Some(t) = tagged(k, value)
            {
                return t;
            }
            let mut plain = Obj::new();
            for (k, x) in entries {
                plain.define(&k, decode(&x));
            }
            JsValue::obj(plain)
        }
        other => other.clone(),
    }
}

fn error_object(kind: &str, name: &str, message: &str) -> Obj {
    let mut e = Obj::new();
    e.define("kind", JsValue::str(kind));
    e.define("name", JsValue::str(name));
    e.define("message", JsValue::str(message));
    e
}

fn error_json(kind: &str, name: &str, message: &str) -> String {
    let mut o = Obj::new();
    o.define("error", JsValue::obj(error_object(kind, name, message)));
    json_stringify(&JsValue::obj(o), 0).unwrap_or_default()
}

/// `("RangeError", "Maximum call stack size exceeded")` for `"RangeError: Maximum call stack size exceeded"`.
fn engine_error(message: &str) -> Option<(&str, &str)> {
    ["RangeError", "TypeError", "InternalError"]
        .into_iter()
        .find_map(|name| Some((name, message.strip_prefix(name)?.strip_prefix(": ")?)))
}

fn thrown_object(t: &Thrown) -> Obj {
    let mut e = error_object("thrown", &t.name, &t.message);
    if let Some(defs) = &t.defs {
        let mut d = Obj::new();
        for (k, v) in defs.iter() {
            d.define(k, v.clone());
        }
        e.define("defs", JsValue::obj(d));
    }
    e
}

/// What `minify` returns, as the JSON text the wrapper reads.
fn run_minify(files: &str, options: &str) -> String {
    let parse = |text: &str, what: &str| {
        json_parse(text).map(|v| decode(&v)).map_err(|t| {
            error_json(
                "internal",
                "Error",
                &format!("terser-rs: bad {what}: {}", t.message),
            )
        })
    };
    let files = match parse(files, "files") {
        Ok(v) => v,
        Err(e) => return e,
    };
    let options = match parse(options, "options") {
        Ok(v) => v,
        Err(e) => return e,
    };
    let sources = match &files {
        JsValue::Obj(o) => o.clone(),
        _ => Obj::new().into_ref(),
    };
    let result = minify(Files::Sources(sources), &options, false);

    let mut out = Obj::new();
    if let Some(err) = &result.error {
        let e = match err {
            // the parser reports an engine error (a stack overflow, a TypeError) as a parse error at line 0, which a
            // real syntax error (lines start at 1) never has: it is thrown as what it names
            MinifyError::Syntax(p) if p.line == 0 && engine_error(&p.message).is_some() => {
                let (name, message) = engine_error(&p.message).unwrap_or_default();
                error_object("thrown", name, message)
            }
            MinifyError::Syntax(p) => {
                let mut e = error_object("syntax", "SyntaxError", &p.message);
                e.define(
                    "filename",
                    p.filename.as_deref().map_or(JsValue::Null, JsValue::str),
                );
                e.define("line", JsValue::Num(p.line as f64));
                e.define("col", JsValue::Num(p.col as f64));
                e.define("pos", JsValue::Num(p.pos as f64));
                e
            }
            MinifyError::Thrown(t) => thrown_object(t),
            MinifyError::NotPorted(m) => error_object("not_ported", "Error", m),
        };
        out.define("error", JsValue::obj(e));
    } else if result.ast.is_some() {
        out.define(
            "error",
            JsValue::obj(error_object(
                "unsupported",
                "TypeError",
                "terser-rs: format.ast is not supported (the syntax tree cannot be handed to JavaScript); \
                 use format.spidermonkey for an ESTree",
            )),
        );
    } else {
        if let Some(code) = &result.code {
            out.define("code", JsValue::str(code));
        }
        if let Some(map) = &result.map {
            out.define("map", JsValue::str(map));
        }
        if let Some(object) = &result.map_object {
            out.define("map_object", object.clone());
        }
        if let Some(ast) = &result.moz_ast {
            out.define("ast", ast.clone());
        }
        if let Some(timings) = &result.timings {
            let mut t = Obj::new();
            for (phase, secs) in timings {
                t.define(phase, JsValue::Num(*secs));
            }
            out.define("timings", JsValue::obj(t));
        }
    }
    // `nameCache` is filled in place (`vars` and `props`): the wrapper copies it back onto the caller's object
    if let Ok(cache) = options.get_prop("nameCache")
        && cache.truthy()
        && matches!(cache, JsValue::Obj(_))
    {
        out.define("name_cache", cache);
    }
    out.define(
        "warnings",
        JsValue::arr(result.warnings.iter().map(|w| JsValue::str(w)).collect()),
    );
    // a JSON text can only be written for what `JSON.stringify` writes: a value it cannot is dropped
    json_stringify(&JsValue::obj(out), 0).unwrap_or_else(|| {
        error_json(
            "internal",
            "Error",
            "terser-rs: the result could not be written",
        )
    })
}

/// The stack of the thread that runs the minifier: the compressor and printer recurse once per nesting level,
/// and Node's `RangeError` limit is far below what this takes (`core/src/bin/terser.rs`).
const STACKS: [usize; 4] = [512 << 20, 128 << 20, 32 << 20, 8 << 20];

/// `minify` on a thread of its own (`terser-core` keeps its trees in `Rc`, so nothing crosses threads but text).
pub fn run(files: &str, options: &str) -> String {
    let mut last = String::new();
    for size in STACKS {
        let (f, o) = (files.to_owned(), options.to_owned());
        let spawned = std::thread::Builder::new()
            .stack_size(size)
            .spawn(move || catch_unwind(AssertUnwindSafe(|| run_minify(&f, &o))));
        match spawned {
            Ok(handle) => {
                return match handle.join() {
                    Ok(Ok(json)) => json,
                    Ok(Err(panic)) | Err(panic) => {
                        let message = panic
                            .downcast_ref::<&str>()
                            .map(|s| (*s).to_string())
                            .or_else(|| panic.downcast_ref::<String>().cloned())
                            .unwrap_or_else(|| "unknown panic".into());
                        error_json(
                            "internal",
                            "Error",
                            &format!("terser-rs: internal error: {message}"),
                        )
                    }
                };
            }
            Err(e) => last = e.to_string(),
        }
    }
    error_json(
        "internal",
        "Error",
        &format!("terser-rs: could not start a thread: {last}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(files: &str, options: &str) -> JsValue {
        json_parse(&run(files, options)).expect("the answer is JSON")
    }

    fn field(v: &JsValue, k: &str) -> JsValue {
        v.get_prop(k).unwrap()
    }

    #[test]
    fn minifies_and_mangles() {
        let r = answer(
            r#"{"0":"function add(a, b) { return a + b; } console.log(add(1, 2));"}"#,
            r#"{"compress":true,"mangle":true}"#,
        );
        assert_eq!(
            field(&r, "code").as_str(),
            Some("function add(d,n){return d+n}console.log(add(1,2));")
        );
        assert!(!field(&r, "error").truthy());
    }

    #[test]
    fn undefined_is_not_absent() {
        // `compress: undefined` turns the compressor off; no `compress` key leaves the default on
        let src = r#"{"0":"var a = 1 + 2; console.log(a);"}"#;
        let off = answer(src, r#"{"compress":{"$$u":1},"mangle":false}"#);
        let on = answer(src, r#"{"mangle":false}"#);
        assert_eq!(
            field(&off, "code").as_str(),
            Some("var a=1+2;console.log(a);")
        );
        assert_ne!(field(&on, "code").as_str(), field(&off, "code").as_str());
    }

    #[test]
    fn regexp_option_keeps_names() {
        let r = answer(
            r#"{"0":"function foo(){} function bar(){} console.log(foo.name, bar.name);"}"#,
            r#"{"mangle":{"toplevel":true,"keep_fnames":{"$$re":["^foo$",""]}},"compress":false}"#,
        );
        let code = field(&r, "code").to_js_string();
        assert!(code.contains("function foo(){}"), "{code}");
        assert!(!code.contains("function bar(){}"), "{code}");
    }

    #[test]
    fn syntax_error_has_a_position() {
        let r = answer(r#"{"a.js":"var x = ;"}"#, "{}");
        let e = field(&r, "error");
        assert_eq!(field(&e, "kind").as_str(), Some("syntax"));
        assert_eq!(
            field(&e, "message").as_str(),
            Some("Unexpected token: punc (;)")
        );
        assert_eq!(field(&e, "filename").as_str(), Some("a.js"));
        assert_eq!(field(&e, "line").to_number(), 1.0);
        assert_eq!(field(&e, "col").to_number(), 8.0);
        assert_eq!(field(&e, "pos").to_number(), 8.0);
    }

    #[test]
    fn a_stack_overflow_is_a_range_error_not_a_syntax_error() {
        let deep = format!("var a={}{};", "[".repeat(5000), "]".repeat(5000));
        let files = format!("{{\"0\":\"{deep}\"}}");
        let e = field(&answer(&files, "{}"), "error");
        assert_eq!(field(&e, "kind").as_str(), Some("thrown"));
        assert_eq!(field(&e, "name").as_str(), Some("RangeError"));
        assert_eq!(
            field(&e, "message").as_str(),
            Some("Maximum call stack size exceeded")
        );
    }

    #[test]
    fn a_dollar_key_in_user_data_is_not_a_tag() {
        let v = decode(&json_parse(r#"{"$$o":{"$$re":1}}"#).unwrap());
        assert!(v.has_prop("$$re"));
    }

    #[test]
    fn lone_surrogates_travel_as_escapes() {
        let r = run(
            r#"{"0":"var s = \"\\ud800\";"}"#,
            r#"{"compress":false,"mangle":false}"#,
        );
        assert!(r.contains("\\ud800"), "{r}");
    }
}
