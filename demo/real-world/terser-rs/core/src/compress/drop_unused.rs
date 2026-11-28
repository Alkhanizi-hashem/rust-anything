//! `lib/compress/drop-unused.js`: `AST_Scope#drop_unused(compressor)`, dropping the variables,
//! functions, classes, arguments and assignments of a scope that nothing uses.
//!
//! The JavaScript is one big closure over `in_use_ids`, `fixed_ids`, `var_defs_by_id`,
//! `initializations`, `scope` and `self`, shared by two walkers (`tw` of pass 1 and of pass 2 are the
//! same `scan_ref_scoped` closure) and a `TreeTransformer` (pass 3). Here that shared state is
//! [`Du`], the walkers are [`Scan`] (pass 1 and pass 2, `first_pass` tells which) and the
//! transformer is [`Dropper`]; each borrows `Du` and the compressor mutably for its whole life.
use super::Compressor;
use super::common::{
    can_be_evicted_from_block, is_empty, is_ref_of, maintain_this_binding, make_sequence,
};
use super::compressor_flags::{UNUSED, WRITE_ONLY, has_flag, set_flag};
use super::drop_side_effect_free::drop_side_effect_free;
use super::inference::{has_side_effects, is_used_in_expression};
use super::keep_name;
use super::reduce_vars::def_fixed_value;
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::scope::{Def, SymbolDef, is_self_referential};
use crate::transform::{Out, Transformer, descend, make_node};
use crate::val::Val;
use crate::walk::{Descend, Ret, Visitor, WalkState, visit_nondeferred_class_parts, walk};
use std::collections::HashMap;
use std::rc::Rc;

/// A `Map` keyed by `SymbolDef` id that iterates in insertion order and sees entries added while it is
/// being iterated (`in_use_ids.forEach` in pass 2).
struct IdMap<V> {
    entries: Vec<(u64, V)>,
    index: HashMap<u64, usize>,
}

