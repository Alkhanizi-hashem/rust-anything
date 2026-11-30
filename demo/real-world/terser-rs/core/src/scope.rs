//! `lib/scope.js`: `SymbolDef`, scope analysis (`figure_out_scope`) and the name mangler.
//!
//! # How scope data is stored on nodes
//!
//! Everything `figure_out_scope` adds to the tree keeps the JavaScript property name and lives in the
//! node's declared properties (`Prop::variables`, `Prop::enclosed`, `Prop::thedef`, `Prop::scope`,
//! `Prop::parent_scope`, `Prop::block_scope`, `Prop::uses_*`, `Prop::cname`, `Prop::globals`, ...):
//!
//! * `variables` and `globals` are `Val::Any(Rc<RefCell<DefMap>>)` ([`Variables`]): a JS `Map`, ordered by
//!   insertion. Read them with [`Node::variables`] / [`Node::globals`].
//! * `enclosed` is `Val::Any(Rc<RefCell<Vec<Def>>>)` ([`Enclosed`]): [`Node::enclosed`].
//! * `thedef` of every symbol is `Val::Any(Def)` where [`Def`] = `Rc<RefCell<SymbolDef>>`:
//!   [`Node::definition`]. (A `Label`'s `thedef` is the label node itself, as in Terser: read it with
//!   `node.node(Prop::thedef)`.) A block scope created by `figure_out_scope` is a `Kind::Scope` node
//!   stored in `node.block_scope` with the extra property `_block_scope` (`x("_block_scope")`).
//! * `mangled_name` of a `Label` and `mangled_names` of the toplevel are extras (`x(..)`).
//!
//! A tree with scope data has cycles (`parent_scope`, `thedef`): do not dump it with
//! `astjson::node_to_json`.
//!
//! # `SymbolDef`
//!
//! `SymbolDef` is `Object.seal`ed in Terser, so these are all its fields (all public, mutate through
//! `def.borrow_mut()`); the compressor port reads and writes the same ones:
//!
//! | field | JS | meaning |
//! |---|---|---|
//! | `name` | `name` | the original name (changed only by `expand_names`) |
//! | `orig` | `orig` | the declaring symbols (`AST_Symbol*` nodes); `orig[0]` is the first |
//! | `init` | `init` | `undefined`/`null`/the `AST_Lambda` or `AST_Class` that defines it ([`Val`]) |
//! | `eliminated` | `eliminated` | `drop_unused` counter: declarations removed |
//! | `assignments` | `assignments` | `reduce_vars`: assignments seen |
//! | `scope` | `scope` | the `AST_Scope` that owns the definition |
//! | `replaced` | `replaced` | references already replaced by the compressor (may go negative) |
//! | `global` | `global` | defined in the toplevel scope (or undeclared) |
//! | `export` | `export` | bit mask: [`MASK_EXPORT_DONT_MANGLE`] (1), [`MASK_EXPORT_WANT_MANGLE`] (2) |
//! | `mangled_name` | `mangled_name` | `null` until mangled |
//! | `undeclared` | `undeclared` | a global that nothing declares |
//! | `id` | `id` | unique, from 1, in creation order ([`SymbolDef::reset_ids`] for tests) |
//! | `chained` | `chained` | `reduce_vars` |
//! | `direct_access` | `direct_access` | `reduce_vars` |
//! | `escaped` | `escaped` | `reduce_vars`: depth at which the value escapes (0 = does not) |
//! | `recursive_refs` | `recursive_refs` | `reduce_vars`: references from inside the function itself |
//! | `references` | `references` | the `AST_SymbolRef` nodes (and the declaring symbol of a re-pointed catch) |
//! | `should_replace` | `should_replace` | never set by Terser after construction (`undefined`) |
//! | `single_use` | `single_use` | [`SingleUse`]: `false`, `undefined`, `true` or `"m"` |
//! | `fixed` | `fixed` | [`Fixed`]: `false`, `null`, `undefined`, a node or a function returning one |
//!
//! There is no `bool_fn`, `cross_loop` or `unmangleable` *field* in 5.51.4's `SymbolDef`
//! (grep `lib/`): `unmangleable` is a method ([`DefOps::unmangleable`]).
use crate::fxhash::{HashMap, HashSet};
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::transform::make_node;
use crate::val::Val;
use crate::walk::{Descend, Ret, TreeWalker, Visitor, walk, walk_node};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const MASK_EXPORT_DONT_MANGLE: u32 = 1 << 0;
pub const MASK_EXPORT_WANT_MANGLE: u32 = 1 << 1;

/// A JavaScript exception thrown by one of these functions: `Error(message)` for `new Error`, and
/// `Parse` for `js_error` (a `JS_Parse_Error`, name `SyntaxError`).
#[derive(Clone, Debug, PartialEq)]
pub enum JsError {
    Error(String),
    /// A `TypeError` (what V8 throws for `undefined.walk()`).
    TypeError(String),
    Parse {
        message: String,
        file: Option<Rc<str>>,
        line: usize,
        col: usize,
        pos: usize,
    },
}

impl std::fmt::Display for JsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JsError::Error(m) | JsError::TypeError(m) => write!(f, "{m}"),
            JsError::Parse {
                message, line, col, ..
            } => write!(f, "{message} (line: {line}, col: {col})"),
        }
    }
}

impl std::error::Error for JsError {}

/// The `TypeError` JavaScript throws for `node.start.<field>` when the node has no start token.
fn no_start(node: &Node, field: &str) -> JsError {
    let what = if matches!(node.get(Prop::start), Val::Null) {
        "null"
    } else {
        "undefined"
    };
    JsError::TypeError(format!(
        "Cannot read properties of {what} (reading '{field}')"
    ))
}

/// `js_error(message, node.start.file, ...)`.
fn js_error_at(message: String, node: &Node) -> JsError {
    match node.get(Prop::start) {
        Val::Token(t) => JsError::Parse {
            message,
            file: t.file.clone(),
            line: t.line,
            col: t.col,
            pos: t.pos,
        },
        _ => no_start(node, "file"),
    }
}

/// An insertion-ordered map from strings, as a JS `Map` is.
#[derive(Clone)]
pub struct OMap<V> {
    entries: Vec<(Rc<str>, V)>,
    index: HashMap<Rc<str>, usize>,
}

impl<V> Default for OMap<V> {
    fn default() -> Self {
        OMap::new()
    }
}

impl<V> OMap<V> {
    pub fn new() -> Self {
        OMap {
            entries: Vec::new(),
            index: HashMap::default(),
        }
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn has(&self, k: &str) -> bool {
        self.index.contains_key(k)
    }
    pub fn get(&self, k: &str) -> Option<&V> {
        self.index.get(k).map(|i| &self.entries[*i].1)
    }
    pub fn get_mut(&mut self, k: &str) -> Option<&mut V> {
        match self.index.get(k) {
            Some(i) => Some(&mut self.entries[*i].1),
            None => None,
        }
    }
    /// `map.set(k, v)`: an existing key keeps its place.
    pub fn set(&mut self, k: impl Into<Rc<str>>, v: V) {
        let k: Rc<str> = k.into();
        if let Some(i) = self.index.get(&k) {
            self.entries[*i].1 = v;
        } else {
            self.index.insert(k.clone(), self.entries.len());
            self.entries.push((k, v));
        }
    }
    /// `map.delete(k)`.
    pub fn delete(&mut self, k: &str) -> bool {
        match self.index.remove(k) {
            Some(i) => {
                self.entries.remove(i);
                for (j, (key, _)) in self.entries.iter().enumerate().skip(i) {
                    self.index.insert(key.clone(), j);
                }
                true
            }
            None => false,
        }
    }
    pub fn clear(&mut self) {
        self.entries.clear();
        self.index.clear();
    }
    /// The entries in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (&Rc<str>, &V)> {
        self.entries.iter().map(|(k, v)| (k, v))
    }
    pub fn keys(&self) -> impl Iterator<Item = &Rc<str>> {
        self.entries.iter().map(|(k, _)| k)
    }
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.iter().map(|(_, v)| v)
    }
}

/// A shared, mutable `SymbolDef` (JS objects are references).
pub type Def = Rc<RefCell<SymbolDef>>;

thread_local! {
    static RELEASE: Cell<bool> = const { Cell::new(true) };
}

/// Whether trees are taken apart once they are printed (the default). A process that exits right after
/// one `minify`, such as the command line, turns it off: the walks cost about a fifth of the time and
/// the memory is freed by the exit.
pub fn set_release_enabled(on: bool) {
    RELEASE.with(|r| r.set(on));
}

pub fn release_enabled() -> bool {
    RELEASE.with(|r| r.get())
}

/// Forgets the definitions made so far (a tree that is kept owns them from here on).
pub fn forget_defs() {
    ALL_DEFS.with(|a| a.borrow_mut().clear());
    ALL_SCOPES.with(|a| a.borrow_mut().clear());
}

/// [`release_links`] for every definition made since [`forget_defs`], which also reaches the ones only
/// removed nodes use (code the compressor dropped): their symbols and scopes form cycles that no
/// walk of the final tree can find.
pub fn release_all_defs() {
    let scopes: Vec<_> = ALL_SCOPES.with(|a| std::mem::take(&mut *a.borrow_mut()));
    for scope in scopes.iter().filter_map(std::rc::Weak::upgrade).map(Node) {
        for p in [
            Prop::variables,
            Prop::enclosed,
            Prop::parent_scope,
            Prop::globals,
            Prop::thedef,
            Prop::scope,
            Prop::references,
        ] {
            if scope.has(p) {
                scope.set(p, Val::Undef);
            }
        }
        scope.clear_extra();
        // what is left under a scope that nothing reaches any more (code the compressor dropped)
        release_links_in(&scope, true);
    }
    let defs: Vec<_> = ALL_DEFS.with(|a| std::mem::take(&mut *a.borrow_mut()));
    for def in defs.iter().filter_map(std::rc::Weak::upgrade) {
        let scope = {
            let mut d = def.borrow_mut();
            d.orig.clear();
            d.references.clear();
            d.init = Val::Undef;
            d.should_replace = Val::Undef;
            d.fixed = Fixed::False;
            d.scope.clone()
        };
        for p in [
            Prop::variables,
            Prop::enclosed,
            Prop::parent_scope,
            Prop::globals,
        ] {
            if scope.has(p) {
                scope.set(p, Val::Undef);
            }
        }
        scope.clear_extra();
    }
}

