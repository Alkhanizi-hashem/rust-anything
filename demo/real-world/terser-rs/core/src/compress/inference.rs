//! `lib/compress/inference.js`: functions and methods to infer certain facts about expressions.
//!
//! It's not always possible to be 100% sure about something just by static analysis, so `true` means
//! yes, and `false` means maybe.
//!
//! A `DEFMETHOD` of the JavaScript is `pub fn name(node: &Node, ...)` here; it looks up the class
//! chain of the node exactly as the prototype chain does (the nearest class that defines it wins).
//! `compressor` is `&Compressor` everywhere the JavaScript only reads it (a `&mut Compressor` coerces).
use crate::compress::Compressor;
use crate::compress::common::{
    best_of_expression, has_annotation, make_sequence, read_property,
    requires_sequence_to_maintain_binding,
};
use crate::compress::compressor_flags::{INLINED, UNDEFINED, has_flag};
use crate::compress::evaluate;
use crate::compress::index_a as symbol_ref;
use crate::compress::native_objects::{
    BuiltinCompressor, NativeOptions, is_pure_builtin_call, pure_prop_access_globals_has,
};
use crate::js_ops::number_to_string;
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::scope::Fixed;
use crate::transform::{ast_clone, make_node};
use crate::val::Val;
use crate::walk::{Ret, Visitor, computed_key, walk};

/// `_PURE` (`ast.js`).
pub const PURE: u32 = 0b0000_0001;

/// `is_undeclared_ref(node)`.
pub fn is_undeclared_ref(node: &Node) -> bool {
    node.is(Kind::SymbolRef) && node.definition().is_some_and(|d| d.borrow().undeclared)
}

/// `bitwise_binop.has(op)`: `makePredicate("<<< >> << & | ^ ~")` (the `<<<` is in the original).
pub fn bitwise_binop(op: &str) -> bool {
    matches!(op, "<<<" | ">>" | "<<" | "&" | "|" | "^" | "~")
}

/// `lazy_op.has(op)`.
pub fn lazy_op(op: &str) -> bool {
    matches!(op, "&&" | "||" | "??")
}

/// `unary_side_effects.has(op)`.
pub fn unary_side_effects(op: &str) -> bool {
    matches!(op, "delete" | "++" | "--")
}

