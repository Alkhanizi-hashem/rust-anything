//! `lib/compress/inline.js`: inlining a function into its call site (`inline_into_call`) and a
//! single-use or constant variable into its reference (`inline_into_symbolref`).
//!
//! Names owned by other slices, as this file calls them: `common::{best_of(&Compressor, &Node, &Node),
//! has_annotation, identifier_atom, is_empty, is_func_expr, is_iife_call, is_reachable(&Node, &[Def]),
//! is_recursive_ref(&V: Visitor, &Def), make_node_from_constant(&Val, &Node), make_sequence(orig,
//! Vec<Node>), retain_top_func(&Node, &Compressor)}`, `evaluate::evaluate(&Node, &Compressor) -> Val`
//! (`Val::Node(node)` when nothing was evaluated), `inference::{contains_this, has_side_effects,
//! is_callee_pure, is_constant_expression -> Val ("f" is a string), may_throw, negate(.., Option<bool>)}`,
//! `optimize` (`compress::optimize`), `symbol_ref::fixed_value` (`index_a` in the end), `crate::size`
//! (through a private `SizeCtx`, as `evaluate.rs` does) and `utils::make_void_0(&Node)`.
//!
//! `inline_into_call` is one JavaScript closure: `can_flatten_body`, `can_inject_args`,
//! `can_inject_vars`, `can_inject_symbols`, `append_var`, `flatten_args`, `flatten_vars` and
//! `flatten_fn` all read `self`, `fn`, `scope`, `in_loop` and `level` of the call. Those are the
//! fields of [`Inl`], and the inner functions are its methods under the same names.
#![allow(clippy::if_same_then_else)]
use super::Compressor;
use super::common::{
    best_of, has_annotation, identifier_atom, is_empty, is_func_expr, is_iife_call, is_reachable,
    is_recursive_ref, make_node_from_constant, make_sequence, make_void_0, retain_top_func, size,
};
use super::compressor_flags::{INLINED, SQUEEZED, UNUSED, has_flag, set_flag};
use super::evaluate::evaluate;
use super::index_a::fixed_value;
use super::inference::{
    contains_this, has_side_effects, is_callee_pure, is_constant_expression, may_throw, negate,
};
use super::optimize;
use crate::fxhash::HashSet;
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::scope::{Def, Fixed, ScopeOptions, SingleUse, def_val};
use crate::transform::{ast_clone, ast_clone_in, make_node};
use crate::val::{List, Val};
use crate::walk::{Ret, Visitor, walk};
use std::rc::Rc;

/// `_PURE`, `_INLINE` and `_NOINLINE` of `ast.js`.
const _PURE: u32 = 0b0000_0001;
const _INLINE: u32 = 0b0000_0010;
const _NOINLINE: u32 = 0b0000_0100;

/// `make_void_0()` without an original node (`make_node` then copies no `start`/`end`).
fn make_void_0_without_orig() -> Node {
    make_node(
        Kind::UnaryPrefix,
        None,
        &[
            (Prop::operator, "void".into()),
            (
                Prop::expression,
                make_node(Kind::Number, None, &[(Prop::value, Val::Num(0.0))]).into(),
            ),
        ],
    )
}

fn mk(kind: Kind, orig: &Node, props: &[(Prop, Val)]) -> Node {
    make_node(kind, Some(orig), props)
}

/// `make_node(Ctor, orig, src)`: every property the class declares is taken from `src`.
fn mk_like(kind: Kind, orig: &Node, src: &Node) -> Node {
    let props: Vec<(Prop, Val)> = kind.props().iter().map(|p| (*p, src.get(*p))).collect();
    make_node(kind, Some(orig), &props)
}

fn list_nodes(node: &Node, p: Prop) -> Vec<Node> {
    node.get(p).node_vec()
}

fn name_of(n: &Node) -> Option<Rc<str>> {
    n.str(Prop::name)
}

fn same_opt(a: Option<&Node>, b: Option<&Node>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.same(b),
        _ => false,
    }
}

/// `compressor.parent(n)` where `n` may be `-1` (the node being visited).
fn parent_signed(compressor: &Compressor, n: isize) -> Option<Node> {
    if n < 0 {
        compressor.self_node()
    } else {
        compressor.parent(n as usize)
    }
}

fn within_array_or_object_literal(compressor: &Compressor) -> bool {
    let mut level = 0;
    while let Some(node) = compressor.parent(level) {
        level += 1;
        if node.is(Kind::Statement) {
            return false;
        }
        if node.is(Kind::Array) || node.is(Kind::ObjectKeyVal) || node.is(Kind::Object) {
            return true;
        }
    }
    false
}