/// The scope graph is made of cycles (a symbol holds its definition and scope, the definition holds
/// its symbols and scope), which the JavaScript leaves to its garbage collector and reference counting
/// never frees: a process that minified many inputs grew by about 1 MB for every 15 KB of source.
/// Cuts every link of the subtree under `root`, and of the definitions it reaches, so nothing
/// keeps the tree alive. For a tree that will not be used again (printed, or being emptied by the
/// printer's `gc_scope`).
pub fn release_links(root: &Node) {
    release_links_in(root, false);
}

/// [`release_links`]; with `own_only`, the scopes nested under `root` are left to their own call.
fn release_links_in(root: &Node, own_only: bool) {
    let clear_def = |def: &Def| {
        let mut d = def.borrow_mut();
        d.orig.clear();
        d.references.clear();
        d.init = Val::Undef;
        d.should_replace = Val::Undef;
        d.fixed = Fixed::False;
    };
    crate::utils::walk(root, |node| {
        if own_only && !node.same(root) && node.is(Kind::Scope) {
            // a registered scope: cleared on its own
            return crate::utils::WalkAction::SkipChildren;
        }
        let mut scopes = vec![node.clone()];
        if let Val::Node(bs) = node.get(Prop::block_scope) {
            scopes.push(bs);
        }
        for s in &scopes {
            if let Some(vars) = s.variables() {
                vars.borrow().values().for_each(clear_def);
            }
            if let Some(vars) = s.globals() {
                vars.borrow().values().for_each(clear_def);
            }
            if let Some(enclosed) = s.enclosed() {
                enclosed.borrow().iter().for_each(clear_def);
            }
        }
        if let Some(def) = node.definition() {
            clear_def(&def);
        }
        for p in [Prop::thedef, Prop::scope, Prop::globals, Prop::references] {
            if node.has(p) {
                node.set(p, Val::Undef);
            }
        }
        node.clear_extra();
        if let Val::Node(bs) = node.get(Prop::block_scope) {
            bs.clear_extra();
        }
        crate::utils::WalkAction::Continue
    });
}
/// `scope.variables` / `toplevel.globals`: a `Map` of name to definition.
pub type DefMap = OMap<Def>;
pub type Variables = Rc<RefCell<DefMap>>;
/// `scope.enclosed`.
pub type Enclosed = Rc<RefCell<Vec<Def>>>;
/// `options.cache.props`: a `Map` of name to mangled name.
pub type PropCache = Rc<RefCell<OMap<Rc<str>>>>;

/// `def.fixed`.
#[derive(Clone, Default)]
pub enum Fixed {
    #[default]
    False,
    Null,
    Undefined,
    Node(Node),
    /// A function that returns the value (`reduce_vars` stores these for assignments).
    /// `None` is the `null`/`undefined` the function can return (`return node.value` of a `let x = undefined` whose
    /// value the optimizer dropped).
    Func(Rc<dyn Fn() -> Option<Node>>),
}

impl Fixed {
    /// JS truthiness.
    pub fn truthy(&self) -> bool {
        matches!(self, Fixed::Node(_) | Fixed::Func(_))
    }
    /// `def.fixed = def.init`.
    pub fn from_val(v: &Val) -> Fixed {
        match v {
            Val::Undef => Fixed::Undefined,
            Val::Null => Fixed::Null,
            Val::Node(n) => Fixed::Node(n.clone()),
            _ => Fixed::False,
        }
    }
}

/// `def.single_use`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SingleUse {
    #[default]
    False,
    Undefined,
    True,
    /// `"m"`: single use, but modified.
    M,
}

impl SingleUse {
    pub fn truthy(self) -> bool {
        matches!(self, SingleUse::True | SingleUse::M)
    }
}

thread_local! {
    /// Every `SymbolDef` made since the last [`forget_defs`]: see [`release_all_defs`].
    static ALL_DEFS: RefCell<Vec<std::rc::Weak<RefCell<SymbolDef>>>> = const { RefCell::new(Vec::new()) };
    /// Every scope given its variables since the last [`forget_defs`].
    static ALL_SCOPES: RefCell<Vec<std::rc::Weak<crate::node::NodeData>>> = const { RefCell::new(Vec::new()) };
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
    static FUNCTION_DEFS: RefCell<Option<HashSet<u64>>> = const { RefCell::new(None) };
    static UNMANGLEABLE_NAMES: RefCell<Option<HashSet<Rc<str>>>> = const { RefCell::new(None) };
    static SCOPES_WITH_BLOCK_DEFUNS: RefCell<Option<Vec<Node>>> = const { RefCell::new(None) };
}

/// A variable definition. See the module documentation for the meaning of each field.
pub struct SymbolDef {
    pub name: Rc<str>,
    pub orig: Vec<Node>,
    pub init: Val,
    pub eliminated: i64,
    pub assignments: i64,
    pub scope: Node,
    pub replaced: i64,
    pub global: bool,
    pub export: u32,
    pub mangled_name: Option<Rc<str>>,
    pub undeclared: bool,
    pub id: u64,
    pub chained: bool,
    pub direct_access: bool,
    pub escaped: i64,
    pub recursive_refs: i64,
    pub references: Vec<Node>,
    pub should_replace: Val,
    pub single_use: SingleUse,
    pub fixed: Fixed,
}

impl SymbolDef {
    /// `new SymbolDef(scope, orig, init)`.
    pub fn new(scope: Node, orig: &Node, init: Val) -> Def {
        let id = NEXT_ID.with(|c| {
            let v = c.get();
            c.set(v + 1);
            v
        });
        let def = Rc::new(RefCell::new(SymbolDef {
            name: orig
                .str(Prop::name)
                .unwrap_or_else(|| Rc::from("undefined")),
            orig: vec![orig.clone()],
            init,
            eliminated: 0,
            assignments: 0,
            scope,
            replaced: 0,
            global: false,
            export: 0,
            mangled_name: None,
            undeclared: false,
            id,
            chained: false,
            direct_access: false,
            escaped: 0,
            recursive_refs: 0,
            references: Vec::new(),
            should_replace: Val::Undef,
            single_use: SingleUse::False,
            fixed: Fixed::False,
        }));
        if release_enabled() {
            ALL_DEFS.with(|a| a.borrow_mut().push(Rc::downgrade(&def)));
        }
        def
    }

    /// `SymbolDef.next_id = 1`: the JavaScript counter is global to the process; tests that compare
    /// ids reset it before each analysis.
    pub fn reset_ids() {
        NEXT_ID.with(|c| c.set(1));
    }

    /// `def.fixed_value()`: the value of `fixed`, calling it when it is a function; `None` when falsy.
    pub fn fixed_value(&self) -> Option<Node> {
        match &self.fixed {
            Fixed::Node(n) => Some(n.clone()),
            Fixed::Func(f) => f(),
            _ => None,
        }
    }
}

/// The `Val` stored in `node.thedef`.
pub fn def_val(d: &Def) -> Val {
    Val::Any(d.clone())
}

/// The `Def` a `Val::Any` holds.
pub fn val_def(v: &Val) -> Option<Def> {
    match v {
        Val::Any(a) => a.clone().downcast::<RefCell<SymbolDef>>().ok(),
        _ => None,
    }
}

fn val_any<T: 'static>(v: &Val) -> Option<Rc<T>> {
    match v {
        Val::Any(a) => a.clone().downcast::<T>().ok(),
        _ => None,
    }
}

fn new_variables() -> Variables {
    Rc::new(RefCell::new(DefMap::new()))
}

/// `a === b` for optional definitions.
pub fn same_def(a: &Def, b: &Def) -> bool {
    Rc::ptr_eq(a, b)
}

fn push_uniq_def(list: &Enclosed, def: &Def) {
    let found = list.borrow().iter().any(|d| Rc::ptr_eq(d, def));
    if !found {
        list.borrow_mut().push(def.clone());
    }
}

/// `keep_name(keep_setting, name)`.
#[derive(Clone, Default)]
pub enum KeepName {
    #[default]
    False,
    True,
    /// A `RegExp`: its `test`.
    Regex(Rc<dyn Fn(&str) -> bool>),
}

impl KeepName {
    /// JS truthiness of the option (`true` or a `RegExp`).
    pub fn enabled(&self) -> bool {
        !matches!(self, KeepName::False)
    }
    pub fn keep(&self, name: &str) -> bool {
        match self {
            KeepName::False => false,
            KeepName::True => true,
            KeepName::Regex(f) => f(name),
        }
    }
}

/// The options of `figure_out_scope`.
#[derive(Clone, Default)]
pub struct ScopeOptions {
    pub ie8: bool,
    pub safari10: bool,
    pub module: bool,
}

// ---------------------------------------------------------------------------------------------
// Node accessors and scope methods (`AST_Scope.DEFMETHOD(...)`, `AST_Symbol.DEFMETHOD(...)`)

