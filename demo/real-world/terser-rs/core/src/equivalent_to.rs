//! `lib/equivalent-to.js`: structural comparison of two trees (`equivalent_to`) and the per-class
//! `shallow_cmp`. Faithful to Terser, including its quirks: where a class compares child nodes with
//! `===` (`AST_For`, `AST_Try`, `AST_If`...), two separate trees are only equal if both sides are
//! absent (or the very same node).
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::val::Val;
use crate::walk::children_backwards;
use std::rc::Rc;

/// JS `a === b` on property values (`NaN !== NaN`, nodes and arrays by identity).
pub fn strict_eq(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Undef, Val::Undef) | (Val::Null, Val::Null) => true,
        (Val::Bool(x), Val::Bool(y)) => x == y,
        (Val::Num(x), Val::Num(y)) => x == y,
        (Val::Str(x), Val::Str(y)) => x == y,
        (Val::Node(x), Val::Node(y)) => x.same(y),
        (Val::List(x), Val::List(y)) => Rc::ptr_eq(x, y),
        (Val::Token(x), Val::Token(y)) => Rc::ptr_eq(x, y),
        (Val::Regex(x), Val::Regex(y)) => Rc::ptr_eq(x, y),
        (Val::Any(x), Val::Any(y)) => Rc::ptr_eq(x, y),
        _ => false,
    }
}

/// `x == null ? y == null : x === y`
fn nullish_eq(a: &Val, b: &Val) -> bool {
    if a.is_nullish() {
        b.is_nullish()
    } else {
        strict_eq(a, b)
    }
}

/// `(x || null) === (y || null)`
fn or_null_eq(a: &Val, b: &Val) -> bool {
    let n = |v: &Val| if v.truthy() { v.clone() } else { Val::Null };
    strict_eq(&n(a), &n(b))
}

