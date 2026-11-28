//! `lib/ast.js`: the tree walkers (`TreeWalker`, `walk`, `walk_parent`, `walk_body`, every `_walk` and
//! `_children_backwards`) and the small helpers that live next to them (`args_as_names`,
//! `all_symbols`, `visit_nondeferred_class_parts`, `is_self_referential`...).
//!
//! # Design (read this before writing a visitor)
//!
//! Terser's `TreeWalker` is a callback `(node, descend) => ...` that closes over its own state, and
//! subclasses (the `Compressor`, the `Printer`'s scanners) add methods and fields. Rust cannot let a
//! callback borrow the walker that is calling it, so the pieces are split:
//!
//! * [`WalkState`] is the walker's own data: `stack` and the `directives` chain. It has every
//!   method `TreeWalker` offers (`parent(n)`, `push`, `pop`, `self_node()` for JS `self()`,
//!   `find_parent`, `find_scope`, `is_within_loop`, `has_directive`, `loopcontrol_target`,
//!   `in_boolean_context`). A struct that behaves as a walker (the compressor) embeds one.
//! * [`Visitor`] is the trait the walking functions are generic over: it hands out the `WalkState`
//!   and has `visit(&mut self, node, descend) -> Ret`, the JS callback. Because `visit` takes
//!   `&mut self` the visitor can hold ordinary `&mut` state, and a compressor implements `Visitor`
//!   (and [`crate::transform::Transformer`]) on its own struct. All the `WalkState` methods are also
//!   available on every `Visitor` (`tw.parent(0)`).
//! * [`Descend`] is JS's `descend`: `descend.call(tw)` walks the children of the node being
//!   visited. As in Terser, a callback that calls `descend` must then return `Ret::Skip` (JS
//!   `true`), or the children are visited a second time.
//! * [`TreeWalker`] is the ready-made closure form (`new TreeWalker(callback)` in JS): the closure
//!   gets the walker as its first argument (where JS closes over `tw`), and per-walk state lives in
//!   `tw.user`, so closures stay `Fn` and still mutate state without `RefCell`s.
//!
//! A callback's return value is a [`Ret`]: `Continue` (JS `undefined`/`false`), `Skip` (JS `true` or
//! any truthy value: do not visit the children) or `Abort` (JS `walk_abort`).
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::val::Val;
use std::rc::Rc;

/// What a walker callback returned.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Ret {
    /// `undefined`/`false`: descend into the children.
    #[default]
    Continue,
    /// `true` (or any truthy value): do not visit the children.
    Skip,
    /// `walk_abort`.
    Abort,
}

impl Ret {
    /// JS truthiness of the callback result.
    pub fn truthy(self) -> bool {
        self != Ret::Continue
    }
}

impl From<bool> for Ret {
    fn from(b: bool) -> Ret {
        if b { Ret::Skip } else { Ret::Continue }
    }
}

/// `descend` of a callback: walks the children of `node` (nothing for a leaf).
#[derive(Clone, Copy)]
pub struct Descend<'a>(pub &'a Node);

impl Descend<'_> {
    /// `descend()`.
    pub fn call<V: Visitor + ?Sized>(&self, v: &mut V) {
        descend_children(self.0, v);
    }
    pub fn node(&self) -> &Node {
        self.0
    }
}

/// The data of a `TreeWalker`: `stack` and the `directives` prototype chain.
#[derive(Clone)]
pub struct WalkState {
    /// `tw.stack`: the nodes being visited, outermost first; the last one is `tw.self()`.
    pub stack: Vec<Node>,
    /// One frame per `Object.create(this.directives)`; a lookup falls through to the outer frames.
    frames: Vec<Vec<(Rc<str>, Val)>>,
}

impl Default for WalkState {
    fn default() -> WalkState {
        WalkState::new()
    }
}

impl WalkState {
    pub fn new() -> WalkState {
        WalkState {
            stack: Vec::new(),
            frames: vec![Vec::new()],
        }
    }

    /// `tw.directives[name]` (`undefined` when absent; `figure_out_scope` stores `true` for modules).
    pub fn directive(&self, name: &str) -> Val {
        for f in self.frames.iter().rev() {
            if let Some((_, v)) = f.iter().find(|(k, _)| &**k == name) {
                return v.clone();
            }
        }
        Val::Undef
    }

    /// `tw.directives[name] = value` (an own property of the innermost frame).
    pub fn set_directive(&mut self, name: &str, value: Val) {
        if self.frames.is_empty() {
            self.frames.push(Vec::new());
        }
        if let Some(f) = self.frames.last_mut() {
            if let Some(slot) = f.iter_mut().find(|(k, _)| &**k == name) {
                slot.1 = value;
            } else {
                f.push((Rc::from(name), value));
            }
        }
    }

