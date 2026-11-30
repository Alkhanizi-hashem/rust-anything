//! `lib/compress/index.js`, first half: from the `Compressor` class's helpers to
//! `AST_Unary.lift_sequences` (lines 1 to 2099). The class itself is in `compress/mod.rs`.
//!
//! A `def_optimize(AST_X, fn)` is a branch of [`optimize_class`]; [`optimize`] is the wrapper
//! `def_optimize` builds around every one of them. Calls into other slices of the compressor go
//! through the private `ext` module at the end of this file, so a signature that differs from what
//! this file assumed is fixed in one place.
use super::compressor_flags::{
    CLEAR_BETWEEN_PASSES, OPTIMIZED, SQUEEZED, TOP, UNUSED, clear_flag, has_flag, set_flag,
};
use super::{
    Compressor, CompressorInit, common, index_b, inference, optimize_owner, reduce_vars, strict_eq,
    to_int32, to_js_string, utils,
};
use crate::fxhash::HashMap;
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::scope::{CreateSymbol, Def, Fixed, JsError, OMap, ScopeOptions};
use crate::transform::{Out, TreeTransformer, descend, make_node};
use crate::val::{List, Val};
use crate::walk::{Descend, Ret, TreeWalker, Visitor, walk};
use std::cell::RefCell;
use std::rc::Rc;

/// Every class that has a `def_optimize` in lines 1 to 2099.
pub const OPTIMIZE_KINDS: &[Kind] = &[
    Kind::Node,
    Kind::Directive,
    Kind::Debugger,
    Kind::LabeledStatement,
    Kind::Block,
    Kind::BlockStatement,
    Kind::Lambda,
    Kind::SimpleStatement,
    Kind::While,
    Kind::Do,
    Kind::For,
    Kind::If,
    Kind::Switch,
    Kind::Try,
    Kind::Definitions,
    Kind::VarDef,
    Kind::Import,
    Kind::Call,
    Kind::New,
    Kind::Sequence,
];

// ---------------------------------------------------------------------------------------------
// small helpers over nodes and JS arrays

/// `make_node(kind, orig, { ...props })`.
fn mk(kind: Kind, orig: &Node, props: &[(Prop, Val)]) -> Node {
    make_node(kind, Some(orig), props)
}

/// The properties `kind` declares, read from `src`: what `new CTOR(src)` copies when `src` is the
/// props object (`make_node(AST_For, self, self)`).
fn props_of(src: &Node, kind: Kind) -> Vec<(Prop, Val)> {
    kind.props().iter().map(|p| (*p, src.get(*p))).collect()
}

fn nv(n: &Node) -> Val {
    Val::Node(n.clone())
}

fn opt_nv(n: Option<Node>) -> Val {
    n.map_or(Val::Null, Val::Node)
}

/// The array a property holds (shared, as in JS).
fn list_of(node: &Node, p: Prop) -> List {
    match node.get(p) {
        Val::List(l) => l,
        _ => Rc::new(RefCell::new(Vec::new())),
    }
}

fn new_list(nodes: Vec<Node>) -> List {
    Rc::new(RefCell::new(nodes.into_iter().map(Val::Node).collect()))
}

fn l_len(l: &List) -> usize {
    l.borrow().len()
}

fn l_node(l: &List, i: usize) -> Option<Node> {
    l.borrow().get(i).and_then(Val::as_node)
}

fn l_nodes(l: &List) -> Vec<Node> {
    l.borrow().iter().filter_map(Val::as_node).collect()
}

fn l_push(l: &List, n: Node) {
    l.borrow_mut().push(Val::Node(n));
}

fn l_index_of(l: &List, n: &Node) -> isize {
    l.borrow()
        .iter()
        .position(|v| v.as_node().is_some_and(|x| x.same(n)))
        .map_or(-1, |i| i as isize)
}

fn last_of(l: &List) -> Option<Node> {
    l_len(l).checked_sub(1).and_then(|i| l_node(l, i))
}

/// `array.splice(start, delete_count, ...items)` with JavaScript's clamping; returns the removed items.
fn js_splice(l: &List, start: isize, delete_count: isize, items: Vec<Val>) -> Vec<Val> {
    let len = l.borrow().len() as isize;
    // no caller passes a negative `start`
    let start = start.clamp(0, len) as usize;
    let del = delete_count.max(0).min(len - start as isize) as usize;
    l.borrow_mut().splice(start..start + del, items).collect()
}

/// `a.concat(b)` for two arrays.
fn concat(a: &List, b: &List) -> List {
    let mut v = a.borrow().clone();
    v.extend(b.borrow().iter().cloned());
    Rc::new(RefCell::new(v))
}

/// `node.transform(compressor)`.
fn transform_node(node: &Node, c: &mut Compressor) -> Node {
    node.transform(c).node().unwrap_or_else(|| node.clone())
}

/// `is_empty(thing)` for a property that may be `null`: only `null` itself is "nothing"
/// (`undefined` is not empty).
fn is_empty_val(v: &Val) -> bool {
    match v {
        Val::Null => true,
        Val::Node(n) => ext::is_empty(Some(n)),
        _ => false,
    }
}

/// `value == ""` (loose equality with the empty string) for the values `evaluate` returns.
fn loose_eq_empty_string(v: &Val) -> bool {
    match v {
        Val::Str(s) => s.is_empty(),
        Val::Num(n) => *n == 0.0,
        Val::Bool(b) => !*b,
        _ => false,
    }
}

// ---------------------------------------------------------------------------------------------
// def_optimize

/// `node.optimize(compressor)`: the `def_optimize` wrapper around the optimizer of the nearest class.
pub fn optimize(node: &Node, compressor: &mut Compressor) -> Node {
    if has_flag(node, OPTIMIZED) {
        return node.clone();
    }
    if compressor.has_directive("use asm").truthy() {
        return node.clone();
    }
    // every class has an optimizer in its chain: `AST_Node` has one
    let owner = optimize_owner(node.kind()).unwrap_or(Kind::Node);
    let opt = if OPTIMIZE_KINDS.contains(&owner) {
        optimize_class(owner, node, compressor)
    } else {
        index_b::optimize_class(owner, node, compressor)
    };
    set_flag(&opt, OPTIMIZED);
    opt
}

/// The optimizer function of `def_optimize(AST_<kind>, ...)` for a class of [`OPTIMIZE_KINDS`],
/// without the wrapper.
pub fn optimize_class(kind: Kind, node: &Node, compressor: &mut Compressor) -> Node {
    match kind {
        Kind::Directive => opt_directive(node, compressor),
        Kind::Debugger => {
            if compressor.option_bool("drop_debugger") {
                return mk(Kind::EmptyStatement, node, &[]);
            }
            node.clone()
        }
        Kind::LabeledStatement => opt_labeled_statement(node, compressor),
        Kind::Block => {
            ext::tighten_body(&list_of(node, Prop::body), compressor);
            node.clone()
        }
        Kind::BlockStatement => opt_block_statement(node, compressor),
        Kind::Lambda => opt_ast_lambda(node, compressor),
        Kind::SimpleStatement => opt_simple_statement(node, compressor),
        Kind::While => {
            if compressor.option_bool("loops") {
                let f = mk(Kind::For, node, &props_of(node, Kind::For));
                optimize(&f, compressor)
            } else {
                node.clone()
            }
        }
        Kind::Do => opt_do(node, compressor),
        Kind::For => opt_for(node, compressor),
        Kind::If => opt_if(node, compressor),
        Kind::Switch => opt_switch(node, compressor),
        Kind::Try => opt_try(node, compressor),
        Kind::Definitions => {
            if list_of(node, Prop::definitions).borrow().is_empty() {
                return mk(Kind::EmptyStatement, node, &[]);
            }
            node.clone()
        }
        Kind::VarDef => {
            let name = node.node(Prop::name);
            let value = node.node(Prop::value);
            if name.is_some_and(|n| n.is(Kind::SymbolLet))
                && let Some(v) = value
                && ext::is_undefined(&v, compressor)
            {
                node.set(Prop::value, Val::Null);
            }
            node.clone()
        }
        Kind::Call => opt_call(node, compressor),
        Kind::New => {
            let exp = node.node(Prop::expression);
            if compressor.option_bool("unsafe")
                && let Some(e) = exp
                && inference::is_undeclared_ref(&e)
                && matches!(
                    e.str(Prop::name).as_deref(),
                    Some("Object" | "RegExp" | "Function" | "Error" | "Array")
                )
            {
                let call = mk(Kind::Call, node, &props_of(node, Kind::Call));
                return transform_node(&call, compressor);
            }
            node.clone()
        }
        Kind::Sequence => opt_sequence(node, compressor),
        // Kind::Node, Kind::Import: `return self`
        _ => node.clone(),
    }
}

fn opt_directive(node: &Node, compressor: &mut Compressor) -> Node {
    if compressor.option_bool("directives") {
        let value = node.str(Prop::value);
        let known = matches!(value.as_deref(), Some("use asm" | "use strict"));
        let is_current = match &value {
            Some(v) => compressor
                .has_directive(v)
                .as_node()
                .is_some_and(|d| d.same(node)),
            None => false,
        };
        if !known || !is_current {
            return mk(Kind::EmptyStatement, node, &[]);
        }
    }
    node.clone()
}

fn opt_labeled_statement(node: &Node, compressor: &mut Compressor) -> Node {
    let body = node.node(Prop::body);
    if let Some(b) = &body
        && b.is(Kind::Break)
        && compressor.loopcontrol_target(b).is_some_and(|t| t.same(b))
    {
        return mk(Kind::EmptyStatement, node, &[]);
    }
    let no_refs = node
        .node(Prop::label)
        .map(|l| match l.get(Prop::references) {
            Val::List(r) => r.borrow().is_empty(),
            _ => false,
        })
        .unwrap_or(false);
    if no_refs {
        body.unwrap_or_else(|| node.clone())
    } else {
        node.clone()
    }
}

fn can_be_extracted_from_if_block(node: &Node) -> bool {
    !(node.is(Kind::Const) || node.is(Kind::Let) || node.is(Kind::Using) || node.is(Kind::Class))
}

fn opt_block_statement(node: &Node, compressor: &mut Compressor) -> Node {
    let body = list_of(node, Prop::body);
    ext::tighten_body(&body, compressor);
    match l_len(&body) {
        1 => {
            if let Some(first) = l_node(&body, 0) {
                let parent_is_if = compressor.parent(0).is_some_and(|p| p.is(Kind::If));
                if (!compressor.has_directive("use strict").truthy()
                    && parent_is_if
                    && can_be_extracted_from_if_block(&first))
                    || ext::can_be_evicted_from_block(&first)
                {
                    return first;
                }
            }
        }
        0 => return mk(Kind::EmptyStatement, node, &[]),
        _ => {}
    }
    node.clone()
}

/// `opt_AST_Lambda(self, compressor)`: the optimizer of `AST_Lambda` (and of `AST_Arrow`).
pub fn opt_ast_lambda(node: &Node, compressor: &mut Compressor) -> Node {
    let body = list_of(node, Prop::body);
    ext::tighten_body(&body, compressor);
    if compressor.option_bool("side_effects") && l_len(&body) == 1 {
        let first = l_node(&body, 0);
        let directive = compressor.has_directive("use strict");
        if let (Some(f), Some(d)) = (first, directive.as_node())
            && f.same(&d)
        {
            body.borrow_mut().clear();
        }
    }
    node.clone()
}

fn opt_simple_statement(node: &Node, compressor: &mut Compressor) -> Node {
    if compressor.option_bool("side_effects")
        && let Some(body) = node.node(Prop::body)
    {
        let dropped = ext::drop_side_effect_free(&body, compressor, Some(true));
        let Some(n) = dropped else {
            return mk(Kind::EmptyStatement, node, &[]);
        };
        if !n.same(&body) {
            return mk(Kind::SimpleStatement, node, &[(Prop::body, nv(&n))]);
        }
    }
    node.clone()
}

