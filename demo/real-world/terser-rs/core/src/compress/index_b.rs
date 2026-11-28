//! `lib/compress/index.js`, second half: from `def_optimize(AST_UnaryPostfix ...)` (line 2101) to the end of
//! the file. Every `def_optimize` of that range, plus `binary_lift_sequences`, `flatten_object`,
//! `safe_to_flatten`, `is_nullish_check`, `unsafe_undefined_ref`, `lift_key` and the other helpers,
//! ported statement for statement.
//!
//! Each optimizer is the bare function Terser passes to `def_optimize` (`fn(self, compressor) -> node`);
//! the wrapper `def_optimize` adds (the `OPTIMIZED` flag, the `use asm` check) is `compress::optimize`,
//! which calls [`optimize_class`] for the classes in [`OPTIMIZE_KINDS`].
//!
//! JavaScript values: `evaluate` returns a [`Val`] (`Val::Node(self)` is "could not reduce"); a
//! missing required child (impossible in a parsed tree) reads as an empty `AST_Node` instead of
//! panicking, which no `instanceof` test accepts.
use super::common::make_void_0;
use super::compressor_flags::{FALSY, TRUTHY, UNDEFINED, UNUSED};
use super::compressor_flags::{clear_flag, has_flag, set_flag};
use super::index_a::{lift_sequences, opt_ast_lambda};
use super::inference::is_undeclared_ref;
use super::{Compressor, find_variable, optimize};

use super::common::equivalent_to;
use super::common::make_empty_function;
use super::common::{
    best_of, best_of_expression, get_value, is_identifier_atom, is_reachable,
    maintain_this_binding, make_node_from_constant, make_sequence, size,
};
use super::drop_side_effect_free::drop_side_effect_free;
use super::evaluate::{evaluate, is_constant};
use super::index_a::is_declared;
use super::inference::{
    bitwise_binop as bitwise_binop_has, bitwise_negate, contains_this, has_side_effects,
    is_32_bit_integer, is_bigint, is_boolean, is_nullish, is_number, is_number_or_bigint,
    is_string, is_undefined, lazy_op as lazy_op_has, may_throw, negate,
};
use super::inline::inline_into_symbolref;
use super::regexp_test;
use super::tighten_body::tighten_body;
use crate::js;
use crate::jsnum::number_to_string;
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::output::precedence;
use crate::scope::{CreateSymbol, Def, Fixed, def_val, same_def};
use crate::transform::{Out, ast_clone, make_node};
use crate::unicode::is_basic_identifier_string;
use crate::utils::first_in_statement;
use crate::val::{List, Val};
use crate::walk::{NOINLINE as _NOINLINE, has_annotation};
use crate::walk::{Ret, Visitor, computed_key};

/// What `def_optimize` is given: `optimizer(self, compressor)`.
pub type OptFn = fn(&Node, &mut Compressor) -> Node;

/// Every class that has a `def_optimize` in this half (line 2101 to the end of `index.js`).
pub const OPTIMIZE_KINDS: &[Kind] = &[
    Kind::UnaryPostfix,
    Kind::UnaryPrefix,
    Kind::Binary,
    Kind::SymbolExport,
    Kind::SymbolRef,
    Kind::Undefined,
    Kind::Infinity,
    Kind::NaN,
    Kind::Assign,
    Kind::DefaultAssign,
    Kind::Conditional,
    Kind::Boolean,
    Kind::Sub,
    Kind::Chain,
    Kind::Dot,
    Kind::Array,
    Kind::Object,
    Kind::RegExp,
    Kind::Return,
    Kind::Arrow,
    Kind::Function,
    Kind::Class,
    Kind::ClassStaticBlock,
    Kind::Yield,
    Kind::TemplateString,
    Kind::PrefixedTemplateString,
    Kind::ObjectProperty,
    Kind::ConciseMethod,
    Kind::ObjectKeyVal,
    Kind::Destructuring,
];

/// The function `def_optimize(AST_<kind>, ...)` is given, for a class of [`OPTIMIZE_KINDS`].
pub fn optimizer_of(kind: Kind) -> Option<OptFn> {
    Some(match kind {
        Kind::UnaryPostfix => opt_unary_postfix,
        Kind::UnaryPrefix => opt_unary_prefix,
        Kind::Binary => opt_binary,
        Kind::SymbolExport => opt_symbol_export,
        Kind::SymbolRef => opt_symbol_ref,
        Kind::Undefined => opt_undefined,
        Kind::Infinity => opt_infinity,
        Kind::NaN => opt_nan,
        Kind::Assign => opt_assign,
        Kind::DefaultAssign => opt_default_assign,
        Kind::Conditional => opt_conditional,
        Kind::Boolean => opt_boolean,
        Kind::Sub => opt_sub,
        Kind::Chain => opt_chain,
        Kind::Dot => opt_dot,
        Kind::Array => opt_array,
        Kind::Object => opt_object,
        Kind::RegExp => literals_in_boolean_context,
        Kind::Return => opt_return,
        Kind::Arrow => opt_ast_lambda,
        Kind::Function => opt_function,
        Kind::Class => opt_class,
        Kind::ClassStaticBlock => opt_class_static_block,
        Kind::Yield => opt_yield,
        Kind::TemplateString => opt_template_string,
        Kind::PrefixedTemplateString => opt_prefixed_template_string,
        Kind::ObjectProperty => lift_key,
        Kind::ConciseMethod => opt_concise_method,
        Kind::ObjectKeyVal => opt_object_key_val,
        Kind::Destructuring => opt_destructuring,
        _ => return None,
    })
}

/// The body of `def_optimize(AST_<kind>, fn)` without the `OPTIMIZED`/`use asm` wrapper (that is
/// `compress::optimize`). `kind` is one of [`OPTIMIZE_KINDS`]; any other class returns `node`.
pub fn optimize_class(kind: Kind, node: &Node, compressor: &mut Compressor) -> Node {
    match optimizer_of(kind) {
        Some(f) => f(node, compressor),
        None => node.clone(),
    }
}

// ---------------------------------------------------------------------------------------------
// Small helpers over the node model

fn nd(n: &Node, p: Prop) -> Node {
    n.node(p).unwrap_or_else(|| Node::new(Kind::Node, &[]))
}

fn op(n: &Node) -> String {
    n.str(Prop::operator)
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn is_op(n: &Node, o: &str) -> bool {
    n.str(Prop::operator).as_deref() == Some(o)
}

/// `n.<p> = v`, skipped for a class that does not declare `p` (JavaScript would add an ad-hoc field
/// that nothing reads).
fn put(n: &Node, p: Prop, v: Val) {
    if n.has(p) {
        n.set(p, v);
    }
}

fn val_is(v: &Val, n: &Node) -> bool {
    matches!(v, Val::Node(m) if m.same(n))
}

fn prop_is(parent: &Node, p: Prop, n: &Node) -> bool {
    val_is(&parent.get(p), n)
}

fn tr(n: &Node, c: &mut Compressor) -> Node {
    match n.transform(c) {
        Out::Node(x) => x,
        _ => n.clone(),
    }
}

fn mk(kind: Kind, orig: &Node, props: &[(Prop, Val)]) -> Node {
    make_node(kind, Some(orig), props)
}

/// `make_node(Kind, orig, src)` where `src` is itself a node: its properties are the props.
fn mk_from(kind: Kind, orig: &Node, src: &Node) -> Node {
    let props: Vec<(Prop, Val)> = kind.props().iter().map(|p| (*p, src.get(*p))).collect();
    make_node(kind, Some(orig), &props)
}

fn bin(orig: &Node, operator: &str, left: &Node, right: &Node) -> Node {
    mk(
        Kind::Binary,
        orig,
        &[
            (Prop::operator, operator.into()),
            (Prop::left, left.clone().into()),
            (Prop::right, right.clone().into()),
        ],
    )
}

fn unary_prefix(orig: &Node, operator: &str, expression: &Node) -> Node {
    mk(
        Kind::UnaryPrefix,
        orig,
        &[
            (Prop::operator, operator.into()),
            (Prop::expression, expression.clone().into()),
        ],
    )
}

fn number(orig: &Node, value: f64) -> Node {
    mk(Kind::Number, orig, &[(Prop::value, Val::Num(value))])
}

fn node_num(n: &Node) -> Option<f64> {
    if n.is(Kind::Number) {
        n.get(Prop::value).as_num()
    } else {
        None
    }
}

/// `node instanceof AST_Number && node.value === v`.
fn is_number_value(n: &Node, v: f64) -> bool {
    node_num(n) == Some(v)
}

/// `node.getValue() == s` for a node whose value is a string.
fn is_str_value(n: &Node, s: &str) -> bool {
    matches!(get_value(n), Val::Str(v) if &*v == s)
}

/// `PRECEDENCE[a] >= PRECEDENCE[b]` (false when either is `undefined`).
fn prec_ge(a: &str, b: &str) -> bool {
    matches!((precedence(a), precedence(b)), (Some(x), Some(y)) if x >= y)
}

/// `a === b` for the primitive values a node property holds.
fn val_strict_eq(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Undef, Val::Undef) | (Val::Null, Val::Null) => true,
        (Val::Bool(x), Val::Bool(y)) => x == y,
        (Val::Num(x), Val::Num(y)) => x == y,
        (Val::Str(x), Val::Str(y)) => x == y,
        _ => false,
    }
}

fn list_of(n: &Node, p: Prop) -> List {
    n.get(p)
        .as_list()
        .unwrap_or_else(|| std::rc::Rc::new(std::cell::RefCell::new(Vec::new())))
}

/// A string-valued property that a segment, string or symbol has.
fn str_prop(n: &Node, p: Prop) -> String {
    n.str(p).map(|s| s.to_string()).unwrap_or_default()
}

/// `compressor.option("ecma") >= n`.
fn ecma_at_least(c: &Compressor, n: f64) -> bool {
    c.option("ecma").as_num().is_some_and(|e| e >= n)
}

/// `n.fixed_value()` of `AST_Symbol` (index.js): the node the definition is fixed to.
fn fixed_value(sym: &Node) -> Option<Node> {
    let def = sym.definition()?;
    let d = def.borrow();
    d.fixed_value()
}

// ---------------------------------------------------------------------------------------------
// JavaScript value helpers