fn op_of(node: &Node) -> String {
    node.str(Prop::operator)
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn child(node: &Node, p: Prop) -> Option<Node> {
    node.node(p)
}

/// `this.expression` etc. of a node whose property is always there; a missing one gives a
/// placeholder node that no answer depends on (never produced by the parser).
fn must(node: &Node, p: Prop) -> Node {
    node.node(p).unwrap_or_else(|| Node::new(Kind::Node, &[]))
}

/// `this.static` of a class property (`ClassPrivateProperty` keeps it as an extra property).
fn is_static(node: &Node) -> bool {
    if node.has(Prop::static_) {
        node.get(Prop::static_).truthy()
    } else {
        node.x("static").truthy()
    }
}

/// `is_strict(compressor)`: `/strict/.test(compressor.option("pure_getters"))`.
fn is_strict(compressor: &Compressor) -> bool {
    let s = match compressor.option("pure_getters") {
        Val::Str(s) => s.to_string(),
        Val::Bool(b) => b.to_string(),
        Val::Num(n) => number_to_string(n),
        Val::Undef => "undefined".to_string(),
        Val::Null => "null".to_string(),
        _ => String::new(),
    };
    s.contains("strict")
}

// ---------------------------------------------------------------------------------------------
// is_boolean, is_number, is_bigint, is_number_or_bigint, is_32_bit_integer, is_string

/// `node.is_boolean()`: whether the expression has a boolean result type.
pub fn is_boolean(node: &Node) -> bool {
    for k in node.kind().chain() {
        match k {
            Kind::UnaryPrefix => return matches!(op_of(node).as_str(), "!" | "delete"),
            Kind::Assign => {
                return op_of(node) == "="
                    && child(node, Prop::right).is_some_and(|r| is_boolean(&r));
            }
            Kind::Binary => {
                let op = op_of(node);
                return matches!(
                    op.as_str(),
                    "in" | "instanceof" | "==" | "!=" | "===" | "!==" | "<" | "<=" | ">=" | ">"
                ) || lazy_op(&op)
                    && child(node, Prop::left).is_some_and(|l| is_boolean(&l))
                    && child(node, Prop::right).is_some_and(|r| is_boolean(&r));
            }
            Kind::Conditional => {
                return child(node, Prop::consequent).is_some_and(|c| is_boolean(&c))
                    && child(node, Prop::alternative).is_some_and(|c| is_boolean(&c));
            }
            Kind::Sequence => return is_boolean(&node.tail_node()),
            Kind::True | Kind::False => return true,
            Kind::Node => return false,
            _ => {}
        }
    }
    false
}

/// `node.is_number(compressor)`: whether the expression has a numeric result type.
pub fn is_number(node: &Node, compressor: &Compressor) -> bool {
    for k in node.kind().chain() {
        match k {
            Kind::Number => return true,
            Kind::Unary => {
                return matches!(op_of(node).as_str(), "+" | "-" | "~" | "++" | "--")
                    && child(node, Prop::expression).is_some_and(|e| is_number(&e, compressor));
            }
            Kind::Assign => {
                let op = op_of(node);
                let base = &op[..op.len().saturating_sub(1)];
                return (op == "=" || is_numeric_op_number(base))
                    && child(node, Prop::right).is_some_and(|r| is_number(&r, compressor));
            }
            Kind::Binary => {
                let op = op_of(node);
                let left = child(node, Prop::left);
                let right = child(node, Prop::right);
                let (Some(left), Some(right)) = (left, right) else {
                    return false;
                };
                if op == "+" {
                    // Both sides need to be `number`. Or one is a `number` and the other is number-ish.
                    return is_number(&left, compressor) && is_number_or_bigint(&right, compressor)
                        || is_number(&right, compressor) && is_number_or_bigint(&left, compressor);
                } else if is_numeric_op_number(&op) {
                    return is_number(&left, compressor) || is_number(&right, compressor);
                }
                return false;
            }
            Kind::Sequence => return is_number(&node.tail_node(), compressor),
            Kind::Conditional => {
                return child(node, Prop::consequent).is_some_and(|c| is_number(&c, compressor))
                    && child(node, Prop::alternative).is_some_and(|c| is_number(&c, compressor));
            }
            Kind::Node => return false,
            _ => {}
        }
    }
    false
}

/// `makePredicate("- * / % & | ^ << >> >>>")`.
fn is_numeric_op_number(op: &str) -> bool {
    matches!(
        op,
        "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>" | ">>>"
    )
}

/// `makePredicate("- * / % & | ^ << >>")`.
fn is_numeric_op_bigint(op: &str) -> bool {
    matches!(op, "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>")
}

/// `node.is_bigint(compressor)`: whether the expression returns a BigInt.
pub fn is_bigint(node: &Node, compressor: &Compressor) -> bool {
    for k in node.kind().chain() {
        match k {
            Kind::BigInt => return true,
            Kind::Unary => {
                return matches!(op_of(node).as_str(), "+" | "-" | "~" | "++" | "--")
                    && child(node, Prop::expression).is_some_and(|e| is_bigint(&e, compressor));
            }
            Kind::Assign => {
                let op = op_of(node);
                let base = &op[..op.len().saturating_sub(1)];
                return (is_numeric_op_bigint(base) || op == "=")
                    && child(node, Prop::right).is_some_and(|r| is_bigint(&r, compressor));
            }
            Kind::Binary => {
                let op = op_of(node);
                let (Some(left), Some(right)) = (child(node, Prop::left), child(node, Prop::right))
                else {
                    return false;
                };
                if op == "+" {
                    return is_bigint(&left, compressor) && is_number_or_bigint(&right, compressor)
                        || is_bigint(&right, compressor) && is_number_or_bigint(&left, compressor);
                } else if is_numeric_op_bigint(&op) {
                    return is_bigint(&left, compressor) || is_bigint(&right, compressor);
                }
                return false;
            }
            Kind::Sequence => return is_bigint(&node.tail_node(), compressor),
            Kind::Conditional => {
                return child(node, Prop::consequent).is_some_and(|c| is_bigint(&c, compressor))
                    && child(node, Prop::alternative).is_some_and(|c| is_bigint(&c, compressor));
            }
            Kind::Node => return false,
            _ => {}
        }
    }
    false
}

/// `node.is_number_or_bigint(compressor)`.
pub fn is_number_or_bigint(node: &Node, compressor: &Compressor) -> bool {
    let _ = compressor;
    for k in node.kind().chain() {
        match k {
            Kind::Number | Kind::BigInt => return true,
            Kind::Unary => return matches!(op_of(node).as_str(), "+" | "-" | "~" | "++" | "--"),
            Kind::Assign => {
                let op = op_of(node);
                let base = &op[..op.len().saturating_sub(1)];
                return is_numeric_op_bigint(base)
                    || op == "="
                        && child(node, Prop::right)
                            .is_some_and(|r| is_number_or_bigint(&r, compressor));
            }
            Kind::Binary => {
                let op = op_of(node);
                if op == "+" {
                    return child(node, Prop::left)
                        .is_some_and(|l| is_number_or_bigint(&l, compressor))
                        && child(node, Prop::right)
                            .is_some_and(|r| is_number_or_bigint(&r, compressor));
                }
                return is_numeric_op_bigint(&op);
            }
            Kind::Sequence => return is_number_or_bigint(&node.tail_node(), compressor),
            Kind::Conditional => {
                return child(node, Prop::consequent)
                    .is_some_and(|c| is_number_or_bigint(&c, compressor))
                    && child(node, Prop::alternative)
                        .is_some_and(|c| is_number_or_bigint(&c, compressor));
            }
            Kind::Node => return false,
            _ => {}
        }
    }
    false
}

/// `node.is_32_bit_integer(compressor)`: whether the expression is the result of a bitwise
/// operation, or an integer constant that fits in that size.
pub fn is_32_bit_integer(node: &Node, compressor: &Compressor) -> bool {
    for k in node.kind().chain() {
        match k {
            Kind::Number => {
                return match node.get(Prop::value) {
                    Val::Num(v) => v == crate::js_ops::to_int32(v) as f64,
                    _ => false,
                };
            }
            Kind::UnaryPrefix => {
                let op = op_of(node);
                let e = child(node, Prop::expression);
                return if op == "~" {
                    e.is_some_and(|e| is_number(&e, compressor))
                } else if op == "+" {
                    e.is_some_and(|e| is_32_bit_integer(&e, compressor))
                } else {
                    false
                };
            }
            Kind::Binary => {
                return bitwise_binop(&op_of(node))
                    && (child(node, Prop::left).is_some_and(|l| is_number(&l, compressor))
                        || child(node, Prop::right).is_some_and(|r| is_number(&r, compressor)));
            }
            Kind::Node => return false,
            _ => {}
        }
    }
    false
}

/// `node.is_string(compressor)`: whether the expression has a string result type.
pub fn is_string(node: &Node, compressor: &Compressor) -> bool {
    let _ = compressor;
    for k in node.kind().chain() {
        match k {
            Kind::String | Kind::TemplateString => return true,
            Kind::UnaryPrefix => return op_of(node) == "typeof",
            Kind::Assign => {
                let op = op_of(node);
                return (op == "=" || op == "+=")
                    && child(node, Prop::right).is_some_and(|r| is_string(&r, compressor));
            }
            Kind::Binary => {
                return op_of(node) == "+"
                    && (child(node, Prop::left).is_some_and(|l| is_string(&l, compressor))
                        || child(node, Prop::right).is_some_and(|r| is_string(&r, compressor)));
            }
            Kind::Sequence => return is_string(&node.tail_node(), compressor),
            Kind::Conditional => {
                return child(node, Prop::consequent).is_some_and(|c| is_string(&c, compressor))
                    && child(node, Prop::alternative).is_some_and(|c| is_string(&c, compressor));
            }
            Kind::Node => return false,
            _ => {}
        }
    }
    false
}

// ---------------------------------------------------------------------------------------------
// undefined and nullish

/// `is_undefined(node, compressor)`.
pub fn is_undefined(node: &Node, compressor: &Compressor) -> bool {
    has_flag(node, UNDEFINED)
        || node.is(Kind::Undefined)
        || (node.is(Kind::UnaryPrefix)
            && op_of(node) == "void"
            && child(node, Prop::expression).is_some_and(|e| !has_side_effects(&e, compressor)))
}

/// Is the node explicitly null or undefined.
fn is_null_or_undefined(node: &Node, compressor: &Compressor) -> bool {
    node.is(Kind::Null)
        || is_undefined(node, compressor)
        || (node.is(Kind::SymbolRef)
            && node.definition().is_some_and(|d| {
                let fixed = d.borrow().fixed.clone();
                matches!(&fixed, Fixed::Node(f) if is_nullish(f, compressor))
            }))
}

/// Find out if this expression is optionally chained from a base-point that we can statically
/// analyze as null or undefined.
pub fn is_nullish_shortcircuited(node: &Node, compressor: &Compressor) -> bool {
    if node.is(Kind::PropAccess) || node.is(Kind::Call) {
        let e = child(node, Prop::expression);
        return (node.get(Prop::optional).truthy()
            && e.as_ref()
                .is_some_and(|e| is_null_or_undefined(e, compressor)))
            || e.is_some_and(|e| is_nullish_shortcircuited(&e, compressor));
    }
    if node.is(Kind::Chain) {
        return child(node, Prop::expression)
            .is_some_and(|e| is_nullish_shortcircuited(&e, compressor));
    }
    false
}

/// Find out if something is `== null`, or can short circuit into nullish. Used to optimize `?.` and `??`.
pub fn is_nullish(node: &Node, compressor: &Compressor) -> bool {
    if is_null_or_undefined(node, compressor) {
        return true;
    }
    is_nullish_shortcircuited(node, compressor)
}

// ---------------------------------------------------------------------------------------------
// has_side_effects

fn any_side_effects(list: &[Node], compressor: &Compressor) -> bool {
    list.iter().rev().any(|n| has_side_effects(n, compressor))
}

/// `node.has_side_effects(compressor)`: determine if expression might cause side effects. If there's
/// a possibility that a node may change something when it's executed, this returns true.
pub fn has_side_effects(node: &Node, compressor: &Compressor) -> bool {
    let c = compressor;
    let e = |p: Prop| child(node, p);
    let hse = |n: &Option<Node>| n.as_ref().is_some_and(|n| has_side_effects(n, c));
    for k in node.kind().chain() {
        match k {
            Kind::EmptyStatement | Kind::Constant | Kind::This | Kind::ImportMeta => return false,
            Kind::Block => return any_side_effects(&node.nodes(Prop::body), c),
            Kind::Call => {
                let expr = must(node, Prop::expression);
                if !is_callee_pure(node, c)
                    && (!is_call_pure(&expr, c) || has_side_effects(&expr, c))
                {
                    return true;
                }
                return any_side_effects(&node.nodes(Prop::args), c);
            }
            Kind::Switch | Kind::Case => {
                return hse(&e(Prop::expression)) || any_side_effects(&node.nodes(Prop::body), c);
            }
            Kind::Try => {
                return hse(&e(Prop::body)) || hse(&e(Prop::bcatch)) || hse(&e(Prop::bfinally));
            }
            Kind::If => {
                return hse(&e(Prop::condition))
                    || hse(&e(Prop::body))
                    || hse(&e(Prop::alternative));
            }
            Kind::DynamicImport => {
                // `import.source(x)` only compiles the module, which is side-effect free
                return node.str(Prop::phase).as_deref() != Some("source");
            }
            Kind::LabeledStatement | Kind::SimpleStatement => return hse(&e(Prop::body)),
            Kind::Lambda => return false,
            Kind::Class => {
                if hse(&e(Prop::extends_)) {
                    return true;
                }
                return any_side_effects(&node.nodes(Prop::properties), c);
            }
            Kind::ClassStaticBlock => return any_side_effects(&node.nodes(Prop::body), c),
            Kind::Assign => return true,
            Kind::Binary => return hse(&e(Prop::left)) || hse(&e(Prop::right)),
            Kind::Conditional => {
                return hse(&e(Prop::condition))
                    || hse(&e(Prop::consequent))
                    || hse(&e(Prop::alternative));
            }
            Kind::Unary => return unary_side_effects(&op_of(node)) || hse(&e(Prop::expression)),
            Kind::SymbolRef => {
                return !symbol_ref::is_declared(node, c)
                    && !pure_prop_access_globals_has(&node.str(Prop::name).unwrap_or_default());
            }
            Kind::SymbolClassProperty | Kind::SymbolDeclaration => return false,
            Kind::Object => return any_side_effects(&node.nodes(Prop::properties), c),
            Kind::ObjectKeyVal => {
                return computed_key(node) && hse(&e(Prop::key)) || hse(&e(Prop::value));
            }
            Kind::ClassProperty | Kind::ClassPrivateProperty => {
                return computed_key(node) && hse(&e(Prop::key))
                    || is_static(node) && hse(&e(Prop::value));
            }
            Kind::PrivateMethod
            | Kind::PrivateGetter
            | Kind::PrivateSetter
            | Kind::ConciseMethod
            | Kind::ObjectGetter
            | Kind::ObjectSetter => return computed_key(node) && hse(&e(Prop::key)),
            Kind::Array => return any_side_effects(&node.nodes(Prop::elements), c),
            Kind::Dot => {
                let expr = must(node, Prop::expression);
                if is_nullish(node, c) {
                    return has_side_effects(&expr, c);
                }
                if !node.get(Prop::optional).truthy() && may_throw_on_access(&expr, c) {
                    return true;
                }
                return has_side_effects(&expr, c);
            }
            Kind::Sub => {
                let expr = must(node, Prop::expression);
                if is_nullish(node, c) {
                    return has_side_effects(&expr, c);
                }
                if !node.get(Prop::optional).truthy() && may_throw_on_access(&expr, c) {
                    return true;
                }
                let property = has_side_effects(&must(node, Prop::property), c);
                if property && node.get(Prop::optional).truthy() {
                    return true; // "?." is a condition
                }
                return property || has_side_effects(&expr, c);
            }
            Kind::Chain => return hse(&e(Prop::expression)),
            Kind::Sequence => return any_side_effects(&node.nodes(Prop::expressions), c),
            Kind::Definitions => return any_side_effects(&node.nodes(Prop::definitions), c),
            Kind::VarDef => return !node.get(Prop::value).is_nullish(),
            Kind::TemplateSegment => return false,
            Kind::TemplateString => return any_side_effects(&node.nodes(Prop::segments), c),
            Kind::Node => return true,
            _ => {}
        }
    }
    true
}

// ---------------------------------------------------------------------------------------------
// may_throw

fn any_may_throw(list: &[Node], compressor: &Compressor) -> bool {
    list.iter().rev().any(|n| may_throw(n, compressor))
}

/// `node.may_throw(compressor)`: determine if expression may throw.
pub fn may_throw(node: &Node, compressor: &Compressor) -> bool {
    let c = compressor;
    let e = |p: Prop| child(node, p);
    let mt = |n: &Option<Node>| n.as_ref().is_some_and(|n| may_throw(n, c));
    for k in node.kind().chain() {
        match k {
            Kind::Constant
            | Kind::EmptyStatement
            | Kind::Lambda
            | Kind::SymbolDeclaration
            | Kind::This
            | Kind::ImportMeta => return false,
            Kind::Class => {
                if mt(&e(Prop::extends_)) {
                    return true;
                }
                return any_may_throw(&node.nodes(Prop::properties), c);
            }
            Kind::ClassStaticBlock => return any_may_throw(&node.nodes(Prop::body), c),
            Kind::Array => return any_may_throw(&node.nodes(Prop::elements), c),
            Kind::Assign => {
                if mt(&e(Prop::right)) {
                    return true;
                }
                if !c.has_directive("use strict").truthy()
                    && op_of(node) == "="
                    && e(Prop::left).is_some_and(|l| l.is(Kind::SymbolRef))
                {
                    return false;
                }
                return mt(&e(Prop::left));
            }
            Kind::Binary => return mt(&e(Prop::left)) || mt(&e(Prop::right)),
            Kind::Block => return any_may_throw(&node.nodes(Prop::body), c),
            Kind::Call => {
                if is_nullish(node, c) {
                    return false;
                }
                if any_may_throw(&node.nodes(Prop::args), c) {
                    return true;
                }
                if is_callee_pure(node, c) {
                    return false;
                }
                let expr = must(node, Prop::expression);
                if may_throw(&expr, c) {
                    return true;
                }
                return !expr.is(Kind::Lambda) || any_may_throw(&expr.nodes(Prop::body), c);
            }
            Kind::Case => {
                return mt(&e(Prop::expression)) || any_may_throw(&node.nodes(Prop::body), c);
            }
            Kind::Conditional => {
                return mt(&e(Prop::condition))
                    || mt(&e(Prop::consequent))
                    || mt(&e(Prop::alternative));
            }
            Kind::Definitions => return any_may_throw(&node.nodes(Prop::definitions), c),
            Kind::If => {
                return mt(&e(Prop::condition)) || mt(&e(Prop::body)) || mt(&e(Prop::alternative));
            }
            Kind::LabeledStatement => return mt(&e(Prop::body)),
            Kind::Object => return any_may_throw(&node.nodes(Prop::properties), c),
            Kind::ObjectKeyVal => {
                // `(computed && key.may_throw() || this.value) ? this.value.may_throw() : false`
                let cond =
                    computed_key(node) && mt(&e(Prop::key)) || node.get(Prop::value).truthy();
                return if cond { mt(&e(Prop::value)) } else { false };
            }
            Kind::ClassProperty | Kind::ClassPrivateProperty => {
                return computed_key(node) && mt(&e(Prop::key))
                    || is_static(node) && mt(&e(Prop::value));
            }
            Kind::ConciseMethod | Kind::ObjectGetter | Kind::ObjectSetter => {
                return computed_key(node) && mt(&e(Prop::key));
            }
            Kind::PrivateMethod | Kind::PrivateGetter | Kind::PrivateSetter => return false,
            Kind::Return => return mt(&e(Prop::value)),
            Kind::Sequence => return any_may_throw(&node.nodes(Prop::expressions), c),
            Kind::SimpleStatement => return mt(&e(Prop::body)),
            Kind::Dot => {
                if is_nullish(node, c) {
                    return false;
                }
                let expr = must(node, Prop::expression);
                return !node.get(Prop::optional).truthy() && may_throw_on_access(&expr, c)
                    || may_throw(&expr, c);
            }
            Kind::Sub => {
                if is_nullish(node, c) {
                    return false;
                }
                let expr = must(node, Prop::expression);
                return !node.get(Prop::optional).truthy() && may_throw_on_access(&expr, c)
                    || may_throw(&expr, c)
                    || mt(&e(Prop::property));
            }
            Kind::Chain => return mt(&e(Prop::expression)),
            Kind::Switch => {
                return mt(&e(Prop::expression)) || any_may_throw(&node.nodes(Prop::body), c);
            }
            Kind::SymbolRef => {
                return !symbol_ref::is_declared(node, c)
                    && !pure_prop_access_globals_has(&node.str(Prop::name).unwrap_or_default());
            }
            Kind::SymbolClassProperty => return false,
            Kind::Try => {
                return if node.get(Prop::bcatch).truthy() {
                    mt(&e(Prop::bcatch))
                } else {
                    mt(&e(Prop::body)) || mt(&e(Prop::bfinally))
                };
            }
            Kind::Unary => {
                if op_of(node) == "typeof"
                    && e(Prop::expression).is_some_and(|x| x.is(Kind::SymbolRef))
                {
                    return false;
                }
                return mt(&e(Prop::expression));
            }
            Kind::VarDef => {
                if !node.get(Prop::value).truthy() {
                    return false;
                }
                return mt(&e(Prop::value));
            }
            Kind::Node => return true,
            _ => {}
        }
    }
    true
}

// ---------------------------------------------------------------------------------------------
// is_constant_expression

/// What `is_constant_expression` answers: `false`, `true`, or `"f"` (a function that refers to
/// variables of `scope` that are the same ones where it is used).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConstExpr {
    False,
    True,
    /// `"f"`
    F,
}

