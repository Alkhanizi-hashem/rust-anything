//! `lib/compress/drop-side-effect-free.js`: `AST_Node#drop_side_effect_free(compressor, first_in_statement)`.
//!
//! Called when we don't care about the value, only about side effects. Returns the node to keep
//! (the node itself when nothing can be dropped, a new or cloned node when part of it can) or
//! `None` (`null`) when the whole expression can go.
//!
//! Examples: `foo++ -> foo++`, `1 + func() -> func()`, `10 -> (nothing)`, `knownPureFunc(foo++) -> foo++`.
use super::Compressor;
use super::common::{is_func_expr, is_iife_call, make_sequence};
use super::compressor_flags::{WRITE_ONLY, clear_flag, set_flag};
use super::evaluate::is_constant;
use super::index_a::{is_declared, process_expression};
use super::inference::{
    has_side_effects, is_call_pure, is_callee_pure, is_constant_expression,
    is_nullish_shortcircuited, lazy_op as lazy_op_has, may_throw_on_access, negate,
    unary_side_effects as unary_side_effects_has,
};
use crate::kinds::{Kind, Prop};
use crate::native_objects::pure_prop_access_globals_has;
use crate::node::Node;
use crate::scope::is_self_referential;
use crate::transform::{ast_clone, make_node};
use crate::val::Val;
use crate::walk::{Visitor, computed_key};

/// Drop side-effect-free elements from an array of expressions. Returns an array of expressions with
/// side-effects or `None` if all elements were dropped. Note: the original array is returned (the
/// same nodes, in the same order) if nothing changed.
fn trim(
    nodes: &[Node],
    compressor: &mut Compressor,
    mut first_in_statement: bool,
) -> Option<Vec<Node>> {
    if nodes.is_empty() {
        return None;
    }

    let mut ret: Vec<Node> = Vec::new();
    let mut changed = false;
    for n in nodes {
        let node = drop_side_effect_free(n, compressor, first_in_statement);
        changed |= !node.as_ref().is_some_and(|x| x.same(n));
        if let Some(node) = node {
            ret.push(node);
            first_in_statement = false;
        }
    }
    if changed {
        if ret.is_empty() { None } else { Some(ret) }
    } else {
        Some(nodes.to_vec())
    }
}

/// `x && make_sequence(orig, x)`.
fn sequence_of(orig: &Node, exprs: Option<Vec<Node>>) -> Option<Node> {
    exprs.map(|e| make_sequence(orig, e))
}

/// `this.<p>.drop_side_effect_free(compressor, first_in_statement)`, `this.<p>` being a node.
fn drop_prop(
    node: &Node,
    p: Prop,
    compressor: &mut Compressor,
    first_in_statement: bool,
) -> Option<Node> {
    match node.node(p) {
        Some(n) => drop_side_effect_free(&n, compressor, first_in_statement),
        // JavaScript would throw on `undefined.drop_side_effect_free`
        None => None,
    }
}

