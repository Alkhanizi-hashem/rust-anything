//! `lib/compress/tighten-body.js`: `tighten_body` (statement-level optimizations of a block's body)
//! and `extract_from_unreachable_code`, transliterated function by function.
//!
//! The JavaScript is one closure: `tighten_body` declares `CHANGED`, `nearest_scope`, `defun_scope`,
//! `in_loop` and `in_try`, and every helper below it (`collapse`, `handle_if_return`, ...) reads and
//! writes them. Here they are the fields of [`Tb`], passed around as `&mut Tb`.
//!
//! `collapse` declares about thirty variables that its `scanner` and `multi_replacer` transformers
//! and its helper functions share (`hit`, `abort`, `hit_stack`, `hit_index`, `stop_after`,
//! `stop_if_hit`, `lhs`, `lvalues`, `candidate`, `value_def`, `replaced`, ...). They are the fields of
//! [`Collapse`] under the same names; the two transformers are the [`Scanner`] and [`MultiReplacer`]
//! structs, which borrow it mutably (their own `stack` is their own [`WalkState`]).
//!
//! `statements` is the JavaScript array: a shared [`List`] mutated in place.
//!
//! Names owned by other slices, as this file calls them (a different shape there is a one-line
//! change here): `common::{make_sequence(orig, Vec<Node>) -> Node, merge_sequence, maintain_this_binding,
//! as_statement_array(Option<&Node>) -> Vec<Node> (a copy), is_ref_of, is_func_expr, is_identifier_atom,
//! can_be_evicted_from_block, has_annotation}`, `inference::{aborts, has_side_effects, may_throw,
//! may_throw_on_access, is_constant_expression, is_lhs, is_modified, negate, lazy_op,
//! unary_side_effects}`, `evaluate::evaluate`, `drop_side_effect_free::drop_side_effect_free(node,
//! &mut Compressor, bool)`, `equivalent_to::equivalent_to`, `utils::make_void_0(&Node)` and
//! `symbol_ref::{fixed_value, is_immutable, is_declared}` (`index_a` in the end).
//!
//! Branches that are identical in the JavaScript (`Switch` and `With` in `join_consecutive_vars`) stay
//! separate to keep the two files comparable line by line.
#![allow(clippy::if_same_then_else)]
use super::Compressor;
use super::common::equivalent_to;
use super::common::make_void_0;
use super::common::{
    as_statement_array, can_be_evicted_from_block, has_annotation, is_func_expr,
    is_identifier_atom, is_ref_of, maintain_this_binding, make_sequence, merge_sequence,
};
use super::compressor_flags::{WRITE_ONLY, clear_flag};
use super::drop_side_effect_free::drop_side_effect_free;
use super::evaluate::evaluate;
use super::index_a::{fixed_value, is_declared, is_immutable};
use super::inference::{
    aborts, has_side_effects, is_constant_expression, is_lhs, is_modified, lazy_op, may_throw,
    may_throw_on_access, negate, unary_side_effects,
};
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::scope::{Def, OMap, SingleUse};
use crate::transform::{Out, Transformer, TreeTransformer, ast_clone, make_node, transform};
use crate::val::{List, Val};
use crate::walk::{Ret, TreeWalker, Visitor, WalkState, declarations_as_names, walk};
use std::collections::HashSet;
use std::rc::Rc;

// ---------------------------------------------------------------------------------------------
// JS array helpers (`statements` and every `node.body` are shared mutable arrays)

fn len(l: &List) -> usize {
    l.borrow().len()
}

/// `l[i]` as a node (`None` for `undefined`, `null` or out of range).
fn at(l: &List, i: usize) -> Option<Node> {
    l.borrow().get(i).and_then(Val::as_node)
}

/// `l[i]` for a signed index (`l[-1]` is `undefined`).
fn at_signed(l: &List, i: isize) -> Option<Node> {
    if i < 0 { None } else { at(l, i as usize) }
}

/// `l[i] = v`, growing the array as JS does.
fn set_at(l: &List, i: usize, v: Val) {
    let mut b = l.borrow_mut();
    while b.len() < i {
        b.push(Val::Undef);
    }
    if i == b.len() {
        b.push(v);
    } else {
        b[i] = v;
    }
}

/// `l.length = n` for `n <= l.length`.
fn truncate(l: &List, n: usize) {
    l.borrow_mut().truncate(n);
}

/// `l.splice(start, delete_count, ...items)`.
fn splice(l: &List, start: usize, delete_count: usize, items: Vec<Val>) {
    let mut b = l.borrow_mut();
    let start = start.min(b.len());
    let end = (start + delete_count).min(b.len());
    b.splice(start..end, items);
}

fn nodes_of(l: &List) -> Vec<Node> {
    l.borrow().iter().filter_map(Val::as_node).collect()
}

fn vals_of(l: &List) -> Vec<Val> {
    l.borrow().clone()
}

/// `node.<p>` as an array (`None` when it is not one).
fn list_of(node: &Node, p: Prop) -> Option<List> {
    node.get(p).as_list()
}

/// `member(item, array)` (`lib/utils`): strict equality search.
fn member(item: &Node, l: &List) -> bool {
    l.borrow()
        .iter()
        .any(|v| matches!(v, Val::Node(n) if n.same(item)))
}

/// `remove(array, el)` (`lib/utils`).
fn remove(l: &List, el: &Node) {
    let pos = l
        .borrow()
        .iter()
        .position(|v| matches!(v, Val::Node(n) if n.same(el)));
    if let Some(i) = pos {
        l.borrow_mut().remove(i);
    }
}

/// `a.definitions = a.definitions.concat(b_defs)`: a new array, as `concat` makes.
fn concat_definitions(a: &Node, b: &[Val]) {
    let mut v = list_of(a, Prop::definitions)
        .map(|l| vals_of(&l))
        .unwrap_or_default();
    v.extend(b.iter().cloned());
    a.set(Prop::definitions, Val::list(v));
}

fn definitions_vals(n: &Node) -> Vec<Val> {
    list_of(n, Prop::definitions)
        .map(|l| vals_of(&l))
        .unwrap_or_default()
}

/// `make_node(kind, orig, props)` with `orig` required.
fn mk(kind: Kind, orig: &Node, props: &[(Prop, Val)]) -> Node {
    make_node(kind, Some(orig), props)
}

/// `make_node(Ctor, orig, node)`: the new node takes every property the class declares from `src`.
fn mk_like(kind: Kind, orig: &Node, src: &Node) -> Node {
    let props: Vec<(Prop, Val)> = kind.props().iter().map(|p| (*p, src.get(*p))).collect();
    make_node(kind, Some(orig), &props)
}

/// `node.transform(compressor)` where the result is a node.
fn transform_node(n: &Node, compressor: &mut Compressor) -> Val {
    transform(n, compressor, false).into_val()
}

fn node_is(v: &Val, n: &Node) -> bool {
    v.as_node().is_some_and(|x| x.same(n))
}

/// `a === b` for optional nodes where `undefined === undefined` is not reached by the callers.
fn same_opt(a: Option<&Node>, b: Option<&Node>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.same(b),
        _ => false,
    }
}

fn op_of(n: &Node) -> Option<Rc<str>> {
    n.str(Prop::operator)
}

// ---------------------------------------------------------------------------------------------

/// `_NOINLINE` of `ast.js`.
const _NOINLINE: u32 = 0b0000_0100;

/// `loop_body(x)`.
fn loop_body(x: Option<&Node>) -> Option<Node> {
    let x = x?;
    if x.is(Kind::IterationStatement) {
        return match x.node(Prop::body) {
            Some(b) if b.is(Kind::BlockStatement) => Some(b),
            _ => Some(x.clone()),
        };
    }
    Some(x.clone())
}

/// `is_lhs_read_only(lhs)`.
fn is_lhs_read_only(lhs: &Node) -> bool {
    if lhs.is(Kind::This) {
        return true;
    }
    if lhs.is(Kind::SymbolRef) {
        return lhs
            .definition()
            .and_then(|d| d.borrow().orig.first().cloned())
            .is_some_and(|o| o.is(Kind::SymbolLambda));
    }
    if lhs.is(Kind::PropAccess) {
        let mut l = lhs.node(Prop::expression);
        if let Some(r) = &l
            && r.is(Kind::SymbolRef)
        {
            if is_immutable(r) {
                return false;
            }
            l = fixed_value(r);
        }
        let Some(l) = l else {
            return true;
        };
        if l.is(Kind::RegExp) {
            return false;
        }
        if l.is(Kind::Constant) {
            return true;
        }
        return is_lhs_read_only(&l);
    }
    false
}

/// `var a = 1` --> `var a`.
fn remove_initializers(var_statement: &Node) -> Option<Node> {
    let mut decls: Vec<Val> = Vec::new();
    for def in definitions_vals(var_statement)
        .iter()
        .filter_map(Val::as_node)
    {
        if def
            .node(Prop::name)
            .is_some_and(|n| n.is(Kind::SymbolDeclaration))
        {
            def.set(Prop::value, Val::Null);
            decls.push(Val::Node(def.clone()));
        } else {
            for name in declarations_as_names(&def) {
                decls.push(Val::Node(mk(
                    Kind::VarDef,
                    &def,
                    &[(Prop::name, name.into()), (Prop::value, Val::Null)],
                )));
            }
        }
    }
    if decls.is_empty() {
        None
    } else {
        Some(mk(
            Kind::Var,
            var_statement,
            &[(Prop::definitions, Val::list(decls))],
        ))
    }
}

/// Called on code which won't be executed but has an effect outside of itself: `var`, `function`
/// statements, `export`, `import`. `target` is the array the survivors are pushed to.
pub fn extract_from_unreachable_code(compressor: &Compressor, stat: &Node, target: &mut Vec<Node>) {
    walk(stat, |node, _| {
        if node.is(Kind::Var) {
            if let Some(no_initializers) = remove_initializers(node) {
                target.push(no_initializers);
            }
            return Ret::Skip;
        }
        if node.is(Kind::Defun)
            && (node.same(stat) || !compressor.has_directive("use strict").truthy())
        {
            let pushed = if node.same(stat) {
                node.clone()
            } else {
                let name = node.node(Prop::name);
                let symbol = name.as_ref().map(|n| mk_like(Kind::SymbolVar, n, n));
                let vardef = mk(
                    Kind::VarDef,
                    node,
                    &[(Prop::name, Val::from(symbol)), (Prop::value, Val::Null)],
                );
                mk(
                    Kind::Var,
                    node,
                    &[(Prop::definitions, Val::nodes([vardef]))],
                )
            };
            target.push(pushed);
            return Ret::Skip;
        }
        if node.is(Kind::Export) || node.is(Kind::Import) {
            target.push(node.clone());
            return Ret::Skip;
        }
        if node.is(Kind::Scope) || node.is(Kind::Class) {
            // Do not go into nested scopes
            return Ret::Skip;
        }
        Ret::Continue
    });
}

/// `extract_from_unreachable_code(compressor, stat, target)` where `target` is a JS array shared
/// with the caller (`statements`): the survivors are appended in order.
fn extract_into_list(compressor: &Compressor, stat: &Node, target: &List) {
    let mut found = Vec::new();
    extract_from_unreachable_code(compressor, stat, &mut found);
    target.borrow_mut().extend(found.into_iter().map(Val::Node));
}

/// The variables `tighten_body` shares with its inner functions.
struct Tb {
    nearest_scope: Node,
    defun_scope: Node,
    in_loop: bool,
    in_try: bool,
    /// `CHANGED`.
    changed: bool,
}

/// Tighten a bunch of statements together, and perform statement-level optimization.
/// `statements` is changed in place (the JavaScript returns nothing).
pub fn tighten_body(statements: &List, compressor: &mut Compressor) {
    let Some(nearest_scope) = compressor.find_scope() else {
        return;
    };
    let defun_scope = nearest_scope.get_defun_scope();
    let (in_loop, in_try) = find_loop_scope_try(compressor);
    let mut tb = Tb {
        nearest_scope,
        defun_scope,
        in_loop,
        in_try,
        changed: false,
    };

    let mut max_iter: i64 = 10;
    loop {
        tb.changed = false;
        eliminate_spurious_blocks(statements, &mut tb);
        if compressor.option_bool("dead_code") {
            eliminate_dead_code(statements, compressor, &mut tb);
        }
        if compressor.option_bool("if_return") {
            handle_if_return(statements, compressor, &mut tb);
        }
        if compressor.sequences_limit > 0 {
            sequencesize(statements, compressor, &mut tb);
            sequencesize_2(statements, compressor, &mut tb);
        }
        if compressor.option_bool("join_vars") {
            join_consecutive_vars(statements, compressor, &mut tb);
        }
        if compressor.option_bool("collapse_vars") {
            collapse(statements, compressor, &mut tb);
        }
        // `while (CHANGED && max_iter-- > 0)`
        let go = tb.changed && {
            let g = max_iter > 0;
            max_iter -= 1;
            g
        };
        if !go {
            break;
        }
    }
}