    /// `tw.push(node)`.
    pub fn push(&mut self, node: &Node) {
        if node.is(Kind::Lambda) {
            self.frames.push(Vec::new());
        } else if node.is(Kind::Directive) {
            let name = directive_name(node);
            if !self.directive(&name).truthy() {
                self.set_directive(&name, Val::Node(node.clone()));
            }
        } else if node.is(Kind::Class) {
            self.frames.push(Vec::new());
            if !self.directive("use strict").truthy() {
                self.set_directive("use strict", Val::Node(node.clone()));
            }
        }
        self.stack.push(node.clone());
    }

    /// `tw.pop()`.
    pub fn pop(&mut self) -> Option<Node> {
        let node = self.stack.pop();
        if let Some(n) = &node
            && (n.is(Kind::Lambda) || n.is(Kind::Class))
            && self.frames.len() > 1
        {
            self.frames.pop();
        }
        node
    }

    /// `tw.parent(n)`: `undefined` is `None`.
    pub fn parent(&self, n: usize) -> Option<Node> {
        let len = self.stack.len();
        if len >= 2 + n {
            Some(self.stack[len - 2 - n].clone())
        } else {
            None
        }
    }

    /// `tw.self()`.
    pub fn self_node(&self) -> Option<Node> {
        self.stack.last().cloned()
    }

    /// `tw.find_parent(type)`.
    pub fn find_parent(&self, kind: Kind) -> Option<Node> {
        self.stack.iter().rev().find(|x| x.is(kind)).cloned()
    }

    /// `tw.is_within_loop()`.
    pub fn is_within_loop(&self) -> bool {
        let mut i = self.stack.len();
        if i == 0 {
            return false;
        }
        i -= 1;
        let mut child = self.stack[i].clone();
        while i > 0 {
            i -= 1;
            let node = self.stack[i].clone();
            if node.is(Kind::Lambda) {
                return false;
            }
            if node.is(Kind::IterationStatement)
                && !(node.is(Kind::For)
                    && node
                        .get(Prop::init)
                        .as_node()
                        .is_some_and(|n| n.same(&child)))
                && !((node.is(Kind::ForIn) || node.is(Kind::ForOf))
                    && node
                        .get(Prop::object)
                        .as_node()
                        .is_some_and(|n| n.same(&child)))
            {
                return true;
            }
            child = node;
        }
        false
    }

    /// `tw.find_scope()`.
    pub fn find_scope(&self) -> Option<Node> {
        for p in self.stack.iter().rev() {
            if p.is(Kind::Toplevel) || p.is(Kind::Lambda) {
                return Some(p.clone());
            }
            if let Some(b) = p.node(Prop::block_scope) {
                return Some(b);
            }
        }
        None
    }

    /// `tw.has_directive(type)`: the directive node (or `true` for a module's implicit one), or `undefined`.
    pub fn has_directive(&self, ty: &str) -> Val {
        let dir = self.directive(ty);
        if dir.truthy() {
            return dir;
        }
        if let Some(node) = self.stack.last()
            && node.is(Kind::Scope)
        {
            for st in node.nodes(Prop::body) {
                if !st.is(Kind::Directive) {
                    break;
                }
                if st.str(Prop::value).as_deref() == Some(ty) {
                    return Val::Node(st);
                }
            }
        }
        Val::Undef
    }

    /// `tw.loopcontrol_target(node)`.
    pub fn loopcontrol_target(&self, node: &Node) -> Option<Node> {
        if let Some(label) = node.node(Prop::label) {
            let name = label.str(Prop::name);
            for x in self.stack.iter().rev() {
                if x.is(Kind::LabeledStatement) {
                    let xl = x.node(Prop::label).and_then(|l| l.str(Prop::name));
                    if xl.is_some() && xl == name {
                        return x.node(Prop::body);
                    }
                }
            }
        } else {
            for x in self.stack.iter().rev() {
                if x.is(Kind::IterationStatement) || (node.is(Kind::Break) && x.is(Kind::Switch)) {
                    return Some(x.clone());
                }
            }
        }
        None
    }

