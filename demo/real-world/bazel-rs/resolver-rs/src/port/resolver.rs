//! Starlark's name resolver (`net.starlark.java.syntax.Resolver`): binds every identifier of a
//! parsed file to its scope, checks the rules a parse does not, and describes each function.

use super::ast::*;
use super::labels::label;
use super::lexer::{Lexer, Units, u};
use super::parser::is_valid;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Local,
    Global,
    Cell,
    Free,
    Predeclared,
    Universal,
}

impl Scope {
    pub fn name(self) -> &'static str {
        match self {
            Scope::Local => "local",
            Scope::Global => "global",
            Scope::Cell => "cell",
            Scope::Free => "free",
            Scope::Predeclared => "predeclared",
            Scope::Universal => "universal",
        }
    }
}

pub struct Binding {
    pub scope: Scope,
    pub index: usize,
    pub id: usize,
    pub syntactic: bool,
    pub toplevel_local: bool,
    pub first_off: usize,
    pub comprehension: bool,
    /// The start offset of the comprehension a comprehension variable belongs to.
    pub comp_off: usize,
}

#[derive(Default, Clone)]
pub struct FileOptions {
    pub resolve_type_syntax: bool,
    pub load_binds_globally: bool,
    pub allow_toplevel_rebinding: bool,
    pub require_load_statements_first: bool,
}

/// What the module answers for a name (the test module of `ResolverDump`).
pub enum Lookup {
    Scope(Scope),
    /// `Resolver.Module.Undefined`: its message and the symbols it offers for spelling suggestions.
    Undefined {
        message: String,
        candidates: Option<Vec<String>>,
    },
}

pub fn module_resolve(name: &str) -> Lookup {
    const UNIVERSALS: &[&str] = &[
        "None", "True", "False", "len", "print", "range", "str", "int", "list", "dict", "type",
        "fail",
    ];
    const PREDECLARED: &[&str] = &["native", "glob", "select", "depset", "provider"];
    const GLOBALS: &[&str] = &["G1", "G2", "existing"];
    if UNIVERSALS.contains(&name) {
        Lookup::Scope(Scope::Universal)
    } else if PREDECLARED.contains(&name) {
        Lookup::Scope(Scope::Predeclared)
    } else if GLOBALS.contains(&name) {
        Lookup::Scope(Scope::Global)
    } else {
        Lookup::Undefined {
            message: format!("name '{name}' is not defined"),
            candidates: if name.starts_with("nocand") {
                None
            } else {
                Some(CANDIDATES.iter().map(|c| c.to_string()).collect())
            },
        }
    }
}

/// The names a failed lookup offers spelling suggestions from, in this order.
const CANDIDATES: &[&str] = &[
    "None", "True", "False", "len", "print", "range", "str", "int", "list", "dict", "type", "fail",
    "native", "glob", "select", "depset", "provider", "G1", "G2", "existing",
];

/// What `Resolver.Function` records.
pub struct FunctionInfo {
    pub name: Units,
    pub line: usize,
    pub column: i64,
    pub function_id: usize,
    pub num_bindings_in_file: i64,
    pub param_names: Vec<Option<Units>>,
    pub has_varargs: bool,
    pub has_kwargs: bool,
    pub num_keyword_only: usize,
    pub locals: Vec<usize>,
    pub cell_indices: Vec<usize>,
    pub freevars: Vec<usize>,
    pub globals: Vec<Units>,
    pub is_toplevel: bool,
    pub mutation_free: bool,
    pub body_len: usize,
    pub doc: Option<Units>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    File,
    Def,
    Lambda,
    Comprehension,
    TypeAlias,
    Expr,
}

struct Block {
    kind: BlockKind,
    frame: usize,
    freevars: Option<usize>,
    /// Name to binding, with the names in the order they were first put.
    bindings: HashMap<Units, usize>,
    order: Vec<Units>,
}

/// `java.lang.String.hashCode` of a name.
fn java_hash(name: &[u16]) -> i32 {
    name.iter()
        .fold(0i32, |h, &c| h.wrapping_mul(31).wrapping_add(c as i32))
}

/// The order `java.util.HashMap` (and `HashSet`) iterates the keys of a map they were put into in
/// `order`: by bucket of the table, which grew from 16 by doubling whenever the size passed three
/// quarters of it, and in put order within a bucket.
fn hash_iteration_order(order: &[Units]) -> Vec<Units> {
    let mut capacity = 16usize;
    while order.len() > capacity * 3 / 4 {
        capacity *= 2;
    }
    let bucket = |k: &Units| {
        let h = java_hash(k) as u32;
        ((h ^ (h >> 16)) as usize) & (capacity - 1)
    };
    let mut keyed: Vec<(usize, usize)> = order
        .iter()
        .enumerate()
        .map(|(i, k)| (bucket(k), i))
        .collect();
    keyed.sort_unstable();
    keyed.into_iter().map(|(_, i)| order[i].clone()).collect()
}

