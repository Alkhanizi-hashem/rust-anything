//! The Rust port of Starlark's `Program` (`net.starlark.java.syntax.Program`): what compiling a resolved
//! file or expression records (loads, doc comments, mutation freedom), compared through
//! `ProgramDump.compile`.
//!
//! The lexer, parser and tree are the parser port's (`../parser-rs`), the resolver the resolver port's
//! (`../resolver-rs`), the node printer and the spelling suggestions those of `../nodeprinter-rs` and
//! `../spelling-rs`, all included by path.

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
#[path = "../../resolver-rs/src/port/resolver.rs"]
mod resolver;
#[path = "../../spelling-rs/src/port.rs"]
mod spelling;

use std::fmt::Write;

/// Port of `compile` (`ProgramDump.java:17`).
#[allow(clippy::too_many_arguments)]
pub fn compile(
    source: String,
    type_syntax: bool,
    tolerate: bool,
    resolve_type_syntax: bool,
    load_binds_globally: bool,
    allow_toplevel_rebinding: bool,
    require_load_first: bool,
    mode: i64,
) -> Result<String, String> {
    let options = resolver::FileOptions {
        resolve_type_syntax,
        load_binds_globally,
        allow_toplevel_rebinding,
        require_load_statements_first: require_load_first,
    };
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || run(&source, type_syntax, tolerate, options, mode))
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "program panicked".to_string())?
}

fn errors(out: &mut String, lx: &lexer::Lexer) {
    out.push_str("FAIL\n");
    for (_, line, column, message) in &lx.errors {
        let _ = writeln!(out, "E {line}:{column} {}", dump::quote(message));
    }
}

fn run(
    source: &str,
    type_syntax: bool,
    tolerate: bool,
    options: resolver::FileOptions,
    mode: i64,
) -> Result<String, String> {
    let lx = lexer::Lexer::new(source, false, type_syntax);
    let mut p = parser::Parser::new(
        lx,
        parser::Options {
            allow_type_syntax: type_syntax,
            tolerate_invalid_type_exprs: tolerate,
        },
    );
    let mut out = String::new();
    let statements;
    let expr;
    if mode == 0 {
        statements = p.parse_file_input();
        expr = None;
    } else {
        // `Parser.parseExpression` throws when anything was reported
        let e = p.parse_value_or_type_expr(false);
        if !p.lx.errors.is_empty() {
            errors(&mut out, &p.lx);
            return match &p.lx.failure {
                Some(f) => Err(f.clone()),
                None => Ok(out),
            };
        }
        statements = Vec::new();
        expr = Some(e);
    }
    let uid_count = p.next_uid;
    let mut r = resolver::Resolver::new(&mut p.lx, options, uid_count);
    match &expr {
        None => r.resolve_file(&statements),
        Some(e) => r.resolve_expr(e),
    }
    if let Some(f) = r.failure.take() {
        return Err(f);
    }
    let functions = std::mem::take(&mut r.functions);
    let bindings = std::mem::take(&mut r.bindings);
    let doc_comments = std::mem::take(&mut r.doc_comments);
    drop(r);
    if !p.lx.errors.is_empty() {
        errors(&mut out, &p.lx);
        return match &p.lx.failure {
            Some(f) => Err(f.clone()),
            None => Ok(out),
        };
    }
    let function = functions.last().expect("a function");
    let _ = writeln!(out, "OK {}", function.mutation_free);
    // loads
    for s in &statements {
        if let ast::Stmt::Load { module, .. } = s {
            let line = p.lx.line_at(module.start as i64);
            let column = module.start as i64 - p.lx.linestart[line] as i64 + 1;
            let _ = writeln!(out, "L {} {line}:{column}", dump::quote(&module.value));
        }
    }
    // doc comments of globals, and the doc comment lines nothing uses
    let mut used: Vec<usize> = Vec::new();
    for (name, docs) in &doc_comments {
        let mut text = lexer::Units::new();
        for (i, (off, t)) in docs.lines.iter().enumerate() {
            used.push(*off);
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
    for c in &p.lx.comments {
        let is_doc = c.text.starts_with(&[b'#' as u16, b':' as u16]);
        if mode == 0 && is_doc && !used.contains(&c.start) {
            let _ = writeln!(out, "U {} {}", c.start, dump::quote(&c.text));
        }
    }
    resolver::describe(&mut out, function, &bindings);
    match &p.lx.failure {
        Some(f) => Err(f.clone()),
        None => Ok(out),
    }
}
