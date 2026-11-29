//! The Rust port of Starlark's parser (`net.starlark.java.syntax.Parser`), with the lexer (see
//! `lexer-rs`) it reads from, compared through `ParserDump.parse`, a text dump of the syntax tree,
//! comments and errors.

#![forbid(unsafe_code)]

mod ast;
mod dump;
mod labels;
mod lexer;
mod parser;

use std::fmt::Write;

/// Port of `parse` (`ParserDump.java:19`): mode 0 parses a file, 1 an expression, any other a type
/// expression. See `ParserDump` for the text.
///
/// A deeply nested input overflows the Java parser's stack, which it reports as an error with the
/// Java stack trace in it; this one parses on a thread with a stack large enough not to.
pub fn parse(
    source: String,
    ascii_only: bool,
    type_syntax: bool,
    tolerate: bool,
    mode: i64,
) -> Result<String, String> {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || run(&source, ascii_only, type_syntax, tolerate, mode))
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "parser panicked".to_string())?
}

fn run(
    source: &str,
    ascii_only: bool,
    type_syntax: bool,
    tolerate: bool,
    mode: i64,
) -> Result<String, String> {
    let lx = lexer::Lexer::new(source, ascii_only, type_syntax);
    let mut p = parser::Parser::new(
        lx,
        parser::Options {
            allow_type_syntax: type_syntax,
            tolerate_invalid_type_exprs: tolerate,
        },
    );
    let mut out = String::new();
    if mode == 0 {
        let statements = p.parse_file_input();
        let mut d = dump::Dumper {
            lx: &mut p.lx,
            out: String::new(),
            bindings: None,
        };
        for s in &statements {
            d.out.push_str("S ");
            d.stmt(s);
            d.out.push('\n');
        }
        out = d.out;
        for c in &p.lx.comments {
            let _ = writeln!(out, "C {} {}", c.start, dump::quote(&c.text));
        }
        errors(&mut out, &p.lx);
    } else {
        let e = p.parse_value_or_type_expr(mode != 1);
        if p.lx.errors.is_empty() {
            let mut d = dump::Dumper {
                lx: &mut p.lx,
                out: String::from("X "),
                bindings: None,
            };
            d.expr(&e);
            d.out.push('\n');
            out = d.out;
        } else {
            out.push_str("FAIL\n");
            errors(&mut out, &p.lx);
        }
    }
    match p.lx.failure {
        Some(failure) => Err(failure),
        None => Ok(out),
    }
}

fn errors(out: &mut String, lx: &lexer::Lexer) {
    for (_, line, column, message) in &lx.errors {
        let _ = writeln!(out, "E {line}:{column} {}", dump::quote(message));
    }
}