fn scope_encloses_variables_in_this_scope(scope: &Node, pulled_scope: &Node) -> bool {
    let enclosed: Vec<Def> = pulled_scope
        .enclosed()
        .map(|e| e.borrow().clone())
        .unwrap_or_default();
    for enc in enclosed {
        let name = enc.borrow().name.clone();
        if pulled_scope
            .variables()
            .is_some_and(|v| v.borrow().has(&name))
        {
            continue;
        }
        if let Some(looked_up) = scope.find_variable(&name) {
            if Rc::ptr_eq(&looked_up, &enc) {
                continue;
            }
            return true;
        }
    }
    false
}

/// An extra check function for `top_retain` option, compare the length of const identifier
/// and init value length and return true if init value is longer than identifier. for example:
/// ```text
/// // top_retain: ["example"]
/// const example = 100
/// ```
/// it will return false because length of "100" is short than identifier "example".
fn is_const_symbol_short_than_init_value(def: &Def, fixed_value: Option<&Node>) -> bool {
    let d = def.borrow();
    if d.orig.len() == 1
        && let Some(fv) = fixed_value
    {
        let init_value_length = size(fv, None);
        let identifer_length = crate::js::length(&d.name);
        return init_value_length > identifer_length as f64;
    }
    true
}

/// `dont_inline_lambda_in_loop(compressor, maybe_lambda)`: prevent inlining functions into loops,
/// for performance reasons.
fn dont_inline_lambda_in_loop(compressor: &Compressor, maybe_lambda: Option<&Node>) -> bool {
    maybe_lambda.is_some_and(|m| m.is(Kind::Lambda) || m.is(Kind::Class))
        && compressor.is_within_loop()
}

