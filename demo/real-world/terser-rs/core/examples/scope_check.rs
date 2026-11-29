//! `cargo run --release --example scope_check <workdir>`: for every file of `<workdir>/manifest.json`
//! and every combination of `<workdir>/combos.json`, runs `figure_out_scope` / `mangle_names` /
//! `compute_char_frequency` / `expand_names` on the AST dump and writes the canonical scope dump to
//! `<id>.<flavor>.rs.json` (the same format `js/run-js.mjs` writes to `.js.json`).
#![allow(clippy::mutable_key_type)]
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use terser_core::astload::node_from_json_annotated as node_from_json;
use terser_core::scope::*;
use terser_core::walk::{Ret, TreeWalker};
use terser_core::{Kind, Node, Prop, Val};

const U: &str = "__u__";

fn walk_nodes(top: &Node) -> Vec<Node> {
    let mut tw = TreeWalker::new(Vec::<Node>::new(), |tw, n, _d| {
        tw.user.push(n.clone());
        Ret::Continue
    });
    top.walk(&mut tw);
    tw.user
}

struct Canon {
    idx: HashMap<Node, usize>,
    scope_label: HashMap<Node, String>,
}

fn name_str(v: &Val) -> String {
    match v {
        Val::Str(s) => s.to_string(),
        Val::Undef | Val::Null => String::new(),
        _ => "[object Object]".to_string(),
    }
}

impl Canon {
    fn lab(&self, v: &Val) -> Value {
        match v {
            Val::Undef => json!(U),
            Val::Null => Value::Null,
            Val::Node(n) => json!(
                self.scope_label
                    .get(n)
                    .cloned()
                    .unwrap_or_else(|| "?".into())
            ),
            _ => json!("?"),
        }
    }
    fn node_ref(&self, n: &Node) -> Value {
        match self.idx.get(n) {
            Some(i) => json!(i),
            None => json!(format!(
                "x:{}:{}",
                &n.kind().name()[4..],
                name_str(&n.get(Prop::name))
            )),
        }
    }
    fn reference(&self, v: &Val) -> Value {
        match v {
            Val::Undef => json!(U),
            Val::Null => Value::Null,
            Val::Node(n) => self.node_ref(n),
            Val::Str(s) => json!(&**s),
            Val::Bool(b) => json!(b),
            Val::Num(n) => json!(n),
            _ => json!("?"),
        }
    }
    fn fix(&self, v: &Val) -> Value {
        match v {
            Val::Undef => json!(U),
            Val::Null => Value::Null,
            Val::Bool(b) => json!(b),
            Val::Num(n) => json!(n),
            Val::Str(s) => json!(&**s),
            Val::Node(n) => self.node_ref(n),
            _ => json!("?"),
        }
    }
    fn dd(&self, d: &Def) -> Value {
        let d = d.borrow();
        let fixed = match &d.fixed {
            Fixed::False => json!(false),
            Fixed::Null => Value::Null,
            Fixed::Undefined => json!(U),
            Fixed::Node(n) => self.node_ref(n),
            Fixed::Func(_) => json!("fn"),
        };
        let single_use = match d.single_use {
            SingleUse::False => json!(false),
            SingleUse::Undefined => json!(U),
            SingleUse::True => json!(true),
            SingleUse::M => json!("m"),
        };
        json!({
            "id": d.id, "name": &*d.name,
            "orig": d.orig.iter().map(|n| self.node_ref(n)).collect::<Vec<_>>(),
            "refs": d.references.iter().map(|n| self.node_ref(n)).collect::<Vec<_>>(),
            "global": d.global, "undeclared": d.undeclared, "export": d.export,
            "scope": self.lab(&Val::Node(d.scope.clone())),
            "mangled": d.mangled_name.as_ref().map_or(Value::Null, |m| json!(&**m)),
            "init": self.fix(&d.init), "fixed": fixed,
            "eliminated": d.eliminated, "assignments": d.assignments, "replaced": d.replaced,
            "escaped": d.escaped, "recursive_refs": d.recursive_refs, "single_use": single_use,
            "chained": d.chained, "direct_access": d.direct_access,
            "should_replace": self.fix(&d.should_replace),
        })
    }
    fn map(&self, m: &Option<Variables>) -> Value {
        match m {
            Some(m) => Value::Array(
                m.borrow()
                    .iter()
                    .map(|(k, d)| json!([&**k, self.dd(d)]))
                    .collect(),
            ),
            None => json!(U),
        }
    }
    fn ds(&self, s: &Node) -> Value {
        let mut o = json!({
            "parent": self.lab(&s.get(Prop::parent_scope)),
            "vars": self.map(&s.variables()),
            "enclosed": s.enclosed().map_or(json!(U), |e| Value::Array(e.borrow().iter().map(|d| json!(d.borrow().id)).collect())),
            "uses_with": self.fix(&s.get(Prop::uses_with)),
            "uses_eval": self.fix(&s.get(Prop::uses_eval)),
            "uses_arguments": self.fix(&s.get(Prop::uses_arguments)),
            "screwy": self.fix(&s.get(Prop::screwy_argnames_scope)),
            "cname": self.fix(&s.get(Prop::cname)),
            "bs": s.x("_block_scope").truthy(),
        });
        if s.is(Kind::Toplevel) {
            o["globals"] = self.map(&s.globals());
        }
        o
    }
}