/// `find_loop_scope_try()`.
fn find_loop_scope_try(compressor: &Compressor) -> (bool, bool) {
    let mut node = compressor.self_node();
    let mut level = 0;
    let (mut in_loop, mut in_try) = (false, false);
    while let Some(n) = node {
        if n.is(Kind::IterationStatement) {
            in_loop = true;
        } else if n.is(Kind::Scope) {
            break;
        } else if n.is(Kind::TryBlock) {
            in_try = true;
        }
        node = compressor.parent(level);
        level += 1;
    }
    (in_loop, in_try)
}

fn eliminate_spurious_blocks(statements: &List, tb: &mut Tb) {
    let mut seen_dirs: Vec<Val> = Vec::new();
    let mut i = 0;
    while i < len(statements) {
        let stat = at(statements, i);
        match stat {
            Some(stat)
                if stat.is(Kind::BlockStatement)
                    && list_of(&stat, Prop::body)
                        .is_some_and(|b| nodes_of(&b).iter().all(can_be_evicted_from_block)) =>
            {
                tb.changed = true;
                let body =
                    list_of(&stat, Prop::body).unwrap_or_else(|| Rc::new(Default::default()));
                eliminate_spurious_blocks(&body, tb);
                let items = vals_of(&body);
                splice(statements, i, 1, items);
                i += len(&body);
            }
            Some(stat) if stat.is(Kind::EmptyStatement) => {
                tb.changed = true;
                splice(statements, i, 1, Vec::new());
            }
            Some(stat) if stat.is(Kind::Directive) => {
                let value = stat.get(Prop::value);
                if !seen_dirs.iter().any(|d| same_str(d, &value)) {
                    i += 1;
                    seen_dirs.push(value);
                } else {
                    tb.changed = true;
                    splice(statements, i, 1, Vec::new());
                }
            }
            _ => i += 1,
        }
    }
}

fn same_str(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Str(a), Val::Str(b)) => a == b,
        (Val::Undef, Val::Undef) | (Val::Null, Val::Null) => true,
        _ => false,
    }
}

// ---------------------------------------------------------------------------------------------
// handle_if_return

fn declarations_only(node: &Node) -> bool {
    definitions_vals(node)
        .iter()
        .filter_map(Val::as_node)
        .all(|var_def| !var_def.get(Prop::value).truthy())
}

fn is_return_void(value: &Val) -> bool {
    match value {
        Val::Node(v) => v.is(Kind::UnaryPrefix) && op_of(v).as_deref() == Some("void"),
        _ => true,
    }
}

fn has_multiple_if_returns(statements: &List) -> bool {
    let mut n = 0;
    for stat in nodes_of(statements).iter().rev() {
        if stat.is(Kind::If) && stat.node(Prop::body).is_some_and(|b| b.is(Kind::Return)) {
            n += 1;
            if n > 1 {
                return true;
            }
        }
    }
    false
}

/// `next_index(i)`.
fn next_index(statements: &List, i: usize) -> usize {
    let mut j = i + 1;
    let n = len(statements);
    while j < n {
        let stat = at(statements, j);
        if !stat
            .as_ref()
            .is_some_and(|s| s.is(Kind::Var) && declarations_only(s))
        {
            break;
        }
        j += 1;
    }
    j
}

/// `prev_index(i)`: `-1` when there is none.
fn prev_index(statements: &List, i: usize) -> isize {
    let mut j = i as isize;
    loop {
        j -= 1;
        if j < 0 {
            break;
        }
        let stat = at(statements, j as usize);
        if !stat
            .as_ref()
            .is_some_and(|s| s.is(Kind::Var) && declarations_only(s))
        {
            break;
        }
    }
    j
}

/// `can_merge_flow(ab)`.
fn can_merge_flow(
    ab: Option<&Node>,
    statements: &List,
    i: usize,
    compressor: &Compressor,
    self_: Option<&Node>,
    in_lambda: bool,
) -> bool {
    let Some(ab) = ab else {
        return false;
    };
    for j in (i + 1)..len(statements) {
        if let Some(stat) = at(statements, j)
            && stat.is(Kind::DefinitionsLike)
            && !stat.is(Kind::Var)
        {
            return false;
        }
    }
    let lct = if ab.is(Kind::LoopControl) {
        compressor.loopcontrol_target(ab)
    } else {
        None
    };
    (ab.is(Kind::Return) && in_lambda && is_return_void(&ab.get(Prop::value)))
        || (ab.is(Kind::Continue) && same_opt(self_, loop_body(lct.as_ref()).as_ref()))
        || (ab.is(Kind::Break)
            && lct.as_ref().is_some_and(|l| l.is(Kind::BlockStatement))
            && same_opt(self_, lct.as_ref()))
}

/// `extract_defuns()`.
fn extract_defuns(statements: &List, i: usize) -> Vec<Node> {
    let tail: Vec<Val> = statements.borrow().iter().skip(i + 1).cloned().collect();
    truncate(statements, i + 1);
    let mut out = Vec::new();
    for v in tail {
        match &v {
            Val::Node(stat) if stat.is(Kind::Defun) => statements.borrow_mut().push(v.clone()),
            Val::Node(stat) => out.push(stat.clone()),
            _ => {}
        }
    }
    out
}

/// `as_statement_array_with_return(node, ab)`.
fn as_statement_array_with_return(node: Option<&Node>, ab: &Node) -> Option<Vec<Node>> {
    let mut body = as_statement_array(node);
    if !body.last().is_some_and(|l| l.same(ab)) {
        return None;
    }
    body.pop();
    if !body.iter().all(can_be_evicted_from_block) {
        return None;
    }
    if let Some(value) = ab.node(Prop::value) {
        body.push(mk(
            Kind::SimpleStatement,
            &value,
            &[(Prop::body, Val::from(value.node(Prop::expression)))],
        ));
    }
    Some(body)
}

/// `ab = aborts(part); can_merge_flow(ab) && (new_else = as_statement_array_with_return(part, ab))`.
fn merge_flow(
    part: Option<&Node>,
    statements: &List,
    i: usize,
    compressor: &Compressor,
    self_: Option<&Node>,
    in_lambda: bool,
) -> Option<(Node, Vec<Node>)> {
    let ab = aborts(part);
    if !can_merge_flow(ab.as_ref(), statements, i, compressor, self_, in_lambda) {
        return None;
    }
    let ab = ab?;
    let new_else = as_statement_array_with_return(part, &ab)?;
    Some((ab, new_else))
}

/// `if (ab.label) remove(ab.label.thedef.references, ab)`.
fn remove_label_ref(ab: &Node) {
    if let Some(label) = ab.node(Prop::label)
        && let Some(refs) = label
            .node(Prop::thedef)
            .and_then(|t| list_of(&t, Prop::references))
    {
        remove(&refs, ab);
    }
}

fn handle_if_return(statements: &List, compressor: &mut Compressor, tb: &mut Tb) {
    let self_ = compressor.self_node();
    let multiple_if_returns = has_multiple_if_returns(statements);
    let in_lambda = self_.as_ref().is_some_and(|s| s.is(Kind::Lambda));
    // Prevent extremely deep nesting
    // https://github.com/terser/terser/issues/1432
    // https://github.com/webpack/webpack/issues/17548
    let iteration_start = len(statements).min(500);
    let mut i = iteration_start;
    while i > 0 {
        i -= 1;
        let Some(mut stat) = at(statements, i) else {
            continue;
        };
        let j = next_index(statements, i);
        let next = at(statements, j);

        if in_lambda && next.is_none() && stat.is(Kind::Return) {
            let value = stat.get(Prop::value);
            if !value.truthy() {
                tb.changed = true;
                splice(statements, i, 1, Vec::new());
                continue;
            }
            if let Val::Node(v) = &value
                && v.is(Kind::UnaryPrefix)
                && op_of(v).as_deref() == Some("void")
            {
                tb.changed = true;
                let ns = mk(
                    Kind::SimpleStatement,
                    &stat,
                    &[(Prop::body, Val::from(v.node(Prop::expression)))],
                );
                set_at(statements, i, Val::Node(ns));
                continue;
            }
        }

        if stat.is(Kind::If) {
            if let Some((ab, new_else)) = merge_flow(
                stat.node(Prop::body).as_ref(),
                statements,
                i,
                compressor,
                self_.as_ref(),
                in_lambda,
            ) {
                remove_label_ref(&ab);
                tb.changed = true;
                stat = ast_clone(&stat, false);
                if let Some(cond) = stat.node(Prop::condition) {
                    stat.set(Prop::condition, Val::Node(negate(&cond, compressor, None)));
                }
                let mut body = as_statement_array(stat.node(Prop::alternative).as_ref());
                body.extend(extract_defuns(statements, i));
                stat.set(
                    Prop::body,
                    Val::Node(mk(
                        Kind::BlockStatement,
                        &stat,
                        &[(Prop::body, Val::nodes(body))],
                    )),
                );
                stat.set(
                    Prop::alternative,
                    Val::Node(mk(
                        Kind::BlockStatement,
                        &stat,
                        &[(Prop::body, Val::nodes(new_else))],
                    )),
                );
                let out = transform_node(&stat, compressor);
                set_at(statements, i, out);
                continue;
            }

            if let Some((ab, new_else)) = merge_flow(
                stat.node(Prop::alternative).as_ref(),
                statements,
                i,
                compressor,
                self_.as_ref(),
                in_lambda,
            ) {
                remove_label_ref(&ab);
                tb.changed = true;
                stat = ast_clone(&stat, false);
                let old_body = stat.node(Prop::body);
                let old_alt = stat.node(Prop::alternative);
                let mut body = as_statement_array(old_body.as_ref());
                body.extend(extract_defuns(statements, i));
                let orig_body = old_body.unwrap_or_else(|| stat.clone());
                stat.set(
                    Prop::body,
                    Val::Node(mk(
                        Kind::BlockStatement,
                        &orig_body,
                        &[(Prop::body, Val::nodes(body))],
                    )),
                );
                let orig_alt = old_alt.unwrap_or_else(|| stat.clone());
                stat.set(
                    Prop::alternative,
                    Val::Node(mk(
                        Kind::BlockStatement,
                        &orig_alt,
                        &[(Prop::body, Val::nodes(new_else))],
                    )),
                );
                let out = transform_node(&stat, compressor);
                set_at(statements, i, out);
                continue;
            }
        }

        if stat.is(Kind::If)
            && let Some(sbody) = stat.node(Prop::body)
            && sbody.is(Kind::Return)
        {
            let value = sbody.get(Prop::value);
            let has_alt = stat.get(Prop::alternative).truthy();
            //---
            // pretty silly case, but:
            // if (foo()) return; return; ==> foo(); return;
            if !value.truthy()
                && !has_alt
                && ((in_lambda && next.is_none())
                    || next
                        .as_ref()
                        .is_some_and(|n| n.is(Kind::Return) && !n.get(Prop::value).truthy()))
            {
                tb.changed = true;
                let cond = stat.node(Prop::condition);
                let orig = cond.clone().unwrap_or_else(|| stat.clone());
                let ns = mk(
                    Kind::SimpleStatement,
                    &orig,
                    &[(Prop::body, Val::from(cond))],
                );
                set_at(statements, i, Val::Node(ns));
                continue;
            }
            //---
            // if (foo()) return x; return y; ==> return foo() ? x : y;
            if value.truthy()
                && !has_alt
                && let Some(next) = &next
                && next.is(Kind::Return)
                && next.get(Prop::value).truthy()
            {
                tb.changed = true;
                stat = ast_clone(&stat, false);
                stat.set(Prop::alternative, Val::Node(next.clone()));
                let out = transform_node(&stat, compressor);
                set_at(statements, i, out);
                splice(statements, j, 1, Vec::new());
                continue;
            }
            //---
            // if (foo()) return x; [ return ; ] ==> return foo() ? x : undefined;
            if value.truthy()
                && !has_alt
                && ((next.is_none() && in_lambda && multiple_if_returns)
                    || next.as_ref().is_some_and(|n| n.is(Kind::Return)))
            {
                tb.changed = true;
                stat = ast_clone(&stat, false);
                let alt = match &next {
                    Some(n) => n.clone(),
                    None => mk(Kind::Return, &stat, &[(Prop::value, Val::Null)]),
                };
                stat.set(Prop::alternative, Val::Node(alt));
                let out = transform_node(&stat, compressor);
                set_at(statements, i, out);
                if next.is_some() {
                    splice(statements, j, 1, Vec::new());
                }
                continue;
            }
            //---
            // if (a) return b; if (c) return d; e; ==> return a ? b : c ? d : void e;
            //
            // if sequences is not enabled, this can lead to an endless loop (issue #866).
            // however, with sequences on this helps producing slightly better output for
            // the example code.
            let prev = at_signed(statements, prev_index(statements, i));
            if compressor.option_bool("sequences")
                && in_lambda
                && !has_alt
                && prev.as_ref().is_some_and(|p| {
                    p.is(Kind::If) && p.node(Prop::body).is_some_and(|b| b.is(Kind::Return))
                })
                && next_index(statements, j) == len(statements)
                && let Some(next) = &next
                && next.is(Kind::SimpleStatement)
            {
                tb.changed = true;
                stat = ast_clone(&stat, false);
                let ret = mk(Kind::Return, next, &[(Prop::value, Val::Null)]);
                stat.set(
                    Prop::alternative,
                    Val::Node(mk(
                        Kind::BlockStatement,
                        next,
                        &[(Prop::body, Val::nodes([next.clone(), ret]))],
                    )),
                );
                let out = transform_node(&stat, compressor);
                set_at(statements, i, out);
                splice(statements, j, 1, Vec::new());
                continue;
            }
        }
    }
}

