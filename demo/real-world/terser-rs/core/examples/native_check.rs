//! `cargo run --release --example native_check -- native.json`: compares the tables of
//! native_objects.rs and `is_pure_builtin_call` with what native-objects.js gives (check/native.mjs).
use serde_json::Value;
use std::collections::HashMap;
use terser_core::astjson::node_from_json;
use terser_core::native_objects::*;
use terser_core::{Kind, Node, Prop, Val};

struct Host {
    unsafe_: bool,
    es: f64,
    undeclared: HashMap<usize, bool>,
    fn_: Lookup,
    static_fn: NestedLookup,
}
impl NativeOptions for Host {
    fn option_unsafe(&self) -> bool {
        self.unsafe_
    }
    fn option_builtins_ecma(&self) -> f64 {
        self.es
    }
}
impl BuiltinCompressor for Host {
    fn is_pure_native_fn(&self, name: &str) -> bool {
        self.fn_.does_have(name)
    }
    fn is_pure_native_static_fn(&self, g: &str, f: &str) -> bool {
        self.static_fn.does_have(g, f)
    }
    fn is_undeclared_ref(&self, node: &Node) -> bool {
        node.is(Kind::SymbolRef) && self.undeclared.get(&addr(node)).copied().unwrap_or(false)
    }
    fn fixed_value(&self, r: &Node) -> Option<Node> {
        match r.str(Prop::name).as_deref() {
            Some("n7") => Some(Node::new(Kind::Number, &[(Prop::value, Val::Num(7.0))])),
            Some("nneg") => Some(Node::new(Kind::Number, &[(Prop::value, Val::Num(-3.0))])),
            Some("arr") => Some(Node::new(
                Kind::Array,
                &[(Prop::elements, Val::list(vec![]))],
            )),
            _ => None,
        }
    }
}

/// The node's identity.
fn addr(n: &Node) -> usize {
    std::rc::Rc::as_ptr(&n.0) as usize
}

fn collect(n: &Node, path: String, out: &mut Vec<(String, Node)>) {
    out.push((path.clone(), n.clone()));
    for p in n.kind().props() {
        match n.get(*p) {
            Val::Node(c) => collect(&c, format!("{path}.{}", p.name()), out),
            Val::List(l) => {
                for (i, e) in l.borrow().iter().enumerate() {
                    if let Val::Node(c) = e {
                        collect(c, format!("{path}.{}[{i}]", p.name()), out);
                    }
                }
            }
            _ => {}
        }
    }
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_string())
        .collect()
}
fn flat(l: &Lookup) -> Vec<String> {
    l.words().iter().map(|s| s.to_string()).collect()
}
fn nested(l: &NestedLookup) -> Vec<(String, Vec<String>)> {
    l.entries()
        .iter()
        .map(|(k, p)| {
            (
                k.to_string(),
                p.words().iter().map(|s| s.to_string()).collect(),
            )
        })
        .collect()
}
fn jnested(v: &Value) -> Vec<(String, Vec<String>)> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|e| (e[0].as_str().unwrap().to_string(), strs(&e[1])))
        .collect()
}

fn main() {
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap())
            .unwrap();
    let root = node_from_json(&v["ast"]);
    let mut all = Vec::new();
    collect(&root, "$".into(), &mut all);
    let by_path: HashMap<&str, &Node> = all.iter().map(|(p, n)| (p.as_str(), n)).collect();
    let mut undeclared = HashMap::new();
    for (p, u) in v["undeclared"].as_object().unwrap() {
        undeclared.insert(addr(by_path[p.as_str()]), u.as_bool().unwrap());
    }
    let call_nodes: Vec<Node> = v["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (*by_path[p.as_str().unwrap()]).clone())
        .collect();

    let (mut tables, mut table_bad, mut lookups, mut calls, mut call_bad, mut trues) =
        (0, 0, 0, 0, 0, 0);
    let ppag: Vec<String> = pure_prop_access_globals()
        .words()
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut want: Vec<String> = strs(&v["pure_prop_access_globals"]);
    want.sort();
    println!(
        "pure_prop_access_globals: const order == JS Set order: {}; sorted set equal: {}",
        PURE_PROP_ACCESS_GLOBALS
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
            == strs(&v["pure_prop_access_globals"]),
        ppag == want
    );
    for (i, cfg) in v["configs"].as_array().unwrap().iter().enumerate() {
        let es = cfg["es"].as_f64().unwrap_or(f64::NAN);
        let o = (cfg["unsafe"].as_bool().unwrap(), es);
        struct Opts(bool, f64);
        impl NativeOptions for Opts {
            fn option_unsafe(&self) -> bool {
                self.0
            }
            fn option_builtins_ecma(&self) -> f64 {
                self.1
            }
        }
        let c = Opts(o.0, o.1);
        let t = &v["tables"][i];
        let mut check = |name: &str, ok: bool| {
            tables += 1;
            if !ok {
                table_bad += 1;
                eprintln!("TABLE MISMATCH {name} unsafe={} es={}", o.0, o.1);
            }
        };
        check(
            "pure_access_globals",
            flat(&pure_access_globals(&c)) == strs(&t["pure_access_globals"]),
        );
        check(
            "is_pure_native_fn",
            flat(&is_pure_native_fn(&c)) == strs(&t["is_pure_native_fn"]),
        );
        check(
            "is_pure_native_method",
            nested(&is_pure_native_method(&c)) == jnested(&t["is_pure_native_method"]),
        );
        check(
            "is_pure_native_static_fn",
            nested(&is_pure_native_static_fn(&c)) == jnested(&t["is_pure_native_static_fn"]),
        );
        check(
            "is_pure_native_static_property",
            nested(&is_pure_native_static_property(&c))
                == jnested(&t["is_pure_native_static_property"]),
        );
        // the does_have closures over every word and some others
        let fnl = is_pure_native_fn(&c);
        for w in strs(&t["is_pure_native_fn"])
            .iter()
            .chain(["nope".to_string()].iter())
        {
            lookups += 1;
            assert_eq!(fnl.does_have(w), strs(&t["is_pure_native_fn"]).contains(w));
        }
        let host = Host {
            unsafe_: o.0,
            es,
            undeclared: undeclared.clone(),
            fn_: fnl,
            static_fn: is_pure_native_static_fn(&c),
        };
        for (j, call) in call_nodes.iter().enumerate() {
            let got = is_pure_builtin_call(&host, call);
            calls += 1;
            trues += got as usize;
            if got != v["results"][i][j].as_bool().unwrap() {
                call_bad += 1;
                if call_bad <= 20 {
                    eprintln!("CALL MISMATCH cfg {:?} {} rust {got}", cfg, v["calls"][j]);
                }
            }
        }
    }
    println!(
        "tables compared {tables} (mismatches {table_bad}); does_have probes {lookups}; is_pure_builtin_call {calls} (true: {trues}, mismatches {call_bad})"
    );
}
