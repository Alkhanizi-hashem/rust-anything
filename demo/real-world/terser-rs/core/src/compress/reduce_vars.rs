//! `lib/compress/reduce-vars.js`: basic flow analysis of variables, in execution order. It fills
//! `SymbolDef.{fixed, single_use, escaped, recursive_refs, direct_access, chained, assignments,
//! references}` for the optimizers that run afterwards.
//!
//! # The walker
//!
//! In Terser the `preparation` walker of `AST_Toplevel.reset_opt_flags` carries `safe_ids` (a chain of
//! objects linked by `Object.create`), `in_loop`, `loop_ids` and `defs_to_safe_ids` as ad-hoc
//! properties. Here they are [`ReduceVarsState`], the `user` state of the `TreeWalker` that
//! `index_a::reset_opt_flags` builds (`TreeWalker<'_, ReduceVarsState>`); [`reduce_vars`] is
//! `node.reduce_vars(tw, descend, compressor)`.
//!
//! `safe_ids` is a prototype chain in JavaScript: a read sees the innermost layer that has the
//! key, `HOP` sees only the innermost layer, `push` makes a layer and `pop` drops it, and
//! `defs_to_safe_ids` keeps a *layer* to write into later. [`SafeIds`] is that chain of layers.
use super::Compressor;
use super::common::make_void_0;
use super::common::{has_break_or_continue, is_recursive_ref, read_property};
use super::compressor_flags::{INLINED, clear_flag};
use super::evaluate::is_constant;
use super::inference::{is_constant_expression, is_lhs, is_modified, lazy_op as lazy_op_has};
use crate::fxhash::{HashMap, HashSet};
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::scope::{Def, Fixed, SingleUse};
use crate::transform::make_node;
use crate::val::Val;
use crate::walk::{Descend, Ret, TreeWalker, Visitor, walk, walk_body, walk_parent};
use std::cell::RefCell;
use std::rc::Rc;

/// One object of the `safe_ids` prototype chain.
pub struct SafeIds {
    map: RefCell<HashMap<u64, bool>>,
    parent: Option<Rc<SafeIds>>,
}

impl SafeIds {
    /// `Object.create(null)`.
    pub fn root() -> Rc<SafeIds> {
        Rc::new(SafeIds {
            map: RefCell::new(HashMap::default()),
            parent: None,
        })
    }
    /// `Object.create(parent)`.
    fn child(parent: &Rc<SafeIds>) -> Rc<SafeIds> {
        Rc::new(SafeIds {
            map: RefCell::new(HashMap::default()),
            parent: Some(parent.clone()),
        })
    }
    /// `safe_ids[id]` (truthiness; absent is `undefined`).
    fn get(&self, id: u64) -> bool {
        let mut cur = Some(self);
        while let Some(c) = cur {
            if let Some(v) = c.map.borrow().get(&id) {
                return *v;
            }
            cur = c.parent.as_deref();
        }
        false
    }
    /// `HOP(safe_ids, id)`.
    fn has_own(&self, id: u64) -> bool {
        self.map.borrow().contains_key(&id)
    }
    /// `safe_ids[id] = v`.
    fn set(&self, id: u64, v: bool) {
        self.map.borrow_mut().insert(id, v);
    }
}

/// The properties `reset_opt_flags` hangs on its `preparation` walker (`tw.user` of the
/// `TreeWalker`): `safe_ids`, `in_loop`, `loop_ids`, `defs_to_safe_ids`.
pub struct ReduceVarsState {
    /// `preparation.safe_ids = Object.create(null)`.
    pub safe_ids: Rc<SafeIds>,
    /// `preparation.in_loop = null`.
    pub in_loop: Option<Node>,
    /// `loop_ids`: def id to the loop it was defined in (`null` outside loops).
    pub loop_ids: HashMap<u64, Option<Node>>,
    pub defs_to_safe_ids: HashMap<u64, Rc<SafeIds>>,
}

impl Default for ReduceVarsState {
    fn default() -> ReduceVarsState {
        ReduceVarsState {
            safe_ids: SafeIds::root(),
            in_loop: None,
            loop_ids: HashMap::default(),
            defs_to_safe_ids: HashMap::default(),
        }
    }
}

impl ReduceVarsState {
    /// `tw.user.loop_ids.get(id) === tw.user.in_loop`.
    fn loop_id_is_current(&self, id: u64) -> bool {
        match self.loop_ids.get(&id) {
            Some(l) => same_opt(l.as_ref(), self.in_loop.as_ref()),
            None => false,
        }
    }
}

/// The preparation walker.
type Tw<'a> = TreeWalker<'a, ReduceVarsState>;

fn same_opt(a: Option<&Node>, b: Option<&Node>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.same(b),
        _ => false,
    }
}

// ---------------------------------------------------------------------------------------------

/// `node.reduce_vars(tw, descend, compressor)`: the nearest class with a definition wins; `Ret::Skip` is
/// JavaScript's `true` (do not walk the children again).
pub fn reduce_vars(
    node: &Node,
    tw: &mut Tw<'_>,
    descend: Descend<'_>,
    compressor: &Compressor,
) -> Ret {
    Ret::from(reduce_vars_impl(node, tw, descend, compressor))
}

