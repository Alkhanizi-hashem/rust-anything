//! Parse-tree nodes: acorn's `Node` objects (a type, offsets, a location and whatever fields the
//! parser assigns), kept mutable because acorn rewrites nodes in place (`toAssignable` turns an
//! `ObjectExpression` into an `ObjectPattern`), then converted to [`JsValue`] objects.
use crate::jsvalue::{JsValue, Obj};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// A `{line, column}` position (lines from 1, columns from 0, in UTF-16 units).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pos {
    pub line: usize,
    pub column: usize,
}

/// A value stored on a node.
#[derive(Clone, Debug)]
pub enum F {
    Null,
    Bool(bool),
    Num(f64),
    Str(Rc<str>),
    Node(N),
    /// An array of nodes; `None` is a hole (`[a, , b]`).
    List(Vec<Option<N>>),
    /// `node.regex`: `{pattern, flags}`.
    RegexInfo(Rc<str>, Rc<str>),
    /// The `RegExp` object of a regular expression literal's `value`.
    RegExp(Rc<str>, Rc<str>),
    /// A template element's `value`: `{raw, cooked}`; `cooked` is `null` for a bad escape.
    Template(Rc<str>, Option<Rc<str>>),
    /// The `BigInt` value of a bigint literal (JSON has no BigInt: it prints as `null`).
    BigInt,
}

#[derive(Debug)]
pub struct Node {
    pub ty: &'static str,
    pub start: usize,
    pub end: usize,
    /// `loc` when the parser keeps locations: start, end, and the `source` name.
    pub loc: Option<Loc>,
    pub fields: Vec<(&'static str, F)>,
}

#[derive(Clone, Debug)]
pub struct Loc {
    pub start: Pos,
    pub end: Pos,
    pub source: Option<Rc<str>>,
}

/// A shared, mutable node.
#[derive(Clone, Debug)]
pub struct N(pub Rc<RefCell<Node>>);

impl N {
    pub fn new(start: usize, loc: Option<Loc>) -> N {
        N(Rc::new(RefCell::new(Node {
            ty: "",
            start,
            end: 0,
            loc,
            fields: Vec::new(),
        })))
    }
    pub fn ty(&self) -> &'static str {
        self.0.borrow().ty
    }
    pub fn is(&self, ty: &str) -> bool {
        self.0.borrow().ty == ty
    }
    pub fn start(&self) -> usize {
        self.0.borrow().start
    }
    pub fn end(&self) -> usize {
        self.0.borrow().end
    }
    pub fn loc_start(&self) -> Option<Pos> {
        self.0.borrow().loc.as_ref().map(|l| l.start)
    }
    pub fn same(&self, other: &N) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
    pub fn set_ty(&self, ty: &'static str) {
        self.0.borrow_mut().ty = ty;
    }
    pub fn set(&self, k: &'static str, v: F) {
        let mut n = self.0.borrow_mut();
        if let Some(slot) = n.fields.iter_mut().find(|(name, _)| *name == k) {
            slot.1 = v;
        } else {
            n.fields.push((k, v));
        }
    }
    pub fn set_node(&self, k: &'static str, v: &N) {
        self.set(k, F::Node(v.clone()));
    }
    pub fn set_opt(&self, k: &'static str, v: Option<N>) {
        self.set(k, v.map_or(F::Null, F::Node));
    }
    pub fn set_bool(&self, k: &'static str, v: bool) {
        self.set(k, F::Bool(v));
    }
    pub fn set_str(&self, k: &'static str, v: &str) {
        self.set(k, F::Str(Rc::from(v)));
    }
    pub fn remove(&self, k: &str) {
        self.0.borrow_mut().fields.retain(|(name, _)| *name != k);
    }
    pub fn has(&self, k: &str) -> bool {
        self.0.borrow().fields.iter().any(|(name, _)| *name == k)
    }
    fn with<T>(&self, k: &str, f: impl FnOnce(Option<&F>) -> T) -> T {
        let n = self.0.borrow();
        f(n.fields.iter().find(|(name, _)| *name == k).map(|(_, v)| v))
    }
    /// A child node (`None` when the field is missing, `null` or not a node).
    pub fn node(&self, k: &str) -> Option<N> {
        self.with(k, |v| match v {
            Some(F::Node(n)) => Some(n.clone()),
            _ => None,
        })
    }
    pub fn str(&self, k: &str) -> Option<Rc<str>> {
        self.with(k, |v| match v {
            Some(F::Str(s)) => Some(s.clone()),
            _ => None,
        })
    }
    pub fn flag(&self, k: &str) -> bool {
        self.with(k, |v| matches!(v, Some(F::Bool(true))))
    }
    /// Whether the field is missing or `null` (`x == null` in JavaScript).
    pub fn is_nullish(&self, k: &str) -> bool {
        self.with(k, |v| matches!(v, None | Some(F::Null)))
    }
    pub fn num(&self, k: &str) -> Option<f64> {
        self.with(k, |v| match v {
            Some(F::Num(n)) => Some(*n),
            _ => None,
        })
    }
    pub fn list(&self, k: &str) -> Vec<Option<N>> {
        self.with(k, |v| match v {
            Some(F::List(l)) => l.clone(),
            _ => Vec::new(),
        })
    }
    pub fn list_len(&self, k: &str) -> usize {
        self.with(k, |v| match v {
            Some(F::List(l)) => l.len(),
            _ => 0,
        })
    }
    pub fn list_get(&self, k: &str, i: usize) -> Option<N> {
        self.with(k, |v| match v {
            Some(F::List(l)) => l.get(i).cloned().flatten(),
            _ => None,
        })
    }
    pub fn list_push(&self, k: &'static str, item: Option<N>) {
        let mut n = self.0.borrow_mut();
        if let Some((_, F::List(l))) = n.fields.iter_mut().find(|(name, _)| *name == k) {
            l.push(item);
        } else {
            n.fields.push((k, F::List(vec![item])));
        }
    }
    /// `node.name` of an identifier-like node, `node.value` of a string literal is [`N::lit_str`].
    pub fn name(&self) -> Option<Rc<str>> {
        self.str("name")
    }
    /// `node.value` when it is a string.
    pub fn lit_str(&self) -> Option<Rc<str>> {
        self.str("value")
    }
    /// `copyNode`: a new node with the same type, offsets, location and fields.
    pub fn copy(&self) -> N {
        let n = self.0.borrow();
        N(Rc::new(RefCell::new(Node {
            ty: n.ty,
            start: n.start,
            end: n.end,
            loc: n.loc.clone(),
            fields: n.fields.clone(),
        })))
    }
}