fn opt_do(node: &Node, compressor: &mut Compressor) -> Node {
    if !compressor.option_bool("loops") {
        return node.clone();
    }
    let (Some(condition), Some(body)) = (node.node(Prop::condition), node.node(Prop::body)) else {
        return node.clone();
    };
    let cond = ext::evaluate(&condition.tail_node(), compressor);
    if cond.as_node().is_none() {
        let block = |orig_of_block: &Node| {
            mk(
                Kind::BlockStatement,
                orig_of_block,
                &[(
                    Prop::body,
                    Val::nodes([
                        body.clone(),
                        mk(
                            Kind::SimpleStatement,
                            &condition,
                            &[(Prop::body, nv(&condition))],
                        ),
                    ]),
                )],
            )
        };
        if common::truthy(&cond) {
            let f = mk(Kind::For, node, &[(Prop::body, nv(&block(&body)))]);
            return optimize(&f, compressor);
        }
        if !ext::has_break_or_continue(node, compressor.parent(0).as_ref()) {
            return optimize(&block(&body), compressor);
        }
    }
    node.clone()
}

/// `is_break(node)` of `if_break_in_loop`: a `break` that targets `compressor.self()`.
fn is_break_of_self(node: Option<&Node>, compressor: &Compressor) -> bool {
    node.is_some_and(|n| {
        n.is(Kind::Break)
            && compressor
                .loopcontrol_target(n)
                .zip(compressor.self_node())
                .is_some_and(|(t, s)| t.same(&s))
    })
}

/// `drop_it(rest)` of `if_break_in_loop`; the JS assigns the enclosing `self`.
fn drop_it(self_: &mut Node, rest: Option<&Node>, compressor: &mut Compressor) {
    let rest = ext::as_statement_array(rest);
    match self_.node(Prop::body) {
        Some(b) if b.is(Kind::BlockStatement) => {
            let nb = crate::transform::ast_clone(&b, false);
            let mut items = rest;
            items.extend(l_nodes(&list_of(&nb, Prop::body)).into_iter().skip(1));
            nb.set(Prop::body, Val::nodes(items));
            let t = transform_node(&nb, compressor);
            self_.set(Prop::body, nv(&t));
        }
        Some(b) => {
            let nb = mk(Kind::BlockStatement, &b, &[(Prop::body, Val::nodes(rest))]);
            let t = transform_node(&nb, compressor);
            self_.set(Prop::body, nv(&t));
        }
        None => {}
    }
    *self_ = if_break_in_loop(self_, compressor);
}

/// `if_break_in_loop(self, compressor)`.
fn if_break_in_loop(node: &Node, compressor: &mut Compressor) -> Node {
    let mut self_ = node.clone();
    let body_is_block = self_
        .node(Prop::body)
        .is_some_and(|b| b.is(Kind::BlockStatement));
    let first = if body_is_block {
        self_
            .node(Prop::body)
            .and_then(|b| l_node(&list_of(&b, Prop::body), 0))
    } else {
        self_.node(Prop::body)
    };
    if compressor.option_bool("dead_code") && is_break_of_self(first.as_ref(), compressor) {
        let mut body: Vec<Node> = Vec::new();
        if let Some(init) = self_.node(Prop::init) {
            if init.is(Kind::Statement) {
                body.push(init);
            } else {
                body.push(mk(Kind::SimpleStatement, &init, &[(Prop::body, nv(&init))]));
            }
        }
        if let Some(cond) = self_.node(Prop::condition) {
            body.push(mk(Kind::SimpleStatement, &cond, &[(Prop::body, nv(&cond))]));
        }
        if let Some(b) = self_.node(Prop::body) {
            ext::extract_from_unreachable_code(compressor, &b, &mut body);
        }
        return mk(
            Kind::BlockStatement,
            &self_,
            &[(Prop::body, Val::nodes(body))],
        );
    }
    if let Some(first) = first
        && first.is(Kind::If)
    {
        let fbody = first.node(Prop::body);
        let falt = first.node(Prop::alternative);
        if is_break_of_self(fbody.as_ref(), compressor) {
            let fc = first.node(Prop::condition);
            let neg = fc.map(|c| ext::negate(&c, compressor, None));
            if let Some(cond) = self_.node(Prop::condition) {
                let bin = mk(
                    Kind::Binary,
                    &cond,
                    &[
                        (Prop::left, nv(&cond)),
                        (Prop::operator, Val::str("&&")),
                        (Prop::right, opt_nv(neg)),
                    ],
                );
                self_.set(Prop::condition, nv(&bin));
            } else {
                self_.set(Prop::condition, opt_nv(neg));
            }
            drop_it(&mut self_, falt.as_ref(), compressor);
        } else if is_break_of_self(falt.as_ref(), compressor) {
            let fcond = first.get(Prop::condition);
            if let Some(cond) = self_.node(Prop::condition) {
                let bin = mk(
                    Kind::Binary,
                    &cond,
                    &[
                        (Prop::left, nv(&cond)),
                        (Prop::operator, Val::str("&&")),
                        (Prop::right, fcond),
                    ],
                );
                self_.set(Prop::condition, nv(&bin));
            } else {
                self_.set(Prop::condition, fcond);
            }
            drop_it(&mut self_, fbody.as_ref(), compressor);
        }
    }
    self_
}

fn opt_for(node: &Node, compressor: &mut Compressor) -> Node {
    if !compressor.option_bool("loops") {
        return node.clone();
    }
    if compressor.option_bool("side_effects")
        && let Some(init) = node.node(Prop::init)
    {
        let r = ext::drop_side_effect_free(&init, compressor, None);
        node.set(Prop::init, opt_nv(r));
    }
    if let Some(condition) = node.node(Prop::condition) {
        let mut cond = ext::evaluate(&condition, compressor);
        if cond.as_node().is_none() {
            if common::truthy(&cond) {
                node.set(Prop::condition, Val::Null);
            } else if !compressor.option_bool("dead_code") {
                let orig = condition;
                let c = ext::make_node_from_constant(&cond, &orig);
                node.set(Prop::condition, nv(&c));
                let t = transform_node(&c, compressor);
                let best = ext::best_of_expression(&t, &orig);
                node.set(Prop::condition, nv(&best));
            }
        }
        if compressor.option_bool("dead_code") {
            if cond.as_node().is_some()
                && let Some(c) = node.node(Prop::condition)
            {
                cond = ext::evaluate(&c.tail_node(), compressor);
            }
            if !common::truthy(&cond) {
                let mut body: Vec<Node> = Vec::new();
                if let Some(b) = node.node(Prop::body) {
                    ext::extract_from_unreachable_code(compressor, &b, &mut body);
                }
                if let Some(init) = node.node(Prop::init) {
                    if init.is(Kind::Statement) {
                        body.push(init);
                    } else {
                        body.push(mk(Kind::SimpleStatement, &init, &[(Prop::body, nv(&init))]));
                    }
                }
                if let Some(c) = node.node(Prop::condition) {
                    body.push(mk(Kind::SimpleStatement, &c, &[(Prop::body, nv(&c))]));
                }
                let block = mk(
                    Kind::BlockStatement,
                    node,
                    &[(Prop::body, Val::nodes(body))],
                );
                return optimize(&block, compressor);
            }
        }
    }
    if_break_in_loop(node, compressor)
}

fn opt_if(node: &Node, compressor: &mut Compressor) -> Node {
    let mut self_ = node.clone();
    if is_empty_val(&self_.get(Prop::alternative)) {
        self_.set(Prop::alternative, Val::Null);
    }
    if !compressor.option_bool("conditionals") {
        return self_;
    }
    let Some(condition) = self_.node(Prop::condition) else {
        return self_;
    };
    // if condition can be statically determined, drop
    // one of the blocks.  note, statically determined implies
    // "has no side effects"; also it doesn't work for cases like
    // `x && true`, though it probably should.
    let mut cond = ext::evaluate(&condition, compressor);
    if !compressor.option_bool("dead_code") && cond.as_node().is_none() {
        let orig = condition.clone();
        let c = ext::make_node_from_constant(&cond, &orig);
        self_.set(Prop::condition, nv(&c));
        let t = transform_node(&c, compressor);
        let best = ext::best_of_expression(&t, &orig);
        self_.set(Prop::condition, nv(&best));
    }
    if compressor.option_bool("dead_code") {
        if cond.as_node().is_some()
            && let Some(c) = self_.node(Prop::condition)
        {
            cond = ext::evaluate(&c.tail_node(), compressor);
        }
        if !common::truthy(&cond) {
            let mut body: Vec<Node> = Vec::new();
            if let Some(b) = self_.node(Prop::body) {
                ext::extract_from_unreachable_code(compressor, &b, &mut body);
            }
            if let Some(c) = self_.node(Prop::condition) {
                body.push(mk(Kind::SimpleStatement, &c, &[(Prop::body, nv(&c))]));
            }
            if let Some(alt) = self_.node(Prop::alternative) {
                body.push(alt);
            }
            let block = mk(
                Kind::BlockStatement,
                &self_,
                &[(Prop::body, Val::nodes(body))],
            );
            return optimize(&block, compressor);
        } else if cond.as_node().is_none() {
            let mut body: Vec<Node> = Vec::new();
            if let Some(c) = self_.node(Prop::condition) {
                body.push(mk(Kind::SimpleStatement, &c, &[(Prop::body, nv(&c))]));
            }
            if let Some(b) = self_.node(Prop::body) {
                body.push(b);
            }
            if let Some(alt) = self_.node(Prop::alternative) {
                ext::extract_from_unreachable_code(compressor, &alt, &mut body);
            }
            let block = mk(
                Kind::BlockStatement,
                &self_,
                &[(Prop::body, Val::nodes(body))],
            );
            return optimize(&block, compressor);
        }
    }
    let self_condition = self_.node(Prop::condition).unwrap_or(condition);
    let negated = ext::negate(&self_condition, compressor, None);
    let self_condition_length = ext::size(&self_condition);
    let negated_length = ext::size(&negated);
    let mut negated_is_best = negated_length < self_condition_length;
    if self_.node(Prop::alternative).is_some() && negated_is_best {
        negated_is_best = false; // because we already do the switch here.
        // no need to swap values of self_condition_length and negated_length
        // here because they are only used in an equality comparison later on.
        self_.set(Prop::condition, nv(&negated));
        let tmp = self_.get(Prop::body);
        let alt = self_.get(Prop::alternative);
        self_.set(Prop::body, alt);
        self_.set(Prop::alternative, tmp);
    }
    let is_empty_alt = |s: &Node| is_empty_val(&s.get(Prop::alternative));
    if is_empty_val(&self_.get(Prop::body)) && is_empty_alt(&self_) {
        let c = self_.node(Prop::condition).unwrap_or_else(|| self_.clone());
        let ss = mk(
            Kind::SimpleStatement,
            &c,
            &[(Prop::body, nv(&crate::transform::ast_clone(&c, false)))],
        );
        return optimize(&ss, compressor);
    }
    let body = self_.node(Prop::body);
    let alt = self_.node(Prop::alternative);
    if let (Some(b), Some(a)) = (&body, &alt)
        && b.is(Kind::SimpleStatement)
        && a.is(Kind::SimpleStatement)
    {
        let cond = mk(
            Kind::Conditional,
            &self_,
            &[
                (Prop::condition, self_.get(Prop::condition)),
                (Prop::consequent, b.get(Prop::body)),
                (Prop::alternative, a.get(Prop::body)),
            ],
        );
        let ss = mk(Kind::SimpleStatement, &self_, &[(Prop::body, nv(&cond))]);
        return optimize(&ss, compressor);
    }
    if is_empty_alt(&self_)
        && let Some(b) = &body
        && b.is(Kind::SimpleStatement)
    {
        if self_condition_length == negated_length
            && !negated_is_best
            && self_.node(Prop::condition).is_some_and(|c| {
                c.is(Kind::Binary) && c.str(Prop::operator).as_deref() == Some("||")
            })
        {
            // although the code length of self.condition and negated are the same,
            // negated does not require additional surrounding parentheses.
            // see https://github.com/mishoo/UglifyJS2/issues/979
            negated_is_best = true;
        }
        if negated_is_best {
            let bin = mk(
                Kind::Binary,
                &self_,
                &[
                    (Prop::operator, Val::str("||")),
                    (Prop::left, nv(&negated)),
                    (Prop::right, b.get(Prop::body)),
                ],
            );
            let ss = mk(Kind::SimpleStatement, &self_, &[(Prop::body, nv(&bin))]);
            return optimize(&ss, compressor);
        }
        let bin = mk(
            Kind::Binary,
            &self_,
            &[
                (Prop::operator, Val::str("&&")),
                (Prop::left, self_.get(Prop::condition)),
                (Prop::right, b.get(Prop::body)),
            ],
        );
        let ss = mk(Kind::SimpleStatement, &self_, &[(Prop::body, nv(&bin))]);
        return optimize(&ss, compressor);
    }
    if let (Some(b), Some(a)) = (&body, &alt)
        && b.is(Kind::EmptyStatement)
        && a.is(Kind::SimpleStatement)
    {
        let bin = mk(
            Kind::Binary,
            &self_,
            &[
                (Prop::operator, Val::str("||")),
                (Prop::left, self_.get(Prop::condition)),
                (Prop::right, a.get(Prop::body)),
            ],
        );
        let ss = mk(Kind::SimpleStatement, &self_, &[(Prop::body, nv(&bin))]);
        return optimize(&ss, compressor);
    }
    if let (Some(b), Some(a)) = (&body, &alt)
        && b.is(Kind::Exit)
        && a.is(Kind::Exit)
        && b.kind() == a.kind()
    {
        let consequent = match b.node(Prop::value) {
            Some(v) => v,
            None => common::make_void_0(b),
        };
        let alternative = match a.node(Prop::value) {
            Some(v) => v,
            None => common::make_void_0(a),
        };
        let cond = mk(
            Kind::Conditional,
            &self_,
            &[
                (Prop::condition, self_.get(Prop::condition)),
                (Prop::consequent, nv(&consequent)),
                (Prop::alternative, nv(&alternative)),
            ],
        );
        let t = transform_node(&cond, compressor);
        let exit = mk(b.kind(), &self_, &[(Prop::value, nv(&t))]);
        return optimize(&exit, compressor);
    }
    if let Some(b) = &body
        && b.is(Kind::If)
        && b.node(Prop::alternative).is_none()
        && self_.node(Prop::alternative).is_none()
    {
        let sc = self_.node(Prop::condition).unwrap_or_else(|| self_.clone());
        let bin = mk(
            Kind::Binary,
            &sc,
            &[
                (Prop::operator, Val::str("&&")),
                (Prop::left, nv(&sc)),
                (Prop::right, b.get(Prop::condition)),
            ],
        );
        self_ = mk(
            Kind::If,
            &self_,
            &[
                (Prop::condition, nv(&bin)),
                (Prop::body, b.get(Prop::body)),
                (Prop::alternative, Val::Null),
            ],
        );
    }
    if ext::aborts(self_.node(Prop::body).as_ref()).is_some()
        && let Some(alt) = self_.node(Prop::alternative)
    {
        self_.set(Prop::alternative, Val::Null);
        let block = mk(
            Kind::BlockStatement,
            &self_,
            &[(Prop::body, Val::nodes([self_.clone(), alt]))],
        );
        return optimize(&block, compressor);
    }
    if ext::aborts(self_.node(Prop::alternative).as_ref()).is_some() {
        let body = self_.get(Prop::body);
        let alt = self_.get(Prop::alternative);
        self_.set(Prop::body, alt);
        let cond = if negated_is_best {
            negated.clone()
        } else {
            let c = self_.node(Prop::condition).unwrap_or_else(|| self_.clone());
            ext::negate(&c, compressor, None)
        };
        self_.set(Prop::condition, nv(&cond));
        self_.set(Prop::alternative, Val::Null);
        let items: Vec<Node> = std::iter::once(self_.clone())
            .chain(body.as_node())
            .collect();
        let block = mk(
            Kind::BlockStatement,
            &self_,
            &[(Prop::body, Val::nodes(items))],
        );
        return optimize(&block, compressor);
    }
    self_
}