    /// `Compressor.in_boolean_context()` without its `option("booleans")` check: the caller tests
    /// the option (`if !self.option("booleans") { return false }`) first.
    pub fn in_boolean_context(&self) -> bool {
        let Some(mut this) = self.self_node() else {
            return false;
        };
        let mut i = 0;
        while let Some(p) = self.parent(i) {
            let is_this = |v: Val| v.as_node().is_some_and(|n| n.same(&this));
            if p.is(Kind::SimpleStatement)
                || (p.is(Kind::Conditional) && is_this(p.get(Prop::condition)))
                || (p.is(Kind::DWLoop) && is_this(p.get(Prop::condition)))
                || (p.is(Kind::For) && is_this(p.get(Prop::condition)))
                || (p.is(Kind::If) && is_this(p.get(Prop::condition)))
                || (p.is(Kind::UnaryPrefix)
                    && p.str(Prop::operator).as_deref() == Some("!")
                    && is_this(p.get(Prop::expression)))
            {
                return true;
            }
            let logical = p.is(Kind::Binary)
                && matches!(p.str(Prop::operator).as_deref(), Some("&&") | Some("||"));
            if logical || p.is(Kind::Conditional) || p.tail_node().same(&this) {
                this = p;
            } else {
                return false;
            }
            i += 1;
        }
        false
    }
}

fn directive_name(node: &Node) -> String {
    match node.get(Prop::value) {
        Val::Str(s) => s.to_string(),
        _ => "undefined".to_string(),
    }
}

/// A walker: the `WalkState` plus the callback. A struct that behaves like a `TreeWalker` (the
/// compressor) implements this on itself; [`TreeWalker`] is the closure-based one.
pub trait Visitor {
    fn ws(&self) -> &WalkState;
    fn ws_mut(&mut self) -> &mut WalkState;
    /// The `visit` callback of `new TreeWalker(visit)`. The default descends (what a callback that
    /// returns `undefined` does).
    fn visit(&mut self, _node: &Node, _descend: Descend<'_>) -> Ret {
        Ret::Continue
    }

    fn parent(&self, n: usize) -> Option<Node> {
        self.ws().parent(n)
    }
    fn push(&mut self, node: &Node) {
        self.ws_mut().push(node)
    }
    fn pop(&mut self) -> Option<Node> {
        self.ws_mut().pop()
    }
    /// `tw.self()`.
    fn self_node(&self) -> Option<Node> {
        self.ws().self_node()
    }
    fn find_parent(&self, kind: Kind) -> Option<Node> {
        self.ws().find_parent(kind)
    }
    fn is_within_loop(&self) -> bool {
        self.ws().is_within_loop()
    }
    fn find_scope(&self) -> Option<Node> {
        self.ws().find_scope()
    }
    fn has_directive(&self, ty: &str) -> Val {
        self.ws().has_directive(ty)
    }
    fn loopcontrol_target(&self, node: &Node) -> Option<Node> {
        self.ws().loopcontrol_target(node)
    }
    fn in_boolean_context(&self) -> bool {
        self.ws().in_boolean_context()
    }
    fn directive(&self, name: &str) -> Val {
        self.ws().directive(name)
    }
    fn set_directive(&mut self, name: &str, value: Val) {
        self.ws_mut().set_directive(name, value)
    }
}

type WalkFn<'a, S> = Rc<dyn Fn(&mut TreeWalker<'a, S>, &Node, Descend<'_>) -> Ret + 'a>;

/// `new TreeWalker(callback)`: the closure form of a visitor. `S` is the walk's own state
/// (`tw.user`), so the callback can stay a plain `Fn`.
pub struct TreeWalker<'a, S = ()> {
    pub state: WalkState,
    pub user: S,
    f: WalkFn<'a, S>,
}

impl<'a, S> TreeWalker<'a, S> {
    pub fn new(
        user: S,
        f: impl Fn(&mut TreeWalker<'a, S>, &Node, Descend<'_>) -> Ret + 'a,
    ) -> Self {
        TreeWalker {
            state: WalkState::new(),
            user,
            f: Rc::new(f),
        }
    }
}

impl<'a> TreeWalker<'a, ()> {
    /// A walker without state of its own.
    pub fn from_fn(f: impl Fn(&mut TreeWalker<'a, ()>, &Node, Descend<'_>) -> Ret + 'a) -> Self {
        TreeWalker::new((), f)
    }
}

impl<S> Visitor for TreeWalker<'_, S> {
    fn ws(&self) -> &WalkState {
        &self.state
    }
    fn ws_mut(&mut self) -> &mut WalkState {
        &mut self.state
    }
    fn visit(&mut self, node: &Node, descend: Descend<'_>) -> Ret {
        let f = self.f.clone();
        f(self, node, descend)
    }
}

