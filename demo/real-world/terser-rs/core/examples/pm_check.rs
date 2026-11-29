//! `cargo run --release --example pm_check <workdir>`: `lib/propmangle.js` on the AST dumps of
//! `<workdir>` (see `js/run-pm.mjs`); writes `<id>.<flavor>.rspm.json`.
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;
use terser_core::astload::node_from_json_annotated;
use terser_core::propmangle::*;
use terser_core::scope::*;
use terser_core::walk::{Ret, TreeWalker, annotations};
use terser_core::{Node, Prop, Val};

fn walk_nodes(top: &Node) -> Vec<Node> {
    let mut tw = TreeWalker::new(Vec::<Node>::new(), |tw, n, _d| {
        tw.user.push(n.clone());
        Ret::Continue
    });
    top.walk(&mut tw);
    tw.user
}

fn sig(tree: &Node) -> Value {
    let mut out = Vec::new();
    for n in walk_nodes(tree) {
        let mut props: Vec<Prop> = n.kind().props().to_vec();
        props.sort_by_key(|p| p.name());
        let mut parts = Vec::new();
        for p in props {
            if p == Prop::u_annotations {
                continue;
            }
            if let Val::Str(s) = n.get(p) {
                parts.push(format!("{}={}", p.name(), s));
            }
        }
        let a = annotations(&n);
        if a != 0 {
            parts.push(format!("_annotations={a}"));
        }
        out.push(json!(format!(
            "{}|{}",
            &n.kind().name()[4..],
            parts.join("|")
        )));
    }
    Value::Array(out)
}

pub fn run(ast: &Value, c: &Value) -> Value {
    SymbolDef::reset_ids();
    let b = base54();
    b.reset();
    b.sort();
    let tree = node_from_json_annotated(ast);
    let mut out = serde_json::Map::new();
    let res: Result<(), JsError> = (|| {
        if let Err(e) = tree.figure_out_scope(&ScopeOptions::default(), None, None) {
            let m = match e {
                JsError::Error(m) | JsError::TypeError(m) => m,
                JsError::Parse { message, .. } => message,
            };
            out.insert("scope_error".into(), json!(m));
        }
        if c["mangle"].as_bool().unwrap_or(false) {
            tree.mangle_names(&MangleOptions {
                toplevel: true,
                ..Default::default()
            });
        }
        match c["op"].as_str().unwrap_or("") {
            "mp" => {
                let o = &c["o"];
                let mut opts = PropOptions::default();
                let g = |k: &str| o.get(k).and_then(Value::as_bool).unwrap_or(false);
                opts.builtins = g("builtins");
                opts.keep_quoted = g("keep_quoted");
                opts.only_cache = g("only_cache");
                opts.undeclared = g("undeclared");
                opts.only_annotated = g("only_annotated");
                opts.debug = match o.get("debug") {
                    Some(Value::Bool(true)) => Debug::True,
                    Some(Value::String(s)) => Debug::Suffix(s.clone()),
                    _ => Debug::False,
                };
                if let Some(Value::String(r)) = o.get("regex") {
                    let pat = r.trim_start_matches("re:").to_string();
                    opts.regex = Some(match pat.strip_prefix('^') {
                        Some(p) => {
                            let p = p.to_string();
                            Rc::new(move |n: &str| n.starts_with(&p))
                        }
                        None => Rc::new(move |n: &str| n.contains(&pat)),
                    });
                }
                if let Some(Value::Array(rs)) = o.get("reserved") {
                    opts.reserved = rs.iter().filter_map(|x| x.as_str()).map(Rc::from).collect();
                }
                let cache: PropCache = Rc::new(RefCell::new(OMap::new()));
                if let Some(Value::Array(p)) = o.get("cache") {
                    for kv in p {
                        cache.borrow_mut().set(
                            kv[0].as_str().unwrap_or(""),
                            Rc::from(kv[1].as_str().unwrap_or("")),
                        );
                    }
                }
                opts.cache = Some(cache.clone());
                if c["printer"].as_bool().unwrap_or(false) {
                    // the printer reads `def.mangled_name` through this hook
                    terser_core::deps::install_definition_hook();
                    opts.print_to_string =
                        Some(Rc::new(terser_core::compress::utils::print_to_string));
                }
                if o.get("nth").and_then(Value::as_str) == Some("custom") {
                    opts.nth_identifier = Rc::new(Custom);
                }
                mangle_properties(&tree, &opts, None)?;
                out.insert(
                    "cache".into(),
                    Value::Array(
                        cache
                            .borrow()
                            .iter()
                            .map(|(k, v)| json!([&**k, &**v]))
                            .collect(),
                    ),
                );
            }
            "rq" => {
                let mut r = Vec::new();
                reserve_quoted_keys(&tree, &mut r);
                out.insert(
                    "rq".into(),
                    json!(r.iter().map(|s| &**s).collect::<Vec<_>>()),
                );
            }
            "priv" => {
                mangle_private_properties(&tree, &MangleOptions::default());
            }
            "annot" => {
                let mut a: Vec<String> = find_annotated_props(&tree)
                    .iter()
                    .map(|s| s.to_string())
                    .collect();
                a.sort();
                out.insert("annot".into(), json!(a));
            }
            _ => {}
        }
        out.insert("sig".into(), sig(&tree));
        Ok(())
    })();
    if let Err(e) = res {
        let (kind, message) = match e {
            JsError::Error(m) => ("Error", m),
            JsError::TypeError(m) => ("TypeError", m),
            JsError::Parse { message, .. } => ("SyntaxError", message),
        };
        out.remove("sig");
        out.remove("cache");
        out.insert("error".into(), json!({"kind": kind, "message": message}));
    }
    Value::Object(out)
}

