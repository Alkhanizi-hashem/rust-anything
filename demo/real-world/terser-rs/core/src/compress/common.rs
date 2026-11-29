//! `lib/compress/common.js`: helpers shared by the optimizers.
//!
//! `make_node_from_constant` takes a [`Val`] (the representation `evaluate` hands out: `Num`,
//! `Str`, `Bool`, `Null`, `Undef`, `Regex`, and a BigInt as `Val::Any(Rc<BigInt>)`, see
//! [`bigint_val`]); [`make_node_from_ev`] takes the evaluator's own [`Ev`].
use crate::compress::Compressor;
use crate::compress::compressor_flags::has_flag;
use crate::js_bigint::BigInt;
use crate::js_ops::{Ev, regexp_source_for_display};
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::scope::{Def, same_def};
use crate::transform::make_node;
use crate::val::Val;
use crate::walk::{Ret, TreeWalker, Visitor, walk, walk_parent};
use std::rc::Rc;

/// A BigInt as a `Val` (`Val::Any` holding the number).
pub fn bigint_val(b: BigInt) -> Val {
    Val::Any(Rc::new(b))
}

/// The BigInt a `Val::Any` holds.
pub fn val_bigint(v: &Val) -> Option<Rc<BigInt>> {
    match v {
        Val::Any(a) => a.clone().downcast::<BigInt>().ok(),
        _ => None,
    }
}

/// JS truthiness of what `evaluate` returned (`0n` is falsy, which `Val::truthy` cannot know).
pub fn truthy(v: &Val) -> bool {
    match val_bigint(v) {
        Some(b) => !b.is_zero(),
        None => v.truthy(),
    }
}

pub use crate::walk::has_annotation;

/// `merge_sequence(array, node)`: push the expressions of a sequence, or the node itself.
pub fn merge_sequence(array: &mut Vec<Node>, node: &Node) {
    if node.is(Kind::Sequence) {
        array.extend(node.nodes(Prop::expressions));
    } else {
        array.push(node.clone());
    }
}

/// `make_sequence(orig, expressions)`. The JavaScript throws for an empty list ("trying to create a
/// sequence with length zero!"); no caller passes one, here it makes an empty sequence.
pub fn make_sequence(orig: &Node, expressions: Vec<Node>) -> Node {
    make_sequence_from(Some(orig), expressions)
}

/// `make_sequence(orig, expressions)` where `orig` may be `undefined`: the sequence then has no
/// `start` and `end` (`AST_Call`'s `.call(...)` rewrite passes `this`, which is `undefined` in the
/// module's strict mode, and printing a `return` of the result fails in Terser itself).
pub fn make_sequence_from(orig: Option<&Node>, expressions: Vec<Node>) -> Node {
    if expressions.len() == 1 {
        return expressions[0].clone();
    }
    let mut merged = Vec::new();
    for e in &expressions {
        merge_sequence(&mut merged, e);
    }
    make_node(
        Kind::Sequence,
        orig,
        &[(Prop::expressions, Val::nodes(merged))],
    )
}

/// `make_empty_function(self)`.
pub fn make_empty_function(self_: &Node) -> Node {
    make_node(
        Kind::Function,
        Some(self_),
        &[
            (Prop::uses_arguments, Val::Bool(false)),
            (Prop::argnames, Val::list(Vec::new())),
            (Prop::body, Val::list(Vec::new())),
            (Prop::is_generator, Val::Bool(false)),
            (Prop::async_, Val::Bool(false)),
            (Prop::uses_with, Val::Bool(false)),
            (Prop::uses_eval, Val::Bool(false)),
            (Prop::parent_scope, Val::Null),
            (Prop::cname, Val::Num(0.0)),
        ],
    )
}

/// `make_node_from_constant(val, orig)` for the JS values a [`Val`] can hold. A `Val::Node` is not
/// a constant (the JavaScript throws "Can't handle constant of type: object"): it comes back as is.
pub fn make_node_from_constant(val: &Val, orig: &Node) -> Node {
    match val {
        Val::Node(n) => n.clone(),
        other => make_node_from_ev(&ev_of_val(other), orig),
    }
}

