//! The Rust port of Starlark's `NodePrinter` (`net.starlark.java.syntax.NodePrinter`) and of the
//! `toString` methods of the expression nodes that override the printer, compared through
//! `NodePrinterDump.print`.
//!
//! The lexer, parser and syntax tree are the parser port's (`../parser-rs`), included by path.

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
mod printer;

use std::fmt::Write;

/// Port of `print` (`NodePrinterDump.java:18`).
pub fn print(source: String, type_syntax: bool, tolerate: bool) -> Result<String, String> {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || run(&source, type_syntax, tolerate))
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "printer panicked".to_string())?
}

fn collect<'a>(s: &'a ast::Stmt, out: &mut Vec<&'a ast::Expr>) {
    use ast::{Param, Stmt};
    match s {
        Stmt::Assign { lhs, ty, rhs, .. } => {
            out.push(lhs);
            out.extend(ty.as_ref());
            out.push(rhs);
        }
        Stmt::Expr(e) => out.push(e),
        Stmt::Return { result, .. } => out.extend(result.as_ref()),
        Stmt::For {
            vars,
            collection,
            body,
            ..
        } => {
            out.push(vars);
            out.push(collection);
            body.iter().for_each(|b| collect(b, out));
        }
        Stmt::If {
            cond, then, other, ..
        } => {
            out.push(cond);
            then.iter().for_each(|b| collect(b, out));
            if let Some(o) = other {
                o.iter().for_each(|b| collect(b, out));
            }
        }
        Stmt::Def {
            params, ret, body, ..
        } => {
            for p in params {
                match p {
                    Param::Opt { default, ty, .. } => {
                        out.push(default);
                        out.extend(ty.as_ref());
                    }
                    Param::Mand { ty, .. }
                    | Param::Star { ty, .. }
                    | Param::StarStar { ty, .. } => out.extend(ty.as_ref()),
                }
            }
            out.extend(ret.as_ref());
            body.iter().for_each(|b| collect(b, out));
        }
        Stmt::Var { ty, .. } => out.push(ty),
        Stmt::TypeAlias { definition, .. } => out.push(definition),
        Stmt::Flow { .. } | Stmt::Load { .. } => {}
    }
}

fn run(source: &str, type_syntax: bool, tolerate: bool) -> Result<String, String> {
    let lx = lexer::Lexer::new(source, false, type_syntax);
    let mut p = parser::Parser::new(
        lx,
        parser::Options {
            allow_type_syntax: type_syntax,
            tolerate_invalid_type_exprs: tolerate,
        },
    );
    let statements = p.parse_file_input();
    let mut out = String::new();
    for s in &statements {
        let _ = writeln!(out, "P {}", dump::quote(&printer::pretty_stmt(s)));
    }
    let mut exprs = Vec::new();
    for s in &statements {
        collect(s, &mut exprs);
    }
    for e in exprs {
        let _ = writeln!(out, "T {}", dump::quote(&printer::to_string(e)));
    }
    for (_, line, column, message) in &p.lx.errors {
        let _ = writeln!(out, "E {line}:{column} {}", dump::quote(message));
    }
    match p.lx.failure {
        Some(f) => Err(f),
        None => Ok(out),
    }
}