impl ConstExpr {
    pub fn truthy(self) -> bool {
        self != ConstExpr::False
    }
    /// The JavaScript value: `false`, `true` or `"f"`.
    pub fn to_val(self) -> Val {
        match self {
            ConstExpr::False => Val::Bool(false),
            ConstExpr::True => Val::Bool(true),
            ConstExpr::F => Val::str("f"),
        }
    }
}

fn ce(b: bool) -> ConstExpr {
    if b { ConstExpr::True } else { ConstExpr::False }
}

fn all_refs_local(this: &Node, scope: Option<&Node>) -> ConstExpr {
    let mut result = ConstExpr::True;
    let is_arrow = this.is(Kind::Arrow);
    let enclosed = this.enclosed();
    let variables = this.variables();
    walk(this, |node, _| {
        if node.is(Kind::SymbolRef) {
            if has_flag(this, INLINED) {
                result = ConstExpr::False;
                return Ret::Abort;
            }
            if let Some(def) = node.definition() {
                let in_enclosed = enclosed
                    .as_ref()
                    .is_some_and(|en| en.borrow().iter().any(|d| std::rc::Rc::ptr_eq(d, &def)));
                let in_vars = {
                    let name = def.borrow().name.clone();
                    variables.as_ref().is_some_and(|v| v.borrow().has(&name))
                };
                if in_enclosed && !in_vars {
                    if let Some(scope) = scope {
                        let scope_def = scope.find_variable_of(node);
                        let ok = if def.borrow().undeclared {
                            scope_def.is_none()
                        } else {
                            scope_def.is_some_and(|s| std::rc::Rc::ptr_eq(&s, &def))
                        };
                        if ok {
                            result = ConstExpr::F;
                            return Ret::Skip;
                        }
                    }
                    result = ConstExpr::False;
                    return Ret::Abort;
                }
            }
            return Ret::Skip;
        }
        if node.is(Kind::This) && is_arrow {
            result = ConstExpr::False;
            return Ret::Abort;
        }
        Ret::Continue
    });
    result
}