impl Visitor for WalkState {
    fn ws(&self) -> &WalkState {
        self
    }
    fn ws_mut(&mut self) -> &mut WalkState {
        self
    }
}

/// `tw._visit(node, descend)` for a node that has children to walk.
pub fn visit_node<V: Visitor + ?Sized>(v: &mut V, node: &Node) -> Ret {
    v.push(node);
    let ret = v.visit(node, Descend(node));
    if !ret.truthy() {
        descend_children(node, v);
    }
    v.pop();
    ret
}

/// `node.walk(visitor)` / `node._walk(visitor)`.
pub fn walk_node<V: Visitor + ?Sized>(node: &Node, v: &mut V) -> Ret {
    visit_node(v, node)
}

impl Node {
    /// `node.walk(visitor)`.
    pub fn walk<V: Visitor + ?Sized>(&self, v: &mut V) -> Ret {
        walk_node(self, v)
    }
}

/// `walk_body(node, visitor)`.
pub fn walk_body<V: Visitor + ?Sized>(node: &Node, v: &mut V) {
    w_list(node, Prop::body, v);
}

fn w<V: Visitor + ?Sized>(node: &Node, p: Prop, v: &mut V) {
    if let Some(n) = node.node(p) {
        walk_node(&n, v);
    }
}

fn w_list<V: Visitor + ?Sized>(node: &Node, p: Prop, v: &mut V) {
    if let Val::List(l) = node.get(p) {
        let len = l.borrow().len();
        for i in 0..len {
            let item = l.borrow().get(i).cloned();
            if let Some(Val::Node(n)) = item {
                walk_node(&n, v);
            }
        }
    }
}

/// The class that defines `_walk`/`_children_backwards`/`transform` for `kind`: the nearest one up
/// the chain, as the prototype lookup would find.
pub fn walk_owner(kind: Kind) -> Option<Kind> {
    kind.chain().find(|k| {
        matches!(
            k,
            Kind::SimpleStatement
                | Kind::Block
                | Kind::LabeledStatement
                | Kind::Do
                | Kind::While
                | Kind::For
                | Kind::ForIn
                | Kind::With
                | Kind::Expansion
                | Kind::Lambda
                | Kind::Destructuring
                | Kind::PrefixedTemplateString
                | Kind::TemplateString
                | Kind::Exit
                | Kind::LoopControl
                | Kind::Await
                | Kind::Yield
                | Kind::If
                | Kind::Switch
                | Kind::Case
                | Kind::Try
                | Kind::Catch
                | Kind::DefinitionsLike
                | Kind::VarDefLike
                | Kind::NameMapping
                | Kind::Import
                | Kind::DynamicImport
                | Kind::Export
                | Kind::Call
                | Kind::Sequence
                | Kind::Dot
                | Kind::DotHash
                | Kind::Sub
                | Kind::Chain
                | Kind::Unary
                | Kind::Binary
                | Kind::Conditional
                | Kind::Array
                | Kind::Object
                | Kind::ObjectProperty
                | Kind::Class
                | Kind::ClassProperty
                | Kind::ClassPrivateProperty
                | Kind::PrivateIn
                | Kind::ClassStaticBlock
        )
    })
}