fn reduce_vars_impl(
    node: &Node,
    tw: &mut Tw<'_>,
    descend: Descend<'_>,
    compressor: &Compressor,
) -> bool {
    for k in node.kind().chain() {
        match k {
            Kind::Accessor => {
                push_safe(tw);
                reset_variables(tw, compressor, node);
                descend.call(tw);
                pop_safe(tw);
                return true;
            }
            Kind::Assign => return reduce_assign(node, tw, compressor),
            Kind::Binary => {
                if !lazy_op_has(node.str(Prop::operator).as_deref().unwrap_or("")) {
                    return false;
                }
                walk_prop(node, Prop::left, tw);
                push_safe(tw);
                walk_prop(node, Prop::right, tw);
                pop_safe(tw);
                return true;
            }
            Kind::Case => {
                push_safe(tw);
                walk_prop(node, Prop::expression, tw);
                pop_safe(tw);
                push_safe(tw);
                walk_body(node, tw);
                pop_safe(tw);
                return true;
            }
            Kind::Class => {
                clear_flag(node, INLINED);
                push_safe(tw);
                descend.call(tw);
                pop_safe(tw);
                return true;
            }
            Kind::Block | Kind::ClassStaticBlock => {
                reset_block_variables(compressor, node);
                return false;
            }
            Kind::Conditional => {
                walk_prop(node, Prop::condition, tw);
                push_safe(tw);
                walk_prop(node, Prop::consequent, tw);
                pop_safe(tw);
                push_safe(tw);
                walk_prop(node, Prop::alternative, tw);
                pop_safe(tw);
                return true;
            }
            Kind::Chain => {
                // Chains' conditions apply left-to-right, cumulatively: calls and property accesses
                // push when optional and never pop; everything is popped here.
                let safe_ids = tw.user.safe_ids.clone();
                descend.call(tw);
                tw.user.safe_ids = safe_ids;
                return true;
            }
            Kind::Call => {
                walk_prop(node, Prop::expression, tw);
                if node.flag(Prop::optional) {
                    // Never pop -- it's popped at AST_Chain above
                    push_safe(tw);
                }
                for arg in node.nodes(Prop::args) {
                    arg.walk(tw);
                }
                return true;
            }
            Kind::PropAccess => {
                if !node.flag(Prop::optional) {
                    return false;
                }
                walk_prop(node, Prop::expression, tw);
                // Never pop -- it's popped at AST_Chain above
                push_safe(tw);
                if let Some(p) = node.node(Prop::property) {
                    p.walk(tw);
                }
                return true;
            }
            Kind::Default => {
                push_safe(tw);
                descend.call(tw);
                pop_safe(tw);
                return true;
            }
            Kind::Lambda => return mark_lambda(node, tw, descend, compressor),
            Kind::Do => {
                reset_block_variables(compressor, node);
                let saved_loop = tw.user.in_loop.take();
                tw.user.in_loop = Some(node.clone());
                push_safe(tw);
                walk_prop(node, Prop::body, tw);
                if has_break_or_continue(node, None) {
                    pop_safe(tw);
                    push_safe(tw);
                }
                walk_prop(node, Prop::condition, tw);
                pop_safe(tw);
                tw.user.in_loop = saved_loop;
                return true;
            }
            Kind::For => {
                reset_block_variables(compressor, node);
                walk_prop(node, Prop::init, tw);
                let saved_loop = tw.user.in_loop.take();
                tw.user.in_loop = Some(node.clone());
                push_safe(tw);
                walk_prop(node, Prop::condition, tw);
                walk_prop(node, Prop::body, tw);
                if node.node(Prop::step).is_some() {
                    if has_break_or_continue(node, None) {
                        pop_safe(tw);
                        push_safe(tw);
                    }
                    walk_prop(node, Prop::step, tw);
                }
                pop_safe(tw);
                tw.user.in_loop = saved_loop;
                return true;
            }
            Kind::ForIn => {
                reset_block_variables(compressor, node);
                if let Some(init) = node.node(Prop::init) {
                    suppress(&init);
                }
                walk_prop(node, Prop::object, tw);
                let saved_loop = tw.user.in_loop.take();
                tw.user.in_loop = Some(node.clone());
                push_safe(tw);
                walk_prop(node, Prop::body, tw);
                pop_safe(tw);
                tw.user.in_loop = saved_loop;
                return true;
            }
            Kind::If => {
                walk_prop(node, Prop::condition, tw);
                push_safe(tw);
                walk_prop(node, Prop::body, tw);
                pop_safe(tw);
                if node.node(Prop::alternative).is_some() {
                    push_safe(tw);
                    walk_prop(node, Prop::alternative, tw);
                    pop_safe(tw);
                }
                return true;
            }
            Kind::LabeledStatement => {
                push_safe(tw);
                walk_prop(node, Prop::body, tw);
                pop_safe(tw);
                return true;
            }
            Kind::SymbolCatch => {
                if let Some(d) = node.definition() {
                    d.borrow_mut().fixed = Fixed::False;
                }
                return false;
            }
            Kind::SymbolRef => return reduce_symbol_ref(node, tw, compressor),
            Kind::Toplevel => {
                let globals: Vec<Def> = node
                    .globals()
                    .map(|g| g.borrow().values().cloned().collect())
                    .unwrap_or_default();
                for def in &globals {
                    reset_def(compressor, def);
                }
                reset_variables(tw, compressor, node);
                descend.call(tw);
                handle_defined_after_hoist(node);
                return true;
            }
            Kind::Try => {
                reset_block_variables(compressor, node);
                push_safe(tw);
                walk_prop(node, Prop::body, tw);
                pop_safe(tw);
                if node.node(Prop::bcatch).is_some() {
                    push_safe(tw);
                    walk_prop(node, Prop::bcatch, tw);
                    pop_safe(tw);
                }
                walk_prop(node, Prop::bfinally, tw);
                return true;
            }
            Kind::Unary => return reduce_unary(node, tw),
            Kind::VarDef => return reduce_var_def(node, tw, descend),
            Kind::UsingDef => {
                if let Some(name) = node.node(Prop::name) {
                    suppress(&name);
                }
                return false;
            }
            Kind::While => {
                reset_block_variables(compressor, node);
                let saved_loop = tw.user.in_loop.take();
                tw.user.in_loop = Some(node.clone());
                push_safe(tw);
                descend.call(tw);
                pop_safe(tw);
                tw.user.in_loop = saved_loop;
                return true;
            }
            _ => {}
        }
    }
    false
}