/// The evaluator's value for a [`Val`] constant.
fn ev_of_val(v: &Val) -> Ev {
    match v {
        Val::Undef => Ev::Undef,
        Val::Null => Ev::Null,
        Val::Bool(b) => Ev::Bool(*b),
        Val::Num(n) => Ev::Num(*n),
        Val::Str(s) => Ev::Str(s.clone()),
        Val::Regex(r) => Ev::Regex(Rc::new(crate::js_ops::JsRegExp::new(&r.0, &r.1))),
        Val::Node(n) => Ev::Node(n.clone()),
        Val::Any(_) => match val_bigint(v) {
            Some(b) => Ev::Big(b),
            None => Ev::Undef,
        },
        _ => Ev::Undef,
    }
}

/// `make_node_from_constant(val, orig)` for the evaluator's values. Arrays, objects and functions
/// are not constants (the JavaScript throws `Can't handle constant of type: object`): the result
/// is `orig` itself.
pub fn make_node_from_ev(val: &Ev, orig: &Node) -> Node {
    match val {
        Ev::Str(s) => make_node(
            Kind::String,
            Some(orig),
            &[(Prop::value, Val::Str(s.clone()))],
        ),
        Ev::Num(n) => {
            let n = *n;
            if n.is_nan() {
                return make_node(Kind::NaN, Some(orig), &[]);
            }
            if n.is_finite() {
                return if 1.0 / n < 0.0 {
                    make_node(
                        Kind::UnaryPrefix,
                        Some(orig),
                        &[
                            (Prop::operator, Val::str("-")),
                            (
                                Prop::expression,
                                Val::Node(make_node(
                                    Kind::Number,
                                    Some(orig),
                                    &[(Prop::value, Val::Num(-n))],
                                )),
                            ),
                        ],
                    )
                } else {
                    make_node(Kind::Number, Some(orig), &[(Prop::value, Val::Num(n))])
                };
            }
            if n < 0.0 {
                make_node(
                    Kind::UnaryPrefix,
                    Some(orig),
                    &[
                        (Prop::operator, Val::str("-")),
                        (
                            Prop::expression,
                            Val::Node(make_node(Kind::Infinity, Some(orig), &[])),
                        ),
                    ],
                )
            } else {
                make_node(Kind::Infinity, Some(orig), &[])
            }
        }
        Ev::Big(b) => make_node(
            Kind::BigInt,
            Some(orig),
            &[(Prop::value, Val::from(b.to_decimal()))],
        ),
        Ev::Bool(b) => make_node(if *b { Kind::True } else { Kind::False }, Some(orig), &[]),
        Ev::Undef => make_void_0(orig),
        Ev::Null => make_node(Kind::Null, Some(orig), &[]),
        Ev::Regex(r) => {
            let source = regexp_source_fix(&regexp_source_for_display(&r.source));
            make_node(
                Kind::RegExp,
                Some(orig),
                &[(
                    Prop::value,
                    Val::Regex(Rc::new((Rc::from(source), r.flags.clone()))),
                )],
            )
        }
        Ev::Node(n) => n.clone(),
        _ => orig.clone(),
    }
}

/// `ast.size()` with no compressor and no stack (the JavaScript's `size()` call). `size` throws for
/// the `export default {}` case only; a failure counts as 0.
fn size_of(node: &Node) -> f64 {
    crate::size::size(node, None, None).unwrap_or(0.0)
}

/// `best_of_expression(ast1, ast2)`: the smaller one (the first on a tie).
pub fn best_of_expression(ast1: &Node, ast2: &Node) -> Node {
    if size_of(ast1) > size_of(ast2) {
        ast2.clone()
    } else {
        ast1.clone()
    }
}

/// `best_of_statement(ast1, ast2)`: compares them as expression statements, returns the expression.
pub fn best_of_statement(ast1: &Node, ast2: &Node) -> Node {
    let s1 = make_node(
        Kind::SimpleStatement,
        Some(ast1),
        &[(Prop::body, Val::Node(ast1.clone()))],
    );
    let s2 = make_node(
        Kind::SimpleStatement,
        Some(ast2),
        &[(Prop::body, Val::Node(ast2.clone()))],
    );
    let best = best_of_expression(&s1, &s2);
    best.node(Prop::body).unwrap_or_else(|| ast1.clone())
}

/// `best_of(compressor, ast1, ast2)`: find which node is smaller, and return that.
pub fn best_of(compressor: &Compressor, ast1: &Node, ast2: &Node) -> Node {
    if crate::utils::first_in_statement(compressor) {
        best_of_statement(ast1, ast2)
    } else {
        best_of_expression(ast1, ast2)
    }
}