// ---------------------------------------------------------------------------------------------
// AST_Switch

fn is_break_in_switch<V: Visitor + ?Sized>(node: Option<&Node>, switch: &Node, stack: &V) -> bool {
    node.is_some_and(|n| {
        n.is(Kind::Break) && stack.loopcontrol_target(n).is_some_and(|t| t.same(switch))
    })
}

fn statement(body: &Node) -> Node {
    mk(Kind::SimpleStatement, body, &[(Prop::body, nv(body))])
}

fn has_nested_break(root: &Node, switch: &Node) -> bool {
    let switch = switch.clone();
    let mut tw = TreeWalker::new(false, move |tw: &mut TreeWalker<'_, bool>, node, _d| {
        if tw.user {
            return Ret::Skip;
        }
        if node.is(Kind::Lambda) {
            return Ret::Skip;
        }
        if node.is(Kind::SimpleStatement) {
            return Ret::Skip;
        }
        if !is_break_in_switch(Some(node), &switch, &*tw) {
            return Ret::Continue;
        }
        if let Some(parent) = tw.parent(0)
            && parent.is(Kind::SwitchBranch)
        {
            let b = list_of(&parent, Prop::body);
            if last_of(&b).is_some_and(|l| l.same(node)) {
                return Ret::Continue;
            }
        }
        tw.user = true;
        Ret::Continue
    });
    root.walk(&mut tw);
    tw.user
}

fn is_inert_body(branch: &Node, compressor: &mut Compressor) -> bool {
    if ext::aborts(Some(branch)).is_some() {
        return false;
    }
    let block = mk(
        Kind::BlockStatement,
        branch,
        &[(Prop::body, branch.get(Prop::body))],
    );
    !ext::has_side_effects(&block, compressor)
}

fn branches_equivalent(branch: &Node, prev: &Node, insert_break: bool) -> bool {
    let mut bbody = l_nodes(&list_of(branch, Prop::body));
    let pbody = l_nodes(&list_of(prev, Prop::body));
    if insert_break {
        bbody.push(make_node(Kind::Break, None, &[]));
    }
    if bbody.len() != pbody.len() {
        return false;
    }
    let bblock = mk(
        Kind::BlockStatement,
        branch,
        &[(Prop::body, Val::nodes(bbody))],
    );
    let pblock = mk(
        Kind::BlockStatement,
        prev,
        &[(Prop::body, Val::nodes(pbody))],
    );
    ext::equivalent_to(&bblock, &pblock)
}

fn eliminate_branch(
    compressor: &mut Compressor,
    decl: &mut Vec<Node>,
    branch: &Node,
    prev: Option<&Node>,
) {
    if let Some(prev) = prev
        && ext::aborts(Some(prev)).is_none()
    {
        let joined = concat(&list_of(prev, Prop::body), &list_of(branch, Prop::body));
        prev.set(Prop::body, Val::List(joined));
    } else {
        ext::extract_from_unreachable_code(compressor, branch, decl);
    }
}