/// `node.is_constant_expression(scope)`: determine if expression is constant. `scope` is optional
/// (`undefined`).
pub fn is_constant_expression_ce(node: &Node, scope: Option<&Node>) -> ConstExpr {
    for k in node.kind().chain() {
        match k {
            Kind::Constant => return ConstExpr::True,
            Kind::Class => {
                if let Some(ext) = child(node, Prop::extends_)
                    && !is_constant_expression_ce(&ext, scope).truthy()
                {
                    return ConstExpr::False;
                }
                for prop in node.nodes(Prop::properties) {
                    if computed_key(&prop)
                        && !child(&prop, Prop::key)
                            .is_some_and(|k| is_constant_expression_ce(&k, scope).truthy())
                    {
                        return ConstExpr::False;
                    }
                    if is_static(&prop)
                        && let Some(v) = child(&prop, Prop::value)
                        && !is_constant_expression_ce(&v, scope).truthy()
                    {
                        return ConstExpr::False;
                    }
                    if prop.is(Kind::ClassStaticBlock) {
                        return ConstExpr::False;
                    }
                }
                return all_refs_local(node, scope);
            }
            Kind::Lambda => return all_refs_local(node, scope),
            Kind::Unary => {
                return child(node, Prop::expression)
                    .map_or(ConstExpr::False, |e| is_constant_expression_ce(&e, None));
            }
            Kind::Binary => {
                let l = child(node, Prop::left)
                    .map_or(ConstExpr::False, |e| is_constant_expression_ce(&e, None));
                if !l.truthy() {
                    return l;
                }
                return child(node, Prop::right)
                    .map_or(ConstExpr::False, |e| is_constant_expression_ce(&e, None));
            }
            Kind::Array => {
                return ce(node
                    .nodes(Prop::elements)
                    .iter()
                    .all(|l| is_constant_expression_ce(l, None).truthy()));
            }
            Kind::Object => {
                return ce(node
                    .nodes(Prop::properties)
                    .iter()
                    .all(|l| is_constant_expression_ce(l, None).truthy()));
            }
            Kind::ObjectProperty => {
                return ce(!node.get(Prop::key).as_node().is_some()
                    && child(node, Prop::value)
                        .is_some_and(|v| is_constant_expression_ce(&v, None).truthy()));
            }
            Kind::Node => return ConstExpr::False,
            _ => {}
        }
    }
    ConstExpr::False
}