pub struct Resolver<'a> {
    pub lx: &'a mut Lexer,
    options: FileOptions,
    globals: Vec<Units>,
    pub doc_comments: Vec<(Units, Docs)>,
    toplevel: HashMap<Units, usize>,
    toplevel_order: Vec<Units>,
    blocks: Vec<Block>,
    frames: Vec<Vec<usize>>,
    freevar_lists: Vec<Vec<usize>>,
    pub bindings: Vec<Binding>,
    /// The binding of each identifier node, by `Ident::uid`.
    pub ident_binding: Vec<Option<usize>>,
    loop_count: usize,
    next_function_id: usize,
    function_depth: usize,
    saw_possible_mutation_at_top_level: bool,
    pub functions: Vec<FunctionInfo>,
    /// The function of each def (`'d'`) and lambda (`'l'`), by kind and start offset.
    pub function_of: HashMap<(char, usize), usize>,
    /// An `IllegalStateException` the Java resolver would throw.
    pub failure: Option<String>,
    /// What the module answers for a name, and the names it offers for spelling suggestions
    /// (the test module of `ResolverDump` unless the caller sets others).
    pub module: Box<dyn Fn(&str) -> Lookup>,
    comp_stack: Vec<usize>,
}

fn comp_for_vars(clause: &Clause) -> Option<&Expr> {
    match clause {
        Clause::For { vars, .. } => Some(vars),
        Clause::If { .. } => None,
    }
}

impl<'a> Resolver<'a> {
    pub fn new(lx: &'a mut Lexer, options: FileOptions, uid_count: usize) -> Resolver<'a> {
        let allow = options.allow_toplevel_rebinding;
        Resolver {
            lx,
            options,
            globals: Vec::new(),
            doc_comments: Vec::new(),
            toplevel: HashMap::new(),
            toplevel_order: Vec::new(),
            blocks: Vec::new(),
            frames: Vec::new(),
            freevar_lists: Vec::new(),
            bindings: Vec::new(),
            ident_binding: vec![None; uid_count],
            loop_count: 0,
            next_function_id: 0,
            function_depth: 0,
            saw_possible_mutation_at_top_level: allow,
            functions: Vec::new(),
            function_of: HashMap::new(),
            failure: None,
            module: Box::new(module_resolve),
            comp_stack: Vec::new(),
        }
    }

    // ---- errors ------------------------------------------------------------------------------

    fn errorf(&mut self, offset: usize, message: Units) {
        self.lx.error_units(message, offset as i64);
    }

    fn err(&mut self, offset: usize, message: &str) {
        self.errorf(offset, u(message));
    }

    fn fail(&mut self, message: String) {
        if self.failure.is_none() {
            self.failure = Some(format!("IllegalStateException: {message}"));
        }
    }

    // ---- bindings ----------------------------------------------------------------------------

    fn new_binding(
        &mut self,
        scope: Scope,
        index: usize,
        syntactic: bool,
        first_off: usize,
    ) -> usize {
        self.bindings.push(Binding {
            scope,
            index,
            id: self.bindings.len(),
            syntactic,
            toplevel_local: false,
            first_off,
            comprehension: false,
            comp_off: 0,
        });
        self.bindings.len() - 1
    }

    fn top(&self) -> &Block {
        self.blocks.last().expect("a block")
    }

    fn top_is_file(&self) -> bool {
        self.top().kind == BlockKind::File
    }

    fn push_local_block(&mut self, kind: BlockKind, frame: usize, freevars: Option<usize>) {
        self.blocks.push(Block {
            kind,
            frame,
            freevars,
            bindings: HashMap::new(),
            order: Vec::new(),
        });
    }

    fn new_frame(&mut self) -> usize {
        self.frames.push(Vec::new());
        self.frames.len() - 1
    }

    fn pop_local_block(&mut self) {
        self.blocks.pop();
    }

    fn put(&mut self, block: usize, name: &Units, binding: usize) {
        let b = &mut self.blocks[block];
        if b.bindings.insert(name.clone(), binding).is_none() {
            b.order.push(name.clone());
        }
    }

    // ---- first pass: creating bindings -------------------------------------------------------

    fn create_bindings_for_block(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            self.create_bindings(s);
        }
    }