fn opt_switch(self_: &Node, compressor: &mut Compressor) -> Node {
    if !compressor.option_bool("switches") {
        return self_.clone();
    }
    let Some(expression) = self_.node(Prop::expression) else {
        return self_.clone();
    };
    let mut value = ext::evaluate(&expression, compressor);
    if value.as_node().is_none() {
        let orig = expression;
        let c = ext::make_node_from_constant(&value, &orig);
        self_.set(Prop::expression, nv(&c));
        let t = transform_node(&c, compressor);
        let best = ext::best_of_expression(&t, &orig);
        self_.set(Prop::expression, nv(&best));
    }
    if !compressor.option_bool("dead_code") {
        return self_.clone();
    }
    if value.as_node().is_some()
        && let Some(e) = self_.node(Prop::expression)
    {
        value = ext::evaluate(&e.tail_node(), compressor);
    }
    let mut decl: Vec<Node> = Vec::new();
    let body: List = new_list(Vec::new());
    let mut default_branch: Option<Node> = None;
    let mut exact_match: Option<Node> = None;
    // - compress self.body into `body`
    // - find and deduplicate default branch
    // - find the exact match (`case 1234` inside `switch(1234)`)
    let old_body = l_nodes(&list_of(self_, Prop::body));
    let len = old_body.len();
    let mut i = 0;
    while i < len && exact_match.is_none() {
        let branch = old_body[i].clone();
        i += 1;
        if branch.is(Kind::Default) {
            if default_branch.is_none() {
                default_branch = Some(branch.clone());
            } else {
                let prev = last_of(&body);
                eliminate_branch(compressor, &mut decl, &branch, prev.as_ref());
            }
        } else if value.as_node().is_none() {
            let bexp = branch.node(Prop::expression);
            let mut exp = match &bexp {
                Some(e) => ext::evaluate(e, compressor),
                None => Val::Undef,
            };
            if exp.as_node().is_none() && !strict_eq(&exp, &value) {
                let prev = last_of(&body);
                eliminate_branch(compressor, &mut decl, &branch, prev.as_ref());
                continue;
            }
            if let (Some(en), Some(be)) = (exp.as_node(), &bexp)
                && !ext::has_side_effects(&en, compressor)
            {
                exp = ext::evaluate(&be.tail_node(), compressor);
            }
            if strict_eq(&exp, &value) {
                exact_match = Some(branch.clone());
                if let Some(db) = default_branch.take() {
                    let default_index = l_index_of(&body, &db);
                    js_splice(&body, default_index, 1, Vec::new());
                    let prev = if default_index >= 1 {
                        l_node(&body, (default_index - 1) as usize)
                    } else {
                        None
                    };
                    eliminate_branch(compressor, &mut decl, &db, prev.as_ref());
                }
            }
        }
        l_push(&body, branch);
    }
    // i < len if we found an exact_match. eliminate the rest
    while i < len {
        let b = old_body[i].clone();
        i += 1;
        let prev = last_of(&body);
        eliminate_branch(compressor, &mut decl, &b, prev.as_ref());
    }
    self_.set(Prop::body, Val::List(body.clone()));

    let mut default_or_exact: Option<Node> = default_branch.or(exact_match);

    let is_doe = |n: &Node, doe: &Option<Node>| doe.as_ref().is_some_and(|d| d.same(n));

    // group equivalent branches so they will be located next to each other,
    // that way the next micro-optimization will merge them.
    // ** bail micro-optimization if not a simple switch case with breaks
    let all_simple = {
        let nodes = l_nodes(&body);
        let n = nodes.len();
        nodes.iter().enumerate().all(|(idx, branch)| {
            (is_doe(branch, &default_or_exact)
                || branch
                    .node(Prop::expression)
                    .is_some_and(|e| e.is(Kind::Constant)))
                && (l_len(&list_of(branch, Prop::body)) == 0
                    || ext::aborts(Some(branch)).is_some()
                    || n - 1 == idx)
        })
    };
    if all_simple {
        let mut i: usize = 0;
        while i < l_len(&body) {
            let branch = l_node(&body, i).unwrap_or_else(|| self_.clone());
            let mut j = i + 1;
            while j < l_len(&body) {
                let next = l_node(&body, j).unwrap_or_else(|| self_.clone());
                if l_len(&list_of(&next, Prop::body)) == 0 {
                    j += 1;
                    continue;
                }
                let last_branch = j == l_len(&body) - 1;
                let equivalent_branch = branches_equivalent(&next, &branch, false);
                if equivalent_branch || (last_branch && branches_equivalent(&next, &branch, true)) {
                    if !equivalent_branch && last_branch {
                        l_push(
                            &list_of(&next, Prop::body),
                            make_node(Kind::Break, None, &[]),
                        );
                    }

                    // let's find previous siblings with inert fallthrough...
                    let mut x = j as isize - 1;
                    let mut fallthrough_depth: usize = 0;
                    while x > i as isize {
                        let b = l_node(&body, x as usize);
                        x -= 1;
                        if b.is_some_and(|b| is_inert_body(&b, compressor)) {
                            fallthrough_depth += 1;
                        } else {
                            break;
                        }
                    }

                    let plucked = js_splice(
                        &body,
                        (j - fallthrough_depth) as isize,
                        1 + fallthrough_depth as isize,
                        Vec::new(),
                    );
                    let plucked_len = plucked.len();
                    js_splice(&body, i as isize + 1, 0, plucked);
                    i += plucked_len;
                }
                j += 1;
            }
            i += 1;
        }
    }

    // merge equivalent branches in a row
    {
        let mut i: usize = 0;
        while i < l_len(&body) {
            let Some(mut branch) = l_node(&body, i) else {
                break;
            };
            if l_len(&list_of(&branch, Prop::body)) == 0 {
                i += 1;
                continue;
            }
            if ext::aborts(Some(&branch)).is_none() {
                i += 1;
                continue;
            }
            let mut j = i + 1;
            while j < l_len(&body) {
                let Some(next) = l_node(&body, j) else { break };
                if l_len(&list_of(&next, Prop::body)) == 0 {
                    i += 1;
                    j += 1;
                    continue;
                }
                if branches_equivalent(&next, &branch, false)
                    || (j == l_len(&body) - 1 && branches_equivalent(&next, &branch, true))
                {
                    branch.set(Prop::body, Val::list(Vec::new()));
                    branch = next;
                    i += 1;
                    j += 1;
                    continue;
                }
                break;
            }
            i += 1;
        }
    }

    // Prune any empty branches at the end of the switch statement.
    {
        let mut i: isize = l_len(&body) as isize - 1;
        while i >= 0 {
            let bi = l_node(&body, i as usize);
            if let Some(bi) = &bi {
                let bbody = list_of(bi, Prop::body);
                while is_break_in_switch(last_of(&bbody).as_ref(), self_, &*compressor) {
                    bbody.borrow_mut().pop();
                }
            }
            let inert = bi.is_some_and(|b| is_inert_body(&b, compressor));
            if !inert {
                break;
            }
            i -= 1;
        }
        // i now points to the index of a branch that contains a body. By incrementing, it's
        // pointing to the first branch that's empty.
        i += 1;
        let prune = match &default_or_exact {
            None => true,
            Some(d) => l_index_of(&body, d) >= i,
        };
        if prune {
            // The default behavior is to do nothing. We can take advantage of that to
            // remove all case expressions that are side-effect free that also do
            // nothing, since they'll default to doing nothing. But we can't remove any
            // case expressions before one that would side-effect, since they may cause
            // the side-effect to be skipped.
            let mut j = l_len(&body) as isize - 1;
            while j >= i {
                let Some(branch) = l_node(&body, j as usize) else {
                    break;
                };
                if is_doe(&branch, &default_or_exact) {
                    default_or_exact = None;
                    let popped = body.borrow_mut().pop().and_then(|v| v.as_node());
                    if let Some(p) = popped {
                        eliminate_branch(compressor, &mut decl, &p, None);
                    }
                } else if !branch
                    .node(Prop::expression)
                    .is_some_and(|e| ext::has_side_effects(&e, compressor))
                {
                    if branch.node(Prop::expression).is_none() {
                        // a second `default:` stays in `body`, and has no `expression`
                        compressor.defer_error(crate::scope::JsError::TypeError(
                            "Cannot read properties of undefined (reading 'has_side_effects')"
                                .into(),
                        ));
                    }
                    let popped = body.borrow_mut().pop().and_then(|v| v.as_node());
                    if let Some(p) = popped {
                        eliminate_branch(compressor, &mut decl, &p, None);
                    }
                } else {
                    break;
                }
                j -= 1;
            }
        }
    }

    // Prune side-effect free branches that fall into default.
    'default1: {
        let Some(doe) = default_or_exact.clone() else {
            break 'default1;
        };
        let default_index = l_index_of(&body, &doe);
        let mut default_body_index = default_index;
        while default_body_index < l_len(&body) as isize - 1 {
            let inert = l_node(&body, default_body_index.max(0) as usize)
                .is_some_and(|b| is_inert_body(&b, compressor));
            if !inert {
                break;
            }
            default_body_index += 1;
        }
        if default_body_index < l_len(&body) as isize - 1 {
            break 'default1;
        }

        let mut side_effect_index = l_len(&body) as isize - 1;
        while side_effect_index >= 0 {
            let branch = l_node(&body, side_effect_index as usize);
            if branch.as_ref().is_some_and(|b| b.same(&doe)) {
                side_effect_index -= 1;
                continue;
            }
            if branch
                .and_then(|b| b.node(Prop::expression))
                .is_some_and(|e| ext::has_side_effects(&e, compressor))
            {
                break;
            }
            side_effect_index -= 1;
        }
        // If the default behavior comes after any side-effect case expressions,
        // then we can fold all side-effect free cases into the default branch.
        // If the side-effect case is after the default, then any side-effect
        // free cases could prevent the side-effect from occurring.
        if default_body_index > side_effect_index {
            let mut prev_body_index = default_index - 1;
            while prev_body_index >= 0 {
                let inert = l_node(&body, prev_body_index as usize)
                    .is_some_and(|b| is_inert_body(&b, compressor));
                if !inert {
                    break;
                }
                prev_body_index -= 1;
            }
            let before = side_effect_index.max(prev_body_index) + 1;
            let mut after = default_index;
            if side_effect_index > default_index {
                // If the default falls into the same body as a side-effect
                // case, then we need preserve that case and only prune the
                // cases after it.
                after = side_effect_index;
                if let (Some(se), Some(db)) = (
                    l_node(&body, side_effect_index as usize),
                    l_node(&body, default_body_index.max(0) as usize),
                ) {
                    se.set(Prop::body, db.get(Prop::body));
                }
            } else if let Some(db) = l_node(&body, default_body_index.max(0) as usize) {
                // The default will be the last branch.
                doe.set(Prop::body, db.get(Prop::body));
            }

            // Prune everything after the default (or last side-effect case)
            // until the next case with a body.
            js_splice(&body, after + 1, default_body_index - after, Vec::new());
            // Prune everything before the default that falls into it.
            js_splice(&body, before, default_index - before, Vec::new());
        }
    }

    // See if we can remove the switch entirely if all cases (the default) fall into the same case body.
    'default2: {
        let Some(doe) = default_or_exact.clone() else {
            break 'default2;
        };
        let mut i: isize = -1;
        for (idx, b) in l_nodes(&body).iter().enumerate() {
            if !is_inert_body(b, compressor) {
                i = idx as isize;
                break;
            }
        }
        let mut case_body: Option<Node> = None;
        // `i` is equal to one of the following:
        // - `-1`, there is no body in the switch statement.
        // - `body.length - 1`, all cases fall into the same body.
        // - anything else, there are multiple bodies in the switch.
        if i == l_len(&body) as isize - 1 {
            // All cases fall into the case body.
            let Some(branch) = l_node(&body, i.max(0) as usize) else {
                break 'default2;
            };
            if has_nested_break(self_, self_) {
                break 'default2;
            }

            // This is the last case body, and we've already pruned any breaks, so it's
            // safe to hoist.
            case_body = Some(mk(
                Kind::BlockStatement,
                &branch,
                &[(Prop::body, branch.get(Prop::body))],
            ));
            branch.set(Prop::body, Val::list(Vec::new()));
        } else if i != -1 {
            // If there are multiple bodies, then we cannot optimize anything.
            break 'default2;
        }

        let mut side_effect = false;
        for b in l_nodes(&body) {
            if !b.same(&doe)
                && b.node(Prop::expression)
                    .is_some_and(|e| ext::has_side_effects(&e, compressor))
            {
                side_effect = true;
                break;
            }
        }
        // If no cases cause a side-effect, we can eliminate the switch entirely.
        if !side_effect {
            let mut items: Vec<Node> = decl.clone();
            if let Some(e) = self_.node(Prop::expression) {
                items.push(statement(&e));
            }
            if let Some(e) = doe.node(Prop::expression) {
                items.push(statement(&e));
            }
            if let Some(cb) = &case_body {
                items.push(cb.clone());
            }
            let block = mk(
                Kind::BlockStatement,
                self_,
                &[(Prop::body, Val::nodes(items))],
            );
            return optimize(&block, compressor);
        }

        // If we're this far, either there was no body or all cases fell into the same body.
        // If there was no body, then we don't need a default branch (because the default is
        // do nothing). If there was a body, we'll extract it to after the switch, so the
        // switch's new default is to do nothing and we can still prune it.
        let default_index = l_index_of(&body, &doe);
        js_splice(&body, default_index, 1, Vec::new());
        default_or_exact = None;

        if let Some(cb) = case_body {
            // Recurse into switch statement one more time so that we can append the case body
            // outside of the switch. This recursion will only happen once since we've pruned
            // the default case.
            let mut items: Vec<Node> = decl.clone();
            items.push(self_.clone());
            items.push(cb);
            let block = mk(
                Kind::BlockStatement,
                self_,
                &[(Prop::body, Val::nodes(items))],
            );
            return optimize(&block, compressor);
        }
        // If we fall here, there is a default branch somewhere, there are no case bodies,
        // and there's a side-effect somewhere. Just let the below paths take care of it.
    }

    // Reintegrate `decl` (var statements)
    if l_len(&body) > 0
        && let Some(b0) = l_node(&body, 0)
    {
        let mut items: Vec<Val> = decl.iter().cloned().map(Val::Node).collect();
        items.extend(list_of(&b0, Prop::body).borrow().iter().cloned());
        b0.set(Prop::body, Val::list(items));
    }
    if l_len(&body) == 0 {
        let mut items: Vec<Node> = decl.clone();
        if let Some(e) = self_.node(Prop::expression) {
            items.push(statement(&e));
        }
        let block = mk(
            Kind::BlockStatement,
            self_,
            &[(Prop::body, Val::nodes(items))],
        );
        return optimize(&block, compressor);
    }

    if l_len(&body) == 1 && !has_nested_break(self_, self_) {
        // This is the last case body, and we've already pruned any breaks, so it's
        // safe to hoist.
        let Some(branch) = l_node(&body, 0) else {
            return self_.clone();
        };
        let cond = mk(
            Kind::Binary,
            self_,
            &[
                (Prop::operator, Val::str("===")),
                (Prop::left, self_.get(Prop::expression)),
                (Prop::right, branch.get(Prop::expression)),
            ],
        );
        let block = mk(
            Kind::BlockStatement,
            &branch,
            &[(Prop::body, branch.get(Prop::body))],
        );
        let iff = mk(
            Kind::If,
            self_,
            &[
                (Prop::condition, nv(&cond)),
                (Prop::body, nv(&block)),
                (Prop::alternative, Val::Null),
            ],
        );
        return optimize(&iff, compressor);
    }
    if l_len(&body) == 2
        && let Some(doe) = default_or_exact.clone()
        && !has_nested_break(self_, self_)
    {
        let (Some(b0), Some(b1)) = (l_node(&body, 0), l_node(&body, 1)) else {
            return self_.clone();
        };
        let branch = if b0.same(&doe) {
            b1.clone()
        } else {
            b0.clone()
        };
        let exact_exp = doe.node(Prop::expression).map(|e| statement(&e));
        if ext::aborts(Some(&b0)).is_some() {
            // Only the first branch body could have a break (at the last statement)
            let first_body = list_of(&b0, Prop::body);
            if is_break_in_switch(last_of(&first_body).as_ref(), self_, &*compressor) {
                first_body.borrow_mut().pop();
            }
            let mut alt_items: Vec<Node> = exact_exp.into_iter().collect();
            alt_items.extend(l_nodes(&list_of(&doe, Prop::body)));
            let cond = mk(
                Kind::Binary,
                self_,
                &[
                    (Prop::operator, Val::str("===")),
                    (Prop::left, self_.get(Prop::expression)),
                    (Prop::right, branch.get(Prop::expression)),
                ],
            );
            let body_block = mk(
                Kind::BlockStatement,
                &branch,
                &[(Prop::body, branch.get(Prop::body))],
            );
            let alt_block = mk(
                Kind::BlockStatement,
                &doe,
                &[(Prop::body, Val::nodes(alt_items))],
            );
            let iff = mk(
                Kind::If,
                self_,
                &[
                    (Prop::condition, nv(&cond)),
                    (Prop::body, nv(&body_block)),
                    (Prop::alternative, nv(&alt_block)),
                ],
            );
            return optimize(&iff, compressor);
        }
        let mut operator = "===";
        let mut consequent = mk(
            Kind::BlockStatement,
            &branch,
            &[(Prop::body, branch.get(Prop::body))],
        );
        let mut always_items: Vec<Node> = exact_exp.into_iter().collect();
        always_items.extend(l_nodes(&list_of(&doe, Prop::body)));
        let mut always = mk(
            Kind::BlockStatement,
            &doe,
            &[(Prop::body, Val::nodes(always_items))],
        );
        if b0.same(&doe) {
            operator = "!==";
            std::mem::swap(&mut always, &mut consequent);
        }
        let cond = mk(
            Kind::Binary,
            self_,
            &[
                (Prop::operator, Val::str(operator)),
                (Prop::left, self_.get(Prop::expression)),
                (Prop::right, branch.get(Prop::expression)),
            ],
        );
        let iff = mk(
            Kind::If,
            self_,
            &[
                (Prop::condition, nv(&cond)),
                (Prop::body, nv(&consequent)),
                (Prop::alternative, Val::Null),
            ],
        );
        let block = mk(
            Kind::BlockStatement,
            self_,
            &[(Prop::body, Val::nodes([iff, always]))],
        );
        return optimize(&block, compressor);
    }
    self_.clone()
}