/// `this.<prop>.walk(tw)` (nothing when the property is empty).
fn walk_prop(node: &Node, p: Prop, tw: &mut Tw<'_>) {
    if let Some(n) = node.node(p) {
        n.walk(tw);
    }
}

// ---------------------------------------------------------------------------------------------
// helpers

/// `reset_def(compressor, def)`: clear definition properties.
pub fn reset_def(compressor: &Compressor, def: &Def) {
    let (pinned, funarg_with_arguments, is_const) = {
        let d = def.borrow();
        let first = d.orig.first();
        (
            d.scope.pinned(),
            first.is_some_and(|o| o.is(Kind::SymbolFunarg))
                && d.scope.get(Prop::uses_arguments).truthy(),
            first.is_some_and(|o| o.is(Kind::SymbolConst)),
        )
    };
    let fixed = if pinned || funarg_with_arguments {
        Fixed::False
    } else if is_const || !compressor.exposed(def) {
        Fixed::from_val(&def.borrow().init)
    } else {
        Fixed::False
    };
    let mut d = def.borrow_mut();
    d.assignments = 0;
    d.chained = false;
    d.direct_access = false;
    d.escaped = 0;
    d.recursive_refs = 0;
    d.references = Vec::new();
    d.single_use = SingleUse::Undefined;
    d.fixed = fixed;
}

fn reset_variables(tw: &mut Tw<'_>, compressor: &Compressor, node: &Node) {
    let defs: Vec<Def> = node
        .variables()
        .map(|v| v.borrow().values().cloned().collect())
        .unwrap_or_default();
    for def in defs {
        reset_def(compressor, &def);
        let (id, fixed_null, fixed_truthy) = {
            let d = def.borrow();
            (d.id, matches!(d.fixed, Fixed::Null), d.fixed.truthy())
        };
        if fixed_null {
            tw.user
                .defs_to_safe_ids
                .insert(id, tw.user.safe_ids.clone());
            mark(tw, &def, true);
        } else if fixed_truthy {
            tw.user.loop_ids.insert(id, tw.user.in_loop.clone());
            mark(tw, &def, true);
        }
    }
}

fn reset_block_variables(compressor: &Compressor, node: &Node) {
    if let Some(bs) = node.node(Prop::block_scope)
        && let Some(vars) = bs.variables()
    {
        let defs: Vec<Def> = vars.borrow().values().cloned().collect();
        for def in defs {
            reset_def(compressor, &def);
        }
    }
}

/// `push(tw)`.
fn push_safe(tw: &mut Tw<'_>) {
    tw.user.safe_ids = SafeIds::child(&tw.user.safe_ids);
}

/// `pop(tw)`.
fn pop_safe(tw: &mut Tw<'_>) {
    if let Some(p) = tw.user.safe_ids.parent.clone() {
        tw.user.safe_ids = p;
    }
}

/// `mark(tw, def, safe)`.
fn mark(tw: &Tw<'_>, def: &Def, safe: bool) {
    tw.user.safe_ids.set(def.borrow().id, safe);
}

/// The value of `def.fixed` when it is a node or a function returning one (`fixed_value()`).
pub fn def_fixed_value(def: &Def) -> Option<Node> {
    let fixed = def.borrow().fixed.clone();
    match fixed {
        Fixed::Node(n) => Some(n),
        Fixed::Func(f) => f(),
        _ => None,
    }
}

fn safe_to_read(tw: &Tw<'_>, def: &Def) -> bool {
    if def.borrow().single_use == SingleUse::M {
        return false;
    }
    let id = def.borrow().id;
    if tw.user.safe_ids.get(id) {
        let fixed_nullish = matches!(def.borrow().fixed, Fixed::Null | Fixed::Undefined);
        if fixed_nullish {
            let orig = def.borrow().orig.first().cloned();
            if let Some(orig) = &orig {
                if orig.is(Kind::SymbolFunarg)
                    || orig.str(Prop::name).as_deref() == Some("arguments")
                {
                    return false;
                }
                def.borrow_mut().fixed = Fixed::Node(make_void_0(orig));
            }
        }
        return true;
    }
    matches!(&def.borrow().fixed, Fixed::Node(n) if n.is(Kind::Defun))
}