    fn create_bindings(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Assign { lhs, docs, .. } => self.create_bindings_for_lhs(lhs, docs.as_ref()),
            Stmt::Var { id, docs, .. } => {
                self.bind(id, false, docs.as_ref());
            }
            Stmt::If { then, other, .. } => {
                self.create_bindings_for_block(then);
                if let Some(o) = other {
                    self.create_bindings_for_block(o);
                }
            }
            Stmt::For { vars, body, .. } => {
                self.create_bindings_for_lhs(vars, None);
                self.create_bindings_for_block(body);
            }
            Stmt::Def { id, .. } => {
                self.bind(id, false, None);
            }
            Stmt::Load { bindings, .. } => {
                let mut names: Vec<Units> = Vec::new();
                for (local, orig) in bindings {
                    if orig.name.first() == Some(&(b'_' as u16)) {
                        let mut m = u("symbol '");
                        m.extend(&orig.name);
                        m.extend(u("' is private and cannot be imported"));
                        self.errorf(orig.start(), m);
                    }
                    if !names.contains(&local.name) {
                        names.push(local.name.clone());
                        self.bind(local, true, None);
                    } else {
                        let mut m = u("load statement defines '");
                        m.extend(&local.name);
                        m.extend(u("' more than once"));
                        self.errorf(local.start(), m);
                    }
                }
            }
            Stmt::TypeAlias { id, .. } => {
                if self.options.resolve_type_syntax {
                    self.bind(id, false, None);
                }
            }
            Stmt::Expr(_) | Stmt::Flow { .. } | Stmt::Return { .. } => {}
        }
    }

    fn create_bindings_for_lhs(&mut self, lhs: &Expr, docs: Option<&Docs>) {
        // `Identifier.boundIdentifiers`: the identifiers of a name or of nested lists, once each
        let mut ids: Vec<&Ident> = Vec::new();
        collect_bound(lhs, &mut ids);
        for id in ids {
            self.bind(id, false, docs);
        }
    }

    // ---- binding an identifier ---------------------------------------------------------------

    fn bind(&mut self, id: &Ident, is_load: bool, docs: Option<&Docs>) -> bool {
        let name = id.name.clone();
        let mut is_new = false;
        let bind;
        let here = self.blocks.len() - 1;
        if self.top_is_file() && !(is_load && !self.options.load_binds_globally) {
            if let Some(&b) = self.toplevel.get(&name) {
                bind = b;
                self.toplevel_rebinding(id, b);
            } else {
                // New global binding: add to module and to toplevel cache.
                is_new = true;
                bind = self.new_binding(Scope::Global, self.globals.len(), true, id.start());
                self.globals.push(name.clone());
                if let Some(d) = docs {
                    self.doc_comments.retain(|(n, _)| *n != name);
                    self.doc_comments.push((name.clone(), d.clone()));
                }
                self.toplevel.insert(name.clone(), bind);
                self.toplevel_order.push(name.clone());
                // Does this new global binding conflict with a file-local load binding?
                if let Some(&prev_local) = self.blocks[here].bindings.get(&name) {
                    self.global_local_conflict(id, Scope::Global, prev_local);
                }
            }
        } else if let Some(&b) = self.blocks[here].bindings.get(&name) {
            bind = b;
            if is_load {
                // Does this (file-local) load binding conflict with a previous one?
                self.toplevel_rebinding(id, b);
                // ...or a previous global?
                if let Some(&prev) = self.toplevel.get(&name)
                    && self.bindings[prev].scope == Scope::Global
                {
                    let scope = self.bindings[b].scope;
                    self.global_local_conflict(id, scope, prev);
                }
            }
        } else {
            // Binding is local to file, function, comprehension, or type alias.
            is_new = true;
            let frame = self.blocks[here].frame;
            let index = self.frames[frame].len();
            let kind = self.blocks[here].kind;
            bind = if kind == BlockKind::Comprehension {
                let b = self.new_binding(Scope::Local, index, true, id.start());
                self.bindings[b].comprehension = true;
                self.bindings[b].comp_off = self.comp_stack.last().copied().unwrap_or(0);
                b
            } else if kind == BlockKind::File {
                let b = self.new_binding(Scope::Local, index, true, id.start());
                self.bindings[b].toplevel_local = true;
                b
            } else {
                self.new_binding(Scope::Local, index, true, id.start())
            };
            self.put(here, &name, bind);
            self.frames[frame].push(bind);
            if is_load {
                // ...or a previous global?
                if let Some(&prev) = self.toplevel.get(&name)
                    && self.bindings[prev].scope == Scope::Global
                {
                    let scope = self.bindings[bind].scope;
                    self.global_local_conflict(id, scope, prev);
                }
            }
        }
        self.ident_binding[id.uid] = Some(bind);
        is_new
    }

    fn toplevel_rebinding(&mut self, id: &Ident, prev: usize) {
        if !self.options.allow_toplevel_rebinding {
            let mut m = u("'");
            m.extend(&id.name);
            m.extend(u("' redeclared at top level"));
            self.errorf(id.start(), m);
            if self.bindings[prev].syntactic {
                let mut m = u("'");
                m.extend(&id.name);
                m.extend(u("' previously declared here"));
                let off = self.bindings[prev].first_off;
                self.errorf(off, m);
            }
        }
    }

    fn global_local_conflict(&mut self, id: &Ident, scope: Scope, prev: usize) {
        let newqual = if scope == Scope::Global {
            "global"
        } else {
            "file-local"
        };
        let oldqual = if self.bindings[prev].scope == Scope::Global {
            "global"
        } else {
            "file-local"
        };
        let mut m = u(&format!("conflicting {newqual} declaration of '"));
        m.extend(&id.name);
        m.extend(u("'"));
        self.errorf(id.start(), m);
        if self.bindings[prev].syntactic {
            let mut m = u("'");
            m.extend(&id.name);
            m.extend(u(&format!("' previously declared as {oldqual} here")));
            let off = self.bindings[prev].first_off;
            self.errorf(off, m);
        }
    }

    // ---- lookups -----------------------------------------------------------------------------

    /// Resolves a non-binding identifier to an existing binding, or `None`.
    fn use_(&mut self, id: &Ident) -> Option<usize> {
        let name = id.name.clone();
        // Locally defined in this function, comprehension, type alias, or file block, or an
        // enclosing one?
        let top = self.blocks.len() - 1;
        if let Some(b) = self.lookup_lexical(&name, top) {
            return Some(b);
        }
        // Defined at toplevel (global, predeclared, universal)?
        if let Some(&b) = self.toplevel.get(&name) {
            return Some(b);
        }
        let text = String::from_utf16_lossy(&name);
        let scope = match (self.module)(&text) {
            Lookup::Scope(s) => s,
            Lookup::Undefined {
                message,
                candidates,
            } => {
                let mut message = u(&message);
                if !is_valid(&name) {
                    // misparsed text of an error-recovery identifier
                    self.err(id.start(), "contains syntax errors");
                } else if let Some(candidates) = candidates {
                    let suggestion =
                        super::spelling::did_you_mean(text, self.all_symbols(&candidates))
                            .unwrap_or_default();
                    message.extend(u(&suggestion));
                    self.errorf(id.start(), message);
                } else {
                    self.errorf(id.start(), message);
                }
                return None;
            }
        };
        let bind = match scope {
            Scope::Global => {
                let b = self.new_binding(scope, self.globals.len(), false, id.start());
                self.globals.push(name.clone());
                b
            }
            Scope::Predeclared | Scope::Universal => self.new_binding(scope, 0, false, id.start()),
            _ => {
                self.fail("bad scope".into());
                return None;
            }
        };
        self.toplevel.insert(name.clone(), bind);
        self.toplevel_order.push(name);
        Some(bind)
    }

    /// Finds a lexically enclosing local binding of the name, plumbing it through enclosing
    /// functions as needed.
    fn lookup_lexical(&mut self, name: &Units, block: usize) -> Option<usize> {
        if let Some(&b) = self.blocks[block].bindings.get(name) {
            return Some(b);
        }
        if block == 0 {
            return None;
        }
        let mut bind = self.lookup_lexical(name, block - 1)?;
        // If a local binding was found in a parent block, and this block is a function, then it is a
        // free variable of this function and must be plumbed through.
        let kind = self.blocks[block].kind;
        if kind == BlockKind::Def || kind == BlockKind::Lambda {
            let scope = self.bindings[bind].scope;
            if matches!(scope, Scope::Local | Scope::Free | Scope::Cell) {
                if scope == Scope::Local {
                    self.bindings[bind].scope = Scope::Cell;
                }
                let list = self.blocks[block]
                    .freevars
                    .expect("a function has freevars");
                let index = self.freevar_lists[list].len();
                self.freevar_lists[list].push(bind);
                let first = self.bindings[bind].first_off;
                bind = self.new_binding(Scope::Free, index, true, first);
            }
        }
        // Memoize, to avoid duplicate free vars and repeated walks.
        self.put(block, name, bind);
        Some(bind)
    }

    /// The union of accessible local and top-level symbols, in the order of the `HashSet` Java builds.
    fn all_symbols(&self, candidates: &[String]) -> Vec<String> {
        let mut all: Vec<Units> = Vec::new();
        let add = |all: &mut Vec<Units>, k: Units| {
            if !all.contains(&k) {
                all.push(k);
            }
        };
        for b in self.blocks.iter().rev() {
            for k in hash_iteration_order(&b.order) {
                add(&mut all, k);
            }
        }
        for c in candidates {
            add(&mut all, u(c));
        }
        for k in hash_iteration_order(&self.toplevel_order) {
            add(&mut all, k);
        }
        hash_iteration_order(&all)
            .iter()
            .map(|k| String::from_utf16_lossy(k))
            .collect()
    }

    // ---- second pass: visiting ---------------------------------------------------------------

    fn assign(&mut self, lhs: &Expr) {
        match lhs {
            Expr::Ident(id) => {
                if self.ident_binding[id.uid].is_none() {
                    self.fail(format!(
                        "{} expected to be bound",
                        String::from_utf16_lossy(&id.name)
                    ));
                }
            }
            Expr::Index { .. } => self.visit_expr(lhs),
            Expr::List { elems, .. } => {
                for e in elems {
                    self.assign(e);
                }
            }
            Expr::Dot { object, .. } => self.visit_expr(object),
            _ => {
                let mut m = u("cannot assign to '");
                m.extend(super::printer::to_string(lhs));
                m.extend(u("'"));
                self.errorf(lhs.start(), m);
            }
        }
    }

    fn visit_ident(&mut self, id: &Ident) {
        if self.ident_binding[id.uid].is_some() {
            self.fail("expected to not be bound".into());
            return;
        }
        if let Some(b) = self.use_(id) {
            self.ident_binding[id.uid] = Some(b);
        }
    }

    pub fn visit_stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            self.visit_stmt(s);
        }
    }

    fn visit_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Return { off, result } => {
                if self.top_is_file() {
                    self.err(*off, "return statements must be inside a function");
                }
                if let Some(r) = result {
                    self.visit_expr(r);
                }
            }
            Stmt::For {
                off,
                vars,
                collection,
                body,
            } => {
                if self.top_is_file() {
                    self.err(
                        *off,
                        "for loops are not allowed at the top level. You may move it inside a function or use a comprehension, [f(x) for x in sequence]",
                    );
                }
                self.loop_count += 1;
                self.visit_expr(collection);
                self.assign(vars);
                self.visit_stmts(body);
                self.loop_count -= 1;
            }
            Stmt::Load { off, .. } => {
                if !self.top_is_file() {
                    self.err(*off, "load statement not at top level");
                }
                // Skip: don't revisit local Identifier as a use.
            }
            Stmt::Flow { kind, off } => {
                if *kind != "PASS" && self.loop_count == 0 {
                    self.err(
                        *off,
                        &format!("{} statement must be inside a for loop", label(kind)),
                    );
                }
            }
            Stmt::Def {
                off,
                id,
                params,
                ret,
                body,
                ..
            } => {
                if self.ident_binding[id.uid].is_none() {
                    self.fail(format!(
                        "{} expected to be bound",
                        String::from_utf16_lossy(&id.name)
                    ));
                }
                let f = self.resolve_function(
                    'd',
                    *off,
                    "def",
                    id.name.clone(),
                    id.start(),
                    params,
                    ret.as_ref(),
                    body,
                );
                self.function_of.insert(('d', *off), f);
            }
            Stmt::If {
                off,
                cond,
                then,
                other,
                ..
            } => {
                if self.top_is_file() {
                    self.err(
                        *off,
                        "if statements are not allowed at the top level. You may move it inside a function or use an if expression (x if condition else y).",
                    );
                }
                self.visit_expr(cond);
                self.visit_stmts(then);
                if let Some(o) = other {
                    self.visit_stmts(o);
                }
            }
            Stmt::Assign {
                lhs,
                ty,
                op,
                op_off,
                rhs,
                ..
            } => {
                // Augmented assignments and non-pure bindings mutate objects in place; inside a
                // function body they are safe to ignore.
                if self.function_depth == 0 && !self.saw_possible_mutation_at_top_level {
                    self.saw_possible_mutation_at_top_level = op.is_some() || !is_pure_binding(lhs);
                }
                self.visit_expr(rhs);
                // Disallow: [e, ...] += rhs. Other bad cases are handled in assign.
                if op.is_some() && matches!(lhs, Expr::List { .. }) {
                    self.err(
                        *op_off,
                        "cannot perform augmented assignment on a list or tuple expression",
                    );
                }
                if let Some(ty) = ty
                    && self.options.resolve_type_syntax
                {
                    self.visit_expr(ty);
                }
                self.assign(lhs);
            }
            Stmt::Var { id, ty, .. } => {
                if self.ident_binding[id.uid].is_none() {
                    self.fail(format!(
                        "{} expected to be bound",
                        String::from_utf16_lossy(&id.name)
                    ));
                }
                if self.options.resolve_type_syntax {
                    self.visit_expr(ty);
                }
            }
            Stmt::TypeAlias {
                off,
                id,
                params,
                definition,
            } => {
                if !self.top_is_file() {
                    self.err(*off, "type alias statement not at top level");
                }
                if self.options.resolve_type_syntax {
                    if self.ident_binding[id.uid].is_none() {
                        self.fail(format!(
                            "{} expected to be bound",
                            String::from_utf16_lossy(&id.name)
                        ));
                    }
                    let frame = self.new_frame();
                    self.push_local_block(BlockKind::TypeAlias, frame, None);
                    for p in params {
                        // The parser guarantees that type alias parameter names are unique.
                        if !self.bind(p, false, None) {
                            self.fail("null".into());
                        }
                    }
                    self.visit_expr(definition);
                    self.pop_local_block();
                }
            }
            Stmt::Expr(e) => self.visit_expr(e),
        }
    }

    fn visit_expr(&mut self, e: &Expr) {
        match e {
            Expr::Ident(id) => self.visit_ident(id),
            Expr::Int { .. } | Expr::Float { .. } | Expr::Str(_) | Expr::Ellipsis(_) => {}
            Expr::List { elems, .. } => {
                for x in elems {
                    self.visit_expr(x);
                }
            }
            Expr::Dict { entries, .. } => {
                for en in entries {
                    self.visit_expr(&en.key);
                    self.visit_expr(&en.value);
                }
            }
            Expr::Comp { body, clauses, .. } => self.visit_comprehension(e, body, clauses),
            Expr::Unary { x, .. } => self.visit_expr(x),
            Expr::Binary { x, y, .. } => {
                self.visit_expr(x);
                self.visit_expr(y);
            }
            Expr::Cond { then, cond, other } => {
                self.visit_expr(then);
                self.visit_expr(cond);
                self.visit_expr(other);
            }
            Expr::Call { function, args, .. } => {
                // Conservative over-approximation: any top-level call could be a mutation.
                if self.function_depth == 0 {
                    self.saw_possible_mutation_at_top_level = true;
                }
                self.validate_arguments(args);
                self.visit_expr(function);
                for a in args {
                    match a {
                        Arg::Pos(v) | Arg::Kw(_, v) | Arg::Star(_, v) | Arg::StarStar(_, v) => {
                            self.visit_expr(v)
                        }
                    }
                }
            }
            Expr::Dot { object, .. } => self.visit_expr(object),
            Expr::Index { object, key, .. } => {
                self.visit_expr(object);
                self.visit_expr(key);
            }
            Expr::Slice {
                object,
                start,
                stop,
                step,
                ..
            } => {
                self.visit_expr(object);
                for x in [start, stop, step].into_iter().flatten() {
                    self.visit_expr(x);
                }
            }
            Expr::Lambda { off, params, body } => {
                let f = self.resolve_lambda(*off, params, body);
                self.function_of.insert(('l', *off), f);
            }
            Expr::Cast { ty, value, .. } => {
                if self.options.resolve_type_syntax {
                    self.visit_expr(ty);
                }
                self.visit_expr(value);
            }
            Expr::IsInstance { .. } => {
                // TODO in Bazel: restrict the types of the right-hand side.
                self.err(e.start(), "isinstance() is not yet supported");
            }
            Expr::TypeApp {
                constructor, args, ..
            } => {
                self.visit_ident(constructor);
                for a in args {
                    self.visit_expr(a);
                }
            }
        }
    }

    fn validate_arguments(&mut self, args: &[Arg]) {
        let mut seen_varargs = false;
        let mut seen_kwargs = false;
        let mut keywords: Option<Vec<Units>> = None;
        for arg in args {
            let off = arg.start();
            match arg {
                Arg::Pos(_) => {
                    if seen_varargs {
                        self.err(off, "positional argument may not follow *args");
                    } else if seen_kwargs {
                        self.err(off, "positional argument may not follow **kwargs");
                    } else if keywords.is_some() {
                        self.err(off, "positional argument may not follow keyword argument");
                    }
                }
                Arg::Kw(id, _) => {
                    let kw = &id.name;
                    if seen_varargs {
                        let mut m = u("keyword argument ");
                        m.extend(kw);
                        m.extend(u(" may not follow *args"));
                        self.errorf(off, m);
                    } else if seen_kwargs {
                        let mut m = u("keyword argument ");
                        m.extend(kw);
                        m.extend(u(" may not follow **kwargs"));
                        self.errorf(off, m);
                    }
                    let list = keywords.get_or_insert_with(Vec::new);
                    if list.contains(kw) {
                        let mut m = u("duplicate keyword argument: ");
                        m.extend(kw);
                        self.errorf(off, m);
                    } else {
                        list.push(kw.clone());
                    }
                }
                Arg::Star(..) => {
                    if seen_kwargs {
                        self.err(off, "*args may not follow **kwargs");
                    } else if seen_varargs {
                        self.err(off, "multiple *args not allowed");
                    }
                    seen_varargs = true;
                }
                Arg::StarStar(..) => {
                    if seen_kwargs {
                        self.err(off, "multiple **kwargs not allowed");
                    }
                    seen_kwargs = true;
                }
            }
        }
    }

    fn visit_comprehension(&mut self, node: &Expr, body: &CompBody, clauses: &[Clause]) {
        // Following Python3, the first for clause is resolved outside the comprehension block. All
        // the other loops are resolved in the scope of their own bindings, permitting forward
        // references.
        let Some(Clause::For { seq, .. }) = clauses.first() else {
            self.fail("ClassCastException".into());
            return;
        };
        self.visit_expr(seq);
        // A comprehension defines a distinct lexical block in the same function's frame.
        let (frame, freevars) = {
            let t = self.top();
            (t.frame, t.freevars)
        };
        self.push_local_block(BlockKind::Comprehension, frame, freevars);
        self.comp_stack.push(node.start());
        for clause in clauses {
            if let Some(vars) = comp_for_vars(clause) {
                self.create_bindings_for_lhs(vars, None);
            }
        }
        for (i, clause) in clauses.iter().enumerate() {
            match clause {
                Clause::For { vars, seq, .. } => {
                    if i > 0 {
                        self.visit_expr(seq);
                    }
                    self.assign(vars);
                }
                Clause::If { cond, .. } => self.visit_expr(cond),
            }
        }
        match body {
            CompBody::Expr(x) => self.visit_expr(x),
            CompBody::Entry(en) => {
                self.visit_expr(&en.key);
                self.visit_expr(&en.value);
            }
        }
        self.pop_local_block();
        self.comp_stack.pop();
    }

    // ---- functions ---------------------------------------------------------------------------

    fn resolve_lambda(&mut self, off: usize, params: &[Param], body: &Expr) -> usize {
        // `lambda` has no statements: its body is a synthesized `return body`.
        let ret = Stmt::Return {
            off: body.start(),
            result: Some(body.clone()),
        };
        self.resolve_function(
            'l',
            off,
            "lambda",
            u("lambda"),
            off,
            params,
            None,
            std::slice::from_ref(&ret),
        )
    }

    /// Common code for def and lambda.
    #[allow(clippy::too_many_arguments)]
    fn resolve_function(
        &mut self,
        kind: char,
        _syntax_off: usize,
        _name_label: &'static str,
        name: Units,
        loc_off: usize,
        parameters: &[Param],
        return_type: Option<&Expr>,
        body: &[Stmt],
    ) -> usize {
        // Resolve parameter types and default initializer exprs in enclosing environment.
        for p in parameters {
            if let Param::Opt { default, .. } = p {
                self.visit_expr(default);
            }
            if let Some(ty) = param_type(p)
                && self.options.resolve_type_syntax
            {
                self.visit_expr(ty);
            }
        }
        // Resolve return type in enclosing environment.
        if let Some(rt) = return_type
            && self.options.resolve_type_syntax
        {
            self.visit_expr(rt);
        }

        // Enter function block.
        let frame = self.new_frame();
        self.freevar_lists.push(Vec::new());
        let freevars = self.freevar_lists.len() - 1;
        self.push_local_block(
            if kind == 'd' {
                BlockKind::Def
            } else {
                BlockKind::Lambda
            },
            frame,
            Some(freevars),
        );

        // Check parameter order and convert to run-time order: positionals, keyword-only, *args,
        // **kwargs.
        let mut star: Option<&Param> = None;
        let mut star_star: Option<&Param> = None;
        let mut seen_optional = false;
        let mut num_keyword_only = 0usize;
        let mut params: Vec<&Param> = Vec::new();
        for p in parameters {
            let poff = p.start();
            match p {
                Param::Mand { id, .. } => {
                    // e.g. id
                    if let Some(Param::StarStar { id: ss, .. }) = star_star {
                        let mut m = u("required parameter ");
                        m.extend(&id.name);
                        m.extend(u(" may not follow **"));
                        m.extend(&ss.name);
                        self.errorf(poff, m);
                    } else if star.is_some() {
                        num_keyword_only += 1;
                    } else if seen_optional {
                        let mut m = u("required positional parameter ");
                        m.extend(&id.name);
                        m.extend(u(" may not follow an optional parameter"));
                        self.errorf(poff, m);
                    }
                    self.bind_param(&mut params, p);
                }
                Param::Opt { .. } => {
                    // e.g. id = default
                    seen_optional = true;
                    if let Some(Param::StarStar { id: ss, .. }) = star_star {
                        let mut m = u("optional parameter may not follow **");
                        m.extend(&ss.name);
                        self.errorf(poff, m);
                    } else if star.is_some() {
                        num_keyword_only += 1;
                    }
                    self.bind_param(&mut params, p);
                }
                Param::Star { .. } => {
                    // * or *args
                    if let Some(Param::StarStar { id: ss, .. }) = star_star {
                        let mut m = u("* parameter may not follow **");
                        m.extend(&ss.name);
                        self.errorf(poff, m);
                    } else if star.is_some() {
                        self.err(poff, "multiple * parameters not allowed");
                    } else {
                        star = Some(p);
                    }
                }
                Param::StarStar { .. } => {
                    // **kwargs
                    if star_star.is_some() {
                        self.err(poff, "multiple ** parameters not allowed");
                    }
                    star_star = Some(p);
                }
            }
        }

        // * or *args
        if let Some(sp @ Param::Star { id, .. }) = star {
            if id.is_some() {
                self.bind_param(&mut params, sp);
            } else if num_keyword_only == 0 {
                self.err(
                    sp.start(),
                    "bare * must be followed by keyword-only parameters",
                );
            }
        }
        // **kwargs
        if let Some(p) = star_star {
            self.bind_param(&mut params, p);
        }

        self.create_bindings_for_block(body);
        self.function_depth += 1;
        self.visit_stmts(body);
        self.function_depth -= 1;
        self.pop_local_block();

        let (line, column) = self.location(loc_off);
        let locals = self.frames[frame].clone();
        let cell_indices: Vec<usize> = locals
            .iter()
            .enumerate()
            .filter(|(_, b)| self.bindings[**b].scope == Scope::Cell)
            .map(|(i, _)| i)
            .collect();
        let id = self.next_function_id;
        self.next_function_id += 1;
        let name_units = name;
        let info = FunctionInfo {
            is_toplevel: name_units == u("<toplevel>") || name_units == u("<expr>"),
            name: name_units,
            line,
            column,
            function_id: id,
            num_bindings_in_file: -1,
            param_names: params.iter().map(|p| param_name(p)).collect(),
            has_varargs: matches!(star, Some(Param::Star { id: Some(_), .. })),
            has_kwargs: star_star.is_some(),
            num_keyword_only,
            locals,
            cell_indices,
            freevars: self.freevar_lists[freevars].clone(),
            globals: self.globals.clone(),
            mutation_free: false,
            body_len: body.len(),
            doc: documentation(body),
        };
        self.functions.push(info);
        self.functions.len() - 1
    }

    fn bind_param<'p>(&mut self, params: &mut Vec<&'p Param>, p: &'p Param) {
        let id = param_ident(p).expect("a bound parameter has an identifier");
        if !self.bind(id, false, None) {
            let mut m = u("duplicate parameter: ");
            m.extend(&id.name);
            self.errorf(p.start(), m);
        }
        params.push(p);
    }

    pub fn location(&mut self, offset: usize) -> (usize, i64) {
        let line = self.lx.line_at(offset as i64);
        (line, offset as i64 - self.lx.linestart[line] as i64 + 1)
    }

    // ---- entry points ------------------------------------------------------------------------

    /// `Resolver.resolveFile`: the statements of a file. The toplevel function is `functions.last()`.
    pub fn resolve_file(&mut self, stmts: &[Stmt]) {
        // Check that load statements are on top.
        if self.options.require_load_statements_first {
            self.check_load_after_statement(stmts);
        }
        let frame = self.new_frame();
        self.push_local_block(BlockKind::File, frame, None);
        // First pass: creating bindings for statements in this block.
        self.create_bindings_for_block(stmts);
        // Second pass: visit all references.
        self.visit_stmts(stmts);
        self.pop_local_block();

        // If the final statement is an expression, a return statement is synthesized.
        let (line, column) = self.location(0);
        let id = self.next_function_id;
        self.next_function_id += 1;
        let body: &[Stmt] = stmts;
        self.functions.push(FunctionInfo {
            name: u("<toplevel>"),
            line,
            column,
            function_id: id,
            num_bindings_in_file: self.bindings.len() as i64,
            param_names: Vec::new(),
            has_varargs: false,
            has_kwargs: false,
            num_keyword_only: 0,
            locals: self.frames[frame].clone(),
            cell_indices: self.frames[frame]
                .iter()
                .enumerate()
                .filter(|(_, b)| self.bindings[**b].scope == Scope::Cell)
                .map(|(i, _)| i)
                .collect(),
            freevars: Vec::new(),
            globals: self.globals.clone(),
            is_toplevel: true,
            mutation_free: !self.saw_possible_mutation_at_top_level,
            body_len: body.len(),
            // a final expression statement is replaced by a return statement
            doc: if body.len() == 1 && matches!(body[0], Stmt::Expr(_)) {
                None
            } else {
                documentation(body)
            },
        });
    }

    /// `Resolver.resolveExpr`: a function that computes the expression. The errors it reports are
    /// the ones added to the lexer's list since `before`.
    pub fn resolve_expr(&mut self, expr: &Expr) {
        let frame = self.new_frame();
        // for bindings in list comprehensions
        self.push_local_block(BlockKind::Expr, frame, None);
        self.visit_expr(expr);
        self.pop_local_block();
        let (line, column) = self.location(expr.start());
        let id = self.next_function_id;
        self.next_function_id += 1;
        self.functions.push(FunctionInfo {
            name: u("<expr>"),
            line,
            column,
            function_id: id,
            num_bindings_in_file: self.bindings.len() as i64,
            param_names: Vec::new(),
            has_varargs: false,
            has_kwargs: false,
            num_keyword_only: 0,
            locals: self.frames[frame].clone(),
            cell_indices: self.frames[frame]
                .iter()
                .enumerate()
                .filter(|(_, b)| self.bindings[**b].scope == Scope::Cell)
                .map(|(i, _)| i)
                .collect(),
            freevars: Vec::new(),
            globals: self.globals.clone(),
            is_toplevel: true,
            mutation_free: !self.saw_possible_mutation_at_top_level,
            body_len: 1,
            doc: None,
        });
    }

    fn check_load_after_statement(&mut self, statements: &[Stmt]) {
        let mut first_statement: Option<&Stmt> = None;
        for statement in statements {
            // Ignore string literals (e.g. docstrings).
            if let Stmt::Expr(Expr::Str(_)) = statement {
                continue;
            }
            if let Stmt::Load { off, .. } = statement {
                if let Some(first) = first_statement {
                    let (line, _) = self.location(first.start());
                    self.err(
                        *off,
                        &format!(
                            "load statements must appear before any other statement (first non-load statement at line {line})"
                        ),
                    );
                    return;
                }
            } else if first_statement.is_none() {
                first_statement = Some(statement);
            }
        }
    }
}