impl Node {
    /// `scope.variables`.
    pub fn variables(&self) -> Option<Variables> {
        val_any(&self.get(Prop::variables))
    }
    /// `toplevel.globals`.
    pub fn globals(&self) -> Option<Variables> {
        val_any(&self.get(Prop::globals))
    }
    /// `scope.enclosed`.
    pub fn enclosed(&self) -> Option<Enclosed> {
        val_any(&self.get(Prop::enclosed))
    }
    /// `scope.parent_scope`.
    pub fn parent_scope(&self) -> Option<Node> {
        self.node(Prop::parent_scope)
    }
    /// `symbol.definition()` (`thedef` as a `SymbolDef`).
    pub fn definition(&self) -> Option<Def> {
        val_def(&self.get(Prop::thedef))
    }
    /// `symbol.scope`.
    pub fn symbol_scope(&self) -> Option<Node> {
        self.node(Prop::scope)
    }

    /// `node.is_block_scope()`.
    pub fn is_block_scope(&self) -> bool {
        for k in self.kind().chain() {
            match k {
                Kind::Toplevel | Kind::Lambda | Kind::Class | Kind::SwitchBranch => return false,
                Kind::Scope => return self.x("_block_scope").truthy(),
                Kind::Block | Kind::IterationStatement => return true,
                _ => {}
            }
        }
        false
    }

    /// `scope.get_defun_scope()`.
    pub fn get_defun_scope(&self) -> Node {
        let mut s = self.clone();
        while s.is_block_scope() {
            match s.parent_scope() {
                Some(p) => s = p,
                None => break,
            }
        }
        s
    }

    /// `scope.pinned()`.
    pub fn pinned(&self) -> bool {
        self.get(Prop::uses_eval).truthy() || self.get(Prop::uses_with).truthy()
    }

    /// `node.tail_node()`: the last expression of a sequence, else the node.
    pub fn tail_node(&self) -> Node {
        if self.is(Kind::Sequence)
            && let Some(last) = self.nodes(Prop::expressions).last()
        {
            return last.clone();
        }
        self.clone()
    }

    /// `scope.init_scope_vars(parent_scope)`.
    pub fn init_scope_vars(&self, parent_scope: Option<&Node>) {
        let set = |p: Prop, v: Val| {
            if self.has(p) {
                self.set(p, v)
            }
        };
        if release_enabled() {
            ALL_SCOPES.with(|a| a.borrow_mut().push(Rc::downgrade(&self.0)));
        }
        set(Prop::variables, Val::Any(new_variables()));
        set(Prop::uses_with, Val::Bool(false));
        set(Prop::uses_eval, Val::Bool(false));
        set(Prop::screwy_argnames_scope, Val::Bool(false));
        set(Prop::parent_scope, Val::from(parent_scope.cloned()));
        set(
            Prop::enclosed,
            Val::Any(Rc::new(RefCell::new(Vec::<Def>::new()))),
        );
        set(Prop::cname, Val::Num(-1.0));
        if self.is(Kind::Arrow) {
            set(Prop::uses_arguments, Val::Bool(false));
        } else if self.is(Kind::Lambda) {
            set(Prop::uses_arguments, Val::Bool(false));
            let sym = Node::new(
                Kind::SymbolFunarg,
                &[
                    (Prop::name, Val::str("arguments")),
                    (Prop::start, self.get(Prop::start)),
                    (Prop::end, self.get(Prop::end)),
                ],
            );
            self.def_variable(&sym, Val::Undef);
        }
    }

    /// `scope.def_variable(symbol, init)`.
    pub fn def_variable(&self, symbol: &Node, init: Val) -> Def {
        let name: Rc<str> = symbol
            .str(Prop::name)
            .unwrap_or_else(|| Rc::from("undefined"));
        let vars = match self.variables() {
            Some(v) => v,
            None => {
                let v = new_variables();
                self.set(Prop::variables, Val::Any(v.clone()));
                v
            }
        };
        let existing = vars.borrow().get(&name).cloned();
        let def = if let Some(def) = existing {
            def.borrow_mut().orig.push(symbol.clone());
            let (has_init, same_scope, init_is_function) = {
                let d = def.borrow();
                (
                    d.init.truthy(),
                    symbol.node(Prop::scope).is_some_and(|s| s.same(&d.scope)),
                    d.init.as_node().is_some_and(|n| n.is(Kind::Function)),
                )
            };
            if has_init && (!same_scope || init_is_function) {
                def.borrow_mut().init = init;
            }
            def
        } else {
            let def = SymbolDef::new(self.clone(), symbol, init);
            vars.borrow_mut().set(name, def.clone());
            def.borrow_mut().global = !self.get(Prop::parent_scope).truthy();
            def
        };
        symbol.set(Prop::thedef, def_val(&def));
        def
    }

    /// `scope.def_function(symbol, init)`.
    pub fn def_function(&self, symbol: &Node, init: Val) -> Def {
        let def = self.def_variable(symbol, init.clone());
        let replace = {
            let d = def.borrow();
            !d.init.truthy() || d.init.as_node().is_some_and(|n| n.is(Kind::Defun))
        };
        if replace {
            def.borrow_mut().init = init;
        }
        def
    }

    /// `toplevel.def_global(node)`.
    pub fn def_global(&self, node: &Node) -> Def {
        let globals = match self.globals() {
            Some(g) => g,
            None => {
                let g = new_variables();
                self.set(Prop::globals, Val::Any(g.clone()));
                g
            }
        };
        let name: Rc<str> = node
            .str(Prop::name)
            .unwrap_or_else(|| Rc::from("undefined"));
        let existing = globals.borrow().get(&name).cloned();
        if let Some(d) = existing {
            return d;
        }
        let g = SymbolDef::new(self.clone(), node, Val::Undef);
        {
            let mut gm = g.borrow_mut();
            gm.undeclared = true;
            gm.global = true;
        }
        globals.borrow_mut().set(name, g.clone());
        g
    }

    /// `scope.find_variable(name)`.
    pub fn find_variable(&self, name: &str) -> Option<Def> {
        let mut s = Some(self.clone());
        while let Some(sc) = s {
            if let Some(v) = sc.variables()
                && let Some(d) = v.borrow().get(name)
            {
                return Some(d.clone());
            }
            s = sc.parent_scope();
        }
        None
    }

    /// `scope.find_variable(symbol)`.
    pub fn find_variable_of(&self, symbol: &Node) -> Option<Def> {
        self.find_variable(&symbol.str(Prop::name)?)
    }

    /// `scope.conflicting_def(name)`.
    pub fn conflicting_def(&self, name: &str) -> bool {
        self.conflicting_def_shallow(name)
            || self.parent_scope().is_some_and(|p| p.conflicting_def(name))
    }

    /// `scope.conflicting_def_shallow(name)`.
    pub fn conflicting_def_shallow(&self, name: &str) -> bool {
        self.enclosed()
            .is_some_and(|e| e.borrow().iter().any(|d| &*d.borrow().name == name))
            || self.variables().is_some_and(|v| v.borrow().has(name))
    }

    /// `symbol.mark_enclosed()`.
    pub fn mark_enclosed(&self) {
        let Some(def) = self.definition() else {
            return;
        };
        let def_scope = def.borrow().scope.clone();
        let mut s = self.node(Prop::scope);
        while let Some(sc) = s {
            if let Some(e) = sc.enclosed() {
                push_uniq_def(&e, &def);
            }
            if sc.same(&def_scope) {
                break;
            }
            s = sc.parent_scope();
        }
    }

    /// `symbol.reference()`.
    pub fn reference(&self) {
        if let Some(def) = self.definition() {
            def.borrow_mut().references.push(self.clone());
        }
        self.mark_enclosed();
    }

    /// `symbol.unreferenced()`.
    pub fn unreferenced(&self) -> bool {
        match (self.definition(), self.node(Prop::scope)) {
            (Some(d), Some(s)) => d.borrow().references.is_empty() && !s.pinned(),
            _ => false,
        }
    }

    /// `symbol.global()`.
    pub fn global(&self) -> bool {
        self.definition().is_some_and(|d| d.borrow().global)
    }

    /// `scope.add_child_scope(scope)`.
    pub fn add_child_scope(&self, scope: &Node) {
        if scope.parent_scope().is_some_and(|p| p.same(self)) {
            return;
        }
        scope.set(Prop::parent_scope, Val::Node(self.clone()));
        if scope.is(Kind::Arrow)
            && self.is(Kind::Lambda)
            && !self.get(Prop::uses_arguments).truthy()
        {
            let mut found = false;
            walk(scope, |node, _| {
                if node.is(Kind::SymbolRef)
                    && node.node(Prop::scope).is_some_and(|s| s.is(Kind::Lambda))
                    && node.str(Prop::name).as_deref() == Some("arguments")
                {
                    found = true;
                    return Ret::Abort;
                }
                Ret::from(node.is(Kind::Lambda) && !node.is(Kind::Arrow))
            });
            self.set(Prop::uses_arguments, Val::Bool(found));
        }
        let uses_with = self.get(Prop::uses_with).truthy() || scope.get(Prop::uses_with).truthy();
        let uses_eval = self.get(Prop::uses_eval).truthy() || scope.get(Prop::uses_eval).truthy();
        self.set(Prop::uses_with, Val::Bool(uses_with));
        self.set(Prop::uses_eval, Val::Bool(uses_eval));

        let mut ancestry = Vec::new();
        let mut cur = Some(self.clone());
        while let Some(c) = cur {
            cur = c.parent_scope();
            ancestry.push(c);
        }
        ancestry.reverse();

        let new_scope_enclosed: Vec<Def> = scope
            .enclosed()
            .map(|e| e.borrow().clone())
            .unwrap_or_default();
        let mut to_enclose: Vec<Def> = Vec::new();
        for scope_topdown in ancestry {
            let Some(enclosed) = scope_topdown.enclosed() else {
                continue;
            };
            for e in &to_enclose {
                push_uniq_def(&enclosed, e);
            }
            let defs: Vec<Def> = scope_topdown
                .variables()
                .map(|v| v.borrow().values().cloned().collect())
                .unwrap_or_default();
            for def in defs {
                if new_scope_enclosed.iter().any(|d| Rc::ptr_eq(d, &def)) {
                    if !to_enclose.iter().any(|d| Rc::ptr_eq(d, &def)) {
                        to_enclose.push(def.clone());
                    }
                    push_uniq_def(&enclosed, &def);
                }
            }
        }
    }