/// `node.drop_side_effect_free(compressor, first_in_statement)`: the nearest class with a definition
/// wins; `first_in_statement` is `undefined` (`false`) where the caller passes none.
pub fn drop_side_effect_free(
    this: &Node,
    compressor: &mut Compressor,
    first_in_statement: bool,
) -> Option<Node> {
    for k in this.kind().chain() {
        match k {
            Kind::Call => return drop_call(this, compressor, first_in_statement),
            Kind::DynamicImport => {
                if this.str(Prop::phase).as_deref() != Some("source") {
                    return Some(this.clone());
                }
                let args = this.nodes(Prop::args);
                let args = trim(&args, compressor, first_in_statement);
                return sequence_of(this, args);
            }
            Kind::Constant | Kind::This | Kind::Accessor | Kind::Function | Kind::Arrow => {
                return None;
            }
            Kind::Class => return drop_class(this, compressor),
            Kind::ClassProperty | Kind::ClassPrivateProperty => {
                let key = if computed_key(this) {
                    drop_prop(this, Prop::key, compressor, false)
                } else {
                    None
                };
                let value = if this.flag(Prop::static_) && this.node(Prop::value).is_some() {
                    drop_prop(this, Prop::value, compressor, false)
                } else {
                    None
                };
                if let (Some(k), Some(v)) = (&key, &value) {
                    return Some(make_sequence(this, vec![k.clone(), v.clone()]));
                }
                return key.or(value);
            }
            Kind::Assign => return drop_assign(this, compressor),
            Kind::Binary => return drop_binary(this, compressor, first_in_statement),
            Kind::Conditional => return drop_conditional(this, compressor),
            Kind::Unary => return drop_unary(this, compressor, first_in_statement),
            Kind::SymbolRef => {
                let safe_access = is_declared(this, compressor)
                    || pure_prop_access_globals_has(this.str(Prop::name).as_deref().unwrap_or(""));
                return if safe_access {
                    None
                } else {
                    Some(this.clone())
                };
            }
            Kind::Object => {
                let props = this.nodes(Prop::properties);
                let values = trim(&props, compressor, first_in_statement);
                return sequence_of(this, values);
            }
            Kind::ObjectKeyVal => {
                let computed_key = this.get(Prop::key).as_node().is_some();
                let key = if computed_key {
                    drop_prop(this, Prop::key, compressor, first_in_statement)
                } else {
                    None
                };
                let value = drop_prop(this, Prop::value, compressor, first_in_statement);
                if let (Some(k), Some(v)) = (&key, &value) {
                    return Some(make_sequence(this, vec![k.clone(), v.clone()]));
                }
                return key.or(value);
            }
            Kind::ConciseMethod | Kind::ObjectGetter | Kind::ObjectSetter => {
                return if computed_key(this) {
                    drop_prop(this, Prop::key, compressor, first_in_statement)
                } else {
                    None
                };
            }
            Kind::PrivateMethod | Kind::PrivateGetter | Kind::PrivateSetter => return None,
            Kind::Array => {
                let elements = this.nodes(Prop::elements);
                let values = trim(&elements, compressor, first_in_statement);
                return sequence_of(this, values);
            }
            Kind::Dot => {
                if is_nullish_shortcircuited(this, compressor) {
                    return drop_prop(this, Prop::expression, compressor, first_in_statement);
                }
                if !this.flag(Prop::optional)
                    && this
                        .node(Prop::expression)
                        .is_some_and(|e| may_throw_on_access(&e, compressor))
                {
                    return Some(this.clone());
                }

                return drop_prop(this, Prop::expression, compressor, first_in_statement);
            }
            Kind::Sub => return drop_sub(this, compressor, first_in_statement),
            Kind::Chain => {
                return drop_prop(this, Prop::expression, compressor, first_in_statement);
            }
            Kind::Sequence => return drop_sequence(this, compressor),
            Kind::Expansion => {
                return drop_prop(this, Prop::expression, compressor, first_in_statement);
            }
            Kind::TemplateSegment => return None,
            Kind::TemplateString => {
                // Terser passes the imported function `first_in_statement` (always truthy) here,
                // not a flag: the segments are trimmed as if first in statement.
                let segments = this.nodes(Prop::segments);
                let values = trim(&segments, compressor, true);
                return sequence_of(this, values);
            }
            _ => {}
        }
    }
    // AST_Node: return_this
    Some(this.clone())
}