fn param_ident(p: &Param) -> Option<&Ident> {
    match p {
        Param::Mand { id, .. } | Param::Opt { id, .. } | Param::StarStar { id, .. } => Some(id),
        Param::Star { id, .. } => id.as_ref(),
    }
}

fn param_name(p: &Param) -> Option<Units> {
    param_ident(p).map(|i| i.name.clone())
}

fn param_type(p: &Param) -> Option<&Expr> {
    match p {
        Param::Mand { ty, .. }
        | Param::Opt { ty, .. }
        | Param::Star { ty, .. }
        | Param::StarStar { ty, .. } => ty.as_ref(),
    }
}

fn collect_bound<'e>(e: &'e Expr, out: &mut Vec<&'e Ident>) {
    match e {
        Expr::Ident(id) => {
            if !out.iter().any(|o| o.uid == id.uid) {
                out.push(id);
            }
        }
        Expr::List { elems, .. } => {
            for x in elems {
                collect_bound(x, out);
            }
        }
        _ => {}
    }
}

fn is_pure_binding(lhs: &Expr) -> bool {
    match lhs {
        Expr::Ident(_) => true,
        Expr::List { elems, .. } => elems.iter().all(is_pure_binding),
        _ => false,
    }
}

/// `Function.getDocumentation`: the first statement, when it is a string literal.
fn documentation(body: &[Stmt]) -> Option<Units> {
    match body.first() {
        Some(Stmt::Expr(Expr::Str(s))) => Some(s.value.clone()),
        _ => None,
    }
}