/// `{ get: (n) => "q" + n }`.
struct Custom;
impl terser_core::scope::NthIdentifier for Custom {
    fn get(&self, n: i64) -> String {
        format!("q{n}")
    }
}

/// The JSON text of a value, a lone surrogate (the crate stores one as U+10D800..U+10DFFF) written as the
/// `\udXXX` escape JavaScript's `JSON.stringify` writes, so that Node reads the same string back.
fn json_text(v: &Value) -> String {
    let mut out = String::new();
    for c in v.to_string().chars() {
        let cp = c as u32;
        if (0x10D800..0x10E000).contains(&cp) {
            out.push_str(&format!("\\u{:04x}", cp - 0x10D800 + 0xD800));
        } else {
            out.push(c);
        }
    }
    out
}

fn main() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(real_main)
        .map(|h| h.join())
        .ok();
}

fn real_main() {
    let w = std::env::args().nth(1).unwrap_or_default();
    let only = std::env::args().nth(2);
    let read = |p: &str| -> Value {
        // the dumps nest deeper than serde_json's default limit of 128
        let text = std::fs::read_to_string(p).unwrap_or_default();
        let mut de = serde_json::Deserializer::from_str(&text);
        de.disable_recursion_limit();
        de.into_iter::<Value>()
            .next()
            .and_then(Result::ok)
            .unwrap_or(Value::Null)
    };
    let manifest = read(&format!("{w}/manifest.json"));
    let combos = read(&format!("{w}/pm-combos.json"));
    for e in manifest.as_array().into_iter().flatten() {
        let id = e["id"].as_str().unwrap_or("");
        if only.as_ref().is_some_and(|o| !id.contains(o.as_str())) {
            continue;
        }
        for fl in e["flavors"].as_array().into_iter().flatten() {
            let fl = fl.as_str().unwrap_or("s");
            let ast = read(&format!("{w}/{id}.{fl}.ast.json"));
            let mut results = serde_json::Map::new();
            for c in combos.as_array().into_iter().flatten() {
                results.insert(c["name"].as_str().unwrap_or("").to_string(), run(&ast, c));
            }
            std::fs::write(
                format!("{w}/{id}.{fl}.rspm.json"),
                json_text(&Value::Object(results)),
            )
            .ok();
        }
    }
}