/// The body of `_walk`: visits the children of `node` in Terser's order.
pub fn descend_children<V: Visitor + ?Sized>(node: &Node, v: &mut V) {
    let Some(owner) = walk_owner(node.kind()) else {
        return;
    };
    match owner {
        Kind::SimpleStatement => w(node, Prop::body, v),
        Kind::Block | Kind::ClassStaticBlock => w_list(node, Prop::body, v),
        Kind::LabeledStatement => {
            w(node, Prop::label, v);
            w(node, Prop::body, v);
        }
        Kind::Do => {
            w(node, Prop::body, v);
            w(node, Prop::condition, v);
        }
        Kind::While => {
            w(node, Prop::condition, v);
            w(node, Prop::body, v);
        }
        Kind::For => {
            w(node, Prop::init, v);
            w(node, Prop::condition, v);
            w(node, Prop::step, v);
            w(node, Prop::body, v);
        }
        Kind::ForIn => {
            w(node, Prop::init, v);
            w(node, Prop::object, v);
            w(node, Prop::body, v);
        }
        Kind::With => {
            w(node, Prop::expression, v);
            w(node, Prop::body, v);
        }
        Kind::Expansion
        | Kind::Await
        | Kind::Yield
        | Kind::Chain
        | Kind::Unary
        | Kind::Dot
        | Kind::DotHash => w(node, Prop::expression, v),
        Kind::Lambda => {
            w(node, Prop::name, v);
            w_list(node, Prop::argnames, v);
            walk_body(node, v);
        }
        Kind::Destructuring => w_list(node, Prop::names, v),
        Kind::PrefixedTemplateString => {
            w(node, Prop::prefix, v);
            w(node, Prop::template_string, v);
        }
        Kind::TemplateString => w_list(node, Prop::segments, v),
        Kind::Exit => w(node, Prop::value, v),
        Kind::LoopControl => w(node, Prop::label, v),
        Kind::If => {
            w(node, Prop::condition, v);
            w(node, Prop::body, v);
            w(node, Prop::alternative, v);
        }
        Kind::Switch | Kind::Case => {
            w(node, Prop::expression, v);
            walk_body(node, v);
        }
        Kind::Try => {
            w(node, Prop::body, v);
            w(node, Prop::bcatch, v);
            w(node, Prop::bfinally, v);
        }
        Kind::Catch => {
            w(node, Prop::argname, v);
            walk_body(node, v);
        }
        Kind::DefinitionsLike => w_list(node, Prop::definitions, v),
        Kind::VarDefLike => {
            w(node, Prop::name, v);
            w(node, Prop::value, v);
        }
        Kind::NameMapping => {
            w(node, Prop::foreign_name, v);
            w(node, Prop::name, v);
        }
        Kind::Import => {
            w(node, Prop::imported_name, v);
            w_list(node, Prop::imported_names, v);
            w(node, Prop::module_name, v);
        }
        Kind::DynamicImport => w_list(node, Prop::args, v),
        Kind::Export => {
            w(node, Prop::exported_definition, v);
            w(node, Prop::exported_value, v);
            w_list(node, Prop::exported_names, v);
            w(node, Prop::module_name, v);
        }
        Kind::Call => {
            w_list(node, Prop::args, v);
            w(node, Prop::expression, v); // TODO why do we need to crawl this last?
        }
        Kind::Sequence => w_list(node, Prop::expressions, v),
        Kind::Sub => {
            w(node, Prop::expression, v);
            w(node, Prop::property, v);
        }
        Kind::Binary => {
            w(node, Prop::left, v);
            w(node, Prop::right, v);
        }
        Kind::Conditional => {
            w(node, Prop::condition, v);
            w(node, Prop::consequent, v);
            w(node, Prop::alternative, v);
        }
        Kind::Array => w_list(node, Prop::elements, v),
        Kind::Object => w_list(node, Prop::properties, v),
        Kind::ObjectProperty | Kind::ClassProperty => {
            w(node, Prop::key, v); // only when the key is a node
            w(node, Prop::value, v);
        }
        Kind::ClassPrivateProperty => w(node, Prop::value, v),
        Kind::PrivateIn => {
            w(node, Prop::key, v);
            w(node, Prop::value, v);
        }
        Kind::Class => {
            w(node, Prop::name, v);
            w(node, Prop::extends_, v);
            w_list(node, Prop::properties, v);
        }
        _ => {}
    }
}