    /// `scope.create_symbol(SymClass, { source, tentative_name, scope, conflict_scopes, init })`.
    pub fn create_symbol(&self, sym_class: Kind, opts: CreateSymbol) -> Result<Node, JsError> {
        let mut conflict_scopes: Vec<Node> = Vec::new();
        let mut roots = opts
            .conflict_scopes
            .clone()
            .unwrap_or_else(|| vec![opts.scope.clone()]);
        // find_scopes_visible_from: the scopes and their ancestors, each once
        for s in roots.drain(..) {
            let mut cur = Some(s);
            while let Some(c) = cur {
                if conflict_scopes.iter().any(|x| x.same(&c)) {
                    break;
                }
                conflict_scopes.push(c.clone());
                cur = c.parent_scope();
            }
        }
        let mut symbol_name: Option<String> = None;
        if let Some(tentative) = opts.tentative_name.as_ref().filter(|t| !t.is_empty()) {
            let mut t = String::new();
            for (i, c) in tentative.chars().enumerate() {
                let ok = if i == 0 {
                    c.is_ascii_alphabetic() || c == '_' || c == '$'
                } else {
                    c.is_ascii_alphanumeric() || c == '_' || c == '$'
                };
                if ok {
                    t.push(c);
                } else {
                    for _ in 0..crate::js::length(&c.to_string()) {
                        t.push('_');
                    }
                }
            }
            let tentative = t;
            let mut name = tentative.clone();
            let mut i = 0;
            while conflict_scopes
                .iter()
                .any(|s| s.conflicting_def_shallow(&name))
            {
                name = format!("{tentative}${i}");
                i += 1;
            }
            symbol_name = Some(name);
        }
        let Some(symbol_name) = symbol_name.filter(|n| !n.is_empty()) else {
            return Err(JsError::Error(
                "No symbol name could be generated in create_symbol()".to_string(),
            ));
        };
        let symbol = make_node(
            sym_class,
            opts.source.as_ref(),
            &[
                (Prop::name, Val::from(symbol_name)),
                (Prop::scope, Val::Node(opts.scope.clone())),
            ],
        );
        let init = if opts.init.truthy() {
            opts.init.clone()
        } else {
            Val::Null
        };
        self.def_variable(&symbol, init);
        symbol.mark_enclosed();
        Ok(symbol)
    }
}

/// The options object of `create_symbol`.
pub struct CreateSymbol {
    pub source: Option<Node>,
    pub tentative_name: Option<String>,
    pub scope: Node,
    /// `conflict_scopes` (default `[scope]`).
    pub conflict_scopes: Option<Vec<Node>>,
    /// `init` (default `null`).
    pub init: Val,
}

/// `redefined_catch_def(def)`.
pub fn redefined_catch_def(def: &Def) -> Option<Def> {
    let (is_catch, scope, name) = {
        let d = def.borrow();
        (
            d.orig.first().is_some_and(|o| o.is(Kind::SymbolCatch)),
            d.scope.clone(),
            d.name.clone(),
        )
    };
    if is_catch && scope.is_block_scope() {
        return scope
            .get_defun_scope()
            .variables()
            .and_then(|v| v.borrow().get(&name).cloned());
    }
    None
}

// ---------------------------------------------------------------------------------------------
// figure_out_scope

struct Fos {
    scope: Option<Node>,
    defun: Option<Node>,
    labels: HashMap<Rc<str>, Node>,
    in_destructuring: Option<Node>,
    for_scopes: Vec<Node>,
    options: ScopeOptions,
    err: Option<JsError>,
}

/// `new AST_Scope(node)`: a scope that copies the properties of `node` it also declares.
fn new_scope_from(node: &Node) -> Node {
    let s = Node::new(Kind::Scope, &[]);
    for p in Kind::Scope.props() {
        s.set(*p, node.get(*p));
    }
    s
}

fn mark_export(tw: &TreeWalker<'_, Fos>, def: &Def, mut level: usize) {
    if let Some(d) = tw.user.in_destructuring.clone() {
        let mut i = 0;
        loop {
            level += 1;
            let p = tw.parent(i);
            i += 1;
            match p {
                Some(p) if p.same(&d) => break,
                Some(_) => {}
                None => break,
            }
        }
    }
    let node = tw.parent(level);
    let export = match &node {
        Some(n) if n.is(Kind::Export) => MASK_EXPORT_DONT_MANGLE,
        _ => 0,
    };
    def.borrow_mut().export = export;
    if export != 0
        && let Some(node) = node
    {
        let exported = node.node(Prop::exported_definition);
        if exported.is_some_and(|e| e.is(Kind::Defun) || e.is(Kind::DefClass))
            && node.get(Prop::is_default).truthy()
        {
            def.borrow_mut().export = MASK_EXPORT_WANT_MANGLE;
        }
    }
}

fn fos_pass1(tw: &mut TreeWalker<'_, Fos>, node: &Node, descend: Descend<'_>) -> Ret {
    if tw.user.err.is_some() {
        return Ret::Skip;
    }
    if node.is_block_scope() {
        let save_scope = tw.user.scope.clone();
        let scope = new_scope_from(node);
        node.set(Prop::block_scope, Val::Node(scope.clone()));
        scope.set_x("_block_scope", Val::Bool(true));
        scope.init_scope_vars(save_scope.as_ref());
        if let Some(s) = &save_scope {
            scope.set(Prop::uses_with, s.get(Prop::uses_with));
            scope.set(Prop::uses_eval, s.get(Prop::uses_eval));
        }
        if tw.user.options.safari10
            && (node.is(Kind::For) || node.is(Kind::ForIn) || node.is(Kind::ForOf))
        {
            tw.user.for_scopes.push(scope.clone());
        }
        if node.is(Kind::Switch) {
            // The switched expression belongs to the outer scope, the body to the switch's own.
            let the_block_scope = scope;
            tw.user.scope = save_scope.clone();
            if let Some(e) = node.node(Prop::expression) {
                walk_node(&e, tw);
            }
            tw.user.scope = Some(the_block_scope);
            for b in node.nodes(Prop::body) {
                walk_node(&b, tw);
            }
        } else {
            tw.user.scope = Some(scope);
            descend.call(tw);
        }
        tw.user.scope = save_scope;
        return Ret::Skip;
    }
    if node.is(Kind::Destructuring) {
        let save = tw.user.in_destructuring.replace(node.clone());
        descend.call(tw);
        tw.user.in_destructuring = save;
        return Ret::Skip;
    }
    if node.is(Kind::Scope) {
        node.init_scope_vars(tw.user.scope.as_ref());
        let save_scope = tw.user.scope.clone();
        let save_defun = tw.user.defun.clone();
        let save_labels = std::mem::take(&mut tw.user.labels);
        tw.user.defun = Some(node.clone());
        tw.user.scope = Some(node.clone());
        descend.call(tw);
        tw.user.scope = save_scope.clone();
        tw.user.defun = save_defun;
        tw.user.labels = save_labels;
        if node.is(Kind::Lambda)
            && let Some(ps) = &save_scope
        {
            detect_screwy_argnames_scope(node, ps);
        }
        return Ret::Skip;
    }
    if node.is(Kind::LabeledStatement) {
        let Some(l) = node.node(Prop::label) else {
            return Ret::Skip;
        };
        let name = l.str(Prop::name).unwrap_or_else(|| Rc::from("undefined"));
        if tw.user.labels.contains_key(&name) {
            tw.user.err = Some(JsError::Error(format!("Label {name} defined twice")));
            return Ret::Skip;
        }
        tw.user.labels.insert(name.clone(), l);
        descend.call(tw);
        tw.user.labels.remove(&name);
        return Ret::Skip;
    }
    if node.is(Kind::With) {
        let mut s = tw.user.scope.clone();
        while let Some(sc) = s {
            sc.set(Prop::uses_with, Val::Bool(true));
            s = sc.parent_scope();
        }
        return Ret::Continue;
    }
    let scope = tw.user.scope.clone();
    if node.is(Kind::Symbol) {
        node.set(Prop::scope, Val::from(scope.clone()));
    }
    if node.is(Kind::Label) {
        node.set(Prop::thedef, Val::Node(node.clone()));
        node.set(Prop::references, Val::list(Vec::new()));
        // a label is its own definition: a cycle even when the compressor drops its statement
        if release_enabled() {
            ALL_SCOPES.with(|a| a.borrow_mut().push(Rc::downgrade(&node.0)));
        }
    }
    let defun = tw.user.defun.clone();
    if node.is(Kind::SymbolLambda) {
        if let Some(defun) = &defun {
            let init = if node.str(Prop::name).as_deref() == Some("arguments") {
                Val::Undef
            } else {
                Val::Node(defun.clone())
            };
            defun.def_function(node, init);
        }
    } else if node.is(Kind::SymbolDefun) {
        // The scope where this is defined is the parent scope: we entered a new scope at the
        // AST_Defun node, but reach the symbol a bit later.
        if let Some(defun) = &defun
            && let Some(closest_scope) = defun.parent_scope()
        {
            let sc = if tw.directive("use strict").truthy() {
                closest_scope
            } else {
                closest_scope.get_defun_scope()
            };
            node.set(Prop::scope, Val::Node(sc.clone()));
            let def = sc.def_function(node, Val::Node(defun.clone()));
            mark_export(tw, &def, 1);
        }
    } else if node.is(Kind::SymbolClass) {
        if let Some(defun) = &defun {
            let def = defun.def_variable(node, Val::Node(defun.clone()));
            mark_export(tw, &def, 1);
        }
    } else if node.is(Kind::SymbolImport) {
        if let Some(sc) = &scope {
            sc.def_variable(node, Val::Undef);
        }
    } else if node.is(Kind::SymbolDefClass) {
        // The name of the class is available inside the class.
        if let Some(defun) = &defun
            && let Some(ps) = defun.parent_scope()
        {
            node.set(Prop::scope, Val::Node(ps.clone()));
            let def = ps.def_function(node, Val::Node(defun.clone()));
            mark_export(tw, &def, 1);
        }
    } else if node.is(Kind::SymbolVar)
        || node.is(Kind::SymbolLet)
        || node.is(Kind::SymbolConst)
        || node.is(Kind::SymbolUsing)
        || node.is(Kind::SymbolCatch)
    {
        let (Some(scope), Some(defun)) = (scope.clone(), defun.clone()) else {
            return Ret::Continue;
        };
        let def = if node.is(Kind::SymbolBlockDeclaration) {
            scope.def_variable(node, Val::Null)
        } else {
            defun.def_variable(
                node,
                if node.kind() == Kind::SymbolVar {
                    Val::Null
                } else {
                    Val::Undef
                },
            )
        };
        let ok = def.borrow().orig.iter().all(|sym| {
            if sym.same(node) {
                return true;
            }
            if node.is(Kind::SymbolBlockDeclaration) {
                return sym.is(Kind::SymbolLambda);
            }
            !(sym.is(Kind::SymbolLet) || sym.is(Kind::SymbolConst) || sym.is(Kind::SymbolUsing))
        });
        if !ok {
            let name = node
                .str(Prop::name)
                .unwrap_or_else(|| Rc::from("undefined"));
            tw.user.err = Some(js_error_at(format!("\"{name}\" is redeclared"), node));
            return Ret::Skip;
        }
        if !node.is(Kind::SymbolFunarg) {
            mark_export(tw, &def, 2);
        }
        if !defun.same(&scope) {
            node.mark_enclosed();
            let def = scope.find_variable_of(node);
            let current = node.definition();
            let differs = match (&current, &def) {
                (Some(a), Some(b)) => !Rc::ptr_eq(a, b),
                (None, None) => false,
                _ => true,
            };
            if differs {
                if let Some(d) = def {
                    node.set(Prop::thedef, def_val(&d));
                }
                node.reference();
            }
        }
    } else if node.is(Kind::LabelRef) {
        let name = node
            .str(Prop::name)
            .unwrap_or_else(|| Rc::from("undefined"));
        match tw.user.labels.get(&name) {
            None => {
                tw.user.err = Some(match node.get(Prop::start) {
                    Val::Token(t) => {
                        JsError::Error(format!("Undefined label {name} [{},{}]", t.line, t.col))
                    }
                    _ => no_start(node, "line"),
                });
                return Ret::Skip;
            }
            Some(sym) => node.set(Prop::thedef, Val::Node(sym.clone())),
        }
    }
    let at_toplevel = scope.as_ref().is_some_and(|s| s.is(Kind::Toplevel));
    if !at_toplevel && (node.is(Kind::Export) || node.is(Kind::Import)) {
        tw.user.err = Some(js_error_at(
            format!(
                "\"{}\" statement may only appear at the top level",
                &node.kind().name()[4..]
            ),
            node,
        ));
        return Ret::Skip;
    }
    Ret::Continue
}