impl<V> IdMap<V> {
    fn new() -> Self {
        IdMap {
            entries: Vec::new(),
            index: HashMap::new(),
        }
    }
    fn has(&self, k: u64) -> bool {
        self.index.contains_key(&k)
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
}

/// The variables `drop_unused` closes over.
struct Du {
    /// `self`
    self_node: Node,
    /// `scope`
    scope: Node,
    drop_funcs: bool,
    drop_vars: bool,
    /// `r_keep_assign.test(compressor.option("unused"))`
    keep_assign: bool,
    in_use_ids: IdMap<Def>,
    fixed_ids: HashMap<u64, Node>,
    var_defs_by_id: HashMap<u64, Vec<Node>>,
    initializations: HashMap<u64, Vec<Node>>,
}

impl Du {
    /// `assign_as_unused(node)`: the node that is only written to, or `None` (`false`/`undefined`).
    fn assign_as_unused(&self, node: &Node) -> Option<Node> {
        if self.keep_assign {
            return None; // return_false
        }
        if node.is(Kind::Assign)
            && !node.flag(Prop::logical)
            && (has_flag(node, WRITE_ONLY) || node.str(Prop::operator).as_deref() == Some("="))
        {
            return node.node(Prop::left);
        }
        if node.is(Kind::Unary) && has_flag(node, WRITE_ONLY) {
            return node.node(Prop::expression);
        }
        None
    }
}

/// `map_add(map, key, value)`.
fn map_add(map: &mut HashMap<u64, Vec<Node>>, key: u64, value: Node) {
    map.entry(key).or_default().push(value);
}

/// `a.<prop> = null`-like helper: `0` as a number node, `MAP.skip` in a list.
fn zero_or_skip(node: &Node, in_list: bool) -> Out {
    if in_list {
        Out::Skip
    } else {
        Out::Node(make_node(
            Kind::Number,
            Some(node),
            &[(Prop::value, Val::Num(0.0))],
        ))
    }
}

fn empty_or_skip(node: &Node, in_list: bool) -> Out {
    if in_list {
        Out::Skip
    } else {
        Out::Node(make_node(Kind::EmptyStatement, Some(node), &[]))
    }
}

/// Drop unused variables from this scope.
pub fn drop_unused(this: &Node, compressor: &mut Compressor) {
    if !compressor.option_bool("unused") {
        return;
    }
    if compressor.has_directive("use asm").truthy() {
        return;
    }
    let Some(variables) = this.variables() else {
        return; // not really a scope (eg: AST_Class)
    };

    let self_node = this.clone();
    if self_node.pinned() {
        return;
    }
    let is_toplevel = self_node.is(Kind::Toplevel);
    let drop_funcs = !is_toplevel || compressor.toplevel.funcs;
    let drop_vars = !is_toplevel || compressor.toplevel.vars;
    let keep_assign = match compressor.option("unused") {
        Val::Str(s) => s.contains("keep_assign"),
        _ => false,
    };
    let mut du = Du {
        self_node: self_node.clone(),
        scope: self_node.clone(),
        drop_funcs,
        drop_vars,
        keep_assign,
        in_use_ids: IdMap::new(),
        fixed_ids: HashMap::new(),
        var_defs_by_id: HashMap::new(),
        initializations: HashMap::new(),
    };
    if is_toplevel && let Some(top_retain) = compressor.top_retain.clone() {
        let defs: Vec<Def> = variables.borrow().values().cloned().collect();
        for def in defs {
            if top_retain(&def) {
                let id = def.borrow().id;
                du.in_use_ids.set(id, def);
            }
        }
    }

    // pass 1: find out which symbols are directly used in this scope (not in nested scopes).
    {
        let mut tw = Scan {
            ws: WalkState::new(),
            st: &mut du,
            compressor,
            first_pass: true,
        };
        self_node.walk(&mut tw);
    }

    // pass 2: for every used symbol we need to walk its initialization code to figure out if it
    // uses other symbols (that may not be in_use).
    {
        let mut tw = Scan {
            ws: WalkState::new(),
            st: &mut du,
            compressor,
            first_pass: false,
        };
        let mut i = 0;
        while i < tw.st.in_use_ids.entries.len() {
            let id = tw.st.in_use_ids.entries[i].0;
            i += 1;
            let init = tw.st.initializations.get(&id).cloned();
            if let Some(init) = init {
                for init in init {
                    init.walk(&mut tw);
                }
            }
        }
    }

    // pass 3: we should drop declarations not in_use
    {
        let mut tt = Dropper {
            ws: WalkState::new(),
            st: &mut du,
            compressor,
        };
        self_node.transform(&mut tt);
    }
}

// ---------------------------------------------------------------------------------------------
// passes 1 and 2

struct Scan<'a> {
    ws: WalkState,
    st: &'a mut Du,
    compressor: &'a mut Compressor,
    first_pass: bool,
}

impl Visitor for Scan<'_> {
    fn ws(&self) -> &WalkState {
        &self.ws
    }
    fn ws_mut(&mut self) -> &mut WalkState {
        &mut self.ws
    }
    fn visit(&mut self, node: &Node, descend: Descend<'_>) -> Ret {
        if self.first_pass {
            self.pass1(node, descend)
        } else {
            self.scan_ref_scoped(node, descend)
        }
    }
}

