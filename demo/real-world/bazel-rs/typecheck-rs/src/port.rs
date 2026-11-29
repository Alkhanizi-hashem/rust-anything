//! The Rust port of Starlark's type tagger and type checker (`net.starlark.java.syntax.TypeTagger`,
//! `TypeTable`, `TypeChecker`), compared through `TypeCheckDump.check`: the types the tagger records
//! and the errors the tagger and the checker report.
//!
//! The lexer, parser and tree are the parser port's (`../parser-rs`), the resolver the resolver
//! port's (`../resolver-rs`), the node printer and the spelling suggestions those of
//! `../nodeprinter-rs` and `../spelling-rs`, and the types those of `../types-rs`, all included by
//! path.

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
#[path = "../../types-rs/src/port/types.rs"]
mod types;

mod checker;
mod table;
mod tagger;
mod tmodule;
mod walk;

use std::collections::HashMap;
use std::fmt::Write;
use table::{Info, TypeTable};
use types::*;
use walk::*;

fn show(t: &Option<Ty>) -> String {
    match t {
        None => "-".to_string(),
        Some(t) => format!("{} {} ~ {}", t.class_name(), t.repr(), t.deep()),
    }
}

/// Port of `check` (`TypeCheckDump.java`).
#[allow(clippy::too_many_arguments)]
pub fn check(
    source: String,
    type_syntax: bool,
    tolerate: bool,
    resolve_type_syntax: bool,
    load_binds_globally: bool,
    allow_toplevel_rebinding: bool,
    require_load_first: bool,
    loader: i64,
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
        .spawn(move || run(&source, type_syntax, tolerate, options, loader != 0, mode))
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "type checking panicked".to_string())?
}

fn errors(out: &mut String, lx: &lexer::Lexer) {
    out.push_str("FAIL\n");
    for (_, line, column, message) in &lx.errors {
        let _ = writeln!(out, "E {line}:{column} {}", dump::quote(message));
    }
}

fn table_errors(out: &mut String, lx: &mut lexer::Lexer, errs: &[(usize, String)]) {
    for (off, message) in errs {
        let line = lx.line_at(*off as i64);
        let column = *off as i64 - lx.linestart[line] as i64 + 1;
        let units: lexer::Units = message.encode_utf16().collect();
        let _ = writeln!(out, "E {line}:{column} {}", dump::quote(&units));
    }
}

/// Records, for each function, whether each of its parameters is mandatory.
struct Shapes<'a> {
    function_of: &'a HashMap<(char, usize), usize>,
    mandatory: Vec<Vec<bool>>,
}

impl Shapes<'_> {
    fn record(&mut self, kind: char, off: usize, params: &[ast::Param]) {
        let Some(&f) = self.function_of.get(&(kind, off)) else {
            return;
        };
        use ast::Param;
        let mut flags: Vec<bool> = params
            .iter()
            .filter_map(|p| match p {
                Param::Mand { .. } => Some(true),
                Param::Opt { .. } => Some(false),
                _ => None,
            })
            .collect();
        if params
            .iter()
            .any(|p| matches!(p, Param::Star { id: Some(_), .. }))
        {
            flags.push(false);
        }
        if params.iter().any(|p| matches!(p, Param::StarStar { .. })) {
            flags.push(false);
        }
        self.mandatory[f] = flags;
    }
}

impl Visit for Shapes<'_> {
    fn stmt(&mut self, s: &ast::Stmt) {
        if let ast::Stmt::Def { off, params, .. } = s {
            self.record('d', *off, params);
        }
        walk_stmt(self, s);
    }
    fn expr(&mut self, e: &ast::Expr) {
        if let ast::Expr::Lambda { off, params, .. } = e {
            self.record('l', *off, params);
        }
        walk_expr(self, e);
    }
}

/// What the dump lists: the bindings (with a name), the functions and the casts, in tree order.
struct Collector<'a> {
    info: &'a Info,
    bindings: Vec<(usize, String)>,
    functions: Vec<usize>,
    casts: Vec<usize>,
}