fn eliminate_dead_code(statements: &List, compressor: &Compressor, tb: &mut Tb) {
    let mut has_quit: Option<Vec<Val>> = None;
    let self_ = compressor.self_node();
    let total = len(statements);
    let mut n = 0;
    let mut i = 0;
    while i < total {
        let stat_v = statements.borrow().get(i).cloned().unwrap_or(Val::Undef);
        let stat = stat_v.as_node();
        if let Some(stat) = stat.as_ref().filter(|s| s.is(Kind::LoopControl)) {
            let lct = compressor.loopcontrol_target(stat);
            if (stat.is(Kind::Break)
                && !lct.as_ref().is_some_and(|l| l.is(Kind::IterationStatement))
                && same_opt(loop_body(lct.as_ref()).as_ref(), self_.as_ref()))
                || (stat.is(Kind::Continue)
                    && same_opt(loop_body(lct.as_ref()).as_ref(), self_.as_ref()))
            {
                remove_label_ref(stat);
            } else {
                set_at(statements, n, stat_v.clone());
                n += 1;
            }
        } else {
            set_at(statements, n, stat_v.clone());
            n += 1;
        }
        if aborts(stat.as_ref()).is_some() {
            has_quit = Some(statements.borrow().iter().skip(i + 1).cloned().collect());
            break;
        }
        i += 1;
    }
    truncate(statements, n);
    tb.changed = n != total;
    if let Some(has_quit) = has_quit {
        for stat in has_quit.iter().filter_map(Val::as_node) {
            extract_into_list(compressor, &stat, statements);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// sequencesize

fn sequencesize(statements: &List, compressor: &mut Compressor, tb: &mut Tb) {
    if len(statements) < 2 {
        return;
    }
    let mut seq: Vec<Node> = Vec::new();
    let mut n = 0;
    /// `push_seq()`.
    fn push_seq(statements: &List, seq: &mut Vec<Node>, n: &mut usize) {
        if seq.is_empty() {
            return;
        }
        let first = seq[0].clone();
        let body = make_sequence(&first, std::mem::take(seq));
        let st = mk(
            Kind::SimpleStatement,
            &body,
            &[(Prop::body, body.clone().into())],
        );
        set_at(statements, *n, Val::Node(st));
        *n += 1;
    }
    let total = len(statements);
    for i in 0..total {
        let Some(stat) = at(statements, i) else {
            // `undefined` takes the last branch of the JavaScript chain.
            push_seq(statements, &mut seq, &mut n);
            set_at(statements, n, Val::Undef);
            n += 1;
            continue;
        };
        if stat.is(Kind::SimpleStatement) {
            if seq.len() as i64 >= compressor.sequences_limit {
                push_seq(statements, &mut seq, &mut n);
            }
            let mut body = stat.node(Prop::body);
            if !seq.is_empty() {
                body = body.and_then(|b| drop_side_effect_free(&b, compressor, false));
            }
            if let Some(body) = body {
                merge_sequence(&mut seq, &body);
            }
        } else if (stat.is(Kind::Definitions) && declarations_only(&stat)) || stat.is(Kind::Defun) {
            set_at(statements, n, Val::Node(stat));
            n += 1;
        } else {
            push_seq(statements, &mut seq, &mut n);
            set_at(statements, n, Val::Node(stat));
            n += 1;
        }
    }
    push_seq(statements, &mut seq, &mut n);
    truncate(statements, n);
    if n != total {
        tb.changed = true;
    }
}

/// The result of `to_simple_statement`: `false`, or the statement (`None`-like values are kept as
/// the JS value, `null` or `undefined`).
enum Simple {
    No,
    Stat(Val),
}

fn to_simple_statement(block: Val, decls: &mut Vec<Val>) -> Simple {
    let Some(b) = block.as_node().filter(|b| b.is(Kind::BlockStatement)) else {
        return Simple::Stat(block);
    };
    let mut stat: Option<Node> = None;
    for line in nodes_of(&list_of(&b, Prop::body).unwrap_or_default()) {
        if line.is(Kind::Var) && declarations_only(&line) {
            decls.push(Val::Node(line));
        } else if stat.is_some() || (line.is(Kind::DefinitionsLike) && !line.is(Kind::Var)) {
            return Simple::No;
        } else {
            stat = Some(line);
        }
    }
    Simple::Stat(stat.map_or(Val::Null, Val::Node))
}

fn sequencesize_2(statements: &List, compressor: &mut Compressor, tb: &mut Tb) {
    let mut n: usize = 0;
    let mut prev: Option<Node> = None;

    /// `cons_seq(right)`.
    fn cons_seq(
        right: Node,
        n: &mut usize,
        prev: &Option<Node>,
        tb: &mut Tb,
        compressor: &mut Compressor,
    ) -> Val {
        *n = n.wrapping_sub(1);
        tb.changed = true;
        let Some(left) = prev.as_ref().and_then(|p| p.node(Prop::body)) else {
            return Val::Undef;
        };
        let seq = make_sequence(&left, vec![left.clone(), right]);
        transform_node(&seq, compressor)
    }

    let mut i: usize = 0;
    while i < len(statements) {
        let Some(stat) = at(statements, i) else {
            let v = statements.borrow().get(i).cloned().unwrap_or(Val::Undef);
            set_at(statements, n, v);
            n += 1;
            prev = None;
            i += 1;
            continue;
        };
        if prev.is_some() {
            if stat.is(Kind::Exit) {
                let right = match stat.node(Prop::value) {
                    Some(v) => v,
                    None => {
                        let v = make_void_0(&stat);
                        match transform(&v, compressor, false).node() {
                            Some(v) => v,
                            None => v,
                        }
                    }
                };
                let v = cons_seq(right, &mut n, &prev, tb, compressor);
                stat.set(Prop::value, v);
            } else if stat.is(Kind::For) {
                let init = stat.node(Prop::init);
                if !init.as_ref().is_some_and(|x| x.is(Kind::DefinitionsLike)) {
                    let pbody = prev.as_ref().and_then(|p| p.node(Prop::body));
                    let abort = pbody.as_ref().is_some_and(|b| {
                        walk(b, |node, _| {
                            if node.is(Kind::Scope) {
                                return Ret::Skip;
                            }
                            if node.is(Kind::Binary) && op_of(node).as_deref() == Some("in") {
                                return Ret::Abort;
                            }
                            Ret::Continue
                        })
                    });
                    if !abort {
                        if let Some(init) = init {
                            let v = cons_seq(init, &mut n, &prev, tb, compressor);
                            stat.set(Prop::init, v);
                        } else {
                            stat.set(Prop::init, Val::from(pbody));
                            n = n.wrapping_sub(1);
                            tb.changed = true;
                        }
                    }
                }
            } else if stat.is(Kind::ForIn) {
                let init = stat.node(Prop::init);
                let cond = !init.as_ref().is_some_and(|x| x.is(Kind::DefinitionsLike))
                    || init.as_ref().is_some_and(|x| x.is(Kind::Var));
                if cond && let Some(object) = stat.node(Prop::object) {
                    let v = cons_seq(object, &mut n, &prev, tb, compressor);
                    stat.set(Prop::object, v);
                }
            } else if stat.is(Kind::If) {
                if let Some(c) = stat.node(Prop::condition) {
                    let v = cons_seq(c, &mut n, &prev, tb, compressor);
                    stat.set(Prop::condition, v);
                }
            } else if (stat.is(Kind::Switch) || stat.is(Kind::With))
                && let Some(c) = stat.node(Prop::expression)
            {
                let v = cons_seq(c, &mut n, &prev, tb, compressor);
                stat.set(Prop::expression, v);
            }
        }
        if compressor.option_bool("conditionals") && stat.is(Kind::If) {
            let mut decls: Vec<Val> = Vec::new();
            let body = to_simple_statement(stat.get(Prop::body), &mut decls);
            let alt = to_simple_statement(stat.get(Prop::alternative), &mut decls);
            if let (Simple::Stat(body), Simple::Stat(alt)) = (body, alt)
                && !decls.is_empty()
            {
                let count = decls.len();
                let stat_body = stat.node(Prop::body).unwrap_or_else(|| stat.clone());
                let body = if body.truthy() {
                    body
                } else {
                    Val::Node(mk(Kind::EmptyStatement, &stat_body, &[]))
                };
                decls.push(Val::Node(mk(
                    Kind::If,
                    &stat,
                    &[
                        (Prop::condition, stat.get(Prop::condition)),
                        (Prop::body, body),
                        (Prop::alternative, alt),
                    ],
                )));
                splice(statements, n, 1, decls);
                i += count;
                n += count + 1;
                prev = None;
                tb.changed = true;
                i += 1;
                continue;
            }
        }
        set_at(statements, n, Val::Node(stat.clone()));
        n += 1;
        prev = if stat.is(Kind::SimpleStatement) {
            Some(stat)
        } else {
            None
        };
        i += 1;
    }
    truncate(statements, n);
}

// ---------------------------------------------------------------------------------------------
// join_consecutive_vars

/// `join_object_assignments(defn, body)`: `None` is a falsy result, `Some(vec)` an array (possibly
/// empty, which is truthy in JavaScript).
fn join_object_assignments(
    defn: Option<&Node>,
    body: Option<&Node>,
    compressor: &Compressor,
    tb: &Tb,
) -> Option<Vec<Node>> {
    let defn = defn?;
    if !defn.is(Kind::Definitions) {
        return None;
    }
    let defs = definitions_vals(defn);
    let def = defs.last().and_then(Val::as_node)?;
    let value = def.node(Prop::value)?;
    if !value.is(Kind::Object) {
        return None;
    }
    let body = body?;
    let mut exprs: Vec<Node> = if body.is(Kind::Assign) && !body.flag(Prop::logical) {
        vec![body.clone()]
    } else if body.is(Kind::Sequence) {
        body.nodes(Prop::expressions)
    } else {
        return None;
    };
    let mut trimmed = false;
    while let Some(node) = exprs.first().cloned() {
        if !node.is(Kind::Assign) {
            break;
        }
        if op_of(&node).as_deref() != Some("=") {
            break;
        }
        let Some(left) = node.node(Prop::left).filter(|l| l.is(Kind::PropAccess)) else {
            break;
        };
        let Some(sym) = left
            .node(Prop::expression)
            .filter(|s| s.is(Kind::SymbolRef))
        else {
            break;
        };
        if def.node(Prop::name).and_then(|n| n.str(Prop::name)) != sym.str(Prop::name) {
            break;
        }
        let Some(right) = node.node(Prop::right) else {
            break;
        };
        if !is_constant_expression(&right, Some(&tb.nearest_scope)).truthy() {
            break;
        }
        let prop = left.get(Prop::property);
        let prop = match prop {
            Val::Node(p) => evaluate(&p, compressor),
            other => other,
        };
        if matches!(prop, Val::Node(_)) {
            break;
        }
        let prop = js_to_string(&prop);
        let strict_old = compressor.option_num("ecma") < 2015.0
            && compressor.has_directive("use strict").truthy();
        let properties = value.get(Prop::properties).as_list().unwrap_or_default();
        let diff = |p: &Node| -> bool {
            let key = p.get(Prop::key);
            if strict_old {
                // node.key != prop && (node.key && node.key.name != prop)
                loose_ne(&key, &prop) && key.truthy() && key_name_ne(&key, &prop)
            } else {
                // node.key && node.key.name != prop
                key.truthy() && key_name_ne(&key, &prop)
            }
        };
        if !nodes_of(&properties).iter().all(diff) {
            break;
        }
        let p = nodes_of(&properties)
            .into_iter()
            .find(|p| matches!(p.get(Prop::key), Val::Str(k) if *k == *prop));
        match p {
            None => {
                let kv = mk(
                    Kind::ObjectKeyVal,
                    &node,
                    &[
                        (Prop::key, Val::str(&prop)),
                        (Prop::value, Val::from(node.node(Prop::right))),
                    ],
                );
                properties.borrow_mut().push(Val::Node(kv));
            }
            Some(p) => {
                let pv = p.node(Prop::value);
                let exprs2: Vec<Node> = [
                    pv.map(|v| ast_clone(&v, false)),
                    node.node(Prop::right).map(|r| ast_clone(&r, false)),
                ]
                .into_iter()
                .flatten()
                .collect();
                let seq = Node::new(
                    Kind::Sequence,
                    &[
                        (Prop::start, p.get(Prop::start)),
                        (Prop::expressions, Val::nodes(exprs2)),
                        (Prop::end, p.get(Prop::end)),
                    ],
                );
                p.set(Prop::value, Val::Node(seq));
            }
        }
        exprs.remove(0);
        trimmed = true;
        if exprs.is_empty() {
            break;
        }
    }
    if trimmed { Some(exprs) } else { None }
}

/// `"" + v` for the values `evaluate` returns.
fn js_to_string(v: &Val) -> Rc<str> {
    match v {
        Val::Str(s) => s.clone(),
        Val::Num(n) => Rc::from(number_to_string(*n)),
        Val::Bool(true) => Rc::from("true"),
        Val::Bool(false) => Rc::from("false"),
        Val::Null => Rc::from("null"),
        Val::Regex(r) => Rc::from(format!("/{}/{}", r.0, r.1)),
        _ => Rc::from("undefined"),
    }
}

/// `Number.prototype.toString()` for the integers and plain decimals a property key evaluates to.
fn number_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let abs = x.abs();
    if (1e-6..1e21).contains(&abs) {
        // Rust's shortest round-trip `Display` has no exponent and the digits JS picks.
        return format!("{x}");
    }
    // Exponent forms: `1e21`, `1.5e-7`: build them from the shortest `{:e}` digits.
    let s = format!("{x:e}");
    match s.split_once('e') {
        Some((m, e)) => {
            let e: i32 = e.parse().unwrap_or(0);
            format!("{m}e{}{}", if e < 0 { "-" } else { "+" }, e.abs())
        }
        None => s,
    }
}

/// `key != prop` (loose) where `key` is a string, a node or `undefined`: an object only equals the
/// string `"[object Object]"`.
fn loose_ne(key: &Val, prop: &str) -> bool {
    match key {
        Val::Str(k) => &**k != prop,
        Val::Node(_) => prop != "[object Object]",
        _ => true,
    }
}

/// `key.name != prop` where `key` is truthy: a string key has no `name` (`undefined != prop`).
fn key_name_ne(key: &Val, prop: &str) -> bool {
    match key {
        Val::Node(k) => match k.get(Prop::name) {
            Val::Str(n) => &*n != prop,
            _ => true,
        },
        _ => true,
    }
}

fn join_consecutive_vars(statements: &List, compressor: &Compressor, tb: &mut Tb) {
    let mut defs: Option<Node> = None;
    let total = len(statements);
    let mut j: isize = -1;
    let mut i = 0;
    while i < total {
        let Some(stat) = at(statements, i) else {
            i += 1;
            continue;
        };
        let prev = at_signed(statements, j);
        if stat.is(Kind::Definitions) {
            if let Some(p) = prev.as_ref().filter(|p| p.kind() == stat.kind()) {
                concat_definitions(p, &definitions_vals(&stat));
                tb.changed = true;
            } else if let Some(d) = defs
                .as_ref()
                .filter(|d| d.kind() == stat.kind() && declarations_only(&stat))
            {
                concat_definitions(d, &definitions_vals(&stat));
                tb.changed = true;
            } else {
                j += 1;
                set_at(statements, j as usize, Val::Node(stat.clone()));
                defs = Some(stat);
            }
        } else if stat.is(Kind::Using)
            && let Some(p) = prev.as_ref().filter(|p| {
                p.is(Kind::Using) && same_val(&p.get(Prop::await_), &stat.get(Prop::await_))
            })
        {
            concat_definitions(p, &definitions_vals(&stat));
        } else if stat.is(Kind::Exit) {
            let v = extract_object_assignments(
                statements,
                &mut j,
                &stat,
                prev.as_ref(),
                stat.get(Prop::value),
                compressor,
                tb,
            );
            stat.set(Prop::value, v);
        } else if stat.is(Kind::For) {
            let init = stat.node(Prop::init);
            let exprs = join_object_assignments(prev.as_ref(), init.as_ref(), compressor, tb);
            if let Some(exprs) = exprs {
                tb.changed = true;
                if let (false, Some(init)) = (exprs.is_empty(), init.as_ref()) {
                    stat.set(Prop::init, Val::Node(make_sequence(init, exprs)));
                } else {
                    stat.set(Prop::init, Val::Null);
                }
                j += 1;
                set_at(statements, j as usize, Val::Node(stat.clone()));
            } else if let Some(p) = prev
                .as_ref()
                .filter(|p| p.is(Kind::Var) && init.as_ref().is_none_or(|i| i.kind() == p.kind()))
            {
                if let Some(init) = &init {
                    concat_definitions(p, &definitions_vals(init));
                }
                stat.set(Prop::init, Val::Node(p.clone()));
                set_at(statements, j as usize, Val::Node(stat.clone()));
                tb.changed = true;
            } else if let (Some(d), Some(init)) = (defs.as_ref(), init.as_ref())
                && d.is(Kind::Var)
                && init.is(Kind::Var)
                && declarations_only(init)
            {
                concat_definitions(d, &definitions_vals(init));
                stat.set(Prop::init, Val::Null);
                j += 1;
                set_at(statements, j as usize, Val::Node(stat.clone()));
                tb.changed = true;
            } else {
                j += 1;
                set_at(statements, j as usize, Val::Node(stat.clone()));
            }
        } else if stat.is(Kind::ForIn) {
            let v = extract_object_assignments(
                statements,
                &mut j,
                &stat,
                prev.as_ref(),
                stat.get(Prop::object),
                compressor,
                tb,
            );
            stat.set(Prop::object, v);
        } else if stat.is(Kind::If) {
            let v = extract_object_assignments(
                statements,
                &mut j,
                &stat,
                prev.as_ref(),
                stat.get(Prop::condition),
                compressor,
                tb,
            );
            stat.set(Prop::condition, v);
        } else if stat.is(Kind::SimpleStatement) {
            let sbody = stat.node(Prop::body);
            let exprs = join_object_assignments(prev.as_ref(), sbody.as_ref(), compressor, tb);
            if let Some(exprs) = exprs {
                tb.changed = true;
                if exprs.is_empty() {
                    i += 1;
                    continue;
                }
                if let Some(b) = &sbody {
                    stat.set(Prop::body, Val::Node(make_sequence(b, exprs)));
                }
            }
            j += 1;
            set_at(statements, j as usize, Val::Node(stat.clone()));
        } else if stat.is(Kind::Switch) {
            let v = extract_object_assignments(
                statements,
                &mut j,
                &stat,
                prev.as_ref(),
                stat.get(Prop::expression),
                compressor,
                tb,
            );
            stat.set(Prop::expression, v);
        } else if stat.is(Kind::With) {
            let v = extract_object_assignments(
                statements,
                &mut j,
                &stat,
                prev.as_ref(),
                stat.get(Prop::expression),
                compressor,
                tb,
            );
            stat.set(Prop::expression, v);
        } else {
            j += 1;
            set_at(statements, j as usize, Val::Node(stat.clone()));
        }
        i += 1;
    }
    truncate(statements, (j + 1) as usize);
}

fn same_val(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Node(a), Val::Node(b)) => a.same(b),
        (Val::Bool(a), Val::Bool(b)) => a == b,
        (Val::Num(a), Val::Num(b)) => a == b,
        (Val::Str(a), Val::Str(b)) => a == b,
        (Val::Undef, Val::Undef) | (Val::Null, Val::Null) => true,
        _ => false,
    }
}

