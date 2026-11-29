//! `lib/transform.js` (`TreeTransformer` and every `def_transform`), `MAP` (`do_list`),
//! `make_node`, and the `clone`/`_clone` of `lib/ast.js`.
//!
//! The transformer is a [`Visitor`] (it is a `TreeWalker` in Terser: same `stack`, `parent(n)`,
//! `self()`, `find_parent`...) with two more callbacks, `before(node, descend, in_list)` and
//! `after(node, in_list)`. A struct that is both walker and transformer (the compressor) implements
//! [`Visitor`] and [`Transformer`] on itself and holds whatever `&mut` state it wants:
//!
//! ```ignore
//! impl Visitor for Compressor { fn ws(&self) -> &WalkState {..} fn ws_mut(&mut self) -> &mut WalkState {..} }
//! impl Transformer for Compressor {
//!     fn before(&mut self, node: &Node, in_list: bool) -> Option<Out> {
//!         // JS: descend(node, this)  ->  transform::descend(node, self)
//!         descend(node, self);
//!         Some(Out::Node(node.clone()))
//!     }
//! }
//! ```
//! For one-off transforms [`TreeTransformer`] takes closures, with the walk's state in `tw.user`.
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::val::Val;
use crate::walk::{Visitor, WalkState};
use std::rc::Rc;

/// What `node.transform(tw)` (and `before`/`after`) produced: a node, `MAP.splice(nodes)` (only
/// meaningful inside a list), or anything else JavaScript would drop from a list (`MAP.skip`,
/// `null`).
#[derive(Clone, Debug)]
pub enum Out {
    Node(Node),
    /// `MAP.splice(array)`: the nodes replace the item in the enclosing list.
    Splice(Vec<Node>),
    /// `MAP.skip` / `null`: the item is dropped from a list.
    Skip,
}

impl Out {
    /// The node, when the result is one.
    pub fn node(self) -> Option<Node> {
        match self {
            Out::Node(n) => Some(n),
            _ => None,
        }
    }
    /// The value stored back into a single-child property (`self.body = self.body.transform(tw)`).
    pub fn into_val(self) -> Val {
        match self {
            Out::Node(n) => Val::Node(n),
            _ => Val::Null,
        }
    }
}

impl From<Node> for Out {
    fn from(n: Node) -> Out {
        Out::Node(n)
    }
}

/// A `TreeTransformer`: a [`Visitor`] with `before` and `after`.
pub trait Transformer: Visitor {
    /// `tw.before(node, descend, in_list)`. `None` is `undefined` (go on and descend); call
    /// [`descend`]`(node, self)` to descend yourself, as JS callbacks do with their `descend` argument.
    fn before(&mut self, _node: &Node, _in_list: bool) -> Option<Out> {
        None
    }
    /// `tw.after(node, in_list)`; `None` keeps the node.
    fn after(&mut self, _node: &Node, _in_list: bool) -> Option<Out> {
        None
    }
}

type BeforeFn<'a, S> = Rc<dyn Fn(&mut TreeTransformer<'a, S>, &Node, bool) -> Option<Out> + 'a>;
type AfterFn<'a, S> = Rc<dyn Fn(&mut TreeTransformer<'a, S>, &Node, bool) -> Option<Out> + 'a>;

/// `new TreeTransformer(before, after)` with closures. `tw.user` holds the transform's own state.
pub struct TreeTransformer<'a, S = ()> {
    pub state: WalkState,
    pub user: S,
    before: Option<BeforeFn<'a, S>>,
    after: Option<AfterFn<'a, S>>,
}