pub fn inline_into_symbolref(self_: &Node, compressor: &mut Compressor) -> Node {
    if compressor.in_computed_key() {
        return self_.clone();
    }

    let parent = compressor.parent(0);
    let Some(def) = self_.definition() else {
        return self_.clone();
    };
    let Some(nearest_scope) = compressor.find_scope() else {
        return self_.clone();
    };
    let mut fixed = fixed_value(self_);
    if let Some(top_retain) = compressor.top_retain.clone()
        && def.borrow().global
        && top_retain(&def)
        // when identifier is in top_retain option dose not mean we can always inline it.
        // if identifier name is longer then init value, we can replace it.
        && is_const_symbol_short_than_init_value(&def, fixed.as_ref())
    {
        // keep it
        let mut d = def.borrow_mut();
        d.fixed = Fixed::False;
        d.single_use = SingleUse::False;
        return self_.clone();
    }

    if dont_inline_lambda_in_loop(compressor, fixed.as_ref()) {
        return self_.clone();
    }

    let self_scope = self_.node(Prop::scope);
    let def_scope = def.borrow().scope.clone();
    let scope_differs = !same_opt(Some(&def_scope), self_scope.as_ref());

    let mut single_use = def.borrow().single_use.truthy()
        && !(parent.as_ref().is_some_and(|p| {
            (p.is(Kind::Call) && is_callee_pure(p, compressor)) || has_annotation(p, _NOINLINE)
        }))
        && !(parent.as_ref().is_some_and(|p| p.is(Kind::Export))
            && fixed
                .as_ref()
                .is_some_and(|f| f.is(Kind::Lambda) && f.get(Prop::name).truthy()));

    if single_use && let Some(f) = &fixed {
        single_use = !has_side_effects(f, compressor) && !may_throw(f, compressor);
    }

    if fixed.as_ref().is_some_and(|f| f.is(Kind::Class)) && scope_differs {
        return self_.clone();
    }

    let is_lambda_or_class = |f: &Option<Node>| {
        f.as_ref()
            .is_some_and(|f| f.is(Kind::Lambda) || f.is(Kind::Class))
    };

    if single_use && is_lambda_or_class(&fixed) {
        let f = fixed.clone().unwrap_or_else(|| self_.clone());
        if retain_top_func(&f, compressor) {
            single_use = false;
        } else if scope_differs
            && (def.borrow().escaped == 1
                || has_flag(&f, INLINED)
                || within_array_or_object_literal(compressor)
                || !compressor.option_bool("reduce_funcs"))
        {
            single_use = false;
        } else if is_recursive_ref(compressor, &def) {
            single_use = false;
        } else if scope_differs
            || def
                .borrow()
                .orig
                .first()
                .is_some_and(|o| o.is(Kind::SymbolFunarg))
        {
            let v = is_constant_expression(&f, self_scope.as_ref());
            single_use = v.truthy();
            if v.as_str() == Some("f") {
                let mut scope = self_scope.clone();
                while let Some(s) = scope {
                    if s.is(Kind::Defun) || is_func_expr(&s) {
                        set_flag(&s, INLINED);
                    }
                    scope = s.parent_scope();
                }
            }
        }
    }

    if single_use && is_lambda_or_class(&fixed) {
        let f = fixed.clone().unwrap_or_else(|| self_.clone());
        let name_recursive = f
            .node(Prop::name)
            .and_then(|n| n.definition())
            .is_some_and(|d| d.borrow().recursive_refs > 0);
        single_use = (!scope_differs
            && !scope_encloses_variables_in_this_scope(&nearest_scope, &f))
            || (parent.as_ref().is_some_and(|p| {
                p.is(Kind::Call) && p.node(Prop::expression).is_some_and(|e| e.same(self_))
            }) && !scope_encloses_variables_in_this_scope(&nearest_scope, &f)
                && !(f.get(Prop::name).truthy() && name_recursive));
    }

    if single_use && let Some(mut f) = fixed.clone() {
        if f.is(Kind::DefClass) {
            set_flag(&f, SQUEEZED);
            f = mk_like(Kind::ClassExpression, &f, &f);
        }
        if f.is(Kind::Defun) {
            set_flag(&f, SQUEEZED);
            f = mk_like(Kind::Function, &f, &f);
        }
        if def.borrow().recursive_refs > 0
            && let Some(fname) = f.node(Prop::name).filter(|n| n.is(Kind::SymbolDefun))
        {
            let defun_def = fname.definition();
            let fname_str = name_of(&fname).unwrap_or_else(|| Rc::from("undefined"));
            let mut lambda_def = f
                .variables()
                .and_then(|v| v.borrow().get(&fname_str).cloned());
            let existing = lambda_def
                .as_ref()
                .and_then(|d| d.borrow().orig.first().cloned());
            if !existing.is_some_and(|n| n.is(Kind::SymbolLambda)) {
                let name = mk_like(Kind::SymbolLambda, &fname, &fname);
                name.set(Prop::scope, Val::Node(f.clone()));
                f.set(Prop::name, Val::Node(name.clone()));
                lambda_def = Some(f.def_function(&name, Val::Undef));
            }
            if let (Some(defun_def), Some(lambda_def)) = (defun_def, lambda_def) {
                walk(&f, |node, _| {
                    if node.is(Kind::SymbolRef)
                        && node
                            .definition()
                            .is_some_and(|d| Rc::ptr_eq(&d, &defun_def))
                    {
                        node.set(Prop::thedef, def_val(&lambda_def));
                        lambda_def.borrow_mut().references.push(node.clone());
                    }
                    Ret::Continue
                });
            }
        }
        if (f.is(Kind::Lambda) || f.is(Kind::Class))
            && !same_opt(f.parent_scope().as_ref(), Some(&nearest_scope))
        {
            f = ast_clone_in(&f, true, compressor.get_toplevel().as_ref());

            nearest_scope.add_child_scope(&f);
        }
        return optimize(&f, compressor);
    }

    // multiple uses
    if let Some(f) = fixed.take() {
        let mut replace: Option<Node> = None;

        if f.is(Kind::This) {
            let d = def.borrow();
            if !d.orig.first().is_some_and(|o| o.is(Kind::SymbolFunarg))
                && d.references
                    .iter()
                    .all(|r| same_opt(Some(&d.scope), r.node(Prop::scope).as_ref()))
            {
                replace = Some(f.clone());
            }
        } else {
            let ev = evaluate(&f, compressor);
            let unchanged = matches!(&ev, Val::Node(n) if n.same(&f));
            if !unchanged
                && (compressor.option_bool("unsafe_regexp") || !matches!(ev, Val::Regex(_)))
            {
                replace = Some(make_node_from_constant(&ev, &f));
            }
        }

        if let Some(replace) = replace {
            let name_length = size(self_, Some(compressor));
            let replace_size = size(&replace, Some(compressor));

            let mut overhead = 0.0;
            if compressor.option_bool("unused") && !compressor.exposed(&def) {
                let d = def.borrow();
                overhead = (name_length + 2.0 + size(&f, Some(compressor)))
                    / ((d.references.len() as i64 - d.assignments) as f64);
            }

            if replace_size <= name_length + overhead {
                return replace;
            }
        }
    }

    self_.clone()
}