/// The `F` line `ResolverDump` writes for a function.
pub fn describe(out: &mut String, f: &FunctionInfo, bindings: &[Binding]) {
    use super::dump::quote;
    use std::fmt::Write;
    let list = |ids: &[usize]| {
        ids.iter()
            .map(|&b| {
                let b = &bindings[b];
                format!("{}.{}.{}", b.scope.name(), b.index, b.id)
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let params = f
        .param_names
        .iter()
        .map(|n| n.as_ref().map_or("nil".to_string(), |n| quote(n)))
        .collect::<Vec<_>>()
        .join(" ");
    let cells = f
        .cell_indices
        .iter()
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let globals = f
        .globals
        .iter()
        .map(|g| quote(g))
        .collect::<Vec<_>>()
        .join(" ");
    let _ = writeln!(
        out,
        "F {} {}:{} id={} bindings={} params=[{}] varargs={} kwargs={} kwonly={} locals=[{}] cells=[{}] free=[{}] globals=[{}] toplevel={} pure={} body={} doc={}",
        quote(&f.name),
        f.line,
        f.column,
        f.function_id,
        f.num_bindings_in_file,
        params,
        f.has_varargs,
        f.has_kwargs,
        f.num_keyword_only,
        list(&f.locals),
        cells,
        list(&f.freevars),
        globals,
        f.is_toplevel,
        f.mutation_free,
        f.body_len,
        f.doc.as_ref().map_or("nil".to_string(), |d| quote(d)),
    );
}