/// Arguments have their own scope, different from the scope of `var` (apparent with default args).
fn detect_screwy_argnames_scope(lambda: &Node, parent_scope: &Node) {
    let mut cached_argnames: Option<Vec<Node>> = None;
    let mut mark: Vec<Option<Node>> = Vec::new();
    for arg in lambda.nodes(Prop::argnames) {
        walk(&arg, |sym, _| {
            if sym.is(Kind::SymbolRef) {
                let Some(name) = sym.str(Prop::name) else {
                    return Ret::Continue;
                };
                let Some(in_lambda) = lambda
                    .variables()
                    .and_then(|v| v.borrow().get(&name).cloned())
                else {
                    return Ret::Continue;
                };
                // In funargs and also a `var` inside: (sym, x = sym) => { var sym }
                if in_lambda.borrow().orig.len() > 1 {
                    let names =
                        cached_argnames.get_or_insert_with(|| crate::walk::args_as_names(lambda));
                    if names
                        .iter()
                        .any(|s| s.str(Prop::name).as_deref() == Some(&*name))
                    {
                        mark.push(sym.definition().map(|d| d.borrow().scope.clone()));
                    }
                }
                // Outside and in a `var`: var sym = ...; (x = sym) => { var sym }
                if let Some(outside) = parent_scope.find_variable(&name) {
                    mark.push(sym.definition().map(|d| d.borrow().scope.clone()));
                    mark.push(Some(outside.borrow().scope.clone()));
                }
            }
            Ret::Continue
        });
    }
    // mark_screwy(def): def.scope.screwy_argnames_scope = true; lambda.screwy_argnames_scope = true
    if !mark.is_empty() {
        for s in mark.into_iter().flatten() {
            s.set(Prop::screwy_argnames_scope, Val::Bool(true));
        }
        lambda.set(Prop::screwy_argnames_scope, Val::Bool(true));
    }
}

impl Node {
    /// `scope.figure_out_scope(options, { parent_scope, toplevel })`: `toplevel` defaults to this node.
    pub fn figure_out_scope(
        &self,
        options: &ScopeOptions,
        parent_scope: Option<&Node>,
        toplevel: Option<&Node>,
    ) -> Result<(), JsError> {
        let toplevel = toplevel.cloned().unwrap_or_else(|| self.clone());
        if !toplevel.is(Kind::Toplevel) {
            return Err(JsError::Error("Invalid toplevel scope".to_string()));
        }

        // pass 1: setup scope chaining and handle definitions
        self.set(Prop::parent_scope, Val::from(parent_scope.cloned()));
        let state = Fos {
            scope: parent_scope.cloned(),
            defun: None,
            labels: HashMap::default(),
            in_destructuring: None,
            for_scopes: Vec::new(),
            options: options.clone(),
            err: None,
        };
        let mut tw = TreeWalker::new(state, fos_pass1);
        if options.module {
            tw.set_directive("use strict", Val::Bool(true));
        }
        self.walk(&mut tw);
        if let Some(e) = tw.user.err.take() {
            return Err(e);
        }
        let for_scopes = std::mem::take(&mut tw.user.for_scopes);

        // pass 2: find back references and eval
        if self.is(Kind::Toplevel) {
            self.set(Prop::globals, Val::Any(new_variables()));
        }
        let mut tw2 = TreeWalker::new(toplevel.clone(), |tw, node, _d| {
            if node.is(Kind::LoopControl)
                && let Some(label) = node.node(Prop::label)
            {
                if let Some(l) = label.node(Prop::thedef)
                    && let Val::List(refs) = l.get(Prop::references)
                {
                    refs.borrow_mut().push(Val::Node(node.clone()));
                }
                return Ret::Skip;
            }
            if node.is(Kind::SymbolRef) {
                let name = node
                    .str(Prop::name)
                    .unwrap_or_else(|| Rc::from("undefined"));
                if &*name == "eval" && tw.parent(0).is_some_and(|p| p.is(Kind::Call)) {
                    let mut s = node.node(Prop::scope);
                    while let Some(sc) = s {
                        if sc.get(Prop::uses_eval).truthy() {
                            break;
                        }
                        sc.set(Prop::uses_eval, Val::Bool(true));
                        s = sc.parent_scope();
                    }
                }
                let in_name_mapping = tw.parent(0).is_some_and(|p| p.is(Kind::NameMapping))
                    && tw
                        .parent(1)
                        .is_some_and(|p| p.get(Prop::module_name).truthy());
                let found = if in_name_mapping {
                    None
                } else {
                    node.node(Prop::scope).and_then(|s| s.find_variable(&name))
                };
                let sym = match found {
                    None => {
                        let sym = tw.user.def_global(node);
                        if node.is(Kind::SymbolExport) {
                            sym.borrow_mut().export = MASK_EXPORT_DONT_MANGLE;
                        }
                        sym
                    }
                    Some(sym) => {
                        let sc = sym.borrow().scope.clone();
                        if sc.is(Kind::Lambda) && &*name == "arguments" {
                            sc.get_defun_scope()
                                .set(Prop::uses_arguments, Val::Bool(true));
                        }
                        sym
                    }
                };
                node.set(Prop::thedef, def_val(&sym));
                node.reference();
                if let Some(ns) = node.node(Prop::scope) {
                    let not_block_decl = !sym
                        .borrow()
                        .orig
                        .first()
                        .is_some_and(|o| o.is(Kind::SymbolBlockDeclaration));
                    if ns.is_block_scope() && not_block_decl {
                        node.set(Prop::scope, Val::Node(ns.get_defun_scope()));
                    }
                }
                return Ret::Skip;
            }
            // ensure mangling works if catch reuses a scope variable
            if node.is(Kind::SymbolCatch)
                && let Some(def) = node.definition().and_then(|d| redefined_catch_def(&d))
            {
                let def_scope = def.borrow().scope.clone();
                let mut s = node.node(Prop::scope);
                while let Some(sc) = s {
                    if let Some(e) = sc.enclosed() {
                        push_uniq_def(&e, &def);
                    }
                    if sc.same(&def_scope) {
                        break;
                    }
                    s = sc.parent_scope();
                }
            }
            Ret::Continue
        });
        self.walk(&mut tw2);

        // pass 3: work around IE8 and Safari catch scope bugs
        if options.ie8 || options.safari10 {
            walk(self, |node, _| {
                if node.is(Kind::SymbolCatch) {
                    let Some(name) = node.str(Prop::name) else {
                        return Ret::Skip;
                    };
                    let refs: Vec<Node> = node
                        .definition()
                        .map(|d| d.borrow().references.clone())
                        .unwrap_or_default();
                    let scope = node
                        .node(Prop::scope)
                        .map(|s| s.get_defun_scope())
                        .unwrap_or_else(|| self.clone());
                    let def = scope
                        .find_variable(&name)
                        .or_else(|| {
                            toplevel
                                .globals()
                                .and_then(|g| g.borrow().get(&name).cloned())
                        })
                        .unwrap_or_else(|| scope.def_variable(node, Val::Undef));
                    for r in refs {
                        r.set(Prop::thedef, def_val(&def));
                        r.reference();
                    }
                    node.set(Prop::thedef, def_val(&def));
                    node.reference();
                    return Ret::Skip;
                }
                Ret::Continue
            });
        }

        // pass 4: add symbol definitions to loop scopes
        // Safari/Webkit bug workaround - loop init let variable shadowing argument.
        if options.safari10 {
            for scope in for_scopes {
                let defs: Vec<Def> = scope
                    .parent_scope()
                    .and_then(|p| p.variables())
                    .map(|v| v.borrow().values().cloned().collect())
                    .unwrap_or_default();
                if let Some(e) = scope.enclosed() {
                    for d in defs {
                        push_uniq_def(&e, &d);
                    }
                }
            }
        }
        Ok(())
    }
}