/// `node.is_constant_expression(scope)` as the JavaScript value: `false`, `true` or `"f"`.
pub fn is_constant_expression(node: &Node, scope: Option<&Node>) -> Val {
    is_constant_expression_ce(node, scope).to_val()
}

// ---------------------------------------------------------------------------------------------
// may_throw_on_access

/// `node.may_throw_on_access(compressor)`: returns true if this node may be null, undefined or
/// contain `AST_Accessor`.
pub fn may_throw_on_access(node: &Node, compressor: &Compressor) -> bool {
    !compressor.option_bool("pure_getters") || dot_throw(node, compressor)
}

/// `node._dot_throw(compressor)`.
pub fn dot_throw(node: &Node, compressor: &Compressor) -> bool {
    let c = compressor;
    for k in node.kind().chain() {
        match k {
            Kind::Null | Kind::Undefined => return true,
            Kind::Constant => return false,
            Kind::Array => return false,
            Kind::Object => {
                if !is_strict(c) {
                    return false;
                }
                return node
                    .nodes(Prop::properties)
                    .iter()
                    .rev()
                    .any(|p| dot_throw(p, c));
            }
            // Do not be as strict with classes as we are with objects.
            // Hopefully the community is not going to abuse static getters and setters.
            // https://github.com/terser/terser/issues/724#issuecomment-643655656
            Kind::Class => return false,
            Kind::ObjectGetter => return true,
            Kind::ObjectProperty => return false,
            Kind::Expansion => {
                return child(node, Prop::expression).is_some_and(|e| dot_throw(&e, c));
            }
            Kind::Function | Kind::Arrow => return false,
            Kind::UnaryPostfix => return false,
            Kind::UnaryPrefix => return op_of(node) == "void",
            Kind::Assign => {
                if node.get(Prop::logical).truthy() {
                    return true;
                }
                return op_of(node) == "="
                    && child(node, Prop::right).is_some_and(|r| dot_throw(&r, c));
            }
            Kind::Binary => {
                return lazy_op(&op_of(node))
                    && (child(node, Prop::left).is_some_and(|l| dot_throw(&l, c))
                        || child(node, Prop::right).is_some_and(|r| dot_throw(&r, c)));
            }
            Kind::Conditional => {
                return child(node, Prop::consequent).is_some_and(|x| dot_throw(&x, c))
                    || child(node, Prop::alternative).is_some_and(|x| dot_throw(&x, c));
            }
            Kind::Dot => {
                if !is_strict(c) {
                    return false;
                }
                if node.str(Prop::property).as_deref() == Some("prototype") {
                    return !child(node, Prop::expression)
                        .is_some_and(|e| e.is(Kind::Function) || e.is(Kind::Class));
                }
                return true;
            }
            Kind::Chain => return child(node, Prop::expression).is_some_and(|e| dot_throw(&e, c)),
            Kind::Sequence => return dot_throw(&node.tail_node(), c),
            Kind::SymbolRef => {
                if node.str(Prop::name).as_deref() == Some("arguments")
                    && node.symbol_scope().is_some_and(|s| s.is(Kind::Lambda))
                {
                    return false;
                }
                if has_flag(node, UNDEFINED) {
                    return true;
                }
                if !is_strict(c) {
                    return false;
                }
                if is_undeclared_ref(node) && symbol_ref::is_declared(node, c) {
                    return false;
                }
                if symbol_ref::is_immutable(node) {
                    return false;
                }
                let fixed = symbol_ref::fixed_value(node);
                return fixed.is_none_or(|f| dot_throw(&f, c));
            }
            Kind::Node => return is_strict(c),
            _ => {}
        }
    }
    is_strict(c)
}

