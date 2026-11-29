//! `opcheck cases.jsonl [-v]`: runs the cases of `scripts/check-coverage/covbi/opgen.mjs` (native method calls,
//! `Math.*`/`Number.*`/`Object.*`/... statics, binary operators; the expected value was computed by Node)
//! through `js_builtins::call_method`/`call_static` and `js_ops::binary_op` and compares. A case where the
//! port returns `Err` (it leaves the call alone) while Node gives a value is "unsupported" (counted per
//! method), one where the port gives a value and Node throws is a "bug", one with two different values a "diff".
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::rc::Rc;
use terser_core::js;
use terser_core::js_bigint::BigInt;
use terser_core::js_builtins::{call_method, call_static};
use terser_core::js_ops::*;

fn units_of(s: &str) -> Vec<u16> {
    (0..s.len() / 4)
        .map(|i| u16::from_str_radix(&s[i * 4..i * 4 + 4], 16).expect("units"))
        .collect()
}
fn hex_units(s: &str) -> String {
    js::units(s).iter().map(|u| format!("{u:04x}")).collect()
}
fn str_of(s: &str) -> String {
    js::from_units(&units_of(s))
}
fn num_hex(x: f64) -> String {
    if x.is_nan() {
        "7ff8000000000000".into()
    } else {
        format!("{:016x}", x.to_bits())
    }
}

fn to_ev(v: &Value) -> Ev {
    match v {
        Value::Null => Ev::Null,
        Value::Bool(b) => Ev::Bool(*b),
        Value::Object(o) => {
            if let Some(n) = o.get("n") {
                Ev::Num(f64::from_bits(
                    u64::from_str_radix(n.as_str().expect("n"), 16).expect("hex"),
                ))
            } else if let Some(s) = o.get("s") {
                Ev::string(str_of(s.as_str().expect("s")))
            } else if let Some(b) = o.get("b") {
                Ev::big(BigInt::parse(b.as_str().expect("b")).expect("big"))
            } else if o.contains_key("u") {
                Ev::Undef
            } else if o.contains_key("h") {
                Ev::Hole
            } else if let Some(g) = o.get("g") {
                Ev::Global(match g.as_str().expect("g") {
                    "Math" => "Math",
                    "Number" => "Number",
                    "String" => "String",
                    "Array" => "Array",
                    _ => "Object",
                })
            } else if let Some(a) = o.get("a") {
                Ev::array(a.as_array().expect("a").iter().map(to_ev).collect())
            } else if let Some(re) = o.get("re") {
                let re = re.as_array().expect("re");
                let src = str_of(re[0].as_str().expect("src"));
                let r = JsRegExp::new(&src, re[1].as_str().expect("flags"));
                r.last_index.set(re[2].as_f64().unwrap_or(0.0));
                Ev::Regex(Rc::new(r))
            } else if let Some(props) = o.get("o") {
                let mut obj = JsObject::default();
                for kv in props.as_array().expect("o") {
                    obj.set(Rc::from(str_of(kv[0].as_str().expect("k"))), to_ev(&kv[1]));
                }
                Ev::Object(Rc::new(std::cell::RefCell::new(obj)))
            } else {
                panic!("tag {v}")
            }
        }
        _ => panic!("tag {v}"),
    }
}

fn tag(e: &Ev) -> Value {
    match e {
        Ev::Undef => json!({"u": 1}),
        Ev::Hole => json!({"h": 1}),
        Ev::Global(g) => json!({"g": g}),
        Ev::Null => Value::Null,
        Ev::Bool(b) => json!(b),
        Ev::Num(n) => json!({"n": num_hex(*n)}),
        Ev::Str(s) => json!({"s": hex_units(s)}),
        Ev::Big(b) => json!({"b": b.to_decimal()}),
        Ev::Array(a) => json!({"a": a.borrow().iter().map(tag).collect::<Vec<_>>()}),
        Ev::Object(o) => {
            // the keys as `Object.keys` lists them
            let o = o.borrow();
            let mut ints: Vec<(usize, &(Rc<str>, Ev))> = Vec::new();
            let mut rest: Vec<&(Rc<str>, Ev)> = Vec::new();
            for p in &o.props {
                match terser_core::js_builtins::array_index(&p.0) {
                    Some(i) => ints.push((i, p)),
                    None => rest.push(p),
                }
            }
            ints.sort_by_key(|x| x.0);
            let list: Vec<Value> = ints
                .into_iter()
                .map(|x| x.1)
                .chain(rest)
                .map(|(k, v)| json!([hex_units(k), tag(v)]))
                .collect();
            json!({"o": list})
        }
        Ev::Regex(r) => {
            json!({"re": [hex_units(&regexp_source_for_display(&r.source)), r.flags.to_string(), r.last_index.get()]})
        }
        _ => json!({"skip": 1}),
    }
}

/// Expected and actual regular expressions agree when source and flags do (the `lastIndex` of a result
/// is 0 in both).
fn same(a: &Value, b: &Value) -> bool {
    if let (Some(x), Some(y)) = (a.get("re"), b.get("re")) {
        return x[0] == y[0] && x[1] == y[1];
    }
    if let (Some(Value::Array(x)), Some(Value::Array(y))) = (a.get("a"), b.get("a")) {
        return x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q));
    }
    if let (Some(Value::Array(x)), Some(Value::Array(y))) = (a.get("o"), b.get("o")) {
        return x.len() == y.len()
            && x.iter()
                .zip(y)
                .all(|(p, q)| p[0] == q[0] && same(&p[1], &q[1]));
    }
    a == b
}