/// `safe_to_assign(tw, def, scope, value)`: `value` is `None` where the JavaScript passes `true`.
fn safe_to_assign(tw: &mut Tw<'_>, def: &Def, scope: Option<&Node>, value: Option<&Node>) -> bool {
    if matches!(def.borrow().fixed, Fixed::Undefined) {
        return true;
    }
    let id = def.borrow().id;
    if matches!(def.borrow().fixed, Fixed::Null)
        && let Some(def_safe_ids) = tw.user.defs_to_safe_ids.get(&id).cloned()
    {
        def_safe_ids.set(id, false);
        tw.user.defs_to_safe_ids.remove(&id);
        return true;
    }
    if !tw.user.safe_ids.has_own(id) {
        return false;
    }
    if !safe_to_read(tw, def) {
        return false;
    }
    if matches!(def.borrow().fixed, Fixed::False) {
        return false;
    }
    let fixed_not_null = !matches!(def.borrow().fixed, Fixed::Null | Fixed::Undefined);
    // `value` is always truthy at the call sites (a node, or `true`)
    if fixed_not_null {
        let d = def.borrow();
        if d.references.len() as i64 > d.assignments {
            return false;
        }
    }
    let fixed_defun = match &def.borrow().fixed {
        Fixed::Node(n) if n.is(Kind::Defun) => Some(n.clone()),
        _ => None,
    };
    if let Some(defun) = fixed_defun {
        return value.is_some() && same_opt(defun.parent_scope().as_ref(), scope);
    }
    def.borrow().orig.iter().all(|sym| {
        !(sym.is(Kind::SymbolConst) || sym.is(Kind::SymbolDefun) || sym.is(Kind::SymbolLambda))
    })
}

/// `ref_once(tw, compressor, def)`.
fn ref_once(tw: &Tw<'_>, compressor: &Compressor, def: &Def) -> bool {
    let d = def.borrow();
    compressor.option_bool("unused")
        && !d.scope.pinned()
        && d.references.len() as i64 - d.recursive_refs == 1
        && tw.user.loop_id_is_current(d.id)
}

fn is_immutable(value: Option<&Node>) -> bool {
    match value {
        None => false,
        Some(v) => is_constant(v) || v.is(Kind::Lambda) || v.is(Kind::This),
    }
}

/// `node === parent.<p>`.
fn is_prop(parent: &Node, p: Prop, node: &Node) -> bool {
    parent.get(p).as_node().is_some_and(|x| x.same(node))
}

/// A definition "escapes" when its value can leave the point of use.
/// Example: `a = b || c`: "b" and "c" are escaping, because they're going into "a".
///
/// `def.escaped` is != 0 when it escapes. When greater than 1, it means that N chained properties
/// will be read off of that def before an escape occurs. This is useful for evaluating property
/// accesses, where you need to know when to stop.
fn mark_escaped(
    tw: &Tw<'_>,
    d: &Def,
    scope: Option<&Node>,
    node: &Node,
    mut value: Option<Node>,
    level: usize,
    mut depth: i64,
) {
    let parent = tw.parent(level);
    if let Some(v) = &value {
        if is_constant(v) {
            return;
        }
        if v.is(Kind::ClassExpression) {
            return;
        }
    }
    let node_scope_differs = || {
        let ds = d.borrow().scope.clone();
        !node.node(Prop::scope).is_some_and(|s| s.same(&ds))
    };

    if let Some(parent) = &parent {
        if parent.is(Kind::Assign)
            && (parent.str(Prop::operator).as_deref() == Some("=") || parent.flag(Prop::logical))
            && is_prop(parent, Prop::right, node)
            || parent.is(Kind::Call)
                && (!is_prop(parent, Prop::expression, node) || parent.is(Kind::New))
            || parent.is(Kind::Exit) && is_prop(parent, Prop::value, node) && node_scope_differs()
            || parent.is(Kind::VarDefLike) && is_prop(parent, Prop::value, node)
            || parent.is(Kind::Yield) && is_prop(parent, Prop::value, node) && node_scope_differs()
        {
            if depth > 1
                && !(value
                    .as_ref()
                    .is_some_and(|v| is_constant_expression(v, scope).truthy()))
            {
                depth = 1;
            }
            let mut dm = d.borrow_mut();
            if dm.escaped == 0 || dm.escaped > depth {
                dm.escaped = depth;
            }
            return;
        } else if parent.is(Kind::Array)
            || parent.is(Kind::Await)
            || parent.is(Kind::Binary)
                && lazy_op_has(parent.str(Prop::operator).as_deref().unwrap_or(""))
            || parent.is(Kind::Conditional) && !is_prop(parent, Prop::condition, node)
            || parent.is(Kind::Expansion)
            || parent.is(Kind::Sequence) && parent.tail_node().same(node)
        {
            mark_escaped(tw, d, scope, parent, Some(parent.clone()), level + 1, depth);
        } else if parent.is(Kind::ObjectKeyVal) && is_prop(parent, Prop::value, node) {
            let Some(obj) = tw.parent(level + 1) else {
                return;
            };
            mark_escaped(tw, d, scope, &obj, Some(obj.clone()), level + 2, depth);
        } else if parent.is(Kind::PropAccess) && is_prop(parent, Prop::expression, node) {
            value = read_property(value.as_ref(), &parent.get(Prop::property));
            mark_escaped(tw, d, scope, parent, value.clone(), level + 1, depth + 1);
            if value.is_some() {
                return;
            }
        }
    }

    if level > 0 {
        return;
    }
    if let Some(parent) = &parent {
        if parent.is(Kind::Sequence) && !parent.tail_node().same(node) {
            return;
        }
        if parent.is(Kind::SimpleStatement) {
            return;
        }
    }
    d.borrow_mut().direct_access = true;
}

