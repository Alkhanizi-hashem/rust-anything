//! `TypeTagger`: records the types the source declares (annotations, type aliases, loads) in a
//! `TypeTable`, and the errors in those declarations.

use super::ast::*;
use super::labels::label;
use super::lexer::{Lexer, u};
use super::printer::to_string;
use super::resolver::{Binding, Scope};
use super::spelling::did_you_mean;
use super::table::*;
use super::tmodule::{self, Constructor};
use super::types::*;
use super::walk::*;
use std::collections::HashMap;
use std::rc::Rc;

pub fn text(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

pub fn exc(class: &'static str, message: String) -> Exc {
    Exc { class, message }
}

pub fn npe(message: String) -> Exc {
    exc("NullPointerException", message)
}

/// The `(binding index, parameter index)` pairs of the type parameters in scope.
pub type TypeParams = Vec<(usize, usize)>;

pub struct Tagger<'a> {
    pub info: &'a Info,
    pub lx: &'a mut Lexer,
    pub table: TypeTable,
    pub with_loader: bool,
    function_stack: Vec<usize>,
    file_defined: Vec<String>,
    /// The type each cast expression names, by the offset of the cast.
    pub casts: HashMap<usize, Ty>,
    /// The first exception the Java code would throw; nothing is visited after it.
    pub exception: Option<Exc>,
}

