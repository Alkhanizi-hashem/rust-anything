//! `fixture_run < cases.jsonl` (the test `tests/compress.rs` includes this file for `run_case`): runs the cases of `harness/extract.mjs` (the `input:` of a
//! `test/compress/*.js` case with its options) the way `test/compress.js` does, and writes
//! `{"i": n, "code": ...}` / `{"i": n, "error": ...}` per case. `--from N` skips the first N cases.
use std::io::{BufRead, Write};
use terser_core::deps;
use terser_core::jsvalue::{JsValue, Obj, json_parse};

/// `{"$re": [src, flags]}` and `{"$num": "Infinity"}` as the JS values they stand for.
fn untag(v: &JsValue) -> JsValue {
    match v {
        JsValue::Arr(a) => JsValue::arr(a.borrow().iter().map(untag).collect()),
        JsValue::Obj(o) => {
            let o = o.borrow();
            if o.len() == 1 {
                if let Some(JsValue::Arr(a)) = o.get("$re") {
                    let a = a.borrow();
                    return JsValue::Regex(std::rc::Rc::new((
                        a[0].to_js_string(),
                        a[1].to_js_string(),
                    )));
                }
                if let Some(JsValue::Str(s)) = o.get("$num") {
                    return JsValue::Num(match &**s {
                        "Infinity" => f64::INFINITY,
                        "-Infinity" => f64::NEG_INFINITY,
                        _ => f64::NAN,
                    });
                }
            }
            let mut n = Obj::new();
            for (k, x) in o.entries() {
                n.define(&k, untag(&x));
            }
            JsValue::obj(n)
        }
        other => other.clone(),
    }
}

fn field(case: &serde_json::Value, key: &str) -> JsValue {
    match case.get(key) {
        Some(v) => json_parse(&v.to_string())
            .map(|j| untag(&j))
            .unwrap_or_default(),
        None => JsValue::Undef,
    }
}

fn err(e: deps::DepsError) -> String {
    match e {
        deps::DepsError::Syntax(p) => format!("SyntaxError: {}", p.message),
        deps::DepsError::Thrown(t) => format!("{}: {}", t.name, t.message),
        deps::DepsError::NotPorted(m) => m,
    }
}

pub fn run_case(case: &serde_json::Value) -> Result<String, String> {
    let input = case["input"].as_str().unwrap_or("");
    let options = field(case, "options");
    let mangle = field(case, "mangle");
    let parse_opts = field(case, "parse");
    let format = field(case, "format");
    // `cache.props` as the harness makes it: a Map of the `$`-prefixed keys.
    if mangle.truthy()
        && let Ok(cache) = mangle.get_prop("cache")
        && cache.truthy()
    {
        let props = cache.get_prop("props").unwrap_or_default();
        let entries: Vec<(std::rc::Rc<str>, JsValue)> = match &props {
            JsValue::Obj(o) => o
                .borrow()
                .entries()
                .into_iter()
                .filter_map(|(k, v)| k.strip_prefix('$').map(|r| (std::rc::Rc::from(r), v)))
                .collect(),
            _ => Vec::new(),
        };
        let _ = cache.set_prop(
            "props",
            JsValue::Map(std::rc::Rc::new(std::cell::RefCell::new(entries))),
        );
    }
    let top = deps::parse_program(input, &parse_opts).map_err(err)?;
    deps::figure_out_scope(&top, &mangle).map_err(err)?;
    if mangle.truthy()
        && let Ok(props) = mangle.get_prop("properties")
        && props.truthy()
        && let Ok(kq) = props.get_prop("keep_quoted")
        && kq.truthy()
    {
        let mut reserved = props.get_prop("reserved").unwrap_or_default();
        if !reserved.is_array() {
            reserved = JsValue::arr(Vec::new());
        }
        let _ = props.set_prop("reserved", reserved.clone());
        if kq.as_str() != Some("strict") {
            deps::reserve_quoted_keys(&top, &reserved).map_err(err)?;
        }
    }
    if case.get("rename").and_then(serde_json::Value::as_bool) == Some(true) {
        deps::figure_out_scope(&top, &mangle).map_err(err)?;
        deps::expand_names(&top, &mangle).map_err(err)?;
    }
    let defaults_opt = options.get_prop("defaults").unwrap_or_default();
    let false_by_default = defaults_opt.is_undef() || !defaults_opt.truthy();
    let mut out = deps::compress_with(&top, &options, &mangle, false_by_default).map_err(err)?;
    deps::figure_out_scope(&out, &mangle).map_err(err)?;
    if mangle.truthy() {
        deps::compute_char_frequency(&out, &mangle).map_err(err)?;
        deps::mangle_names(&out, &mangle).map_err(err)?;
        out = deps::mangle_private_properties(&out, &mangle).map_err(err)?;
        let props = mangle.get_prop("properties").unwrap_or_default();
        if props.truthy() {
            out = deps::mangle_properties(&out, &props, &JsValue::Undef).map_err(err)?;
        }
    }
    deps::print_program(&out, &format, None).map_err(err)
}

fn real_main() {
    let args: Vec<String> = std::env::args().collect();
    let from: usize = args
        .iter()
        .position(|a| a == "--from")
        .and_then(|i| args.get(i + 1))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    let stdin = std::io::stdin();
    let out = std::io::stdout();
    let mut out = out.lock();
    for (i, line) in stdin.lock().lines().enumerate() {
        if i < from {
            continue;
        }
        let Ok(line) = line else { break };
        let case: serde_json::Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if case.get("skip").is_some() || case.get("unsupported").is_some() {
            continue;
        }
        let _ = writeln!(out, "{}", serde_json::json!({"i": i, "start": true}));
        let _ = out.flush();
        let r = std::panic::catch_unwind(|| run_case(&case));
        let j = match r {
            Ok(Ok(c)) => serde_json::json!({ "i": i, "code": c }),
            Ok(Err(e)) => serde_json::json!({ "i": i, "error": e }),
            Err(_) => serde_json::json!({ "i": i, "panic": true }),
        };
        let _ = writeln!(out, "{j}");
        let _ = out.flush();
    }
}

fn main() {
    let t = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(real_main);
    if let Ok(h) = t {
        let _ = h.join();
    }
}