impl Scan<'_> {
    /// The callback of the first `TreeWalker`.
    fn pass1(&mut self, node: &Node, descend: Descend<'_>) -> Ret {
        if node.is(Kind::Lambda)
            && node.get(Prop::uses_arguments).truthy()
            && !self.has_directive("use strict").truthy()
        {
            for argname in node.nodes(Prop::argnames) {
                if !argname.is(Kind::SymbolDeclaration) {
                    continue;
                }
                if let Some(def) = argname.definition() {
                    let id = def.borrow().id;
                    self.st.in_use_ids.set(id, def);
                }
            }
        }
        if node.same(&self.st.self_node) {
            return Ret::Continue;
        }
        if node.is(Kind::Class) && has_side_effects(node, &*self.compressor) {
            if is_self_referential(node) {
                descend.call(self);
            } else {
                visit_nondeferred_class_parts(node, self);
            }
        }
        if node.is(Kind::Defun) || node.is(Kind::DefClass) {
            let Some(node_def) = node.node(Prop::name).and_then(|n| n.definition()) else {
                return Ret::Skip;
            };
            let in_export = self.parent(0).is_some_and(|p| p.is(Kind::Export));
            if in_export || !self.st.drop_funcs && self.st.scope.same(&self.st.self_node) {
                let (global, id) = {
                    let d = node_def.borrow();
                    (d.global, d.id)
                };
                if global {
                    self.st.in_use_ids.set(id, node_def.clone());
                }
            }

            let id = node_def.borrow().id;
            map_add(&mut self.st.initializations, id, node.clone());
            return Ret::Skip; // don't go in nested scopes
        }
        // In the root scope, we drop things. In inner scopes, we just check for uses.
        let in_root_scope = self.st.scope.same(&self.st.self_node);
        if node.is(Kind::SymbolFunarg)
            && in_root_scope
            && let Some(d) = node.definition()
        {
            let id = d.borrow().id;
            map_add(&mut self.st.var_defs_by_id, id, node.clone());
        }
        if node.is(Kind::Definitions) && in_root_scope {
            let in_export = self.parent(0).is_some_and(|p| p.is(Kind::Export));
            for def in node.nodes(Prop::definitions) {
                let name = def.node(Prop::name);
                if let Some(name) = &name
                    && name.is(Kind::SymbolVar)
                    && let Some(d) = name.definition()
                {
                    let id = d.borrow().id;
                    map_add(&mut self.st.var_defs_by_id, id, def.clone());
                }
                if (in_export || !self.st.drop_vars)
                    && let Some(name) = &name
                {
                    let in_use_ids = &mut self.st.in_use_ids;
                    walk(name, |n, _| {
                        if n.is(Kind::SymbolDeclaration)
                            && let Some(d) = n.definition()
                        {
                            let (global, id) = {
                                let db = d.borrow();
                                (db.global, db.id)
                            };
                            if global {
                                in_use_ids.set(id, d);
                            }
                        }
                        Ret::Continue
                    });
                }
                if name.as_ref().is_some_and(|n| n.is(Kind::Destructuring)) {
                    def.walk(self);
                }
                if let Some(name) = &name
                    && name.is(Kind::SymbolDeclaration)
                    && let Some(value) = def.node(Prop::value)
                    && let Some(node_def) = name.definition()
                {
                    let (id, chained) = {
                        let d = node_def.borrow();
                        (d.id, d.chained)
                    };
                    map_add(&mut self.st.initializations, id, value.clone());
                    if !chained && def_fixed_value(&node_def).is_some_and(|f| f.same(&value)) {
                        self.st.fixed_ids.insert(id, def.clone());
                    }
                    if has_side_effects(&value, &*self.compressor) {
                        value.walk(self);
                    }
                }
            }
            return Ret::Skip;
        }
        self.scan_ref_scoped(node, descend)
    }

    /// `scan_ref_scoped(node, descend)`.
    fn scan_ref_scoped(&mut self, node: &Node, descend: Descend<'_>) -> Ret {
        let sym = self.st.assign_as_unused(node);
        if let Some(sym) = sym.filter(|s| s.is(Kind::SymbolRef))
            && !node
                .node(Prop::left)
                .is_some_and(|l| is_ref_of(&l, Kind::SymbolBlockDeclaration))
            && let Some(node_def) = sym.definition()
            && self
                .st
                .self_node
                .variables()
                .and_then(|v| {
                    v.borrow()
                        .get(&sym.str(Prop::name).unwrap_or_else(|| Rc::from("")))
                        .cloned()
                })
                .is_some_and(|d| Rc::ptr_eq(&d, &node_def))
        {
            if node.is(Kind::Assign) {
                let right = node.node(Prop::right);
                if let Some(r) = &right {
                    r.walk(self);
                }
                let chained = node_def.borrow().chained;
                if !chained
                    && let (Some(left), Some(right)) = (node.node(Prop::left), &right)
                    && left
                        .definition()
                        .and_then(|d| def_fixed_value(&d))
                        .is_some_and(|f| f.same(right))
                {
                    let id = node_def.borrow().id;
                    self.st.fixed_ids.insert(id, node.clone());
                }
            }
            return Ret::Skip;
        }
        if node.is(Kind::SymbolRef) {
            let Some(node_def) = node.definition() else {
                return Ret::Skip;
            };
            let id = node_def.borrow().id;
            if !self.st.in_use_ids.has(id) {
                self.st.in_use_ids.set(id, node_def.clone());
                let (is_catch, scope, name) = {
                    let d = node_def.borrow();
                    (
                        d.orig.first().is_some_and(|o| o.is(Kind::SymbolCatch)),
                        d.scope.clone(),
                        d.name.clone(),
                    )
                };
                if is_catch {
                    let redef = if scope.is_block_scope() {
                        scope
                            .get_defun_scope()
                            .variables()
                            .and_then(|v| v.borrow().get(&name).cloned())
                    } else {
                        None
                    };
                    if let Some(redef) = redef {
                        let rid = redef.borrow().id;
                        self.st.in_use_ids.set(rid, redef);
                    }
                }
            }
            return Ret::Skip;
        }
        if node.is(Kind::Class) {
            descend.call(self);
            return Ret::Skip;
        }
        if node.is(Kind::Scope) && !node.is(Kind::ClassStaticBlock) {
            let save_scope = self.st.scope.clone();
            self.st.scope = node.clone();
            descend.call(self);
            self.st.scope = save_scope;
            return Ret::Skip;
        }
        Ret::Continue
    }
}