/// `node._children_backwards(push)`: the nodes pushed, in push order.
pub fn children_backwards(node: &Node) -> Vec<Node> {
    let mut out = Vec::new();
    let Some(owner) = walk_owner(node.kind()) else {
        return out;
    };
    let one = |out: &mut Vec<Node>, p: Prop| {
        if let Some(n) = node.node(p) {
            out.push(n);
        }
    };
    let rev = |out: &mut Vec<Node>, p: Prop| {
        for n in node.nodes(p).into_iter().rev() {
            out.push(n);
        }
    };
    match owner {
        Kind::SimpleStatement => one(&mut out, Prop::body),
        Kind::Block | Kind::ClassStaticBlock => rev(&mut out, Prop::body),
        Kind::LabeledStatement | Kind::Do => {
            // LabeledStatement: body, label.  Do: condition, body (pushed so that body is walked first).
            if owner == Kind::Do {
                one(&mut out, Prop::condition);
                one(&mut out, Prop::body);
            } else {
                one(&mut out, Prop::body);
                one(&mut out, Prop::label);
            }
        }
        Kind::While => {
            one(&mut out, Prop::body);
            one(&mut out, Prop::condition);
        }
        Kind::For => {
            one(&mut out, Prop::body);
            one(&mut out, Prop::step);
            one(&mut out, Prop::condition);
            one(&mut out, Prop::init);
        }
        Kind::ForIn => {
            one(&mut out, Prop::body);
            one(&mut out, Prop::object);
            one(&mut out, Prop::init);
        }
        Kind::With => {
            one(&mut out, Prop::body);
            one(&mut out, Prop::expression);
        }
        Kind::Expansion
        | Kind::Await
        | Kind::Yield
        | Kind::Chain
        | Kind::Unary
        | Kind::Dot
        | Kind::DotHash => one(&mut out, Prop::expression),
        Kind::Lambda => {
            rev(&mut out, Prop::body);
            rev(&mut out, Prop::argnames);
            one(&mut out, Prop::name);
        }
        Kind::Destructuring => rev(&mut out, Prop::names),
        Kind::PrefixedTemplateString => {
            one(&mut out, Prop::template_string);
            one(&mut out, Prop::prefix);
        }
        Kind::TemplateString => rev(&mut out, Prop::segments),
        Kind::Exit => one(&mut out, Prop::value),
        Kind::LoopControl => one(&mut out, Prop::label),
        Kind::If => {
            one(&mut out, Prop::alternative);
            one(&mut out, Prop::body);
            one(&mut out, Prop::condition);
        }
        Kind::Switch | Kind::Case => {
            rev(&mut out, Prop::body);
            one(&mut out, Prop::expression);
        }
        Kind::Try => {
            one(&mut out, Prop::bfinally);
            one(&mut out, Prop::bcatch);
            one(&mut out, Prop::body);
        }
        Kind::Catch => {
            rev(&mut out, Prop::body);
            one(&mut out, Prop::argname);
        }
        Kind::DefinitionsLike => rev(&mut out, Prop::definitions),
        Kind::VarDefLike => {
            one(&mut out, Prop::value);
            one(&mut out, Prop::name);
        }
        Kind::NameMapping => {
            one(&mut out, Prop::name);
            one(&mut out, Prop::foreign_name);
        }
        Kind::Import => {
            one(&mut out, Prop::module_name);
            rev(&mut out, Prop::imported_names);
            one(&mut out, Prop::imported_name);
        }
        Kind::DynamicImport => rev(&mut out, Prop::args),
        Kind::Export => {
            one(&mut out, Prop::module_name);
            rev(&mut out, Prop::exported_names);
            one(&mut out, Prop::exported_value);
            one(&mut out, Prop::exported_definition);
        }
        Kind::Call => {
            rev(&mut out, Prop::args);
            one(&mut out, Prop::expression);
        }
        Kind::Sequence => rev(&mut out, Prop::expressions),
        Kind::Sub => {
            one(&mut out, Prop::property);
            one(&mut out, Prop::expression);
        }
        Kind::Binary => {
            one(&mut out, Prop::right);
            one(&mut out, Prop::left);
        }
        Kind::Conditional => {
            one(&mut out, Prop::alternative);
            one(&mut out, Prop::consequent);
            one(&mut out, Prop::condition);
        }
        Kind::Array => rev(&mut out, Prop::elements),
        Kind::Object => rev(&mut out, Prop::properties),
        Kind::ObjectProperty | Kind::ClassProperty => {
            one(&mut out, Prop::value);
            one(&mut out, Prop::key);
        }
        Kind::ClassPrivateProperty => one(&mut out, Prop::value),
        Kind::PrivateIn => {
            one(&mut out, Prop::value);
            one(&mut out, Prop::key);
        }
        Kind::Class => {
            rev(&mut out, Prop::properties);
            one(&mut out, Prop::extends_);
            one(&mut out, Prop::name);
        }
        _ => {}
    }
    out
}

/// `walk(node, cb)`: depth-first search with an explicit stack. `cb` returns `Ret::Skip` (JS `true`)
/// to skip the children, or `Ret::Abort` (`walk_abort`) to stop; the result is whether it aborted.
pub fn walk<F: FnMut(&Node, &mut Vec<Node>) -> Ret>(node: &Node, cb: F) -> bool {
    let mut to_visit = vec![node.clone()];
    walk_with(cb, &mut to_visit)
}

/// `walk(node, cb, to_visit)`: the same with the caller's stack, which the callback may push to or
/// keep to resume the walk later.
pub fn walk_with<F: FnMut(&Node, &mut Vec<Node>) -> Ret>(
    mut cb: F,
    to_visit: &mut Vec<Node>,
) -> bool {
    while let Some(node) = to_visit.pop() {
        let ret = cb(&node, to_visit);
        if ret.truthy() {
            if ret == Ret::Abort {
                return true;
            }
            continue;
        }
        to_visit.extend(children_backwards(&node));
    }
    false
}

/// The `info` argument of a `walk_parent` callback.
pub struct ParentInfo<'a> {
    stack: &'a [Node],
    initial_stack: Option<&'a [Node]>,
    current: &'a Node,
}