/// `extract_object_assignments(value)`.
fn extract_object_assignments(
    statements: &List,
    j: &mut isize,
    stat: &Node,
    prev: Option<&Node>,
    value: Val,
    compressor: &Compressor,
    tb: &mut Tb,
) -> Val {
    *j += 1;
    set_at(statements, *j as usize, Val::Node(stat.clone()));
    let vnode = value.as_node();
    let exprs = join_object_assignments(prev, vnode.as_ref(), compressor, tb);
    if let (Some(exprs), Some(vnode)) = (exprs, vnode) {
        tb.changed = true;
        if !exprs.is_empty() {
            return Val::Node(make_sequence(&vnode, exprs));
        } else if vnode.is(Kind::Sequence) {
            return Val::from(vnode.tail_node().node(Prop::left));
        } else {
            return Val::from(vnode.node(Prop::left));
        }
    }
    value
}

// ---------------------------------------------------------------------------------------------
// collapse (collapse_vars)

/// An entry of `lvalues`: `{ def, modified }`.
#[derive(Clone)]
struct Lv {
    def: Option<Def>,
    modified: bool,
}

/// The variables of `collapse` that its two transformers and its helper functions share.
struct Collapse<'a> {
    compressor: &'a mut Compressor,
    tb: &'a mut Tb,
    statements: List,
    args: Option<Vec<Node>>,
    candidates: Vec<Vec<Node>>,
    stat_index: isize,
    hit_stack: Vec<Node>,
    hit_index: usize,
    candidate: Option<Node>,
    value_def: Option<Def>,
    stop_after: Option<Node>,
    stop_if_hit: Option<Node>,
    lhs: Option<Node>,
    lvalues: OMap<Lv>,
    lhs_local: bool,
    side_effects: bool,
    replace_all: bool,
    may_throw: bool,
    funarg: bool,
    hit: bool,
    abort: bool,
    /// `replaced`; the JavaScript sets it to `false` where this holds 0.
    replaced: i64,
    can_replace: bool,
    /// The `def` of `var def = candidate.name.definition()` that `multi_replacer` reads.
    def: Option<Def>,
}

// Search from right to left for assignment-like expressions:
// - `var a = x;`
// - `a = x;`
// - `++a`
// For each candidate, scan from left to right for first usage, then try
// to fold assignment into the site for compression.
// Will not attempt to collapse assignments into or past code blocks
// which are not sequentially executed, e.g. loops and conditionals.
fn collapse(statements: &List, compressor: &mut Compressor, tb: &mut Tb) {
    if tb.nearest_scope.pinned() || tb.defun_scope.pinned() {
        return;
    }
    let mut col = Collapse {
        compressor,
        tb,
        statements: statements.clone(),
        args: None,
        candidates: Vec::new(),
        stat_index: len(statements) as isize,
        hit_stack: Vec::new(),
        hit_index: 0,
        candidate: None,
        value_def: None,
        stop_after: None,
        stop_if_hit: None,
        lhs: None,
        lvalues: OMap::new(),
        lhs_local: false,
        side_effects: false,
        replace_all: false,
        may_throw: false,
        funarg: false,
        hit: false,
        abort: false,
        replaced: 0,
        can_replace: false,
        def: None,
    };
    col.run();
}