// ---------------------------------------------------------------------------------------------
// pass 3

struct Dropper<'a> {
    ws: WalkState,
    st: &'a mut Du,
    compressor: &'a mut Compressor,
}

impl Visitor for Dropper<'_> {
    fn ws(&self) -> &WalkState {
        &self.ws
    }
    fn ws_mut(&mut self) -> &mut WalkState {
        &mut self.ws
    }
}

/// `array.pop()` of the list in `node.<prop>`.
fn pop_list(node: &Node, p: Prop) -> Option<Node> {
    node.get(p)
        .as_list()
        .and_then(|l| l.borrow_mut().pop())
        .and_then(|v| v.as_node())
}

/// `node.<prop>.push(item)`.
fn push_list(node: &Node, p: Prop, item: &Node) {
    if let Some(l) = node.get(p).as_list() {
        l.borrow_mut().push(Val::Node(item.clone()));
    }
}

impl Transformer for Dropper<'_> {
    fn before(&mut self, node: &Node, in_list: bool) -> Option<Out> {
        let parent = self.parent(0);
        if self.st.drop_vars {
            let sym = self.st.assign_as_unused(node);
            if let Some(sym) = sym.filter(|s| s.is(Kind::SymbolRef))
                && let Some(def) = sym.definition()
            {
                let id = def.borrow().id;
                let in_use = self.st.in_use_ids.has(id);
                if node.is(Kind::Assign) {
                    if !in_use || self.st.fixed_ids.get(&id).is_some_and(|f| !f.same(node)) {
                        let assignee = match node.node(Prop::right) {
                            Some(r) => r.transform(self).node(),
                            None => None,
                        };
                        let Some(assignee) = assignee else {
                            return Some(Out::Skip);
                        };
                        if !in_use
                            && !has_side_effects(&assignee, &*self.compressor)
                            && !is_used_in_expression(&*self)
                        {
                            return Some(zero_or_skip(node, in_list));
                        }
                        return Some(Out::Node(maintain_this_binding(
                            parent.as_ref(),
                            node,
                            assignee,
                        )));
                    }
                } else if !in_use {
                    return Some(zero_or_skip(node, in_list));
                }
            }
        }
        if !self.st.scope.same(&self.st.self_node) {
            return None;
        }
        let mut def: Option<Def> = None;
        if let Some(name) = node.node(Prop::name) {
            let keep = if node.is(Kind::ClassExpression) {
                def = name.definition();
                let n = def.as_ref().map(|d| d.borrow().name.clone());
                Some(keep_name(
                    Some(&self.compressor.option("keep_classnames")),
                    n.as_deref().unwrap_or(""),
                ))
            } else if node.is(Kind::Function) {
                def = name.definition();
                let n = def.as_ref().map(|d| d.borrow().name.clone());
                Some(keep_name(
                    Some(&self.compressor.option("keep_fnames")),
                    n.as_deref().unwrap_or(""),
                ))
            } else {
                None
            };
            if keep == Some(false)
                && let Some(def) = &def
            {
                // any declarations with same name will overshadow name of this anonymous function
                // and can therefore never be used anywhere
                let (id, norig) = {
                    let d = def.borrow();
                    (d.id, d.orig.len())
                };
                if !self.st.in_use_ids.has(id) || norig > 1 {
                    node.set(Prop::name, Val::Null);
                }
            }
        }
        if node.is(Kind::Lambda) && !node.is(Kind::Accessor) {
            let mut trim = !self.compressor.option_bool("keep_fargs")
                || parent.as_ref().is_some_and(|p| {
                    p.is(Kind::Call)
                        && p.node(Prop::expression).is_some_and(|e| e.same(node))
                        && !node.pinned()
                        && node.node(Prop::name).is_none_or(|n| n.unreferenced())
                });
            if let Some(a) = node.get(Prop::argnames).as_list() {
                let mut i = a.borrow().len();
                while i > 0 {
                    i -= 1;
                    let Some(mut sym) = a.borrow().get(i).and_then(|v| v.as_node()) else {
                        continue;
                    };
                    if sym.is(Kind::Expansion)
                        && let Some(e) = sym.node(Prop::expression)
                    {
                        sym = e;
                    }
                    if sym.is(Kind::DefaultAssign)
                        && let Some(l) = sym.node(Prop::left)
                    {
                        sym = l;
                    }
                    // Do not drop destructuring arguments.
                    // They constitute a type assertion of sorts
                    let in_use = sym
                        .definition()
                        .is_some_and(|d| self.st.in_use_ids.has(d.borrow().id));
                    if !sym.is(Kind::Destructuring) && !in_use {
                        set_flag(&sym, UNUSED);
                        if trim {
                            a.borrow_mut().pop();
                        }
                    } else {
                        trim = false;
                    }
                }
            }
        }
        if node.is(Kind::DefClass) && !node.same(&self.st.self_node) {
            let def = node.node(Prop::name).and_then(|n| n.definition())?;
            descend(node, self);
            let (global, id) = {
                let d = def.borrow();
                (d.global, d.id)
            };
            let keep_class = global && !self.st.drop_funcs || self.st.in_use_ids.has(id);
            if !keep_class {
                let kept = drop_side_effect_free(node, self.compressor, false);
                return match kept {
                    None => {
                        def.borrow_mut().eliminated += 1;
                        Some(empty_or_skip(node, in_list))
                    }
                    Some(kept) => Some(Out::Node(kept)),
                };
            }
            return Some(Out::Node(node.clone()));
        }
        if node.is(Kind::Defun) && !node.same(&self.st.self_node) {
            let def = node.node(Prop::name).and_then(|n| n.definition())?;
            let (global, id) = {
                let d = def.borrow();
                (d.global, d.id)
            };
            let keep = global && !self.st.drop_funcs || self.st.in_use_ids.has(id);
            if !keep {
                def.borrow_mut().eliminated += 1;
                return Some(empty_or_skip(node, in_list));
            }
        }
        if node.is(Kind::Definitions)
            && !parent.as_ref().is_some_and(|p| {
                p.is(Kind::ForIn) && p.node(Prop::init).is_some_and(|i| i.same(node))
            })
        {
            return Some(self.drop_definitions(node, parent.as_ref(), in_list));
        }
        // certain combination of unused name + side effect leads to:
        //    https://github.com/mishoo/UglifyJS2/issues/44
        //    https://github.com/mishoo/UglifyJS2/issues/1830
        //    https://github.com/mishoo/UglifyJS2/issues/1838
        // that's an invalid AST.
        // We fix it at this stage by moving the `var` outside the `for`.
        if node.is(Kind::For) {
            descend(node, self);
            let mut block: Option<Node> = None;
            if node
                .node(Prop::init)
                .is_some_and(|i| i.is(Kind::BlockStatement))
            {
                let b = node.node(Prop::init)?;
                match pop_list(&b, Prop::body) {
                    Some(last) => node.set(Prop::init, Val::Node(last)),
                    None => node.set(Prop::init, Val::Undef),
                }
                push_list(&b, Prop::body, node);
                block = Some(b);
            }
            let init = node.node(Prop::init);
            if init.as_ref().is_some_and(|i| i.is(Kind::SimpleStatement)) {
                if let Some(i) = init {
                    node.set(Prop::init, i.get(Prop::body));
                }
            } else if is_empty(init.as_ref()) && !matches!(node.get(Prop::init), Val::Undef) {
                node.set(Prop::init, Val::Null);
            }
            return Some(match block {
                None => Out::Node(node.clone()),
                Some(b) if in_list => Out::Splice(b.nodes(Prop::body)),
                Some(b) => Out::Node(b),
            });
        }
        if node.is(Kind::LabeledStatement) && node.node(Prop::body).is_some_and(|b| b.is(Kind::For))
        {
            descend(node, self);
            if let Some(block) = node.node(Prop::body).filter(|b| b.is(Kind::BlockStatement)) {
                match pop_list(&block, Prop::body) {
                    Some(last) => node.set(Prop::body, Val::Node(last)),
                    None => node.set(Prop::body, Val::Undef),
                }
                push_list(&block, Prop::body, node);
                return Some(if in_list {
                    Out::Splice(block.nodes(Prop::body))
                } else {
                    Out::Node(block)
                });
            }
            return Some(Out::Node(node.clone()));
        }
        if node.is(Kind::BlockStatement) {
            descend(node, self);
            if in_list && node.nodes(Prop::body).iter().all(can_be_evicted_from_block) {
                return Some(Out::Splice(node.nodes(Prop::body)));
            }
            return Some(Out::Node(node.clone()));
        }
        if node.is(Kind::Scope) && !node.is(Kind::ClassStaticBlock) {
            let save_scope = self.st.scope.clone();
            self.st.scope = node.clone();
            descend(node, self);
            self.st.scope = save_scope;
            return Some(Out::Node(node.clone()));
        }
        None
    }

    fn after(&mut self, node: &Node, in_list: bool) -> Option<Out> {
        if node.is(Kind::Sequence) {
            let exprs = node.nodes(Prop::expressions);
            match exprs.len() {
                0 => return Some(zero_or_skip(node, in_list)),
                1 => return Some(Out::Node(exprs[0].clone())),
                _ => {}
            }
        }
        None
    }
}

