//! `cargo run --release --example size_check -- out/*.json`: compares `size::size` with the sizes
//! Terser's size.js gave for every node of a file (see check/size.mjs), in each calling mode.
use serde_json::Value;
use std::any::Any;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use terser_core::astjson::node_from_json;
use terser_core::size::{SizeCompressor, size};
use terser_core::{Kind, Node, Prop, Val};

struct Host {
    mangle: Cell<usize>, // which of the two option sets
    stack: Vec<Node>,
}
struct Unm([bool; 2]);
impl SizeCompressor for Host {
    fn has_mangle_options(&self) -> bool {
        true
    }
    fn stack(&self) -> Vec<Node> {
        self.stack.clone()
    }
    fn unmangleable(&self, thedef: &Val) -> bool {
        match thedef {
            Val::Any(a) => {
                let a: &dyn Any = &**a;
                a.downcast_ref::<Unm>()
                    .map(|u| u.0[self.mangle.get()])
                    .unwrap_or(false)
            }
            _ => false,
        }
    }
}

fn collect(n: &Node, path: String, anc: &[Node], out: &mut Vec<(String, Node, Vec<Node>)>) {
    out.push((path.clone(), n.clone(), anc.to_vec()));
    let mut a2 = anc.to_vec();
    a2.push(n.clone());
    for p in n.kind().props() {
        match n.get(*p) {
            Val::Node(c) => collect(&c, format!("{path}.{}", p.name()), &a2, out),
            Val::List(l) => {
                for (i, e) in l.borrow().iter().enumerate() {
                    if let Val::Node(c) = e {
                        collect(c, format!("{path}.{}[{i}]", p.name()), &a2, out);
                    }
                }
            }
            _ => {}
        }
    }
}

fn show(r: Result<f64, String>) -> String {
    match r {
        Ok(v) if v.is_finite() => format!("{v}"),
        Ok(v) if v.is_nan() => "NaN".into(),
        Ok(v) if v > 0.0 => "Infinity".into(),
        Ok(_) => "-Infinity".into(),
        Err(e) => format!("ERR:{e}"),
    }
}
fn want(v: &Value) -> String {
    match v {
        Value::Number(n) => format!("{}", n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        _ => "?".into(),
    }
}

fn main() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(real_main)
        .map(|h| h.join())
        .ok();
}

fn real_main() {
    let (mut files, mut compared, mut bad) = (0, BTreeMap::<String, usize>::new(), 0);
    let mut kinds_seen: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut errs = 0;
    for f in std::env::args().skip(1) {
        // the dumps nest deeper than serde_json's default limit of 128
        let text = std::fs::read_to_string(&f).unwrap();
        let mut de = serde_json::Deserializer::from_str(&text);
        de.disable_recursion_limit();
        let v: Value = de.into_iter::<Value>().next().unwrap().unwrap();
        let root = node_from_json(&v["ast"]);
        let mut all = Vec::new();
        collect(&root, "$".into(), &[], &mut all);
        files += 1;
        for (path, n, _) in &all {
            if let Some(Value::Bool(b)) = v["cpp_static"].get(path) {
                n.set_x("static", Val::Bool(*b));
            }
        }
        let host_unm = &v["unm"];
        for (path, n, _) in &all {
            if let Some(a) = host_unm.get(path)
                && n.has(Prop::thedef)
            {
                let b = |i: usize| a[i].as_bool().unwrap();
                n.set(Prop::thedef, Val::Any(Rc::new(Unm([b(0), b(1)]))));
            }
        }
        let modes: Vec<&str> = v["sizes"]
            .as_object()
            .unwrap()
            .keys()
            .map(|s| s.as_str())
            .collect();
        for mode in modes {
            let exp = &v["sizes"][mode];
            for (path, n, anc) in &all {
                let got = match mode {
                    "A" | "A2" => size(n, None, None),
                    "C" => size(n, None, Some(anc)),
                    "D" => {
                        let mut s = anc.clone();
                        s.push(n.clone());
                        size(n, None, Some(&s))
                    }
                    "B1" | "B2" => {
                        let h = Host {
                            mangle: Cell::new(if mode == "B1" { 0 } else { 1 }),
                            stack: anc.clone(),
                        };
                        size(n, Some(&h), None)
                    }
                    _ => unreachable!(),
                };
                if got.is_err() {
                    errs += 1;
                }
                let got = show(got);
                let w = want(&exp[path]);
                *compared.entry(mode.to_string()).or_default() += 1;
                *kinds_seen.entry(n.kind().name()).or_default() += 1;
                if got != w {
                    bad += 1;
                    if bad <= 25 {
                        eprintln!(
                            "MISMATCH {f} mode {mode} {path} ({}): rust {got} js {w}",
                            n.kind().name()
                        );
                    }
                }
            }
        }
    }
    println!(
        "files {files}; compared per mode {compared:?}; mismatches {bad}; rust Err results {errs}"
    );
    println!("node kinds covered: {}", kinds_seen.len());
    for k in terser_core::kinds::ALL_KINDS {
        if !kinds_seen.contains_key(k.name()) {
            print!("{} ", k.name());
        }
    }
    println!();
    let _ = Kind::Node;
}