impl Collapse<'_> {
    fn run(&mut self) {
        loop {
            self.stat_index -= 1;
            if self.stat_index < 0 {
                break;
            }
            // Treat parameters as collapsible in IIFE, i.e.
            //   function(a, b){ ... }(x());
            // would be translated into equivalent assignments:
            //   var a = x(), b = undefined;
            if self.stat_index == 0 && self.compressor.option_bool("unused") {
                self.extract_args();
            }
            // Find collapsible assignments
            self.hit_stack = Vec::new();
            if let Some(stat) = at(&self.statements, self.stat_index as usize) {
                self.extract_candidates(&stat);
            }
            while let Some(hit_stack) = self.candidates.pop() {
                self.hit_stack = hit_stack;
                self.hit_index = 0;
                let Some(candidate) = self.hit_stack.last().cloned() else {
                    continue;
                };
                self.candidate = Some(candidate.clone());
                self.value_def = None;
                self.stop_after = None;
                self.stop_if_hit = None;
                self.lhs = self.get_lhs(&candidate);
                let Some(lhs) = self.lhs.clone() else {
                    continue;
                };
                if is_lhs_read_only(&lhs) || has_side_effects(&lhs, self.compressor) {
                    continue;
                }
                // Locate symbols which may execute code outside of scanning range
                self.lvalues = self.get_lvalues(&candidate);
                self.lhs_local = self.is_lhs_local(&lhs, &candidate);
                if lhs.is(Kind::SymbolRef) {
                    let name = lhs.str(Prop::name).unwrap_or_else(|| Rc::from("undefined"));
                    self.lvalues.set(
                        name,
                        Lv {
                            def: lhs.definition(),
                            modified: false,
                        },
                    );
                }
                self.side_effects = self.value_has_side_effects(&candidate);
                self.replace_all = self.replace_all_symbols(&lhs, &candidate);
                self.may_throw = may_throw(&candidate, self.compressor);
                self.funarg = candidate
                    .node(Prop::name)
                    .is_some_and(|n| n.is(Kind::SymbolFunarg));
                self.hit = self.funarg;
                self.abort = false;
                self.replaced = 0;
                self.can_replace = self.args.is_none() || !self.hit;
                let stat_index = self.stat_index as usize;
                {
                    let mut scanner = Scanner {
                        col: self,
                        ws: WalkState::new(),
                    };
                    if !scanner.col.can_replace {
                        let args = scanner.col.args.clone().unwrap_or_default();
                        let argnames = scanner
                            .col
                            .compressor
                            .self_node()
                            .and_then(|s| list_of(&s, Prop::argnames));
                        let last = match (argnames, candidate.node(Prop::name)) {
                            (Some(a), Some(name)) => a
                                .borrow()
                                .iter()
                                .rposition(|v| node_is(v, &name))
                                .map_or(-1, |p| p as isize),
                            _ => -1,
                        };
                        let mut j = (last + 1) as usize;
                        while !scanner.col.abort && j < args.len() {
                            transform(&args[j], &mut scanner, false);
                            j += 1;
                        }
                        scanner.col.can_replace = true;
                    }
                    let mut i = stat_index;
                    while !scanner.col.abort && i < len(&scanner.col.statements) {
                        if let Some(stat) = at(&scanner.col.statements, i) {
                            transform(&stat, &mut scanner, false);
                        }
                        i += 1;
                    }
                }
                if let Some(value_def) = self.value_def.clone() {
                    let def = candidate.node(Prop::name).and_then(|n| n.definition());
                    self.def = def.clone();
                    let unreplaced = def.as_ref().map_or(0, |d| {
                        d.borrow().references.len() as i64 - d.borrow().replaced
                    });
                    if self.abort && unreplaced > self.replaced {
                        self.replaced = 0;
                    } else {
                        self.abort = false;
                        self.hit_index = 0;
                        self.hit = self.funarg;
                        let mut multi = MultiReplacer {
                            col: self,
                            ws: WalkState::new(),
                        };
                        let mut i = stat_index;
                        while !multi.col.abort && i < len(&multi.col.statements) {
                            if let Some(stat) = at(&multi.col.statements, i) {
                                transform(&stat, &mut multi, false);
                            }
                            i += 1;
                        }
                        value_def.borrow_mut().single_use = SingleUse::False;
                    }
                }
                if self.replaced != 0 && !self.remove_candidate(&candidate) {
                    splice(&self.statements, stat_index, 1, Vec::new());
                }
            }
        }
    }

    /// `redefined_within_scope(def, scope)`.
    fn redefined_within_scope(def: &Def, scope: &Node) -> bool {
        let d = def.borrow();
        if d.global {
            return false;
        }
        let mut cur_scope = Some(d.scope.clone());
        while let Some(cs) = cur_scope {
            if cs.same(scope) {
                break;
            }
            if cs.variables().is_some_and(|v| v.borrow().has(&d.name)) {
                return true;
            }
            cur_scope = cs.parent_scope();
        }
        false
    }

    /// `has_overlapping_symbol(fn, arg, fn_strict)`.
    fn has_overlapping_symbol(&self, fn_: &Node, arg: &Node, fn_strict: bool) -> bool {
        struct Ov {
            found: bool,
            scan_this: bool,
        }
        let fn_ = fn_.clone();
        let defun_scope = self.tb.defun_scope.clone();
        let mut tw = TreeWalker::new(
            Ov {
                found: false,
                scan_this: !fn_.is(Kind::Arrow),
            },
            move |tw, node, descend| {
                if tw.user.found {
                    return Ret::Skip;
                }
                if node.is(Kind::SymbolRef) {
                    let name = node
                        .str(Prop::name)
                        .unwrap_or_else(|| Rc::from("undefined"));
                    let def = node.definition();
                    if fn_.variables().is_some_and(|v| v.borrow().has(&name))
                        || def
                            .as_ref()
                            .is_some_and(|d| Collapse::redefined_within_scope(d, &fn_))
                    {
                        let s = def.map(|d| d.borrow().scope.clone());
                        if let Some(s) = s
                            && !s.same(&defun_scope)
                        {
                            let mut s = s;
                            while let Some(p) = s.parent_scope() {
                                if p.same(&defun_scope) {
                                    return Ret::Skip;
                                }
                                s = p;
                            }
                        }
                        tw.user.found = true;
                        return Ret::Skip;
                    }
                }
                if (fn_strict || tw.user.scan_this) && node.is(Kind::This) {
                    tw.user.found = true;
                    return Ret::Skip;
                }
                if node.is(Kind::Scope) && !node.is(Kind::Arrow) {
                    let prev = tw.user.scan_this;
                    tw.user.scan_this = false;
                    descend.call(tw);
                    tw.user.scan_this = prev;
                    return Ret::Skip;
                }
                Ret::Continue
            },
        );
        arg.walk(&mut tw);
        tw.user.found
    }

    /// `arg_is_injectable(arg)`.
    fn arg_is_injectable(arg: &Node) -> bool {
        if arg.is(Kind::Expansion) {
            return false;
        }
        let contains_await = walk(arg, |node, _| {
            if node.is(Kind::Await) {
                Ret::Abort
            } else {
                Ret::Continue
            }
        });
        !contains_await
    }

    /// `extract_args()`.
    fn extract_args(&mut self) {
        let Some(fn_) = self.compressor.self_node() else {
            return;
        };
        let Some(iife) = self.compressor.parent(0) else {
            return;
        };
        let iife_args: Vec<Node> = iife.nodes(Prop::args);
        if !(is_func_expr(&fn_)
            && !fn_.get(Prop::name).truthy()
            && !fn_.get(Prop::uses_arguments).truthy()
            && !fn_.pinned()
            && iife.is(Kind::Call)
            && iife.node(Prop::expression).is_some_and(|e| e.same(&fn_))
            && iife_args.iter().all(Self::arg_is_injectable))
        {
            return;
        }
        let mut fn_strict = false;
        if let Val::Node(directive) = self.compressor.has_directive("use strict") {
            fn_strict = list_of(&fn_, Prop::body).is_some_and(|b| member(&directive, &b));
        }
        let argnames = fn_.nodes(Prop::argnames);
        let n = argnames.len();
        let mut args: Vec<Node> = iife_args.iter().skip(n).cloned().collect();
        let mut names: HashSet<Option<Rc<str>>> = HashSet::new();
        let mut i = n;
        while i > 0 {
            i -= 1;
            let sym = argnames[i].clone();
            let arg = iife_args.get(i).cloned();
            // The following two line fix is a duplicate of the fix at
            // https://github.com/terser/terser/commit/011d3eb08cefe6922c7d1bdfa113fc4aeaca1b75
            // This might mean that these two pieces of code (one here in collapse_vars and another in reduce_vars
            // Might be doing the exact same thing.
            let def = if sym.is(Kind::Symbol) {
                sym.definition()
            } else {
                None
            };
            let is_reassigned = def.is_some_and(|d| d.borrow().orig.len() > 1);
            if is_reassigned {
                continue;
            }
            args.insert(
                0,
                mk(
                    Kind::VarDef,
                    &sym,
                    &[
                        (Prop::name, sym.clone().into()),
                        (Prop::value, Val::from(arg.clone())),
                    ],
                ),
            );
            let sym_name = if sym.is(Kind::Symbol) {
                sym.str(Prop::name)
            } else {
                None
            };
            if names.contains(&sym_name) {
                continue;
            }
            names.insert(sym_name);
            if sym.is(Kind::Expansion) {
                let elements: Vec<Node> = iife_args.iter().skip(i).cloned().collect();
                if elements
                    .iter()
                    .all(|a| !self.has_overlapping_symbol(&fn_, a, fn_strict))
                {
                    let value = mk(
                        Kind::Array,
                        &iife,
                        &[(Prop::elements, Val::nodes(elements))],
                    );
                    let vd = mk(
                        Kind::VarDef,
                        &sym,
                        &[
                            (Prop::name, Val::from(sym.node(Prop::expression))),
                            (Prop::value, value.into()),
                        ],
                    );
                    self.candidates.insert(0, vec![vd]);
                }
            } else {
                let mut arg = arg;
                match &arg {
                    None => {
                        let v = make_void_0(&sym);
                        arg = Some(transform(&v, self.compressor, false).node().unwrap_or(v));
                    }
                    Some(a)
                        if (a.is(Kind::Lambda) && a.pinned())
                            || self.has_overlapping_symbol(&fn_, a, fn_strict) =>
                    {
                        arg = None;
                    }
                    _ => {}
                }
                if let Some(arg) = arg {
                    let vd = mk(
                        Kind::VarDef,
                        &sym,
                        &[(Prop::name, sym.clone().into()), (Prop::value, arg.into())],
                    );
                    self.candidates.insert(0, vec![vd]);
                }
            }
        }
        self.args = Some(args);
    }

    fn extract_candidates(&mut self, expr: &Node) {
        self.hit_stack.push(expr.clone());
        let is_chain = |n: &Option<Node>| n.as_ref().is_some_and(|n| n.is(Kind::Chain));
        let not_block = |n: &Option<Node>| n.as_ref().is_some_and(|n| !n.is(Kind::Block));
        if expr.is(Kind::Assign) {
            let left = expr.node(Prop::left);
            let right = expr.node(Prop::right);
            if !left
                .as_ref()
                .is_some_and(|l| has_side_effects(l, self.compressor))
                && !is_chain(&right)
            {
                self.candidates.push(self.hit_stack.clone());
            }
            self.extract_opt(right.as_ref());
        } else if expr.is(Kind::Binary) {
            self.extract_opt(expr.node(Prop::left).as_ref());
            self.extract_opt(expr.node(Prop::right).as_ref());
        } else if expr.is(Kind::Call) && !has_annotation(expr, _NOINLINE) {
            self.extract_opt(expr.node(Prop::expression).as_ref());
            for a in expr.nodes(Prop::args) {
                self.extract_candidates(&a);
            }
        } else if expr.is(Kind::Case) {
            self.extract_opt(expr.node(Prop::expression).as_ref());
        } else if expr.is(Kind::Conditional) {
            self.extract_opt(expr.node(Prop::condition).as_ref());
            self.extract_opt(expr.node(Prop::consequent).as_ref());
            self.extract_opt(expr.node(Prop::alternative).as_ref());
        } else if expr.is(Kind::Definitions) {
            let defs = expr.nodes(Prop::definitions);
            let total = defs.len();
            // limit number of trailing variable definitions for consideration
            let start = total.saturating_sub(200);
            for d in &defs[start..] {
                self.extract_candidates(d);
            }
        } else if expr.is(Kind::DWLoop) {
            self.extract_opt(expr.node(Prop::condition).as_ref());
            let body = expr.node(Prop::body);
            if !body.as_ref().is_some_and(|b| b.is(Kind::Block)) {
                self.extract_opt(body.as_ref());
            }
        } else if expr.is(Kind::Exit) {
            if let Some(v) = expr.node(Prop::value) {
                self.extract_candidates(&v);
            }
        } else if expr.is(Kind::For) {
            for p in [Prop::init, Prop::condition, Prop::step] {
                if let Some(v) = expr.node(p) {
                    self.extract_candidates(&v);
                }
            }
            let body = expr.node(Prop::body);
            if !body.as_ref().is_some_and(|b| b.is(Kind::Block)) {
                self.extract_opt(body.as_ref());
            }
        } else if expr.is(Kind::ForIn) {
            self.extract_opt(expr.node(Prop::object).as_ref());
            let body = expr.node(Prop::body);
            if !body.as_ref().is_some_and(|b| b.is(Kind::Block)) {
                self.extract_opt(body.as_ref());
            }
        } else if expr.is(Kind::If) {
            self.extract_opt(expr.node(Prop::condition).as_ref());
            let body = expr.node(Prop::body);
            if !body.as_ref().is_some_and(|b| b.is(Kind::Block)) {
                self.extract_opt(body.as_ref());
            }
            let alt = expr.node(Prop::alternative);
            if alt.is_some() && not_block(&alt) {
                self.extract_opt(alt.as_ref());
            }
        } else if expr.is(Kind::Sequence) {
            for e in expr.nodes(Prop::expressions) {
                self.extract_candidates(&e);
            }
        } else if expr.is(Kind::SimpleStatement) {
            self.extract_opt(expr.node(Prop::body).as_ref());
        } else if expr.is(Kind::Switch) {
            self.extract_opt(expr.node(Prop::expression).as_ref());
            for b in expr.nodes(Prop::body) {
                self.extract_candidates(&b);
            }
        } else if expr.is(Kind::Unary) {
            if matches!(op_of(expr).as_deref(), Some("++") | Some("--")) {
                self.candidates.push(self.hit_stack.clone());
            }
        } else if expr.is(Kind::VarDef) {
            let value = expr.node(Prop::value);
            if value.is_some() && !is_chain(&value) {
                self.candidates.push(self.hit_stack.clone());
                self.extract_opt(value.as_ref());
            }
        }
        self.hit_stack.pop();
    }

    /// `extract_candidates(x)` for a possibly `undefined` `x`: it pushes `undefined`, matches no
    /// class and pops it, which changes nothing.
    fn extract_opt(&mut self, expr: Option<&Node>) {
        if let Some(e) = expr {
            self.extract_candidates(e);
        }
    }

    /// `mangleable_var(var_def)`.
    fn mangleable_var(&mut self, var_def: &Node) -> bool {
        let Some(value) = var_def.node(Prop::value) else {
            return false;
        };
        if !value.is(Kind::SymbolRef) {
            return false;
        }
        if value.str(Prop::name).as_deref() == Some("arguments") {
            return false;
        }
        let Some(def) = value.definition() else {
            return false;
        };
        if def.borrow().undeclared {
            return false;
        }
        self.value_def = Some(def);
        true
    }

    /// `get_lhs(expr)`; `None` is `false`/`undefined`.
    fn get_lhs(&mut self, expr: &Node) -> Option<Node> {
        if expr.is(Kind::Assign) && expr.flag(Prop::logical) {
            return None;
        }
        if expr.is(Kind::VarDef)
            && let Some(name) = expr
                .node(Prop::name)
                .filter(|n| n.is(Kind::SymbolDeclaration))
        {
            let def = name.definition()?;
            if !def.borrow().orig.iter().any(|o| o.same(&name)) {
                return None;
            }
            let referenced = {
                let d = def.borrow();
                d.references.len() as i64 - d.replaced
            };
            if referenced == 0 {
                return None;
            }
            let declared = {
                let d = def.borrow();
                d.orig.len() as i64 - d.eliminated
            };
            if (declared > 1 && !name.is(Kind::SymbolFunarg))
                || (if referenced > 1 {
                    self.mangleable_var(expr)
                } else {
                    !self.compressor.exposed(&def)
                })
            {
                return Some(mk_like(Kind::SymbolRef, &name, &name));
            }
            None
        } else {
            let lhs = if expr.is(Kind::Assign) {
                expr.node(Prop::left)
            } else {
                expr.node(Prop::expression)
            }?;
            if !is_ref_of(&lhs, Kind::SymbolConst)
                && !is_ref_of(&lhs, Kind::SymbolLet)
                && !is_ref_of(&lhs, Kind::SymbolUsing)
            {
                Some(lhs)
            } else {
                None
            }
        }
    }

    /// `get_rvalue(expr)`.
    fn get_rvalue(expr: &Node) -> Option<Node> {
        if expr.is(Kind::Assign) {
            expr.node(Prop::right)
        } else {
            expr.node(Prop::value)
        }
    }

    /// `get_lvalues(expr)`.
    fn get_lvalues(&self, expr: &Node) -> OMap<Lv> {
        if expr.is(Kind::Unary) {
            return OMap::new();
        }
        let compressor: &Compressor = self.compressor;
        let mut tw = TreeWalker::new(OMap::<Lv>::new(), move |tw, node, _descend| {
            let mut sym = node.clone();
            while sym.is(Kind::PropAccess) {
                match sym.node(Prop::expression) {
                    Some(e) => sym = e,
                    None => break,
                }
            }
            if sym.is(Kind::SymbolRef) {
                let name = sym.str(Prop::name).unwrap_or_else(|| Rc::from("undefined"));
                let prev_modified = tw.user.get(&name).map(|p| p.modified);
                if !prev_modified.unwrap_or(false) {
                    let modified = is_modified(compressor, &*tw, node, Some(node), 0, false);
                    tw.user.set(
                        name,
                        Lv {
                            def: sym.definition(),
                            modified,
                        },
                    );
                }
            }
            Ret::Continue
        });
        if let Some(rvalue) = Self::get_rvalue(expr) {
            rvalue.walk(&mut tw);
        }
        tw.user
    }

    /// `remove_candidate(expr)`.
    fn remove_candidate(&mut self, expr: &Node) -> bool {
        if expr
            .node(Prop::name)
            .is_some_and(|n| n.is(Kind::SymbolFunarg))
        {
            let iife = self.compressor.parent(0);
            let argnames = self
                .compressor
                .self_node()
                .and_then(|s| list_of(&s, Prop::argnames));
            let name = expr.node(Prop::name);
            if let (Some(iife), Some(argnames), Some(name)) = (iife, argnames, name) {
                let index = argnames.borrow().iter().position(|v| node_is(v, &name));
                if let Some(args) = list_of(&iife, Prop::args) {
                    match index {
                        None => {
                            let keep = len(&args).min(len(&argnames).saturating_sub(1));
                            truncate(&args, keep);
                        }
                        Some(index) => {
                            if let Some(a) = at(&args, index) {
                                let zero = mk(Kind::Number, &a, &[(Prop::value, Val::Num(0.0))]);
                                set_at(&args, index, Val::Node(zero));
                            }
                        }
                    }
                }
            }
            return true;
        }
        let Some(stat) = at(&self.statements, self.stat_index as usize) else {
            return false;
        };
        let expr = expr.clone();
        let mut tw = TreeTransformer::with_before_after(
            false,
            move |tw, node, in_list| {
                if tw.user {
                    return Some(Out::Node(node.clone()));
                }
                if node.same(&expr) || node_is(&node.get(Prop::body), &expr) {
                    tw.user = true;
                    if node.is(Kind::VarDef) {
                        let is_const = node
                            .node(Prop::name)
                            .is_some_and(|n| n.is(Kind::SymbolConst));
                        let v = if is_const {
                            // `const` always needs value.
                            Val::Node(make_void_0(
                                &node.node(Prop::value).unwrap_or_else(|| node.clone()),
                            ))
                        } else {
                            Val::Null
                        };
                        node.set(Prop::value, v);
                        return Some(Out::Node(node.clone()));
                    }
                    let _ = in_list; // `in_list ? MAP.skip : null`: both drop the node
                    return Some(Out::Skip);
                }
                None
            },
            |_tw, node, _in_list| {
                if node.is(Kind::Sequence) {
                    let exprs = node.nodes(Prop::expressions);
                    match exprs.len() {
                        0 => return Some(Out::Skip),
                        1 => return Some(Out::Node(exprs[0].clone())),
                        _ => {}
                    }
                }
                None
            },
        );
        matches!(transform(&stat, &mut tw, false), Out::Node(_))
    }

    /// `is_lhs_local(lhs)`.
    fn is_lhs_local(&self, lhs: &Node, candidate: &Node) -> bool {
        let mut lhs = lhs.clone();
        while lhs.is(Kind::PropAccess) {
            match lhs.node(Prop::expression) {
                Some(e) => lhs = e,
                None => break,
            }
        }
        if !lhs.is(Kind::SymbolRef) {
            return false;
        }
        let Some(def) = lhs.definition() else {
            return false;
        };
        if !def
            .borrow()
            .scope
            .get_defun_scope()
            .same(&self.tb.defun_scope)
        {
            return false;
        }
        let name = lhs.str(Prop::name).unwrap_or_else(|| Rc::from("undefined"));
        !(self.tb.in_loop
            && (self.lvalues.has(&name)
                || candidate.is(Kind::Unary)
                || (candidate.is(Kind::Assign)
                    && !candidate.flag(Prop::logical)
                    && op_of(candidate).as_deref() != Some("="))))
    }

    /// `value_has_side_effects(expr)`.
    fn value_has_side_effects(&self, expr: &Node) -> bool {
        if expr.is(Kind::Unary) {
            return op_of(expr).is_some_and(|o| unary_side_effects(&o));
        }
        Self::get_rvalue(expr).is_some_and(|r| has_side_effects(&r, self.compressor))
    }

    /// `replace_all_symbols()`.
    fn replace_all_symbols(&self, lhs: &Node, candidate: &Node) -> bool {
        if self.side_effects {
            return false;
        }
        if self.value_def.is_some() {
            return true;
        }
        if lhs.is(Kind::SymbolRef)
            && let Some(def) = lhs.definition()
        {
            let d = def.borrow();
            if d.references.len() as i64 - d.replaced
                == if candidate.is(Kind::VarDef) { 1 } else { 2 }
            {
                return true;
            }
        }
        false
    }

    /// `may_modify(sym)`.
    fn may_modify(&self, sym: &Node) -> bool {
        if !sym.is(Kind::Symbol) {
            return true; // AST_Destructuring
        }
        let Some(def) = sym.definition() else {
            return true;
        };
        let d = def.borrow();
        if d.orig.len() == 1 && d.orig[0].is(Kind::SymbolDefun) {
            return false;
        }
        if !d.scope.get_defun_scope().same(&self.tb.defun_scope) {
            return true;
        }
        d.references.iter().any(|r| {
            r.node(Prop::scope)
                .is_none_or(|s| !s.get_defun_scope().same(&self.tb.defun_scope))
        })
    }

    /// `side_effects_external(node, lhs)`.
    fn side_effects_external(&self, node: &Node, lhs: bool) -> bool {
        if node.is(Kind::Assign) {
            return node
                .node(Prop::left)
                .is_some_and(|l| self.side_effects_external(&l, true));
        }
        if node.is(Kind::Unary) {
            return node
                .node(Prop::expression)
                .is_some_and(|e| self.side_effects_external(&e, true));
        }
        if node.is(Kind::VarDef) {
            return node
                .node(Prop::value)
                .is_some_and(|v| self.side_effects_external(&v, false));
        }
        if lhs {
            if node.is(Kind::Dot) || node.is(Kind::Sub) {
                return node
                    .node(Prop::expression)
                    .is_some_and(|e| self.side_effects_external(&e, true));
            }
            if node.is(Kind::SymbolRef) {
                return node.definition().is_some_and(|d| {
                    !d.borrow()
                        .scope
                        .get_defun_scope()
                        .same(&self.tb.defun_scope)
                });
            }
        }
        false
    }
}