/// The variables `inline_into_call`'s inner functions share.
struct Inl<'c> {
    self_: Node,
    fn_: Node,
    scope: Option<Node>,
    /// `in_loop`: `null` or an array of definitions.
    in_loop: Option<Vec<Def>>,
    level: isize,
    compressor: &'c mut Compressor,
}

pub fn inline_into_call(self_: &Node, compressor: &mut Compressor) -> Node {
    if compressor.in_computed_key() {
        return self_.clone();
    }

    let exp = self_.node(Prop::expression);
    let mut fn_: Option<Node> = exp.clone();
    let self_args = list_nodes(self_, Prop::args);
    let simple_args = self_args.iter().all(|arg| !arg.is(Kind::Expansion));

    if compressor.option_bool("reduce_vars")
        && fn_.as_ref().is_some_and(|f| f.is(Kind::SymbolRef))
        && !has_annotation(self_, _NOINLINE)
    {
        let fixed = fn_.as_ref().and_then(fixed_value);

        if fixed
            .as_ref()
            .is_some_and(|f| retain_top_func(f, compressor))
            || (!compressor.toplevel.funcs
                && exp
                    .as_ref()
                    .and_then(|e| e.definition())
                    .is_some_and(|d| d.borrow().global))
        {
            return self_.clone();
        }

        fn_ = fixed;
    }

    if dont_inline_lambda_in_loop(compressor, fn_.as_ref()) && !has_annotation(self_, _INLINE) {
        return self_.clone();
    }

    let is_func = fn_.as_ref().is_some_and(|f| f.is(Kind::Lambda));

    let stat: Option<Node> = if is_func {
        fn_.as_ref()
            .and_then(|f| f.get(Prop::body).node_vec().first().cloned())
    } else {
        None
    };
    let is_regular_func = is_func
        && fn_
            .as_ref()
            .is_some_and(|f| !f.get(Prop::is_generator).truthy() && !f.get(Prop::async_).truthy());
    let can_inline =
        is_regular_func && compressor.option_bool("inline") && !is_callee_pure(self_, compressor);
    if can_inline
        && let Some(stat) = &stat
        && stat.is(Kind::Return)
    {
        let returned = stat.node(Prop::value);
        let constant = returned
            .as_ref()
            .is_none_or(|r| is_constant_expression(r, None).truthy());
        if constant {
            let returned = match returned {
                Some(r) => ast_clone(&r, true),
                None => make_void_0(self_),
            };
            let mut args = self_args.clone();
            args.push(returned);
            let seq = make_sequence(self_, args);
            return optimize(&seq, compressor);
        }

        // optimize identity function
        let argnames = fn_
            .as_ref()
            .map(|f| list_nodes(f, Prop::argnames))
            .unwrap_or_default();
        if argnames.len() == 1
            && argnames[0].is(Kind::SymbolFunarg)
            && self_args.len() < 2
            && !self_args.first().is_some_and(|a| a.is(Kind::Expansion))
            && let Some(returned) = &returned
            && returned.is(Kind::SymbolRef)
            && name_of(returned) == name_of(&argnames[0])
        {
            let replacement = match self_args.first() {
                Some(a) => optimize(a, compressor),
                None => optimize(&make_void_0_without_orig(), compressor),
            };

            if replacement.is(Kind::PropAccess)
                && let Some(parent) = compressor.parent(0)
                && parent.is(Kind::Call)
                && parent.node(Prop::expression).is_some_and(|e| e.same(self_))
            {
                // identity function was being used to remove `this`, like in
                //
                // id(bag.no_this)(...)
                //
                // Replace with a larger but more effish (0, bag.no_this) wrapper.

                return make_sequence(
                    self_,
                    vec![
                        mk(Kind::Number, self_, &[(Prop::value, Val::Num(0.0))]),
                        replacement,
                    ],
                );
            }
            // replace call with first argument or undefined if none passed
            return replacement;
        }
    }

    if can_inline && let Some(f) = fn_.clone() {
        let mut inl = Inl {
            self_: self_.clone(),
            fn_: f,
            scope: None,
            in_loop: None,
            level: -1,
            compressor,
        };
        if let Some(r) = inl.try_flatten(exp.as_ref(), stat.clone(), simple_args) {
            return r;
        }
        // give the borrow back
        let Inl { compressor: c, .. } = inl;
        return inline_into_call_rest(self_, c, fn_, can_inline, is_regular_func);
    }
    inline_into_call_rest(self_, compressor, fn_, can_inline, is_regular_func)
}