fn canon(top: &Node) -> Value {
    let nodes = walk_nodes(top);
    let mut c = Canon {
        idx: HashMap::new(),
        scope_label: HashMap::new(),
    };
    for (i, n) in nodes.iter().enumerate() {
        c.idx.insert(n.clone(), i);
    }
    for (i, n) in nodes.iter().enumerate() {
        if n.is(Kind::Scope) {
            c.scope_label.insert(n.clone(), format!("s{i}"));
        }
        if let Val::Node(b) = n.get(Prop::block_scope)
            && b.is(Kind::Scope)
            && !c.scope_label.contains_key(&b)
        {
            c.scope_label.insert(b, format!("b{i}"));
        }
    }
    let mut recs = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        let mut r = serde_json::Map::new();
        if n.is(Kind::Scope) {
            r.insert("s".into(), c.ds(n));
        }
        if let Val::Node(b) = n.get(Prop::block_scope)
            && b.is(Kind::Scope)
        {
            r.insert("b".into(), c.ds(&b));
        }
        if n.is(Kind::Symbol) {
            let td = n.get(Prop::thedef);
            let def = match val_def(&td) {
                Some(d) => json!(d.borrow().id),
                None => c.reference(&td),
            };
            let mut y = json!({"name": c.fix(&n.get(Prop::name)), "scope": c.lab(&n.get(Prop::scope)), "def": def});
            if n.is(Kind::Label) {
                let refs = match n.get(Prop::references) {
                    Val::List(l) => {
                        Value::Array(l.borrow().iter().map(|v| c.reference(v)).collect())
                    }
                    _ => json!(U),
                };
                y["refs"] = refs;
                y["mangled"] = c.fix(&n.x("mangled_name"));
            }
            r.insert("y".into(), y);
        }
        if !r.is_empty() {
            recs.push(json!([i, &n.kind().name()[4..], Value::Object(r)]));
        }
    }
    Value::Array(recs)
}

struct Rec {
    inner: Rc<Base54>,
    log: RefCell<Vec<Value>>,
}
impl NthIdentifier for Rec {
    fn get(&self, n: i64) -> String {
        self.inner.get(n)
    }
    fn has_frequency(&self) -> bool {
        true
    }
    fn reset(&self) {
        self.inner.reset()
    }
    fn sort(&self) {
        self.inner.sort()
    }
    fn consider(&self, s: &str, d: i64) {
        self.log
            .borrow_mut()
            .push(json!([if d == 1 { "<TEXT>" } else { s }, d]));
        self.inner.consider(s, d)
    }
}

/// `{ get: (n) => "q" + n }`: an `nth_identifier` that does not learn from the text.
struct Custom;
impl NthIdentifier for Custom {
    fn get(&self, n: i64) -> String {
        format!("q{n}")
    }
}

fn keep(v: &Value) -> KeepName {
    match v {
        Value::Bool(true) => KeepName::True,
        Value::String(s) => {
            let prefix = s.trim_start_matches("re:^").to_string();
            KeepName::Regex(Rc::new(move |n: &str| n.starts_with(&prefix)))
        }
        _ => KeepName::False,
    }
}

fn mangle_options(m: &Value) -> (MangleOptions, Option<PropCache>) {
    let b = |k: &str| m.get(k).and_then(Value::as_bool).unwrap_or(false);
    let mut o = MangleOptions {
        eval: b("eval"),
        ie8: b("ie8"),
        safari10: b("safari10"),
        module: b("module"),
        toplevel: b("toplevel"),
        properties: b("properties"),
        keep_fnames: m.get("keep_fnames").map_or(KeepName::False, keep),
        keep_classnames: m.get("keep_classnames").map_or(KeepName::False, keep),
        ..Default::default()
    };
    if let Some(Value::Array(r)) = m.get("reserved") {
        o.reserved = r.iter().filter_map(|x| x.as_str()).map(Rc::from).collect();
    }
    if m.get("nth").and_then(Value::as_str) == Some("custom") {
        o.nth_identifier = Rc::new(Custom);
    }
    let mut cache = None;
    if let Some(c) = m.get("cache") {
        if let Some(Value::Array(p)) = c.get("props") {
            let props: PropCache = Rc::new(RefCell::new(OMap::new()));
            for kv in p {
                props.borrow_mut().set(
                    kv[0].as_str().unwrap_or(""),
                    Rc::from(kv[1].as_str().unwrap_or("")),
                );
            }
            o.cache = Some(Cache {
                props: Some(props.clone()),
            });
            cache = Some(props);
        } else {
            // `cache: {}`: a cache without `props`
            o.cache = Some(Cache { props: None });
        }
    }
    (o, cache)
}