/// `suppress(node)`: every definition below `node` loses its `fixed` (and counts its references).
fn suppress(node: &Node) {
    walk(node, |n, _| {
        if !n.is(Kind::Symbol) {
            return Ret::Continue;
        }
        let Some(d) = n.definition() else {
            return Ret::Continue;
        };
        let mut dm = d.borrow_mut();
        if n.is(Kind::SymbolRef) {
            dm.references.push(n.clone());
        }
        dm.fixed = Fixed::False;
        Ret::Continue
    });
}

// ---------------------------------------------------------------------------------------------
// AST_Assign

fn assign_finish_walk(node: &Node, tw: &mut Tw<'_>) -> bool {
    if node.flag(Prop::logical) {
        walk_prop(node, Prop::left, tw);
        push_safe(tw);
        walk_prop(node, Prop::right, tw);
        pop_safe(tw);
        return true;
    }
    false
}

fn reduce_assign(node: &Node, tw: &mut Tw<'_>, compressor: &Compressor) -> bool {
    let left = node.node(Prop::left);
    if let Some(l) = &left
        && l.is(Kind::Destructuring)
    {
        suppress(l);
        return false;
    }
    let logical = node.flag(Prop::logical);

    let Some(sym) = left.filter(|l| l.is(Kind::SymbolRef)) else {
        return assign_finish_walk(node, tw);
    };
    let Some(def) = sym.definition() else {
        return assign_finish_walk(node, tw);
    };
    let sym_scope = sym.node(Prop::scope);
    let right = node.node(Prop::right);
    let safe = safe_to_assign(tw, &def, sym_scope.as_ref(), right.as_ref());
    def.borrow_mut().assignments += 1;
    if !safe {
        return assign_finish_walk(node, tw);
    }

    let fixed = def.borrow().fixed.clone();
    let op = node.str(Prop::operator).unwrap_or_else(|| Rc::from(""));
    if !fixed.truthy() && &*op != "=" && !logical {
        return assign_finish_walk(node, tw);
    }

    let eq = &*op == "=";
    let value: Node = if eq {
        match &right {
            Some(r) => r.clone(),
            None => node.clone(),
        }
    } else {
        node.clone()
    };
    if is_modified(compressor, &*tw, node, Some(&value), 0, false) {
        return assign_finish_walk(node, tw);
    }

    def.borrow_mut().references.push(sym.clone());

    if !logical {
        if !eq {
            def.borrow_mut().chained = true;
        }
        let n = node.clone();
        def.borrow_mut().fixed = if eq {
            Fixed::Func(Rc::new(move || n.node(Prop::right)))
        } else {
            let prev = fixed.clone();
            Fixed::Func(Rc::new(move || {
                let left = match &prev {
                    Fixed::Node(x) => x.clone(),
                    Fixed::Func(f) => f().unwrap_or_else(|| make_void_0(&n)),
                    _ => make_void_0(&n),
                };
                let op = n.str(Prop::operator).unwrap_or_else(|| Rc::from(""));
                Some(make_node(
                    Kind::Binary,
                    Some(&n),
                    &[
                        (Prop::operator, Val::str(&op[..op.len().saturating_sub(1)])),
                        (Prop::left, Val::Node(left)),
                        (Prop::right, n.get(Prop::right)),
                    ],
                ))
            }))
        };
    }

    if logical {
        mark(tw, &def, false);
        push_safe(tw);
        walk_prop(node, Prop::right, tw);
        pop_safe(tw);
        return true;
    }

    mark(tw, &def, false);
    walk_prop(node, Prop::right, tw);
    mark(tw, &def, true);

    mark_escaped(tw, &def, sym_scope.as_ref(), node, Some(value), 0, 1);

    true
}

// ---------------------------------------------------------------------------------------------
// AST_Lambda

fn mark_lambda(
    this: &Node,
    tw: &mut Tw<'_>,
    descend: Descend<'_>,
    compressor: &Compressor,
) -> bool {
    clear_flag(this, INLINED);
    push_safe(tw);
    reset_variables(tw, compressor, this);

    let parent = tw.parent(0);
    if this.node(Prop::name).is_none()
        && !this.flag(Prop::uses_arguments)
        && !this.pinned()
        && let Some(iife) =
            parent.filter(|p| p.is(Kind::Call) && is_prop(p, Prop::expression, this))
        && !iife.nodes(Prop::args).iter().any(|a| a.is(Kind::Expansion))
        && this
            .nodes(Prop::argnames)
            .iter()
            .all(|a| a.is(Kind::Symbol))
    {
        // Virtually turn IIFE parameters into variable definitions:
        //   (function(a,b) {...})(c,d) => (function() {var a=c,b=d; ...})()
        // So existing transformation rules can work on them.
        for (i, arg) in this.nodes(Prop::argnames).iter().enumerate() {
            let Some(d) = arg.definition() else {
                continue;
            };
            // Avoid setting fixed when there's more than one origin for a variable value
            if d.borrow().orig.len() > 1 {
                continue;
            }
            let undefined_fixed = matches!(d.borrow().fixed, Fixed::Undefined);
            if undefined_fixed
                && (!this.flag(Prop::uses_arguments) || tw.has_directive("use strict").truthy())
            {
                let call = iife.clone();
                d.borrow_mut().fixed = Fixed::Func(Rc::new(move || {
                    match call
                        .get(Prop::args)
                        .as_list()
                        .and_then(|l| l.borrow().get(i).and_then(|v| v.as_node()))
                    {
                        Some(a) => Some(a),
                        None => Some(make_void_0(&call)),
                    }
                }));
                let id = d.borrow().id;
                tw.user.loop_ids.insert(id, tw.user.in_loop.clone());
                mark(tw, &d, true);
            } else {
                d.borrow_mut().fixed = Fixed::False;
            }
        }
    }

    descend.call(tw);
    pop_safe(tw);

    handle_defined_after_hoist(this);

    true
}