// ---------------------------------------------------------------------------------------------
// is_lhs, negate

/// `is_lhs(node, parent)`: the node that is being assigned to (`++x`, `delete x`, `x = ...`,
/// `for (x in ...)`), `None` when `node` is not an assignment target in `parent`.
pub fn is_lhs(node: &Node, parent: Option<&Node>) -> Option<Node> {
    let parent = parent?;
    if parent.is(Kind::Unary) && unary_side_effects(&op_of(parent)) {
        return parent.node(Prop::expression);
    }
    if parent.is(Kind::Assign) && parent.node(Prop::left).is_some_and(|l| l.same(node)) {
        return Some(node.clone());
    }
    if parent.is(Kind::ForIn) && parent.node(Prop::init).is_some_and(|l| l.same(node)) {
        return Some(node.clone());
    }
    None
}

fn basic_negation(exp: &Node) -> Node {
    make_node(
        Kind::UnaryPrefix,
        Some(exp),
        &[
            (Prop::operator, Val::str("!")),
            (Prop::expression, Val::Node(exp.clone())),
        ],
    )
}

fn best(orig: &Node, alt: &Node, first_in_statement: bool) -> Node {
    let negated = basic_negation(orig);
    if first_in_statement {
        let stat = make_node(
            Kind::SimpleStatement,
            Some(alt),
            &[(Prop::body, Val::Node(alt.clone()))],
        );
        return if best_of_expression(&negated, &stat).same(&stat) {
            alt.clone()
        } else {
            negated
        };
    }
    best_of_expression(&negated, alt)
}

/// `node.negate(compressor, first_in_statement)`: negate an expression. The JavaScript throws
/// "Cannot negate a statement" for a statement; here it is negated like any node.
pub fn negate(node: &Node, compressor: &Compressor, first_in_statement: Option<bool>) -> Node {
    let first = first_in_statement.unwrap_or(false);
    for k in node.kind().chain() {
        match k {
            Kind::Statement => return basic_negation(node),
            Kind::Function | Kind::Class | Kind::Arrow => return basic_negation(node),
            Kind::UnaryPrefix => {
                if op_of(node) == "!" {
                    return must(node, Prop::expression);
                }
                return basic_negation(node);
            }
            Kind::Sequence => {
                let mut expressions = node.nodes(Prop::expressions);
                if let Some(last) = expressions.pop() {
                    expressions.push(negate(&last, compressor, None));
                }
                return make_sequence(node, expressions);
            }
            Kind::Conditional => {
                let self_ = ast_clone(node, false);
                self_.set(
                    Prop::consequent,
                    Val::Node(negate(&must(&self_, Prop::consequent), compressor, None)),
                );
                self_.set(
                    Prop::alternative,
                    Val::Node(negate(&must(&self_, Prop::alternative), compressor, None)),
                );
                return best(node, &self_, first);
            }
            Kind::Binary => {
                let self_ = ast_clone(node, false);
                let op = op_of(node);
                if compressor.option_bool("unsafe_comps") {
                    let flipped = match op.as_str() {
                        "<=" => Some(">"),
                        "<" => Some(">="),
                        ">=" => Some("<"),
                        ">" => Some("<="),
                        _ => None,
                    };
                    if let Some(f) = flipped {
                        self_.set(Prop::operator, Val::str(f));
                        return self_;
                    }
                }
                match op.as_str() {
                    "==" => {
                        self_.set(Prop::operator, Val::str("!="));
                        return self_;
                    }
                    "!=" => {
                        self_.set(Prop::operator, Val::str("=="));
                        return self_;
                    }
                    "===" => {
                        self_.set(Prop::operator, Val::str("!=="));
                        return self_;
                    }
                    "!==" => {
                        self_.set(Prop::operator, Val::str("==="));
                        return self_;
                    }
                    "&&" | "||" => {
                        self_.set(
                            Prop::operator,
                            Val::str(if op == "&&" { "||" } else { "&&" }),
                        );
                        let l = negate(&must(&self_, Prop::left), compressor, Some(first));
                        self_.set(Prop::left, Val::Node(l));
                        let r = negate(&must(&self_, Prop::right), compressor, None);
                        self_.set(Prop::right, Val::Node(r));
                        return best(node, &self_, first);
                    }
                    _ => {}
                }
                return basic_negation(node);
            }
            Kind::Node => return basic_negation(node),
            _ => {}
        }
    }
    basic_negation(node)
}

