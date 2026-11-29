//! The Rust port of `src/main/java/net/starlark/java/syntax/ParserWire.java`: the parse result of a
//! file written as text with every field a node constructor takes, which Bazel's `RustParserTree`
//! reads back into nodes.
//!
//! The lexer, parser and tree are the parser port's (`../parser-rs`), included by path.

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

use ast::*;
use std::fmt::Write;

/// Port of `tree` (`ParserWire.java`).
pub fn tree(
    source: String,
    ascii_only: bool,
    type_syntax: bool,
    tolerate: bool,
) -> Result<String, String> {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || run(&source, ascii_only, type_syntax, tolerate))
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "parser panicked".to_string())?
}

/// Port of `exprTree` (`ParserWire.java`): mode 1 parses an expression, any other mode a type expression.
pub fn expr_tree(
    source: String,
    ascii_only: bool,
    type_syntax: bool,
    tolerate: bool,
    mode: i64,
) -> Result<String, String> {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || run_expr(&source, ascii_only, type_syntax, tolerate, mode))
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "parser panicked".to_string())?
}

fn run_expr(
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
    let e = p.parse_value_or_type_expr(mode != 1);
    let mut out = String::new();
    if p.lx.errors.is_empty() {
        let mut w = Writer {
            lx: &mut p.lx,
            out: String::from("X "),
        };
        w.expr(&e);
        w.out.push('\n');
        out = w.out;
    } else {
        out.push_str("FAIL\n");
        for (_, line, column, message) in &p.lx.errors {
            let _ = writeln!(out, "E {line}:{column} {}", dump::quote(message));
        }
    }
    match p.lx.failure {
        Some(failure) => Err(failure),
        None => Ok(out),
    }
}

fn run(
    source: &str,
    ascii_only: bool,
    type_syntax: bool,
    tolerate: bool,
) -> Result<String, String> {
    let lx = lexer::Lexer::new(source, ascii_only, type_syntax);
    let mut p = parser::Parser::new(
        lx,
        parser::Options {
            allow_type_syntax: type_syntax,
            tolerate_invalid_type_exprs: tolerate,
        },
    );
    let statements = p.parse_file_input();
    let mut w = Writer {
        lx: &mut p.lx,
        out: String::new(),
    };
    for s in &statements {
        w.out.push_str("S ");
        w.stmt(s);
        w.out.push('\n');
    }
    let mut out = w.out;
    for c in &p.lx.comments {
        let _ = writeln!(out, "C {} {}", c.start, dump::quote(&c.text));
    }
    for (_, line, column, message) in &p.lx.errors {
        let _ = writeln!(out, "E {line}:{column} {}", dump::quote(message));
    }
    match p.lx.failure {
        Some(failure) => Err(failure),
        None => Ok(out),
    }
}

struct Writer<'a> {
    lx: &'a mut lexer::Lexer,
    out: String,
}