impl<'a> Tagger<'a> {
    pub fn new(info: &'a Info, lx: &'a mut Lexer, with_loader: bool) -> Tagger<'a> {
        Tagger {
            info,
            lx,
            table: TypeTable::new(info),
            with_loader,
            function_stack: Vec::new(),
            file_defined: Vec::new(),
            casts: HashMap::new(),
            exception: None,
        }
    }

    fn errorf(&mut self, offset: usize, message: String) {
        self.table.add_error(offset, message);
    }

    fn errorf_typed(&mut self, offset: usize, message: String) {
        self.table
            .add_error_relevant_only_in_typed_code(offset, message);
    }

    fn binding(&self, id: &Ident) -> Option<&'a Binding> {
        let info: &'a Info = self.info;
        info.ident_binding[id.uid].map(|b| &info.bindings[b])
    }

    fn binding_index(&self, id: &Ident) -> Option<usize> {
        self.info.ident_binding[id.uid]
    }

    fn binding_of(&self, id: &Ident) -> R<&'a Binding> {
        self.binding(id)
            .ok_or_else(|| npe(format!("no binding set on identifier '{}'", text(&id.name))))
    }

    pub fn push_function(&mut self, f: usize) {
        self.function_stack.push(f);
    }

    fn set_uses_type_syntax(&mut self) {
        if let Some(&first) = self.function_stack.first() {
            self.table.set_uses_type_syntax(self.info, first);
        }
        if let Some(&last) = self.function_stack.last() {
            self.table.set_uses_type_syntax(self.info, last);
        }
    }

    // ---- type constructors --------------------------------------------------------------------

    fn resolve_type_constructor(&mut self, id: &Ident) -> R<Option<Rc<Ctor>>> {
        let name = text(&id.name);
        let Some(binding) = self.binding(id) else {
            return Err(npe(
                "Cannot invoke \"net.starlark.java.syntax.Resolver$Binding.getScope()\" because \"<local3>\" is null"
                    .into(),
            ));
        };
        let scope = binding.scope;
        if !matches!(scope, Scope::Universal | Scope::Predeclared | Scope::Global) {
            if binding.toplevel_local
                && let Some(c) = self.table.type_constructor(binding)
            {
                return Ok(Some(c));
            }
            self.errorf(
                id.off,
                format!("local symbol '{name}' cannot be used as a type"),
            );
            return Ok(None);
        } else if scope == Scope::Global
            && let Some(c) = self.table.type_constructor(binding)
        {
            return Ok(Some(c));
        }
        match tmodule::type_constructor(&name) {
            Constructor::Found(c) => Ok(Some(c)),
            Constructor::NotAType => {
                self.errorf(
                    id.off,
                    format!("{} symbol '{name}' cannot be used as a type", scope.name()),
                );
                Ok(None)
            }
            Constructor::Undefined {
                message,
                candidates,
            } => {
                let mut all: Vec<String> = Vec::new();
                for c in self
                    .file_defined
                    .iter()
                    .cloned()
                    .chain(candidates.into_iter().flatten())
                {
                    if !all.contains(&c) {
                        all.push(c);
                    }
                }
                let suggestion = if all.is_empty() {
                    String::new()
                } else {
                    did_you_mean(name, all).unwrap_or_default()
                };
                self.errorf(id.off, format!("{message}{suggestion}"));
                Ok(None)
            }
        }
    }

    // ---- extracting types from expressions ------------------------------------------------------

    fn extract_term(&mut self, expr: &Expr, params: &TypeParams) -> R<Term> {
        match expr {
            Expr::Binary { x, op, y, .. } => {
                if *op == "PIPE" {
                    let tx = self.extract_type_or_term(x, params)?;
                    let ty = self.extract_type_or_term(y, params)?;
                    if !params.is_empty() && (tx.is_open() || ty.is_open()) {
                        return Ok(Term::Union(Box::new(tx), Box::new(ty)));
                    }
                    return Ok(Term::Ty(union(&[as_type(&tx), as_type(&ty)])));
                }
                self.errorf(
                    expr.start(),
                    format!("binary operator '{}' is not supported", label(op)),
                );
                return Ok(Term::Ty(any()));
            }
            Expr::TypeApp {
                constructor, args, ..
            } => {
                let Some(ctor) = self.resolve_type_constructor(constructor)? else {
                    return Ok(Term::Ty(any()));
                };
                let mut arguments = Vec::with_capacity(args.len());
                for a in args {
                    arguments.push(self.extract_term(a, params)?);
                }
                if !params.is_empty() && arguments.iter().any(Term::is_open) {
                    return Ok(Term::App(ctor, arguments));
                }
                return match ctor.create(&arguments) {
                    Ok(t) => Ok(Term::Ty(t)),
                    Err(Failure(m)) => {
                        self.errorf(expr.start(), m);
                        Ok(Term::Ty(any()))
                    }
                };
            }
            Expr::Ident(id) => {
                let b = self.binding_index(id);
                if let Some((_, index)) = params.iter().find(|(pb, _)| Some(*pb) == b) {
                    self.binding_of(id)?;
                    return Ok(Term::Variable {
                        name: text(&id.name),
                        index: *index,
                    });
                }
                let Some(ctor) = self.resolve_type_constructor(id)? else {
                    return Ok(Term::Ty(any()));
                };
                return match ctor.create(&[]) {
                    Ok(t) => Ok(Term::Ty(t)),
                    Err(Failure(m)) => {
                        self.errorf(expr.start(), m);
                        Ok(Term::Ty(any()))
                    }
                };
            }
            Expr::Ellipsis(_) => return Ok(Term::Ellipsis),
            Expr::List { tuple, elems, .. } => {
                if *tuple {
                    if elems.is_empty() {
                        return Ok(Term::EmptyTuple);
                    }
                } else {
                    let mut terms = Vec::with_capacity(elems.len());
                    for e in elems {
                        terms.push(self.extract_term(e, params)?);
                    }
                    return Ok(Term::List(terms));
                }
            }
            Expr::Dict { entries, .. } => {
                let mut map: Vec<(String, Term)> = Vec::new();
                for entry in entries {
                    if let Expr::Str(s) = &entry.key {
                        let key = text(&s.value);
                        let value = self.extract_type_or_term(&entry.value, params)?;
                        match map.iter_mut().find(|(k, _)| *k == key) {
                            Some(previous) => {
                                previous.1 = value;
                                self.errorf(
                                    s.start,
                                    format!(
                                        "dictionary expression has duplicate key: {}",
                                        text(&to_string(&entry.key))
                                    ),
                                );
                            }
                            None => map.push((key, value)),
                        }
                    } else {
                        self.errorf(
                            entry.key.start(),
                            format!(
                                "expected a string literal but got '{}'",
                                text(&to_string(&entry.key))
                            ),
                        );
                    }
                }
                return Ok(Term::Dict(map));
            }
            _ => {}
        }
        self.errorf(
            expr.start(),
            format!("unexpected expression '{}'", text(&to_string(expr))),
        );
        Ok(Term::Ty(any()))
    }

    fn extract_type_or_term(&mut self, expr: &Expr, params: &TypeParams) -> R<Term> {
        let arg = self.extract_term(expr, params)?;
        if matches!(arg, Term::Ty(_)) {
            return Ok(arg);
        }
        if !params.is_empty() && arg.is_or_evaluates_to_type() {
            return Ok(arg);
        }
        self.errorf(
            expr.start(),
            format!(
                "expression '{}' {}.",
                text(&to_string(expr)),
                if params.is_empty() {
                    "is not a valid type"
                } else {
                    "does not evaluate to a type"
                }
            ),
        );
        Ok(Term::Ty(any()))
    }

    pub fn extract_type(&mut self, expr: &Expr) -> R<Ty> {
        let t = self.extract_type_or_term(expr, &Vec::new())?;
        Ok(as_type(&t))
    }

    // ---- function types ---------------------------------------------------------------------------

    fn create_function_type(&mut self, f: usize, params: &[Param], ret: Option<&Expr>) -> R<Ty> {
        let nonres = self.info.num_non_residual(f);
        let names = self.info.param_names(f)[..nonres].to_vec();
        let mut types: Option<Vec<Ty>> = None;
        let mut num_positional = 0;
        let mut param_index = 0;
        let mut star: Option<&Param> = None;
        let mut star_star: Option<&Param> = None;
        for param in params {
            match param {
                Param::Star { .. } => {
                    star = Some(param);
                    continue;
                }
                Param::StarStar { .. } => {
                    star_star = Some(param);
                    continue;
                }
                _ => {}
            }
            if star.is_none() {
                num_positional += 1;
            }
            let mut param_type = any();
            if let Some(te) = param_type_expr(param) {
                param_type = self.extract_type(te)?;
                if param_type != any() && types.is_none() {
                    types = Some(vec![any(); param_index]);
                }
            }
            if let Some(t) = types.as_mut() {
                t.push(param_type);
            }
            param_index += 1;
        }
        let mut varargs = None;
        if let Some(Param::Star {
            id: Some(_), ty, ..
        }) = star
        {
            varargs = Some(match ty {
                None => any(),
                Some(te) => self.extract_type(te)?,
            });
        }
        let mut kwargs = None;
        if let Some(Param::StarStar { ty, .. }) = star_star {
            kwargs = Some(match ty {
                None => any(),
                Some(te) => self.extract_type(te)?,
            });
        }
        let returns = match ret {
            Some(r) => self.extract_type(r)?,
            None => any(),
        };
        if let Some(t) = &types
            && t.len() != names.len()
        {
            return Err(illegal_argument(format!("{} != {}", names.len(), t.len())));
        }
        general_callable_with(
            names,
            types,
            0,
            num_positional,
            self.info.mandatory_indices(f),
            varargs,
            kwargs,
            returns,
        )
    }

    // ---- recording ----------------------------------------------------------------------------------

    fn set_identifier_type(&mut self, is_def: bool, node_off: usize, id: &Ident, t: Ty) -> R<()> {
        if !self.error_if_type_already_set(is_def, node_off, id)? {
            let b = self.binding_of(id)?;
            self.table.set_declared_type(b, t);
        }
        Ok(())
    }

    fn error_if_type_already_set(&mut self, is_def: bool, node_off: usize, id: &Ident) -> R<bool> {
        let binding = self.binding_of(id)?;
        let name = text(&id.name);
        if binding.first_off != id.off {
            if is_def {
                self.errorf_typed(id.off, format!("function '{name}' was previously declared"));
            } else {
                self.errorf_typed(
                    id.off,
                    format!("type annotation on '{name}' may only appear at its declaration"),
                );
            }
            if binding.syntactic {
                self.errorf_typed(
                    binding.first_off,
                    format!("'{name}' previously declared here"),
                );
            }
            self.error_if_type_constructor(node_off, id)?;
            self.table.clear_declared_type(binding);
            return Ok(true);
        }
        if self.table.has_binding_type(binding) {
            let (line, column) = {
                let line = self.lx.line_at(binding.first_off as i64);
                (
                    line,
                    binding.first_off as i64 - self.lx.linestart[line] as i64 + 1,
                )
            };
            let was = self
                .table
                .binding_type(self.info, binding)?
                .map(|t| t.repr())
                .unwrap_or_else(|| "null".into());
            return Err(illegal_argument(format!(
                "Expected type of binding {}[{}] {name} @ f:{line}:{column} to be null but was {was}",
                binding.scope.name(),
                binding.index,
            )));
        }
        Ok(false)
    }

    fn set_type_constructor(&mut self, node_off: usize, id: &Ident, c: Rc<Ctor>) -> R<()> {
        let binding = self.binding_of(id)?;
        if !(binding.scope == Scope::Global || binding.toplevel_local) {
            return Err(illegal_argument(format!(
                "'{}' must be either a global or a file-level local",
                text(&id.name)
            )));
        }
        if self.error_if_type_constructor(node_off, id)? {
            return Ok(());
        }
        let name = text(&id.name);
        if !self.file_defined.contains(&name) {
            self.file_defined.push(name);
        }
        self.table.set_type_constructor(binding, c);
        Ok(())
    }

    fn error_if_type_constructor(&mut self, node_off: usize, id: &Ident) -> R<bool> {
        let binding = self.binding_of(id)?;
        if self.table.type_constructor(binding).is_some() {
            let name = text(&id.name);
            self.errorf_typed(node_off, format!("type '{name}' redeclared"));
            self.errorf_typed(
                binding.first_off,
                format!("'{name}' previously declared here"),
            );
            return Ok(true);
        }
        Ok(false)
    }

    // ---- the visits ---------------------------------------------------------------------------------

    fn visit_stmt(&mut self, s: &Stmt) -> R<()> {
        match s {
            Stmt::Assign { lhs, ty, .. } => {
                if let Some(te) = ty {
                    self.set_uses_type_syntax();
                    let t = self.extract_type(te)?;
                    let Expr::Ident(id) = lhs else {
                        return Err(exc(
                            "ClassCastException",
                            format!(
                                "class net.starlark.java.syntax.{} cannot be cast to class net.starlark.java.syntax.Identifier (net.starlark.java.syntax.{} and net.starlark.java.syntax.Identifier are in unnamed module of loader 'app')",
                                class_name(lhs),
                                class_name(lhs)
                            ),
                        ));
                    };
                    self.set_identifier_type(false, s.start(), id, t)?;
                }
                for id in bound_identifiers(lhs) {
                    self.error_if_type_constructor(s.start(), id)?;
                }
                walk_stmt(self, s);
            }
            Stmt::Def {
                off,
                id,
                type_params,
                params,
                ret,
                ..
            } => {
                let Some(&f) = self.info.function_of.get(&('d', *off)) else {
                    return Err(npe("def without a resolved function".into()));
                };
                self.function_stack.push(f);
                let annotated = ret.is_some()
                    || !type_params.is_empty()
                    || params.iter().any(|p| param_type_expr(p).is_some());
                if annotated {
                    let t = self.create_function_type(f, params, ret.as_ref())?;
                    let prev = self.table.annotated_function_type(self.info, f);
                    if let Some(prev) = prev {
                        return Err(illegal_argument(format!(
                            "Expected type of resolved function {} to be null but was {}",
                            text(&self.info.functions[f].name),
                            prev.repr()
                        )));
                    }
                    if !self.error_if_type_already_set(true, *off, id)? {
                        let b = self.binding_of(id)?;
                        self.table.set_annotated_function_type(self.info, b, f, t);
                    }
                    self.set_uses_type_syntax();
                } else if !self.error_if_type_already_set(true, *off, id)? {
                    let b = self.binding_of(id)?;
                    self.table.set_unannotated_function_type(b, f);
                }
                walk_stmt(self, s);
                if self.function_stack.pop() != Some(f) {
                    return Err(illegal_state());
                }
            }
            Stmt::Load {
                off,
                module,
                bindings,
                ..
            } => {
                if !self.with_loader {
                    self.errorf(
                        *off,
                        "load statements are not supported because no module loader has been defined"
                            .into(),
                    );
                    return Ok(());
                }
                let import = text(&module.value);
                let Some(loaded) = tmodule::load(&import) else {
                    self.errorf(*off, format!("module '{import}' not found"));
                    return Ok(());
                };
                for (local, original) in bindings {
                    let original_name = text(&original.name);
                    if !loaded.names.contains(&original_name.as_str()) {
                        let suggestion = did_you_mean(
                            original_name.clone(),
                            loaded.names.iter().map(|n| n.to_string()).collect(),
                        )
                        .unwrap_or_default();
                        self.errorf(
                            original.off,
                            format!(
                                "module '{import}' does not contain symbol '{original_name}'{suggestion}"
                            ),
                        );
                        continue;
                    }
                    match loaded.export_type(&original_name) {
                        Some(t) => self.set_identifier_type(false, *off, local, t)?,
                        None => {
                            self.error_if_type_already_set(false, *off, local)?;
                        }
                    }
                    if let Some(c) = loaded.export_constructor(&original_name) {
                        self.set_type_constructor(*off, local, c)?;
                    }
                }
            }
            Stmt::TypeAlias {
                off,
                id,
                params,
                definition,
            } => {
                self.set_uses_type_syntax();
                let name = text(&id.name);
                let ctor = if params.is_empty() {
                    let d = self.extract_type(definition)?;
                    Ctor::Wrap(name, d)
                } else {
                    let mut type_params: TypeParams = Vec::new();
                    for (i, p) in params.iter().enumerate() {
                        let b = self
                            .binding_index(p)
                            .ok_or_else(|| npe("no binding".into()))?;
                        if type_params.iter().any(|(pb, _)| *pb == b) {
                            return Err(illegal_argument(format!(
                                "Multiple entries with same key: {}",
                                text(&p.name)
                            )));
                        }
                        type_params.push((b, i));
                    }
                    let term = self.extract_type_or_term(definition, &type_params)?;
                    if !term.is_or_evaluates_to_type() {
                        return Err(illegal_argument(format!("cannot evaluate {}", term.repr())));
                    }
                    Ctor::Composite {
                        name,
                        arity: type_params.len(),
                        root: term,
                    }
                };
                self.set_identifier_type(false, *off, id, type_())?;
                self.set_type_constructor(*off, id, Rc::new(ctor))?;
            }
            Stmt::Var { id, ty, .. } => {
                let t = self.extract_type(ty)?;
                self.set_identifier_type(false, s.start(), id, t)?;
                self.set_uses_type_syntax();
            }
            _ => walk_stmt(self, s),
        }
        Ok(())
    }

    fn visit_param(&mut self, p: &Param) -> R<()> {
        if let Some(id) = param_ident(p) {
            let mut t = any();
            if let Some(te) = param_type_expr(p) {
                self.set_uses_type_syntax();
                t = self.extract_type(te)?;
                match p {
                    Param::Star { .. } => t = homogeneous_tuple(t),
                    Param::StarStar { .. } => t = dict(str_(), t),
                    _ => {}
                }
            }
            self.set_identifier_type(false, p.start(), id, t)?;
        }
        walk_param(self, p);
        Ok(())
    }

    fn visit_expr(&mut self, e: &Expr) -> R<()> {
        if let Expr::Cast { off, ty, .. } = e {
            self.set_uses_type_syntax();
            let t = self.extract_type(ty)?;
            self.casts.insert(*off, t);
        }
        walk_expr(self, e);
        Ok(())
    }

    /// `visit(StarlarkFile)` and `visitProgram`: the statements of the toplevel function.
    pub fn visit_file(&mut self, stmts: &[Stmt]) -> R<()> {
        if !self.function_stack.is_empty() {
            return Err(illegal_state());
        }
        let top = self.info.toplevel();
        self.function_stack.push(top);
        walk_block(self, stmts);
        if let Some(e) = self.exception.take() {
            return Err(e);
        }
        if self.function_stack.pop() != Some(top) {
            return Err(illegal_state());
        }
        Ok(())
    }

    /// `tagExpr`.
    pub fn visit_toplevel_expr(&mut self, e: &Expr) -> R<()> {
        self.function_stack.push(self.info.toplevel());
        self.expr(e);
        match self.exception.take() {
            Some(x) => Err(x),
            None => Ok(()),
        }
    }
}