fn opt_try(node: &Node, compressor: &mut Compressor) -> Node {
    if node.node(Prop::bcatch).is_some()
        && let Some(f) = node.node(Prop::bfinally)
        && l_nodes(&list_of(&f, Prop::body))
            .iter()
            .all(|n| ext::is_empty(Some(n)))
    {
        node.set(Prop::bfinally, Val::Null);
    }

    if compressor.option_bool("dead_code")
        && let Some(tb) = node.node(Prop::body)
        && l_nodes(&list_of(&tb, Prop::body))
            .iter()
            .all(|n| ext::is_empty(Some(n)))
    {
        let mut body: Vec<Node> = Vec::new();
        if let Some(c) = node.node(Prop::bcatch) {
            ext::extract_from_unreachable_code(compressor, &c, &mut body);
        }
        if let Some(f) = node.node(Prop::bfinally) {
            body.extend(l_nodes(&list_of(&f, Prop::body)));
        }
        let block = mk(
            Kind::BlockStatement,
            node,
            &[(Prop::body, Val::nodes(body))],
        );
        return optimize(&block, compressor);
    }
    node.clone()
}

/// `AST_Definitions.to_assignments(compressor)`: the declarations as a sequence of assignments
/// (`None` when there is none).
pub fn to_assignments(node: &Node, compressor: &Compressor) -> Option<Node> {
    let reduce_vars = compressor.option_bool("reduce_vars");
    let mut assignments: Vec<Node> = Vec::new();

    for def in node.nodes(Prop::definitions) {
        let Some(dname) = def.node(Prop::name) else {
            continue;
        };
        if let Some(value) = def.node(Prop::value) {
            let name = mk(Kind::SymbolRef, &dname, &props_of(&dname, Kind::SymbolRef));
            assignments.push(mk(
                Kind::Assign,
                &def,
                &[
                    (Prop::operator, Val::str("=")),
                    (Prop::logical, Val::Bool(false)),
                    (Prop::left, nv(&name)),
                    (Prop::right, nv(&value)),
                ],
            ));
            if reduce_vars && let Some(d) = name.definition() {
                d.borrow_mut().fixed = Fixed::False;
            }
        }
        if let Some(thedef) = dname.definition() {
            let mut t = thedef.borrow_mut();
            t.eliminated += 1;
            t.replaced -= 1;
        }
    }

    if assignments.is_empty() {
        return None;
    }
    Some(ext::make_sequence(node, assignments))
}

// ---------------------------------------------------------------------------------------------
// AST_Call

fn opt_call(self_: &Node, compressor: &mut Compressor) -> Node {
    let Some(exp) = self_.node(Prop::expression) else {
        return self_.clone();
    };
    let mut fn_: Option<Node> = Some(exp.clone());
    let args = list_of(self_, Prop::args);
    ext::inline_array_like_spread(&args);
    let simple_args = l_nodes(&args).iter().all(|a| !a.is(Kind::Expansion));

    if compressor.option_bool("reduce_vars") && exp.is(Kind::SymbolRef) {
        fn_ = fixed_value(&exp);
    }

    let is_func = fn_.as_ref().is_some_and(|f| f.is(Kind::Lambda));

    if is_func && fn_.as_ref().is_some_and(|f| f.pinned()) {
        return self_.clone();
    }

    if compressor.option_bool("unused")
        && simple_args
        && is_func
        && let Some(f) = &fn_
        && !f.get(Prop::uses_arguments).truthy()
    {
        let argnames = list_of(f, Prop::argnames);
        let mut pos: usize = 0;
        let mut last: usize = 0;
        let len = l_len(&args);
        let mut i = 0;
        while i < len {
            let an = l_node(&argnames, i);
            if an.as_ref().is_some_and(|a| a.is(Kind::Expansion)) {
                let unused = an
                    .and_then(|a| a.node(Prop::expression))
                    .is_some_and(|e| has_flag(&e, UNUSED));
                if unused {
                    while i < len {
                        let a = l_node(&args, i);
                        i += 1;
                        let node = a.and_then(|a| ext::drop_side_effect_free(&a, compressor, None));
                        if let Some(node) = node {
                            args.borrow_mut()[pos] = Val::Node(node);
                            pos += 1;
                        }
                    }
                } else {
                    while i < len {
                        let a = args.borrow()[i].clone();
                        i += 1;
                        args.borrow_mut()[pos] = a;
                        pos += 1;
                    }
                }
                last = pos;
                break;
            }
            let trim = i >= l_len(&argnames);
            if trim || an.as_ref().is_some_and(|a| has_flag(a, UNUSED)) {
                let a = l_node(&args, i);
                let node = a
                    .as_ref()
                    .and_then(|a| ext::drop_side_effect_free(a, compressor, None));
                if let Some(node) = node {
                    args.borrow_mut()[pos] = Val::Node(node);
                    pos += 1;
                } else if !trim {
                    let orig = a.unwrap_or_else(|| self_.clone());
                    args.borrow_mut()[pos] =
                        Val::Node(mk(Kind::Number, &orig, &[(Prop::value, Val::Num(0.0))]));
                    pos += 1;
                    i += 1;
                    continue;
                }
            } else {
                let a = args.borrow()[i].clone();
                args.borrow_mut()[pos] = a;
                pos += 1;
            }
            last = pos;
            i += 1;
        }
        args.borrow_mut().truncate(last);
    }

    if exp.is(Kind::Dot)
        && let Some(e) = exp.node(Prop::expression)
        && e.is(Kind::SymbolRef)
        && e.str(Prop::name).as_deref() == Some("console")
        && e.definition().is_some_and(|d| d.borrow().undeclared)
        && exp.str(Prop::property).as_deref() == Some("assert")
        && let Some(condition) = l_node(&args, 0)
    {
        let value = ext::evaluate(&condition, compressor);
        if matches!(value, Val::Num(n) if n == 1.0) || matches!(value, Val::Bool(true)) {
            let v = common::make_void_0(self_);
            return optimize(&v, compressor);
        }
    }

    if compressor.option_bool("unsafe")
        && !contains_optional(&exp)
        && let Some(r) = opt_call_unsafe(self_, &exp, &args, compressor)
    {
        return r;
    }

    if compressor.option_bool("unsafe_Function")
        && inference::is_undeclared_ref(&exp)
        && exp.str(Prop::name).as_deref() == Some("Function")
    {
        // new Function() => function(){}
        if l_len(&args) == 0 {
            let f = ext::make_empty_function(self_);
            return optimize(&f, compressor);
        }
        let arg_nodes = l_nodes(&args);
        if arg_nodes.len() == l_len(&args)
            && arg_nodes.iter().all(|x| x.is(Kind::String))
            && let Some(r) = opt_call_unsafe_function(self_, &args, compressor)
        {
            return r;
        }
    }

    ext::inline_into_call(self_, compressor)
}

/// The `unsafe` block of `def_optimize(AST_Call)`: `Some(node)` is a `return`, `None` falls through.
fn opt_call_unsafe(
    self_: &Node,
    exp: &Node,
    args: &List,
    compressor: &mut Compressor,
) -> Option<Node> {
    let nargs = l_len(args);
    if exp.is(Kind::Dot)
        && matches!(exp.get(Prop::start), Val::Token(ref t) if t.value.as_str() == Some("Array"))
        && exp.str(Prop::property).as_deref() == Some("from")
        && nargs == 1
        && let Some(argument) = l_node(args, 0)
        && argument.is(Kind::Array)
    {
        let a = mk(
            Kind::Array,
            &argument,
            &[(Prop::elements, argument.get(Prop::elements))],
        );
        return Some(optimize(&a, compressor));
    }
    if inference::is_undeclared_ref(exp) {
        let name = exp.str(Prop::name).unwrap_or_else(|| Rc::from(""));
        match &*name {
            "Array" => {
                if nargs != 1 {
                    let a = mk(
                        Kind::Array,
                        self_,
                        &[(Prop::elements, Val::List(args.clone()))],
                    );
                    return Some(optimize(&a, compressor));
                } else if let Some(a0) = l_node(args, 0)
                    && a0.is(Kind::Number)
                    && a0.get(Prop::value).as_num().is_some_and(|v| v <= 11.0)
                {
                    let value = a0.get(Prop::value).as_num().unwrap_or(0.0);
                    let mut elements: Vec<Node> = Vec::new();
                    let mut k = 0.0;
                    while k < value {
                        elements.push(Node::new(Kind::Hole, &[]));
                        k += 1.0;
                    }
                    return Some(Node::new(
                        Kind::Array,
                        &[(Prop::elements, Val::nodes(elements))],
                    ));
                }
            }
            "Object" => {
                if nargs == 0 {
                    return Some(mk(
                        Kind::Object,
                        self_,
                        &[(Prop::properties, Val::list(Vec::new()))],
                    ));
                }
            }
            "String" => {
                if nargs == 0 {
                    return Some(mk(Kind::String, self_, &[(Prop::value, Val::str(""))]));
                }
                if nargs <= 1 {
                    let bin = mk(
                        Kind::Binary,
                        self_,
                        &[
                            (Prop::left, opt_nv(l_node(args, 0))),
                            (Prop::operator, Val::str("+")),
                            (
                                Prop::right,
                                nv(&mk(Kind::String, self_, &[(Prop::value, Val::str(""))])),
                            ),
                        ],
                    );
                    return Some(optimize(&bin, compressor));
                }
            }
            "Number" => {
                if nargs == 0 {
                    return Some(mk(Kind::Number, self_, &[(Prop::value, Val::Num(0.0))]));
                }
                if nargs == 1 && compressor.option_bool("unsafe_math") {
                    let u = mk(
                        Kind::UnaryPrefix,
                        self_,
                        &[
                            (Prop::expression, opt_nv(l_node(args, 0))),
                            (Prop::operator, Val::str("+")),
                        ],
                    );
                    return Some(optimize(&u, compressor));
                }
            }
            "Symbol" => {
                if nargs == 1
                    && l_node(args, 0).is_some_and(|a| a.is(Kind::String))
                    && compressor.option_bool("unsafe_symbols")
                {
                    args.borrow_mut().clear();
                }
            }
            "Boolean" => {
                if nargs == 0 {
                    return Some(mk(Kind::False, self_, &[]));
                }
                if nargs == 1 {
                    let inner = mk(
                        Kind::UnaryPrefix,
                        self_,
                        &[
                            (Prop::expression, opt_nv(l_node(args, 0))),
                            (Prop::operator, Val::str("!")),
                        ],
                    );
                    let outer = mk(
                        Kind::UnaryPrefix,
                        self_,
                        &[
                            (Prop::expression, nv(&inner)),
                            (Prop::operator, Val::str("!")),
                        ],
                    );
                    return Some(optimize(&outer, compressor));
                }
            }
            "RegExp" => {
                let mut params: Vec<Val> = Vec::new();
                let mut all = (1..=2).contains(&nargs);
                if all {
                    for a in l_nodes(args) {
                        let value = ext::evaluate(&a, compressor);
                        let is_const = !matches!(&value, Val::Node(n) if n.same(&a));
                        params.push(value);
                        if !is_const {
                            all = false;
                            break;
                        }
                    }
                }
                if all
                    && params
                        .first()
                        .is_some_and(|p| common::regexp_is_safe(&to_js_string(p)))
                {
                    let source = regexp_source(&to_js_string(&params[0]));
                    let flags: Rc<str> = match params.get(1) {
                        None | Some(Val::Undef) => Rc::from(""),
                        Some(other) => Rc::from(to_js_string(other).as_str()),
                    };
                    let rx = mk(
                        Kind::RegExp,
                        self_,
                        &[(
                            Prop::value,
                            Val::Regex(Rc::new((Rc::from(source.as_str()), flags))),
                        )],
                    );
                    let evaluated = ext::eval(&rx, compressor);
                    if !matches!(&evaluated, Val::Node(n) if n.same(&rx)) {
                        return Some(rx);
                    }
                }
            }
            _ => {}
        }
    } else if exp.is(Kind::Dot) {
        let property = exp.str(Prop::property).unwrap_or_else(|| Rc::from(""));
        let exp_expr = exp.node(Prop::expression);
        match &*property {
            "toString" => {
                if nargs == 0
                    && let Some(ee) = &exp_expr
                    && !ext::may_throw_on_access(ee, compressor)
                {
                    let bin = mk(
                        Kind::Binary,
                        self_,
                        &[
                            (
                                Prop::left,
                                nv(&mk(Kind::String, self_, &[(Prop::value, Val::str(""))])),
                            ),
                            (Prop::operator, Val::str("+")),
                            (Prop::right, nv(ee)),
                        ],
                    );
                    return Some(optimize(&bin, compressor));
                }
            }
            "join" => {
                if let Some(ee) = &exp_expr
                    && ee.is(Kind::Array)
                    && let Some(r) = opt_call_join(self_, exp, ee, args, compressor)
                {
                    return Some(r);
                }
            }
            "charAt" => {
                if let Some(ee) = &exp_expr
                    && ext::is_string(ee, compressor)
                {
                    let arg = l_node(args, 0);
                    let index = match &arg {
                        Some(a) => ext::evaluate(a, compressor),
                        None => Val::Num(0.0),
                    };
                    let unchanged = matches!((&index, &arg), (Val::Node(i), Some(a)) if i.same(a));
                    if !unchanged {
                        let orig = arg.clone().unwrap_or_else(|| exp.clone());
                        let constant = ext::make_node_from_constant(
                            &Val::Num(f64::from(to_int32(&index))),
                            &orig,
                        );
                        let sub = mk(
                            Kind::Sub,
                            exp,
                            &[(Prop::expression, nv(ee)), (Prop::property, nv(&constant))],
                        );
                        return Some(optimize(&sub, compressor));
                    }
                }
            }
            "apply" => {
                if nargs == 2
                    && let Some(a1) = l_node(args, 1)
                    && a1.is(Kind::Array)
                {
                    let mut new_args: Vec<Val> = a1
                        .get(Prop::elements)
                        .as_list()
                        .map_or_else(Vec::new, |l| l.borrow().clone());
                    new_args.insert(0, args.borrow()[0].clone());
                    let dot = mk(
                        Kind::Dot,
                        exp,
                        &[
                            (Prop::expression, opt_nv(exp_expr)),
                            (Prop::optional, Val::Bool(false)),
                            (Prop::property, Val::str("call")),
                        ],
                    );
                    let call = mk(
                        Kind::Call,
                        self_,
                        &[
                            (Prop::expression, nv(&dot)),
                            (Prop::args, Val::list(new_args)),
                        ],
                    );
                    return Some(optimize(&call, compressor));
                }
            }
            "call" => {
                let mut func = exp_expr.clone();
                if let Some(f) = &func
                    && f.is(Kind::SymbolRef)
                {
                    func = fixed_value(f);
                }
                if func
                    .as_ref()
                    .is_some_and(|f| f.is(Kind::Lambda) && !inference::contains_this(f))
                {
                    let node = if nargs > 0 {
                        let rest: Vec<Val> = args.borrow().iter().skip(1).cloned().collect();
                        let call = mk(
                            Kind::Call,
                            self_,
                            &[
                                (Prop::expression, opt_nv(exp_expr)),
                                (Prop::args, Val::list(rest)),
                            ],
                        );
                        let first = l_node(args, 0).unwrap_or_else(|| self_.clone());
                        // `make_sequence(this, ...)`: `this` is `undefined` there, so the sequence has no
                        // `start` / `end` (printing a `return` of it throws in Terser too)
                        common::make_sequence_from(None, vec![first, call])
                    } else {
                        mk(
                            Kind::Call,
                            self_,
                            &[
                                (Prop::expression, opt_nv(exp_expr)),
                                (Prop::args, Val::list(Vec::new())),
                            ],
                        )
                    };
                    return Some(optimize(&node, compressor));
                }
            }
            _ => {}
        }
    }
    None
}