/// Will any of the pulled-in lvalues shadow a variable in newScope or parents?
/// similar to scope_encloses_variables_in_this_scope
fn shadows(my_scope: &Node, lvalues: &OMap<Lv>) -> bool {
    for lv in lvalues.values() {
        let Some(def) = &lv.def else {
            continue;
        };
        let name = def.borrow().name.clone();
        if let Some(looked_up) = my_scope.find_variable(&name) {
            if Rc::ptr_eq(&looked_up, def) {
                continue;
            }
            return true;
        }
    }
    false
}

/// `is_lhs(node.left, node)`: `node.left` is `undefined` for a node without one, and then only the
/// `++`/`--`/`delete` case of `is_lhs` can match.
fn is_lhs_of_left(node: &Node) -> Option<Node> {
    match node.node(Prop::left) {
        Some(left) => is_lhs(&left, Some(node)),
        None => {
            if node.is(Kind::Unary) && op_of(node).is_some_and(|o| unary_side_effects(&o)) {
                node.node(Prop::expression)
            } else {
                None
            }
        }
    }
}

/// The `scanner` of `collapse`.
struct Scanner<'s, 'a> {
    col: &'s mut Collapse<'a>,
    ws: WalkState,
}

impl Visitor for Scanner<'_, '_> {
    fn ws(&self) -> &WalkState {
        &self.ws
    }
    fn ws_mut(&mut self) -> &mut WalkState {
        &mut self.ws
    }
}