impl<'a, S> TreeTransformer<'a, S> {
    pub fn new(
        user: S,
        before: Option<impl Fn(&mut TreeTransformer<'a, S>, &Node, bool) -> Option<Out> + 'a>,
        after: Option<impl Fn(&mut TreeTransformer<'a, S>, &Node, bool) -> Option<Out> + 'a>,
    ) -> Self {
        TreeTransformer {
            state: WalkState::default(),
            user,
            before: before.map(|f| Rc::new(f) as BeforeFn<'a, S>),
            after: after.map(|f| Rc::new(f) as AfterFn<'a, S>),
        }
    }
    /// A transformer without callbacks (`new TreeTransformer()`): the identity transform.
    pub fn plain(user: S) -> Self {
        TreeTransformer {
            state: WalkState::default(),
            user,
            before: None,
            after: None,
        }
    }
    /// `new TreeTransformer(before)`.
    pub fn with_before(
        user: S,
        before: impl Fn(&mut TreeTransformer<'a, S>, &Node, bool) -> Option<Out> + 'a,
    ) -> Self {
        TreeTransformer {
            state: WalkState::default(),
            user,
            before: Some(Rc::new(before)),
            after: None,
        }
    }
    /// `new TreeTransformer(before, after)`.
    pub fn with_before_after(
        user: S,
        before: impl Fn(&mut TreeTransformer<'a, S>, &Node, bool) -> Option<Out> + 'a,
        after: impl Fn(&mut TreeTransformer<'a, S>, &Node, bool) -> Option<Out> + 'a,
    ) -> Self {
        TreeTransformer {
            state: WalkState::default(),
            user,
            before: Some(Rc::new(before)),
            after: Some(Rc::new(after)),
        }
    }
}

impl<S> Visitor for TreeTransformer<'_, S> {
    fn ws(&self) -> &WalkState {
        &self.state
    }
    fn ws_mut(&mut self) -> &mut WalkState {
        &mut self.state
    }
}

impl<S> Transformer for TreeTransformer<'_, S> {
    fn before(&mut self, node: &Node, in_list: bool) -> Option<Out> {
        let f = self.before.clone()?;
        f(self, node, in_list)
    }
    fn after(&mut self, node: &Node, in_list: bool) -> Option<Out> {
        let f = self.after.clone()?;
        f(self, node, in_list)
    }
}

/// `node.transform(tw, in_list)`: the body of every `def_transform`.
pub fn transform<T: Transformer + ?Sized>(node: &Node, tw: &mut T, in_list: bool) -> Out {
    tw.push(node);
    let transformed = match tw.before(node, in_list) {
        Some(out) => out,
        None => {
            descend(node, tw);
            match tw.after(node, in_list) {
                Some(out) => out,
                None => Out::Node(node.clone()),
            }
        }
    };
    tw.pop();
    transformed
}

impl Node {
    /// `node.transform(tw)`.
    pub fn transform<T: Transformer + ?Sized>(&self, tw: &mut T) -> Out {
        transform(self, tw, false)
    }
}

/// The class that has a `def_transform` for `kind`.
pub fn transform_owner(kind: Kind) -> Option<Kind> {
    kind.chain().find(|k| {
        matches!(
            k,
            Kind::LabeledStatement
                | Kind::SimpleStatement
                | Kind::Block
                | Kind::Do
                | Kind::While
                | Kind::For
                | Kind::ForIn
                | Kind::With
                | Kind::Exit
                | Kind::LoopControl
                | Kind::If
                | Kind::Switch
                | Kind::Case
                | Kind::Try
                | Kind::Catch
                | Kind::DefinitionsLike
                | Kind::VarDefLike
                | Kind::Destructuring
                | Kind::Lambda
                | Kind::Call
                | Kind::Sequence
                | Kind::PropAccess
                | Kind::Sub
                | Kind::Chain
                | Kind::Yield
                | Kind::Await
                | Kind::Unary
                | Kind::Binary
                | Kind::PrivateIn
                | Kind::Conditional
                | Kind::Array
                | Kind::Object
                | Kind::ObjectProperty
                | Kind::Class
                | Kind::ClassStaticBlock
                | Kind::Expansion
                | Kind::NameMapping
                | Kind::Import
                | Kind::DynamicImport
                | Kind::Export
                | Kind::TemplateString
                | Kind::PrefixedTemplateString
        )
    })
}

/// `self.<prop> = self.<prop>.transform(tw)` (when the property holds a node).
fn tr<T: Transformer + ?Sized>(node: &Node, p: Prop, tw: &mut T) {
    if let Val::Node(c) = node.get(p) {
        let out = transform(&c, tw, false);
        node.set(p, out.into_val());
    }
}

/// `self.<prop> = do_list(self.<prop>, tw, allow_splicing)`.
fn tr_list<T: Transformer + ?Sized>(node: &Node, p: Prop, tw: &mut T, allow_splicing: bool) {
    if let Val::List(l) = node.get(p) {
        let out = do_list(&l, tw, allow_splicing);
        node.set(p, out);
    }
}

/// `MAP(a, tw, allow_splicing)` (`do_list`): the transformed items as a new array.
pub fn do_list<T: Transformer + ?Sized>(
    a: &crate::val::List,
    tw: &mut T,
    allow_splicing: bool,
) -> Val {
    let mut new_a: Vec<Val> = Vec::new();
    let mut i = 0;
    loop {
        let item = {
            let b = a.borrow();
            if i >= b.len() {
                break;
            }
            b[i].clone()
        };
        i += 1;
        if let Val::Node(n) = item {
            match transform(&n, tw, allow_splicing) {
                Out::Node(r) => new_a.push(Val::Node(r)),
                Out::Splice(v) => new_a.extend(v.into_iter().map(Val::Node)),
                Out::Skip => {}
            }
        }
    }
    Val::list(new_a)
}

/// The `descend(self, tw)` of the node's `def_transform`: transforms the children in place.
pub fn descend<T: Transformer + ?Sized>(node: &Node, tw: &mut T) {
    let Some(owner) = transform_owner(node.kind()) else {
        return;
    };
    match owner {
        Kind::LabeledStatement => {
            tr(node, Prop::label, tw);
            tr(node, Prop::body, tw);
        }
        Kind::SimpleStatement => tr(node, Prop::body, tw),
        Kind::Block | Kind::ClassStaticBlock => tr_list(node, Prop::body, tw, true),
        Kind::Do => {
            tr(node, Prop::body, tw);
            tr(node, Prop::condition, tw);
        }
        Kind::While => {
            tr(node, Prop::condition, tw);
            tr(node, Prop::body, tw);
        }
        Kind::For => {
            tr(node, Prop::init, tw);
            tr(node, Prop::condition, tw);
            tr(node, Prop::step, tw);
            tr(node, Prop::body, tw);
        }
        Kind::ForIn => {
            tr(node, Prop::init, tw);
            tr(node, Prop::object, tw);
            tr(node, Prop::body, tw);
        }
        Kind::With => {
            tr(node, Prop::expression, tw);
            tr(node, Prop::body, tw);
        }
        Kind::Exit => tr(node, Prop::value, tw),
        Kind::LoopControl => tr(node, Prop::label, tw),
        Kind::If => {
            tr(node, Prop::condition, tw);
            tr(node, Prop::body, tw);
            tr(node, Prop::alternative, tw);
        }
        Kind::Switch | Kind::Case => {
            tr(node, Prop::expression, tw);
            tr_list(node, Prop::body, tw, true);
        }
        Kind::Try => {
            tr(node, Prop::body, tw);
            tr(node, Prop::bcatch, tw);
            tr(node, Prop::bfinally, tw);
        }
        Kind::Catch => {
            tr(node, Prop::argname, tw);
            tr_list(node, Prop::body, tw, true);
        }
        Kind::DefinitionsLike => tr_list(node, Prop::definitions, tw, true),
        Kind::VarDefLike => {
            tr(node, Prop::name, tw);
            tr(node, Prop::value, tw);
        }
        Kind::Destructuring => tr_list(node, Prop::names, tw, true),
        Kind::Lambda => {
            tr(node, Prop::name, tw);
            tr_list(node, Prop::argnames, tw, false);
            if let Val::Node(_) = node.get(Prop::body) {
                tr(node, Prop::body, tw);
            } else {
                tr_list(node, Prop::body, tw, true);
            }
        }
        Kind::Call => {
            tr(node, Prop::expression, tw);
            tr_list(node, Prop::args, tw, false);
        }
        Kind::Sequence => {
            if let Val::List(l) = node.get(Prop::expressions) {
                let result = do_list(&l, tw, true);
                let empty = result.as_list().is_none_or(|r| r.borrow().is_empty());
                if empty {
                    let zero = Node::new(Kind::Number, &[(Prop::value, Val::Num(0.0))]);
                    node.set(Prop::expressions, Val::nodes([zero]));
                } else {
                    node.set(Prop::expressions, result);
                }
            }
        }
        Kind::PropAccess
        | Kind::Chain
        | Kind::Yield
        | Kind::Await
        | Kind::Unary
        | Kind::Expansion => tr(node, Prop::expression, tw),
        Kind::Sub => {
            tr(node, Prop::expression, tw);
            tr(node, Prop::property, tw);
        }
        Kind::Binary => {
            tr(node, Prop::left, tw);
            tr(node, Prop::right, tw);
        }
        Kind::PrivateIn => {
            tr(node, Prop::key, tw);
            tr(node, Prop::value, tw);
        }
        Kind::Conditional => {
            tr(node, Prop::condition, tw);
            tr(node, Prop::consequent, tw);
            tr(node, Prop::alternative, tw);
        }
        Kind::Array => tr_list(node, Prop::elements, tw, true),
        Kind::Object => tr_list(node, Prop::properties, tw, true),
        Kind::ObjectProperty => {
            tr(node, Prop::key, tw); // only when the key is a node
            tr(node, Prop::value, tw);
        }
        Kind::Class => {
            tr(node, Prop::name, tw);
            tr(node, Prop::extends_, tw);
            tr_list(node, Prop::properties, tw, true);
        }
        Kind::NameMapping => {
            tr(node, Prop::foreign_name, tw);
            tr(node, Prop::name, tw);
        }
        Kind::Import => {
            tr(node, Prop::imported_name, tw);
            // Terser calls `do_list(self.imported_names, tw)` and drops the result.
            if let Val::List(l) = node.get(Prop::imported_names) {
                do_list(&l, tw, true);
            }
            tr(node, Prop::module_name, tw);
        }
        Kind::DynamicImport => tr_list(node, Prop::args, tw, true),
        Kind::Export => {
            tr(node, Prop::exported_definition, tw);
            tr(node, Prop::exported_value, tw);
            // Same as in Import: the result of `do_list(self.exported_names, tw)` is dropped.
            if let Val::List(l) = node.get(Prop::exported_names) {
                do_list(&l, tw, true);
            }
            tr(node, Prop::module_name, tw);
        }
        Kind::TemplateString => tr_list(node, Prop::segments, tw, true),
        Kind::PrefixedTemplateString => {
            tr(node, Prop::prefix, tw);
            tr(node, Prop::template_string, tw);
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------------
// make_node, clone

/// `make_node(ctor, orig, props)`: a new node of `kind`; `start`/`end` come from `orig` unless the
/// properties give them; the constructor's `initialize()` runs (`Call`: `_annotations` defaults to
/// 0; `Label`: `references = []`, `thedef = this`).
pub fn make_node(kind: Kind, orig: Option<&Node>, props: &[(Prop, Val)]) -> Node {
    let n = Node::new(kind, props);
    if let Some(o) = orig {
        for p in [Prop::start, Prop::end] {
            if !n.get(p).truthy() {
                n.set(p, o.get(p));
            }
        }
    }
    initialize(&n);
    n
}

/// The constructor's `this.initialize()` of `AST_Call` and `AST_Label`.
pub fn initialize(n: &Node) {
    if n.is(Kind::Call) {
        if n.get(Prop::u_annotations).is_nullish() {
            n.set(Prop::u_annotations, Val::Num(0.0));
        }
    } else if n.is(Kind::Label) {
        n.set(Prop::references, Val::list(Vec::new()));
        n.set(Prop::thedef, Val::Node(n.clone()));
    }
}

/// `new this.CTOR(this)`: a new node with the declared properties copied (not the extras, not the flags).
fn new_from_props(node: &Node) -> Node {
    let n = Node::new(node.kind(), &[]);
    for p in node.kind().props() {
        n.set(*p, node.get(*p));
    }
    // These constructors copy `props._annotations` without declaring the property (see `walk::annotations`).
    if matches!(
        node.kind(),
        Kind::Dot
            | Kind::Sub
            | Kind::ObjectProperty
            | Kind::ObjectKeyVal
            | Kind::ObjectSetter
            | Kind::ObjectGetter
            | Kind::ConciseMethod
            | Kind::ClassProperty
            | Kind::String
    ) {
        let a = node.x("_annotations");
        if !a.is_undef() {
            n.set_x("_annotations", a);
        }
    }
    initialize(&n);
    n
}

/// `node._clone(deep)`.
pub fn _clone(node: &Node, deep: bool) -> Node {
    if deep {
        let me = ast_clone(node, false);
        let target = me.clone();
        let mut tw = TreeTransformer::with_before((), move |_tw, n, _in_list| {
            if !n.same(&target) {
                Some(Out::Node(ast_clone(n, true)))
            } else {
                None
            }
        });
        me.transform(&mut tw);
        me
    } else {
        new_from_props(node)
    }
}

/// `node.clone(deep)`: the class's own `clone` (`clone_block_scope` for blocks, loops and static
/// blocks; the label fix-up for `AST_LabeledStatement`; the scope copy for `AST_Scope`).
pub fn ast_clone(node: &Node, deep: bool) -> Node {
    ast_clone_in(node, deep, None)
}

/// `node.clone(deep, toplevel)`: the `toplevel` argument is for `AST_Scope.clone`.
pub fn ast_clone_in(node: &Node, deep: bool, toplevel: Option<&Node>) -> Node {
    for k in node.kind().chain() {
        match k {
            Kind::LabeledStatement => {
                let n = _clone(node, deep);
                if deep {
                    let label = n.node(Prop::label);
                    let def = node.node(Prop::label);
                    let mut tw = crate::walk::TreeWalker::from_fn(|_tw, x, _d| {
                        if x.is(Kind::LoopControl)
                            && let (Some(xl), Some(label), Some(def)) =
                                (x.node(Prop::label), &label, &def)
                            && xl.node(Prop::thedef).is_some_and(|t| t.same(def))
                        {
                            xl.set(Prop::thedef, Val::Node(label.clone()));
                            if let Val::List(refs) = label.get(Prop::references) {
                                refs.borrow_mut().push(Val::Node(x.clone()));
                            }
                        }
                        crate::walk::Ret::Continue
                    });
                    n.walk(&mut tw);
                }
                return n;
            }
            // `AST_Scope.clone` comes before `AST_Block.clone` in the chain of a scope.
            Kind::Scope => return crate::scope::clone_scope(node, deep, toplevel),
            Kind::Block | Kind::IterationStatement | Kind::ClassStaticBlock => {
                return clone_block_scope(node, deep);
            }
            _ => {}
        }
    }
    _clone(node, deep)
}

fn clone_block_scope(node: &Node, deep: bool) -> Node {
    let clone = _clone(node, deep);
    if let Some(bs) = node.node(Prop::block_scope) {
        clone.set(Prop::block_scope, Val::Node(ast_clone(&bs, false)));
    }
    clone
}
