//! The Rust port of Starlark's name resolver (`net.starlark.java.syntax.Resolver`), compared through
//! `ResolverDump.resolve`, a text dump of the bindings it sets, the functions it describes and the errors
//! it reports.
//!
//! The lexer, parser and syntax tree are the parser port's (`../parser-rs`), the node printer the node
//! printer port's (`../nodeprinter-rs`: the resolver quotes a node in "cannot assign to '...'") and the
//! spelling suggestions the first unit's (`../spelling-rs`), included by path.

#![forbid(unsafe_code)]
#![allow(dead_code)]

#[path = "../../parser-rs/src/port/ast.rs"]
mod ast;
#[path = "../../parser-rs/src/port/dump.rs"]
mod dump;
#[path = "../../parser-rs/src/port/labels.rs"]
mod labels;
#[path = "../../parser-rs/src/port/lexer.rs"]
mod lexer;
#[path = "../../parser-rs/src/port/parser.rs"]
mod parser;
#[path = "../../nodeprinter-rs/src/port/printer.rs"]
mod printer;
mod resolver;
#[path = "../../spelling-rs/src/port.rs"]
mod spelling;

use std::fmt::Write;

/// Port of `resolve` (`ResolverDump.java:74`).
#[allow(clippy::too_many_arguments)]
pub fn resolve(
    source: String,
    type_syntax: bool,
    tolerate: bool,
    resolve_type_syntax: bool,
    load_binds_globally: bool,
    allow_toplevel_rebinding: bool,
    require_load_first: bool,
) -> Result<String, String> {
    let options = resolver::FileOptions {
        resolve_type_syntax,
        load_binds_globally,
        allow_toplevel_rebinding,
        require_load_statements_first: require_load_first,
    };
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || run(&source, type_syntax, tolerate, options))
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "resolver panicked".to_string())?
}

fn run(
    source: &str,
    type_syntax: bool,
    tolerate: bool,
    options: resolver::FileOptions,
) -> Result<String, String> {
    let lx = lexer::Lexer::new(source, false, type_syntax);
    let mut p = parser::Parser::new(
        lx,
        parser::Options {
            allow_type_syntax: type_syntax,
            tolerate_invalid_type_exprs: tolerate,
        },
    );
    let statements = p.parse_file_input();
    let uid_count = p.next_uid;
    let mut r = resolver::Resolver::new(&mut p.lx, options, uid_count);
    r.resolve_file(&statements);
    if let Some(f) = r.failure.take() {
        return Err(f);
    }
    let binding_text: Vec<Option<String>> = r
        .ident_binding
        .iter()
        .map(|b| {
            b.map(|b| {
                let b = &r.bindings[b];
                format!(
                    "{}.{}.{}.{}.{}.{}",
                    b.scope.name(),
                    b.index,
                    b.id,
                    if b.syntactic { "S" } else { "s" },
                    if b.toplevel_local { "T" } else { "t" },
                    b.first_off
                )
            })
        })
        .collect();
    let functions = std::mem::take(&mut r.functions);
    let function_of = std::mem::take(&mut r.function_of);
    let doc_comments = std::mem::take(&mut r.doc_comments);
    let bindings = std::mem::take(&mut r.bindings);
    drop(r);

    let mut d = dump::Dumper {
        lx: &mut p.lx,
        out: String::new(),
        bindings: Some(binding_text),
    };
    for s in &statements {
        d.out.push_str("S ");
        d.stmt(s);
        d.out.push('\n');
    }
    let mut out = std::mem::take(&mut d.out);
    let describe = |out: &mut String, f: &resolver::FunctionInfo| {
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
            .map(|n| n.as_ref().map_or("nil".to_string(), |n| dump::quote(n)))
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
            .map(|g| dump::quote(g))
            .collect::<Vec<_>>()
            .join(" ");
        let _ = writeln!(
            out,
            "F {} {}:{} id={} bindings={} params=[{}] varargs={} kwargs={} kwonly={} locals=[{}] cells=[{}] free=[{}] globals=[{}] toplevel={} pure={} body={} doc={}",
            dump::quote(&f.name),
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
            f.doc.as_ref().map_or("nil".to_string(), |d| dump::quote(d)),
        );
    };
    describe(&mut out, functions.last().expect("the toplevel function"));
    let mut order: Vec<Option<usize>> = Vec::new();
    for s in &statements {
        walk_stmt(s, &function_of, &mut order);
    }
    for i in order {
        match i {
            Some(i) => describe(&mut out, &functions[i]),
            None => out.push_str("F -\n"),
        }
    }
    for (name, docs) in &doc_comments {
        let mut text = lexer::Units::new();
        for (i, (_, t)) in docs.lines.iter().enumerate() {
            if i > 0 {
                text.push(0x0a);
            }
            let prefix: lexer::Units = "#: ".encode_utf16().collect();
            text.extend(if t.starts_with(&prefix) {
                &t[3..]
            } else {
                &t[2..]
            });
        }
        let _ = writeln!(out, "D {} {}", dump::quote(name), dump::quote(&text));
    }
    for c in &d.lx.comments {
        let _ = writeln!(out, "C {} {}", c.start, dump::quote(&c.text));
    }
    for (_, line, column, message) in &d.lx.errors {
        let _ = writeln!(out, "E {line}:{column} {}", dump::quote(message));
    }
    match &d.lx.failure {
        Some(f) => Err(f.clone()),
        None => Ok(out),
    }
}