impl ParentInfo<'_> {
    /// `info.parent(n)`; `parent(-1)` is the node being visited.
    pub fn parent(&self, n: isize) -> Option<Node> {
        if n == -1 {
            return Some(self.current.clone());
        }
        let mut n = n.max(0) as usize;
        if let Some(init) = self.initial_stack
            && n >= self.stack.len()
        {
            n -= self.stack.len();
            return init.len().checked_sub(n + 1).map(|i| init[i].clone());
        }
        self.stack
            .len()
            .checked_sub(1 + n)
            .map(|i| self.stack[i].clone())
    }
}

/// `walk_parent(node, cb, initial_stack)`.
pub fn walk_parent<F: FnMut(&Node, &ParentInfo<'_>) -> Ret>(
    node: &Node,
    mut cb: F,
    initial_stack: Option<&[Node]>,
) -> bool {
    let mut to_visit = vec![node.clone()];
    let mut stack: Vec<Node> = initial_stack.map(|s| s.to_vec()).unwrap_or_default();
    let mut parent_pop_indices: Vec<usize> = Vec::new();
    while let Some(current) = to_visit.pop() {
        while let Some(&last) = parent_pop_indices.last() {
            if to_visit.len() == last {
                stack.pop();
                parent_pop_indices.pop();
            } else {
                break;
            }
        }
        let ret = {
            let info = ParentInfo {
                stack: &stack,
                initial_stack,
                current: &current,
            };
            cb(&current, &info)
        };
        if ret.truthy() {
            if ret == Ret::Abort {
                return true;
            }
            continue;
        }
        let visit_length = to_visit.len();
        to_visit.extend(children_backwards(&current));
        if to_visit.len() > visit_length {
            stack.push(current);
            // JS: visit_length - 1 (a usize underflow is the -1 of an empty stack, which never matches)
            parent_pop_indices.push(visit_length.wrapping_sub(1));
        }
    }
    false
}

// ---------------------------------------------------------------------------------------------
// Helpers defined next to the node classes in lib/ast.js

/// `prop.computed_key()` of an `AST_ObjectProperty` subclass or `AST_ClassStaticBlock`.
pub fn computed_key(prop: &Node) -> bool {
    for k in prop.kind().chain() {
        match k {
            Kind::ObjectKeyVal => return prop.get(Prop::key).as_node().is_some(),
            Kind::PrivateSetter | Kind::PrivateGetter | Kind::PrivateMethod => return false,
            Kind::ObjectSetter | Kind::ObjectGetter | Kind::ConciseMethod => {
                return !prop
                    .node(Prop::key)
                    .is_some_and(|k| k.is(Kind::SymbolMethod));
            }
            Kind::ClassProperty => {
                return !prop
                    .node(Prop::key)
                    .is_some_and(|k| k.is(Kind::SymbolClassProperty));
            }
            Kind::ClassPrivateProperty | Kind::ClassStaticBlock => return false,
            _ => {}
        }
    }
    false
}

/// `AST_Lambda.args_as_names()`.
pub fn args_as_names(lambda: &Node) -> Vec<Node> {
    let argnames = lambda.nodes(Prop::argnames);
    if argnames.iter().all(|a| a.is(Kind::SymbolDeclaration)) {
        return argnames;
    }
    let mut out = Vec::new();
    for a in argnames {
        if a.is(Kind::Destructuring) {
            out.extend(all_symbols(&a));
        } else if a.is(Kind::Expansion) {
            if let Some(e) = a.node(Prop::expression) {
                out.extend(all_symbols(&e));
            }
        } else if a.is(Kind::DefaultAssign) {
            if let Some(l) = a.node(Prop::left) {
                out.extend(all_symbols(&l));
            }
        } else {
            out.push(a);
        }
    }
    out
}

/// `all_symbols()` of `AST_Destructuring`, `AST_SymbolDeclaration` and `AST_DefaultAssign`.
pub fn all_symbols(node: &Node) -> Vec<Node> {
    for k in node.kind().chain() {
        match k {
            Kind::Destructuring => {
                let mut out = Vec::new();
                walk(node, |n, _| {
                    if n.is(Kind::SymbolDeclaration) {
                        out.push(n.clone());
                    }
                    Ret::from(n.is(Kind::Lambda))
                });
                return out;
            }
            Kind::SymbolDeclaration => return vec![node.clone()],
            Kind::DefaultAssign => {
                return node
                    .node(Prop::left)
                    .map(|l| all_symbols(&l))
                    .unwrap_or_default();
            }
            _ => {}
        }
    }
    Vec::new()
}