/// A `Map` (and `Set`) of ids that iterates in insertion order and sees entries added while it is
/// being iterated, as JavaScript's does.
struct IdMap<V> {
    entries: Vec<(u64, V)>,
    index: HashMap<u64, usize>,
}

impl<V> IdMap<V> {
    fn new() -> Self {
        IdMap {
            entries: Vec::new(),
            index: HashMap::default(),
        }
    }
    fn has(&self, k: u64) -> bool {
        self.index.contains_key(&k)
    }
    fn get(&self, k: u64) -> Option<&V> {
        self.index.get(&k).map(|i| &self.entries[*i].1)
    }
    fn get_mut(&mut self, k: u64) -> Option<&mut V> {
        match self.index.get(&k) {
            Some(i) => Some(&mut self.entries[*i].1),
            None => None,
        }
    }
    /// `map.set(k, v)`: an existing key keeps its place.
    fn set(&mut self, k: u64, v: V) {
        if let Some(i) = self.index.get(&k) {
            self.entries[*i].1 = v;
        } else {
            self.index.insert(k, self.entries.len());
            self.entries.push((k, v));
        }
    }
    fn len(&self) -> usize {
        self.entries.len()
    }
}

/// It's possible for a hoisted function to use something that's not defined yet. Example:
///
/// ```js
/// hoisted();
/// var defined_after = true;
/// function hoisted() {
///   // use defined_after
/// }
/// ```
///
/// Or even indirectly (`B(); var defined_after = true; function A() {...} function B() { A(); }`).
/// Access a variable before declaration will either throw a ReferenceError (if the variable is
/// declared with `let` or `const`), or get an `undefined` (if the variable is declared with `var`).
/// If the variable is inlined into the function, the behavior will change. This function is called
/// on the parent to disallow inlining of such variables.
fn handle_defined_after_hoist(parent: &Node) {
    let mut defuns: Vec<Node> = Vec::new();
    walk(parent, |node, _| {
        if node.same(parent) {
            return Ret::Continue;
        }
        if node.is(Kind::Defun) {
            defuns.push(node.clone());
            return Ret::Skip;
        }
        Ret::from(node.is(Kind::Scope) || node.is(Kind::SimpleStatement))
    });

    // `defun` id to array of `defun` it uses
    let mut defun_dependencies_map: IdMap<Vec<u64>> = IdMap::new();
    // `defun` id to array of enclosing `def` that are used by the function
    let mut dependencies_map: IdMap<Vec<Def>> = IdMap::new();
    // all symbol ids that will be tracked for read/write
    let mut symbols_of_interest: HashSet<u64> = HashSet::default();
    let mut defuns_of_interest: HashSet<u64> = HashSet::default();

    for defun in &defuns {
        let Some(fname_def) = defun.node(Prop::name).and_then(|n| n.definition()) else {
            continue;
        };
        let fname_id = fname_def.borrow().id;
        let mut enclosing_defs: Vec<Def> = Vec::new();
        let enclosed: Vec<Def> = defun
            .enclosed()
            .map(|e| e.borrow().clone())
            .unwrap_or_default();

        for def in enclosed {
            let (skip, id, is_defun_ref) = {
                let d = def.borrow();
                let skip = matches!(d.fixed, Fixed::False)
                    || Rc::ptr_eq(&def, &fname_def)
                    || !d.scope.get_defun_scope().same(parent);
                (
                    skip,
                    d.id,
                    d.assignments == 0 && d.orig.len() == 1 && d.orig[0].is(Kind::SymbolDefun),
                )
            };
            if skip {
                continue;
            }

            symbols_of_interest.insert(id);

            // found a reference to another function
            if is_defun_ref {
                defuns_of_interest.insert(id);
                symbols_of_interest.insert(id);

                defuns_of_interest.insert(fname_id);
                symbols_of_interest.insert(fname_id);

                if !defun_dependencies_map.has(fname_id) {
                    defun_dependencies_map.set(fname_id, Vec::new());
                }
                if let Some(v) = defun_dependencies_map.get_mut(fname_id) {
                    v.push(id);
                }

                continue;
            }

            enclosing_defs.push(def);
        }

        if !enclosing_defs.is_empty() {
            dependencies_map.set(fname_id, enclosing_defs);
            defuns_of_interest.insert(fname_id);
            symbols_of_interest.insert(fname_id);
        }
    }

    // No defuns use outside constants
    if dependencies_map.len() == 0 {
        return;
    }

    // Increment to count "symbols of interest" (defuns or defs) that we found.
    // These are tracked in AST order so we can check which is after which.
    let mut symbol_index: usize = 1;
    // Map a defun ID to its first read (a `symbol_index`)
    let mut defun_first_read_map: IdMap<usize> = IdMap::new();
    // Map a symbol ID to its last write (a `symbol_index`)
    let mut symbol_last_write_map: IdMap<usize> = IdMap::new();

    walk_parent(
        parent,
        |node, walk_info| {
            if node.is(Kind::Symbol) && node.get(Prop::thedef).truthy() {
                // A label's `thedef` is the label node: `definition().id` is `undefined`, which is in
                // none of the sets.
                let id = node.definition().map(|d| d.borrow().id);

                symbol_index += 1;

                if let Some(id) = id {
                    // Track last-writes to symbols
                    if symbols_of_interest.contains(&id)
                        && (node.is(Kind::SymbolDeclaration)
                            || is_lhs(node, walk_info.parent(0).as_ref()).is_some())
                    {
                        symbol_last_write_map.set(id, symbol_index);
                    }

                    // Track first-reads of defuns (refined later). Terser calls
                    // `is_recursive_ref(walk_info, id)` with the id where a def belongs, which
                    // never matches, so it is always false.
                    if defuns_of_interest.contains(&id) && !defun_first_read_map.has(id) {
                        defun_first_read_map.set(id, symbol_index);
                    }
                }
            }
            Ret::Continue
        },
        None,
    );

    // Refine `defun_first_read_map` to be as high as possible
    let mut i = 0;
    while i < defun_first_read_map.len() {
        let (defun, defun_first_read) = defun_first_read_map.entries[i];
        i += 1;
        // Update all dependencies of `defun`
        let mut queue: Vec<u64> = Vec::new();
        for d in defun_dependencies_map
            .get(defun)
            .cloned()
            .unwrap_or_default()
        {
            if !queue.contains(&d) {
                queue.push(d);
            }
        }
        let mut qi = 0;
        while qi < queue.len() {
            let enclosed_defun = queue[qi];
            qi += 1;
            if let Some(&first) = defun_first_read_map.get(enclosed_defun)
                && first < defun_first_read
            {
                continue;
            }

            defun_first_read_map.set(enclosed_defun, defun_first_read);

            for e in defun_dependencies_map
                .get(enclosed_defun)
                .cloned()
                .unwrap_or_default()
            {
                if !queue.contains(&e) {
                    queue.push(e);
                }
            }
        }
    }

    // ensure write-then-read order, otherwise clear `fixed`
    // This is safe because last-writes (found_symbol_writes) are assumed to be as late as possible,
    // and first-reads (defun_first_read_map) are assumed to be as early as possible.
    for (defun, defs) in &dependencies_map.entries {
        let Some(&defun_first_read) = defun_first_read_map.get(*defun) else {
            continue;
        };

        for def in defs {
            if matches!(def.borrow().fixed, Fixed::False) {
                continue;
            }

            let id = def.borrow().id;
            let def_last_write = symbol_last_write_map.get(id).copied().unwrap_or(0);

            if defun_first_read < def_last_write {
                def.borrow_mut().fixed = Fixed::False;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// AST_SymbolRef, AST_Unary, AST_VarDef

fn reduce_symbol_ref(this: &Node, tw: &mut Tw<'_>, compressor: &Compressor) -> bool {
    let Some(d) = this.definition() else {
        return false;
    };
    let this_scope = this.node(Prop::scope);
    let id = d.borrow().id;
    d.borrow_mut().references.push(this.clone());
    {
        let dd = d.borrow();
        if dd.references.len() == 1
            && !dd.fixed.truthy()
            && dd.orig.first().is_some_and(|o| o.is(Kind::SymbolDefun))
        {
            drop(dd);
            tw.user.loop_ids.insert(id, tw.user.in_loop.clone());
        }
    }
    let mut fixed_value: Option<Node> = None;
    let fixed_undefined = matches!(d.borrow().fixed, Fixed::Undefined);
    if fixed_undefined || !safe_to_read(tw, &d) {
        d.borrow_mut().fixed = Fixed::False;
    } else if d.borrow().fixed.truthy() {
        fixed_value = def_fixed_value(&d);
        let recursive =
            fixed_value.as_ref().is_some_and(|v| v.is(Kind::Lambda)) && is_recursive_ref(&*tw, &d);
        if recursive {
            d.borrow_mut().recursive_refs += 1;
        } else if fixed_value.is_some() && !compressor.exposed(&d) && ref_once(tw, compressor, &d) {
            let fv = fixed_value.as_ref();
            let single = fv.is_some_and(|v| v.is(Kind::Lambda) && !v.pinned())
                || fv.is_some_and(|v| v.is(Kind::Class))
                || (same_opt(Some(&d.borrow().scope), this_scope.as_ref())
                    && fv.is_some_and(|v| is_constant_expression(v, None).truthy()));
            d.borrow_mut().single_use = if single {
                SingleUse::True
            } else {
                SingleUse::False
            };
        } else {
            d.borrow_mut().single_use = SingleUse::False;
        }
        if is_modified(
            compressor,
            &*tw,
            this,
            fixed_value.as_ref(),
            0,
            is_immutable(fixed_value.as_ref()),
        ) {
            let single_use = d.borrow().single_use;
            if single_use.truthy() {
                d.borrow_mut().single_use = SingleUse::M;
            } else {
                d.borrow_mut().fixed = Fixed::False;
            }
        }
    }
    mark_escaped(tw, &d, this_scope.as_ref(), this, fixed_value, 0, 1);
    false
}

fn reduce_unary(node: &Node, tw: &mut Tw<'_>) -> bool {
    let op = node.str(Prop::operator).unwrap_or_else(|| Rc::from(""));
    if &*op != "++" && &*op != "--" {
        return false;
    }
    let Some(exp) = node.node(Prop::expression) else {
        return false;
    };
    if !exp.is(Kind::SymbolRef) {
        return false;
    }
    let Some(def) = exp.definition() else {
        return false;
    };
    let safe = safe_to_assign(tw, &def, exp.node(Prop::scope).as_ref(), None);
    def.borrow_mut().assignments += 1;
    if !safe {
        return false;
    }
    let fixed = def.borrow().fixed.clone();
    if !fixed.truthy() {
        return false;
    }
    {
        let mut d = def.borrow_mut();
        d.references.push(exp.clone());
        d.chained = true;
    }
    let n = node.clone();
    def.borrow_mut().fixed = Fixed::Func(Rc::new(move || {
        let operand = match &fixed {
            Fixed::Node(x) => x.clone(),
            Fixed::Func(f) => f().unwrap_or_else(|| make_void_0(&n)),
            _ => make_void_0(&n),
        };
        let op = n.str(Prop::operator).unwrap_or_else(|| Rc::from(""));
        Some(make_node(
            Kind::Binary,
            Some(&n),
            &[
                (Prop::operator, Val::str(&op[..op.len().saturating_sub(1)])),
                (
                    Prop::left,
                    Val::Node(make_node(
                        Kind::UnaryPrefix,
                        Some(&n),
                        &[
                            (Prop::operator, Val::str("+")),
                            (Prop::expression, Val::Node(operand)),
                        ],
                    )),
                ),
                (
                    Prop::right,
                    Val::Node(make_node(
                        Kind::Number,
                        Some(&n),
                        &[(Prop::value, Val::Num(1.0))],
                    )),
                ),
            ],
        ))
    }));
    mark(tw, &def, true);
    true
}

fn reduce_var_def(node: &Node, tw: &mut Tw<'_>, descend: Descend<'_>) -> bool {
    let Some(name) = node.node(Prop::name) else {
        return false;
    };
    if name.is(Kind::Destructuring) {
        suppress(&name);
        return false;
    }
    let Some(d) = name.definition() else {
        return false;
    };
    if let Some(value) = node.node(Prop::value) {
        if safe_to_assign(tw, &d, name.node(Prop::scope).as_ref(), Some(&value)) {
            let n = node.clone();
            d.borrow_mut().fixed = Fixed::Func(Rc::new(move || n.node(Prop::value)));
            let id = d.borrow().id;
            tw.user.loop_ids.insert(id, tw.user.in_loop.clone());
            mark(tw, &d, false);
            descend.call(tw);
            mark(tw, &d, true);
            return true;
        }
        d.borrow_mut().fixed = Fixed::False;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::astjson::node_from_json;
    use crate::compress::index_a::reset_opt_flags;
    use crate::compress::{CompressorInit, Options};
    use crate::scope::ScopeOptions;

    /// `function f(a,b){var x=1,y=g();var z;return 2}f(1);` as `dump-ast.mjs` writes it.
    const FIXTURE: &str = include_str!("fixtures/drop_unused_t1.json");

    fn analyzed(toplevel: bool) -> (Node, Compressor) {
        let v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap_or_default();
        let top = node_from_json(&v);
        let mut options = Options::new();
        options.set("toplevel", Val::Bool(toplevel));
        let mut compressor = Compressor::new(&options, CompressorInit::default()).unwrap();
        assert!(
            top.figure_out_scope(&ScopeOptions::default(), None, None)
                .is_ok()
        );
        reset_opt_flags(&top, &mut compressor);
        (top, compressor)
    }

    fn def_named(top: &Node, name: &str) -> Def {
        let found = top.variables().and_then(|v| v.borrow().get(name).cloned());
        found.unwrap()
    }

    #[test]
    fn safe_ids_is_a_prototype_chain() {
        let root = SafeIds::root();
        root.set(1, true);
        let child = SafeIds::child(&root);
        assert!(child.get(1));
        assert!(!child.has_own(1));
        child.set(1, false);
        assert!(!child.get(1));
        assert!(child.has_own(1));
        assert!(root.get(1));
        assert!(!root.get(2));
    }

    #[test]
    fn id_map_keeps_first_position_and_sees_additions() {
        let mut m: IdMap<usize> = IdMap::new();
        m.set(5, 1);
        m.set(3, 2);
        m.set(5, 3);
        assert_eq!(m.entries, vec![(5, 3), (3, 2)]);
        assert_eq!(m.len(), 2);
        assert!(m.has(3) && !m.has(4));
    }

    #[test]
    fn a_function_called_once_is_single_use() {
        let (top, _c) = analyzed(true);
        let f = def_named(&top, "f");
        let d = f.borrow();
        assert_eq!(d.references.len(), 1);
        assert_eq!(d.single_use, SingleUse::True);
        assert!(matches!(&d.fixed, Fixed::Node(n) if n.is(Kind::Defun)));
        assert!(d.direct_access || d.escaped == 0);
    }

    #[test]
    fn an_exposed_toplevel_function_is_not_fixed_by_default() {
        let (top, _c) = analyzed(false);
        let f = def_named(&top, "f");
        // `f` is a global in a non-toplevel compression: exposed, so `reset_def` clears `fixed`
        assert!(matches!(f.borrow().fixed, Fixed::False));
    }

    #[test]
    fn a_var_with_an_initializer_is_fixed_to_it() {
        let (top, _c) = analyzed(true);
        let defun = top.nodes(Prop::body)[0].clone();
        let vars = defun.variables().unwrap();
        let y = vars.borrow().get("y").cloned().unwrap();
        assert!(matches!(y.borrow().fixed, Fixed::Func(_)));
        assert_eq!(y.borrow().references.len(), 0);
        // `var z;` has no value: `fixed` stays `undefined` (the declaration's `init` is `undefined`)
        let z = vars.borrow().get("z").cloned().unwrap();
        assert!(!matches!(z.borrow().fixed, Fixed::Func(_)));
    }
}