pub fn run_combo(ast: &Value, events: &Value, combo: &Value) -> Value {
    SymbolDef::reset_ids();
    let b54 = base54();
    b54.reset();
    b54.sort();
    let top = node_from_json(ast);
    let mut out = serde_json::Map::new();
    let res: Result<(), JsError> = (|| {
        if let Some(s) = combo.get("scope") {
            let g = |k: &str| s.get(k).and_then(Value::as_bool).unwrap_or(false);
            top.figure_out_scope(
                &ScopeOptions {
                    ie8: g("ie8"),
                    safari10: g("safari10"),
                    module: g("module"),
                },
                None,
                None,
            )?;
        }
        if let Some(sub) = combo.get("sub").and_then(Value::as_str) {
            if combo.get("scope").is_none() {
                top.figure_out_scope(&ScopeOptions::default(), None, None)?;
            }
            if let Some(lam) = walk_nodes(&top).into_iter().find(|n| n.is(Kind::Lambda)) {
                let parent = lam.node(Prop::parent_scope);
                if sub == "ok" {
                    lam.figure_out_scope(&ScopeOptions::default(), parent.as_ref(), Some(&top))?;
                } else {
                    lam.figure_out_scope(&ScopeOptions::default(), None, None)?;
                }
            }
        }
        if let Some(m) = combo.get("mangle") {
            let (mut o, cache) = mangle_options(m);
            let g = |k: &str| m.get(k).and_then(Value::as_bool).unwrap_or(false);
            top.figure_out_scope(
                &ScopeOptions {
                    ie8: g("ie8"),
                    safari10: g("safari10"),
                    module: g("module"),
                },
                None,
                None,
            )?;
            let chars = |out: &mut serde_json::Map<String, Value>| {
                out.insert(
                    "chars".into(),
                    Value::Array((0..200).map(|i| json!(b54.get(i))).collect()),
                );
            };
            if combo
                .get("expand")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                top.expand_names(&o);
                chars(&mut out);
            } else {
                if combo.get("cf").and_then(Value::as_bool).unwrap_or(false) {
                    let rec = Rc::new(Rec {
                        inner: b54.clone(),
                        log: RefCell::new(Vec::new()),
                    });
                    // a custom `nth_identifier` (only `get`) is not replaced: compute_char_frequency leaves it alone
                    let custom = m.get("nth").and_then(Value::as_str) == Some("custom");
                    if !custom {
                        o.nth_identifier = rec.clone();
                    }
                    let nodes = walk_nodes(&top);
                    let text = events["text"].as_str().unwrap_or("").to_string();
                    let hooks: Vec<i64> = events["hooks"]
                        .as_array()
                        .map(|a| a.iter().filter_map(Value::as_i64).collect())
                        .unwrap_or_default();
                    top.compute_char_frequency(&o, |hook| {
                        for h in &hooks {
                            if *h >= 0 {
                                hook(&nodes[*h as usize]);
                            }
                        }
                        text
                    });
                    out.insert("consider".into(), Value::Array(rec.log.borrow().clone()));
                }
                top.mangle_names(&o);
                chars(&mut out);
            }
            if let Some(c) = cache {
                out.insert(
                    "cache".into(),
                    Value::Array(
                        c.borrow()
                            .iter()
                            .map(|(k, v)| json!([&**k, &**v]))
                            .collect(),
                    ),
                );
            }
        }
        out.insert("dump".into(), canon(&top));
        Ok(())
    })();
    if let Err(e) = res {
        out.clear();
        let (kind, message) = match &e {
            JsError::Error(m) => ("Error", m.clone()),
            JsError::TypeError(m) => ("TypeError", m.clone()),
            JsError::Parse { message, .. } => ("SyntaxError", message.clone()),
        };
        out.insert(
            "error".into(),
            json!({"kind": kind, "message": message, "str": e.to_string()}),
        );
    }
    Value::Object(out)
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
    let combos = read(&format!("{w}/combos.json"));
    for e in manifest.as_array().into_iter().flatten() {
        let id = e["id"].as_str().unwrap_or("");
        if only.as_ref().is_some_and(|o| !id.contains(o.as_str())) {
            continue;
        }
        for fl in e["flavors"].as_array().into_iter().flatten() {
            let fl = fl.as_str().unwrap_or("s");
            let ast = read(&format!("{w}/{id}.{fl}.ast.json"));
            let events = read(&format!("{w}/{id}.{fl}.events.json"));
            let js = read(&format!("{w}/{id}.{fl}.js.json"));
            let mut results = serde_json::Map::new();
            for c in combos.as_array().into_iter().flatten() {
                let name = c["name"].as_str().unwrap_or("");
                if js.get(name).is_none() {
                    continue;
                }
                results.insert(name.to_string(), run_combo(&ast, &events, c));
            }
            std::fs::write(
                format!("{w}/{id}.{fl}.rs.json"),
                Value::Object(results).to_string(),
            )
            .ok();
        }
    }
}