/// `AST_Scope.clone(deep, toplevel)`.
pub fn clone_scope(node: &Node, deep: bool, toplevel: Option<&Node>) -> Node {
    let n = crate::transform::_clone(node, deep);
    let has_variables = node.variables().is_some();
    if let (true, true, Some(top), false) = (
        deep,
        has_variables,
        toplevel,
        node.x("_block_scope").truthy(),
    ) {
        // A failure here would be a tree that was already analysed once: it cannot happen.
        let r = n.figure_out_scope(
            &ScopeOptions::default(),
            node.parent_scope().as_ref(),
            Some(top),
        );
        let _ = r;
    } else {
        if let Some(v) = node.variables() {
            let copy: DefMap = v.borrow().clone();
            n.set(Prop::variables, Val::Any(Rc::new(RefCell::new(copy))));
        }
        if let Some(e) = node.enclosed() {
            let copy: Vec<Def> = e.borrow().clone();
            n.set(Prop::enclosed, Val::Any(Rc::new(RefCell::new(copy))));
        }
        if node.x("_block_scope").truthy() {
            n.set_x("_block_scope", node.x("_block_scope"));
        }
    }
    n
}

/// `AST_Class.is_self_referential()`.
pub fn is_self_referential(class: &Node) -> bool {
    let this_id = class
        .node(Prop::name)
        .and_then(|n| n.definition())
        .map(|d| d.borrow().id);
    struct St {
        found: bool,
        class_this: bool,
    }
    let mut tw = TreeWalker::new(
        St {
            found: false,
            class_this: true,
        },
        move |tw, node, descend| {
            if tw.user.found {
                return Ret::Skip;
            }
            if node.is(Kind::This) {
                tw.user.found = tw.user.class_this;
                return Ret::from(tw.user.found);
            }
            if node.is(Kind::SymbolRef) {
                let id = node.definition().map(|d| d.borrow().id);
                tw.user.found = id.is_some() && id == this_id;
                return Ret::from(tw.user.found);
            }
            if node.is(Kind::Lambda) && !node.is(Kind::Arrow) {
                let save = tw.user.class_this;
                tw.user.class_this = false;
                descend.call(tw);
                tw.user.class_this = save;
                return Ret::Skip;
            }
            Ret::Continue
        },
    );
    crate::walk::visit_nondeferred_class_parts(class, &mut tw);
    tw.user.found
}

// ---------------------------------------------------------------------------------------------
// The mangler

/// `ALL_RESERVED_WORDS` of `lib/parse.js` (a copy: `parse.rs` is written by another agent; the lists
/// must stay the same).
const ALL_RESERVED_WORDS: &[&str] = &[
    "implements",
    "interface",
    "package",
    "private",
    "protected",
    "public",
    "static",
    "enum",
    "import",
    "super",
    "this",
    "false",
    "null",
    "true",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "finally",
    "for",
    "function",
    "if",
    "in",
    "instanceof",
    "let",
    "new",
    "return",
    "switch",
    "throw",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
];

/// `ALL_RESERVED_WORDS.has(name)`.
pub fn is_reserved_word(name: &str) -> bool {
    ALL_RESERVED_WORDS.contains(&name)
}

/// An `nth_identifier` (`options.nth_identifier`): `get` always; the other three together when the
/// mangler learns from character frequencies (`base54`).
pub trait NthIdentifier {
    /// `nth_identifier.get(num)`.
    fn get(&self, num: i64) -> String;
    /// Whether `reset`, `consider` and `sort` exist.
    fn has_frequency(&self) -> bool {
        false
    }
    fn reset(&self) {}
    fn consider(&self, _s: &str, _delta: i64) {}
    fn sort(&self) {}
}

const BASE54_LEADING: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ$_";
const BASE54_DIGITS: &str = "0123456789";

/// `mergeSort(array, cmp)`: a stable merge sort (`cmp(a, b) <= 0` keeps `a` first).
pub fn merge_sort<T: Clone>(array: &[T], cmp: &dyn Fn(&T, &T) -> f64) -> Vec<T> {
    if array.len() < 2 {
        return array.to_vec();
    }
    fn ms<T: Clone>(a: &[T], cmp: &dyn Fn(&T, &T) -> f64) -> Vec<T> {
        if a.len() <= 1 {
            return a.to_vec();
        }
        let m = a.len() / 2;
        let left = ms(&a[..m], cmp);
        let right = ms(&a[m..], cmp);
        let (mut ai, mut bi) = (0, 0);
        let mut r = Vec::with_capacity(a.len());
        while ai < left.len() && bi < right.len() {
            // `cmp(..) <= 0`: NaN is not <= 0
            if cmp(&left[ai], &right[bi]) <= 0.0 {
                r.push(left[ai].clone());
                ai += 1;
            } else {
                r.push(right[bi].clone());
                bi += 1;
            }
        }
        r.extend_from_slice(&left[ai..]);
        r.extend_from_slice(&right[bi..]);
        r
    }
    ms(array, cmp)
}

/// `base54`: names ordered by how often their characters occur in the output.
pub struct Base54 {
    chars: RefCell<Vec<char>>,
    frequency: RefCell<HashMap<u16, f64>>,
}

impl Base54 {
    pub fn new() -> Base54 {
        let b = Base54 {
            chars: RefCell::new(Vec::new()),
            frequency: RefCell::new(HashMap::default()),
        };
        b.reset();
        b.sort();
        b
    }
}

impl Default for Base54 {
    fn default() -> Self {
        Base54::new()
    }
}

impl NthIdentifier for Base54 {
    fn get(&self, num: i64) -> String {
        let chars = self.chars.borrow();
        let mut ret = String::new();
        let mut base: i64 = 54;
        let mut num = num + 1;
        loop {
            num -= 1;
            // `chars[num % base]`
            let idx = num.rem_euclid(base) as usize;
            if let Some(c) = chars.get(idx) {
                ret.push(*c);
            }
            num = (num as f64 / base as f64).floor() as i64;
            base = 64;
            if num <= 0 {
                break;
            }
        }
        ret
    }
    fn has_frequency(&self) -> bool {
        true
    }
    fn reset(&self) {
        let mut f = self.frequency.borrow_mut();
        f.clear();
        for c in BASE54_LEADING.chars().chain(BASE54_DIGITS.chars()) {
            f.insert(c as u16, 0.0);
        }
    }
    fn consider(&self, s: &str, delta: i64) {
        let mut f = self.frequency.borrow_mut();
        let units = crate::js::units(s);
        for u in units.iter().rev() {
            // A character outside the 64 gets `undefined + delta` = NaN in JS: it is never read.
            if let Some(v) = f.get_mut(u) {
                *v += delta as f64;
            }
        }
    }
    fn sort(&self) {
        let f = self.frequency.borrow();
        let cmp = |a: &char, b: &char| -> f64 {
            let fa = f.get(&(*a as u16)).copied().unwrap_or(f64::NAN);
            let fb = f.get(&(*b as u16)).copied().unwrap_or(f64::NAN);
            fb - fa
        };
        let leading: Vec<char> = BASE54_LEADING.chars().collect();
        let digits: Vec<char> = BASE54_DIGITS.chars().collect();
        let mut chars = merge_sort(&leading, &cmp);
        chars.extend(merge_sort(&digits, &cmp));
        *self.chars.borrow_mut() = chars;
    }
}

thread_local! {
    static BASE54: Rc<Base54> = Rc::new(Base54::default());
}

/// The `base54` singleton (module state in Terser: `reset`/`sort` change it for every user).
pub fn base54() -> Rc<Base54> {
    BASE54.with(|b| b.clone())
}

/// The mangler options after `format_mangler_options` (and what `unmangleable` and the other
/// functions read). Build one with struct update syntax: `MangleOptions { toplevel: true, ..Default::default() }`.
#[derive(Clone)]
pub struct MangleOptions {
    pub eval: bool,
    pub nth_identifier: Rc<dyn NthIdentifier>,
    pub ie8: bool,
    pub keep_classnames: KeepName,
    pub keep_fnames: KeepName,
    pub module: bool,
    pub reserved: HashSet<Rc<str>>,
    pub toplevel: bool,
    pub safari10: bool,
    /// `options.properties` (read by `compute_char_frequency`).
    pub properties: bool,
    /// `options.cache`: its `props` map, when there is a cache.
    pub cache: Option<Cache>,
}

/// `options.cache`: `{ props: Map }` (`props` may be absent).
#[derive(Clone, Default)]
pub struct Cache {
    pub props: Option<PropCache>,
}

