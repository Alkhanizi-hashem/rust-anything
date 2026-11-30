//! `lib/compress/evaluate.js`: constant folding.
//!
//! `node.evaluate(compressor)` is [`evaluate`] (a [`Val`]: the constant, or `Val::Node(node)` when
//! the expression could not be reduced) and [`evaluate_ev`] (the evaluator's own value type, which
//! also tells BigInts, arrays...). `node._eval(compressor, depth, ast_chain)` is [`_eval`]; it
//! returns an [`Ev`], where `Ev::Node(n)` with `n` the node itself is JavaScript's `return this`.
use crate::compress::Compressor;
use crate::compress::common::{bigint_val, get_value, regexp_is_safe, regexp_source_fix};
use crate::compress::index_a::fixed_value;
use crate::compress::inference::{has_side_effects, is_undeclared_ref};
use crate::fxhash::HashMap;
use crate::js_bigint::BigInt;
use crate::js_builtins;
use crate::js_ops::*;
use crate::js_regex::Regex;
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::transform::ast_clone;
use crate::val::Val;
use crate::walk::{Visitor, length_property};
use std::cell::RefCell;
use std::rc::Rc;

/// `AST_Node.evaluate(compressor)` in the evaluator's terms: a constant (`Ev::Str`, `Ev::Num`,
/// `Ev::Bool`, `Ev::Undef`, `Ev::Null`, `Ev::Big`, `Ev::Regex`) or `Ev::Node(node)` (`this`) when
/// the expression cannot be reduced.
pub fn evaluate_ev(node: &Node, compressor: &Compressor) -> Ev {
    if !compressor.option_bool("evaluate") {
        return Ev::Node(node.clone());
    }
    let val = _eval(node, compressor, 1.0, false);
    if !val.truthy() || matches!(val, Ev::Regex(_)) {
        return val;
    }
    if matches!(val.type_of(), "function" | "object" | "symbol") {
        return Ev::Node(node.clone());
    }
    // Evaluated strings can be larger than the original expression
    if let Ev::Str(s) = &val {
        let unevaluated_size = size_of(node, compressor);
        if crate::js::length(s) as f64 + 2.0 > unevaluated_size {
            return Ev::Node(node.clone());
        }
    }
    val
}

/// `ast.size(compressor)`.
fn size_of(node: &Node, compressor: &Compressor) -> f64 {
    crate::size::size(node, Some(compressor), None).unwrap_or(0.0)
}

/// An evaluated value as a [`Val`]: `Val::Node(node)` for anything that is not a constant (what
/// `evaluate()` returns for an object or a function).
pub fn ev_to_val(ev: &Ev) -> Val {
    match ev {
        Ev::Undef => Val::Undef,
        Ev::Null => Val::Null,
        Ev::Bool(b) => Val::Bool(*b),
        Ev::Num(n) => Val::Num(*n),
        Ev::Str(s) => Val::Str(s.clone()),
        Ev::Big(b) => bigint_val((**b).clone()),
        Ev::Regex(r) => Val::Regex(Rc::new((
            Rc::from(regexp_source_fix(&regexp_source_for_display(&r.source))),
            r.flags.clone(),
        ))),
        Ev::Node(n) => Val::Node(n.clone()),
        _ => Val::Undef,
    }
}

/// `node.evaluate(compressor)`: the constant (`Num`, `Str`, `Bool`, `Null`, `Undef`, `Regex`, or a
/// BigInt in `Val::Any`, see `common::bigint_val`) or `Val::Node(node)` when it cannot be reduced.
pub fn evaluate(node: &Node, compressor: &Compressor) -> Val {
    ev_to_val(&evaluate_ev(node, compressor))
}