fn drop_call(this: &Node, compressor: &mut Compressor, first_in_statement: bool) -> Option<Node> {
    if is_nullish_shortcircuited(this, compressor) {
        return drop_prop(this, Prop::expression, compressor, first_in_statement);
    }

    let expression = this.node(Prop::expression)?;
    if !is_callee_pure(this, compressor) {
        if is_call_pure(&expression, compressor) {
            let mut exprs = this.nodes(Prop::args);
            if let Some(e) = expression.node(Prop::expression) {
                exprs.insert(0, e);
            }
            let exprs = trim(&exprs, compressor, first_in_statement);
            return sequence_of(this, exprs);
        }
        if is_func_expr(&expression)
            && expression.node(Prop::name).is_none_or(|n| {
                n.definition()
                    .is_some_and(|d| d.borrow().references.is_empty())
            })
        {
            let node = ast_clone(this, false);
            if let Some(e) = node.node(Prop::expression) {
                process_expression(&e, false, Some(compressor));
            }
            return Some(node);
        }
        return Some(this.clone());
    }

    let args = this.nodes(Prop::args);
    let args = trim(&args, compressor, first_in_statement);
    sequence_of(this, args)
}

fn drop_class(this: &Node, compressor: &mut Compressor) -> Option<Node> {
    let mut with_effects: Vec<Node> = Vec::new();

    if is_self_referential(this) && has_side_effects(this, compressor) {
        return Some(this.clone());
    }

    let trimmed_extends = match this.node(Prop::extends_) {
        Some(e) => drop_side_effect_free(&e, compressor, false),
        None => None,
    };
    if let Some(t) = trimmed_extends {
        with_effects.push(t);
    }

    for prop in this.nodes(Prop::properties) {
        if prop.is(Kind::ClassStaticBlock) {
            if has_side_effects(&prop, compressor) {
                return Some(this.clone()); // Be cautious about these
            }
        } else if let Some(trimmed_prop) = drop_side_effect_free(&prop, compressor, false) {
            with_effects.push(trimmed_prop);
        }
    }

    if with_effects.is_empty() {
        return None;
    }

    let exprs = make_sequence(this, with_effects.clone());
    if this.is(Kind::DefClass) {
        // We want a statement
        Some(make_node(
            Kind::SimpleStatement,
            Some(this),
            &[(Prop::body, Val::Node(exprs))],
        ))
    } else {
        Some(exprs)
    }
}

fn drop_binary(this: &Node, compressor: &mut Compressor, first_in_statement: bool) -> Option<Node> {
    let right_node = this.node(Prop::right)?;
    let right = drop_side_effect_free(&right_node, compressor, false);
    let Some(right) = right else {
        return drop_prop(this, Prop::left, compressor, first_in_statement);
    };
    if lazy_op_has(this.str(Prop::operator).as_deref().unwrap_or("")) {
        if right.same(&right_node) {
            return Some(this.clone());
        }
        let node = ast_clone(this, false);
        node.set(Prop::right, Val::Node(right));
        Some(node)
    } else {
        let Some(left) = drop_prop(this, Prop::left, compressor, first_in_statement) else {
            return drop_side_effect_free(&right_node, compressor, first_in_statement);
        };
        Some(make_sequence(this, vec![left, right]))
    }
}

fn drop_assign(this: &Node, compressor: &mut Compressor) -> Option<Node> {
    if this.flag(Prop::logical) {
        return Some(this.clone());
    }

    let mut left = this.node(Prop::left)?;
    if has_side_effects(&left, compressor)
        || compressor.has_directive("use strict").truthy()
            && left.is(Kind::PropAccess)
            && left.node(Prop::expression).is_some_and(|e| is_constant(&e))
    {
        return Some(this.clone());
    }
    set_flag(this, WRITE_ONLY);
    while left.is(Kind::PropAccess) {
        match left.node(Prop::expression) {
            Some(e) => left = e,
            None => break,
        }
    }
    let scope = compressor.find_parent(Kind::Scope);
    if is_constant_expression(&left, scope.as_ref()).truthy() {
        return drop_prop(this, Prop::right, compressor, false);
    }
    Some(this.clone())
}

