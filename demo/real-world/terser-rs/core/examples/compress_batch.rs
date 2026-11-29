//! (compress_batch: like compress_run, but `--batch` keeps the key order of `options` (global_defs objects are
//! printed in it); the harness of scripts/check-coverage uses it.)
//! `compress_run '<minify options as JSON>' < input.js`: `minify(code, options)` through the Rust
//! driver; prints the code (or `ERROR: <message>`). `--batch` reads JSON lines
//! `{"code": "...", "options": {...}}` and writes one JSON line per case (`{"code"}` or
//! `{"error"}`). The JavaScript counterpart is `scripts/compress/run.mjs`.
use std::cell::RefCell;
use std::io::{Read, Write};
use std::rc::Rc;
use terser_core::jsvalue::{JsValue, Obj, json_parse};
use terser_core::minify::{Files, minify};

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
                if o.get("$undef").is_some() {
                    return JsValue::Undef;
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

fn run_one(code: &str, options: &str) -> Result<String, String> {
    run_val(code, &json_parse(options).map_err(|e| e.message)?)
}

fn run_val(code: &str, options: &JsValue) -> Result<String, String> {
    let options = untag(options);
    if std::env::var("CB_DEBUG").is_ok() {
        eprintln!("{options:?}");
    }
    let mut files = Obj::new();
    files.define("0", JsValue::str(code));
    let r = minify(
        Files::Sources(Rc::new(RefCell::new(files))),
        &options,
        false,
    );
    match r.error {
        Some(e) => Err(e.message()),
        None => Ok(r.code.unwrap_or_default()),
    }
}

fn real_main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--batch") {
        let mut input = String::new();
        let _ = std::io::stdin().read_to_string(&mut input);
        let out = std::io::stdout();
        let mut out = out.lock();
        for line in input.lines() {
            let Ok(v) = json_parse(line) else { continue };
            let code = v
                .get_prop("code")
                .ok()
                .and_then(|c| c.as_str().map(str::to_string))
                .unwrap_or_default();
            let options = v.get_prop("options").unwrap_or_default();
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_val(&code, &options).or_else(|_| {
                    // a script that does not parse (or compress) is retried as a module, and
                    // the module attempt's error is the one reported (as `run_code.mjs` does)
                    let _ = options.set_prop("module", JsValue::Bool(true));
                    run_val(&code, &options)
                })
            }));
            let j = match r {
                Ok(Ok(c)) => serde_json::json!({ "code": c }),
                Ok(Err(e)) => serde_json::json!({ "error": e }),
                Err(_) => serde_json::json!({ "panic": true }),
            };
            let _ = writeln!(out, "{j}");
            let _ = out.flush();
        }
        return;
    }
    let options = args.get(1).cloned().unwrap_or_else(|| "{}".to_string());
    let mut code = String::new();
    let _ = std::io::stdin().read_to_string(&mut code);
    match run_one(&code, &options) {
        Ok(c) => print!("{c}"),
        Err(e) => print!("ERROR: {e}"),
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