// ---------------------------------------------------------------------------------------------
// bitwise_negate

fn basic_bitwise_negation(exp: &Node) -> Node {
    make_node(
        Kind::UnaryPrefix,
        Some(exp),
        &[
            (Prop::operator, Val::str("~")),
            (Prop::expression, Val::Node(exp.clone())),
        ],
    )
}

/// `node.bitwise_negate(compressor, in_32_bit_context)`.
pub fn bitwise_negate(
    node: &Node,
    compressor: &mut Compressor,
    in_32_bit_context: Option<bool>,
) -> Node {
    for k in node.kind().chain() {
        match k {
            Kind::Number => {
                let value = node.get(Prop::value).as_num().unwrap_or(f64::NAN);
                let neg = !crate::js_ops::to_int32(value) as f64;
                if number_to_string(neg).len() > number_to_string(value).len() {
                    return basic_bitwise_negation(node);
                }
                return make_node(Kind::Number, Some(node), &[(Prop::value, Val::Num(neg))]);
            }
            Kind::UnaryPrefix => {
                let expr = must(node, Prop::expression);
                if op_of(node) == "~"
                    && (is_32_bit_integer(&expr, compressor)
                        || match in_32_bit_context {
                            Some(b) => b,
                            None => compressor.in_32_bit_context(false),
                        })
                {
                    return expr;
                }
                return basic_bitwise_negation(node);
            }
            Kind::Node => return basic_bitwise_negation(node),
            _ => {}
        }
    }
    basic_bitwise_negation(node)
}

// ---------------------------------------------------------------------------------------------
// Calls: is_callee_pure, is_call_pure

/// `makePredicate("Boolean decodeURI ... URIError")`.
fn global_pure_fns(name: &str) -> bool {
    matches!(
        name,
        "Boolean"
            | "decodeURI"
            | "decodeURIComponent"
            | "Date"
            | "encodeURI"
            | "encodeURIComponent"
            | "Error"
            | "escape"
            | "EvalError"
            | "isFinite"
            | "isNaN"
            | "Number"
            | "Object"
            | "parseFloat"
            | "parseInt"
            | "RangeError"
            | "ReferenceError"
            | "String"
            | "SyntaxError"
            | "TypeError"
            | "unescape"
            | "URIError"
    )
}

/// What `is_pure_builtin_call` reads from the compressor.
struct Builtin<'a>(&'a Compressor);

impl NativeOptions for Builtin<'_> {
    fn option_unsafe(&self) -> bool {
        self.0.option_bool("unsafe")
    }
    fn option_builtins_ecma(&self) -> f64 {
        self.0.option_num("builtins_ecma")
    }
}

impl BuiltinCompressor for Builtin<'_> {
    fn is_pure_native_fn(&self, name: &str) -> bool {
        self.0.is_pure_native_fn(name)
    }
    fn is_pure_native_static_fn(&self, global: &str, name: &str) -> bool {
        self.0.is_pure_native_static_fn(global, name)
    }
    fn is_undeclared_ref(&self, node: &Node) -> bool {
        is_undeclared_ref(node)
    }
    fn fixed_value(&self, symbol_ref_: &Node) -> Option<Node> {
        symbol_ref::fixed_value(symbol_ref_)
    }
}

/// `call.is_callee_pure(compressor)`: is the callee of this function pure?
pub fn is_callee_pure(call: &Node, compressor: &Compressor) -> bool {
    if compressor.option_bool("unsafe") {
        let expr = must(call, Prop::expression);
        if let Some(inner) = expr.node(Prop::expression)
            && inner.str(Prop::name).as_deref() == Some("hasOwnProperty")
        {
            let args = call.nodes(Prop::args);
            // `(first_arg = this.args[0] && this.args[0].evaluate(compressor)) == null`
            // || `first_arg.thedef && first_arg.thedef.undeclared`
            let nullish_or_undeclared = match args.first() {
                None => true,
                Some(a) => match evaluate::evaluate_ev(a, compressor) {
                    crate::js_ops::Ev::Undef | crate::js_ops::Ev::Null => true,
                    crate::js_ops::Ev::Node(n) => {
                        n.definition().is_some_and(|d| d.borrow().undeclared)
                    }
                    _ => false,
                },
            };
            if nullish_or_undeclared {
                return false;
            }
        }
        if is_undeclared_ref(&expr) && global_pure_fns(&expr.str(Prop::name).unwrap_or_default()) {
            return true;
        }
        if is_pure_builtin_call(&Builtin(compressor), call) {
            return true;
        }
    } else if compressor.option_bool("builtins_pure")
        && is_pure_builtin_call(&Builtin(compressor), call)
    {
        return true;
    }
    if call.is(Kind::New) && compressor.option_bool("pure_new") {
        return true;
    }
    if compressor.option_bool("side_effects") && has_annotation(call, PURE) {
        return true;
    }
    !compressor.pure_funcs(call)
}