/// `regexp_source_fix(new RegExp(source).source)`: V8's `source` of a pattern (an empty pattern is
/// `(?:)`, a `/` outside a character class is escaped), then Terser's fix for line terminators.
fn regexp_source(source: &str) -> String {
    if source.is_empty() {
        return "(?:)".to_string();
    }
    let mut out = String::new();
    let mut in_class = false;
    let mut chars = source.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                out.push(c);
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            }
            '[' => {
                in_class = true;
                out.push(c);
            }
            ']' => {
                in_class = false;
                out.push(c);
            }
            '/' if !in_class => out.push_str("\\/"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            _ => out.push(c),
        }
    }
    crate::utils::regexp_source_fix(&out)
}

/// `case "join":` of the `unsafe` block. `Some` is a `return`; `None` is `break EXIT` or falling
/// out of the case.
fn opt_call_join(
    self_: &Node,
    exp: &Node,
    array: &Node,
    args: &List,
    compressor: &mut Compressor,
) -> Option<Node> {
    let mut separator = Val::Undef;
    if l_len(args) > 0
        && let Some(a0) = l_node(args, 0)
    {
        separator = ext::evaluate(&a0, compressor);
        if matches!(&separator, Val::Node(n) if n.same(&a0)) {
            return None; // not a constant
        }
    }
    let sep_str: String = match &separator {
        Val::Undef => ",".to_string(),
        other => to_js_string(other),
    };
    let join = |consts: &[Val]| -> String {
        consts
            .iter()
            .map(|v| {
                if v.is_nullish() {
                    String::new()
                } else {
                    to_js_string(v)
                }
            })
            .collect::<Vec<_>>()
            .join(&sep_str)
    };
    let empty_string = || mk(Kind::String, self_, &[(Prop::value, Val::str(""))]);
    let mut elements: Vec<Node> = Vec::new();
    let mut consts: Vec<Val> = Vec::new();
    for el in l_nodes(&list_of(array, Prop::elements)) {
        if el.is(Kind::Expansion) {
            return None;
        }
        let value = ext::evaluate(&el, compressor);
        if !matches!(&value, Val::Node(n) if n.same(&el)) {
            consts.push(value);
        } else {
            if !consts.is_empty() {
                elements.push(mk(
                    Kind::String,
                    self_,
                    &[(Prop::value, Val::from(join(&consts)))],
                ));
                consts.clear();
            }
            elements.push(el);
        }
    }
    if !consts.is_empty() {
        elements.push(mk(
            Kind::String,
            self_,
            &[(Prop::value, Val::from(join(&consts)))],
        ));
    }
    if elements.is_empty() {
        return Some(empty_string());
    }
    if elements.len() == 1 {
        if ext::is_string(&elements[0], compressor) {
            return Some(elements[0].clone());
        }
        return Some(mk(
            Kind::Binary,
            &elements[0],
            &[
                (Prop::operator, Val::str("+")),
                (Prop::left, nv(&empty_string())),
                (Prop::right, nv(&elements[0])),
            ],
        ));
    }
    if loose_eq_empty_string(&separator) {
        let first = if ext::is_string(&elements[0], compressor)
            || ext::is_string(&elements[1], compressor)
        {
            elements.remove(0)
        } else {
            empty_string()
        };
        let mut acc = first;
        for el in &elements {
            acc = mk(
                Kind::Binary,
                el,
                &[
                    (Prop::operator, Val::str("+")),
                    (Prop::left, nv(&acc)),
                    (Prop::right, nv(el)),
                ],
            );
        }
        return Some(optimize(&acc, compressor));
    }
    // need this awkward cloning to not affect original element
    // best_of will decide which one to get through.
    let node = crate::transform::ast_clone(self_, false);
    let nexp = crate::transform::ast_clone(exp, false);
    node.set(Prop::expression, nv(&nexp));
    let narr = crate::transform::ast_clone(array, false);
    nexp.set(Prop::expression, nv(&narr));
    narr.set(Prop::elements, Val::nodes(elements));
    Some(ext::best_of(compressor, self_, &node))
}

/// The `unsafe_Function` block of `def_optimize(AST_Call)`, for a call whose arguments are all
/// strings. `Some` is the `return self`; `None` is the swallowed parse error (`JS_Parse_Error`).
fn opt_call_unsafe_function(
    self_: &Node,
    args: &List,
    compressor: &mut Compressor,
) -> Option<Node> {
    let arg_nodes = l_nodes(args);
    let str_value = |n: &Node| {
        n.str(Prop::value)
            .map(|s| s.to_string())
            .unwrap_or_default()
    };
    let (init, last) = arg_nodes.split_at(arg_nodes.len() - 1);
    let code = format!(
        "n(function({}){{{}}})",
        init.iter().map(str_value).collect::<Vec<_>>().join(","),
        last.first().map(str_value).unwrap_or_default()
    );
    let ast = match utils::parse_toplevel(&code) {
        Ok(a) => a,
        // Otherwise, it crashes at runtime. Or maybe it's nonstandard syntax.
        Err(JsError::Parse { .. }) => return None,
        // Terser rethrows any other error; an optimizer has no way to, so the call is left alone.
        Err(_) => return None,
    };
    let mangle = compressor.mangle_options();
    let scope_options = ScopeOptions {
        ie8: mangle.ie8,
        safari10: false,
        module: mangle.module,
    };
    ast.figure_out_scope(&scope_options, None, None).ok()?;
    let mut comp = Compressor::new(
        &compressor.options,
        CompressorInit {
            false_by_default: false,
            mangle_options: compressor.mangle_options_raw.clone(),
        },
    )
    .ok()?;
    let ast = transform_node(&ast, &mut comp);
    ast.figure_out_scope(&scope_options, None, None).ok()?;
    let mangle_opts = compressor.mangle_options_raw.clone().unwrap_or_default();
    utils::compute_char_frequency(&ast, &mangle_opts);
    utils::mangle_names(&ast, &mangle_opts);
    let mut fun: Option<Node> = None;
    walk(&ast, |node, _| {
        if ext::is_func_expr(node) {
            fun = Some(node.clone());
            return Ret::Abort;
        }
        Ret::Continue
    });
    let fun = fun?;
    let code = utils::block_codegen_to_string(&fun);
    let argnames = fun
        .nodes(Prop::argnames)
        .iter()
        .map(utils::print_to_string)
        .collect::<Vec<_>>()
        .join(",");
    let body = {
        let s = code.strip_prefix('{').unwrap_or(&code);
        s.strip_suffix('}').unwrap_or(s).to_string()
    };
    let last_arg = arg_nodes.last().cloned().unwrap_or_else(|| self_.clone());
    self_.set(
        Prop::args,
        Val::nodes([
            mk(Kind::String, self_, &[(Prop::value, Val::from(argnames))]),
            mk(Kind::String, &last_arg, &[(Prop::value, Val::from(body))]),
        ]),
    );
    Some(self_.clone())
}

/// `AST_Node.contains_optional()`: does this node contain an optional property access or call?
pub fn contains_optional(node: &Node) -> bool {
    if node.is(Kind::PropAccess) || node.is(Kind::Call) || node.is(Kind::Chain) {
        if node.get(Prop::optional).truthy() {
            true
        } else {
            node.node(Prop::expression)
                .is_some_and(|e| contains_optional(&e))
        }
    } else {
        false
    }
}

// ---------------------------------------------------------------------------------------------
// AST_Sequence, AST_Unary.lift_sequences