impl Dropper<'_> {
    /// The `AST_Definitions` branch of `before`.
    fn drop_definitions(&mut self, node: &Node, parent: Option<&Node>, in_list: bool) -> Out {
        let drop_block = !parent.is_some_and(|p| p.is(Kind::Toplevel)) && !node.is(Kind::Var);
        // place uninitialized names at the start
        let mut body: Vec<Node> = Vec::new();
        let mut head: Vec<Node> = Vec::new();
        let mut tail: Vec<Node> = Vec::new();
        // for unused names whose initialization has side effects, we can cascade the init. code
        // into the next one, or next statement.
        let mut side_effects: Vec<Node> = Vec::new();
        for def in node.nodes(Prop::definitions) {
            if let Some(v) = def.node(Prop::value) {
                def.set(Prop::value, v.transform(self).into_val());
            }
            let Some(name) = def.node(Prop::name) else {
                continue;
            };
            let is_destructure = name.is(Kind::Destructuring);
            let sym: Def = if is_destructure {
                // fake SymbolDef (it takes an id, as the JavaScript's does)
                let fake = Node::new(Kind::SymbolVar, &[(Prop::name, Val::str("<destructure>"))]);
                SymbolDef::new(self.st.self_node.clone(), &fake, Val::Undef)
            } else {
                match name.definition() {
                    Some(d) => d,
                    None => continue,
                }
            };
            let (sym_global, sym_id) = {
                let s = sym.borrow();
                (s.global, s.id)
            };
            if drop_block && sym_global {
                tail.push(def);
                continue;
            }
            let pure_getters_true =
                matches!(self.compressor.option("pure_getters"), Val::Bool(true))
                    || matches!(self.compressor.option("pure_getters"), Val::Num(n) if n == 1.0);
            if !(self.st.drop_vars || drop_block)
                || is_destructure
                    && (!name.nodes(Prop::names).is_empty()
                        || name.flag(Prop::is_array)
                        || !pure_getters_true)
                || self.st.in_use_ids.has(sym_id)
            {
                let value = def.node(Prop::value);
                if value.is_some()
                    && self
                        .st
                        .fixed_ids
                        .get(&sym_id)
                        .is_some_and(|f| !f.same(&def))
                    && let Some(value) = &value
                {
                    let dropped = drop_side_effect_free(value, self.compressor, false);
                    def.set(Prop::value, dropped.map_or(Val::Null, Val::Node));
                }
                if name.is(Kind::SymbolVar) {
                    let var_defs_len = self.st.var_defs_by_id.get(&sym_id).map_or(0, |v| v.len());
                    let value_now = def.node(Prop::value);
                    let orig_index: i64 = sym
                        .borrow()
                        .orig
                        .iter()
                        .position(|o| o.same(&name))
                        .map_or(-1, |i| i as i64);
                    if var_defs_len > 1
                        && (value_now.is_none() || orig_index > sym.borrow().eliminated)
                    {
                        if let Some(value_now) = value_now {
                            let r = make_node(
                                Kind::SymbolRef,
                                Some(&name),
                                &[
                                    (Prop::name, name.get(Prop::name)),
                                    (Prop::scope, name.get(Prop::scope)),
                                    (Prop::thedef, name.get(Prop::thedef)),
                                ],
                            );
                            sym.borrow_mut().references.push(r.clone());
                            let assign = make_node(
                                Kind::Assign,
                                Some(&def),
                                &[
                                    (Prop::operator, Val::str("=")),
                                    (Prop::logical, Val::Bool(false)),
                                    (Prop::left, Val::Node(r)),
                                    (Prop::right, Val::Node(value_now)),
                                ],
                            );
                            if self.st.fixed_ids.get(&sym_id).is_some_and(|f| f.same(&def)) {
                                self.st.fixed_ids.insert(sym_id, assign.clone());
                            }
                            if let Some(n) = assign.transform(self).node() {
                                side_effects.push(n);
                            }
                        }
                        if let Some(v) = self.st.var_defs_by_id.get_mut(&sym_id) {
                            v.retain(|d| !d.same(&def));
                        }
                        sym.borrow_mut().eliminated += 1;
                        continue;
                    }
                }
                if let Some(value) = def.node(Prop::value) {
                    if !side_effects.is_empty() {
                        if !tail.is_empty() {
                            side_effects.push(value.clone());
                            let seq = make_sequence(&value, std::mem::take(&mut side_effects));
                            def.set(Prop::value, Val::Node(seq));
                        } else {
                            {
                                let seq = make_sequence(node, std::mem::take(&mut side_effects));
                                body.push(make_node(
                                    Kind::SimpleStatement,
                                    Some(node),
                                    &[(Prop::body, Val::Node(seq))],
                                ));
                            }
                        }
                        side_effects = Vec::new();
                    }
                    tail.push(def);
                } else {
                    head.push(def);
                }
            } else if sym
                .borrow()
                .orig
                .first()
                .is_some_and(|o| o.is(Kind::SymbolCatch))
            {
                let value = match def.node(Prop::value) {
                    Some(v) => drop_side_effect_free(&v, self.compressor, false),
                    None => None,
                };
                if let Some(value) = value {
                    side_effects.push(value);
                }
                def.set(Prop::value, Val::Null);
                head.push(def);
            } else {
                let value = match def.node(Prop::value) {
                    Some(v) => drop_side_effect_free(&v, self.compressor, false),
                    None => None,
                };
                if let Some(value) = value {
                    side_effects.push(value);
                }
                sym.borrow_mut().eliminated += 1;
            }
        }
        if !head.is_empty() || !tail.is_empty() {
            head.extend(tail);
            node.set(Prop::definitions, Val::nodes(head));
            body.push(node.clone());
        }
        if !side_effects.is_empty() {
            let seq = make_sequence(node, side_effects.clone());
            body.push(make_node(
                Kind::SimpleStatement,
                Some(node),
                &[(Prop::body, Val::Node(seq))],
            ));
        }
        match body.len() {
            0 => empty_or_skip(node, in_list),
            1 => Out::Node(body.remove(0)),
            _ => {
                if in_list {
                    Out::Splice(body)
                } else {
                    Out::Node(make_node(
                        Kind::BlockStatement,
                        Some(node),
                        &[(Prop::body, Val::nodes(body))],
                    ))
                }
            }
        }
    }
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

    fn setup(options: &[(&'static str, Val)]) -> (Node, Compressor) {
        let v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap_or_default();
        let top = node_from_json(&v);
        let mut o = Options::new();
        for (k, v) in options {
            o.set(*k, v.clone());
        }
        let mut compressor = Compressor::new(&o, CompressorInit::default()).unwrap();
        assert!(
            top.figure_out_scope(&ScopeOptions::default(), None, None)
                .is_ok()
        );
        reset_opt_flags(&top, &mut compressor);
        (top, compressor)
    }

    fn kinds(nodes: &[Node]) -> Vec<&'static str> {
        nodes.iter().map(|n| &n.kind().name()[4..]).collect()
    }

    #[test]
    fn unused_vars_go_and_their_side_effects_stay() {
        let (top, mut c) = setup(&[]);
        let defun = top.nodes(Prop::body)[0].clone();
        assert_eq!(kinds(&defun.nodes(Prop::body)), ["Var", "Var", "Return"]);
        drop_unused(&defun, &mut c);
        // `var x=1,y=g()` becomes `g()`, `var z` goes
        assert_eq!(
            kinds(&defun.nodes(Prop::body)),
            ["SimpleStatement", "Return"]
        );
        let call = defun.nodes(Prop::body)[0].node(Prop::body).unwrap();
        assert!(call.is(Kind::Call));
        // the arguments are unused but kept (`keep_fargs`): flagged
        for a in defun.nodes(Prop::argnames) {
            assert!(has_flag(&a, UNUSED));
        }
        assert_eq!(defun.nodes(Prop::argnames).len(), 2);
    }

    #[test]
    fn keep_fargs_false_trims_the_unused_trailing_arguments() {
        let (top, mut c) = setup(&[("keep_fargs", Val::Bool(false))]);
        let defun = top.nodes(Prop::body)[0].clone();
        drop_unused(&defun, &mut c);
        assert!(defun.nodes(Prop::argnames).is_empty());
    }

    #[test]
    fn nothing_is_dropped_without_the_unused_option() {
        let (top, mut c) = setup(&[("unused", Val::Bool(false))]);
        let defun = top.nodes(Prop::body)[0].clone();
        drop_unused(&defun, &mut c);
        assert_eq!(kinds(&defun.nodes(Prop::body)), ["Var", "Var", "Return"]);
    }

    #[test]
    fn a_used_toplevel_function_stays_with_or_without_the_toplevel_option() {
        let (top, mut c) = setup(&[]);
        drop_unused(&top, &mut c);
        assert_eq!(kinds(&top.nodes(Prop::body)), ["Defun", "SimpleStatement"]);
        let (top, mut c) = setup(&[("toplevel", Val::Bool(true))]);
        drop_unused(&top, &mut c);
        // `f(1)` uses `f`
        assert_eq!(kinds(&top.nodes(Prop::body)), ["Defun", "SimpleStatement"]);
    }
}