/// `node.shallow_cmp(other)`: `Err` is the JavaScript `Error` Terser throws for a class without one.
pub fn node_shallow_cmp(a: &Node, b: &Node) -> Result<bool, String> {
    let g = |p: Prop| (a.get(p), b.get(p));
    let eq = |p: Prop| {
        let (x, y) = g(p);
        strict_eq(&x, &y)
    };
    for k in a.kind().chain() {
        let r = match k {
            Kind::Directive => eq(Prop::value),
            Kind::LabeledStatement => {
                let l = |n: &Node| {
                    n.node(Prop::label)
                        .map_or(Val::Undef, |l| l.get(Prop::name))
                };
                strict_eq(&l(a), &l(b))
            }
            Kind::For => {
                let (i1, i2) = g(Prop::init);
                let (c1, c2) = g(Prop::condition);
                let (s1, s2) = g(Prop::step);
                nullish_eq(&i1, &i2) && nullish_eq(&c1, &c2) && nullish_eq(&s1, &s2)
            }
            Kind::Lambda => eq(Prop::is_generator) && eq(Prop::async_),
            Kind::Destructuring => eq(Prop::is_array),
            Kind::TemplateSegment => eq(Prop::value),
            Kind::Yield => eq(Prop::is_star),
            Kind::If => {
                let (x, y) = g(Prop::alternative);
                nullish_eq(&x, &y)
            }
            Kind::Try => {
                let (b1, b2) = g(Prop::bcatch);
                let (f1, f2) = g(Prop::bfinally);
                eq(Prop::body) && nullish_eq(&b1, &b2) && nullish_eq(&f1, &f2)
            }
            Kind::Catch => {
                let (x, y) = g(Prop::argname);
                nullish_eq(&x, &y)
            }
            Kind::VarDefLike => {
                let (x, y) = g(Prop::value);
                nullish_eq(&x, &y)
            }
            Kind::Import => {
                let (i1, i2) = g(Prop::imported_name);
                let (n1, n2) = g(Prop::imported_names);
                let (a1, a2) = g(Prop::attributes);
                let (p1, p2) = g(Prop::phase);
                or_null_eq(&i1, &i2)
                    && or_null_eq(&n1, &n2)
                    && or_null_eq(&a1, &a2)
                    && or_null_eq(&p1, &p2)
            }
            Kind::DynamicImport => {
                let (p1, p2) = g(Prop::phase);
                let len = |n: &Node| match n.get(Prop::args) {
                    Val::List(l) => Some(l.borrow().len()),
                    _ => None,
                };
                or_null_eq(&p1, &p2) && len(a).is_some() && len(a) == len(b)
            }
            Kind::Export => {
                let (d1, d2) = g(Prop::exported_definition);
                let (v1, v2) = g(Prop::exported_value);
                let (n1, n2) = g(Prop::exported_names);
                let (t1, t2) = g(Prop::attributes);
                nullish_eq(&d1, &d2)
                    && nullish_eq(&v1, &v2)
                    && nullish_eq(&n1, &n2)
                    && nullish_eq(&t1, &t2)
                    && eq(Prop::module_name)
                    && eq(Prop::is_default)
            }
            Kind::Dot => {
                eq(Prop::property) && a.get(Prop::quote).truthy() == b.get(Prop::quote).truthy()
            }
            Kind::DotHash => eq(Prop::property),
            Kind::Unary | Kind::Binary => eq(Prop::operator),
            Kind::ObjectKeyVal => eq(Prop::key) && eq(Prop::quote),
            Kind::ObjectSetter | Kind::ObjectGetter | Kind::ConciseMethod | Kind::PrivateMethod => {
                eq(Prop::static_)
            }
            Kind::Class => {
                let (n1, n2) = g(Prop::name);
                let (e1, e2) = g(Prop::extends_);
                nullish_eq(&n1, &n2) && nullish_eq(&e1, &e2)
            }
            Kind::ClassProperty => {
                eq(Prop::static_)
                    && match a.get(Prop::key) {
                        Val::Str(_) => eq(Prop::key),
                        _ => true, // AST_Node handled elsewhere
                    }
            }
            Kind::ClassPrivateProperty => eq(Prop::static_),
            Kind::Symbol => eq(Prop::name),
            Kind::String | Kind::Number | Kind::BigInt => eq(Prop::value),
            Kind::RegExp => match (a.get(Prop::value), b.get(Prop::value)) {
                (Val::Regex(x), Val::Regex(y)) => x.1 == y.1 && x.0 == y.0,
                _ => false,
            },
            // the `pass_through` classes
            Kind::Debugger
            | Kind::SimpleStatement
            | Kind::Block
            | Kind::EmptyStatement
            | Kind::Do
            | Kind::While
            | Kind::ForIn
            | Kind::ForOf
            | Kind::With
            | Kind::Toplevel
            | Kind::Expansion
            | Kind::PrefixedTemplateString
            | Kind::TemplateString
            | Kind::Jump
            | Kind::LoopControl
            | Kind::Await
            | Kind::Switch
            | Kind::SwitchBranch
            | Kind::Finally
            | Kind::DefinitionsLike
            | Kind::NameMapping
            | Kind::ImportMeta
            | Kind::Call
            | Kind::Sequence
            | Kind::PropAccess
            | Kind::Chain
            | Kind::PrivateIn
            | Kind::Conditional
            | Kind::Array
            | Kind::Object
            | Kind::ObjectProperty
            | Kind::NewTarget
            | Kind::This
            | Kind::Super
            | Kind::Atom => true,
            _ => continue,
        };
        return Ok(r);
    }
    Err(format!(
        "did not find a shallow_cmp function for {}",
        a.kind().name()
    ))
}

/// `shallow_cmp(node1, node2)` of equivalent-to.js: both `null`, or the same type and `shallow_cmp`.
fn shallow_cmp(a: Option<&Node>, b: Option<&Node>) -> Result<bool, String> {
    match (a, b) {
        (None, None) => Ok(true),
        (Some(a), Some(b)) => Ok(a.kind() == b.kind() && node_shallow_cmp(a, b)?),
        _ => Ok(false),
    }
}

/// `equivalent_to(tree1, tree2)`.
pub fn equivalent_to(tree1: &Node, tree2: &Node) -> Result<bool, String> {
    if !shallow_cmp(Some(tree1), Some(tree2))? {
        return Ok(false);
    }
    let mut s1 = vec![tree1.clone()];
    let mut s2 = vec![tree2.clone()];
    while !s1.is_empty() && !s2.is_empty() {
        let (Some(n1), Some(n2)) = (s1.pop(), s2.pop()) else {
            break;
        };
        if !shallow_cmp(Some(&n1), Some(&n2))? {
            return Ok(false);
        }
        s1.extend(children_backwards(&n1));
        s2.extend(children_backwards(&n2));
        if s1.len() != s2.len() {
            // Different number of children
            return Ok(false);
        }
    }
    Ok(s1.is_empty() && s2.is_empty())
}