fn drop_conditional(this: &Node, compressor: &mut Compressor) -> Option<Node> {
    let this_consequent = this.node(Prop::consequent)?;
    let this_alternative = this.node(Prop::alternative)?;
    let consequent = drop_side_effect_free(&this_consequent, compressor, false);
    let alternative = drop_side_effect_free(&this_alternative, compressor, false);
    if consequent
        .as_ref()
        .is_some_and(|c| c.same(&this_consequent))
        && alternative
            .as_ref()
            .is_some_and(|a| a.same(&this_alternative))
    {
        return Some(this.clone());
    }
    let Some(consequent) = consequent else {
        return match alternative {
            Some(alternative) => Some(make_node(
                Kind::Binary,
                Some(this),
                &[
                    (Prop::operator, Val::str("||")),
                    (Prop::left, this.get(Prop::condition)),
                    (Prop::right, Val::Node(alternative)),
                ],
            )),
            None => drop_prop(this, Prop::condition, compressor, false),
        };
    };
    let Some(alternative) = alternative else {
        return Some(make_node(
            Kind::Binary,
            Some(this),
            &[
                (Prop::operator, Val::str("&&")),
                (Prop::left, this.get(Prop::condition)),
                (Prop::right, Val::Node(consequent)),
            ],
        ));
    };
    let node = ast_clone(this, false);
    node.set(Prop::consequent, Val::Node(consequent));
    node.set(Prop::alternative, Val::Node(alternative));
    Some(node)
}

fn drop_unary(this: &Node, compressor: &mut Compressor, first_in_statement: bool) -> Option<Node> {
    let op = this.str(Prop::operator).unwrap_or_else(|| "".into());
    let this_expression = this.node(Prop::expression)?;
    if unary_side_effects_has(&op) {
        if !has_side_effects(&this_expression, compressor) {
            set_flag(this, WRITE_ONLY);
        } else {
            clear_flag(this, WRITE_ONLY);
        }
        return Some(this.clone());
    }
    if &*op == "typeof" && this_expression.is(Kind::SymbolRef) {
        return None;
    }
    let expression = drop_side_effect_free(&this_expression, compressor, first_in_statement);
    if first_in_statement
        && let Some(expression) = &expression
        && is_iife_call(expression)
    {
        if expression.same(&this_expression) && &*op == "!" {
            return Some(this.clone());
        }
        return Some(negate(expression, compressor, Some(first_in_statement)));
    }
    expression
}

fn drop_sub(this: &Node, compressor: &mut Compressor, first_in_statement: bool) -> Option<Node> {
    if is_nullish_shortcircuited(this, compressor) {
        return drop_prop(this, Prop::expression, compressor, first_in_statement);
    }
    if !this.flag(Prop::optional)
        && this
            .node(Prop::expression)
            .is_some_and(|e| may_throw_on_access(&e, compressor))
    {
        return Some(this.clone());
    }

    let property = drop_prop(this, Prop::property, compressor, false);
    if property.is_some() && this.flag(Prop::optional) {
        return Some(this.clone());
    }

    let expression = drop_prop(this, Prop::expression, compressor, first_in_statement);

    if let (Some(e), Some(p)) = (&expression, &property) {
        return Some(make_sequence(this, vec![e.clone(), p.clone()]));
    }
    expression.or(property)
}