fn show(v: &Value) -> String {
    match v {
        Value::Object(o) => {
            if let Some(n) = o.get("n") {
                let x =
                    f64::from_bits(u64::from_str_radix(n.as_str().unwrap_or("0"), 16).unwrap_or(0));
                format!(
                    "{}{}",
                    if x == 0.0 && x.is_sign_negative() {
                        "-0"
                    } else {
                        ""
                    },
                    if x == 0.0 && x.is_sign_negative() {
                        String::new()
                    } else {
                        format!("{x:?}")
                    }
                )
            } else if let Some(s) = o.get("s") {
                format!("{:?}", str_of(s.as_str().unwrap_or("")))
            } else if let Some(b) = o.get("b") {
                format!("{}n", b.as_str().unwrap_or(""))
            } else if o.contains_key("u") {
                "undefined".into()
            } else if o.contains_key("h") {
                "<hole>".into()
            } else if let Some(g) = o.get("g") {
                g.as_str().unwrap_or("").to_string()
            } else if let Some(a) = o.get("a") {
                format!(
                    "[{}]",
                    a.as_array().map_or(String::new(), |l| l
                        .iter()
                        .map(show)
                        .collect::<Vec<_>>()
                        .join(","))
                )
            } else if let Some(re) = o.get("re") {
                format!(
                    "/{}/{}",
                    str_of(re[0].as_str().unwrap_or("")),
                    re[1].as_str().unwrap_or("")
                )
            } else if let Some(p) = o.get("o") {
                format!(
                    "{{{}}}",
                    p.as_array().map_or(String::new(), |l| l
                        .iter()
                        .map(|kv| format!(
                            "{}:{}",
                            str_of(kv[0].as_str().unwrap_or("")),
                            show(&kv[1])
                        ))
                        .collect::<Vec<_>>()
                        .join(","))
                )
            } else if o.contains_key("throw") {
                "THROWS".into()
            } else {
                v.to_string()
            }
        }
        other => other.to_string(),
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("file");
    let verbose = std::env::args().any(|a| a == "-v");
    let text = std::fs::read_to_string(path).expect("read");
    // (cases, diff, bug, unsupported)
    let mut stats: BTreeMap<String, (u64, u64, u64, u64)> = BTreeMap::new();
    let mut shown = 0;
    for line in text.lines() {
        let c: Value = serde_json::from_str(line).expect("json");
        let k = c["k"].as_str().unwrap_or("");
        let (name, got): (String, Result<Ev, Thrown>) = match k {
            "m" => {
                let recv = to_ev(&c["recv"]);
                let args: Vec<Ev> = c["args"]
                    .as_array()
                    .expect("args")
                    .iter()
                    .map(to_ev)
                    .collect();
                let name = format!(
                    "{}.{}",
                    terser_core::js_builtins::constructor_name(&recv),
                    c["name"].as_str().unwrap_or("")
                );
                let r = call_method(&recv, c["name"].as_str().unwrap_or(""), &args);
                (name, r)
            }
            "s" => {
                let args: Vec<Ev> = c["args"]
                    .as_array()
                    .expect("args")
                    .iter()
                    .map(to_ev)
                    .collect();
                let g = c["g"].as_str().unwrap_or("");
                let n = c["name"].as_str().unwrap_or("");
                (format!("{g}.{n}"), call_static(g, n, &args))
            }
            "b" => {
                let a = to_ev(&c["a"]);
                let b = to_ev(&c["b"]);
                let op = c["op"].as_str().unwrap_or("");
                (format!("op {op}"), binary_op(op, &a, &b))
            }
            _ => continue,
        };
        let want = &c["want"];
        let e = stats.entry(name.clone()).or_default();
        e.0 += 1;
        let threw = want.get("throw").is_some();
        let outcome = match (&got, threw) {
            (Err(_), true) => None,
            (Err(_), false) => {
                e.3 += 1;
                Some("unsupported")
            }
            (Ok(_), true) => {
                e.2 += 1;
                Some("BUG (node throws)")
            }
            (Ok(v), false) => {
                if same(&tag(v), want) {
                    None
                } else {
                    e.1 += 1;
                    Some("DIFF")
                }
            }
        };
        if let Some(o) = outcome
            && ((o != "unsupported" && shown < 40) || verbose)
        {
            shown += 1;
            let args = match k {
                "b" => format!(
                    "{} {} {}",
                    show(&c["a"]),
                    c["op"].as_str().unwrap_or(""),
                    show(&c["b"])
                ),
                "m" => format!(
                    "{}.{}({})",
                    show(&c["recv"]),
                    c["name"].as_str().unwrap_or(""),
                    c["args"].as_array().map_or(String::new(), |l| l
                        .iter()
                        .map(show)
                        .collect::<Vec<_>>()
                        .join(", "))
                ),
                _ => format!(
                    "{}.{}({})",
                    c["g"].as_str().unwrap_or(""),
                    c["name"].as_str().unwrap_or(""),
                    c["args"].as_array().map_or(String::new(), |l| l
                        .iter()
                        .map(show)
                        .collect::<Vec<_>>()
                        .join(", "))
                ),
            };
            let got_s = match &got {
                Ok(v) => show(&tag(v)),
                Err(_) => "Err (left alone)".into(),
            };
            println!("{o}: {args}\n    node: {}\n    rust: {got_s}", show(want));
        }
    }
    let (mut n, mut d, mut b, mut u) = (0, 0, 0, 0);
    for (name, (cases, diff, bug, unsup)) in &stats {
        if *diff + *bug + *unsup > 0 {
            println!("{name:28} cases {cases:7} diff {diff:5} bug {bug:5} unsupported {unsup:5}");
        }
        n += cases;
        d += diff;
        b += bug;
        u += unsup;
    }
    println!("total {n} cases: {d} diff, {b} bug (node throws), {u} unsupported (left alone)");
}