/// `get_simple_key(key)`: simplify an object property's key, if possible. A constant gives its
/// value (`getValue()`: a BigInt's decimal text, a RegExp's value), `void <constant>` gives
/// `undefined`, anything else comes back as the node.
pub fn get_simple_key(key: &Node) -> Val {
    if key.is(Kind::Constant) {
        return get_value(key);
    }
    if key.is(Kind::UnaryPrefix)
        && key.str(Prop::operator).as_deref() == Some("void")
        && key
            .node(Prop::expression)
            .is_some_and(|e| e.is(Kind::Constant))
    {
        return Val::Undef;
    }
    Val::Node(key.clone())
}

/// `get_simple_key(key)` for a key that is already a JS value (a string): itself.
pub fn get_simple_key_val(key: &Val) -> Val {
    match key {
        Val::Node(n) => get_simple_key(n),
        other => other.clone(),
    }
}

/// `AST_Constant.getValue()`.
pub fn get_value(node: &Node) -> Val {
    let mut k = node.kind();
    loop {
        match k {
            Kind::String | Kind::Number | Kind::BigInt | Kind::RegExp => {
                return node.get(Prop::value);
            }
            Kind::Null => return Val::Null,
            Kind::NaN => return Val::Num(f64::NAN),
            Kind::Infinity => return Val::Num(f64::INFINITY),
            Kind::Undefined | Kind::Hole => return Val::Undef,
            Kind::True => return Val::Bool(true),
            Kind::False => return Val::Bool(false),
            _ => match k.base() {
                Some(b) => k = b,
                None => return Val::Undef,
            },
        }
    }
}

fn js_string_of(v: &Val) -> String {
    match v {
        Val::Str(s) => s.to_string(),
        Val::Num(n) => crate::js_ops::number_to_string(*n),
        Val::Undef => "undefined".into(),
        Val::Null => "null".into(),
        Val::Bool(b) => b.to_string(),
        Val::Regex(r) => format!("/{}/{}", regexp_source_for_display(&r.0), r.1),
        other => match val_bigint(other) {
            Some(b) => b.to_decimal(),
            None => "[object Object]".into(),
        },
    }
}

/// `read_property(obj, key)`: the node `obj[key]` is, when `obj` is an array or an object literal
/// and the key is known. `key` is a string (`AST_Dot.property`) or a node (`AST_Sub.property`).
pub fn read_property(obj: Option<&Node>, key: &Val) -> Option<Node> {
    let key = get_simple_key_val(key);
    if matches!(key, Val::Node(_)) {
        return None;
    }
    let obj = obj?;
    let mut value: Option<Node> = None;
    if obj.is(Kind::Array) {
        let elements = obj.nodes(Prop::elements);
        if key.as_str() == Some("length") {
            return Some(make_node_from_ev(&Ev::Num(elements.len() as f64), obj));
        }
        if let Val::Num(k) = key
            && k.fract() == 0.0
            && k >= 0.0
            && (k as usize) < elements.len()
        {
            value = Some(elements[k as usize].clone());
        }
    } else if obj.is(Kind::Object) {
        let key = js_string_of(&key);
        let props = obj.nodes(Prop::properties);
        for prop in props.iter().rev() {
            if !prop.is(Kind::ObjectKeyVal) {
                return None;
            }
            if value.is_none()
                && let Val::Str(k) = prop.get(Prop::key)
                && *k == *key
            {
                value = prop.node(Prop::value);
            }
        }
    }
    match value {
        Some(v) if v.is(Kind::SymbolRef) => {
            Some(crate::compress::index_a::fixed_value(&v).unwrap_or(v))
        }
        other => other,
    }
}

/// `has_break_or_continue(loop, parent)`.
pub fn has_break_or_continue(loop_: &Node, parent: Option<&Node>) -> bool {
    let target = loop_.clone();
    let mut tw = TreeWalker::new(false, move |tw, node, _descend| {
        if tw.user || node.is(Kind::Scope) {
            return Ret::Skip;
        }
        if node.is(Kind::LoopControl)
            && tw.loopcontrol_target(node).is_some_and(|t| t.same(&target))
        {
            tw.user = true;
            return Ret::Skip;
        }
        Ret::Continue
    });
    if let Some(p) = parent
        && p.is(Kind::LabeledStatement)
    {
        tw.push(p);
    }
    tw.push(loop_);
    if let Some(body) = loop_.node(Prop::body) {
        crate::walk::walk_node(&body, &mut tw);
    }
    tw.user
}