/// `node._eval(compressor)` (no depth: `undefined`) as a [`Val`]; an object or function value is
/// reported as `Val::Node(node)`.
pub fn eval(node: &Node, compressor: &Compressor) -> Val {
    let v = _eval(node, compressor, f64::NAN, false);
    match v {
        Ev::Array(_) | Ev::Object(_) | Ev::Func(_) | Ev::Global(_) | Ev::Nullish => {
            Val::Node(node.clone())
        }
        other => ev_to_val(&other),
    }
}

const UNARY_PREFIX: &[&str] = &["!", "~", "-", "+", "void"];

/// `node.is_constant()`: accommodate when compress option `evaluate=false` as well as the common
/// constant expressions `!0` and `-1`.
pub fn is_constant(node: &Node) -> bool {
    if node.is(Kind::Constant) {
        return !node.is(Kind::RegExp);
    }
    node.is(Kind::UnaryPrefix)
        && node
            .str(Prop::operator)
            .is_some_and(|op| UNARY_PREFIX.contains(&&*op))
        && node
            .node(Prop::expression)
            .is_some_and(|e| e.is(Kind::Constant) || is_constant(&e))
}

/// A cached `new RegExp(source, flags)` (`None` is the `null` of a pattern that did not compile), with
/// the key kept alive so its address is never reused.
type EvaluatedRegexp = (Rc<(Rc<str>, Rc<str>)>, Option<Rc<JsRegExp>>);

thread_local! {
    /// `reentrant_ref_eval`: the `AST_SymbolRef`s being evaluated (avoids infinite recursion).
    static REENTRANT: RefCell<Vec<Node>> = const { RefCell::new(Vec::new()) };
    /// `compressor.evaluated_regexps`: one `RegExp` object per regexp literal value (identity), so
    /// `lastIndex` persists between evaluations as in the JavaScript. The key is kept alive.
    static EVALUATED_REGEXPS: RefCell<HashMap<usize, EvaluatedRegexp>> = RefCell::new(HashMap::default());
    /// The `hasOwnProperty.call` nodes whose first argument (`compressor.parent().args[0]`) is being
    /// evaluated: when that argument is the node itself, Terser recurses until the stack is exhausted
    /// and throws a `RangeError`; here the node is left alone.
    static HOP_CALL_ARG: RefCell<Vec<Node>> = const { RefCell::new(Vec::new()) };
}

fn this_node(n: &Node) -> Ev {
    Ev::Node(n.clone())
}

fn p(n: &Node, prop: Prop) -> Option<Node> {
    n.node(prop)
}