/// `node.is_call_pure(compressor)`: if I call this, is it a pure function?
pub fn is_call_pure(node: &Node, compressor: &Compressor) -> bool {
    if !node.is(Kind::Dot) {
        return false;
    }
    if !compressor.option_bool("unsafe") {
        return false;
    }
    let expr = must(node, Prop::expression);
    let native_obj = if expr.is(Kind::Array) {
        Some("Array")
    } else if is_boolean(&expr) {
        Some("Boolean")
    } else if is_number(&expr, compressor) {
        Some("Number")
    } else if expr.is(Kind::RegExp) {
        Some("RegExp")
    } else if is_string(&expr, compressor) {
        Some("String")
    } else if !may_throw_on_access(node, compressor) {
        Some("Object")
    } else {
        None
    };
    match native_obj {
        Some(o) => {
            compressor.is_pure_native_method(o, &node.str(Prop::property).unwrap_or_default())
        }
        None => false,
    }
}

// ---------------------------------------------------------------------------------------------
// aborts and friends

/// `aborts(thing)`: `thing && thing.aborts()`: tell me if a statement aborts (the statement that
/// does, or `None`).
pub fn aborts(thing: Option<&Node>) -> Option<Node> {
    let thing = thing?;
    node_aborts(thing)
}

fn block_aborts(node: &Node) -> Option<Node> {
    node.nodes(Prop::body)
        .into_iter()
        .find(|s| aborts(Some(s)).is_some())
}

/// `node.aborts()`.
pub fn node_aborts(node: &Node) -> Option<Node> {
    for k in node.kind().chain() {
        match k {
            Kind::Import => return None,
            Kind::BlockStatement | Kind::SwitchBranch | Kind::ClassStaticBlock => {
                return block_aborts(node);
            }
            Kind::DefClass => {
                for prop in node.nodes(Prop::properties) {
                    if prop.is(Kind::ClassStaticBlock) && node_aborts(&prop).is_some() {
                        return Some(prop);
                    }
                }
                return None;
            }
            Kind::If => {
                let alt = child(node, Prop::alternative)?;
                aborts(child(node, Prop::body).as_ref())?;
                aborts(Some(&alt))?;
                return Some(node.clone());
            }
            Kind::Jump => return Some(node.clone()),
            Kind::Statement => return None,
            _ => {}
        }
    }
    None
}

/// `node.contains_this()`.
pub fn contains_this(node: &Node) -> bool {
    walk(node, |n, _| {
        if n.is(Kind::This) {
            return Ret::Abort;
        }
        if !n.same(node) && n.is(Kind::Scope) && !n.is(Kind::Arrow) {
            return Ret::Skip;
        }
        Ret::Continue
    })
}

fn par<V: Visitor + ?Sized>(tw: &V, n: isize) -> Option<Node> {
    if n == -1 {
        tw.self_node()
    } else if n >= 0 {
        tw.parent(n as usize)
    } else {
        None
    }
}

/// `is_modified(compressor, tw, node, value, level, immutable)`: is the node modified in place
/// (assigned to, called as a method with `this`, ...). The JavaScript returns the node or `true`;
/// callers only test its truthiness.
pub fn is_modified<V: Visitor + ?Sized>(
    compressor: &Compressor,
    tw: &V,
    node: &Node,
    value: Option<&Node>,
    level: usize,
    immutable: bool,
) -> bool {
    let parent = par(tw, level as isize);
    if is_lhs(node, parent.as_ref()).is_some() {
        return true;
    }
    let Some(parent) = parent else {
        return false;
    };
    if !immutable
        && parent.is(Kind::Call)
        && parent.node(Prop::expression).is_some_and(|e| e.same(node))
        && !value.is_some_and(|v| v.is(Kind::Arrow))
        && !value.is_some_and(|v| v.is(Kind::Class))
        && !is_callee_pure(&parent, compressor)
        && (!value.is_some_and(|v| v.is(Kind::Function))
            || !parent.is(Kind::New) && value.is_some_and(contains_this))
    {
        return true;
    }
    if parent.is(Kind::Array) {
        return is_modified(compressor, tw, &parent, Some(&parent), level + 1, false);
    }
    if parent.is(Kind::ObjectKeyVal) && parent.node(Prop::value).is_some_and(|v| v.same(node)) {
        let obj = par(tw, level as isize + 1);
        return match obj {
            Some(obj) => is_modified(compressor, tw, &obj, Some(&obj), level + 2, false),
            None => false,
        };
    }
    if parent.is(Kind::PropAccess) && parent.node(Prop::expression).is_some_and(|e| e.same(node)) {
        let prop = read_property(value, &parent.get(Prop::property));
        return !immutable && is_modified(compressor, tw, &parent, prop.as_ref(), level + 1, false);
    }
    false
}

/// `is_used_in_expression(tw)`: check if a node may be used by the expression it's in.
/// `void (0, 1, {node}, 2)` is false, `console.log(0, {node})` is true.
pub fn is_used_in_expression<V: Visitor + ?Sized>(tw: &V) -> bool {
    let mut p: isize = -1;
    loop {
        let node = par(tw, p);
        let Some(parent) = par(tw, p + 1) else {
            break;
        };
        if parent.is(Kind::Sequence) {
            let exprs = parent.nodes(Prop::expressions);
            let nth = node
                .as_ref()
                .and_then(|n| exprs.iter().position(|e| e.same(n)));
            let last = exprs.len() as isize - 1;
            if nth.map(|i| i as isize) != Some(last) {
                // Detect (0, x.noThis)() constructs
                let grandparent = par(tw, p + 2);
                if exprs.len() > 2
                    || exprs.len() == 1
                    || !requires_sequence_to_maintain_binding(
                        grandparent.as_ref(),
                        &parent,
                        &exprs[1],
                    )
                {
                    return false;
                }
                return true;
            } else {
                p += 1;
                continue;
            }
        }
        if parent.is(Kind::Unary) {
            let op = op_of(&parent);
            if op == "void" {
                return false;
            }
            if matches!(op.as_str(), "typeof" | "+" | "-" | "!" | "~") {
                p += 1;
                continue;
            }
        }
        if parent.is(Kind::SimpleStatement) || parent.is(Kind::LabeledStatement) {
            return false;
        }
        if parent.is(Kind::Scope) {
            return false;
        }
        return true;
    }
    true
}