/// `maintain_this_binding(parent, orig, val)`: we shouldn't compress `(1,func)(something)` to
/// `func(something)` because that changes the meaning of `func` (becomes lexical instead of global).
pub fn maintain_this_binding(parent: Option<&Node>, orig: &Node, val: Node) -> Node {
    if requires_sequence_to_maintain_binding(parent, orig, &val) {
        let zero = make_node(Kind::Number, Some(orig), &[(Prop::value, Val::Num(0.0))]);
        make_sequence(orig, vec![zero, val])
    } else {
        val
    }
}

/// Detect `(1, x.noThis)()`, `(0, eval)()`, which need sequences.
pub fn requires_sequence_to_maintain_binding(
    parent: Option<&Node>,
    orig: &Node,
    val: &Node,
) -> bool {
    let Some(parent) = parent else {
        return false;
    };
    (parent.is(Kind::UnaryPrefix) && parent.str(Prop::operator).as_deref() == Some("delete"))
        || (parent.is(Kind::Call)
            && parent.node(Prop::expression).is_some_and(|e| e.same(orig))
            && (val.is(Kind::Chain)
                || val.is(Kind::PropAccess)
                || (val.is(Kind::SymbolRef) && val.str(Prop::name).as_deref() == Some("eval"))))
}

/// `is_func_expr(node)`.
pub fn is_func_expr(node: &Node) -> bool {
    node.is(Kind::Arrow) || node.is(Kind::Function)
}

/// `is_iife_call(node)`: used to determine whether the node can benefit from negation. Not the case
/// with arrow functions (you need an extra set of parens).
pub fn is_iife_call(node: &Node) -> bool {
    if node.kind() != Kind::Call {
        return false;
    }
    match node.node(Prop::expression) {
        Some(e) => e.is(Kind::Function) || is_iife_call(&e),
        None => false,
    }
}

/// `is_empty(thing)`; `None` is `null`.
pub fn is_empty(thing: Option<&Node>) -> bool {
    match thing {
        None => true,
        Some(t) if t.is(Kind::EmptyStatement) => true,
        Some(t) if t.is(Kind::BlockStatement) => t.nodes(Prop::body).is_empty(),
        Some(_) => false,
    }
}

/// `identifier_atom.has(name)`.
pub fn identifier_atom(name: &str) -> bool {
    matches!(name, "Infinity" | "NaN" | "undefined")
}

/// `is_identifier_atom(node)`.
pub fn is_identifier_atom(node: &Node) -> bool {
    node.is(Kind::Infinity) || node.is(Kind::NaN) || node.is(Kind::Undefined)
}

/// `is_ref_of(ref, type)`: a `SymbolRef` that has a definition of the given class.
pub fn is_ref_of(ref_: &Node, kind: Kind) -> bool {
    if !ref_.is(Kind::SymbolRef) {
        return false;
    }
    match ref_.definition() {
        Some(d) => d.borrow().orig.iter().rev().any(|o| o.is(kind)),
        None => false,
    }
}

/// `can_be_evicted_from_block(node)`: can we turn `{ block contents... }` into just the block
/// contents? Not if one of these is inside.
pub fn can_be_evicted_from_block(node: &Node) -> bool {
    !(node.is(Kind::DefClass)
        || node.is(Kind::Defun)
        || node.is(Kind::Let)
        || node.is(Kind::Const)
        || node.is(Kind::Using)
        || node.is(Kind::Export)
        || node.is(Kind::Import))
}

/// `as_statement_array(thing)`; `None` is `null`. The JavaScript throws "Can't convert thing to
/// statement array" for anything that is not a statement; that gives an empty list here.
pub fn as_statement_array(thing: Option<&Node>) -> Vec<Node> {
    match thing {
        None => Vec::new(),
        Some(t) if t.is(Kind::BlockStatement) => t.nodes(Prop::body),
        Some(t) if t.is(Kind::EmptyStatement) => Vec::new(),
        Some(t) if t.is(Kind::Statement) => vec![t.clone()],
        Some(_) => Vec::new(),
    }
}