impl Visit for Collector<'_> {
    const SKIP_NON_SYMBOLS: bool = true;

    fn ident(&mut self, id: &ast::Ident) {
        if let Some(b) = self.info.ident_binding[id.uid]
            && !self.bindings.iter().any(|(x, _)| *x == b)
        {
            self.bindings.push((b, tagger::text(&id.name)));
        }
    }
    fn stmt(&mut self, s: &ast::Stmt) {
        if let ast::Stmt::Def { off, .. } = s
            && let Some(&f) = self.info.function_of.get(&('d', *off))
        {
            self.functions.push(f);
        }
        walk_stmt(self, s);
    }
    fn expr(&mut self, e: &ast::Expr) {
        match e {
            ast::Expr::Lambda { off, .. } => {
                if let Some(&f) = self.info.function_of.get(&('l', *off)) {
                    self.functions.push(f);
                }
            }
            ast::Expr::Cast { off, .. } => self.casts.push(*off),
            _ => {}
        }
        walk_expr(self, e);
    }
}

fn dump_table(
    out: &mut String,
    info: &Info,
    table: &TypeTable,
    lx: &mut lexer::Lexer,
    casts: &HashMap<usize, Ty>,
    collector: &Collector,
) {
    let _ = writeln!(out, "O {}", table.ok());
    table_errors(out, lx, &table.errors());
    for (bi, name) in &collector.bindings {
        let b = &info.bindings[*bi];
        if matches!(
            b.scope,
            resolver::Scope::Universal | resolver::Scope::Predeclared
        ) {
            continue;
        }
        let units: lexer::Units = name.encode_utf16().collect();
        let _ = write!(
            out,
            "B {}.{}.{} {} ",
            b.scope.name(),
            b.index,
            b.id,
            dump::quote(&units)
        );
        match table.binding_type(info, b) {
            Ok(t) => out.push_str(&show(&t)),
            Err(e) => {
                let _ = write!(out, "EXC {}: {}", e.class, e.message);
            }
        }
        if b.scope == resolver::Scope::Global
            && let Ok(t) = table.global_declared_type(info, b)
        {
            let _ = write!(out, " decl={}", show(&t));
        }
        if let Some(c) = table.type_constructor(b) {
            out.push_str(" TC");
            for n in 0..3usize {
                let args: Vec<Term> = (0..n)
                    .map(|i| Term::Ty(if i == 0 { int() } else { str_() }))
                    .collect();
                let result = match c.create(&args) {
                    Ok(t) => show(&Some(t)),
                    Err(Failure(m)) => {
                        let units: lexer::Units = m.encode_utf16().collect();
                        format!("FAIL {}", dump::quote(&units))
                    }
                };
                let _ = write!(out, " [{n}]={result}");
            }
        }
        out.push('\n');
    }
    for &f in &collector.functions {
        let _ = writeln!(
            out,
            "F {} {} {} ret={}",
            info.function_id(f),
            table.uses_type_syntax(info, f),
            show(&table.annotated_function_type(info, f)),
            show(&Some(table.return_type(info, f)))
        );
    }
    for off in &collector.casts {
        let _ = writeln!(out, "CAST {off} {}", show(&casts.get(off).cloned()));
    }
}