impl Transformer for Scanner<'_, '_> {
    fn before(&mut self, node: &Node, _in_list: bool) -> Option<Out> {
        self.scan(node)
    }
    fn after(&mut self, node: &Node, _in_list: bool) -> Option<Out> {
        if self.col.abort {
            return None;
        }
        if self.col.stop_after.as_ref().is_some_and(|s| s.same(node)) {
            self.col.abort = true;
        }
        if self.col.stop_if_hit.as_ref().is_some_and(|s| s.same(node)) {
            self.col.stop_if_hit = None;
        }
        None
    }
}

impl Scanner<'_, '_> {
    /// The first callback of `scanner`.
    fn scan(&mut self, node: &Node) -> Option<Out> {
        let keep = || Some(Out::Node(node.clone()));
        if self.col.abort {
            return keep();
        }
        // Skip nodes before `candidate` as quickly as possible
        if !self.col.hit {
            let here = self.col.hit_stack.get(self.col.hit_index);
            if !here.is_some_and(|h| h.same(node)) {
                return keep();
            }
            self.col.hit_index += 1;
            if self.col.hit_index < self.col.hit_stack.len() {
                return self.handle_custom_scan_order(node);
            }
            self.col.hit = true;
            self.col.stop_after = self.find_stop(node, 0, false);
            if self.col.stop_after.as_ref().is_some_and(|s| s.same(node)) {
                self.col.abort = true;
            }
            return keep();
        }
        let (Some(lhs), Some(candidate)) = (self.col.lhs.clone(), self.col.candidate.clone())
        else {
            self.col.abort = true;
            return keep();
        };
        // Stop immediately if these node types are encountered
        let parent = self.parent(0);
        if self.must_stop(node, parent.as_ref(), &lhs) {
            self.col.abort = true;
            return keep();
        }
        // Stop only if candidate is found within conditional branches
        if self.col.stop_if_hit.is_none()
            && (!self.col.lhs_local || !self.col.replace_all)
            && let Some(p) = &parent
            && ((p.is(Kind::Binary)
                && op_of(p).is_some_and(|o| lazy_op(&o))
                && !node_is(&p.get(Prop::left), node))
                || (p.is(Kind::Conditional) && !node_is(&p.get(Prop::condition), node))
                || (p.is(Kind::If) && !node_is(&p.get(Prop::condition), node)))
        {
            self.col.stop_if_hit = Some(p.clone());
        }
        // Replace variable with assignment when found
        if self.col.can_replace
            && !node.is(Kind::SymbolDeclaration)
            && equivalent_to(&lhs, node)
            && {
                let scope = self
                    .find_scope()
                    .unwrap_or_else(|| self.col.tb.nearest_scope.clone());
                !shadows(&scope, &self.col.lvalues)
            }
        {
            if self.col.stop_if_hit.is_some() {
                self.col.abort = true;
                return keep();
            }
            if is_lhs(node, parent.as_ref()).is_some() {
                if self.col.value_def.is_some() {
                    self.col.replaced += 1;
                }
                return keep();
            } else {
                self.col.replaced += 1;
                if self.col.value_def.is_some() && candidate.is(Kind::VarDef) {
                    return keep();
                }
            }
            self.col.tb.changed = true;
            self.col.abort = true;
            if candidate.is(Kind::UnaryPostfix) {
                return Some(Out::Node(mk_like(
                    Kind::UnaryPrefix,
                    &candidate,
                    &candidate,
                )));
            }
            if candidate.is(Kind::VarDef) {
                let cname = candidate.node(Prop::name);
                let def = cname.as_ref().and_then(|n| n.definition());
                let value = candidate.node(Prop::value);
                if let (Some(def), Some(value), Some(cname)) = (def, value.clone(), cname.clone()) {
                    let single = {
                        let d = def.borrow();
                        d.references.len() as i64 - d.replaced == 1
                    };
                    if single && !self.col.compressor.exposed(&def) {
                        def.borrow_mut().replaced += 1;
                        if self.col.funarg && is_identifier_atom(&value) {
                            return Some(transform(&value, &mut *self.col.compressor, false));
                        } else {
                            return Some(Out::Node(maintain_this_binding(
                                parent.as_ref(),
                                node,
                                value,
                            )));
                        }
                    }
                    return Some(Out::Node(mk(
                        Kind::Assign,
                        &candidate,
                        &[
                            (Prop::operator, "=".into()),
                            (Prop::logical, Val::Bool(false)),
                            (Prop::left, mk_like(Kind::SymbolRef, &cname, &cname).into()),
                            (Prop::right, Val::from(value.clone())),
                        ],
                    )));
                }
                return keep();
            }
            clear_flag(&candidate, WRITE_ONLY);
            return Some(Out::Node(candidate));
        }
        // These node types have child nodes that execute sequentially,
        // but are otherwise not safe to scan into or beyond them.
        if self.stops_sequence(node, &lhs) {
            self.col.stop_after = Some(node.clone());
            if node.is(Kind::Scope) {
                self.col.abort = true;
            }
        }
        self.handle_custom_scan_order(node)
    }

    /// The `if (node instanceof AST_Assign && ... ) { abort = true; return node; }` condition.
    fn must_stop(&self, node: &Node, parent: Option<&Node>, lhs: &Node) -> bool {
        let compressor: &Compressor = self.col.compressor;
        if node.is(Kind::Assign)
            && (node.flag(Prop::logical)
                || (op_of(node).as_deref() != Some("=")
                    && node
                        .node(Prop::left)
                        .is_some_and(|l| equivalent_to(lhs, &l))))
        {
            return true;
        }
        if node.is(Kind::Await) || node.is(Kind::Using) {
            return true;
        }
        if node.is(Kind::Call)
            && lhs.is(Kind::PropAccess)
            && node
                .node(Prop::expression)
                .is_some_and(|e| equivalent_to(lhs, &e))
        {
            return true;
        }
        if (node.is(Kind::Call) || node.is(Kind::PropAccess)) && node.flag(Prop::optional) {
            return true;
        }
        if node.is(Kind::Debugger) || node.is(Kind::Destructuring) {
            return true;
        }
        if node.is(Kind::Expansion)
            && node.node(Prop::expression).is_some_and(|e| {
                e.is(Kind::Symbol)
                    && (e.is(Kind::This)
                        || e.definition()
                            .is_some_and(|d| d.borrow().references.len() > 1))
            })
        {
            return true;
        }
        if (node.is(Kind::IterationStatement) && !node.is(Kind::For))
            || node.is(Kind::LoopControl)
            || node.is(Kind::Try)
            || node.is(Kind::With)
            || node.is(Kind::Yield)
            || node.is(Kind::Export)
            || node.is(Kind::Class)
        {
            return true;
        }
        if let Some(p) = parent
            && p.is(Kind::For)
            && !node_is(&p.get(Prop::init), node)
        {
            return true;
        }
        // `!pure_prop_access_globals.has(node)`: the JavaScript passes the node itself to a `Set`
        // of names, so `has` is always false and the negation always true.
        if !self.col.replace_all && node.is(Kind::SymbolRef) && !is_declared(node, compressor) {
            return true;
        }
        if node.is(Kind::SymbolRef)
            && parent.is_some_and(|p| p.is(Kind::Call) && has_annotation(p, _NOINLINE))
        {
            return true;
        }
        node.is(Kind::ObjectProperty) && node.node(Prop::key).is_some()
    }

    /// The condition that sets `stop_after = node`.
    fn stops_sequence(&self, node: &Node, lhs: &Node) -> bool {
        let col = &*self.col;
        let compressor: &Compressor = col.compressor;
        let name_of = |n: &Node| n.str(Prop::name);
        let has_lv = |n: Option<Rc<str>>| n.is_some_and(|n| col.lvalues.has(&n));
        if node.is(Kind::Call) {
            return true;
        }
        if node.is(Kind::Exit)
            && (col.side_effects || lhs.is(Kind::PropAccess) || col.may_modify(lhs))
        {
            return true;
        }
        if node.is(Kind::PropAccess)
            && (col.side_effects
                || node
                    .node(Prop::expression)
                    .is_some_and(|e| may_throw_on_access(&e, compressor)))
        {
            return true;
        }
        if node.is(Kind::SymbolRef)
            && ((node
                .str(Prop::name)
                .and_then(|n| col.lvalues.get(&n).map(|l| l.modified))
                .unwrap_or(false))
                || (col.side_effects && col.may_modify(node)))
        {
            return true;
        }
        if node.is(Kind::VarDef)
            && node.get(Prop::value).truthy()
            && (node.node(Prop::name).is_some_and(|n| has_lv(name_of(&n)))
                || (col.side_effects && node.node(Prop::name).is_some_and(|n| col.may_modify(&n))))
        {
            return true;
        }
        if node.is(Kind::Using) {
            return true;
        }
        if let Some(sym) = is_lhs_of_left(node)
            && (sym.is(Kind::PropAccess) || has_lv(name_of(&sym)))
        {
            return true;
        }
        col.may_throw
            && (if col.tb.in_try {
                has_side_effects(node, compressor)
            } else {
                col.side_effects_external(node, false)
            })
    }

    fn handle_custom_scan_order(&mut self, node: &Node) -> Option<Out> {
        // Skip (non-executed) functions
        if node.is(Kind::Scope) {
            return Some(Out::Node(node.clone()));
        }
        // Scan case expressions first in a switch statement
        if node.is(Kind::Switch) {
            if let Some(e) = node.node(Prop::expression) {
                let out = transform(&e, self, false);
                node.set(Prop::expression, out.into_val());
            }
            let body = list_of(node, Prop::body);
            let total = body.as_ref().map_or(0, len);
            let mut i = 0;
            while !self.col.abort && i < total {
                let branch = body.as_ref().and_then(|b| at(b, i));
                if let Some(branch) = branch
                    && branch.is(Kind::Case)
                {
                    if !self.col.hit {
                        let here = self.col.hit_stack.get(self.col.hit_index);
                        if !here.is_some_and(|h| h.same(&branch)) {
                            i += 1;
                            continue;
                        }
                        self.col.hit_index += 1;
                    }
                    if let Some(e) = branch.node(Prop::expression) {
                        let out = transform(&e, self, false);
                        branch.set(Prop::expression, out.into_val());
                    }
                    if !self.col.replace_all {
                        break;
                    }
                }
                i += 1;
            }
            self.col.abort = true;
            return Some(Out::Node(node.clone()));
        }
        None
    }

    fn find_stop(&self, node: &Node, level: usize, write_only: bool) -> Option<Node> {
        let parent = self.parent(level)?;
        let n = Some(node.clone());
        if parent.is(Kind::Assign) {
            if write_only && !parent.flag(Prop::logical) && {
                let left = parent.node(Prop::left);
                !(left.as_ref().is_some_and(|l| l.is(Kind::PropAccess))
                    || left
                        .and_then(|l| l.str(Prop::name))
                        .is_some_and(|nm| self.col.lvalues.has(&nm)))
            } {
                return self.find_stop(&parent, level + 1, write_only);
            }
            return n;
        }
        if parent.is(Kind::Binary) {
            if write_only
                && (!op_of(&parent).is_some_and(|o| lazy_op(&o))
                    || node_is(&parent.get(Prop::left), node))
            {
                return self.find_stop(&parent, level + 1, write_only);
            }
            return n;
        }
        if parent.is(Kind::Call) || parent.is(Kind::Case) {
            return n;
        }
        if parent.is(Kind::Conditional) {
            if write_only && node_is(&parent.get(Prop::condition), node) {
                return self.find_stop(&parent, level + 1, write_only);
            }
            return n;
        }
        if parent.is(Kind::Definitions) {
            return self.find_stop(&parent, level + 1, true);
        }
        if parent.is(Kind::Exit) {
            return if write_only {
                self.find_stop(&parent, level + 1, write_only)
            } else {
                n
            };
        }
        if parent.is(Kind::If) {
            if write_only && node_is(&parent.get(Prop::condition), node) {
                return self.find_stop(&parent, level + 1, write_only);
            }
            return n;
        }
        if parent.is(Kind::IterationStatement) {
            return n;
        }
        if parent.is(Kind::Sequence) {
            return self.find_stop(&parent, level + 1, !parent.tail_node().same(node));
        }
        if parent.is(Kind::SimpleStatement) {
            return self.find_stop(&parent, level + 1, true);
        }
        if parent.is(Kind::Switch) || parent.is(Kind::VarDef) {
            return n;
        }
        None
    }
}

