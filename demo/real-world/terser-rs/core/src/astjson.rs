//! The JSON form of a tree, as written by `scripts/dump-ast.mjs`: the way the parser is checked
//! against Terser's (both print the same JSON) and the way the printer gets trees without a parser.
use crate::js;
use crate::kinds::{ALL_KINDS, Kind, Prop};
use crate::node::Node;
use crate::val::{Token, Val};
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use std::rc::Rc;

fn kind_by_name(name: &str) -> Option<Kind> {
    ALL_KINDS.iter().copied().find(|k| &k.name()[4..] == name)
}
fn prop_by_name(name: &str) -> Option<Prop> {
    ALL_KINDS
        .iter()
        .flat_map(|k| k.props().iter().copied())
        .find(|p| p.name() == name)
}

fn string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Object(o) => {
            let units: Option<Vec<u16>> = o
                .get("$u16")?
                .as_array()?
                .iter()
                .map(|u| u.as_u64().map(|u| u as u16))
                .collect();
            Some(js::from_units(&units?))
        }
        _ => None,
    }
}

/// A JSON value from the dump, as a property value.
pub fn val_from_json(v: &Value) -> Val {
    match v {
        Value::Null => Val::Null,
        Value::Bool(b) => Val::Bool(*b),
        Value::Number(n) => Val::Num(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => Val::str(s),
        Value::Array(a) => Val::list(a.iter().map(val_from_json).collect()),
        Value::Object(o) => {
            if o.contains_key("_") {
                Val::Node(node_from_json(v))
            } else if o.contains_key("$tok") {
                Val::Token(token_from_json(v))
            } else if o.contains_key("$u16") {
                Val::from(string(v).unwrap_or_default())
            } else if let Some(Value::String(n)) = o.get("$num") {
                Val::Num(match n.as_str() {
                    "NaN" => f64::NAN,
                    "Infinity" => f64::INFINITY,
                    "-Infinity" => f64::NEG_INFINITY,
                    _ => -0.0,
                })
            } else if o.contains_key("$undef") {
                Val::Undef
            } else if let Some(Value::Array(r)) = o.get("$regex") {
                Val::Regex(Rc::new((
                    Rc::from(string(&r[0]).unwrap_or_default().as_str()),
                    Rc::from(r[1].as_str().unwrap_or("")),
                )))
            } else if let Some(Value::String(b)) = o.get("$bigint") {
                Val::str(b)
            } else {
                Val::Undef
            }
        }
    }
}

pub fn token_from_json(v: &Value) -> Rc<Token> {
    let o = v.as_object().expect("token");
    let mut t = Token::new(
        o["$tok"].as_str().unwrap_or(""),
        o.get("value").map_or(Val::Undef, val_from_json),
        o["line"].as_u64().unwrap_or(0) as usize,
        o["col"].as_u64().unwrap_or(0) as usize,
        o["pos"].as_u64().unwrap_or(0) as usize,
        o["nlb"].as_bool().unwrap_or(false),
    );
    t.file = o.get("file").and_then(|f| f.as_str()).map(Rc::from);
    *t.quote.borrow_mut() = Rc::from(o.get("quote").and_then(|q| q.as_str()).unwrap_or(""));
    t.template_end.set(
        o.get("template_end")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    );
    for (key, cell) in [
        ("comments_before", &t.comments_before),
        ("comments_after", &t.comments_after),
    ] {
        if let Some(Value::Array(a)) = o.get(key) {
            *cell.borrow_mut() = Some(Rc::new(RefCell::new(
                a.iter().map(|c| Val::Token(token_from_json(c))).collect(),
            )));
        }
    }
    if let Some(Value::Bool(b)) = o.get("end") {
        t.end_of_line.set(*b);
    }
    Rc::new(t)
}

pub fn node_from_json(v: &Value) -> Node {
    let o = v.as_object().expect("node");
    let name = o["_"].as_str().expect("node type");
    let kind = kind_by_name(name).unwrap_or_else(|| panic!("unknown node type {name}"));
    let n = Node::new(kind, &[]);
    for (k, v) in o {
        if k == "_" {
            continue;
        }
        if k == "_annotations" {
            let a = Val::Num(v.as_f64().unwrap_or(0.0));
            if n.has(Prop::u_annotations) {
                n.set(Prop::u_annotations, a);
            } else {
                n.set_x("_annotations", a);
            }
        } else if let Some(p) = prop_by_name(k)
            && n.has(p)
        {
            n.set(p, val_from_json(v));
        }
    }
    n
}

fn f64_json(n: f64) -> Value {
    if n.is_nan() {
        json!({"$num": "NaN"})
    } else if n.is_infinite() {
        json!({"$num": if n > 0.0 { "Infinity" } else { "-Infinity" }})
    } else if n == 0.0 && n.is_sign_negative() {
        json!({"$num": "-0"})
    } else if n.fract() == 0.0 && n.abs() < 9e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

fn str_json(s: &str) -> Value {
    let units = js::units(s);
    if String::from_utf16(&units).is_ok() {
        Value::String(s.to_string())
    } else {
        json!({ "$u16": units })
    }
}

pub fn token_to_json(t: &Token) -> Value {
    let mut o = Map::new();
    o.insert("$tok".into(), json!(&*t.ty));
    o.insert("value".into(), val_to_json(&t.value));
    o.insert("line".into(), json!(t.line));
    o.insert("col".into(), json!(t.col));
    o.insert("pos".into(), json!(t.pos));
    o.insert("nlb".into(), json!(t.nlb.get()));
    o.insert("quote".into(), json!(&**t.quote.borrow()));
    o.insert(
        "file".into(),
        t.file.as_ref().map_or(Value::Null, |f| json!(&**f)),
    );
    for (key, cell) in [
        ("comments_before", &t.comments_before),
        ("comments_after", &t.comments_after),
    ] {
        let v = match &*cell.borrow() {
            Some(l) => Value::Array(
                l.borrow()
                    .iter()
                    .map(|c| match c {
                        Val::Token(c) => token_to_json(c),
                        _ => Value::Null,
                    })
                    .collect(),
            ),
            None => Value::Null,
        };
        o.insert(key.into(), v);
    }
    if t.end_of_line.get() {
        o.insert("end".into(), json!(true));
    }
    o.insert("template_end".into(), json!(t.template_end.get()));
    Value::Object(o)
}

pub fn val_to_json(v: &Val) -> Value {
    match v {
        Val::Undef => json!({"$undef": true}),
        Val::Null => Value::Null,
        Val::Bool(b) => json!(b),
        Val::Num(n) => f64_json(*n),
        Val::Str(s) => str_json(s),
        Val::Node(n) => node_to_json(n),
        Val::List(l) => Value::Array(l.borrow().iter().map(val_to_json).collect()),
        Val::Token(t) => token_to_json(t),
        Val::Regex(r) => json!({"$regex": [str_json(&r.0), &*r.1]}),
        Val::Any(_) => Value::Null,
    }
}

/// The tree in the dump's format: properties in `Kind::props()` order, `undefined` ones left out.
pub fn node_to_json(n: &Node) -> Value {
    let mut o = Map::new();
    o.insert("_".into(), json!(&n.kind().name()[4..]));
    for p in n.kind().props() {
        if SCOPE_PROPS.contains(p) {
            continue;
        }
        let v = n.get(*p);
        match p {
            Prop::start | Prop::end => {
                o.insert(
                    p.name().into(),
                    match v {
                        Val::Token(t) => token_to_json(&t),
                        _ => Value::Null,
                    },
                );
            }
            Prop::u_annotations => {
                if let Val::Num(a) = v
                    && a != 0.0
                {
                    o.insert("_annotations".into(), json!(a as u64));
                }
            }
            _ if v.is_undef() => {}
            _ => {
                o.insert(p.name().into(), val_to_json(&v));
            }
        }
    }
    if !n.has(Prop::u_annotations)
        && let Val::Num(a) = n.x("_annotations")
        && a != 0.0
    {
        o.insert("_annotations".into(), json!(a as u64));
    }
    Value::Object(o)
}

/// Properties `figure_out_scope` fills in; they form cycles, and `scripts/dump-ast.mjs` skips them too.
const SCOPE_PROPS: [Prop; 11] = [
    Prop::scope,
    Prop::parent_scope,
    Prop::thedef,
    Prop::variables,
    Prop::globals,
    Prop::enclosed,
    Prop::references,
    Prop::block_scope,
    Prop::uses_arguments,
    Prop::uses_eval,
    Prop::uses_with,
];