/// The part of `inline_into_call` after the flattening attempt.
fn inline_into_call_rest(
    self_: &Node,
    compressor: &mut Compressor,
    fn_: Option<Node>,
    can_inline: bool,
    is_regular_func: bool,
) -> Node {
    let self_args = list_nodes(self_, Prop::args);
    if can_inline
        && has_annotation(self_, _INLINE)
        && let Some(f) = fn_
    {
        set_flag(&f, SQUEEZED);
        let kind = if f.kind() == Kind::Defun {
            Kind::Function
        } else {
            f.kind()
        };
        let f = mk_like(kind, &f, &f);
        let f = ast_clone(&f, true);
        // JS throws "Invalid toplevel scope" for a compressor without a toplevel: it always has one.
        let _ = f.figure_out_scope(
            &ScopeOptions::default(),
            compressor.find_scope().as_ref(),
            compressor.get_toplevel().as_ref(),
        );

        let call = mk(
            Kind::Call,
            self_,
            &[
                (Prop::expression, f.into()),
                (Prop::args, self_.get(Prop::args)),
            ],
        );
        return optimize(&call, compressor);
    }

    let can_drop_this_call = is_regular_func
        && compressor.option_bool("side_effects")
        && fn_.as_ref().is_some_and(|f| {
            f.get(Prop::body)
                .node_vec()
                .iter()
                .all(|s| is_empty(Some(s)))
        });
    if can_drop_this_call {
        let mut args = self_args;
        args.push(make_void_0(self_));
        let seq = make_sequence(self_, args);
        return optimize(&seq, compressor);
    }

    if compressor.option_bool("negate_iife")
        && compressor
            .parent(0)
            .is_some_and(|p| p.is(Kind::SimpleStatement))
        && is_iife_call(self_)
    {
        return negate(self_, compressor, Some(true));
    }

    let ev = evaluate(self_, compressor);
    if !matches!(&ev, Val::Node(n) if n.same(self_)) {
        let node = make_node_from_constant(&ev, self_);
        let ev = optimize(&node, compressor);
        return best_of(compressor, &ev, self_);
    }

    self_.clone()
}