/// `AST_VarDefLike.declarations_as_names()`.
pub fn declarations_as_names(def: &Node) -> Vec<Node> {
    match def.node(Prop::name) {
        Some(n) if n.is(Kind::SymbolDeclaration) => vec![n],
        Some(n) => all_symbols(&n),
        None => Vec::new(),
    }
}

/// `AST_Lambda.is_braceless()`: the first statement is `return <value>`.
pub fn is_braceless(lambda: &Node) -> bool {
    lambda
        .nodes(Prop::body)
        .first()
        .is_some_and(|s| s.is(Kind::Return) && s.get(Prop::value).truthy())
}

/// `AST_Lambda.length_property()`.
pub fn length_property(lambda: &Node) -> usize {
    lambda
        .nodes(Prop::argnames)
        .iter()
        .filter(|a| a.is(Kind::SymbolFunarg) || a.is(Kind::Destructuring))
        .count()
}

/// `AST_Class.visit_nondeferred_class_parts(visitor)`: the parts executed when the class is defined.
pub fn visit_nondeferred_class_parts<V: Visitor + ?Sized>(class: &Node, v: &mut V) {
    if let Some(e) = class.node(Prop::extends_) {
        walk_node(&e, v);
    }
    for prop in class.nodes(Prop::properties) {
        if prop.is(Kind::ClassStaticBlock) {
            walk_node(&prop, v);
            continue;
        }
        if computed_key(&prop) {
            v.push(&prop);
            if let Some(k) = prop.node(Prop::key) {
                walk_node(&k, v);
            }
            v.pop();
        }
        let is_static_field = prop.get(Prop::static_).truthy()
            && prop.get(Prop::value).truthy()
            && (prop.is(Kind::ClassPrivateProperty) || prop.is(Kind::ClassProperty));
        if is_static_field {
            v.push(&prop);
            if let Some(val) = prop.node(Prop::value) {
                walk_node(&val, v);
            }
            v.pop();
        }
    }
}

/// `AST_Class.visit_deferred_class_parts(visitor)`: the parts executed on `new` or a static call.
pub fn visit_deferred_class_parts<V: Visitor + ?Sized>(class: &Node, v: &mut V) {
    for prop in class.nodes(Prop::properties) {
        if prop.is(Kind::ConciseMethod) || prop.is(Kind::PrivateMethod) {
            walk_node(&prop, v);
        } else if (prop.is(Kind::ClassProperty) || prop.is(Kind::ClassPrivateProperty))
            && !prop.get(Prop::static_).truthy()
            && prop.get(Prop::value).truthy()
        {
            v.push(&prop);
            if let Some(val) = prop.node(Prop::value) {
                walk_node(&val, v);
            }
            v.pop();
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Annotations (`_annotations`, the bit field of `/*@__PURE__*/`-style comments)

/// `_PURE`, `_INLINE`, `_NOINLINE`, `_KEY`, `_MANGLEPROP` of `lib/ast.js`.
pub const PURE: u32 = 0b0000_0001;
pub const INLINE: u32 = 0b0000_0010;
pub const NOINLINE: u32 = 0b0000_0100;
pub const KEY: u32 = 0b0000_1000;
pub const MANGLEPROP: u32 = 0b0001_0000;

/// `node._annotations`: the declared property on the classes that have it (`Call`, `New`), the extra
/// `_annotations` on every other node (the parser annotates dots, subscripts, strings and more).
pub fn annotations(node: &Node) -> u32 {
    let v = if node.has(Prop::u_annotations) {
        node.get(Prop::u_annotations)
    } else {
        node.x("_annotations")
    };
    v.as_num().map_or(0, |n| n as u32)
}

fn set_annotations(node: &Node, bits: u32) {
    if node.has(Prop::u_annotations) {
        node.set(Prop::u_annotations, Val::Num(bits as f64));
    } else {
        node.set_x("_annotations", Val::Num(bits as f64));
    }
}

/// `has_annotation(node, annotation)`: `node._annotations & annotation`.
pub fn has_annotation(node: &Node, annotation: u32) -> bool {
    annotations(node) & annotation != 0
}

/// `set_annotation(node, annotation)`.
pub fn set_annotation(node: &Node, annotation: u32) {
    set_annotations(node, annotations(node) | annotation);
}

/// `clear_annotation(node, annotation)`.
pub fn clear_annotation(node: &Node, annotation: u32) {
    set_annotations(node, annotations(node) & !annotation);
}