/// `is_reachable(scope_node, defs)`.
pub fn is_reachable(scope_node: &Node, defs: &[Def]) -> bool {
    walk_parent(
        scope_node,
        |node, info| {
            if node.is(Kind::Scope) && !node.same(scope_node) {
                let parent = info.parent(0);
                if parent.as_ref().is_some_and(|p| {
                    p.is(Kind::Call)
                        && p.node(Prop::expression).is_some_and(|e| e.same(node))
                        // Async/Generators aren't guaranteed to sync evaluate all of
                        // their body steps, so it's possible they close over the variable.
                        && !(node.get(Prop::async_).truthy() || node.get(Prop::is_generator).truthy())
                }) {
                    return Ret::Continue;
                }
                let found = walk(node, |n, _| {
                    if n.is(Kind::SymbolRef)
                        && n.definition()
                            .is_some_and(|d| defs.iter().any(|x| same_def(x, &d)))
                    {
                        return Ret::Abort;
                    }
                    Ret::Continue
                });
                if found {
                    return Ret::Abort;
                }
                return Ret::Skip;
            }
            Ret::Continue
        },
        None,
    )
}

/// `is_recursive_ref(tw, def)`: a ref that refers to the name of a function/class it's defined within.
pub fn is_recursive_ref<V: Visitor + ?Sized>(tw: &V, def: &Def) -> bool {
    let mut i = 0;
    while let Some(node) = tw.parent(i) {
        if (node.is(Kind::Lambda) || node.is(Kind::Class))
            && let Some(name) = node.node(Prop::name)
            && name.definition().is_some_and(|d| same_def(&d, def))
        {
            return true;
        }
        i += 1;
    }
    false
}

/// `retain_top_func(fn, compressor)`.
pub fn retain_top_func(fn_: &Node, compressor: &Compressor) -> bool {
    compressor.top_retain.is_some()
        && fn_.is(Kind::Defun)
        && has_flag(fn_, crate::compress::compressor_flags::TOP)
        && fn_
            .node(Prop::name)
            .and_then(|n| n.definition())
            .is_some_and(|d| compressor.top_retain_def(&d))
}

pub use crate::utils::regexp_source_fix;

/// `regexp_is_safe(source)`: a subset of regexps that is not going to cause regexp based DDOS,
/// `/^[\\/|\0\s\w^$.[\]()]*$/`.
pub fn regexp_is_safe(source: &str) -> bool {
    source.chars().all(|c| {
        matches!(
            c,
            '\\' | '/' | '|' | '\0' | '^' | '$' | '.' | '[' | ']' | '(' | ')'
        ) || c == '_'
            || c.is_ascii_alphanumeric()
            || crate::js_ops::is_js_whitespace(c)
    })
}

/// `node.size(compressor)` (`compressor` may be absent: `node.size()`).
pub fn size(node: &Node, compressor: Option<&Compressor>) -> f64 {
    crate::size::size(
        node,
        compressor.map(|c| c as &dyn crate::size::SizeCompressor),
        None,
    )
    .unwrap_or(0.0)
}

/// `a.equivalent_to(b)`; a class Terser cannot compare (it throws) answers `false`.
pub fn equivalent_to(a: &Node, b: &Node) -> bool {
    crate::equivalent_to::equivalent_to(a, b).unwrap_or(false)
}

/// `make_void_0(orig)` (`utils/index.js`).
pub fn make_void_0(orig: &Node) -> Node {
    crate::utils::make_void_0(Some(orig))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_become_nodes() {
        let orig = Node::new(Kind::SymbolRef, &[]);
        let k = |v: Val| make_node_from_constant(&v, &orig).kind();
        assert_eq!(k(Val::Num(-0.0)), Kind::UnaryPrefix);
        assert_eq!(k(Val::Num(f64::NAN)), Kind::NaN);
        assert_eq!(k(Val::Num(f64::NEG_INFINITY)), Kind::UnaryPrefix);
        assert_eq!(k(Val::Num(1.5)), Kind::Number);
        assert_eq!(k(Val::Undef), Kind::UnaryPrefix);
        assert_eq!(k(Val::Null), Kind::Null);
        assert_eq!(k(Val::Bool(true)), Kind::True);
        assert_eq!(k(bigint_val(BigInt::from_i64(5))), Kind::BigInt);
    }

    #[test]
    fn regexp_sources_are_fixed() {
        assert_eq!(regexp_source_fix("a\nb"), "a\\nb");
        assert_eq!(regexp_source_fix("a\\\nb"), "a\\nb");
        assert!(regexp_is_safe("a|b\\s(c)"));
        assert!(!regexp_is_safe("a+"));
    }
}