impl Default for MangleOptions {
    fn default() -> Self {
        MangleOptions {
            eval: false,
            nth_identifier: base54(),
            ie8: false,
            keep_classnames: KeepName::False,
            keep_fnames: KeepName::False,
            module: false,
            reserved: HashSet::default(),
            toplevel: false,
            safari10: false,
            properties: false,
            cache: None,
        }
    }
}

/// `format_mangler_options(options)`: `module` implies `toplevel`, and `arguments` is never mangled.
pub fn format_mangler_options(options: &MangleOptions) -> MangleOptions {
    let mut o = options.clone();
    if o.module {
        o.toplevel = true;
    }
    o.reserved.insert(Rc::from("arguments"));
    o
}

/// The methods of `SymbolDef` that Terser defines on the class.
pub trait DefOps {
    /// `def.unmangleable(options)`.
    fn unmangleable(&self, options: &MangleOptions) -> bool;
    /// `def.mangle(options)`.
    fn mangle(&self, options: &MangleOptions);
    /// `def.fixed_value()`.
    fn fixed_value(&self) -> Option<Node>;
}

impl DefOps for Def {
    fn unmangleable(&self, options: &MangleOptions) -> bool {
        let d = self.borrow();
        let orig0 = d.orig.first();
        let orig_name: Rc<str> = orig0
            .and_then(|o| o.str(Prop::name))
            .unwrap_or_else(|| Rc::from("undefined"));
        if FUNCTION_DEFS.with(|f| f.borrow().as_ref().is_some_and(|s| s.contains(&d.id)))
            && options.keep_fnames.keep(&orig_name)
        {
            return true;
        }
        let o0 = |k: Kind| orig0.is_some_and(|o| o.is(k));
        (d.global && !options.toplevel)
            || (d.export & MASK_EXPORT_DONT_MANGLE) != 0
            || d.undeclared
            || (!options.eval && d.scope.pinned())
            || ((o0(Kind::SymbolLambda) || o0(Kind::SymbolDefun))
                && options.keep_fnames.keep(&orig_name))
            || o0(Kind::SymbolMethod)
            || ((o0(Kind::SymbolClass) || o0(Kind::SymbolDefClass))
                && options.keep_classnames.keep(&orig_name))
    }

    fn mangle(&self, options: &MangleOptions) {
        let cache = options.cache.as_ref().and_then(|c| c.props.clone());
        let (global, name) = {
            let d = self.borrow();
            (d.global, d.name.clone())
        };
        if let Some(cache) = cache.as_ref().filter(|c| global && c.borrow().has(&name)) {
            let m = cache.borrow().get(&name).cloned();
            self.borrow_mut().mangled_name = m;
        } else if self.borrow().mangled_name.is_none() && !self.unmangleable(options) {
            let (mut s, sym) = {
                let d = self.borrow();
                (d.scope.clone(), d.orig.first().cloned())
            };
            if options.ie8
                && sym.is_some_and(|s| s.is(Kind::SymbolLambda))
                && let Some(p) = s.parent_scope()
            {
                s = p;
            }
            let redefinition = redefined_catch_def(self);
            let mangled: Rc<str> = match redefinition {
                Some(r) => {
                    let r = r.borrow();
                    r.mangled_name.clone().unwrap_or_else(|| r.name.clone())
                }
                None => Rc::from(s.next_mangled_for(options, self)),
            };
            self.borrow_mut().mangled_name = Some(mangled.clone());
            if global
                && let Some(c) = &options.cache
                && let Some(props) = &c.props
            {
                props.borrow_mut().set(name, mangled);
            }
        }
    }

    fn fixed_value(&self) -> Option<Node> {
        self.borrow().fixed_value()
    }
}

/// `next_mangled(scope, options)`.
fn next_mangled(scope: &Node, options: &MangleOptions) -> String {
    let mut scope = scope.clone();
    let swap = SCOPES_WITH_BLOCK_DEFUNS.with(|s| {
        s.borrow().as_ref().and_then(|set| {
            let defun_scope = scope.get_defun_scope();
            set.iter()
                .any(|x| x.same(&defun_scope))
                .then_some(defun_scope)
        })
    });
    if let Some(d) = swap {
        scope = d;
    }
    let ext: Vec<Def> = scope
        .enclosed()
        .map(|e| e.borrow().clone())
        .unwrap_or_default();
    let nth = &options.nth_identifier;
    'out: loop {
        let cname = scope.get(Prop::cname).as_num().unwrap_or(-1.0) as i64 + 1;
        scope.set(Prop::cname, Val::Num(cname as f64));
        let m = nth.get(cname);
        if is_reserved_word(&m) {
            continue; // skip over "do"
        }
        // do not shadow a name reserved from mangling.
        if options.reserved.contains(m.as_str()) {
            continue;
        }
        // Functions with short names might collide with base54 output and therefore cause collisions
        // when keep_fnames is true.
        if UNMANGLEABLE_NAMES.with(|u| u.borrow().as_ref().is_some_and(|s| s.contains(m.as_str())))
        {
            continue 'out;
        }
        // we must ensure that the mangled name does not shadow a name from some parent scope that is
        // referenced in this or in inner scopes.
        for def in ext.iter().rev() {
            let name: Option<Rc<str>> = {
                let mangled = def.borrow().mangled_name.clone();
                match mangled {
                    Some(n) if !n.is_empty() => Some(n),
                    _ => {
                        if def.unmangleable(options) {
                            Some(def.borrow().name.clone())
                        } else {
                            None
                        }
                    }
                }
            };
            if name.is_some_and(|n| *n == *m) {
                continue 'out;
            }
        }
        return m;
    }
}

impl Node {
    /// `scope.next_mangled(options, def)`: the next free short name for `def` in this scope.
    /// (`AST_Toplevel` skips names it already handed out; `AST_Function` avoids its own name for an argument.)
    pub fn next_mangled_for(&self, options: &MangleOptions, def: &Def) -> String {
        for k in self.kind().chain() {
            match k {
                Kind::Toplevel => {
                    let mangled_names: Option<Rc<RefCell<HashSet<Rc<str>>>>> =
                        val_any(&self.x("mangled_names"));
                    loop {
                        let name = next_mangled(self, options);
                        if !mangled_names
                            .as_ref()
                            .is_some_and(|m| m.borrow().contains(name.as_str()))
                        {
                            return name;
                        }
                    }
                }
                Kind::Function => {
                    // in Safari strict mode, something like (function x(x){...}) is a syntax error;
                    // a function expression's argument cannot shadow the function expression's name
                    let tricky_def = if def
                        .borrow()
                        .orig
                        .first()
                        .is_some_and(|o| o.is(Kind::SymbolFunarg))
                    {
                        self.node(Prop::name).and_then(|n| n.definition())
                    } else {
                        None
                    };
                    // the function's mangled_name is null when keep_fnames is true
                    let tricky_name: Option<Rc<str>> = tricky_def.map(|t| {
                        let t = t.borrow();
                        match &t.mangled_name {
                            Some(m) if !m.is_empty() => m.clone(),
                            _ => t.name.clone(),
                        }
                    });
                    loop {
                        let name = next_mangled(self, options);
                        if tricky_name.as_ref().is_none_or(|t| **t != *name) {
                            return name;
                        }
                    }
                }
                Kind::Scope => return next_mangled(self, options),
                _ => {}
            }
        }
        next_mangled(self, options)
    }

    /// `symbol.unmangleable(options)` (`AST_Label` is always mangleable).
    pub fn unmangleable(&self, options: &MangleOptions) -> bool {
        if self.is(Kind::Label) {
            return false;
        }
        // `!def || def.unmangleable(options)`; a `LabelRef`'s definition is the `AST_Label` node.
        match self.get(Prop::thedef) {
            Val::Node(n) => n.unmangleable(options),
            v => match val_def(&v) {
                Some(d) => d.unmangleable(options),
                None => true,
            },
        }
    }