fn op_of(n: &Node) -> String {
    n.str(Prop::operator)
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// `node._eval(compressor, depth, ast_chain)`.
pub fn _eval(node: &Node, compressor: &Compressor, depth: f64, ast_chain: bool) -> Ev {
    for k in node.kind().chain() {
        match k {
            // `def_eval(AST_New, return_this)`
            Kind::New => return this_node(node),
            Kind::Call => return eval_call(node, compressor, depth, ast_chain),
            Kind::PropAccess => return eval_prop_access(node, compressor, depth, ast_chain),
            Kind::Chain => {
                let Some(e) = p(node, Prop::expression) else {
                    return this_node(node);
                };
                let evaluated = _eval(&e, compressor, depth, true);
                return match evaluated {
                    Ev::Nullish => Ev::Undef,
                    ref v if v.is_same_node(&e) => this_node(node),
                    other => other,
                };
            }
            Kind::SymbolRef => return eval_symbol_ref(node, compressor, depth),
            Kind::Conditional => {
                let (Some(c), Some(cons), Some(alt)) = (
                    p(node, Prop::condition),
                    p(node, Prop::consequent),
                    p(node, Prop::alternative),
                ) else {
                    return this_node(node);
                };
                let condition = _eval(&c, compressor, depth, false);
                if condition.is_same_node(&c) {
                    return this_node(node);
                }
                let chosen = if condition.truthy() { cons } else { alt };
                let value = _eval(&chosen, compressor, depth, false);
                return if value.is_same_node(&chosen) {
                    this_node(node)
                } else {
                    value
                };
            }
            Kind::Binary => return eval_binary(node, compressor, depth),
            Kind::UnaryPrefix => return eval_unary_prefix(node, compressor, depth),
            Kind::Object => return eval_object(node, compressor, depth),
            Kind::Array => return eval_array(node, compressor, depth),
            Kind::Function => {
                if compressor.option_bool("unsafe") {
                    return Ev::Func(Rc::new(JsFunc { node: node.clone() }));
                }
                return this_node(node);
            }
            Kind::TemplateString => {
                let segs = node.nodes(Prop::segments);
                if segs.len() != 1 {
                    return this_node(node);
                }
                return match segs[0].get(Prop::value) {
                    Val::Str(s) => Ev::Str(s),
                    _ => Ev::Undef,
                };
            }
            Kind::RegExp => return eval_regexp(node),
            Kind::BigInt => {
                let text = match node.get(Prop::value) {
                    Val::Str(s) => s.to_string(),
                    _ => String::new(),
                };
                return match BigInt::parse(&text) {
                    Some(b) => Ev::big(b),
                    None => this_node(node),
                };
            }
            Kind::Constant => return ev_of_constant(node),
            Kind::Lambda | Kind::Class => return this_node(node),
            // the JavaScript throws "Cannot evaluate a statement [file:line,col]"; nothing calls
            // `evaluate` on a statement, here it is left alone
            Kind::Statement => return this_node(node),
            Kind::Node => return this_node(node),
            _ => {}
        }
    }
    this_node(node)
}

fn ev_of_constant(node: &Node) -> Ev {
    match get_value(node) {
        Val::Undef => Ev::Undef,
        Val::Null => Ev::Null,
        Val::Bool(b) => Ev::Bool(b),
        Val::Num(n) => Ev::Num(n),
        Val::Str(s) => Ev::Str(s),
        _ => Ev::Undef,
    }
}

fn eval_regexp(node: &Node) -> Ev {
    let Val::Regex(value) = node.get(Prop::value) else {
        return this_node(node);
    };
    let key = Rc::as_ptr(&value) as usize;
    let cached = EVALUATED_REGEXPS.with(|m| m.borrow().get(&key).map(|e| e.1.clone()));
    let evaluated = match cached {
        Some(e) => e,
        None => {
            if !regexp_is_safe(&value.0) {
                return this_node(node);
            }
            let created = match Regex::new(&value.0, &value.1) {
                Ok(_) => Some(Rc::new(JsRegExp::new(&value.0, &value.1))),
                Err(_) => None,
            };
            EVALUATED_REGEXPS
                .with(|m| m.borrow_mut().insert(key, (value.clone(), created.clone())));
            created
        }
    };
    match evaluated {
        Some(r) => Ev::Regex(r),
        None => this_node(node),
    }
}

fn eval_array(node: &Node, compressor: &Compressor, depth: f64) -> Ev {
    if compressor.option_bool("unsafe") {
        let mut elements = Vec::new();
        for element in node.nodes(Prop::elements) {
            let value = _eval(&element, compressor, depth, false);
            if value.is_same_node(&element) {
                return this_node(node);
            }
            elements.push(value);
        }
        return Ev::array(elements);
    }
    this_node(node)
}

fn eval_object(node: &Node, compressor: &Compressor, depth: f64) -> Ev {
    if !compressor.option_bool("unsafe") {
        return this_node(node);
    }
    let mut val = JsObject::default();
    for prop in node.nodes(Prop::properties) {
        if prop.is(Kind::Expansion) {
            return this_node(node);
        }
        let key: Rc<str> = match prop.get(Prop::key) {
            Val::Node(k) if k.is(Kind::Symbol) => k.str(Prop::name).unwrap_or_else(|| Rc::from("")),
            Val::Node(k) => {
                let v = _eval(&k, compressor, depth, false);
                if v.is_same_node(&k) {
                    return this_node(node);
                }
                to_property_key(&v)
            }
            Val::Str(s) => s,
            other => Rc::from(match other {
                Val::Num(n) => number_to_string(n),
                Val::Undef => "undefined".to_string(),
                Val::Null => "null".to_string(),
                Val::Bool(b) => b.to_string(),
                _ => String::new(),
            }),
        };
        // `typeof Object.prototype[key] === "function"`
        if js_builtins::is_object_prototype_function(&key) {
            return this_node(node);
        }
        let Some(value) = prop.node(Prop::value) else {
            return this_node(node);
        };
        if value.is(Kind::Function) {
            continue;
        }
        let v = _eval(&value, compressor, depth, false);
        if v.is_same_node(&value) {
            return this_node(node);
        }
        // `val.__proto__ = v` runs the setter: an object or `null` becomes the prototype, any other
        // value is ignored and no property is made
        if &*key == "__proto__" {
            match &v {
                Ev::Object(o) => val.exotic_proto |= o.borrow().exotic_proto,
                Ev::Null | Ev::Array(_) | Ev::Regex(_) | Ev::Func(_) | Ev::Global(_) => {
                    val.exotic_proto = true
                }
                _ => {}
            }
            continue;
        }
        val.set(key, v);
    }
    Ev::Object(Rc::new(RefCell::new(val)))
}

fn eval_unary_prefix(node: &Node, compressor: &Compressor, depth: f64) -> Ev {
    let Some(e0) = p(node, Prop::expression) else {
        return this_node(node);
    };
    let op = op_of(node);
    if compressor.option_bool("typeofs") && op == "typeof" {
        // Function would be evaluated to an array and so typeof would
        // incorrectly return 'object'. Hence making is a special case.
        let fixed = || {
            if e0.is(Kind::SymbolRef) {
                fixed_value(&e0)
            } else {
                None
            }
        };
        if e0.is(Kind::Lambda) || fixed().is_some_and(|f| f.is(Kind::Lambda)) {
            return Ev::str("function");
        }
        if (e0.is(Kind::Object)
            || e0.is(Kind::Array)
            || fixed().is_some_and(|f| f.is(Kind::Object) || f.is(Kind::Array)))
            && !has_side_effects(&e0, compressor)
        {
            return Ev::str("object");
        }
    }
    let mut depth = depth;
    if !matches!(op.as_str(), "!" | "typeof" | "void") {
        depth += 1.0;
    }
    let e = _eval(&e0, compressor, depth, false);
    if e.is_same_node(&e0) {
        return this_node(node);
    }
    match op.as_str() {
        "!" => Ev::Bool(!e.truthy()),
        "typeof" => {
            // typeof <RegExp> returns "object" or "function" on different platforms
            // so cannot evaluate reliably
            if matches!(e, Ev::Regex(_)) {
                return this_node(node);
            }
            Ev::str(e.type_of())
        }
        "void" => Ev::Undef,
        "~" => match &e {
            Ev::Big(b) => Ev::big(b.not()),
            other => match to_number(other) {
                Ok(n) => Ev::Num(!to_int32(n) as f64),
                Err(_) => this_node(node),
            },
        },
        "-" => match &e {
            Ev::Big(b) => Ev::big(b.neg()),
            other => match to_number(other) {
                Ok(n) => Ev::Num(-n),
                Err(_) => this_node(node),
            },
        },
        "+" => match to_number(&e) {
            Ok(n) => Ev::Num(n),
            // `+1n` throws a TypeError in the JavaScript
            Err(_) => this_node(node),
        },
        _ => this_node(node),
    }
}

fn eval_binary(node: &Node, compressor: &Compressor, depth: f64) -> Ev {
    let (Some(l), Some(r)) = (p(node, Prop::left), p(node, Prop::right)) else {
        return this_node(node);
    };
    let op = op_of(node);
    let mut depth = depth;
    if !matches!(op.as_str(), "&&" | "||" | "??" | "===" | "!==") {
        depth += 1.0;
    }
    let left = _eval(&l, compressor, depth, false);
    if left.is_same_node(&l) {
        return this_node(node);
    }
    let right = _eval(&r, compressor, depth, false);
    if right.is_same_node(&r) {
        return this_node(node);
    }
    if !left.is_nullish_value()
        && !right.is_nullish_value()
        && matches!(op.as_str(), "==" | "!=" | "===" | "!==")
        && left.has_identity()
        && right.has_identity()
        && left.type_of() == right.type_of()
    {
        // Do not compare by reference
        return this_node(node);
    }
    // Do not mix BigInt and Number
    // Don't use `>>>` on BigInt or `/ 0n` or `% 0n` (error)
    // Don't use `**` on BigInt (slow)
    let lbig = matches!(left, Ev::Big(_));
    let rbig = matches!(right, Ev::Big(_));
    if lbig != rbig {
        return this_node(node);
    }
    if lbig {
        let zero_divisor = matches!(&right, Ev::Big(b) if b.is_zero());
        if ((op == "/" || op == "%") && zero_divisor) || op == ">>>" || op == "**" {
            return this_node(node);
        }
    }
    let result = match op.as_str() {
        "&&" => {
            if left.truthy() {
                right
            } else {
                left
            }
        }
        "||" => {
            if left.truthy() {
                left
            } else {
                right
            }
        }
        "??" => {
            if !left.is_nullish_value() {
                left
            } else {
                right
            }
        }
        "|" | "&" | "^" | "+" | "*" | "**" | "/" | "%" | "-" | "<<" | ">>" | ">>>" | "=="
        | "===" | "!=" | "!==" | "<" | "<=" | ">" | ">=" => match binary_op(&op, &left, &right) {
            Ok(v) => v,
            Err(_) => return this_node(node),
        },
        _ => return this_node(node),
    };
    if let Ev::Num(n) = result
        && n.is_nan()
        && compressor.find_parent(Kind::With).is_some()
    {
        // leave original expression as is
        return this_node(node);
    }
    result
}

fn eval_symbol_ref(node: &Node, compressor: &Compressor, depth: f64) -> Ev {
    if REENTRANT.with(|r| r.borrow().iter().any(|n| n.same(node))) {
        return this_node(node);
    }
    let Some(fixed) = fixed_value(node) else {
        return this_node(node);
    };
    REENTRANT.with(|r| r.borrow_mut().push(node.clone()));
    let value = _eval(&fixed, compressor, depth, false);
    REENTRANT.with(|r| {
        let mut r = r.borrow_mut();
        if let Some(i) = r.iter().position(|n| n.same(node)) {
            r.remove(i);
        }
    });
    if value.is_same_node(&fixed) {
        return this_node(node);
    }
    if value.truthy() && value.type_of() == "object" {
        let escaped = node.definition().map_or(0, |d| d.borrow().escaped);
        if escaped != 0 && depth > escaped as f64 {
            return this_node(node);
        }
    }
    value
}

/// `global_objs[name]`.
fn global_obj(name: &str) -> Option<Ev> {
    match name {
        "Array" => Some(Ev::Global("Array")),
        "Math" => Some(Ev::Global("Math")),
        "Number" => Some(Ev::Global("Number")),
        "Object" => Some(Ev::Global("Object")),
        "String" => Some(Ev::Global("String")),
        _ => None,
    }
}

/// The `first_arg` of the `hasOwnProperty.call(x)` special case: `true` when it is nullish or an
/// undeclared reference (the expression is returned as a clone, not evaluated).
fn has_own_property_call_undeclared(first_arg: Option<Ev>) -> bool {
    let first_arg = match first_arg {
        None => return true,
        Some(a) => a,
    };
    let first_arg = match first_arg {
        Ev::Node(n) if n.is(Kind::Dot) => match n.node(Prop::expression) {
            Some(e) => Ev::Node(e),
            None => Ev::Undef,
        },
        other => other,
    };
    match first_arg {
        Ev::Undef | Ev::Null => true,
        Ev::Node(n) => n.definition().is_some_and(|d| d.borrow().undeclared),
        _ => false,
    }
}

fn eval_prop_access(node: &Node, compressor: &Compressor, depth: f64, ast_chain: bool) -> Ev {
    let Some(exp) = p(node, Prop::expression) else {
        return this_node(node);
    };
    let property = node.get(Prop::property);
    let is_length = property.as_str() == Some("length");
    let unsafe_ = compressor.option_bool("unsafe");
    let mut obj: Option<Ev> = if ast_chain || is_length || unsafe_ {
        Some(_eval(&exp, compressor, depth + 1.0, ast_chain))
    } else {
        None
    };

    if ast_chain
        && let Some(o) = &obj
        && (matches!(o, Ev::Nullish) || (node.get(Prop::optional).truthy() && o.is_nullish_value()))
    {
        return Ev::Nullish;
    }

    // `.length` of strings and arrays is always safe
    if is_length {
        if let Some(Ev::Str(s)) = &obj {
            return Ev::Num(crate::js::length(s) as f64);
        }
        if let Some(Ev::Node(o)) = &obj {
            let is_spreadless_array = o.is(Kind::Array)
                && o.nodes(Prop::elements)
                    .iter()
                    .all(|el| !el.is(Kind::Expansion));
            if is_spreadless_array
                && o.nodes(Prop::elements)
                    .iter()
                    .all(|el| !has_side_effects(el, compressor))
            {
                return Ev::Num(o.nodes(Prop::elements).len() as f64);
            }
        }
    }

    if unsafe_ {
        let key: Ev = match &property {
            Val::Node(kn) => {
                let k = _eval(kn, compressor, depth, false);
                if k.is_same_node(kn) {
                    return this_node(node);
                }
                k
            }
            Val::Str(s) => Ev::Str(s.clone()),
            _ => Ev::Undef,
        };
        let key_str = to_property_key(&key);
        if is_undeclared_ref(&exp) {
            let name = exp.str(Prop::name).unwrap_or_else(|| Rc::from(""));
            let first_arg: Option<Option<Ev>> =
                if &*name == "hasOwnProperty" && key.as_str() == Some("call") {
                    // `aa = compressor.parent() && compressor.parent().args`
                    match compressor.parent(0) {
                        None => Some(None),
                        Some(parent) => {
                            if parent.has(Prop::args) {
                                if HOP_CALL_ARG.with(|g| g.borrow().iter().any(|n| n.same(node))) {
                                    return this_node(node);
                                }
                                let args = parent.nodes(Prop::args);
                                HOP_CALL_ARG.with(|g| g.borrow_mut().push(node.clone()));
                                let first = args.first().map(|a| evaluate_ev(a, compressor));
                                HOP_CALL_ARG.with(|g| g.borrow_mut().pop());
                                Some(first)
                            } else {
                                Some(None)
                            }
                        }
                    }
                } else {
                    None
                };
            if let Some(fa) = first_arg
                && has_own_property_call_undeclared(fa)
            {
                return Ev::Node(ast_clone(node, false));
            }
            if !matches!(key, Ev::Str(_))
                || !compressor.is_pure_native_static_property(&name, &key_str)
            {
                return this_node(node);
            }
            return match global_obj(&name) {
                Some(Ev::Global(g)) => {
                    js_builtins::static_property(g, &key_str).unwrap_or(this_node(node))
                }
                _ => this_node(node),
            };
        }
        let Some(obj) = obj.take() else {
            return this_node(node);
        };
        if let Ev::Regex(r) = &obj {
            if loose_equals(&key, &Ev::str("source")) {
                return Ev::string(regexp_source_fix(&regexp_source_for_display(&r.source)));
            } else if loose_equals(&key, &Ev::str("flags"))
                || (matches!(key, Ev::Str(_))
                    && matches!(
                        &*key_str,
                        "dotAll" | "global" | "ignoreCase" | "multiline" | "sticky" | "unicode"
                    ))
            {
                return match &*key_str {
                    "flags" => Ev::Str(r.flags.clone()),
                    "dotAll" => Ev::Bool(r.has_flag('s')),
                    "global" => Ev::Bool(r.has_flag('g')),
                    "ignoreCase" => Ev::Bool(r.has_flag('i')),
                    "multiline" => Ev::Bool(r.has_flag('m')),
                    "sticky" => Ev::Bool(r.has_flag('y')),
                    "unicode" => Ev::Bool(r.has_flag('u')),
                    _ => Ev::str(&to_js_string(&Ev::Regex(r.clone()))),
                };
            }
        }
        if !obj.truthy() || obj.is_same_node(&exp) {
            return this_node(node);
        }
        if let Ev::Func(f) = &obj {
            // `HOP(fn, key)`: the function's own `name`, `length`, `node` and `toString`
            if !matches!(
                &*key_str,
                "name" | "length" | "node" | "toString" | "prototype"
            ) {
                return this_node(node);
            }
            return match &*key_str {
                "name" => match f.node.node(Prop::name) {
                    Some(n) => Ev::Str(n.str(Prop::name).unwrap_or_else(|| Rc::from(""))),
                    None => Ev::str(""),
                },
                "length" => Ev::Num(length_property(&f.node) as f64),
                _ => this_node(node),
            };
        }
        return match js_builtins::own_property(&obj, &key_str) {
            Some(v) => v,
            None => this_node(node),
        };
    }
    this_node(node)
}

fn eval_call(node: &Node, compressor: &Compressor, depth: f64, ast_chain: bool) -> Ev {
    let Some(exp) = p(node, Prop::expression) else {
        return this_node(node);
    };
    if ast_chain {
        let callee = _eval(&exp, compressor, depth, true);
        if matches!(callee, Ev::Nullish)
            || (node.get(Prop::optional).truthy() && callee.is_nullish_value())
        {
            return Ev::Nullish;
        }
    }
    if !(compressor.option_bool("unsafe") && exp.is(Kind::PropAccess)) {
        return this_node(node);
    }
    let key: Ev = match exp.get(Prop::property) {
        Val::Node(kn) => {
            let k = _eval(&kn, compressor, depth, false);
            if !matches!(k, Ev::Str(_) | Ev::Num(_)) {
                return this_node(node);
            }
            k
        }
        Val::Str(s) => Ev::Str(s),
        _ => Ev::Undef,
    };
    let key_str = to_property_key(&key);
    let Some(e) = p(&exp, Prop::expression) else {
        return this_node(node);
    };
    let args_nodes = node.nodes(Prop::args);
    let val: Ev;
    if is_undeclared_ref(&e) {
        let name = e.str(Prop::name).unwrap_or_else(|| Rc::from(""));
        if &*name == "hasOwnProperty" && key.as_str() == Some("call") {
            let first_arg = args_nodes.first().map(|a| evaluate_ev(a, compressor));
            if has_own_property_call_undeclared(first_arg) {
                return Ev::Node(ast_clone(node, false));
            }
        }
        if !matches!(key, Ev::Str(_)) || !compressor.is_pure_native_static_fn(&name, &key_str) {
            return this_node(node);
        }
        match global_obj(&name) {
            Some(g) => val = g,
            // `val[key]` of `undefined`: a TypeError that Terser catches
            None => return this_node(node),
        }
    } else {
        val = _eval(&e, compressor, depth + 1.0, false);
        if val.is_same_node(&e) || !val.truthy() {
            return this_node(node);
        }
        if !matches!(key, Ev::Str(_))
            || !compressor.is_pure_native_method(js_builtins::constructor_name(&val), &key_str)
        {
            return this_node(node);
        }
    }
    let mut args = Vec::with_capacity(args_nodes.len());
    for arg in &args_nodes {
        let value = _eval(arg, compressor, depth, false);
        if value.is_same_node(arg) {
            return this_node(node);
        }
        if arg.is(Kind::Lambda) {
            return this_node(node);
        }
        args.push(value);
    }
    let result = match &val {
        Ev::Global(g) => js_builtins::call_static(g, &key_str, &args),
        other => js_builtins::call_method(other, &key_str, &args),
    };
    match result {
        Ok(v) => v,
        // "We don't really care"
        Err(_) => this_node(node),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compress::{CompressorInit, Options};
    use crate::transform::make_node;

    fn num(v: f64) -> Node {
        make_node(Kind::Number, None, &[(Prop::value, Val::Num(v))])
    }
    fn string(s: &str) -> Node {
        make_node(Kind::String, None, &[(Prop::value, Val::str(s))])
    }
    fn bin(op: &str, l: Node, r: Node) -> Node {
        make_node(
            Kind::Binary,
            None,
            &[
                (Prop::operator, Val::str(op)),
                (Prop::left, Val::Node(l)),
                (Prop::right, Val::Node(r)),
            ],
        )
    }
    fn compressor(opts: &[(&str, Val)]) -> Compressor {
        let mut o = Options::new();
        for (k, v) in opts {
            o.set(*k, v.clone());
        }
        Compressor::new(&o, CompressorInit::default()).expect("compressor")
    }

    #[test]
    fn folds_arithmetic() {
        let c = compressor(&[]);
        let e = bin("*", bin("+", num(1.0), num(2.0)), num(4.0));
        assert!(matches!(evaluate(&e, &c), Val::Num(n) if n == 12.0));
        let e = bin("<", string("10"), string("9"));
        assert!(matches!(evaluate(&e, &c), Val::Bool(true)));
    }

    #[test]
    fn leaves_what_it_cannot_fold() {
        let c = compressor(&[]);
        let x = make_node(Kind::SymbolRef, None, &[(Prop::name, Val::str("x"))]);
        let e = bin("+", num(1.0), x);
        assert!(matches!(evaluate(&e, &c), Val::Node(n) if n.same(&e)));
        let c = compressor(&[("evaluate", Val::Bool(false))]);
        let e = bin("+", num(1.0), num(2.0));
        assert!(matches!(evaluate(&e, &c), Val::Node(n) if n.same(&e)));
    }

    #[test]
    fn a_long_string_is_not_worth_it() {
        // 'abcd' + 'efgh' is 15 characters; the result 'abcdefgh' with its quotes is 10: folded
        let c = compressor(&[]);
        let e = bin("+", string("abcd"), string("efgh"));
        assert!(matches!(evaluate(&e, &c), Val::Str(s) if &*s == "abcdefgh"));
        // 'a' + 'b' is 7 characters, 'ab' only 4
        let e = bin("+", string("a"), string("b"));
        assert!(matches!(evaluate(&e, &c), Val::Str(s) if &*s == "ab"));
    }

    #[test]
    fn unsafe_calls_a_native_method() {
        let c = compressor(&[("unsafe", Val::Bool(true))]);
        let call = make_node(
            Kind::Call,
            None,
            &[
                (
                    Prop::expression,
                    Val::Node(make_node(
                        Kind::Dot,
                        None,
                        &[
                            (Prop::expression, Val::Node(string("abc"))),
                            (Prop::property, Val::str("toUpperCase")),
                        ],
                    )),
                ),
                (Prop::args, Val::list(Vec::new())),
            ],
        );
        assert!(matches!(evaluate(&call, &c), Val::Str(s) if &*s == "ABC"));
        let c = compressor(&[]);
        assert!(matches!(evaluate(&call, &c), Val::Node(_)));
    }
}
