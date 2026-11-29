//! `jsvalue_check < ops.jsonl > out.jsonl`: runs the runtime pieces of `jsvalue.rs` (JSON.parse with
//! V8's messages, JSON.stringify, ToNumber, `|0`, Number#toString, property access errors,
//! `defaults()`, `format_object`, the name-cache map conversion) on one JSON operation per line and
//! prints one JSON result per line. `scripts/check-coverage/covcli/jsvalue_node.mjs` computes the
//! same results with Node's own JSON, Number and Terser's `defaults`, and `jsvalue_diff.py` compares.
//!
//! Values travel as JSON with one extension: `{"$undef":1}` is `undefined`.
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::rc::Rc;
use terser_core::jsvalue::{
    Defs, JsValue, Obj, Thrown, defaults, dump, format_object, json_parse, json_stringify,
    map_from_object, map_to_object, number_to_string, string_to_number, to_int32,
};

/// `{"$undef":1}` is `undefined`, anywhere inside a value read with `json_parse`.
fn untag(v: &JsValue) -> JsValue {
    match v {
        JsValue::Arr(a) => JsValue::arr(a.borrow().iter().map(untag).collect()),
        JsValue::Obj(o) => {
            let o = o.borrow();
            let entries = o.entries();
            if entries.len() == 1 && &*entries[0].0 == "$undef" {
                return JsValue::Undef;
            }
            let mut n = Obj::new();
            for (k, x) in entries {
                n.define(&k, untag(&x));
            }
            JsValue::obj(n)
        }
        other => other.clone(),
    }
}

fn field(line: &JsValue, k: &str) -> JsValue {
    line.get_prop(k).unwrap_or(JsValue::Undef)
}

fn from_tagged(v: &JsValue) -> JsValue {
    untag(v)
}

fn d(v: &JsValue) -> String {
    dump(v, &|_| String::new())
}

fn err(t: &Thrown) -> Value {
    json!({"err": [t.name, t.message]})
}

fn defs_from(v: &JsValue) -> Defs {
    let mut out: Vec<(&'static str, JsValue)> = Vec::new();
    if let JsValue::Obj(m) = v {
        for (k, x) in m.borrow().entries() {
            let k: &'static str = Box::leak(k.to_string().into_boxed_str());
            out.push((k, untag(&x)));
        }
    }
    Rc::new(out)
}

fn op(line: &JsValue) -> Value {
    let get = |k: &str| field(line, k);
    let text = |k: &str| get(k).as_str().unwrap_or("").to_string();
    match text("op").as_str() {
        "parse" => {
            let text = text("text");
            match json_parse(&text) {
                Ok(v) => {
                    json!({"ok": d(&v), "min": json_stringify(&v, 0), "ind": json_stringify(&v, 4)})
                }
                Err(t) => err(&t),
            }
        }
        "num" => {
            let s = text("text");
            let n = string_to_number(&s);
            json!({"num": number_to_string(n), "i32": to_int32(n)})
        }
        "numstr" => {
            let bits = u64::from_str_radix(text("bits").as_str(), 16).unwrap_or(0);
            let x = f64::from_bits(bits);
            json!({"str": number_to_string(x), "i32": to_int32(x), "json": json_stringify(&JsValue::Num(x), 0)})
        }
        "val" => {
            let v = from_tagged(&get("v"));
            let t = |r: Result<String, Thrown>| {
                r.unwrap_or_else(|e| format!("THROWS {}: {}", e.name, e.message))
            };
            json!({
                "str": t(v.try_to_js_string()),
                "num": t(v.try_to_number().map(number_to_string)),
                "i32": match v.try_to_int32() { Ok(n) => json!(n), Err(e) => json!(format!("THROWS {}: {}", e.name, e.message)) },
                "typeof": v.type_of(),
                "truthy": v.truthy(),
                "keys": v.own_keys().iter().map(|k| k.to_string()).collect::<Vec<_>>(),
                "json": json_stringify(&v, 2),
                "dump": d(&v),
            })
        }
        "get" => {
            let v = from_tagged(&get("v"));
            let key = text("key");
            match v.get_prop(&key) {
                Ok(x) => json!({"ok": d(&x)}),
                Err(t) => err(&t),
            }
        }
        "set" => {
            let v = from_tagged(&get("v"));
            let key = text("key");
            let val = from_tagged(&get("val"));
            match v.set_prop(&key, val) {
                Ok(()) => json!({"ok": d(&v)}),
                Err(t) => err(&t),
            }
        }
        "has_delete" => {
            let v = from_tagged(&get("v"));
            let key = text("key");
            let has = v.has_prop(&key);
            v.delete_prop(&key);
            json!({"has": has, "after": d(&v)})
        }
        "defaults" => {
            let args = from_tagged(&get("args"));
            let defs = defs_from(&get("defs"));
            let croak = get("croak").truthy();
            match defaults(&args, &defs, croak) {
                Ok(r) => json!({"ok": d(&r)}),
                Err(t) => {
                    json!({"err": [t.name, t.message], "defs": t.defs.as_ref().map(|x| x.iter().map(|(k, _)| k.to_string()).collect::<Vec<_>>())})
                }
            }
        }
        "fmt" => {
            let defs = defs_from(&get("defs"));
            json!({"fmt": format_object(&defs)})
        }
        "map" => {
            let obj = from_tagged(&get("obj"));
            let m = map_from_object(&obj);
            let back = map_to_object(&m);
            json!({"map": d(&m), "back": d(&back)})
        }
        _ => json!({"err": ["?", "unknown op"]}),
    }
}

fn main() {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.is_empty() {
            continue;
        }
        let v = match json_parse(&line) {
            Ok(v) => v,
            Err(t) => {
                let _ = writeln!(out, "{}", json!({"err": [t.name, t.message]}));
                continue;
            }
        };
        let r = op(&v);
        let _ = writeln!(out, "{}", serde_json::to_string(&r).unwrap_or_default());
    }
}