impl Inl<'_> {
    /// The `if (can_inline) { ... }` block: `Some(result)` when the call is flattened.
    fn try_flatten(
        &mut self,
        exp: Option<&Node>,
        stat: Option<Node>,
        simple_args: bool,
    ) -> Option<Node> {
        let fn_ = self.fn_.clone();
        if !(simple_args
            && !fn_.get(Prop::uses_arguments).truthy()
            && !self.compressor.parent(0).is_some_and(|p| p.is(Kind::Class))
            && !(fn_.get(Prop::name).truthy() && fn_.is(Kind::Function)))
        {
            return None;
        }
        let returned_value = self.can_flatten_body(stat)?;
        let ok = same_opt(exp, Some(&fn_))
            || has_annotation(&self.self_, _INLINE)
            || (self.compressor.option_bool("unused") && {
                let def = exp.and_then(|e| e.definition());
                def.is_some_and(|def| {
                    def.borrow().references.len() == 1
                        && !is_recursive_ref(&*self.compressor, &def)
                        && is_constant_expression(
                            &fn_,
                            exp.and_then(|e| e.node(Prop::scope)).as_ref(),
                        )
                        .truthy()
                })
            });
        if !ok {
            return None;
        }
        if has_annotation(&self.self_, _PURE | _NOINLINE) {
            return None;
        }
        if contains_this(&fn_) {
            return None;
        }
        if !self.can_inject_symbols() {
            return None;
        }
        let nearest_scope = self.compressor.find_scope()?;
        if scope_encloses_variables_in_this_scope(&nearest_scope, &fn_) {
            return None;
        }
        if self.in_default_assign() {
            return None;
        }
        if self.scope.as_ref().is_some_and(|s| s.is(Kind::Class)) {
            return None;
        }
        set_flag(&fn_, SQUEEZED);
        nearest_scope.add_child_scope(&fn_);
        let exprs = self.flatten_fn(returned_value);
        let seq = make_sequence(&self.self_, exprs);
        Some(optimize(&seq, self.compressor))
    }

    /// `in_default_assign()`: due to the fact function parameters have their own scope
    /// which can't use `var something` in the function body within,
    /// we simply don't inline into DefaultAssign.
    fn in_default_assign(&self) -> bool {
        let mut i = 0;
        while let Some(p) = self.compressor.parent(i) {
            i += 1;
            if p.is(Kind::DefaultAssign) {
                return true;
            }
            if p.is(Kind::Block) {
                break;
            }
        }
        false
    }

    /// `return_value(stat)`.
    fn return_value(&self, stat: Option<&Node>) -> Option<Node> {
        let Some(stat) = stat else {
            return Some(make_void_0(&self.self_));
        };
        if stat.is(Kind::Return) {
            return match stat.node(Prop::value) {
                None => Some(make_void_0(&self.self_)),
                Some(v) => Some(ast_clone(&v, true)),
            };
        }
        if stat.is(Kind::SimpleStatement) {
            let expr = stat.node(Prop::body).map(|b| ast_clone(&b, true));
            return Some(mk(
                Kind::UnaryPrefix,
                stat,
                &[
                    (Prop::operator, "void".into()),
                    (Prop::expression, Val::from(expr)),
                ],
            ));
        }
        None
    }

    /// `can_flatten_body(stat)`: `None` is `false`/`undefined`.
    fn can_flatten_body(&self, stat: Option<Node>) -> Option<Node> {
        let body = list_nodes(&self.fn_, Prop::body);
        let len = body.len();
        if self.compressor.option_num("inline") < 3.0 {
            return if len == 1 {
                self.return_value(stat.as_ref())
            } else {
                None
            };
        }
        let mut stat: Option<Node> = None;
        for line in &body {
            if line.is(Kind::Var) {
                if stat.is_some()
                    && !list_nodes(line, Prop::definitions)
                        .iter()
                        .all(|var_def| !var_def.get(Prop::value).truthy())
                {
                    return None;
                }
            } else if stat.is_some() {
                return None;
            } else if !line.is(Kind::EmptyStatement) {
                stat = Some(line.clone());
            }
        }
        self.return_value(stat.as_ref())
    }

    fn can_inject_args(&mut self, block_scoped: &HashSet<Rc<str>>, safe_to_inject: bool) -> bool {
        for arg in list_nodes(&self.fn_, Prop::argnames) {
            if arg.is(Kind::DefaultAssign) {
                if arg.node(Prop::left).is_some_and(|l| has_flag(&l, UNUSED)) {
                    continue;
                }
                return false;
            }
            if arg.is(Kind::Destructuring) {
                return false;
            }
            if arg.is(Kind::Expansion) {
                if arg
                    .node(Prop::expression)
                    .is_some_and(|e| has_flag(&e, UNUSED))
                {
                    continue;
                }
                return false;
            }
            if has_flag(&arg, UNUSED) {
                continue;
            }
            let name = name_of(&arg).unwrap_or_else(|| Rc::from("undefined"));
            if !safe_to_inject
                || block_scoped.contains(&name)
                || identifier_atom(&name)
                || self
                    .scope
                    .as_ref()
                    .is_some_and(|s| s.conflicting_def(&name))
            {
                return false;
            }
            if let (Some(in_loop), Some(def)) = (self.in_loop.as_mut(), arg.definition()) {
                in_loop.push(def);
            }
        }
        true
    }

    fn can_inject_vars(&mut self, block_scoped: &HashSet<Rc<str>>, safe_to_inject: bool) -> bool {
        for stat in list_nodes(&self.fn_, Prop::body) {
            if !stat.is(Kind::Var) {
                continue;
            }
            if !safe_to_inject {
                return false;
            }
            for var_def in list_nodes(&stat, Prop::definitions).iter().rev() {
                let Some(name) = var_def.node(Prop::name) else {
                    return false;
                };
                if name.is(Kind::Destructuring) {
                    return false;
                }
                let n = name_of(&name).unwrap_or_else(|| Rc::from("undefined"));
                if block_scoped.contains(&n)
                    || identifier_atom(&n)
                    || self.scope.as_ref().is_some_and(|s| s.conflicting_def(&n))
                {
                    return false;
                }
                if let (Some(in_loop), Some(def)) = (self.in_loop.as_mut(), name.definition()) {
                    in_loop.push(def);
                }
            }
        }
        true
    }

    fn can_inject_symbols(&mut self) -> bool {
        let mut block_scoped: HashSet<Rc<str>> = HashSet::default();
        let scope = loop {
            self.level += 1;
            let Some(scope) = self.compressor.parent(self.level as usize) else {
                // JS reads `scope.is_block_scope()` of `undefined` here: it cannot be reached,
                // every call is inside a toplevel.
                return false;
            };
            if scope.is_block_scope()
                && let Some(bs) = scope.node(Prop::block_scope)
                && let Some(vars) = bs.variables()
            {
                for v in vars.borrow().values() {
                    block_scoped.insert(v.borrow().name.clone());
                }
            }
            if scope.is(Kind::Catch) {
                // TODO can we delete? AST_Catch is a block scope.
                if let Some(n) = scope.node(Prop::argname).and_then(|a| name_of(&a)) {
                    block_scoped.insert(n);
                }
            } else if scope.is(Kind::IterationStatement) {
                self.in_loop = Some(Vec::new());
            } else if scope.is(Kind::SymbolRef)
                && fixed_value(&scope).is_some_and(|f| f.is(Kind::Scope))
            {
                return false;
            }
            if scope.is(Kind::Scope) {
                break scope;
            }
        };
        self.scope = Some(scope.clone());

        let safe_to_inject = !scope.is(Kind::Toplevel) || self.compressor.toplevel.vars;
        let inline = self.compressor.option_num("inline");
        if !self.can_inject_vars(&block_scoped, inline >= 3.0 && safe_to_inject) {
            return false;
        }
        if !self.can_inject_args(&block_scoped, inline >= 2.0 && safe_to_inject) {
            return false;
        }
        match &self.in_loop {
            None => true,
            Some(d) => d.is_empty() || !is_reachable(&self.fn_, d),
        }
    }

    fn append_var(
        &mut self,
        decls: &mut Vec<Node>,
        expressions: &mut Vec<Node>,
        name: &Node,
        value: Option<Node>,
    ) {
        let Some(def) = name.definition() else {
            return;
        };
        let Some(scope) = self.scope.clone() else {
            return;
        };
        let nm = name_of(name).unwrap_or_else(|| Rc::from("undefined"));

        // Name already exists, only when a function argument had the same name
        let already_appended = scope.variables().is_some_and(|v| v.borrow().has(&nm));
        if !already_appended {
            if let Some(v) = scope.variables() {
                v.borrow_mut().set(nm.clone(), def.clone());
            }
            if let Some(e) = scope.enclosed() {
                e.borrow_mut().push(def.clone());
            }
            decls.push(mk(
                Kind::VarDef,
                name,
                &[(Prop::name, name.clone().into()), (Prop::value, Val::Null)],
            ));
        }

        let sym = mk_like(Kind::SymbolRef, name, name);
        def.borrow_mut().references.push(sym.clone());
        if let Some(value) = value {
            expressions.push(mk(
                Kind::Assign,
                &self.self_,
                &[
                    (Prop::operator, "=".into()),
                    (Prop::logical, Val::Bool(false)),
                    (Prop::left, sym.into()),
                    (Prop::right, ast_clone(&value, false).into()),
                ],
            ));
        }
    }

    fn flatten_args(&mut self, decls: &mut Vec<Node>, expressions: &mut Vec<Node>) {
        let argnames = list_nodes(&self.fn_, Prop::argnames);
        let args = list_nodes(&self.self_, Prop::args);
        let len = argnames.len();
        let mut i = args.len();
        while i > len {
            i -= 1;
            expressions.push(args[i].clone());
        }
        i = len;
        while i > 0 {
            i -= 1;
            let name = &argnames[i];
            let mut value = args.get(i).cloned();
            let nm = name_of(name).filter(|n| !n.is_empty());
            if has_flag(name, UNUSED)
                || nm.is_none()
                || nm
                    .as_ref()
                    .is_some_and(|n| self.scope.as_ref().is_some_and(|s| s.conflicting_def(n)))
            {
                if let Some(v) = value {
                    expressions.push(v);
                }
            } else {
                let symbol = mk_like(Kind::SymbolVar, name, name);
                if let Some(d) = name.definition() {
                    d.borrow_mut().orig.push(symbol.clone());
                }
                if value.is_none() && self.in_loop.is_some() {
                    value = Some(make_void_0(&self.self_));
                }
                self.append_var(decls, expressions, &symbol, value);
            }
        }
        decls.reverse();
        expressions.reverse();
    }

    fn flatten_vars(&mut self, decls: &mut Vec<Node>, expressions: &mut Vec<Node>) {
        let mut pos = expressions.len();
        for stat in list_nodes(&self.fn_, Prop::body) {
            if !stat.is(Kind::Var) {
                continue;
            }
            for var_def in list_nodes(&stat, Prop::definitions) {
                let Some(name) = var_def.node(Prop::name) else {
                    continue;
                };
                self.append_var(decls, expressions, &name, var_def.node(Prop::value));
                let nm = name_of(&name);
                if self.in_loop.is_some()
                    && list_nodes(&self.fn_, Prop::argnames)
                        .iter()
                        .all(|argname| name_of(argname) != nm)
                {
                    let def = nm.as_ref().and_then(|n| {
                        self.fn_
                            .variables()
                            .and_then(|v| v.borrow().get(n).cloned())
                    });
                    let sym = mk_like(Kind::SymbolRef, &name, &name);
                    if let Some(def) = def {
                        def.borrow_mut().references.push(sym.clone());
                    }
                    expressions.insert(
                        pos,
                        mk(
                            Kind::Assign,
                            &var_def,
                            &[
                                (Prop::operator, "=".into()),
                                (Prop::logical, Val::Bool(false)),
                                (Prop::left, sym.into()),
                                (Prop::right, make_void_0(&name).into()),
                            ],
                        ),
                    );
                    pos += 1;
                }
            }
        }
    }

    fn flatten_fn(&mut self, returned_value: Node) -> Vec<Node> {
        let mut decls = Vec::new();
        let mut expressions = Vec::new();
        self.flatten_args(&mut decls, &mut expressions);
        self.flatten_vars(&mut decls, &mut expressions);
        expressions.push(returned_value);

        if !decls.is_empty()
            && let Some(scope) = &self.scope
            && let Some(body) = scope.get(Prop::body).as_list()
        {
            let target = parent_signed(self.compressor, self.level - 1);
            let i = target
                .and_then(|t| {
                    body.borrow()
                        .iter()
                        .position(|v| matches!(v, Val::Node(n) if n.same(&t)))
                })
                .map_or(0, |p| p + 1);
            let var = mk(
                Kind::Var,
                &self.fn_,
                &[(Prop::definitions, Val::nodes(decls))],
            );
            list_splice_insert(&body, i, Val::Node(var));
        }

        expressions.iter().map(|e| ast_clone(e, true)).collect()
    }
}