    /// `toplevel.mangle_names(options)`.
    pub fn mangle_names(&self, options: &MangleOptions) {
        let options = format_mangler_options(options);
        let nth = options.nth_identifier.clone();

        // We only need to mangle declaration nodes. Special logic wired into the code generator
        // will display the mangled name if it's present (and for AST_SymbolRef-s it'll use the
        // mangled name of the AST_SymbolDeclaration that it points to).
        if options.keep_fnames.enabled() {
            FUNCTION_DEFS.with(|f| *f.borrow_mut() = Some(HashSet::default()));
        }
        let mangled_names: Rc<RefCell<HashSet<Rc<str>>>> =
            Rc::new(RefCell::new(HashSet::default()));
        self.set_x("mangled_names", Val::Any(mangled_names.clone()));
        UNMANGLEABLE_NAMES.with(|u| *u.borrow_mut() = Some(HashSet::default()));

        struct St {
            lname: i64,
            to_mangle: Vec<Def>,
        }
        fn collect(options: &MangleOptions, st: &mut St, symbol: &Def) {
            let (export, name) = {
                let s = symbol.borrow();
                (s.export, s.name.clone())
            };
            if export & MASK_EXPORT_DONT_MANGLE != 0 {
                UNMANGLEABLE_NAMES.with(|u| {
                    if let Some(s) = u.borrow_mut().as_mut() {
                        s.insert(name);
                    }
                });
            } else if !options.reserved.contains(&name) {
                st.to_mangle.push(symbol.clone());
            }
        }

        let mut st = St {
            lname: -1,
            to_mangle: Vec::new(),
        };
        if let Some(cache) = &options.cache {
            if let Some(g) = self.globals() {
                let defs: Vec<Def> = g.borrow().values().cloned().collect();
                for d in defs {
                    collect(&options, &mut st, &d);
                }
            }
            if let Some(props) = &cache.props {
                for v in props.borrow().values() {
                    mangled_names.borrow_mut().insert(v.clone());
                }
            }
        }

        let opts = options.clone();
        let mut tw = TreeWalker::new(st, move |tw, node, descend| {
            if node.is(Kind::LabeledStatement) {
                // lname is incremented when we get to the AST_Label
                let save_nesting = tw.user.lname;
                descend.call(tw);
                tw.user.lname = save_nesting;
                return Ret::Skip;
            }
            if node.is(Kind::Defun)
                && !tw.parent(0).is_some_and(|p| p.is(Kind::Scope))
                && let Some(ps) = node.parent_scope()
            {
                let ds = ps.get_defun_scope();
                SCOPES_WITH_BLOCK_DEFUNS.with(|s| {
                    let mut s = s.borrow_mut();
                    let set = s.get_or_insert_with(Vec::new);
                    if !set.iter().any(|x| x.same(&ds)) {
                        set.push(ds);
                    }
                });
            }
            if node.is(Kind::Scope) {
                if let Some(v) = node.variables() {
                    let defs: Vec<Def> = v.borrow().values().cloned().collect();
                    for d in defs {
                        collect(&opts, &mut tw.user, &d);
                    }
                }
                return Ret::Continue;
            }
            if node.is_block_scope() {
                if let Some(v) = node.node(Prop::block_scope).and_then(|b| b.variables()) {
                    let defs: Vec<Def> = v.borrow().values().cloned().collect();
                    for d in defs {
                        collect(&opts, &mut tw.user, &d);
                    }
                }
                return Ret::Continue;
            }
            if opts.keep_fnames.enabled()
                && node.is(Kind::VarDef)
                && node.node(Prop::name).is_some_and(|n| n.is(Kind::Symbol))
                && node
                    .node(Prop::value)
                    .is_some_and(|v| v.is(Kind::Lambda) && !v.get(Prop::name).truthy())
                && node
                    .node(Prop::name)
                    .and_then(|n| n.str(Prop::name))
                    .is_some_and(|n| opts.keep_fnames.keep(&n))
            {
                if let Some(d) = node.node(Prop::name).and_then(|n| n.definition()) {
                    let id = d.borrow().id;
                    FUNCTION_DEFS.with(|f| {
                        if let Some(s) = f.borrow_mut().as_mut() {
                            s.insert(id);
                        }
                    });
                }
                return Ret::Continue;
            }
            if node.is(Kind::Label) {
                let name = loop {
                    tw.user.lname += 1;
                    let n = opts.nth_identifier.get(tw.user.lname);
                    if !is_reserved_word(&n) {
                        break n;
                    }
                };
                node.set_x("mangled_name", Val::from(name));
                return Ret::Skip;
            }
            if !(opts.ie8 || opts.safari10) && node.is(Kind::SymbolCatch) {
                if let Some(d) = node.definition() {
                    tw.user.to_mangle.push(d);
                }
                return Ret::Continue;
            }
            Ret::Continue
        });
        self.walk(&mut tw);
        let to_mangle = std::mem::take(&mut tw.user.to_mangle);

        if options.keep_fnames.enabled() || options.keep_classnames.enabled() {
            // Collect a set of short names which are unmangleable, for use in avoiding collisions in next_mangled.
            for def in &to_mangle {
                let name = def.borrow().name.clone();
                if crate::js::length(&name) < 6 && def.unmangleable(&options) {
                    UNMANGLEABLE_NAMES.with(|u| {
                        if let Some(s) = u.borrow_mut().as_mut() {
                            s.insert(name);
                        }
                    });
                }
            }
        }

        for def in &to_mangle {
            def.mangle(&options);
        }

        FUNCTION_DEFS.with(|f| *f.borrow_mut() = None);
        UNMANGLEABLE_NAMES.with(|u| *u.borrow_mut() = None);
        SCOPES_WITH_BLOCK_DEFUNS.with(|s| *s.borrow_mut() = None);
        let _ = nth;
    }

    /// `toplevel.find_colliding_names(options)`.
    pub fn find_colliding_names(&self, options: &MangleOptions) -> HashSet<Rc<str>> {
        let cache = options.cache.as_ref().and_then(|c| c.props.clone());
        let mut avoid: HashSet<Rc<str>> = HashSet::default();
        for r in &options.reserved {
            avoid.insert(r.clone());
        }
        let add_def = |def: &Def, avoid: &mut HashSet<Rc<str>>| {
            let (mut name, global) = {
                let d = def.borrow();
                (d.name.clone(), d.global)
            };
            if let Some(c) = cache.as_ref().filter(|c| global && c.borrow().has(&name)) {
                if let Some(n) = c.borrow().get(&name) {
                    name = n.clone();
                }
            } else if !def.unmangleable(options) {
                return;
            }
            avoid.insert(name);
        };
        if let Some(g) = self.globals() {
            let defs: Vec<Def> = g.borrow().values().cloned().collect();
            for d in defs {
                add_def(&d, &mut avoid);
            }
        }
        let mut tw = TreeWalker::new(avoid, |tw, node, _d| {
            if node.is(Kind::Scope)
                && let Some(v) = node.variables()
            {
                let defs: Vec<Def> = v.borrow().values().cloned().collect();
                for d in defs {
                    add_def(&d, &mut tw.user);
                }
            }
            if node.is(Kind::SymbolCatch)
                && let Some(d) = node.definition()
            {
                add_def(&d, &mut tw.user);
            }
            Ret::Continue
        });
        self.walk(&mut tw);
        tw.user
    }

    /// `toplevel.expand_names(options)`.
    pub fn expand_names(&self, options: &MangleOptions) {
        let options = format_mangler_options(options);
        let nth = options.nth_identifier.clone();
        if nth.has_frequency() {
            nth.reset();
            nth.sort();
        }
        let avoid = self.find_colliding_names(&options);
        struct St {
            cname: i64,
            avoid: HashSet<Rc<str>>,
        }
        fn rename(options: &MangleOptions, st: &mut St, def: &Def) {
            if def.borrow().global && options.cache.is_some() {
                return;
            }
            if def.unmangleable(options) {
                return;
            }
            if options.reserved.contains(&def.borrow().name) {
                return;
            }
            let redefinition = redefined_catch_def(def);
            let name: Rc<str> = match redefinition {
                Some(r) => r.borrow().name.clone(),
                None => loop {
                    let n = options.nth_identifier.get(st.cname);
                    st.cname += 1;
                    if !st.avoid.contains(n.as_str()) && !is_reserved_word(&n) {
                        break Rc::from(n);
                    }
                },
            };
            def.borrow_mut().name = name.clone();
            let (orig, refs) = {
                let d = def.borrow();
                (d.orig.clone(), d.references.clone())
            };
            for s in orig.iter().chain(refs.iter()) {
                s.set(Prop::name, Val::Str(name.clone()));
            }
        }
        let mut st = St { cname: 0, avoid };
        if let Some(g) = self.globals() {
            let defs: Vec<Def> = g.borrow().values().cloned().collect();
            for d in defs {
                rename(&options, &mut st, &d);
            }
        }
        let opts = options.clone();
        let mut tw = TreeWalker::new(st, move |tw, node, _d| {
            if node.is(Kind::Scope)
                && let Some(v) = node.variables()
            {
                let defs: Vec<Def> = v.borrow().values().cloned().collect();
                for d in defs {
                    rename(&opts, &mut tw.user, &d);
                }
            }
            if node.is(Kind::SymbolCatch)
                && let Some(d) = node.definition()
            {
                rename(&opts, &mut tw.user, &d);
            }
            Ret::Continue
        });
        self.walk(&mut tw);
    }

    /// `toplevel.compute_char_frequency(options)`.
    ///
    /// Terser overrides `AST_Node.prototype.print` and runs `this.print_to_string()`; the printer is
    /// another module, so it is passed in: `print_to_string(hook)` must print this node and call
    /// `hook(node)` after printing each node through `node.print(stream)` (that is, after its `_print`),
    /// returning the printed text. The frequencies are the text's characters, minus the characters of
    /// the symbols the hook sees (which the mangler will rename).
    pub fn compute_char_frequency(
        &self,
        options: &MangleOptions,
        print_to_string: impl FnOnce(&mut dyn FnMut(&Node)) -> String,
    ) {
        let options = format_mangler_options(options);
        let nth = options.nth_identifier.clone();
        if !nth.has_frequency() {
            // If the identifier mangler is invariant, skip computing character frequency.
            return;
        }
        nth.reset();
        fn skip_string(nth: &dyn NthIdentifier, node: &Node) {
            if node.is(Kind::String) {
                if let Some(v) = node.str(Prop::value) {
                    nth.consider(&v, -1);
                }
            } else if node.is(Kind::Conditional) {
                if let Some(c) = node.node(Prop::consequent) {
                    skip_string(nth, &c);
                }
                if let Some(a) = node.node(Prop::alternative) {
                    skip_string(nth, &a);
                }
            } else if node.is(Kind::Sequence) {
                skip_string(nth, &node.tail_node());
            }
        }
        let mut hook = |node: &Node| {
            if node.is(Kind::Symbol) && !node.unmangleable(&options) {
                if let Some(n) = node.str(Prop::name) {
                    nth.consider(&n, -1);
                }
            } else if options.properties {
                if node.is(Kind::DotHash) {
                    let p = node
                        .str(Prop::property)
                        .unwrap_or_else(|| Rc::from("undefined"));
                    nth.consider(&format!("#{p}"), -1);
                } else if node.is(Kind::Dot) {
                    if let Some(p) = node.str(Prop::property) {
                        nth.consider(&p, -1);
                    }
                } else if node.is(Kind::Sub)
                    && let Some(p) = node.node(Prop::property)
                {
                    skip_string(&*nth, &p);
                }
            }
        };
        let text = print_to_string(&mut hook);
        nth.consider(&text, 1);
        nth.sort();
    }
}
