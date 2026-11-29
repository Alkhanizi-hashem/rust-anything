//! `NodeVisitor`: the order in which Bazel's syntax visitor reaches the nodes of a tree. The tagger
//! overrides some statements, parameters and expressions and keeps the default descent for the rest.

use super::ast::*;

pub trait Visit: Sized {
    /// `skipNonSymbolIdentifiers`: skip the names of keyword arguments and of fields.
    const SKIP_NON_SYMBOLS: bool = false;

    fn stmt(&mut self, s: &Stmt) {
        walk_stmt(self, s);
    }
    fn expr(&mut self, e: &Expr) {
        walk_expr(self, e);
    }
    fn param(&mut self, p: &Param) {
        walk_param(self, p);
    }
    fn ident(&mut self, _id: &Ident) {}
}

pub fn walk_block<V: Visit>(v: &mut V, stmts: &[Stmt]) {
    for s in stmts {
        v.stmt(s);
    }
}

pub fn walk_param<V: Visit>(v: &mut V, p: &Param) {
    match p {
        Param::Mand { id, ty } => {
            v.ident(id);
            if let Some(t) = ty {
                v.expr(t);
            }
        }
        Param::Opt { id, ty, default } => {
            v.ident(id);
            if let Some(t) = ty {
                v.expr(t);
            }
            v.expr(default);
        }
        Param::Star { id, ty, .. } => {
            if let Some(id) = id {
                v.ident(id);
            }
            if let Some(t) = ty {
                v.expr(t);
            }
        }
        Param::StarStar { id, ty, .. } => {
            v.ident(id);
            if let Some(t) = ty {
                v.expr(t);
            }
        }
    }
}

pub fn walk_stmt<V: Visit>(v: &mut V, s: &Stmt) {
    match s {
        Stmt::Assign { lhs, ty, rhs, .. } => {
            v.expr(lhs);
            if let Some(t) = ty {
                v.expr(t);
            }
            v.expr(rhs);
        }
        Stmt::Expr(e) => v.expr(e),
        Stmt::Flow { .. } => {}
        Stmt::For {
            vars,
            collection,
            body,
            ..
        } => {
            v.expr(vars);
            v.expr(collection);
            walk_block(v, body);
        }
        Stmt::If {
            cond, then, other, ..
        } => {
            v.expr(cond);
            walk_block(v, then);
            if let Some(o) = other {
                walk_block(v, o);
            }
        }
        Stmt::Def {
            id,
            type_params,
            params,
            ret,
            body,
            ..
        } => {
            v.ident(id);
            for t in type_params {
                v.ident(t);
            }
            for p in params {
                v.param(p);
            }
            if let Some(r) = ret {
                v.expr(r);
            }
            walk_block(v, body);
        }
        Stmt::Load { bindings, .. } => {
            for (local, _) in bindings {
                v.ident(local);
            }
        }
        Stmt::Return { result, .. } => {
            if let Some(r) = result {
                v.expr(r);
            }
        }
        Stmt::TypeAlias {
            id,
            params,
            definition,
            ..
        } => {
            v.ident(id);
            for p in params {
                v.ident(p);
            }
            v.expr(definition);
        }
        Stmt::Var { id, ty, .. } => {
            v.ident(id);
            v.expr(ty);
        }
    }
}

pub fn walk_expr<V: Visit>(v: &mut V, e: &Expr) {
    match e {
        Expr::Ident(id) => v.ident(id),
        Expr::Int { .. } | Expr::Float { .. } | Expr::Str(_) | Expr::Ellipsis(_) => {}
        Expr::List { elems, .. } => {
            for x in elems {
                v.expr(x);
            }
        }
        Expr::Dict { entries, .. } => {
            for en in entries {
                v.expr(&en.key);
                v.expr(&en.value);
            }
        }
        Expr::Comp { body, clauses, .. } => {
            match &**body {
                CompBody::Expr(x) => v.expr(x),
                CompBody::Entry(en) => {
                    v.expr(&en.key);
                    v.expr(&en.value);
                }
            }
            for c in clauses {
                match c {
                    Clause::For { vars, seq, .. } => {
                        v.expr(vars);
                        v.expr(seq);
                    }
                    Clause::If { cond, .. } => v.expr(cond),
                }
            }
        }
        Expr::Unary { x, .. } => v.expr(x),
        Expr::Binary { x, y, .. } => {
            v.expr(x);
            v.expr(y);
        }
        Expr::Cond { then, cond, other } => {
            v.expr(then);
            v.expr(cond);
            v.expr(other);
        }
        Expr::Call { function, args, .. } => {
            v.expr(function);
            for a in args {
                match a {
                    Arg::Pos(x) | Arg::Star(_, x) | Arg::StarStar(_, x) => v.expr(x),
                    Arg::Kw(id, x) => {
                        if !V::SKIP_NON_SYMBOLS {
                            v.ident(id);
                        }
                        v.expr(x);
                    }
                }
            }
        }
        Expr::Dot { object, field, .. } => {
            v.expr(object);
            if !V::SKIP_NON_SYMBOLS {
                v.ident(field);
            }
        }
        Expr::Index { object, key, .. } => {
            v.expr(object);
            v.expr(key);
        }
        Expr::Slice {
            object,
            start,
            stop,
            step,
            ..
        } => {
            v.expr(object);
            for x in [start, stop, step].into_iter().flatten() {
                v.expr(x);
            }
        }
        Expr::Lambda { params, body, .. } => {
            for p in params {
                v.param(p);
            }
            v.expr(body);
        }
        Expr::Cast { ty, value, .. } => {
            v.expr(ty);
            v.expr(value);
        }
        Expr::IsInstance { value, ty, .. } => {
            v.expr(value);
            v.expr(ty);
        }
        Expr::TypeApp {
            constructor, args, ..
        } => {
            v.ident(constructor);
            for a in args {
                v.expr(a);
            }
        }
    }
}