type Functions = std::collections::HashMap<(char, usize), usize>;

/// The functions of a tree in the order `NodeVisitor` reaches their def and lambda nodes.
fn walk_stmt(s: &ast::Stmt, f: &Functions, out: &mut Vec<Option<usize>>) {
    use ast::Stmt;
    match s {
        Stmt::Assign { lhs, ty, rhs, .. } => {
            walk_expr(lhs, f, out);
            if let Some(t) = ty {
                walk_expr(t, f, out);
            }
            walk_expr(rhs, f, out);
        }
        Stmt::Expr(e) => walk_expr(e, f, out),
        Stmt::Flow { .. } | Stmt::Load { .. } => {}
        Stmt::For {
            vars,
            collection,
            body,
            ..
        } => {
            walk_expr(vars, f, out);
            walk_expr(collection, f, out);
            body.iter().for_each(|b| walk_stmt(b, f, out));
        }
        Stmt::Def {
            off,
            params,
            ret,
            body,
            ..
        } => {
            out.push(f.get(&('d', *off)).copied());
            walk_params(params, f, out);
            if let Some(r) = ret {
                walk_expr(r, f, out);
            }
            body.iter().for_each(|b| walk_stmt(b, f, out));
        }
        Stmt::If {
            cond, then, other, ..
        } => {
            walk_expr(cond, f, out);
            then.iter().for_each(|b| walk_stmt(b, f, out));
            if let Some(o) = other {
                o.iter().for_each(|b| walk_stmt(b, f, out));
            }
        }
        Stmt::Return { result, .. } => {
            if let Some(r) = result {
                walk_expr(r, f, out);
            }
        }
        Stmt::TypeAlias { definition, .. } => walk_expr(definition, f, out),
        Stmt::Var { ty, .. } => walk_expr(ty, f, out),
    }
}

fn walk_params(params: &[ast::Param], f: &Functions, out: &mut Vec<Option<usize>>) {
    use ast::Param;
    for p in params {
        // `NodeVisitor.visit(Parameter)`: identifier, type, default value
        match p {
            Param::Mand { ty, .. } | Param::Star { ty, .. } | Param::StarStar { ty, .. } => {
                if let Some(t) = ty {
                    walk_expr(t, f, out);
                }
            }
            Param::Opt { ty, default, .. } => {
                if let Some(t) = ty {
                    walk_expr(t, f, out);
                }
                walk_expr(default, f, out);
            }
        }
    }
}

fn walk_expr(e: &ast::Expr, f: &Functions, out: &mut Vec<Option<usize>>) {
    use ast::{Arg, Clause, CompBody, Expr};
    match e {
        Expr::Ident(_)
        | Expr::Int { .. }
        | Expr::Float { .. }
        | Expr::Str(_)
        | Expr::Ellipsis(_) => {}
        Expr::List { elems, .. } => elems.iter().for_each(|x| walk_expr(x, f, out)),
        Expr::Dict { entries, .. } => {
            for en in entries {
                walk_expr(&en.key, f, out);
                walk_expr(&en.value, f, out);
            }
        }
        Expr::Comp { body, clauses, .. } => {
            match &**body {
                CompBody::Expr(x) => walk_expr(x, f, out),
                CompBody::Entry(en) => {
                    walk_expr(&en.key, f, out);
                    walk_expr(&en.value, f, out);
                }
            }
            for c in clauses {
                match c {
                    Clause::For { vars, seq, .. } => {
                        walk_expr(vars, f, out);
                        walk_expr(seq, f, out);
                    }
                    Clause::If { cond, .. } => walk_expr(cond, f, out),
                }
            }
        }
        Expr::Unary { x, .. } => walk_expr(x, f, out),
        Expr::Binary { x, y, .. } => {
            walk_expr(x, f, out);
            walk_expr(y, f, out);
        }
        Expr::Cond { then, cond, other } => {
            walk_expr(then, f, out);
            walk_expr(cond, f, out);
            walk_expr(other, f, out);
        }
        Expr::Call { function, args, .. } => {
            walk_expr(function, f, out);
            for a in args {
                match a {
                    Arg::Pos(v) | Arg::Kw(_, v) | Arg::Star(_, v) | Arg::StarStar(_, v) => {
                        walk_expr(v, f, out)
                    }
                }
            }
        }
        Expr::Dot { object, .. } => walk_expr(object, f, out),
        Expr::Index { object, key, .. } => {
            walk_expr(object, f, out);
            walk_expr(key, f, out);
        }
        Expr::Slice {
            object,
            start,
            stop,
            step,
            ..
        } => {
            walk_expr(object, f, out);
            for x in [start, stop, step].into_iter().flatten() {
                walk_expr(x, f, out);
            }
        }
        Expr::Lambda { off, params, body } => {
            out.push(f.get(&('l', *off)).copied());
            walk_params(params, f, out);
            walk_expr(body, f, out);
        }
        Expr::Cast { ty, value, .. } => {
            walk_expr(ty, f, out);
            walk_expr(value, f, out);
        }
        Expr::IsInstance { value, ty, .. } => {
            walk_expr(value, f, out);
            walk_expr(ty, f, out);
        }
        Expr::TypeApp { args, .. } => args.iter().for_each(|x| walk_expr(x, f, out)),
    }
}