impl Visit for Tagger<'_> {
    fn stmt(&mut self, s: &Stmt) {
        if self.exception.is_some() {
            return;
        }
        if let Err(e) = self.visit_stmt(s) {
            self.exception = Some(e);
        }
    }

    fn param(&mut self, p: &Param) {
        if self.exception.is_some() {
            return;
        }
        if let Err(e) = self.visit_param(p) {
            self.exception = Some(e);
        }
    }

    fn expr(&mut self, e: &Expr) {
        if self.exception.is_some() {
            return;
        }
        if let Err(x) = self.visit_expr(e) {
            self.exception = Some(x);
        }
    }
}

pub fn as_type(t: &Term) -> Ty {
    match t {
        Term::Ty(t) => t.clone(),
        _ => any(),
    }
}

pub fn param_ident(p: &Param) -> Option<&Ident> {
    match p {
        Param::Mand { id, .. } | Param::Opt { id, .. } | Param::StarStar { id, .. } => Some(id),
        Param::Star { id, .. } => id.as_ref(),
    }
}

pub fn param_type_expr(p: &Param) -> Option<&Expr> {
    match p {
        Param::Mand { ty, .. }
        | Param::Opt { ty, .. }
        | Param::Star { ty, .. }
        | Param::StarStar { ty, .. } => ty.as_ref(),
    }
}