fn run(
    source: &str,
    type_syntax: bool,
    tolerate: bool,
    options: resolver::FileOptions,
    with_loader: bool,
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
    if mode != 2 {
        statements = p.parse_file_input();
        expr = None;
    } else {
        let e = p.parse_value_or_type_expr(false);
        if !p.lx.errors.is_empty() {
            errors(&mut out, &p.lx);
            return finish(out, &p.lx);
        }
        statements = Vec::new();
        expr = Some(e);
    }
    let uid_count = p.next_uid;
    let mut r = resolver::Resolver::new(&mut p.lx, options.clone(), uid_count);
    r.module = tmodule::resolve;
    r.candidates = tmodule::CANDIDATES;
    match &expr {
        None => r.resolve_file(&statements),
        Some(e) => r.resolve_expr(e),
    }
    if let Some(f) = r.failure.take() {
        return Ok(format!("{out}EXC {f}\n"));
    }
    let functions = std::mem::take(&mut r.functions);
    let bindings = std::mem::take(&mut r.bindings);
    let ident_binding = std::mem::take(&mut r.ident_binding);
    let function_of = std::mem::take(&mut r.function_of);
    drop(r);
    if !p.lx.errors.is_empty() {
        errors(&mut out, &p.lx);
        return finish(out, &p.lx);
    }
    let mut shapes = Shapes {
        function_of: &function_of,
        mandatory: vec![Vec::new(); functions.len()],
    };
    match &expr {
        None => walk_block(&mut shapes, &statements),
        Some(e) => shapes.expr(e),
    }
    let mandatory = shapes.mandatory;
    let info = Info {
        bindings,
        ident_binding,
        functions,
        function_of,
        mandatory,
    };
    let exception = |out: &mut String, e: Exc| {
        let _ = writeln!(out, "EXC {}: {}", e.class, e.message);
    };

    if mode != 2 && !options.resolve_type_syntax {
        exception(
            &mut out,
            tagger::exc(
                "IllegalArgumentException",
                "type tagging requires that resolveTypeSyntax is set".into(),
            ),
        );
        return finish(out, &p.lx);
    }
    if mode != 2 && tolerate {
        exception(
            &mut out,
            tagger::exc(
                "IllegalArgumentException",
                "type tagging requires that tolerateInvalidTypeExpressions is not set".into(),
            ),
        );
        return finish(out, &p.lx);
    }

    let mut tagger = tagger::Tagger::new(&info, &mut p.lx, with_loader);
    let tagged = match &expr {
        None => tagger.visit_file(&statements),
        Some(e) => tagger.visit_toplevel_expr(e),
    };
    let tagger::Tagger {
        mut table, casts, ..
    } = tagger;
    if let Err(e) = tagged {
        exception(&mut out, e);
        return finish(out, &p.lx);
    }
    let mut collector = Collector {
        info: &info,
        bindings: Vec::new(),
        functions: Vec::new(),
        casts: Vec::new(),
    };
    match &expr {
        None => walk_block(&mut collector, &statements),
        Some(e) => collector.expr(e),
    }
    if mode == 2 && !table.ok() {
        errors_from_table(&mut out, &mut p.lx, &table.errors());
        return finish(out, &p.lx);
    }
    out.push_str("TAG\n");
    dump_table(&mut out, &info, &table, &mut p.lx, &casts, &collector);
    if mode == 0 {
        return finish(out, &p.lx);
    }
    if mode == 1 {
        if !options.resolve_type_syntax || tolerate {
            // `checkFileOptions` of the checker; the tagger's own check ran first.
            return finish(out, &p.lx);
        }
        let mut ck = checker::Checker::new(&info, &mut p.lx, &mut table, &casts);
        if let Err(e) = ck.check_file(&statements) {
            exception(&mut out, e);
            return finish(out, &p.lx);
        }
        out.push_str("CHECK\n");
        dump_table(&mut out, &info, &table, &mut p.lx, &casts, &collector);
        return finish(out, &p.lx);
    }
    let Some(e) = &expr else {
        return finish(out, &p.lx);
    };
    let mut ck = checker::Checker::new(&info, &mut p.lx, &mut table, &casts);
    let inferred = ck.infer(e);
    match inferred {
        Err(x) => exception(&mut out, x),
        Ok(t) => {
            if !table.ok() {
                errors_from_table(&mut out, &mut p.lx, &table.errors());
            } else {
                let _ = writeln!(out, "TYPE {}", show(&Some(t)));
                dump_table(&mut out, &info, &table, &mut p.lx, &casts, &collector);
            }
        }
    }
    finish(out, &p.lx)
}

fn errors_from_table(out: &mut String, lx: &mut lexer::Lexer, errs: &[(usize, String)]) {
    out.push_str("FAIL\n");
    table_errors(out, lx, errs);
}

/// The exception the lexer recorded, when the Java code would have thrown it: the dump ends there.
fn finish(mut out: String, lx: &lexer::Lexer) -> Result<String, String> {
    if let Some(f) = &lx.failure {
        let _ = writeln!(out, "EXC {f}");
    }
    Ok(out)
}