fn opt_sequence(node: &Node, compressor: &mut Compressor) -> Node {
    let mut self_ = node.clone();
    if !compressor.option_bool("side_effects") {
        return self_;
    }
    let mut expressions: Vec<Node> = Vec::new();
    // filter_for_side_effects
    {
        let mut first = crate::utils::first_in_statement(&compressor.ws);
        let exprs = self_.nodes(Prop::expressions);
        let last = exprs.len().wrapping_sub(1);
        for (index, expr) in exprs.into_iter().enumerate() {
            let mut expr = Some(expr);
            if index < last {
                expr = expr.and_then(|e| ext::drop_side_effect_free(&e, compressor, Some(first)));
            }
            if let Some(expr) = expr {
                ext::merge_sequence(&mut expressions, &expr);
                first = false;
            }
        }
    }
    let mut end = expressions.len() as isize - 1;
    // trim_right_for_undefined
    {
        while end > 0 && ext::is_undefined(&expressions[end as usize], compressor) {
            end -= 1;
        }
        if end < expressions.len() as isize - 1 {
            let e = end.max(0) as usize;
            expressions[e] = mk(
                Kind::UnaryPrefix,
                &self_,
                &[
                    (Prop::operator, Val::str("void")),
                    (Prop::expression, nv(&expressions[e])),
                ],
            );
            expressions.truncate(e + 1);
        }
    }
    if end == 0 {
        if let Some(first) = expressions.first() {
            let current = compressor.self_node().unwrap_or_else(|| self_.clone());
            self_ =
                ext::maintain_this_binding(compressor.parent(0).as_ref(), &current, first.clone());
            if !self_.is(Kind::Sequence) {
                self_ = optimize(&self_, compressor);
            }
        }
        return self_;
    }
    self_.set(Prop::expressions, Val::nodes(expressions));
    self_
}

/// `AST_Unary.lift_sequences(compressor)`.
pub fn lift_sequences(node: &Node, compressor: &mut Compressor) -> Node {
    if compressor.option_bool("sequences")
        && let Some(expr) = node.node(Prop::expression)
        && expr.is(Kind::Sequence)
    {
        let mut x = expr.nodes(Prop::expressions);
        let e = crate::transform::ast_clone(node, false);
        if let Some(last) = x.pop() {
            e.set(Prop::expression, nv(&last));
        }
        x.push(e);
        let seq = ext::make_sequence(node, x);
        return optimize(&seq, compressor);
    }
    node.clone()
}

// ---------------------------------------------------------------------------------------------
// the other DEFMETHODs of index.js

/// `AST_Toplevel.drop_console(options)`.
pub fn drop_console(toplevel: &Node, options: &Val) -> Node {
    let list = options.as_list();
    let mut tt = TreeTransformer::with_before((), move |tw, node, _in_list| {
        if node.kind() != Kind::Call {
            return None;
        }
        let exp = node.node(Prop::expression)?;
        if !exp.is(Kind::PropAccess) {
            return None;
        }
        let mut name = exp.node(Prop::expression)?;
        let mut property = exp.get(Prop::property);
        let mut depth = 2;
        while let Some(inner) = name.node(Prop::expression) {
            property = name.get(Prop::property);
            name = inner;
            depth += 1;
        }
        if let Some(l) = &list {
            let found = l.borrow().iter().any(|v| strict_eq(v, &property));
            if !found {
                return None;
            }
        }
        if inference::is_undeclared_ref(&name) && name.str(Prop::name).as_deref() == Some("console")
        {
            let exp_property = exp.str(Prop::property);
            if depth == 3
                && !matches!(exp_property.as_deref(), Some("call") | Some("apply"))
                && inference::is_used_in_expression(tw)
            {
                // a (used) call to Function.prototype methods (eg: console.log.bind(console))
                // but not .call and .apply which would also return undefined.
                let f = ext::make_empty_function(node);
                exp.set(Prop::expression, Val::Node(f.clone()));
                set_flag(&f, SQUEEZED);
                node.set(Prop::args, Val::list(Vec::new()));
                None
            } else {
                Some(Out::Node(common::make_void_0(node)))
            }
        } else {
            None
        }
    });
    toplevel
        .transform(&mut tt)
        .node()
        .unwrap_or_else(|| toplevel.clone())
}

/// `AST_Node.equivalent_to(node)`.
pub fn equivalent_to(node: &Node, other: &Node) -> bool {
    ext::equivalent_to(node, other)
}

/// `AST_Scope.process_expression(insert, compressor)`.
pub fn process_expression(scope: &Node, insert: bool, compressor: Option<&mut Compressor>) {
    let self_ = scope.clone();
    let compressor = RefCell::new(compressor);
    let mut tt = TreeTransformer::with_before((), move |tw, node, _in_list| {
        if insert && node.is(Kind::SimpleStatement) {
            return Some(Out::Node(mk(
                Kind::Return,
                node,
                &[(Prop::value, node.get(Prop::body))],
            )));
        }
        if !insert && node.is(Kind::Return) {
            let mut guard = compressor.borrow_mut();
            if let Some(c) = guard.as_deref_mut() {
                let value = node
                    .node(Prop::value)
                    .and_then(|v| ext::drop_side_effect_free(&v, c, Some(true)));
                return Some(Out::Node(match value {
                    Some(v) => mk(Kind::SimpleStatement, node, &[(Prop::body, nv(&v))]),
                    None => mk(Kind::EmptyStatement, node, &[]),
                }));
            }
            let body = match node.node(Prop::value) {
                Some(v) => v,
                None => common::make_void_0(node),
            };
            return Some(Out::Node(mk(
                Kind::SimpleStatement,
                node,
                &[(Prop::body, nv(&body))],
            )));
        }
        if node.is(Kind::Class) || (node.is(Kind::Lambda) && !node.same(&self_)) {
            return Some(Out::Node(node.clone()));
        }
        if node.is(Kind::Block) {
            let body = list_of(node, Prop::body);
            if let Some(index) = l_len(&body).checked_sub(1)
                && let Some(last) = l_node(&body, index)
            {
                let t = last.transform(tw).node().unwrap_or(last);
                body.borrow_mut()[index] = Val::Node(t);
            }
        } else if node.is(Kind::If) {
            if let Some(b) = node.node(Prop::body) {
                let t = b.transform(tw).node().unwrap_or(b);
                node.set(Prop::body, nv(&t));
            }
            if let Some(alt) = node.node(Prop::alternative) {
                let t = alt.transform(tw).node().unwrap_or(alt);
                node.set(Prop::alternative, nv(&t));
            }
        } else if node.is(Kind::With)
            && let Some(b) = node.node(Prop::body)
        {
            let t = b.transform(tw).node().unwrap_or(b);
            node.set(Prop::body, nv(&t));
        }
        Some(Out::Node(node.clone()))
    });
    scope.transform(&mut tt);
}

/// `AST_Toplevel.reset_opt_flags(compressor)`.
pub fn reset_opt_flags(toplevel: &Node, compressor: &mut Compressor) {
    let reduce_vars_opt = compressor.option_bool("reduce_vars");
    let has_top_retain = compressor.top_retain.is_some();
    let compressor: &Compressor = compressor;
    let this = toplevel.clone();
    let mut preparation = TreeWalker::new(
        reduce_vars::ReduceVarsState::default(),
        move |tw: &mut TreeWalker<'_, reduce_vars::ReduceVarsState>,
              node: &Node,
              descend: Descend<'_>| {
            clear_flag(node, CLEAR_BETWEEN_PASSES);
            if reduce_vars_opt {
                if has_top_retain
                    && node.is(Kind::Defun) // Only functions are retained
                    && tw.parent(0).is_some_and(|p| p.same(&this))
                {
                    set_flag(node, TOP);
                }
                return reduce_vars::reduce_vars(node, tw, descend, compressor);
            }
            Ret::Continue
        },
    );
    toplevel.walk(&mut preparation);
}

/// `AST_Symbol.fixed_value()`: `thedef.fixed` (calling it when it is a function); `None` is any
/// falsy value.
pub fn fixed_value(symbol: &Node) -> Option<Node> {
    let def = symbol.definition()?;
    let fixed = def.borrow().fixed.clone();
    match fixed {
        Fixed::Node(n) => Some(n),
        Fixed::Func(f) => f(),
        _ => None,
    }
}

/// `AST_SymbolRef.is_immutable()`.
pub fn is_immutable(node: &Node) -> bool {
    node.definition().is_some_and(|d| {
        let d = d.borrow();
        d.orig.len() == 1 && d.orig[0].is(Kind::SymbolLambda)
    })
}

/// `AST_SymbolRef.is_declared(compressor)`.
pub fn is_declared(node: &Node, compressor: &Compressor) -> bool {
    let undeclared = node.definition().is_some_and(|d| d.borrow().undeclared);
    !undeclared
        || ((compressor.option_bool("unsafe") || compressor.option_bool("builtins_pure"))
            && node
                .str(Prop::name)
                .is_some_and(|n| compressor.pure_access_globals(&n)))
}

// ---------------------------------------------------------------------------------------------
// AST_Scope.hoist_declarations, AST_Scope.hoist_properties

struct HoistState {
    dirs: Vec<Node>,
    hoisted: Vec<Node>,
    vars: OMap<Node>,
    vars_found: usize,
}