/// `Identifier.boundIdentifiers`.
pub fn bound_identifiers(lhs: &Expr) -> Vec<&Ident> {
    let mut out = Vec::new();
    fn collect<'e>(e: &'e Expr, out: &mut Vec<&'e Ident>) {
        match e {
            Expr::Ident(id) => out.push(id),
            Expr::List { elems, .. } => {
                for x in elems {
                    collect(x, out);
                }
            }
            _ => {}
        }
    }
    collect(lhs, &mut out);
    out
}

/// The simple name of the Java class of an expression.
pub fn class_name(e: &Expr) -> &'static str {
    match e {
        Expr::Ident(_) => "Identifier",
        Expr::Int { .. } => "IntLiteral",
        Expr::Float { .. } => "FloatLiteral",
        Expr::Str(_) => "StringLiteral",
        Expr::Ellipsis(_) => "Ellipsis",
        Expr::List { .. } => "ListExpression",
        Expr::Dict { .. } => "DictExpression",
        Expr::Comp { .. } => "Comprehension",
        Expr::Unary { .. } => "UnaryOperatorExpression",
        Expr::Binary { .. } => "BinaryOperatorExpression",
        Expr::Cond { .. } => "ConditionalExpression",
        Expr::Call { .. } => "CallExpression",
        Expr::Dot { .. } => "DotExpression",
        Expr::Index { .. } => "IndexExpression",
        Expr::Slice { .. } => "SliceExpression",
        Expr::Lambda { .. } => "LambdaExpression",
        Expr::Cast { .. } => "CastExpression",
        Expr::IsInstance { .. } => "IsInstanceExpression",
        Expr::TypeApp { .. } => "TypeApplication",
    }
}

#[allow(dead_code)]
fn unused() {
    let _ = u("");
}