/// `parseFloat(s)`.
pub fn parse_float(s: &str) -> f64 {
    fn is_ws(c: char) -> bool {
        matches!(
            c,
            '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
                ..='\u{200a}'
                    | '\u{2028}'
                    | '\u{2029}'
                    | '\u{202f}'
                    | '\u{205f}'
                    | '\u{3000}'
                    | '\u{feff}'
        )
    }
    let t = s.trim_start_matches(is_ws);
    let b = t.as_bytes();
    let mut i = 0;
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    if t[i..].starts_with("Infinity") {
        return if neg {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let start = i;
    let mut digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        let mut j = i + 1;
        let mut frac = 0;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
            frac += 1;
        }
        if digits + frac > 0 {
            i = j;
            digits += frac;
        }
    }
    if digits == 0 {
        return f64::NAN;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    let v: f64 = t[start..i].parse().unwrap_or(f64::NAN);
    if neg { -v } else { v }
}

/// `ToInt32`.
pub fn to_int32(n: f64) -> i32 {
    if !n.is_finite() {
        return 0;
    }
    let m = n.trunc().rem_euclid(4294967296.0);
    (m as u64 as u32) as i32
}

/// `String(v)` / `"" + v` for the values `evaluate` can produce (and `undefined`).
pub fn to_js_string(v: &Val) -> String {
    match v {
        Val::Undef => "undefined".into(),
        Val::Null => "null".into(),
        Val::Bool(b) => b.to_string(),
        Val::Num(n) => number_to_string(*n),
        Val::Str(s) => s.to_string(),
        Val::List(l) => l
            .borrow()
            .iter()
            .map(|x| {
                if x.is_nullish() {
                    String::new()
                } else {
                    to_js_string(x)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Val::Regex(r) => format!("/{}/{}", r.0, r.1),
        _ => "[object Object]".into(),
    }
}

// ---------------------------------------------------------------------------------------------
// AST_Unary.lift_sequences, AST_UnaryPostfix, AST_UnaryPrefix

fn opt_unary_postfix(self_: &Node, compressor: &mut Compressor) -> Node {
    lift_sequences(self_, compressor)
}

fn opt_unary_prefix(self_: &Node, compressor: &mut Compressor) -> Node {
    let mut me = self_.clone();
    let mut e = nd(&me, Prop::expression);
    if is_op(&me, "delete")
        && !(e.is(Kind::SymbolRef)
            || e.is(Kind::PropAccess)
            || e.is(Kind::Chain)
            || is_identifier_atom(&e))
    {
        let t = mk(Kind::True, &me, &[]);
        return optimize(&make_sequence(&me, vec![e, t]), compressor);
    }
    // Short-circuit common `void 0`
    if is_op(&me, "void") && is_number_value(&e, 0.0) {
        return unsafe_undefined_ref(&me, compressor).unwrap_or(me);
    }
    let seq = lift_sequences(&me, compressor);
    if !seq.same(&me) {
        return seq;
    }
    if compressor.option_bool("side_effects") && is_op(&me, "void") {
        match drop_side_effect_free(&e, compressor, false) {
            Some(d) => {
                e = d;
                put(&me, Prop::expression, e.clone().into());
                return me;
            }
            None => {
                return optimize(&make_void_0(&me), compressor);
            }
        }
    }
    if compressor.in_boolean_context() {
        match op(&me).as_str() {
            "!" => {
                if e.is(Kind::UnaryPrefix) && is_op(&e, "!") {
                    // !!foo ==> foo, if we're in boolean context
                    return nd(&e, Prop::expression);
                }
                if e.is(Kind::Binary) {
                    let fis = first_in_statement(compressor);
                    let negated = negate(&e, compressor, Some(fis));
                    me = best_of(compressor, &me, &negated);
                }
            }
            "typeof" => {
                // typeof always returns a non-empty string, thus it's always true in booleans
                // And we don't need to check if it's undeclared, because in typeof, that's OK
                let n = if e.is(Kind::SymbolRef) {
                    mk(Kind::True, &me, &[])
                } else {
                    let t = mk(Kind::True, &me, &[]);
                    make_sequence(&me, vec![e, t])
                };
                return optimize(&n, compressor);
            }
            _ => {}
        }
    }
    if is_op(&me, "-") && e.is(Kind::Infinity) {
        e = tr(&e, compressor);
    }
    if e.is(Kind::Binary)
        && (is_op(&me, "+") || is_op(&me, "-"))
        && (is_op(&e, "*") || is_op(&e, "/") || is_op(&e, "%"))
    {
        let el = nd(&e, Prop::left);
        return mk(
            Kind::Binary,
            &me,
            &[
                (Prop::operator, op(&e).into()),
                (
                    Prop::left,
                    mk(
                        Kind::UnaryPrefix,
                        &el,
                        &[
                            (Prop::operator, op(&me).into()),
                            (Prop::expression, el.clone().into()),
                        ],
                    )
                    .into(),
                ),
                (Prop::right, nd(&e, Prop::right).into()),
            ],
        );
    }

    if compressor.option_bool("evaluate") {
        // ~~x => x (in 32-bit context)
        // ~~{32 bit integer} => {32 bit integer}
        let me_expr = nd(&me, Prop::expression);
        if is_op(&me, "~")
            && me_expr.is(Kind::UnaryPrefix)
            && is_op(&me_expr, "~")
            && (compressor.in_32_bit_context(false)
                || is_32_bit_integer(&nd(&me_expr, Prop::expression), compressor))
        {
            return nd(&me_expr, Prop::expression);
        }

        // ~(x ^ y) => x ^ ~y
        if is_op(&me, "~") && e.is(Kind::Binary) && is_op(&e, "^") {
            let el = nd(&e, Prop::left);
            if el.is(Kind::UnaryPrefix) && is_op(&el, "~") {
                // ~(~x ^ y) => x ^ y
                let n = bitwise_negate(&el, compressor, Some(true));
                put(&e, Prop::left, n.into());
            } else {
                let er = nd(&e, Prop::right);
                let n = bitwise_negate(&er, compressor, Some(true));
                put(&e, Prop::right, n.into());
            }
            return e;
        }
    }

    if !is_op(&me, "-")
        // avoid infinite recursion of numerals
        || !(e.is(Kind::Number) || e.is(Kind::Infinity) || e.is(Kind::BigInt))
    {
        let ev = evaluate(&me, compressor);
        if !val_is(&ev, &me) {
            let n = optimize(&make_node_from_constant(&ev, &me), compressor);
            return best_of(compressor, &n, &me);
        }
    }
    me
}

// ---------------------------------------------------------------------------------------------
// AST_Binary

/// `AST_Binary.lift_sequences(compressor)` (also `AST_Assign`'s).
pub fn binary_lift_sequences(this: &Node, compressor: &mut Compressor) -> Node {
    if compressor.option_bool("sequences") {
        let left = nd(this, Prop::left);
        if left.is(Kind::Sequence) {
            let mut x = left.nodes(Prop::expressions);
            let e = ast_clone(this, false);
            put(&e, Prop::left, x.pop().into());
            x.push(e);
            return optimize(&make_sequence(this, x), compressor);
        }
        let right = nd(this, Prop::right);
        if right.is(Kind::Sequence) && !has_side_effects(&left, compressor) {
            let assign = is_op(this, "=") && left.is(Kind::SymbolRef);
            let x = right.nodes(Prop::expressions);
            let last = x.len().saturating_sub(1);
            let mut i = 0;
            while i < last {
                if !assign && has_side_effects(&x[i], compressor) {
                    break;
                }
                i += 1;
            }
            if i == last {
                let mut x = x;
                let e = ast_clone(this, false);
                put(&e, Prop::right, x.pop().into());
                x.push(e);
                return optimize(&make_sequence(this, x), compressor);
            } else if i > 0 {
                let e = ast_clone(this, false);
                put(
                    &e,
                    Prop::right,
                    make_sequence(&right, x[i..].to_vec()).into(),
                );
                let mut x: Vec<Node> = x[..i].to_vec();
                x.push(e);
                return optimize(&make_sequence(this, x), compressor);
            }
        }
    }
    this.clone()
}

fn commutative_operator(o: &str) -> bool {
    matches!(o, "==" | "===" | "!=" | "!==" | "*" | "&" | "|" | "^")
}

/// `is_object(node)`.
fn is_object(node: &Option<Node>) -> bool {
    node.as_ref().is_some_and(|n| {
        n.is(Kind::Array) || n.is(Kind::Lambda) || n.is(Kind::Object) || n.is(Kind::Class)
    })
}

fn reversible(me: &Node, compressor: &mut Compressor) -> bool {
    let l = nd(me, Prop::left);
    let r = nd(me, Prop::right);
    is_constant(&l)
        || is_constant(&r)
        || (!has_side_effects(&l, compressor) && !has_side_effects(&r, compressor))
}

fn reverse(me: &Node, compressor: &mut Compressor, operator: Option<&str>) {
    if reversible(me, compressor) {
        if let Some(o) = operator {
            put(me, Prop::operator, o.into());
        }
        let tmp = me.get(Prop::left);
        put(me, Prop::left, me.get(Prop::right));
        put(me, Prop::right, tmp);
    }
}

fn booleanify_int(
    compressor: &Compressor,
    orig_not: &dyn Fn(&Node) -> Node,
    node: &Node,
    truthy: bool,
) -> Node {
    if truthy {
        if compressor.in_boolean_context() {
            node.clone()
        } else {
            orig_not(&orig_not(node))
        }
    } else {
        orig_not(node)
    }
}

fn opt_binary(self_: &Node, compressor: &mut Compressor) -> Node {
    let mut me = self_.clone();
    if compressor.option_bool("lhs_constants") && commutative_operator(&op(&me)) {
        let l = nd(&me, Prop::left);
        let r = nd(&me, Prop::right);
        if is_constant(&r) && !is_constant(&l) {
            // if right is a constant, whatever side effects the left side might have could not
            // influence the result.  hence, force switch.
            if !(l.is(Kind::Binary) && prec_ge(&op(&l), &op(&me))) {
                reverse(&me, compressor, None);
            }
        }
    }
    me = binary_lift_sequences(&me, compressor);
    if compressor.option_bool("comparisons") {
        let o = op(&me);
        match o.as_str() {
            "===" | "!==" | "==" | "!=" => {
                let mut is_strict_comparison = false;
                if o == "===" || o == "!==" {
                    is_strict_comparison = true;
                    let l = nd(&me, Prop::left);
                    let r = nd(&me, Prop::right);
                    if (is_string(&l, compressor) && is_string(&r, compressor))
                        || (is_number(&l, compressor) && is_number(&r, compressor))
                        || (is_bigint(&l, compressor) && is_bigint(&r, compressor))
                        || (is_boolean(&l) && is_boolean(&r))
                        || equivalent_to(&l, &r)
                    {
                        put(&me, Prop::operator, o[..2].into());
                    }
                }
                // XXX: intentionally falling down to the next case
                let l = nd(&me, Prop::left);
                let r = nd(&me, Prop::right);
                if !is_strict_comparison && is_undefined(&l, compressor) {
                    // void 0 == x => null == x
                    put(&me, Prop::left, mk(Kind::Null, &l, &[]).into());
                } else if !is_strict_comparison && is_undefined(&r, compressor) {
                    // x == void 0 => x == null
                    put(&me, Prop::right, mk(Kind::Null, &r, &[]).into());
                } else if compressor.option_bool("typeofs")
                    // "undefined" == typeof x => undefined === x
                    && l.is(Kind::String)
                    && is_str_value(&l, "undefined")
                    && r.is(Kind::UnaryPrefix)
                    && is_op(&r, "typeof")
                {
                    let expr = nd(&r, Prop::expression);
                    let ok = if expr.is(Kind::SymbolRef) {
                        is_declared(&expr, compressor)
                    } else {
                        !(expr.is(Kind::PropAccess) && compressor.option_bool("ie8"))
                    };
                    if ok {
                        put(&me, Prop::right, expr.into());
                        let v = optimize(&make_void_0(&l), compressor);
                        put(&me, Prop::left, v.into());
                        if op(&me).len() == 2 {
                            put(&me, Prop::operator, format!("{}=", op(&me)).into());
                        }
                    }
                } else if compressor.option_bool("typeofs")
                    // typeof x === "undefined" => x === undefined
                    && l.is(Kind::UnaryPrefix)
                    && is_op(&l, "typeof")
                    && r.is(Kind::String)
                    && is_str_value(&r, "undefined")
                {
                    let expr = nd(&l, Prop::expression);
                    let ok = if expr.is(Kind::SymbolRef) {
                        is_declared(&expr, compressor)
                    } else {
                        !(expr.is(Kind::PropAccess) && compressor.option_bool("ie8"))
                    };
                    if ok {
                        put(&me, Prop::left, expr.into());
                        let v = optimize(&make_void_0(&r), compressor);
                        put(&me, Prop::right, v.into());
                        if op(&me).len() == 2 {
                            put(&me, Prop::operator, format!("{}=", op(&me)).into());
                        }
                    }
                } else if l.is(Kind::SymbolRef)
                    // obj !== obj => false
                    && r.is(Kind::SymbolRef)
                    && matches!((l.definition(), r.definition()), (Some(a), Some(b)) if same_def(&a, &b))
                    && is_object(&fixed_value(&l))
                {
                    let kind = if op(&me).starts_with('=') {
                        Kind::True
                    } else {
                        Kind::False
                    };
                    return mk(kind, &me, &[]);
                } else if is_32_bit_integer(&l, compressor) && is_32_bit_integer(&r, compressor) {
                    let not = |node: &Node| unary_prefix(node, "!", node);

                    // The only falsy 32-bit integer is 0
                    if is_number_value(&l, 0.0) {
                        return booleanify_int(compressor, &not, &r, op(&me).starts_with('!'));
                    }
                    if is_number_value(&r, 0.0) {
                        return booleanify_int(compressor, &not, &l, op(&me).starts_with('!'));
                    }

                    // Mask all-bits check
                    // (x & 0xFF) != 0xFF => !(~x & 0xFF)
                    let and_op = if l.is(Kind::Binary) {
                        Some(l.clone())
                    } else if r.is(Kind::Binary) {
                        Some(r.clone())
                    } else {
                        None
                    };
                    if let Some(and_op) = and_op {
                        let mask = if and_op.same(&l) {
                            r.clone()
                        } else {
                            l.clone()
                        };
                        if is_op(&and_op, "&")
                            && mask.is(Kind::Number)
                            && is_32_bit_integer(&mask, compressor)
                        {
                            let al = nd(&and_op, Prop::left);
                            let ar = nd(&and_op, Prop::right);
                            let x = if equivalent_to(&al, &mask) {
                                Some(ar)
                            } else if equivalent_to(&ar, &mask) {
                                Some(al)
                            } else {
                                None
                            };
                            if let Some(x) = x {
                                let inner = mk(
                                    Kind::Binary,
                                    &me,
                                    &[
                                        (Prop::operator, "&".into()),
                                        (Prop::left, mask.clone().into()),
                                        (Prop::right, unary_prefix(&me, "~", &x).into()),
                                    ],
                                );
                                let optimized = booleanify_int(
                                    compressor,
                                    &not,
                                    &inner,
                                    op(&me).starts_with('!'),
                                );
                                return best_of(compressor, &optimized, &me);
                            }
                        }
                    }
                }
            }
            "&&" | "||" => {
                let mut lhs = nd(&me, Prop::left);
                if is_op(&lhs, &o) {
                    lhs = nd(&lhs, Prop::right);
                }
                let right = nd(&me, Prop::right);
                if lhs.is(Kind::Binary)
                    && is_op(&lhs, if o == "&&" { "!==" } else { "===" })
                    && right.is(Kind::Binary)
                    && op(&lhs) == op(&right)
                {
                    let ll = nd(&lhs, Prop::left);
                    let rl = nd(&right, Prop::left);
                    if ((is_undefined(&ll, compressor) && rl.is(Kind::Null))
                        || (ll.is(Kind::Null) && is_undefined(&rl, compressor)))
                        && !has_side_effects(&nd(&lhs, Prop::right), compressor)
                        && equivalent_to(&nd(&lhs, Prop::right), &nd(&right, Prop::right))
                    {
                        let lop = op(&lhs);
                        let mut combined = bin(
                            &me,
                            &lop[..lop.len() - 1],
                            &mk(Kind::Null, &me, &[]),
                            &nd(&lhs, Prop::right),
                        );
                        if !lhs.same(&nd(&me, Prop::left)) {
                            combined = bin(
                                &me,
                                &op(&me),
                                &nd(&nd(&me, Prop::left), Prop::left),
                                &combined,
                            );
                        }
                        return combined;
                    }
                }
            }
            _ => {}
        }
    }
    if is_op(&me, "+") && compressor.in_boolean_context() {
        let ll = evaluate(&nd(&me, Prop::left), compressor);
        let rr = evaluate(&nd(&me, Prop::right), compressor);
        if ll.truthy() && matches!(ll, Val::Str(_)) {
            let t = mk(Kind::True, &me, &[]);
            return optimize(
                &make_sequence(&me, vec![nd(&me, Prop::right), t]),
                compressor,
            );
        }
        if rr.truthy() && matches!(rr, Val::Str(_)) {
            let t = mk(Kind::True, &me, &[]);
            return optimize(
                &make_sequence(&me, vec![nd(&me, Prop::left), t]),
                compressor,
            );
        }
    }
    if compressor.option_bool("comparisons") && is_boolean(&me) {
        let parent = compressor.parent(0);
        if !parent.as_ref().is_some_and(|p| p.is(Kind::Binary))
            || parent.as_ref().is_some_and(|p| p.is(Kind::Assign))
        {
            let fis = first_in_statement(compressor);
            let neg = negate(&me, compressor, Some(fis));
            let negated = unary_prefix(&me, "!", &neg);
            me = best_of(compressor, &me, &negated);
        }
        if compressor.option_bool("unsafe_comps") {
            match op(&me).as_str() {
                "<" => reverse(&me, compressor, Some(">")),
                "<=" => reverse(&me, compressor, Some(">=")),
                _ => {}
            }
        }
    }
    if is_op(&me, "+") {
        let l = nd(&me, Prop::left);
        let r = nd(&me, Prop::right);
        if r.is(Kind::String) && is_str_value(&r, "") && is_string(&l, compressor) {
            return l;
        }
        if l.is(Kind::String) && is_str_value(&l, "") && is_string(&r, compressor) {
            return r;
        }
        if l.is(Kind::Binary)
            && is_op(&l, "+")
            && nd(&l, Prop::left).is(Kind::String)
            && is_str_value(&nd(&l, Prop::left), "")
            && is_string(&r, compressor)
        {
            put(&me, Prop::left, nd(&l, Prop::right).into());
            return me;
        }
    }
    if compressor.option_bool("evaluate") {
        match op(&me).as_str() {
            "&&" => {
                let left = nd(&me, Prop::left);
                let ll = if has_flag(&left, TRUTHY) {
                    Val::Bool(true)
                } else if has_flag(&left, FALSY) {
                    Val::Bool(false)
                } else {
                    evaluate(&left, compressor)
                };
                if !ll.truthy() {
                    let n = maintain_this_binding(
                        compressor.parent(0).as_ref(),
                        &compressor.self_node().unwrap_or_else(|| left.clone()),
                        left.clone(),
                    );
                    return optimize(&n, compressor);
                } else if !matches!(ll, Val::Node(_)) {
                    return optimize(
                        &make_sequence(&me, vec![left, nd(&me, Prop::right)]),
                        compressor,
                    );
                }
                let rr = evaluate(&nd(&me, Prop::right), compressor);
                if !rr.truthy() {
                    if compressor.in_boolean_context() {
                        let f = mk(Kind::False, &me, &[]);
                        return optimize(&make_sequence(&me, vec![left, f]), compressor);
                    } else {
                        set_flag(&me, FALSY);
                    }
                } else if !matches!(rr, Val::Node(_)) {
                    let parent = compressor.parent(0);
                    let cs = compressor.self_node();
                    if parent.as_ref().is_some_and(|p| {
                        is_op(p, "&&") && cs.as_ref().is_some_and(|s| prop_is(p, Prop::left, s))
                    }) || compressor.in_boolean_context()
                    {
                        return optimize(&nd(&me, Prop::left), compressor);
                    }
                }
                // x || false && y ---> x ? y : false
                let left = nd(&me, Prop::left);
                if is_op(&left, "||") {
                    let lr = evaluate(&nd(&left, Prop::right), compressor);
                    if !lr.truthy() {
                        let n = mk(
                            Kind::Conditional,
                            &me,
                            &[
                                (Prop::condition, nd(&left, Prop::left).into()),
                                (Prop::consequent, nd(&me, Prop::right).into()),
                                (Prop::alternative, nd(&left, Prop::right).into()),
                            ],
                        );
                        return optimize(&n, compressor);
                    }
                }
            }
            "||" => {
                let left = nd(&me, Prop::left);
                let ll = if has_flag(&left, TRUTHY) {
                    Val::Bool(true)
                } else if has_flag(&left, FALSY) {
                    Val::Bool(false)
                } else {
                    evaluate(&left, compressor)
                };
                if !ll.truthy() {
                    return optimize(
                        &make_sequence(&me, vec![left, nd(&me, Prop::right)]),
                        compressor,
                    );
                } else if !matches!(ll, Val::Node(_)) {
                    let n = maintain_this_binding(
                        compressor.parent(0).as_ref(),
                        &compressor.self_node().unwrap_or_else(|| left.clone()),
                        left.clone(),
                    );
                    return optimize(&n, compressor);
                }
                let rr = evaluate(&nd(&me, Prop::right), compressor);
                if !rr.truthy() {
                    let parent = compressor.parent(0);
                    let cs = compressor.self_node();
                    if parent.as_ref().is_some_and(|p| {
                        is_op(p, "||") && cs.as_ref().is_some_and(|s| prop_is(p, Prop::left, s))
                    }) || compressor.in_boolean_context()
                    {
                        return optimize(&nd(&me, Prop::left), compressor);
                    }
                } else if !matches!(rr, Val::Node(_)) {
                    if compressor.in_boolean_context() {
                        let t = mk(Kind::True, &me, &[]);
                        return optimize(&make_sequence(&me, vec![left, t]), compressor);
                    } else {
                        set_flag(&me, TRUTHY);
                    }
                }
                let left = nd(&me, Prop::left);
                if is_op(&left, "&&") {
                    let lr = evaluate(&nd(&left, Prop::right), compressor);
                    if lr.truthy() && !matches!(lr, Val::Node(_)) {
                        let n = mk(
                            Kind::Conditional,
                            &me,
                            &[
                                (Prop::condition, nd(&left, Prop::left).into()),
                                (Prop::consequent, nd(&left, Prop::right).into()),
                                (Prop::alternative, nd(&me, Prop::right).into()),
                            ],
                        );
                        return optimize(&n, compressor);
                    }
                }
            }
            "??" => {
                let left = nd(&me, Prop::left);
                if is_nullish(&left, compressor) {
                    return nd(&me, Prop::right);
                }

                let ll = evaluate(&left, compressor);
                if !matches!(ll, Val::Node(_)) {
                    // if we know the value for sure we can simply compute right away.
                    return if ll.is_nullish() {
                        nd(&me, Prop::right)
                    } else {
                        nd(&me, Prop::left)
                    };
                }

                if compressor.in_boolean_context() {
                    let rr = evaluate(&nd(&me, Prop::right), compressor);
                    if !matches!(rr, Val::Node(_)) && !rr.truthy() {
                        return nd(&me, Prop::left);
                    }
                }
            }
            _ => {}
        }
        let mut associative = true;
        let o = op(&me);
        'sw: {
            if o == "+" {
                // (x + "foo") + "bar" => x + "foobar"
                let l = nd(&me, Prop::left);
                let r = nd(&me, Prop::right);
                if r.is(Kind::Constant)
                    && l.is(Kind::Binary)
                    && is_op(&l, "+")
                    && is_string(&l, compressor)
                {
                    let binary = bin(&me, "+", &nd(&l, Prop::right), &r);
                    let rr = optimize(&binary, compressor);
                    if !binary.same(&rr) {
                        me = bin(&me, "+", &nd(&l, Prop::left), &rr);
                    }
                }
                // (x + "foo") + ("bar" + y) => (x + "foobar") + y
                let l = nd(&me, Prop::left);
                let r = nd(&me, Prop::right);
                if l.is(Kind::Binary)
                    && is_op(&l, "+")
                    && is_string(&l, compressor)
                    && r.is(Kind::Binary)
                    && is_op(&r, "+")
                    && is_string(&r, compressor)
                {
                    let binary = bin(&me, "+", &nd(&l, Prop::right), &nd(&r, Prop::left));
                    let m = optimize(&binary, compressor);
                    if !binary.same(&m) {
                        me = bin(
                            &me,
                            "+",
                            &bin(&l, "+", &nd(&l, Prop::left), &m),
                            &nd(&r, Prop::right),
                        );
                    }
                }
                // a + -b => a - b
                let l = nd(&me, Prop::left);
                let r = nd(&me, Prop::right);
                if r.is(Kind::UnaryPrefix) && is_op(&r, "-") && is_number_or_bigint(&l, compressor)
                {
                    me = bin(&me, "-", &l, &nd(&r, Prop::expression));
                    break 'sw;
                }
                // -a + b => b - a
                if l.is(Kind::UnaryPrefix)
                    && is_op(&l, "-")
                    && reversible(&me, compressor)
                    && is_number_or_bigint(&r, compressor)
                {
                    me = bin(&me, "-", &r, &nd(&l, Prop::expression));
                    break 'sw;
                }
                // `foo${bar}baz` + 1 => `foo${bar}baz1`
                if l.is(Kind::TemplateString) {
                    let rv = evaluate(&r, compressor);
                    if !val_is(&rv, &r) {
                        if let Some(last) = l.nodes(Prop::segments).last() {
                            let v = str_prop(last, Prop::value) + &to_js_string(&rv);
                            put(last, Prop::value, v.into());
                        }
                        return l;
                    }
                }
                // 1 + `foo${bar}baz` => `1foo${bar}baz`
                if r.is(Kind::TemplateString) {
                    let lv = evaluate(&l, compressor);
                    if !val_is(&lv, &l) {
                        if let Some(first) = r.nodes(Prop::segments).first() {
                            let v = to_js_string(&lv) + &str_prop(first, Prop::value);
                            put(first, Prop::value, v.into());
                        }
                        return r;
                    }
                }
                // `1${bar}2` + `foo${bar}baz` => `1${bar}2foo${bar}baz`
                if l.is(Kind::TemplateString) && r.is(Kind::TemplateString) {
                    let segments = list_of(&l, Prop::segments);
                    let rsegs = r.nodes(Prop::segments);
                    let last = segments.borrow().last().and_then(Val::as_node);
                    if let (Some(last), Some(first)) = (last, rsegs.first()) {
                        let v = str_prop(&last, Prop::value) + &str_prop(first, Prop::value);
                        put(&last, Prop::value, v.into());
                    }
                    for s in rsegs.iter().skip(1) {
                        segments.borrow_mut().push(Val::Node(s.clone()));
                    }
                    return l;
                }
            }
            // `case "+"` falls through into `case "*"`, which sets this
            if o == "+" || o == "*" {
                associative = compressor.option_bool("unsafe_math");
            }
            if matches!(o.as_str(), "+" | "*" | "&" | "|" | "^") {
                // a + +b => +b + a
                let l = nd(&me, Prop::left);
                let r = nd(&me, Prop::right);
                if is_number_or_bigint(&l, compressor)
                    && is_number_or_bigint(&r, compressor)
                    && reversible(&me, compressor)
                    && !(l.is(Kind::Binary) && op(&l) != op(&me) && prec_ge(&op(&l), &op(&me)))
                {
                    let reversed = bin(&me, &op(&me), &r, &l);
                    if r.is(Kind::Constant) && !l.is(Kind::Constant) {
                        me = best_of(compressor, &reversed, &me);
                    } else {
                        me = best_of(compressor, &me, &reversed);
                    }
                }
                if associative && is_number_or_bigint(&me, compressor) {
                    // a + (b + c) => (a + b) + c
                    let r = nd(&me, Prop::right);
                    if r.is(Kind::Binary) && op(&r) == op(&me) {
                        let l = nd(&me, Prop::left);
                        let inner = mk(
                            Kind::Binary,
                            &l,
                            &[
                                (Prop::operator, op(&me).into()),
                                (Prop::left, l.clone().into()),
                                (Prop::right, nd(&r, Prop::left).into()),
                                (Prop::start, l.get(Prop::start)),
                                (Prop::end, nd(&r, Prop::left).get(Prop::end)),
                            ],
                        );
                        me = bin(&me, &op(&me), &inner, &nd(&r, Prop::right));
                    }
                    // (n + 2) + 3 => 5 + n
                    // (2 * n) * 3 => 6 + n
                    let l = nd(&me, Prop::left);
                    let r = nd(&me, Prop::right);
                    if r.is(Kind::Constant) && l.is(Kind::Binary) && op(&l) == op(&me) {
                        let ll = nd(&l, Prop::left);
                        let lr = nd(&l, Prop::right);
                        if ll.is(Kind::Constant) {
                            let inner = mk(
                                Kind::Binary,
                                &l,
                                &[
                                    (Prop::operator, op(&me).into()),
                                    (Prop::left, ll.clone().into()),
                                    (Prop::right, r.clone().into()),
                                    (Prop::start, ll.get(Prop::start)),
                                    (Prop::end, r.get(Prop::end)),
                                ],
                            );
                            me = bin(&me, &op(&me), &inner, &lr);
                        } else if lr.is(Kind::Constant) {
                            let inner = mk(
                                Kind::Binary,
                                &l,
                                &[
                                    (Prop::operator, op(&me).into()),
                                    (Prop::left, lr.clone().into()),
                                    (Prop::right, r.clone().into()),
                                    (Prop::start, lr.get(Prop::start)),
                                    (Prop::end, r.get(Prop::end)),
                                ],
                            );
                            me = bin(&me, &op(&me), &inner, &ll);
                        }
                    }
                    // (a | 1) | (2 | d) => (3 | a) | b
                    let l = nd(&me, Prop::left);
                    let r = nd(&me, Prop::right);
                    if l.is(Kind::Binary)
                        && op(&l) == op(&me)
                        && nd(&l, Prop::right).is(Kind::Constant)
                        && r.is(Kind::Binary)
                        && op(&r) == op(&me)
                        && nd(&r, Prop::left).is(Kind::Constant)
                    {
                        let ll = nd(&l, Prop::left);
                        let lr = nd(&l, Prop::right);
                        let rl = nd(&r, Prop::left);
                        let inner2 = mk(
                            Kind::Binary,
                            &ll,
                            &[
                                (Prop::operator, op(&me).into()),
                                (Prop::left, lr.clone().into()),
                                (Prop::right, rl.clone().into()),
                                (Prop::start, lr.get(Prop::start)),
                                (Prop::end, rl.get(Prop::end)),
                            ],
                        );
                        let inner = bin(&l, &op(&me), &inner2, &ll);
                        me = bin(&me, &op(&me), &inner, &nd(&r, Prop::right));
                    }
                }
            }
        }

        // bitwise ops
        if bitwise_binop_has(&op(&me)) {
            // Use De Morgan's laws
            // z & (X | y)
            // => z & X (given y & z === 0)
            // => z & X | {y & z} (given y & z !== 0)
            let z_node = nd(&me, Prop::left);
            let right = nd(&me, Prop::right);
            if is_op(&me, "&") && right.is(Kind::Binary) && is_op(&right, "|") {
                let zv = evaluate(&z_node, compressor);
                if let Val::Num(z) = zv {
                    let mut x_node: Option<Node> = None;
                    let mut y_node: Option<Node> = None;
                    let mut y = 0.0;
                    let yv = evaluate(&nd(&right, Prop::right), compressor);
                    if let Val::Num(yy) = yv {
                        y = yy;
                        // z & (X | y)
                        x_node = Some(nd(&right, Prop::left));
                        y_node = Some(nd(&right, Prop::right));
                    } else {
                        let yv = evaluate(&nd(&right, Prop::left), compressor);
                        if let Val::Num(yy) = yv {
                            y = yy;
                            // z & (y | X)
                            x_node = Some(nd(&right, Prop::right));
                            y_node = Some(nd(&right, Prop::left));
                        }
                    }

                    if let (Some(x_node), Some(y_node)) = (x_node, y_node) {
                        let yz = (to_int32(y) & to_int32(z)) as f64;
                        if yz == 0.0 {
                            me = bin(&me, &op(&me), &z_node, &x_node);
                        } else {
                            let reordered_ops = mk(
                                Kind::Binary,
                                &me,
                                &[
                                    (Prop::operator, "|".into()),
                                    (Prop::left, bin(&me, "&", &x_node, &z_node).into()),
                                    (
                                        Prop::right,
                                        make_node_from_constant(&Val::Num(yz), &y_node).into(),
                                    ),
                                ],
                            );

                            me = best_of(compressor, &me, &reordered_ops);
                        }
                    }
                }
            }

            // x | x => 0 | x
            // x & x => 0 | x
            if (is_op(&me, "|") || is_op(&me, "&"))
                && equivalent_to(&nd(&me, Prop::left), &nd(&me, Prop::right))
                && !has_side_effects(&nd(&me, Prop::left), compressor)
                && compressor.in_32_bit_context(true)
            {
                put(&me, Prop::left, number(&me, 0.0).into());
                put(&me, Prop::operator, "|".into());
            }

            // ~x ^ ~y => x ^ y
            {
                let l = nd(&me, Prop::left);
                let r = nd(&me, Prop::right);
                if is_op(&me, "^")
                    && l.is(Kind::UnaryPrefix)
                    && is_op(&l, "~")
                    && r.is(Kind::UnaryPrefix)
                    && is_op(&r, "~")
                {
                    me = bin(
                        &me,
                        "^",
                        &nd(&l, Prop::expression),
                        &nd(&r, Prop::expression),
                    );
                }
            }

            // Shifts that do nothing
            // {anything} >> 0 => {anything} | 0
            // {anything} << 0 => {anything} | 0
            if (is_op(&me, "<<") || is_op(&me, ">>")) && is_number_value(&nd(&me, Prop::right), 0.0)
            {
                put(&me, Prop::operator, "|".into());
            }

            // Find useless to-bitwise conversions
            // {32 bit integer} | 0 => {32 bit integer}
            // {32 bit integer} ^ 0 => {32 bit integer}
            let l = nd(&me, Prop::left);
            let r = nd(&me, Prop::right);
            let zero_side = if is_number_value(&r, 0.0) {
                Some(r.clone())
            } else if is_number_value(&l, 0.0) {
                Some(l.clone())
            } else {
                None
            };
            let non_zero_side = zero_side
                .as_ref()
                .map(|z| if z.same(&r) { l.clone() } else { r.clone() });
            if let (Some(zero_side), Some(non_zero_side)) = (&zero_side, &non_zero_side) {
                if (is_op(&me, "|") || is_op(&me, "^"))
                    && (is_32_bit_integer(non_zero_side, compressor)
                        || compressor.in_32_bit_context(true))
                {
                    return non_zero_side.clone();
                }

                // {anything} & 0 => 0
                if is_op(&me, "&")
                    && !has_side_effects(non_zero_side, compressor)
                    && is_32_bit_integer(non_zero_side, compressor)
                {
                    return zero_side.clone();
                }
            }

            // ~0 is all ones, as well as -1.
            // We can ellide some operations with it.
            let is_full_mask = |node: &Node| {
                is_number_value(node, -1.0)
                    || (node.is(Kind::UnaryPrefix)
                        && is_op(node, "-")
                        && is_number_value(&nd(node, Prop::expression), 1.0))
            };

            let full_mask = if is_full_mask(&r) {
                Some(r.clone())
            } else if is_full_mask(&l) {
                Some(l.clone())
            } else {
                None
            };
            let other_side = if full_mask.as_ref().is_some_and(|f| f.same(&r)) {
                l.clone()
            } else {
                r.clone()
            };

            // {32 bit integer} & -1 => {32 bit integer}
            if full_mask.is_some()
                && is_op(&me, "&")
                && (is_32_bit_integer(&other_side, compressor)
                    || compressor.in_32_bit_context(true))
            {
                return other_side;
            }

            // {anything} ^ -1 => ~{anything}
            if full_mask.is_some()
                && is_op(&me, "^")
                && (is_32_bit_integer(&other_side, compressor)
                    || compressor.in_32_bit_context(true))
            {
                return bitwise_negate(&other_side, compressor, None);
            }
        }
    }
    // x && (y && z)  ==>  x && y && z
    // x || (y || z)  ==>  x || y || z
    // x + ("y" + z)  ==>  x + "y" + z
    // "x" + (y + "z")==>  "x" + y + "z"
    let right = nd(&me, Prop::right);
    if right.is(Kind::Binary) && op(&right) == op(&me) && {
        let o = op(&me);
        lazy_op_has(&o)
            || (o == "+"
                && (is_string(&nd(&right, Prop::left), compressor)
                    || (is_string(&nd(&me, Prop::left), compressor)
                        && is_string(&nd(&right, Prop::right), compressor))))
    } {
        let left = nd(&me, Prop::left);
        let new_l = tr(&left, compressor);
        let new_r = tr(&nd(&right, Prop::left), compressor);
        put(&me, Prop::left, bin(&left, &op(&me), &new_l, &new_r).into());
        let rr = tr(&nd(&right, Prop::right), compressor);
        put(&me, Prop::right, rr.into());
        return tr(&me, compressor);
    }
    let ev = evaluate(&me, compressor);
    if !val_is(&ev, &me) {
        let n = optimize(&make_node_from_constant(&ev, &me), compressor);
        return best_of(compressor, &n, &me);
    }
    me
}

// ---------------------------------------------------------------------------------------------
// AST_SymbolExport, AST_SymbolRef, AST_Undefined, AST_Infinity, AST_NaN

fn opt_symbol_export(self_: &Node, _compressor: &mut Compressor) -> Node {
    self_.clone()
}

fn opt_symbol_ref(self_: &Node, compressor: &mut Compressor) -> Node {
    if !compressor.option_bool("ie8")
        && is_undeclared_ref(self_)
        && compressor.find_parent(Kind::With).is_none()
    {
        match str_prop(self_, Prop::name).as_str() {
            "undefined" => return optimize(&mk(Kind::Undefined, self_, &[]), compressor),
            "NaN" => return optimize(&mk(Kind::NaN, self_, &[]), compressor),
            "Infinity" => return optimize(&mk(Kind::Infinity, self_, &[]), compressor),
            _ => {}
        }
    }

    if compressor.option_bool("reduce_vars") && compressor.is_lhs().is_none() {
        inline_into_symbolref(self_, compressor)
    } else {
        self_.clone()
    }
}

fn is_atomic(lhs: &Node, self_: &Node) -> bool {
    lhs.is(Kind::SymbolRef) || lhs.kind() == self_.kind()
}

/// Apply the `unsafe_undefined` option: find a variable called `undefined` and turn `self` into a
/// reference to it.
pub fn unsafe_undefined_ref(self_: &Node, compressor: &mut Compressor) -> Option<Node> {
    if compressor.option_bool("unsafe_undefined") {
        let undef = find_variable(compressor, "undefined")?;
        let scope = undef.borrow().scope.clone();
        let r = mk(
            Kind::SymbolRef,
            self_,
            &[
                (Prop::name, "undefined".into()),
                (Prop::scope, scope.into()),
                (Prop::thedef, def_val(&undef)),
            ],
        );
        set_flag(&r, UNDEFINED);
        return Some(r);
    }
    None
}

fn opt_undefined(self_: &Node, compressor: &mut Compressor) -> Node {
    if let Some(symbolref) = unsafe_undefined_ref(self_, compressor) {
        return symbolref;
    }
    let lhs = compressor.is_lhs();
    if let Some(l) = &lhs
        && is_atomic(l, self_)
    {
        return self_.clone();
    }
    make_void_0(self_)
}

fn opt_infinity(self_: &Node, compressor: &mut Compressor) -> Node {
    let lhs = compressor.is_lhs();
    if let Some(l) = &lhs
        && is_atomic(l, self_)
    {
        return self_.clone();
    }
    if compressor.option_bool("keep_infinity")
        && !lhs.as_ref().is_some_and(|l| !is_atomic(l, self_))
        && find_variable(compressor, "Infinity").is_none()
    {
        return self_.clone();
    }
    bin(self_, "/", &number(self_, 1.0), &number(self_, 0.0))
}

fn opt_nan(self_: &Node, compressor: &mut Compressor) -> Node {
    let lhs = compressor.is_lhs();
    if lhs.as_ref().is_some_and(|l| !is_atomic(l, self_))
        || find_variable(compressor, "NaN").is_some()
    {
        return bin(self_, "/", &number(self_, 0.0), &number(self_, 0.0));
    }
    self_.clone()
}

// ---------------------------------------------------------------------------------------------
// AST_Assign, AST_DefaultAssign

fn assign_ops(o: &str) -> bool {
    matches!(
        o,
        "+" | "-" | "/" | "*" | "%" | ">>" | "<<" | ">>>" | "|" | "^" | "&"
    )
}

fn assign_ops_commutative(o: &str) -> bool {
    matches!(o, "*" | "|" | "^" | "&")
}

/// `in_try(level, node)` of the `AST_Assign` optimizer.
fn assign_in_try(me: &Node, compressor: &mut Compressor, mut level: usize, node: &Node) -> bool {
    let stop_at = match nd(me, Prop::left).definition() {
        Some(d) => {
            let s = d.borrow().scope.clone();
            s.get_defun_scope()
        }
        None => return false,
    };
    while let Some(parent) = compressor.parent(level) {
        level += 1;
        if parent.same(&stop_at) {
            break;
        }
        if parent.is(Kind::Try) {
            if parent.get(Prop::bfinally).truthy() {
                return true;
            }
            if parent.get(Prop::bcatch).truthy() {
                // may_assignment_throw()
                let right = nd(me, Prop::right);
                put(me, Prop::right, mk(Kind::Null, &right, &[]).into());
                let may_throw_ = may_throw(node, compressor);
                put(me, Prop::right, right.into());
                if may_throw_ {
                    return true;
                }
            }
        }
    }
    false
}

fn opt_assign(self_: &Node, compressor: &mut Compressor) -> Node {
    let mut me = self_.clone();
    if me.get(Prop::logical).truthy() {
        return binary_lift_sequences(&me, compressor);
    }

    // x = x ---> x
    let left = nd(&me, Prop::left);
    if is_op(&me, "=")
        && left.is(Kind::SymbolRef)
        && str_prop(&left, Prop::name) != "arguments"
        && !left.definition().is_some_and(|d| d.borrow().undeclared)
        && equivalent_to(&nd(&me, Prop::right), &left)
    {
        return nd(&me, Prop::right);
    }

    if compressor.option_bool("dead_code")
        && left.is(Kind::SymbolRef)
        && let Some(def) = left.definition()
        && {
            let scope = def.borrow().scope.clone();
            compressor
                .find_parent(Kind::Lambda)
                .is_some_and(|l| l.same(&scope))
        }
    {
        let mut level = 0;
        let mut parent: Option<Node> = Some(me.clone());
        loop {
            let node = parent.clone();
            parent = compressor.parent(level);
            level += 1;
            if let Some(p) = &parent
                && p.is(Kind::Exit)
            {
                if assign_in_try(&me, compressor, level, p) {
                    break;
                }
                let scope = def.borrow().scope.clone();
                if is_reachable(&scope, std::slice::from_ref(&def)) {
                    break;
                }
                if is_op(&me, "=") {
                    return nd(&me, Prop::right);
                }
                def.borrow_mut().fixed = Fixed::False;
                let o = op(&me);
                let n = bin(
                    &me,
                    &o[..o.len() - 1],
                    &nd(&me, Prop::left),
                    &nd(&me, Prop::right),
                );
                return optimize(&n, compressor);
            }
            let cont = match (&parent, &node) {
                (Some(p), Some(n)) => {
                    (p.is(Kind::Binary) && prop_is(p, Prop::right, n))
                        || (p.is(Kind::Sequence) && p.tail_node().same(n))
                }
                _ => false,
            };
            if !cont {
                break;
            }
        }
    }
    me = binary_lift_sequences(&me, compressor);

    let left = nd(&me, Prop::left);
    let right = nd(&me, Prop::right);
    if is_op(&me, "=") && left.is(Kind::SymbolRef) && right.is(Kind::Binary) {
        // x = expr1 OP expr2
        let rl = nd(&right, Prop::left);
        let rr = nd(&right, Prop::right);
        if rl.is(Kind::SymbolRef)
            && str_prop(&rl, Prop::name) == str_prop(&left, Prop::name)
            && assign_ops(&op(&right))
        {
            // x = x - 2  --->  x -= 2
            put(&me, Prop::operator, format!("{}=", op(&right)).into());
            put(&me, Prop::right, rr.into());
        } else if rr.is(Kind::SymbolRef)
            && str_prop(&rr, Prop::name) == str_prop(&left, Prop::name)
            && assign_ops_commutative(&op(&right))
            && !has_side_effects(&rl, compressor)
        {
            // x = 2 & x  --->  x &= 2
            put(&me, Prop::operator, format!("{}=", op(&right)).into());
            put(&me, Prop::right, rl.into());
        }
    }
    me
}

fn opt_default_assign(self_: &Node, compressor: &mut Compressor) -> Node {
    let mut me = self_.clone();
    if !compressor.option_bool("evaluate") {
        return me;
    }
    let right = nd(&me, Prop::right);
    let evaluate_right = evaluate(&right, compressor);

    // `[x = undefined] = foo` ---> `[x] = foo`
    // `(arg = undefined) => ...` ---> `(arg) => ...` (unless `keep_fargs`)
    // `((arg = undefined) => ...)()` ---> `((arg) => ...)()`
    if evaluate_right.is_undef() {
        let parent = compressor.parent(0);
        let ok = match &parent {
            Some(lambda) if lambda.is(Kind::Lambda) => {
                matches!(compressor.option("keep_fargs"), Val::Bool(false))
                    || compressor.parent(1).is_some_and(|iife| {
                        iife.kind() == Kind::Call && prop_is(&iife, Prop::expression, lambda)
                    })
            }
            _ => true,
        };
        if ok {
            me = nd(&me, Prop::left);
        }
    } else if !val_is(&evaluate_right, &right) {
        let er = make_node_from_constant(&evaluate_right, &right);
        put(&me, Prop::right, best_of_expression(&er, &right).into());
    }

    me
}

// ---------------------------------------------------------------------------------------------
// AST_Conditional

fn is_nullish_check(check: &Node, check_subject: &Node, compressor: &mut Compressor) -> bool {
    if may_throw(check_subject, compressor) {
        return false;
    }

    // foo == null
    if check.is(Kind::Binary) && is_op(check, "==") {
        let cl = nd(check, Prop::left);
        let cr = nd(check, Prop::right);
        // which side is nullish?
        let nullish_side = if is_nullish(&cl, compressor) {
            Some(cl.clone())
        } else if is_nullish(&cr, compressor) {
            Some(cr.clone())
        } else {
            None
        };
        if let Some(ns) = nullish_side {
            // is the other side the same as the check_subject
            let other = if ns.same(&cl) { &cr } else { &cl };
            if equivalent_to(other, check_subject) {
                return true;
            }
        }
    }

    // foo === null || foo === undefined
    if check.is(Kind::Binary) && is_op(check, "||") {
        let mut null_cmp: Option<Node> = None;
        let mut undefined_cmp: Option<Node> = None;

        fn find_comparison(
            cmp: &Node,
            check_subject: &Node,
            compressor: &mut Compressor,
            null_cmp: &mut Option<Node>,
            undefined_cmp: &mut Option<Node>,
        ) -> bool {
            if !(cmp.is(Kind::Binary) && (is_op(cmp, "===") || is_op(cmp, "=="))) {
                return false;
            }

            let mut found = 0;
            let mut defined_side: Option<Node> = None;
            let cl = nd(cmp, Prop::left);
            let cr = nd(cmp, Prop::right);

            if cl.is(Kind::Null) {
                found += 1;
                *null_cmp = Some(cmp.clone());
                defined_side = Some(cr.clone());
            }
            if cr.is(Kind::Null) {
                found += 1;
                *null_cmp = Some(cmp.clone());
                defined_side = Some(cl.clone());
            }
            if is_undefined(&cl, compressor) {
                found += 1;
                *undefined_cmp = Some(cmp.clone());
                defined_side = Some(cr.clone());
            }
            if is_undefined(&cr, compressor) {
                found += 1;
                *undefined_cmp = Some(cmp.clone());
                defined_side = Some(cl.clone());
            }

            if found != 1 {
                return false;
            }

            match defined_side {
                Some(d) => equivalent_to(&d, check_subject),
                None => false,
            }
        }

        if !find_comparison(
            &nd(check, Prop::left),
            check_subject,
            compressor,
            &mut null_cmp,
            &mut undefined_cmp,
        ) {
            return false;
        }
        if !find_comparison(
            &nd(check, Prop::right),
            check_subject,
            compressor,
            &mut null_cmp,
            &mut undefined_cmp,
        ) {
            return false;
        }

        if let (Some(n), Some(u)) = (&null_cmp, &undefined_cmp)
            && !n.same(u)
        {
            return true;
        }
    }

    false
}

fn cond_booleanify(node: &Node, compressor: &mut Compressor) -> Node {
    if is_boolean(node) {
        return node.clone();
    }
    // !!expression
    let n = negate(node, compressor, None);
    unary_prefix(node, "!", &n)
}

/// AST_True or !0
fn cond_is_true(node: &Node, in_bool: bool) -> bool {
    node.is(Kind::True)
        || (in_bool && node.is(Kind::Constant) && get_value(node).truthy())
        || (node.is(Kind::UnaryPrefix)
            && is_op(node, "!")
            && nd(node, Prop::expression).is(Kind::Constant)
            && !get_value(&nd(node, Prop::expression)).truthy())
}

/// AST_False or !1
fn cond_is_false(node: &Node, in_bool: bool) -> bool {
    node.is(Kind::False)
        || (in_bool && node.is(Kind::Constant) && !get_value(node).truthy())
        || (node.is(Kind::UnaryPrefix)
            && is_op(node, "!")
            && nd(node, Prop::expression).is(Kind::Constant)
            && get_value(&nd(node, Prop::expression)).truthy())
}

fn single_arg_diff(consequent: &Node, alternative: &Node) -> Option<usize> {
    let a = consequent.nodes(Prop::args);
    let b = alternative.nodes(Prop::args);
    for i in 0..a.len() {
        if a[i].is(Kind::Expansion) {
            return None;
        }
        let bi = b.get(i);
        if !bi.is_some_and(|bi| equivalent_to(&a[i], bi)) {
            if bi.is_some_and(|bi| bi.is(Kind::Expansion)) {
                return None;
            }
            for (j, aj) in a.iter().enumerate().skip(i + 1) {
                if aj.is(Kind::Expansion) {
                    return None;
                }
                if !b.get(j).is_some_and(|bj| equivalent_to(aj, bj)) {
                    return None;
                }
            }
            return Some(i);
        }
    }
    None
}

fn opt_conditional(self_: &Node, compressor: &mut Compressor) -> Node {
    let mut me = self_.clone();
    if !compressor.option_bool("conditionals") {
        return me;
    }
    // This looks like lift_sequences(), should probably be under "sequences"
    let condition = nd(&me, Prop::condition);
    if condition.is(Kind::Sequence) {
        let mut expressions = condition.nodes(Prop::expressions);
        put(&me, Prop::condition, expressions.pop().into());
        expressions.push(me.clone());
        return make_sequence(&me, expressions);
    }
    let cond = evaluate(&condition, compressor);
    if !val_is(&cond, &condition) {
        let n = if cond.truthy() {
            nd(&me, Prop::consequent)
        } else {
            nd(&me, Prop::alternative)
        };
        return maintain_this_binding(
            compressor.parent(0).as_ref(),
            &compressor.self_node().unwrap_or_else(|| n.clone()),
            n.clone(),
        );
    }
    let fis = first_in_statement(compressor);
    let negated = negate(&condition, compressor, Some(fis));
    if best_of(compressor, &condition, &negated).same(&negated) {
        me = mk(
            Kind::Conditional,
            &me,
            &[
                (Prop::condition, negated.into()),
                (Prop::consequent, nd(&me, Prop::alternative).into()),
                (Prop::alternative, nd(&me, Prop::consequent).into()),
            ],
        );
    }
    let condition = nd(&me, Prop::condition);
    let consequent = nd(&me, Prop::consequent);
    let alternative = nd(&me, Prop::alternative);
    // x?x:y --> x||y
    if condition.is(Kind::SymbolRef)
        && consequent.is(Kind::SymbolRef)
        && matches!((condition.definition(), consequent.definition()), (Some(a), Some(b)) if same_def(&a, &b))
    {
        return bin(&me, "||", &condition, &alternative);
    }
    // if (foo) exp = something; else exp = something_else;
    //                   |
    //                   v
    // exp = foo ? something : something_else;
    if consequent.is(Kind::Assign)
        && alternative.is(Kind::Assign)
        && op(&consequent) == op(&alternative)
        && val_strict_eq(
            &consequent.get(Prop::logical),
            &alternative.get(Prop::logical),
        )
        && equivalent_to(&nd(&consequent, Prop::left), &nd(&alternative, Prop::left))
        && (!has_side_effects(&nd(&me, Prop::condition), compressor)
            || (is_op(&consequent, "=")
                && !has_side_effects(&nd(&consequent, Prop::left), compressor)))
    {
        return mk(
            Kind::Assign,
            &me,
            &[
                (Prop::operator, op(&consequent).into()),
                (Prop::left, nd(&consequent, Prop::left).into()),
                (Prop::logical, consequent.get(Prop::logical)),
                (
                    Prop::right,
                    mk(
                        Kind::Conditional,
                        &me,
                        &[
                            (Prop::condition, nd(&me, Prop::condition).into()),
                            (Prop::consequent, nd(&consequent, Prop::right).into()),
                            (Prop::alternative, nd(&alternative, Prop::right).into()),
                        ],
                    )
                    .into(),
                ),
            ],
        );
    }
    // x ? y(a) : y(b) --> y(x ? a : b)
    if consequent.is(Kind::Call)
        && alternative.kind() == consequent.kind()
        && !consequent.nodes(Prop::args).is_empty()
        && consequent.nodes(Prop::args).len() == alternative.nodes(Prop::args).len()
        && equivalent_to(
            &nd(&consequent, Prop::expression),
            &nd(&alternative, Prop::expression),
        )
        && !has_side_effects(&nd(&me, Prop::condition), compressor)
        && !has_side_effects(&nd(&consequent, Prop::expression), compressor)
        && let Some(arg_index) = single_arg_diff(&consequent, &alternative)
    {
        let node = ast_clone(&consequent, false);
        let cargs = list_of(&consequent, Prop::args);
        let aargs = alternative.nodes(Prop::args);
        let new_arg = mk(
            Kind::Conditional,
            &me,
            &[
                (Prop::condition, nd(&me, Prop::condition).into()),
                (
                    Prop::consequent,
                    cargs.borrow().get(arg_index).cloned().unwrap_or(Val::Undef),
                ),
                (Prop::alternative, aargs.get(arg_index).cloned().into()),
            ],
        );
        // `node.args` is the same array as `consequent.args` (a shallow clone), as in JavaScript.
        if let Some(slot) = list_of(&node, Prop::args).borrow_mut().get_mut(arg_index) {
            *slot = Val::Node(new_arg);
        }
        return node;
    }
    // a ? b : c ? b : d --> (a || c) ? b : d
    if alternative.is(Kind::Conditional)
        && equivalent_to(&consequent, &nd(&alternative, Prop::consequent))
    {
        let n = mk(
            Kind::Conditional,
            &me,
            &[
                (
                    Prop::condition,
                    bin(&me, "||", &condition, &nd(&alternative, Prop::condition)).into(),
                ),
                (Prop::consequent, consequent.clone().into()),
                (
                    Prop::alternative,
                    nd(&alternative, Prop::alternative).into(),
                ),
            ],
        );
        return optimize(&n, compressor);
    }

    // a == null ? b : a -> a ?? b
    if ecma_at_least(compressor, 2020.0) && is_nullish_check(&condition, &alternative, compressor) {
        let n = bin(&me, "??", &alternative, &consequent);
        return optimize(&n, compressor);
    }

    // a ? b : (c, b) --> (a || c), b
    if alternative.is(Kind::Sequence) {
        let exprs = alternative.nodes(Prop::expressions);
        if exprs
            .last()
            .is_some_and(|last| equivalent_to(&consequent, last))
        {
            let head = make_sequence(&me, exprs[..exprs.len() - 1].to_vec());
            let n = make_sequence(
                &me,
                vec![bin(&me, "||", &condition, &head), consequent.clone()],
            );
            return optimize(&n, compressor);
        }
    }
    // a ? b : (c && b) --> (a || c) && b
    if alternative.is(Kind::Binary)
        && is_op(&alternative, "&&")
        && equivalent_to(&consequent, &nd(&alternative, Prop::right))
    {
        let n = bin(
            &me,
            "&&",
            &bin(&me, "||", &condition, &nd(&alternative, Prop::left)),
            &consequent,
        );
        return optimize(&n, compressor);
    }
    // x?y?z:a:a --> x&&y?z:a
    if consequent.is(Kind::Conditional)
        && equivalent_to(&nd(&consequent, Prop::alternative), &alternative)
    {
        return mk(
            Kind::Conditional,
            &me,
            &[
                (
                    Prop::condition,
                    mk(
                        Kind::Binary,
                        &me,
                        &[
                            (Prop::left, nd(&me, Prop::condition).into()),
                            (Prop::operator, "&&".into()),
                            (Prop::right, nd(&consequent, Prop::condition).into()),
                        ],
                    )
                    .into(),
                ),
                (Prop::consequent, nd(&consequent, Prop::consequent).into()),
                (Prop::alternative, alternative.clone().into()),
            ],
        );
    }
    // x ? y : y --> x, y
    if equivalent_to(&consequent, &alternative) {
        let n = make_sequence(&me, vec![nd(&me, Prop::condition), consequent.clone()]);
        return optimize(&n, compressor);
    }
    // x ? y || z : z --> x && y || z
    if consequent.is(Kind::Binary)
        && is_op(&consequent, "||")
        && equivalent_to(&nd(&consequent, Prop::right), &alternative)
    {
        let n = bin(
            &me,
            "||",
            &bin(
                &me,
                "&&",
                &nd(&me, Prop::condition),
                &nd(&consequent, Prop::left),
            ),
            &alternative,
        );
        return optimize(&n, compressor);
    }

    let in_bool = compressor.in_boolean_context();
    let me_cond = nd(&me, Prop::condition);
    let me_cons = nd(&me, Prop::consequent);
    let me_alt = nd(&me, Prop::alternative);
    if cond_is_true(&me_cons, in_bool) {
        if cond_is_false(&me_alt, in_bool) {
            // c ? true : false ---> !!c
            return cond_booleanify(&me_cond, compressor);
        }
        // c ? true : x ---> !!c || x
        let b = cond_booleanify(&me_cond, compressor);
        return bin(&me, "||", &b, &me_alt);
    }
    if cond_is_false(&me_cons, in_bool) {
        if cond_is_true(&me_alt, in_bool) {
            // c ? false : true ---> !c
            let n = negate(&me_cond, compressor, None);
            return cond_booleanify(&n, compressor);
        }
        // c ? false : x ---> !c && x
        let n = negate(&me_cond, compressor, None);
        let b = cond_booleanify(&n, compressor);
        return bin(&me, "&&", &b, &me_alt);
    }
    if cond_is_true(&me_alt, in_bool) {
        // c ? x : true ---> !c || x
        let n = negate(&me_cond, compressor, None);
        let b = cond_booleanify(&n, compressor);
        return bin(&me, "||", &b, &me_cons);
    }
    if cond_is_false(&me_alt, in_bool) {
        // c ? x : false ---> !!c && x
        let b = cond_booleanify(&me_cond, compressor);
        return bin(&me, "&&", &b, &me_cons);
    }

    me
}

// ---------------------------------------------------------------------------------------------
// AST_Boolean

fn opt_boolean(self_: &Node, compressor: &mut Compressor) -> Node {
    let value = match get_value(self_) {
        Val::Bool(true) => 1.0,
        _ => 0.0,
    };
    if compressor.in_boolean_context() {
        return number(self_, value);
    }
    let p = compressor.parent(0);
    if compressor.option_bool("booleans_as_integers") {
        if let Some(p) = &p
            && p.is(Kind::Binary)
            && (is_op(p, "===") || is_op(p, "!=="))
        {
            // p.operator.replace(/=$/, "")
            let o = op(p);
            put(p, Prop::operator, o[..o.len() - 1].into());
        }
        return number(self_, value);
    }
    if compressor.option_bool("booleans") {
        if let Some(p) = &p
            && p.is(Kind::Binary)
            && (is_op(p, "==") || is_op(p, "!="))
        {
            return number(self_, value);
        }
        return unary_prefix(self_, "!", &number(self_, 1.0 - value));
    }
    self_.clone()
}

// ---------------------------------------------------------------------------------------------
// AST_PropAccess.flatten_object, AST_Sub, AST_Chain, AST_Dot

fn safe_to_flatten(value: Option<Node>, compressor: &Compressor) -> bool {
    let value = match value {
        Some(v) if v.is(Kind::SymbolRef) => fixed_value(&v),
        v => v,
    };
    let Some(value) = value else {
        return false;
    };
    if !(value.is(Kind::Lambda) || value.is(Kind::Class)) {
        return true;
    }
    if !(value.is(Kind::Lambda) && contains_this(&value)) {
        return true;
    }
    compressor.parent(0).is_some_and(|p| p.is(Kind::New))
}

/// `AST_PropAccess.flatten_object(key, compressor)`.
pub fn flatten_object(this: &Node, key: &str, compressor: &mut Compressor) -> Option<Node> {
    if !compressor.option_bool("properties") {
        return None;
    }
    if key == "__proto__" {
        return None;
    }
    if this.is(Kind::DotHash) {
        return None;
    }

    let arrows = compressor.option_bool("unsafe_arrows") && ecma_at_least(compressor, 2015.0);
    let expr = nd(this, Prop::expression);
    if expr.is(Kind::Object) {
        let props = expr.nodes(Prop::properties);

        for i in (0..props.len()).rev() {
            let prop = &props[i];

            let key_str = if prop.is(Kind::ConciseMethod) {
                match nd(prop, Prop::key).get(Prop::name) {
                    Val::Undef => "undefined".to_string(),
                    v => to_js_string(&v),
                }
            } else {
                match prop.get(Prop::key) {
                    Val::Undef => "undefined".to_string(),
                    v => to_js_string(&v),
                }
            };
            if key_str == key {
                let all_props_flattenable = props.iter().all(|p| {
                    (p.is(Kind::ObjectKeyVal)
                        || (arrows
                            && p.is(Kind::ConciseMethod)
                            && !nd(p, Prop::value).get(Prop::is_generator).truthy()))
                        && !computed_key(p)
                });

                if !all_props_flattenable {
                    return None;
                }
                if !safe_to_flatten(prop.node(Prop::value), compressor) {
                    return None;
                }

                let elements: Vec<Node> = props
                    .iter()
                    .map(|prop| {
                        let mut v = nd(prop, Prop::value);
                        if v.is(Kind::Accessor) {
                            v = mk_from(Kind::Function, &v, &v);
                        }

                        let k = prop.get(Prop::key);
                        if let Val::Node(k) = &k
                            && !k.is(Kind::SymbolMethod)
                        {
                            return make_sequence(prop, vec![k.clone(), v]);
                        }

                        v
                    })
                    .collect();
                return Some(mk(
                    Kind::Sub,
                    this,
                    &[
                        (
                            Prop::expression,
                            mk(
                                Kind::Array,
                                &expr,
                                &[(Prop::elements, Val::nodes(elements))],
                            )
                            .into(),
                        ),
                        (Prop::property, number(this, i as f64).into()),
                    ],
                ));
            }
        }
    }
    None
}

/// `elements[index]` for a JavaScript number `index`.
fn element_at(elements: &[Node], index: f64) -> Option<Node> {
    if index >= 0.0 && index.fract() == 0.0 && index < elements.len() as f64 {
        elements.get(index as usize).cloned()
    } else {
        None
    }
}

fn opt_sub(self_: &Node, compressor: &mut Compressor) -> Node {
    let me = self_.clone();
    let mut expr = nd(&me, Prop::expression);
    let mut prop = nd(&me, Prop::property);
    // `key`: what `prop.evaluate()` gave (`undefined` until assigned), and the string made from it.
    let mut key = Val::Undef;
    let mut property = String::new();
    if compressor.option_bool("properties") {
        key = evaluate(&prop, compressor);
        if !val_is(&key, &prop) {
            if let Val::Str(s) = &key {
                if &**s == "undefined" {
                    key = Val::Undef;
                } else {
                    let value = parse_float(s);
                    if number_to_string(value) == **s {
                        key = Val::Num(value);
                    }
                }
            }
            let c = tr(&make_node_from_constant(&key, &prop), compressor);
            prop = best_of_expression(&prop, &c);
            put(&me, Prop::property, prop.clone().into());
            property = to_js_string(&key);
            if is_basic_identifier_string(&property)
                && (js::length(&property) as f64) <= size(&prop, None) + 1.0
            {
                let n = mk(
                    Kind::Dot,
                    &me,
                    &[
                        (Prop::expression, expr.clone().into()),
                        (Prop::optional, me.get(Prop::optional)),
                        (Prop::property, property.as_str().into()),
                        (Prop::quote, prop.get(Prop::quote)),
                    ],
                );
                return optimize(&n, compressor);
            }
        }
    }
    'opt_arguments: {
        if !(compressor.option_bool("arguments")
            && expr.is(Kind::SymbolRef)
            && str_prop(&expr, Prop::name) == "arguments"
            && expr
                .definition()
                .is_some_and(|d| d.borrow().orig.len() == 1)
            && prop.is(Kind::Number))
        {
            break 'opt_arguments;
        }
        let Some(fun) = expr.symbol_scope() else {
            break 'opt_arguments;
        };
        if !(fun.is(Kind::Lambda) && fun.get(Prop::uses_arguments).truthy() && !fun.is(Kind::Arrow))
        {
            break 'opt_arguments;
        }
        let index = get_value(&prop).as_num().unwrap_or(f64::NAN);
        let mut params: Vec<String> = Vec::new();
        let argnames = list_of(&fun, Prop::argnames);
        let n_args = argnames.borrow().len();
        for n in 0..n_args {
            let a = argnames.borrow()[n].as_node();
            let Some(a) = a.filter(|a| a.is(Kind::SymbolFunarg)) else {
                break 'opt_arguments; // destructuring parameter - bail
            };
            let param = str_prop(&a, Prop::name);
            if params.contains(&param) {
                break 'opt_arguments; // duplicate parameter - bail
            }
            params.push(param);
        }
        let mut argname: Option<Node> = element_at(&fun.nodes(Prop::argnames), index);
        if argname.is_some() && compressor.has_directive("use strict").truthy() {
            if let Some(a) = &argname {
                let keep = match a.definition() {
                    Some(def) => {
                        let d = def.borrow();
                        compressor.option_bool("reduce_vars")
                            && d.assignments == 0
                            && d.orig.len() <= 1
                    }
                    None => false,
                };
                if !keep {
                    argname = None;
                }
            }
        } else if argname.is_none()
            && !compressor.option_bool("keep_fargs")
            && index < argnames.borrow().len() as f64 + 5.0
        {
            while index >= argnames.borrow().len() as f64 {
                let name = format!("argument_{}", argnames.borrow().len());
                match fun.create_symbol(
                    Kind::SymbolFunarg,
                    CreateSymbol {
                        source: Some(fun.clone()),
                        tentative_name: Some(name),
                        scope: fun.clone(),
                        conflict_scopes: None,
                        init: Val::Undef,
                    },
                ) {
                    Ok(a) => {
                        argnames.borrow_mut().push(Val::Node(a.clone()));
                        argname = Some(a);
                    }
                    // `create_symbol` throws only without a usable name, which `argument_N` always is.
                    Err(_) => break 'opt_arguments,
                }
            }
        }
        if let Some(argname) = argname {
            let sym = mk_from(Kind::SymbolRef, &me, &argname);
            sym.reference();
            clear_flag(&argname, UNUSED);
            return sym;
        }
    }
    if compressor.is_lhs().is_some() {
        return me;
    }
    if !(matches!(&key, Val::Node(k) if k.same(&prop)))
        && let Some(sub) = flatten_object(&me, &property, compressor)
    {
        expr = nd(&sub, Prop::expression);
        put(&me, Prop::expression, expr.clone().into());
        prop = nd(&sub, Prop::property);
        put(&me, Prop::property, prop.clone().into());
    }
    if compressor.option_bool("properties")
        && compressor.option_bool("side_effects")
        && prop.is(Kind::Number)
        && expr.is(Kind::Array)
    {
        let mut index = get_value(&prop).as_num().unwrap_or(f64::NAN);
        let elements = expr.nodes(Prop::elements);
        let ret_value = element_at(&elements, index);
        'flatten: {
            if safe_to_flatten(ret_value.clone(), compressor) {
                let mut flatten = true;
                let mut values: Vec<Node> = Vec::new();
                // `index` is an integer inside `elements` here (`ret_value` was found).
                let mut i = elements.len() as f64;
                loop {
                    i -= 1.0;
                    if i <= index {
                        break;
                    }
                    let value = drop_side_effect_free(&elements[i as usize], compressor, false);
                    if let Some(value) = value {
                        if flatten && has_side_effects(&value, compressor) {
                            flatten = false;
                        }
                        values.insert(0, value);
                    }
                }
                let Some(mut ret_value) = ret_value else {
                    break 'flatten;
                };
                if ret_value.is(Kind::Expansion) {
                    break 'flatten;
                }
                if ret_value.is(Kind::Hole) {
                    ret_value = make_void_0(&ret_value);
                }
                if !flatten {
                    values.insert(0, ret_value.clone());
                }
                loop {
                    i -= 1.0;
                    if i < 0.0 {
                        break;
                    }
                    let value = &elements[i as usize];
                    if value.is(Kind::Expansion) {
                        break 'flatten;
                    }
                    match drop_side_effect_free(value, compressor, false) {
                        Some(v) => values.insert(0, v),
                        None => index -= 1.0,
                    }
                }
                if flatten {
                    values.push(ret_value);
                    return optimize(&make_sequence(&me, values), compressor);
                } else {
                    return mk(
                        Kind::Sub,
                        &me,
                        &[
                            (
                                Prop::expression,
                                mk(Kind::Array, &expr, &[(Prop::elements, Val::nodes(values))])
                                    .into(),
                            ),
                            (Prop::property, number(&prop, index).into()),
                        ],
                    );
                }
            }
        }
    }
    let ev = evaluate(&me, compressor);
    if !val_is(&ev, &me) {
        let n = optimize(&make_node_from_constant(&ev, &me), compressor);
        return best_of(compressor, &n, &me);
    }
    me
}

fn opt_chain(self_: &Node, compressor: &mut Compressor) -> Node {
    let expression = nd(self_, Prop::expression);
    if is_nullish(&expression, compressor) {
        let parent = compressor.parent(0);
        // It's valid to delete a nullish optional chain, but if we optimized
        // this to `delete undefined` then it would appear to be a syntax error
        // when we try to optimize the delete. Thankfully, `delete 0` is fine.
        if parent
            .as_ref()
            .is_some_and(|p| p.is(Kind::UnaryPrefix) && is_op(p, "delete"))
        {
            return make_node_from_constant(&Val::Num(0.0), self_);
        }
        return optimize(&make_void_0(self_), compressor);
    }
    if expression.is(Kind::PropAccess) || expression.is(Kind::Call) {
        self_.clone()
    } else {
        // Keep the AST valid, in case the child swapped itself
        expression
    }
}

fn opt_dot(self_: &Node, compressor: &mut Compressor) -> Node {
    let me = self_.clone();
    let parent = compressor.parent(0);
    if compressor.is_lhs().is_some() {
        return me;
    }
    let expression = nd(&me, Prop::expression);
    if compressor.option_bool("unsafe_proto")
        && expression.is(Kind::Dot)
        && str_prop(&expression, Prop::property) == "prototype"
    {
        let exp = nd(&expression, Prop::expression);
        if is_undeclared_ref(&exp) {
            match str_prop(&exp, Prop::name).as_str() {
                "Array" => {
                    me.set(
                        Prop::expression,
                        mk(
                            Kind::Array,
                            &expression,
                            &[(Prop::elements, Val::list(Vec::new()))],
                        )
                        .into(),
                    );
                }
                "Function" => {
                    put(
                        &me,
                        Prop::expression,
                        make_empty_function(&expression).into(),
                    );
                }
                "Number" => {
                    put(&me, Prop::expression, number(&expression, 0.0).into());
                }
                "Object" => {
                    me.set(
                        Prop::expression,
                        mk(
                            Kind::Object,
                            &expression,
                            &[(Prop::properties, Val::list(Vec::new()))],
                        )
                        .into(),
                    );
                }
                "RegExp" => {
                    me.set(
                        Prop::expression,
                        mk(
                            Kind::RegExp,
                            &expression,
                            &[(
                                Prop::value,
                                Val::Regex(std::rc::Rc::new(("t".into(), "".into()))),
                            )],
                        )
                        .into(),
                    );
                }
                "String" => {
                    me.set(
                        Prop::expression,
                        mk(Kind::String, &expression, &[(Prop::value, "".into())]).into(),
                    );
                }
                _ => {}
            }
        }
    }
    if !parent
        .as_ref()
        .is_some_and(|p| p.is(Kind::Call) && has_annotation(p, _NOINLINE))
    {
        let key = str_prop(&me, Prop::property);
        if let Some(sub) = flatten_object(&me, &key, compressor) {
            return optimize(&sub, compressor);
        }
    }

    if nd(&me, Prop::expression).is(Kind::PropAccess)
        && parent.as_ref().is_some_and(|p| p.is(Kind::PropAccess))
    {
        return me;
    }

    let ev = evaluate(&me, compressor);
    if !val_is(&ev, &me) {
        let n = optimize(&make_node_from_constant(&ev, &me), compressor);
        return best_of(compressor, &n, &me);
    }
    me
}

// ---------------------------------------------------------------------------------------------
// AST_Array, AST_Object, AST_RegExp

fn literals_in_boolean_context(self_: &Node, compressor: &mut Compressor) -> Node {
    if compressor.in_boolean_context() {
        let t = mk(Kind::True, self_, &[]);
        let n = optimize(&make_sequence(self_, vec![self_.clone(), t]), compressor);
        return best_of(compressor, self_, &n);
    }
    self_.clone()
}

pub fn inline_array_like_spread(elements: &List) {
    let mut i = 0;
    loop {
        let el = match elements.borrow().get(i) {
            Some(v) => v.as_node(),
            None => break,
        };
        if let Some(el) = el
            && el.is(Kind::Expansion)
        {
            let expr = nd(&el, Prop::expression);
            if expr.is(Kind::Array) && !expr.nodes(Prop::elements).iter().any(|e| e.is(Kind::Hole))
            {
                let items: Vec<Val> = list_of(&expr, Prop::elements).borrow().clone();
                elements.borrow_mut().splice(i..i + 1, items);
                // Step back one, as the element at i is now new.
                continue;
            }
            // In array-like spread, spreading a non-iterable value is TypeError.
            // We therefore can't optimize anything else, unlike with object spread.
        }
        i += 1;
    }
}

fn opt_array(self_: &Node, compressor: &mut Compressor) -> Node {
    let optimized = literals_in_boolean_context(self_, compressor);
    if !optimized.same(self_) {
        return optimized;
    }
    inline_array_like_spread(&list_of(self_, Prop::elements));
    self_.clone()
}

fn inline_object_prop_spread(props: &List) {
    let mut i = 0;
    loop {
        let prop = match props.borrow().get(i) {
            Some(v) => v.as_node(),
            None => break,
        };
        if let Some(prop) = prop
            && prop.is(Kind::Expansion)
        {
            let expr = nd(&prop, Prop::expression);
            if expr.is(Kind::Object)
                && expr
                    .nodes(Prop::properties)
                    .iter()
                    .all(|p| p.is(Kind::ObjectKeyVal))
            {
                let items: Vec<Val> = list_of(&expr, Prop::properties).borrow().clone();
                props.borrow_mut().splice(i..i + 1, items);
                // Step back one, as the property at i is now new.
                continue;
            } else if
            // `expr.is_constant()` returns `false` for `AST_RegExp`, so need both.
            (expr.is(Kind::Constant) || is_constant(&expr)) && !expr.is(Kind::String) {
                // Unlike array-like spread, in object spread, spreading a
                // non-iterable value silently does nothing; it is thus safe
                // to remove. AST_String is the only iterable constant.
                props.borrow_mut().remove(i);
                continue;
            }
        }
        i += 1;
    }
}

fn opt_object(self_: &Node, compressor: &mut Compressor) -> Node {
    let optimized = literals_in_boolean_context(self_, compressor);
    if !optimized.same(self_) {
        return optimized;
    }
    inline_object_prop_spread(&list_of(self_, Prop::properties));
    self_.clone()
}

// ---------------------------------------------------------------------------------------------
// AST_Return, AST_Arrow, AST_Function, AST_Class, AST_ClassStaticBlock, AST_Yield

fn opt_return(self_: &Node, compressor: &mut Compressor) -> Node {
    if let Some(value) = self_.node(Prop::value)
        && is_undefined(&value, compressor)
    {
        put(self_, Prop::value, Val::Null);
    }
    self_.clone()
}

fn opt_function(self_: &Node, compressor: &mut Compressor) -> Node {
    let me = opt_ast_lambda(self_, compressor);
    if compressor.option_bool("unsafe_arrows")
        && ecma_at_least(compressor, 2015.0)
        && !me.get(Prop::name).truthy()
        && !me.get(Prop::is_generator).truthy()
        && !me.get(Prop::uses_arguments).truthy()
        && !me.pinned()
    {
        let uses_this = crate::walk::walk(&me, |node, _| {
            if node.is(Kind::This) {
                Ret::Abort
            } else {
                Ret::Continue
            }
        });
        if !uses_this {
            return optimize(&mk_from(Kind::Arrow, &me, &me), compressor);
        }
    }
    me
}

fn opt_class(self_: &Node, _compressor: &mut Compressor) -> Node {
    let properties = list_of(self_, Prop::properties);
    let mut i = 0;
    loop {
        let prop = match properties.borrow().get(i) {
            Some(v) => v.as_node(),
            None => break,
        };
        if let Some(prop) = prop
            && prop.is(Kind::ClassStaticBlock)
            && list_of(&prop, Prop::body).borrow().is_empty()
        {
            properties.borrow_mut().remove(i);
            continue;
        }
        i += 1;
    }

    self_.clone()
}

fn opt_class_static_block(self_: &Node, compressor: &mut Compressor) -> Node {
    tighten_body(&list_of(self_, Prop::body), compressor);
    self_.clone()
}

fn opt_yield(self_: &Node, compressor: &mut Compressor) -> Node {
    if let Some(expression) = self_.node(Prop::expression)
        && !self_.get(Prop::is_star).truthy()
        && is_undefined(&expression, compressor)
    {
        put(self_, Prop::expression, Val::Null);
    }
    self_.clone()
}

// ---------------------------------------------------------------------------------------------
// AST_TemplateString, AST_PrefixedTemplateString

fn opt_template_string(self_: &Node, compressor: &mut Compressor) -> Node {
    if !compressor.option_bool("evaluate")
        || compressor
            .parent(0)
            .is_some_and(|p| p.is(Kind::PrefixedTemplateString))
    {
        return self_.clone();
    }

    let mut segments: Vec<Node> = Vec::new();
    let old = self_.nodes(Prop::segments);
    let mut i = 0;
    while i < old.len() {
        let segment = old[i].clone();
        // `segment instanceof AST_Node` holds for every segment (strings are AST_TemplateSegment)
        let result = evaluate(&segment, compressor);
        // Evaluate to constant value
        // Constant value shorter than ${segment}
        if !val_is(&result, &segment)
            && (js::length(&to_js_string(&result)) as f64) <= size(&segment, None) + 3.0
        {
            // There should always be a previous and next segment if segment is a node
            if let (Some(last), Some(next)) = (segments.last(), old.get(i + 1)) {
                let v = str_prop(last, Prop::value)
                    + &to_js_string(&result)
                    + &str_prop(next, Prop::value);
                put(last, Prop::value, v.into());
            }
            i += 2;
            continue;
        }
        // `before ${`innerBefore ${any} innerAfter`} after` => `before innerBefore ${any} innerAfter after`
        // TODO:
        // `before ${'test' + foo} after` => `before innerBefore ${any} innerAfter after`
        // `before ${foo + 'test} after` => `before innerBefore ${any} innerAfter after`
        if segment.is(Kind::TemplateString) {
            let inners = segment.nodes(Prop::segments);
            if let (Some(last), Some(first)) = (segments.last(), inners.first()) {
                let v = str_prop(last, Prop::value) + &str_prop(first, Prop::value);
                put(last, Prop::value, v.into());
            }
            for inner in inners.iter().skip(1) {
                segments.push(inner.clone());
            }
            i += 1;
            continue;
        }
        segments.push(segment);
        i += 1;
    }
    put(self_, Prop::segments, Val::nodes(segments.iter().cloned()));

    // `foo` => "foo"
    if segments.len() == 1 {
        return mk_from(Kind::String, self_, &segments[0]);
    }

    if segments.len() == 3
        && (is_string(&segments[1], compressor)
            || is_number_or_bigint(&segments[1], compressor)
            || is_nullish(&segments[1], compressor)
            || compressor.option_bool("unsafe"))
    {
        let v0 = segments[0].get(Prop::value);
        let v2 = segments[2].get(Prop::value);
        // `foo${bar}` => "foo" + bar
        if matches!(&v2, Val::Str(s) if s.is_empty()) {
            return bin(
                self_,
                "+",
                &mk(Kind::String, self_, &[(Prop::value, v0)]),
                &segments[1],
            );
        }
        // `${bar}baz` => bar + "baz"
        if matches!(&v0, Val::Str(s) if s.is_empty()) {
            return bin(
                self_,
                "+",
                &segments[1],
                &mk(Kind::String, self_, &[(Prop::value, v2)]),
            );
        }
    }
    self_.clone()
}

fn opt_prefixed_template_string(self_: &Node, _compressor: &mut Compressor) -> Node {
    self_.clone()
}

// ---------------------------------------------------------------------------------------------
// lift_key, AST_ConciseMethod, AST_ObjectKeyVal

// ["p"]:1 ---> p:1
// [42]:1 ---> 42:1
fn lift_key(self_: &Node, compressor: &mut Compressor) -> Node {
    if !compressor.option_bool("computed_props") {
        return self_.clone();
    }
    // save a comparison in the typical case
    let Some(key_node) = self_.node(Prop::key) else {
        return self_.clone();
    };
    if !key_node.is(Kind::Constant) {
        return self_.clone();
    }
    // allow certain acceptable props as not all AST_Constants are true constants
    if key_node.is(Kind::String) || key_node.is(Kind::Number) {
        let key = to_js_string(&key_node.get(Prop::value));

        if key == "__proto__" {
            return self_.clone();
        }
        if key == "constructor" && compressor.parent(0).is_some_and(|p| p.is(Kind::Class)) {
            return self_.clone();
        }
        if self_.is(Kind::ObjectKeyVal) {
            put(self_, Prop::quote, key_node.get(Prop::quote));
            put(self_, Prop::key, Val::from(key));
        } else if self_.is(Kind::ClassProperty) {
            put(self_, Prop::quote, key_node.get(Prop::quote));
            put(
                self_,
                Prop::key,
                mk(
                    Kind::SymbolClassProperty,
                    &key_node,
                    &[(Prop::name, key.into())],
                )
                .into(),
            );
        } else {
            put(self_, Prop::quote, key_node.get(Prop::quote));
            put(
                self_,
                Prop::key,
                mk(Kind::SymbolMethod, &key_node, &[(Prop::name, key.into())]).into(),
            );
        }
    }
    self_.clone()
}

fn opt_concise_method(self_: &Node, compressor: &mut Compressor) -> Node {
    lift_key(self_, compressor);
    // p(){return x;} ---> p:()=>x
    if compressor.option_bool("arrows") && compressor.parent(0).is_some_and(|p| p.is(Kind::Object))
    {
        let value = nd(self_, Prop::value);
        let body = value.nodes(Prop::body);
        if !value.get(Prop::is_generator).truthy()
            && !value.get(Prop::uses_arguments).truthy()
            && !value.pinned()
            && list_of(&value, Prop::body).borrow().len() == 1
            && body
                .first()
                .is_some_and(|b| b.is(Kind::Return) && b.get(Prop::value).truthy())
            && !contains_this(&value)
        {
            let arrow = mk_from(Kind::Arrow, &value, &value);
            put(&arrow, Prop::async_, value.get(Prop::async_));
            put(&arrow, Prop::is_generator, value.get(Prop::is_generator));
            let key = self_.get(Prop::key);
            let key = match &key {
                Val::Node(k) if k.is(Kind::SymbolMethod) => k.get(Prop::name),
                _ => key,
            };
            return mk(
                Kind::ObjectKeyVal,
                self_,
                &[
                    (Prop::key, key),
                    (Prop::value, arrow.into()),
                    (Prop::quote, self_.get(Prop::quote)),
                ],
            );
        }
    }
    self_.clone()
}

fn opt_object_key_val(self_: &Node, compressor: &mut Compressor) -> Node {
    lift_key(self_, compressor);
    // p:function(){} ---> p(){}
    // p:function*(){} ---> *p(){}
    // p:async function(){} ---> async p(){}
    // p:()=>{} ---> p(){}
    // p:async()=>{} ---> async p(){}
    let unsafe_methods = compressor.option("unsafe_methods");
    if unsafe_methods.truthy()
        && ecma_at_least(compressor, 2015.0)
        && (!matches!(unsafe_methods, Val::Regex(_))
            || regexp_test(&unsafe_methods, &to_js_string(&self_.get(Prop::key))))
    {
        let key = self_.get(Prop::key);
        let value = nd(self_, Prop::value);
        let is_arrow_with_block = value.is(Kind::Arrow)
            && matches!(value.get(Prop::body), Val::List(_))
            && !contains_this(&value);
        if (is_arrow_with_block || value.is(Kind::Function)) && !value.get(Prop::name).truthy() {
            let key = match key {
                Val::Node(_) => key,
                other => mk(Kind::SymbolMethod, self_, &[(Prop::name, other)]).into(),
            };
            return mk(
                Kind::ConciseMethod,
                self_,
                &[
                    (Prop::key, key),
                    (Prop::value, mk_from(Kind::Accessor, &value, &value).into()),
                    (Prop::quote, self_.get(Prop::quote)),
                ],
            );
        }
    }
    self_.clone()
}

// ---------------------------------------------------------------------------------------------
// AST_Destructuring

fn is_destructuring_export_decl(compressor: &Compressor) -> bool {
    // [/^VarDef$/, /^(Const|Let|Var)$/, /^Export$/]
    let mut a = 0;
    let mut p = 0;
    while a < 3 {
        let Some(parent) = compressor.parent(p) else {
            return false;
        };
        p += 1;
        let kind = parent.kind();
        if a == 0 && kind == Kind::Destructuring {
            continue;
        }
        let ok = match a {
            0 => kind == Kind::VarDef,
            1 => matches!(kind, Kind::Const | Kind::Let | Kind::Var),
            _ => kind == Kind::Export,
        };
        if !ok {
            return false;
        }
        a += 1;
    }
    true
}

fn should_retain(compressor: &Compressor, def: &Def) -> bool {
    if !def.borrow().references.is_empty() {
        return true;
    }
    if !def.borrow().global {
        return false;
    }
    if compressor.toplevel.vars {
        // `if (compressor.top_retain) return compressor.top_retain(def); return false;`
        return compressor.top_retain_def(def);
    }
    true
}

fn opt_destructuring(self_: &Node, compressor: &mut Compressor) -> Node {
    let names = self_.nodes(Prop::names);
    if matches!(
        compressor.option("pure_getters"),
        Val::Bool(true) | Val::Num(1.0)
    ) && compressor.option_bool("unused")
        && !self_.get(Prop::is_array).truthy()
        && matches!(self_.get(Prop::names), Val::List(_))
        && !is_destructuring_export_decl(compressor)
        && !names.last().is_some_and(|n| n.is(Kind::Expansion))
    {
        let mut keep: Vec<Node> = Vec::new();
        for elem in &names {
            let value = elem.node(Prop::value);
            let drop = elem.is(Kind::ObjectKeyVal)
                && matches!(elem.get(Prop::key), Val::Str(_))
                && value
                    .as_ref()
                    .is_some_and(|v| v.is(Kind::SymbolDeclaration))
                && value
                    .as_ref()
                    .and_then(|v| v.definition())
                    .is_some_and(|d| !should_retain(compressor, &d));
            if !drop {
                keep.push(elem.clone());
            }
        }
        if keep.len() != names.len() {
            put(self_, Prop::names, Val::nodes(keep));
        }
    }
    self_.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compressor_with(opts: &[(&str, Val)]) -> Compressor {
        use super::super::{CompressorInit, Options};
        let mut c = Compressor::new(&Options::new(), CompressorInit::default()).unwrap();
        for (k, v) in opts {
            c.options.set(*k, v.clone());
        }
        c
    }

    fn num_node(v: f64) -> Node {
        Node::new(Kind::Number, &[(Prop::value, Val::Num(v))])
    }

    #[test]
    fn parse_float_matches_javascript() {
        assert_eq!(parse_float("12"), 12.0);
        assert_eq!(parse_float("  1.5abc"), 1.5);
        assert_eq!(parse_float("1e3"), 1000.0);
        assert_eq!(parse_float("1e"), 1.0);
        assert_eq!(parse_float("1e+"), 1.0);
        assert_eq!(parse_float(".5"), 0.5);
        assert_eq!(parse_float("5."), 5.0);
        assert_eq!(parse_float("-.5e-1x"), -0.05);
        assert_eq!(parse_float("-Infinity"), f64::NEG_INFINITY);
        assert_eq!(parse_float("+Infinityx"), f64::INFINITY);
        assert!(parse_float("abc").is_nan());
        assert!(parse_float("").is_nan());
        assert!(parse_float(".").is_nan());
        assert!(parse_float("-").is_nan());
        assert!(parse_float("NaN").is_nan());
        assert_eq!(parse_float("0x10"), 0.0);
        assert!(parse_float("-0").is_sign_negative());
        // the round trip Sub's optimizer relies on
        for s in ["1", "01", "1.0", "1e3", "-1", "10", "0.5", "NaN", " 1"] {
            let v = parse_float(s);
            let same = number_to_string(v) == s;
            let expected = matches!(s, "1" | "10" | "0.5" | "NaN" | "-1");
            assert_eq!(same, expected, "{s}");
        }
    }

    #[test]
    fn to_int32_wraps() {
        assert_eq!(to_int32(4294967296.0), 0);
        assert_eq!(to_int32(2147483648.0), -2147483648);
        assert_eq!(to_int32(-1.0), -1);
        assert_eq!(to_int32(f64::NAN), 0);
        assert_eq!(to_int32(f64::INFINITY), 0);
        assert_eq!(to_int32(1.9), 1);
        assert_eq!(to_int32(-1.9), -1);
        assert_eq!(to_int32(4294967295.0), -1);
        assert_eq!(to_int32(1e20), 1661992960);
        assert_eq!(to_int32(255.0) & to_int32(15.0), 15);
    }

    #[test]
    fn to_js_string_follows_string_conversion() {
        assert_eq!(to_js_string(&Val::Undef), "undefined");
        assert_eq!(to_js_string(&Val::Null), "null");
        assert_eq!(to_js_string(&Val::Bool(true)), "true");
        assert_eq!(to_js_string(&Val::Num(1.5)), "1.5");
        assert_eq!(to_js_string(&Val::Num(-0.0)), "0");
        assert_eq!(to_js_string(&Val::Num(1e21)), "1e+21");
        assert_eq!(
            to_js_string(&Val::list(vec![Val::Num(1.0), Val::Null, "x".into()])),
            "1,,x"
        );
        assert_eq!(
            to_js_string(&Val::Regex(std::rc::Rc::new(("a".into(), "g".into())))),
            "/a/g"
        );
    }

    #[test]
    fn precedence_comparison_treats_unknown_as_undefined() {
        assert!(prec_ge("*", "+"));
        assert!(prec_ge("+", "+"));
        assert!(!prec_ge("+", "*"));
        assert!(!prec_ge("=", "+"));
        assert!(!prec_ge("+", "="));
    }

    #[test]
    fn dispatch_covers_the_classes_of_this_half() {
        for k in [
            Kind::UnaryPostfix,
            Kind::UnaryPrefix,
            Kind::Binary,
            Kind::Assign,
            Kind::Conditional,
            Kind::Sub,
            Kind::Dot,
            Kind::Function,
            Kind::Arrow,
            Kind::Class,
            Kind::ObjectKeyVal,
        ] {
            assert!(k.chain().any(|c| optimizer_of(c).is_some()), "{}", k.name());
        }
        // classes the first half owns are not found here
        assert!(Kind::Call.chain().all(|k| optimizer_of(k).is_none()));
        assert!(Kind::Sequence.chain().all(|k| optimizer_of(k).is_none()));
        // the nearest class wins: Assign has its own, DefaultAssign its own, DotHash falls to none
        assert!(optimizer_of(Kind::Assign).is_some());
        assert!(Kind::DotHash.chain().all(|k| optimizer_of(k).is_none()));
    }

    #[test]
    fn booleans_become_numbers_or_negations() {
        let mut c = compressor_with(&[("booleans", Val::Bool(true))]);
        let t = Node::new(Kind::True, &[]);
        let call = Node::new(Kind::Node, &[]);
        c.push(&call);
        c.push(&t);
        let r = opt_boolean(&t, &mut c);
        assert!(r.is(Kind::UnaryPrefix) && is_op(&r, "!"));
        assert!(is_number_value(&nd(&r, Prop::expression), 0.0));
        let f = Node::new(Kind::False, &[]);
        let r = opt_boolean(&f, &mut c);
        assert!(is_number_value(&nd(&r, Prop::expression), 1.0));
    }

    #[test]
    fn boolean_in_an_equality_is_an_integer() {
        let mut c = compressor_with(&[("booleans", Val::Bool(true))]);
        let t = Node::new(Kind::True, &[]);
        let b = Node::new(
            Kind::Binary,
            &[
                (Prop::operator, "==".into()),
                (Prop::left, num_node(1.0).into()),
                (Prop::right, t.clone().into()),
            ],
        );
        c.push(&b);
        c.push(&t);
        let r = opt_boolean(&t, &mut c);
        assert!(is_number_value(&r, 1.0));
    }

    #[test]
    fn empty_static_blocks_are_removed_from_a_class() {
        let empty = Node::new(
            Kind::ClassStaticBlock,
            &[(Prop::body, Val::list(Vec::new()))],
        );
        let full = Node::new(
            Kind::ClassStaticBlock,
            &[(
                Prop::body,
                Val::nodes([Node::new(Kind::EmptyStatement, &[])]),
            )],
        );
        let class = Node::new(
            Kind::Class,
            &[(
                Prop::properties,
                Val::nodes([empty.clone(), empty, full.clone()]),
            )],
        );
        let mut c = compressor_with(&[]);
        let r = opt_class(&class, &mut c);
        let props = r.nodes(Prop::properties);
        assert_eq!(props.len(), 1);
        assert!(props[0].same(&full));
    }

    #[test]
    fn lift_key_turns_a_constant_key_into_a_name() {
        let key = Node::new(
            Kind::String,
            &[(Prop::value, "p".into()), (Prop::quote, "\"".into())],
        );
        let kv = Node::new(
            Kind::ObjectKeyVal,
            &[(Prop::key, key.into()), (Prop::value, num_node(1.0).into())],
        );
        let mut c = compressor_with(&[("computed_props", Val::Bool(true))]);
        let r = lift_key(&kv, &mut c);
        assert!(r.same(&kv));
        assert_eq!(kv.get(Prop::key).as_str(), Some("p"));
        assert_eq!(kv.str(Prop::quote).as_deref(), Some("\""));

        // numbers print as JavaScript does, `__proto__` stays computed
        let kv = Node::new(Kind::ObjectKeyVal, &[(Prop::key, num_node(0.5).into())]);
        lift_key(&kv, &mut c);
        assert_eq!(kv.get(Prop::key).as_str(), Some("0.5"));
        let proto = Node::new(Kind::String, &[(Prop::value, "__proto__".into())]);
        let kv = Node::new(Kind::ObjectKeyVal, &[(Prop::key, proto.clone().into())]);
        lift_key(&kv, &mut c);
        assert!(kv.get(Prop::key).as_node().is_some_and(|k| k.same(&proto)));

        // a method gets a `SymbolMethod`
        let m = Node::new(
            Kind::ConciseMethod,
            &[(
                Prop::key,
                Node::new(Kind::String, &[(Prop::value, "q".into())]).into(),
            )],
        );
        lift_key(&m, &mut c);
        let k = nd(&m, Prop::key);
        assert!(k.is(Kind::SymbolMethod));
        assert_eq!(k.str(Prop::name).as_deref(), Some("q"));
    }

    #[test]
    fn array_spread_of_an_array_literal_is_inlined() {
        let a = num_node(1.0);
        let b = num_node(2.0);
        let inner = Node::new(
            Kind::Array,
            &[(Prop::elements, Val::nodes([a.clone(), b.clone()]))],
        );
        let spread = Node::new(Kind::Expansion, &[(Prop::expression, inner.into())]);
        let hole_inner = Node::new(
            Kind::Array,
            &[(Prop::elements, Val::nodes([Node::new(Kind::Hole, &[])]))],
        );
        let hole_spread = Node::new(Kind::Expansion, &[(Prop::expression, hole_inner.into())]);
        let c0 = num_node(0.0);
        let list = Val::nodes([c0.clone(), spread, hole_spread.clone()]);
        let l = list.as_list().unwrap();
        inline_array_like_spread(&l);
        let items = list.node_vec();
        assert_eq!(items.len(), 4);
        assert!(items[0].same(&c0) && items[1].same(&a) && items[2].same(&b));
        // a spread of an array with holes is kept
        assert!(items[3].same(&hole_spread));
    }

    #[test]
    fn object_spread_of_constants_is_dropped_but_not_strings() {
        let kv = Node::new(
            Kind::ObjectKeyVal,
            &[(Prop::key, "a".into()), (Prop::value, num_node(1.0).into())],
        );
        let obj = Node::new(
            Kind::Object,
            &[(Prop::properties, Val::nodes([kv.clone()]))],
        );
        let s1 = Node::new(Kind::Expansion, &[(Prop::expression, obj.into())]);
        let s2 = Node::new(Kind::Expansion, &[(Prop::expression, num_node(3.0).into())]);
        let string = Node::new(Kind::String, &[(Prop::value, "xy".into())]);
        let s3 = Node::new(Kind::Expansion, &[(Prop::expression, string.into())]);
        let list = Val::nodes([s1, s2, s3.clone()]);
        inline_object_prop_spread(&list.as_list().unwrap());
        let items = list.node_vec();
        assert_eq!(items.len(), 2);
        assert!(items[0].same(&kv) && items[1].same(&s3));
    }

    #[test]
    fn single_arg_diff_finds_the_one_differing_argument() {
        let call = |args: Vec<Node>| Node::new(Kind::Call, &[(Prop::args, Val::nodes(args))]);
        let (a, b, c) = (num_node(1.0), num_node(2.0), num_node(3.0));
        // `equivalent_to` is identity in the stand-in: same nodes are equal
        assert_eq!(
            single_arg_diff(
                &call(vec![a.clone(), b.clone()]),
                &call(vec![a.clone(), c.clone()])
            ),
            Some(1)
        );
        assert_eq!(
            single_arg_diff(
                &call(vec![a.clone(), b.clone()]),
                &call(vec![c.clone(), num_node(4.0)])
            ),
            None
        );
        let spread = Node::new(Kind::Expansion, &[(Prop::expression, a.clone().into())]);
        assert_eq!(single_arg_diff(&call(vec![spread]), &call(vec![b])), None);
    }

    #[test]
    fn destructuring_export_declarations_are_recognised() {
        let mut c = compressor_with(&[]);
        let d = Node::new(Kind::Destructuring, &[]);
        let vd = Node::new(Kind::VarDef, &[]);
        let var = Node::new(Kind::Var, &[]);
        let export = Node::new(Kind::Export, &[]);
        for n in [&export, &var, &vd, &d] {
            c.push(n);
        }
        assert!(is_destructuring_export_decl(&c));
        c.pop();
        let d2 = Node::new(Kind::Destructuring, &[]);
        c.pop();
        c.push(&d2); // Export > Var > Destructuring: the VarDef is missing
        assert!(!is_destructuring_export_decl(&c));
    }

    fn opt_all(n: &Node, c: &mut Compressor) -> Node {
        optimize(n, c)
    }

    fn sym(name: &str) -> Node {
        Node::new(Kind::SymbolRef, &[(Prop::name, name.into())])
    }

    #[test]
    fn delete_of_a_constant_becomes_a_sequence_with_true() {
        let mut c = compressor_with(&[]);
        let d = Node::new(
            Kind::UnaryPrefix,
            &[
                (Prop::operator, "delete".into()),
                (Prop::expression, num_node(1.0).into()),
            ],
        );
        // with the real `evaluate` the whole `delete 1` is folded to `!0` (Terser does the same)
        let r = opt_all(&d, &mut c);
        assert_eq!(crate::compress::utils::print_to_string(&r), "!0");
    }

    #[test]
    fn unary_plus_distributes_over_a_product() {
        let mut c = compressor_with(&[]);
        let prod = Node::new(
            Kind::Binary,
            &[
                (Prop::operator, "*".into()),
                (Prop::left, sym("a").into()),
                (Prop::right, sym("b").into()),
            ],
        );
        let u = Node::new(
            Kind::UnaryPrefix,
            &[
                (Prop::operator, "-".into()),
                (Prop::expression, prod.into()),
            ],
        );
        let r = opt_all(&u, &mut c);
        assert!(r.is(Kind::Binary) && is_op(&r, "*"));
        let l = nd(&r, Prop::left);
        assert!(l.is(Kind::UnaryPrefix) && is_op(&l, "-"));
        assert_eq!(
            nd(&l, Prop::expression).str(Prop::name).as_deref(),
            Some("a")
        );
    }

    #[test]
    fn a_constant_moves_to_the_left_of_a_commutative_operator() {
        let mut c = compressor_with(&[("lhs_constants", Val::Bool(true))]);
        let b = Node::new(
            Kind::Binary,
            &[
                (Prop::operator, "==".into()),
                (Prop::left, sym("x").into()),
                (Prop::right, num_node(1.0).into()),
            ],
        );
        let r = opt_all(&b, &mut c);
        assert!(nd(&r, Prop::left).is(Kind::Number) && nd(&r, Prop::right).is(Kind::SymbolRef));
    }

    #[test]
    fn a_conditional_with_equal_branches_is_a_sequence() {
        let mut c = compressor_with(&[("conditionals", Val::Bool(true))]);
        let branch = sym("b");
        let cond = Node::new(
            Kind::Conditional,
            &[
                (Prop::condition, sym("c").into()),
                (Prop::consequent, branch.clone().into()),
                (Prop::alternative, branch.into()),
            ],
        );
        let r = opt_all(&cond, &mut c);
        assert_eq!(crate::compress::utils::print_to_string(&r), "b");
    }

    #[test]
    fn flatten_object_picks_the_property_by_index() {
        let c0 = compressor_with(&[("properties", Val::Bool(true))]);
        let mut c = c0;
        let kv = |k: &str, v: f64| {
            Node::new(
                Kind::ObjectKeyVal,
                &[(Prop::key, k.into()), (Prop::value, num_node(v).into())],
            )
        };
        let obj = Node::new(
            Kind::Object,
            &[(Prop::properties, Val::nodes([kv("a", 1.0), kv("b", 2.0)]))],
        );
        let dot = Node::new(
            Kind::Dot,
            &[(Prop::expression, obj.into()), (Prop::property, "b".into())],
        );
        let sub = flatten_object(&dot, "b", &mut c).unwrap();
        assert!(sub.is(Kind::Sub));
        assert!(is_number_value(&nd(&sub, Prop::property), 1.0));
        assert_eq!(nd(&sub, Prop::expression).nodes(Prop::elements).len(), 2);
        assert!(flatten_object(&dot, "__proto__", &mut c).is_none());
        assert!(flatten_object(&dot, "zzz", &mut c).is_none());
    }

    #[test]
    fn a_property_of_an_object_literal_is_inlined() {
        let mut c = compressor_with(&[
            ("properties", Val::Bool(true)),
            ("side_effects", Val::Bool(true)),
        ]);
        let obj = Node::new(
            Kind::Object,
            &[(
                Prop::properties,
                Val::nodes([Node::new(
                    Kind::ObjectKeyVal,
                    &[(Prop::key, "a".into()), (Prop::value, num_node(7.0).into())],
                )]),
            )],
        );
        let dot = Node::new(
            Kind::Dot,
            &[(Prop::expression, obj.into()), (Prop::property, "a".into())],
        );
        let r = opt_all(&dot, &mut c);
        assert!(is_number_value(&r, 7.0), "{:?}", r.kind());
    }

    #[test]
    fn template_strings_fold() {
        let seg = |v: &str| Node::new(Kind::TemplateSegment, &[(Prop::value, v.into())]);
        let mut c = compressor_with(&[("evaluate", Val::Bool(true))]);
        let one = Node::new(
            Kind::TemplateString,
            &[(Prop::segments, Val::nodes([seg("foo")]))],
        );
        let r = opt_all(&one, &mut c);
        assert!(r.is(Kind::String) && r.get(Prop::value).as_str() == Some("foo"));

        let name = Node::new(Kind::String, &[(Prop::value, "x".into())]);
        let three = Node::new(
            Kind::TemplateString,
            &[(
                Prop::segments,
                Val::nodes([seg("foo"), name.clone(), seg("")]),
            )],
        );
        let r = opt_all(&three, &mut c);
        // `"foo" + "x"` is then folded by the real `evaluate`
        assert!(r.is(Kind::String));
        assert_eq!(r.get(Prop::value).as_str(), Some("foox"));
    }

    #[test]
    fn return_and_yield_of_undefined_lose_their_value() {
        let mut c = compressor_with(&[]);
        let ret = Node::new(
            Kind::Return,
            &[(Prop::value, Node::new(Kind::Undefined, &[]).into())],
        );
        opt_all(&ret, &mut c);
        assert!(ret.get(Prop::value).is_nullish());
        let y = Node::new(
            Kind::Yield,
            &[(Prop::expression, Node::new(Kind::Undefined, &[]).into())],
        );
        opt_all(&y, &mut c);
        assert!(y.get(Prop::expression).is_nullish());
        let star = Node::new(
            Kind::Yield,
            &[
                (Prop::expression, Node::new(Kind::Undefined, &[]).into()),
                (Prop::is_star, Val::Bool(true)),
            ],
        );
        opt_all(&star, &mut c);
        assert!(star.get(Prop::expression).as_node().is_some());
    }

    #[test]
    fn undefined_infinity_and_nan_are_rewritten() {
        let mut c = compressor_with(&[]);
        let r = opt_all(&Node::new(Kind::Undefined, &[]), &mut c);
        assert!(r.is(Kind::UnaryPrefix) && is_op(&r, "void"));
        let r = opt_all(&Node::new(Kind::Infinity, &[]), &mut c);
        assert!(r.is(Kind::Binary) && is_op(&r, "/"));
        assert!(
            is_number_value(&nd(&r, Prop::left), 1.0) && is_number_value(&nd(&r, Prop::right), 0.0)
        );
    }

    #[test]
    fn the_optimized_flag_stops_a_second_run() {
        let mut c = compressor_with(&[("booleans", Val::Bool(true))]);
        let t = Node::new(Kind::True, &[]);
        let r = opt_all(&t, &mut c);
        assert!(r.is(Kind::UnaryPrefix));
        // `r` carries OPTIMIZED: running again returns it untouched
        let again = opt_all(&r, &mut c);
        assert!(again.same(&r));
    }
}