/// The `multi_replacer` of `collapse`.
struct MultiReplacer<'s, 'a> {
    col: &'s mut Collapse<'a>,
    ws: WalkState,
}

impl Visitor for MultiReplacer<'_, '_> {
    fn ws(&self) -> &WalkState {
        &self.ws
    }
    fn ws_mut(&mut self) -> &mut WalkState {
        &mut self.ws
    }
}

impl Transformer for MultiReplacer<'_, '_> {
    fn before(&mut self, node: &Node, _in_list: bool) -> Option<Out> {
        let keep = || Some(Out::Node(node.clone()));
        if self.col.abort {
            return keep();
        }
        // Skip nodes before `candidate` as quickly as possible
        if !self.col.hit {
            let here = self.col.hit_stack.get(self.col.hit_index);
            if !here.is_some_and(|h| h.same(node)) {
                return keep();
            }
            self.col.hit_index += 1;
            if self.col.hit_index < self.col.hit_stack.len() {
                return None;
            }
            self.col.hit = true;
            return keep();
        }
        // Replace variable when found
        if node.is(Kind::SymbolRef) {
            let def_name = self.col.def.as_ref().map(|d| d.borrow().name.clone());
            if node.str(Prop::name).is_some() && node.str(Prop::name) == def_name {
                self.col.replaced -= 1;
                if self.col.replaced == 0 {
                    self.col.abort = true;
                }
                if is_lhs(node, self.parent(0).as_ref()).is_some() {
                    return keep();
                }
                if let Some(d) = &self.col.def {
                    d.borrow_mut().replaced += 1;
                }
                if let Some(vd) = &self.col.value_def {
                    vd.borrow_mut().replaced -= 1;
                }
                return self
                    .col
                    .candidate
                    .as_ref()
                    .and_then(|c| c.node(Prop::value))
                    .map(Out::Node);
            }
        }
        // Skip (non-executed) functions and (leading) default case in switch statements
        if node.is(Kind::Default) || node.is(Kind::Scope) {
            return keep();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sym(name: &str) -> Node {
        Node::new(Kind::SymbolRef, &[(Prop::name, name.into())])
    }
    fn call(name: &str) -> Node {
        Node::new(
            Kind::Call,
            &[
                (Prop::expression, sym(name).into()),
                (Prop::args, Val::list(Vec::new())),
            ],
        )
    }
    fn stmt(e: Node) -> Node {
        Node::new(Kind::SimpleStatement, &[(Prop::body, e.into())])
    }
    fn block(body: Vec<Node>) -> Node {
        Node::new(Kind::BlockStatement, &[(Prop::body, Val::nodes(body))])
    }
    fn var(names: &[&str], with_value: bool) -> Node {
        let defs: Vec<Node> = names
            .iter()
            .map(|n| {
                Node::new(
                    Kind::VarDef,
                    &[
                        (
                            Prop::name,
                            Node::new(Kind::SymbolVar, &[(Prop::name, (*n).into())]).into(),
                        ),
                        (
                            Prop::value,
                            if with_value {
                                Node::new(Kind::Number, &[(Prop::value, Val::Num(1.0))]).into()
                            } else {
                                Val::Null
                            },
                        ),
                    ],
                )
            })
            .collect();
        Node::new(Kind::Var, &[(Prop::definitions, Val::nodes(defs))])
    }
    fn directive(v: &str) -> Node {
        Node::new(Kind::Directive, &[(Prop::value, v.into())])
    }
    fn list(nodes: Vec<Node>) -> List {
        Val::nodes(nodes).as_list().unwrap()
    }
    fn kinds(l: &List) -> Vec<Kind> {
        nodes_of(l).iter().map(|n| n.kind()).collect()
    }
    fn new_compressor() -> Compressor {
        Compressor::new(&crate::compress::Options::new(), Default::default())
            .expect("default options")
    }
    fn tb() -> Tb {
        let top = Node::new(Kind::Toplevel, &[]);
        Tb {
            nearest_scope: top.clone(),
            defun_scope: top,
            in_loop: false,
            in_try: false,
            changed: false,
        }
    }

    #[test]
    fn spurious_blocks_empty_statements_and_repeated_directives_go() {
        let l = list(vec![
            directive("use strict"),
            block(vec![stmt(call("a")), block(vec![stmt(call("b"))])]),
            Node::new(Kind::EmptyStatement, &[]),
            directive("use strict"),
            stmt(call("c")),
        ]);
        let mut t = tb();
        eliminate_spurious_blocks(&l, &mut t);
        assert!(t.changed);
        assert_eq!(
            kinds(&l),
            vec![
                Kind::Directive,
                Kind::SimpleStatement,
                Kind::SimpleStatement,
                Kind::SimpleStatement
            ]
        );
    }

    #[test]
    fn a_block_with_a_function_declaration_stays() {
        let defun = Node::new(Kind::Defun, &[]);
        let l = list(vec![block(vec![defun])]);
        let mut t = tb();
        eliminate_spurious_blocks(&l, &mut t);
        assert!(!t.changed);
        assert_eq!(kinds(&l), vec![Kind::BlockStatement]);
    }

    #[test]
    fn consecutive_vars_are_joined() {
        let l = list(vec![var(&["a"], true), var(&["b"], true), stmt(call("f"))]);
        let mut t = tb();
        let c = new_compressor();
        join_consecutive_vars(&l, &c, &mut t);
        assert!(t.changed);
        assert_eq!(kinds(&l), vec![Kind::Var, Kind::SimpleStatement]);
        let first = at(&l, 0).unwrap();
        assert_eq!(first.nodes(Prop::definitions).len(), 2);
    }

    #[test]
    fn a_declaration_without_value_joins_an_earlier_var_across_statements() {
        let l = list(vec![var(&["a"], true), stmt(call("f")), var(&["b"], false)]);
        let mut t = tb();
        let c = new_compressor();
        join_consecutive_vars(&l, &c, &mut t);
        assert!(t.changed);
        assert_eq!(kinds(&l), vec![Kind::Var, Kind::SimpleStatement]);
        assert_eq!(at(&l, 0).unwrap().nodes(Prop::definitions).len(), 2);
    }

    #[test]
    fn simple_statements_become_one_sequence() {
        let l = list(vec![stmt(call("a")), stmt(call("b")), stmt(call("c"))]);
        let mut t = tb();
        let mut c = new_compressor();
        sequencesize(&l, &mut c, &mut t);
        assert!(t.changed);
        assert_eq!(kinds(&l), vec![Kind::SimpleStatement]);
        let body = at(&l, 0).unwrap().node(Prop::body).unwrap();
        assert!(body.is(Kind::Sequence));
        assert_eq!(body.nodes(Prop::expressions).len(), 3);
    }

    #[test]
    fn sequences_limit_cuts_runs() {
        let l = list(vec![stmt(call("a")), stmt(call("b")), stmt(call("c"))]);
        let mut t = tb();
        let mut c = new_compressor();
        c.sequences_limit = 2;
        sequencesize(&l, &mut c, &mut t);
        assert_eq!(
            kinds(&l),
            vec![Kind::SimpleStatement, Kind::SimpleStatement]
        );
    }

    #[test]
    fn next_and_prev_index_skip_declarations_only() {
        let l = list(vec![
            stmt(call("a")),
            var(&["x"], false),
            var(&["y"], false),
            stmt(call("b")),
        ]);
        assert_eq!(next_index(&l, 0), 3);
        assert_eq!(prev_index(&l, 3), 0);
        assert_eq!(prev_index(&l, 0), -1);
        let l2 = list(vec![var(&["x"], false), var(&["y"], true)]);
        assert_eq!(next_index(&l2, 0), 1);
    }

    #[test]
    fn unreachable_var_keeps_only_the_declaration() {
        let mut out = Vec::new();
        let c = new_compressor();
        extract_from_unreachable_code(&c, &var(&["a", "b"], true), &mut out);
        assert_eq!(out.len(), 1);
        assert!(out[0].is(Kind::Var));
        for d in out[0].nodes(Prop::definitions) {
            assert!(!d.get(Prop::value).truthy());
        }
    }

    #[test]
    fn unreachable_function_becomes_a_var_unless_it_is_the_statement_itself() {
        let name = Node::new(Kind::SymbolDefun, &[(Prop::name, "f".into())]);
        let defun = Node::new(
            Kind::Defun,
            &[
                (Prop::name, name.into()),
                (Prop::argnames, Val::list(Vec::new())),
                (Prop::body, Val::list(Vec::new())),
            ],
        );
        let c = new_compressor();
        let mut out = Vec::new();
        extract_from_unreachable_code(&c, &defun, &mut out);
        assert!(out[0].same(&defun));
        // nested in a block: the declaration is hoisted as a `var f`
        let mut out = Vec::new();
        extract_from_unreachable_code(&c, &block(vec![defun.clone()]), &mut out);
        assert_eq!(out.len(), 1);
        assert!(out[0].is(Kind::Var));
    }

    #[test]
    fn loop_body_is_the_block_of_a_loop_and_the_node_otherwise() {
        let inner = block(vec![]);
        let w = Node::new(Kind::While, &[(Prop::body, inner.clone().into())]);
        assert!(loop_body(Some(&w)).unwrap().same(&inner));
        let w2 = Node::new(Kind::While, &[(Prop::body, stmt(call("a")).into())]);
        assert!(loop_body(Some(&w2)).unwrap().same(&w2));
        let s = stmt(call("a"));
        assert!(loop_body(Some(&s)).unwrap().same(&s));
        assert!(loop_body(None).is_none());
    }

    #[test]
    fn this_and_constants_are_read_only_lhs() {
        assert!(is_lhs_read_only(&Node::new(Kind::This, &[])));
        let c = Node::new(Kind::Number, &[(Prop::value, Val::Num(1.0))]);
        let dot = Node::new(
            Kind::Dot,
            &[(Prop::expression, c.into()), (Prop::property, "x".into())],
        );
        assert!(is_lhs_read_only(&dot));
        let re = Node::new(Kind::RegExp, &[]);
        let dot = Node::new(
            Kind::Dot,
            &[(Prop::expression, re.into()), (Prop::property, "x".into())],
        );
        assert!(!is_lhs_read_only(&dot));
    }

    #[test]
    fn numbers_print_like_javascript() {
        assert_eq!(number_to_string(0.0), "0");
        assert_eq!(number_to_string(-0.0), "0");
        assert_eq!(number_to_string(1.0), "1");
        assert_eq!(number_to_string(1.5), "1.5");
        assert_eq!(number_to_string(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(number_to_string(1e21), "1e+21");
        assert_eq!(number_to_string(1e-7), "1e-7");
        assert_eq!(
            number_to_string(123456789012345680000.0),
            "123456789012345680000"
        );
        assert_eq!(number_to_string(f64::NAN), "NaN");
        assert_eq!(number_to_string(f64::NEG_INFINITY), "-Infinity");
    }

    #[test]
    fn javascript_array_helpers_follow_splice_and_index_rules() {
        let l = list(vec![stmt(call("a")), stmt(call("b"))]);
        set_at(&l, 3, Val::Node(stmt(call("c"))));
        assert_eq!(len(&l), 4);
        assert!(at(&l, 2).is_none());
        splice(&l, 1, 1, vec![Val::Null, Val::Null]);
        assert_eq!(len(&l), 5);
        truncate(&l, 1);
        assert_eq!(len(&l), 1);
        assert!(at_signed(&l, -1).is_none());
    }

    #[test]
    fn unreachable_statements_after_return_are_dropped() {
        let ret = Node::new(Kind::Return, &[(Prop::value, Val::Null)]);
        let l = list(vec![
            stmt(call("a")),
            ret,
            stmt(call("dead")),
            var(&["v"], true),
        ]);
        let mut t = tb();
        let c = new_compressor();
        eliminate_dead_code(&l, &c, &mut t);
        assert!(t.changed);
        // `stmt(call("dead"))` goes, `var v = 1` keeps its declaration
        assert_eq!(
            kinds(&l),
            vec![Kind::SimpleStatement, Kind::Return, Kind::Var]
        );
    }
}