/// `body.splice(i, 0, item)`.
fn list_splice_insert(l: &List, i: usize, item: Val) {
    let mut b = l.borrow_mut();
    let i = i.min(b.len());
    b.insert(i, item);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_compressor() -> Compressor {
        Compressor::new(&crate::compress::Options::new(), Default::default())
            .expect("default options")
    }

    fn push_all(c: &mut Compressor, nodes: &[&Node]) {
        for n in nodes {
            c.push(n);
        }
    }

    #[test]
    fn an_array_or_object_literal_above_the_node_is_found_until_a_statement() {
        let arr = Node::new(Kind::Array, &[]);
        let call = Node::new(Kind::Call, &[]);
        let mut c = new_compressor();
        push_all(&mut c, &[&arr, &call]);
        assert!(within_array_or_object_literal(&c));

        let stmt = Node::new(Kind::SimpleStatement, &[]);
        let mut c = new_compressor();
        push_all(&mut c, &[&arr, &stmt, &call]);
        assert!(!within_array_or_object_literal(&c));
    }

    #[test]
    fn lambdas_and_classes_are_not_inlined_into_loops() {
        let f = Node::new(Kind::Function, &[]);
        let k = Node::new(Kind::ClassExpression, &[]);
        let n = Node::new(Kind::Number, &[]);
        let wl = Node::new(Kind::While, &[]);
        let me = Node::new(Kind::Call, &[]);
        let mut c = new_compressor();
        push_all(&mut c, &[&wl, &me]);
        assert!(dont_inline_lambda_in_loop(&c, Some(&f)));
        assert!(dont_inline_lambda_in_loop(&c, Some(&k)));
        assert!(!dont_inline_lambda_in_loop(&c, Some(&n)));
        assert!(!dont_inline_lambda_in_loop(&c, None));
        let mut outside = new_compressor();
        push_all(&mut outside, &[&me]);
        assert!(!dont_inline_lambda_in_loop(&outside, Some(&f)));
    }

    #[test]
    fn parent_minus_one_is_the_node_being_visited() {
        let a = Node::new(Kind::Block, &[]);
        let b = Node::new(Kind::Call, &[]);
        let mut c = new_compressor();
        push_all(&mut c, &[&a, &b]);
        assert!(parent_signed(&c, -1).unwrap().same(&b));
        assert!(parent_signed(&c, 0).unwrap().same(&a));
        assert!(parent_signed(&c, 1).is_none());
    }

    #[test]
    fn splice_insert_clamps_the_position() {
        let l = Val::list(vec![Val::Null, Val::Null]).as_list().unwrap();
        list_splice_insert(&l, 1, Val::Bool(true));
        list_splice_insert(&l, 99, Val::Bool(false));
        let v = l.borrow();
        assert_eq!(v.len(), 4);
        assert!(matches!(v[1], Val::Bool(true)));
        assert!(matches!(v[3], Val::Bool(false)));
    }
}