fn drop_sequence(this: &Node, compressor: &mut Compressor) -> Option<Node> {
    let last = this.tail_node();
    let expr = drop_side_effect_free(&last, compressor, false);
    if expr.as_ref().is_some_and(|e| e.same(&last)) {
        return Some(this.clone());
    }
    let all = this.nodes(Prop::expressions);
    let mut expressions: Vec<Node> = all[..all.len().saturating_sub(1)].to_vec();
    if let Some(e) = expr {
        expressions.push(e);
    }
    if expressions.is_empty() {
        return Some(make_node(
            Kind::Number,
            Some(this),
            &[(Prop::value, Val::Num(0.0))],
        ));
    }
    Some(make_sequence(this, expressions))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compress::{CompressorInit, Options};

    fn compressor() -> Compressor {
        Compressor::new(&Options::new(), CompressorInit::default()).unwrap()
    }

    fn num(v: f64) -> Node {
        Node::new(Kind::Number, &[(Prop::value, Val::Num(v))])
    }

    fn sym(name: &str) -> Node {
        Node::new(Kind::SymbolRef, &[(Prop::name, Val::str(name))])
    }

    fn binary(op: &str, l: &Node, r: &Node) -> Node {
        Node::new(
            Kind::Binary,
            &[
                (Prop::operator, Val::str(op)),
                (Prop::left, Val::Node(l.clone())),
                (Prop::right, Val::Node(r.clone())),
            ],
        )
    }

    #[test]
    fn constants_vanish() {
        let mut c = compressor();
        assert!(drop_side_effect_free(&num(1.0), &mut c, false).is_none());
        let arr = Node::new(
            Kind::Array,
            &[(Prop::elements, Val::nodes([num(1.0), num(2.0)]))],
        );
        assert!(drop_side_effect_free(&arr, &mut c, false).is_none());
        let t = Node::new(
            Kind::TemplateSegment,
            &[(Prop::value, Val::str("x")), (Prop::raw, Val::str("x"))],
        );
        assert!(drop_side_effect_free(&t, &mut c, false).is_none());
    }

    #[test]
    fn typeof_of_a_reference_is_dropped() {
        let mut c = compressor();
        let t = Node::new(
            Kind::UnaryPrefix,
            &[
                (Prop::operator, Val::str("typeof")),
                (Prop::expression, Val::Node(sym("x"))),
            ],
        );
        assert!(drop_side_effect_free(&t, &mut c, false).is_none());
    }

    #[test]
    fn a_binary_keeps_only_the_sides_with_effects() {
        let mut c = compressor();
        let inc = Node::new(
            Kind::UnaryPostfix,
            &[
                (Prop::operator, Val::str("++")),
                (Prop::expression, Val::Node(sym("a"))),
            ],
        );
        // 1 + a++  ->  a++
        let b = binary("+", &num(1.0), &inc);
        let r = drop_side_effect_free(&b, &mut c, false);
        assert!(r.is_some_and(|r| r.same(&inc)));
        // 1 + 2  ->  nothing
        assert!(drop_side_effect_free(&binary("+", &num(1.0), &num(2.0)), &mut c, false).is_none());
        // `a++ && 1`: the right side goes, the node stays only if the right side has effects
        let l = binary("&&", &inc, &num(1.0));
        let r = drop_side_effect_free(&l, &mut c, false);
        assert!(r.is_some_and(|r| r.same(&inc)));
    }

    #[test]
    fn a_sequence_drops_its_pure_tail() {
        let mut c = compressor();
        let inc = Node::new(
            Kind::UnaryPostfix,
            &[
                (Prop::operator, Val::str("--")),
                (Prop::expression, Val::Node(sym("a"))),
            ],
        );
        let seq = Node::new(
            Kind::Sequence,
            &[(Prop::expressions, Val::nodes([inc.clone(), num(3.0)]))],
        );
        let r = drop_side_effect_free(&seq, &mut c, false);
        assert!(r.is_some_and(|r| r.same(&inc)));
    }

    #[test]
    fn a_template_string_is_trimmed_as_first_in_statement() {
        // Terser passes the imported function `first_in_statement` (truthy) to `trim` here
        let mut c = compressor();
        let seg = Node::new(
            Kind::TemplateSegment,
            &[(Prop::value, Val::str("x")), (Prop::raw, Val::str("x"))],
        );
        let t = Node::new(Kind::TemplateString, &[(Prop::segments, Val::nodes([seg]))]);
        assert!(drop_side_effect_free(&t, &mut c, false).is_none());
    }

    #[test]
    fn other_nodes_are_kept() {
        let mut c = compressor();
        let ret = Node::new(Kind::Debugger, &[]);
        assert!(drop_side_effect_free(&ret, &mut c, false).is_some_and(|r| r.same(&ret)));
    }
}