impl Writer<'_> {
    fn s(&mut self, text: &str) {
        self.out.push_str(text);
    }

    fn ident(&mut self, id: &Ident) {
        let _ = write!(self.out, "(I {} {})", dump::quote(&id.name), id.off);
    }

    fn opt_expr(&mut self, e: Option<&Expr>) {
        self.s(" ");
        match e {
            None => self.s("nil"),
            Some(e) => self.expr(e),
        }
    }

    fn exprs(&mut self, list: &[Expr]) {
        self.s(" (_");
        for e in list {
            self.s(" ");
            self.expr(e);
        }
        self.s(")");
    }

    fn stmts(&mut self, list: &[Stmt]) {
        self.s(" (_");
        for st in list {
            self.s(" ");
            self.stmt(st);
        }
        self.s(")");
    }

    fn idents(&mut self, list: &[Ident]) {
        self.s(" (_");
        for id in list {
            self.s(" ");
            self.ident(id);
        }
        self.s(")");
    }

    fn docs(&mut self, d: &Option<Docs>) {
        self.s(" ");
        match d {
            None => self.s("nil"),
            Some(d) => {
                self.s("(DOC");
                for (off, _) in &d.lines {
                    let _ = write!(self.out, " {off}");
                }
                self.s(")");
            }
        }
    }

    fn entry(&mut self, e: &Entry) {
        let _ = write!(self.out, "(K {} ", e.colon);
        self.expr(&e.key);
        self.s(" ");
        self.expr(&e.value);
        self.s(")");
    }

    fn params(&mut self, list: &[Param]) {
        self.s(" (_");
        for p in list {
            self.s(" ");
            match p {
                Param::Mand { id, ty } => {
                    self.s("(PM ");
                    self.ident(id);
                    self.opt_expr(ty.as_ref());
                }
                Param::Opt { id, ty, default } => {
                    self.s("(PO ");
                    self.ident(id);
                    self.opt_expr(ty.as_ref());
                    self.s(" ");
                    self.expr(default);
                }
                Param::Star { off, id, ty } => {
                    let _ = write!(self.out, "(PS {off} ");
                    match id {
                        None => self.s("nil"),
                        Some(id) => self.ident(id),
                    }
                    self.opt_expr(ty.as_ref());
                }
                Param::StarStar { off, id, ty } => {
                    let _ = write!(self.out, "(PSS {off} ");
                    self.ident(id);
                    self.opt_expr(ty.as_ref());
                }
            }
            self.s(")");
        }
        self.s(")");
    }

    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Ident(id) => self.ident(id),
            Expr::Int { start, end, value } => {
                let v = match value {
                    Num::Int(i) => format!("i{i}"),
                    Num::Long(l) => format!("l{l}"),
                    Num::Big(b) => format!("b{b}"),
                };
                let _ = write!(self.out, "(N {start} {end} {v})");
            }
            Expr::Float { start, end, value } => {
                let _ = write!(self.out, "(F {start} {end} {:x})", value.to_bits());
            }
            Expr::Str(lit) => {
                let _ = write!(
                    self.out,
                    "(S {} {} {})",
                    lit.start,
                    dump::quote(&lit.value),
                    lit.end
                );
            }
            Expr::Ellipsis(off) => {
                let _ = write!(self.out, "(E {off})");
            }
            Expr::List {
                tuple,
                lbracket,
                elems,
                rbracket,
            } => {
                let _ = write!(self.out, "(L {} {lbracket} {rbracket}", u8::from(*tuple));
                self.exprs(elems);
                self.s(")");
            }
            Expr::Dict {
                lbrace,
                entries,
                rbrace,
            } => {
                let _ = write!(self.out, "(D {lbrace} {rbrace} (_");
                for en in entries {
                    self.s(" ");
                    self.entry(en);
                }
                self.s("))");
            }
            Expr::Comp {
                is_dict,
                lbracket,
                body,
                clauses,
                rbracket,
            } => {
                let _ = write!(self.out, "(C {} {lbracket} {rbracket} ", u8::from(*is_dict));
                match &**body {
                    CompBody::Expr(x) => self.expr(x),
                    CompBody::Entry(en) => self.entry(en),
                }
                self.s(" (_");
                for c in clauses {
                    self.s(" ");
                    match c {
                        Clause::For { off, vars, seq } => {
                            let _ = write!(self.out, "(CF {off} ");
                            self.expr(vars);
                            self.s(" ");
                            self.expr(seq);
                        }
                        Clause::If { off, cond } => {
                            let _ = write!(self.out, "(CI {off} ");
                            self.expr(cond);
                        }
                    }
                    self.s(")");
                }
                self.s("))");
            }
            Expr::Unary { op, off, x } => {
                let _ = write!(self.out, "(U {op} {off} ");
                self.expr(x);
                self.s(")");
            }
            Expr::Binary { x, op, op_off, y } => {
                self.s("(B ");
                self.expr(x);
                let _ = write!(self.out, " {op} {op_off} ");
                self.expr(y);
                self.s(")");
            }
            Expr::Cond { then, cond, other } => {
                self.s("(T ");
                self.expr(then);
                self.s(" ");
                self.expr(cond);
                self.s(" ");
                self.expr(other);
                self.s(")");
            }
            Expr::Call {
                function,
                lparen,
                args,
                rparen,
            } => {
                self.s("(CALL ");
                self.expr(function);
                let line = self.lx.line_at(*lparen as i64);
                let column = *lparen as i64 - self.lx.linestart[line] as i64 + 1;
                let _ = write!(self.out, " {line}:{column} {rparen} (_");
                for a in args {
                    self.s(" ");
                    match a {
                        Arg::Pos(v) => {
                            self.s("(AP ");
                            self.expr(v);
                        }
                        Arg::Kw(id, v) => {
                            self.s("(AK ");
                            self.ident(id);
                            self.s(" ");
                            self.expr(v);
                        }
                        Arg::Star(off, v) => {
                            let _ = write!(self.out, "(AS {off} ");
                            self.expr(v);
                        }
                        Arg::StarStar(off, v) => {
                            let _ = write!(self.out, "(AA {off} ");
                            self.expr(v);
                        }
                    }
                    self.s(")");
                }
                self.s("))");
            }
            Expr::Dot { object, dot, field } => {
                self.s("(DOT ");
                self.expr(object);
                let _ = write!(self.out, " {dot} ");
                self.ident(field);
                self.s(")");
            }
            Expr::Index {
                object,
                lbracket,
                key,
                rbracket,
            } => {
                self.s("(IDX ");
                self.expr(object);
                let _ = write!(self.out, " {lbracket} ");
                self.expr(key);
                let _ = write!(self.out, " {rbracket})");
            }
            Expr::Slice {
                object,
                lbracket,
                start,
                stop,
                step,
                rbracket,
            } => {
                self.s("(SL ");
                self.expr(object);
                let _ = write!(self.out, " {lbracket}");
                self.opt_expr(start.as_deref());
                self.opt_expr(stop.as_deref());
                self.opt_expr(step.as_deref());
                let _ = write!(self.out, " {rbracket})");
            }
            Expr::Lambda { off, params, body } => {
                let _ = write!(self.out, "(LAM {off}");
                self.params(params);
                self.s(" ");
                self.expr(body);
                self.s(")");
            }
            Expr::Cast {
                off,
                ty,
                value,
                rparen,
            } => {
                let _ = write!(self.out, "(CAST {off} ");
                self.expr(ty);
                self.s(" ");
                self.expr(value);
                let _ = write!(self.out, " {rparen})");
            }
            Expr::IsInstance {
                off,
                value,
                ty,
                rparen,
            } => {
                let _ = write!(self.out, "(ISI {off} ");
                self.expr(value);
                self.s(" ");
                self.expr(ty);
                let _ = write!(self.out, " {rparen})");
            }
            Expr::TypeApp {
                constructor,
                args,
                rbracket,
            } => {
                self.s("(TA ");
                self.ident(constructor);
                self.exprs(args);
                let _ = write!(self.out, " {rbracket})");
            }
        }
    }

    fn stmt(&mut self, st: &Stmt) {
        match st {
            Stmt::Assign {
                lhs,
                ty,
                op,
                op_off,
                rhs,
                docs,
            } => {
                self.s("(ASG ");
                self.expr(lhs);
                self.opt_expr(ty.as_ref());
                let _ = write!(self.out, " {} {op_off} ", op.unwrap_or("nil"));
                self.expr(rhs);
                self.docs(docs);
                self.s(")");
            }
            Stmt::Expr(e) => {
                self.s("(EXPR ");
                self.expr(e);
                self.s(")");
            }
            Stmt::Flow { kind, off } => {
                let _ = write!(self.out, "(FLOW {kind} {off})");
            }
            Stmt::For {
                off,
                vars,
                collection,
                body,
            } => {
                let _ = write!(self.out, "(FOR {off} ");
                self.expr(vars);
                self.s(" ");
                self.expr(collection);
                self.stmts(body);
                self.s(")");
            }
            Stmt::If {
                elif,
                off,
                cond,
                then,
                other,
            } => {
                let _ = write!(self.out, "(IF {} {off} ", u8::from(*elif));
                self.expr(cond);
                self.stmts(then);
                match other {
                    None => self.s(" nil"),
                    Some(o) => self.stmts(o),
                }
                self.s(")");
            }
            Stmt::Def {
                off,
                id,
                type_params,
                params,
                ret,
                body,
            } => {
                let _ = write!(self.out, "(DEF {off} ");
                self.ident(id);
                self.idents(type_params);
                self.params(params);
                self.opt_expr(ret.as_ref());
                self.stmts(body);
                self.s(")");
            }
            Stmt::Load {
                off,
                module,
                bindings,
                rparen,
            } => {
                let _ = write!(
                    self.out,
                    "(LOAD {off} (S {} {} {}) (_",
                    module.start,
                    dump::quote(&module.value),
                    module.end
                );
                for (local, original) in bindings {
                    self.s(" (BND ");
                    self.ident(local);
                    self.s(" ");
                    if local.uid == original.uid {
                        self.s("=");
                    } else {
                        self.ident(original);
                    }
                    self.s(")");
                }
                let _ = write!(self.out, ") {rparen})");
            }
            Stmt::Return { off, result } => {
                let _ = write!(self.out, "(RET {off}");
                self.opt_expr(result.as_ref());
                self.s(")");
            }
            Stmt::TypeAlias {
                off,
                id,
                params,
                definition,
            } => {
                let _ = write!(self.out, "(TYPE {off} ");
                self.ident(id);
                self.idents(params);
                self.s(" ");
                self.expr(definition);
                self.s(")");
            }
            Stmt::Var { id, ty, docs } => {
                self.s("(VAR ");
                self.ident(id);
                self.s(" ");
                self.expr(ty);
                self.docs(docs);
                self.s(")");
            }
        }
    }
}