/// `AST_Scope.hoist_declarations(compressor)`.
pub fn hoist_declarations(scope: &Node, compressor: &mut Compressor) -> Node {
    let mut self_ = scope.clone();
    if compressor.has_directive("use asm").truthy() {
        return self_;
    }

    let hoist_funs = compressor.option_bool("hoist_funs");
    let mut hoist_vars = compressor.option_bool("hoist_vars");

    if hoist_funs || hoist_vars {
        // let's count var_decl first, we seem to waste a lot of
        // space if we hoist `var` when there's only one.
        let mut var_decl = 0;
        {
            let root = self_.clone();
            walk(&self_, |node, _| {
                if node.is(Kind::Scope) && !node.same(&root) {
                    return Ret::Skip;
                }
                if node.is(Kind::Var) {
                    var_decl += 1;
                    return Ret::Skip;
                }
                Ret::Continue
            });
        }
        hoist_vars = hoist_vars && var_decl > 1;
        let comp: &Compressor = compressor;
        let root = self_.clone();
        let mut tt = TreeTransformer::with_before(
            HoistState {
                dirs: Vec::new(),
                hoisted: Vec::new(),
                vars: OMap::new(),
                vars_found: 0,
            },
            move |tw: &mut TreeTransformer<'_, HoistState>, node: &Node, _in_list: bool| {
                if node.same(&root) {
                    return None;
                }
                if node.is(Kind::Directive) {
                    tw.user.dirs.push(node.clone());
                    return Some(Out::Node(mk(Kind::EmptyStatement, node, &[])));
                }
                let parent = tw.parent(0);
                if hoist_funs
                    && node.is(Kind::Defun)
                    && !parent.as_ref().is_some_and(|p| p.is(Kind::Export))
                    && parent.as_ref().is_some_and(|p| p.same(&root))
                {
                    tw.user.hoisted.push(node.clone());
                    return Some(Out::Node(mk(Kind::EmptyStatement, node, &[])));
                }
                if hoist_vars
                    && node.is(Kind::Var)
                    && !node.nodes(Prop::definitions).iter().any(|d| {
                        d.node(Prop::name)
                            .is_some_and(|n| n.is(Kind::Destructuring))
                    })
                {
                    for def in node.nodes(Prop::definitions) {
                        let name = def
                            .node(Prop::name)
                            .and_then(|n| n.str(Prop::name))
                            .unwrap_or_else(|| Rc::from("undefined"));
                        tw.user.vars.set(name, def.clone());
                        tw.user.vars_found += 1;
                    }
                    let seq = to_assignments(node, comp);
                    if let Some(p) = &parent
                        && p.is(Kind::ForIn)
                        && p.node(Prop::init).is_some_and(|i| i.same(node))
                    {
                        let Some(seq) = seq else {
                            let def = node
                                .nodes(Prop::definitions)
                                .first()
                                .and_then(|d| d.node(Prop::name));
                            return def.map(|def| {
                                Out::Node(mk(
                                    Kind::SymbolRef,
                                    &def,
                                    &props_of(&def, Kind::SymbolRef),
                                ))
                            });
                        };
                        return Some(Out::Node(seq));
                    }
                    if let Some(p) = &parent
                        && p.is(Kind::For)
                        && p.node(Prop::init).is_some_and(|i| i.same(node))
                    {
                        return Some(match seq {
                            Some(s) => Out::Node(s),
                            None => Out::Skip,
                        });
                    }
                    let Some(seq) = seq else {
                        return Some(Out::Node(mk(Kind::EmptyStatement, node, &[])));
                    };
                    return Some(Out::Node(mk(
                        Kind::SimpleStatement,
                        node,
                        &[(Prop::body, nv(&seq))],
                    )));
                }
                if node.is(Kind::Scope) {
                    return Some(Out::Node(node.clone())); // to avoid descending in nested scopes
                }
                None
            },
        );
        self_ = self_
            .transform(&mut tt)
            .node()
            .unwrap_or_else(|| self_.clone());
        let HoistState {
            dirs,
            mut hoisted,
            mut vars,
            vars_found,
        } = tt.user;
        if vars_found > 0 {
            // collect only vars which don't show up in self's arguments list
            let mut defs: Vec<Node> = Vec::new();
            let is_lambda = self_.is(Kind::Lambda);
            let args_as_names = if is_lambda {
                crate::walk::args_as_names(&self_)
            } else {
                Vec::new()
            };
            let names: Vec<Rc<str>> = vars.keys().cloned().collect();
            for name in names {
                let Some(def) = vars.get(&name).cloned() else {
                    continue;
                };
                let def_name = def.node(Prop::name).and_then(|n| n.str(Prop::name));
                if is_lambda && args_as_names.iter().any(|x| x.str(Prop::name) == def_name) {
                    vars.delete(&name);
                } else {
                    let def = crate::transform::ast_clone(&def, false);
                    def.set(Prop::value, Val::Null);
                    defs.push(def.clone());
                    vars.set(name, def);
                }
            }
            if !defs.is_empty() {
                // try to merge in assignments
                let body = list_of(&self_, Prop::body);
                let i = 0;
                while i < l_len(&body) {
                    let Some(stat) = l_node(&body, i) else { break };
                    if stat.is(Kind::SimpleStatement)
                        && let Some(expr) = stat.node(Prop::body)
                    {
                        let lookup = |assign: &Node| -> Option<Node> {
                            if assign.is(Kind::Assign)
                                && assign.str(Prop::operator).as_deref() == Some("=")
                                && let Some(sym) = assign.node(Prop::left)
                                && sym.is(Kind::Symbol)
                                && let Some(n) = sym.str(Prop::name)
                            {
                                return vars.get(&n).cloned();
                            }
                            None
                        };
                        if let Some(def) = lookup(&expr) {
                            if def.get(Prop::value).truthy() {
                                break;
                            }
                            def.set(Prop::value, expr.get(Prop::right));
                            defs.retain(|d| !d.same(&def));
                            defs.push(def);
                            js_splice(&body, i as isize, 1, Vec::new());
                            continue;
                        }
                        if expr.is(Kind::Sequence)
                            && let Some(assign) = expr.nodes(Prop::expressions).first().cloned()
                            && let Some(def) = lookup(&assign)
                        {
                            if def.get(Prop::value).truthy() {
                                break;
                            }
                            def.set(Prop::value, assign.get(Prop::right));
                            defs.retain(|d| !d.same(&def));
                            defs.push(def);
                            let rest: Vec<Node> =
                                expr.nodes(Prop::expressions).into_iter().skip(1).collect();
                            let seq = ext::make_sequence(&expr, rest);
                            stat.set(Prop::body, nv(&seq));
                            continue;
                        }
                    }
                    if stat.is(Kind::EmptyStatement) {
                        js_splice(&body, i as isize, 1, Vec::new());
                        continue;
                    }
                    if stat.is(Kind::BlockStatement) {
                        let inner: Vec<Val> = list_of(&stat, Prop::body).borrow().clone();
                        js_splice(&body, i as isize, 1, inner);
                        continue;
                    }
                    break;
                }
                let var = mk(Kind::Var, &self_, &[(Prop::definitions, Val::nodes(defs))]);
                hoisted.push(var);
            }
        }
        let mut new_body: Vec<Val> = dirs.into_iter().map(Val::Node).collect();
        new_body.extend(hoisted.into_iter().map(Val::Node));
        new_body.extend(list_of(&self_, Prop::body).borrow().iter().cloned());
        self_.set(Prop::body, Val::list(new_body));
    }
    self_
}

struct PropsState {
    defs_by_id: HashMap<u64, OMap<Def>>,
}

/// `AST_Scope.hoist_properties(compressor)`.
pub fn hoist_properties(scope: &Node, compressor: &mut Compressor) -> Node {
    if !compressor.option_bool("hoist_props") || compressor.has_directive("use asm").truthy() {
        return scope.clone();
    }
    let comp: &Compressor = compressor;
    let self_ = scope.clone();
    let is_toplevel = self_.is(Kind::Toplevel);
    let mut hoister = TreeTransformer::with_before(
        PropsState {
            defs_by_id: HashMap::default(),
        },
        move |tw: &mut TreeTransformer<'_, PropsState>, node: &Node, _in_list: bool| {
            if node.is(Kind::VarDef) {
                let sym = node.node(Prop::name)?;
                let def = sym.definition()?;
                let value = fixed_value(&sym)?;
                let ok = sym.node(Prop::scope).is_some_and(|s| s.same(&self_))
                    && !sym.is(Kind::SymbolUsing)
                    && def.borrow().escaped != 1
                    && def.borrow().assignments == 0
                    && !def.borrow().direct_access
                    && !def.borrow().single_use.truthy()
                    && !comp.exposed(&def)
                    && !(is_toplevel && comp.top_retain_def(&def))
                    && node.node(Prop::value).is_some_and(|v| v.same(&value))
                    && value.is(Kind::Object)
                    && !value
                        .nodes(Prop::properties)
                        .iter()
                        .any(|prop| prop.is(Kind::Expansion) || crate::walk::computed_key(prop));
                if !ok {
                    return None;
                }
                descend(node, tw);
                let mut defs: OMap<Def> = OMap::new();
                let mut assignments: Vec<Node> = Vec::new();
                for prop in value.nodes(Prop::properties) {
                    let key = prop.get(Prop::key);
                    let pvalue = prop.get(Prop::value);
                    let scope = tw.find_scope()?;
                    let mut conflict: Vec<Node> = vec![scope.clone()];
                    for r in &def.borrow().references {
                        if let Some(s) = r.node(Prop::scope)
                            && !conflict.iter().any(|c| c.same(&s))
                        {
                            conflict.push(s);
                        }
                    }
                    let sym_name = sym.str(Prop::name).unwrap_or_else(|| Rc::from(""));
                    let symbol = self_
                        .create_symbol(
                            sym.kind(),
                            CreateSymbol {
                                source: Some(sym.clone()),
                                tentative_name: Some(format!("{sym_name}_{}", to_js_string(&key))),
                                scope,
                                conflict_scopes: Some(conflict),
                                init: Val::Undef,
                            },
                        )
                        .ok()?;
                    if let Some(d) = symbol.definition() {
                        defs.set(to_js_string(&key), d);
                    }
                    assignments.push(mk(
                        Kind::VarDef,
                        node,
                        &[(Prop::name, nv(&symbol)), (Prop::value, pvalue)],
                    ));
                }
                let id = def.borrow().id;
                tw.user.defs_by_id.insert(id, defs);
                return Some(Out::Splice(assignments));
            } else if node.is(Kind::PropAccess)
                && let Some(e) = node.node(Prop::expression)
                && e.is(Kind::SymbolRef)
            {
                let id = e.definition()?.borrow().id;
                let defs = tw.user.defs_by_id.get(&id)?;
                let key = match node.get(Prop::property) {
                    Val::Node(n) => ext::get_simple_key(&n),
                    other => other,
                };
                let def = defs.get(&to_js_string(&key))?.clone();
                let name = def.borrow().name.clone();
                let sym = mk(
                    Kind::SymbolRef,
                    node,
                    &[
                        (Prop::name, Val::Str(name)),
                        (Prop::scope, e.get(Prop::scope)),
                        (Prop::thedef, crate::scope::def_val(&def)),
                    ],
                );
                sym.reference();
                return Some(Out::Node(sym));
            }
            None
        },
    );
    scope
        .transform(&mut hoister)
        .node()
        .unwrap_or_else(|| scope.clone())
}

// ---------------------------------------------------------------------------------------------
// Calls into the other slices of the compressor. Signatures here are what this file assumes; if a
// slice names or shapes one differently, change it here only.

mod ext {
    use super::{Compressor, List, Node, Val, inference};
    use crate::compress::{
        common, drop_side_effect_free, equivalent_to, evaluate, index_b, inline, tighten_body,
    };

    pub fn evaluate(n: &Node, c: &mut Compressor) -> Val {
        evaluate::evaluate(n, c)
    }
    /// `node._eval(compressor)`.
    pub fn eval(n: &Node, c: &mut Compressor) -> Val {
        evaluate::eval(n, c)
    }
    pub fn drop_side_effect_free(
        n: &Node,
        c: &mut Compressor,
        first_in_statement: Option<bool>,
    ) -> Option<Node> {
        drop_side_effect_free::drop_side_effect_free(n, c, first_in_statement.unwrap_or(false))
    }
    pub fn negate(n: &Node, c: &mut Compressor, first_in_statement: Option<bool>) -> Node {
        inference::negate(n, c, first_in_statement)
    }
    /// `node.size()` without a compressor.
    pub fn size(n: &Node) -> f64 {
        crate::size::size(n, None, None).unwrap_or(0.0)
    }
    pub fn has_side_effects(n: &Node, c: &mut Compressor) -> bool {
        inference::has_side_effects(n, c)
    }
    pub fn may_throw_on_access(n: &Node, c: &mut Compressor) -> bool {
        inference::may_throw_on_access(n, c)
    }
    pub fn is_string(n: &Node, c: &mut Compressor) -> bool {
        inference::is_string(n, c)
    }
    pub fn is_undefined(n: &Node, c: &mut Compressor) -> bool {
        inference::is_undefined(n, c)
    }
    /// `aborts(thing)`: the aborting statement.
    pub fn aborts(thing: Option<&Node>) -> Option<Node> {
        inference::aborts(thing)
    }
    pub fn make_sequence(orig: &Node, expressions: Vec<Node>) -> Node {
        common::make_sequence(orig, expressions)
    }
    pub fn merge_sequence(array: &mut Vec<Node>, node: &Node) {
        common::merge_sequence(array, node)
    }
    pub fn make_empty_function(n: &Node) -> Node {
        common::make_empty_function(n)
    }
    pub fn best_of_expression(a: &Node, b: &Node) -> Node {
        common::best_of_expression(a, b)
    }
    pub fn best_of(c: &Compressor, a: &Node, b: &Node) -> Node {
        common::best_of(c, a, b)
    }
    pub fn make_node_from_constant(v: &Val, orig: &Node) -> Node {
        common::make_node_from_constant(v, orig)
    }
    pub fn get_simple_key(n: &Node) -> Val {
        common::get_simple_key(n)
    }
    pub fn has_break_or_continue(loop_: &Node, parent: Option<&Node>) -> bool {
        common::has_break_or_continue(loop_, parent)
    }
    pub fn maintain_this_binding(parent: Option<&Node>, orig: &Node, val: Node) -> Node {
        common::maintain_this_binding(parent, orig, val)
    }
    pub fn is_empty(thing: Option<&Node>) -> bool {
        common::is_empty(thing)
    }
    pub fn can_be_evicted_from_block(n: &Node) -> bool {
        common::can_be_evicted_from_block(n)
    }
    pub fn as_statement_array(thing: Option<&Node>) -> Vec<Node> {
        common::as_statement_array(thing)
    }
    pub fn is_func_expr(n: &Node) -> bool {
        common::is_func_expr(n)
    }
    pub fn tighten_body(statements: &List, c: &mut Compressor) {
        tighten_body::tighten_body(statements, c)
    }
    pub fn extract_from_unreachable_code(c: &mut Compressor, stat: &Node, target: &mut Vec<Node>) {
        tighten_body::extract_from_unreachable_code(c, stat, target)
    }
    pub fn inline_into_call(n: &Node, c: &mut Compressor) -> Node {
        inline::inline_into_call(n, c)
    }
    pub fn equivalent_to(a: &Node, b: &Node) -> bool {
        equivalent_to::equivalent_to(a, b).unwrap_or(false)
    }
    /// `inline_array_like_spread(elements)` (second half of `index.js`).
    pub fn inline_array_like_spread(elements: &List) {
        index_b::inline_array_like_spread(elements)
    }
}