/// Settings of the conversion to objects.
pub struct ToJs {
    pub ranges: bool,
}

fn pos_obj(p: Pos) -> JsValue {
    let mut o = Obj::new();
    o.define("line", JsValue::Num(p.line as f64));
    o.define("column", JsValue::Num(p.column as f64));
    JsValue::obj(o)
}

impl N {
    /// The tree as plain objects, as `acorn.parse` returns it.
    pub fn to_js(&self, cfg: &ToJs) -> JsValue {
        let mut memo: HashMap<*const RefCell<Node>, JsValue> = HashMap::new();
        convert(self, cfg, &mut memo)
    }
}

fn convert_field(f: &F, cfg: &ToJs, memo: &mut HashMap<*const RefCell<Node>, JsValue>) -> JsValue {
    match f {
        F::Null | F::BigInt => JsValue::Null,
        F::Bool(b) => JsValue::Bool(*b),
        F::Num(n) => JsValue::Num(*n),
        F::Str(s) => JsValue::Str(s.clone()),
        F::Node(n) => convert(n, cfg, memo),
        F::List(l) => JsValue::arr(
            l.iter()
                .map(|n| match n {
                    Some(n) => convert(n, cfg, memo),
                    None => JsValue::Null,
                })
                .collect(),
        ),
        F::RegexInfo(p, fl) => {
            let mut o = Obj::new();
            o.define("pattern", JsValue::Str(p.clone()));
            o.define("flags", JsValue::Str(fl.clone()));
            JsValue::obj(o)
        }
        F::RegExp(p, fl) => JsValue::Regex(Rc::new((p.to_string(), fl.to_string()))),
        F::Template(raw, cooked) => {
            let mut o = Obj::new();
            o.define("raw", JsValue::Str(raw.clone()));
            o.define(
                "cooked",
                cooked
                    .as_ref()
                    .map_or(JsValue::Null, |c| JsValue::Str(c.clone())),
            );
            JsValue::obj(o)
        }
    }
}

fn convert(n: &N, cfg: &ToJs, memo: &mut HashMap<*const RefCell<Node>, JsValue>) -> JsValue {
    // nodes that are reachable twice (`local` and `imported` of `import {a}`) stay one object
    let shared = Rc::strong_count(&n.0) > 1;
    let key = Rc::as_ptr(&n.0);
    if shared && let Some(v) = memo.get(&key) {
        return v.clone();
    }
    let node = n.0.borrow();
    let mut o = Obj::new();
    o.define("type", JsValue::str(node.ty));
    o.define("start", JsValue::Num(node.start as f64));
    o.define("end", JsValue::Num(node.end as f64));
    if let Some(loc) = &node.loc {
        let mut l = Obj::new();
        l.define("start", pos_obj(loc.start));
        l.define("end", pos_obj(loc.end));
        if let Some(s) = &loc.source {
            l.define("source", JsValue::Str(s.clone()));
        }
        o.define("loc", JsValue::obj(l));
    }
    if cfg.ranges {
        o.define(
            "range",
            JsValue::arr(vec![
                JsValue::Num(node.start as f64),
                JsValue::Num(node.end as f64),
            ]),
        );
    }
    for (k, v) in &node.fields {
        o.define(k, convert_field(v, cfg, memo));
    }
    let v = JsValue::obj(o);
    if shared {
        memo.insert(key, v.clone());
    }
    v
}
