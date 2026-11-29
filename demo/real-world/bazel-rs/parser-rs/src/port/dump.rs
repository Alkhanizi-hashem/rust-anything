//! The text `ParserDump` writes for a syntax tree: `(Kind start end child...)`.

use super::ast::*;
use super::lexer::{Lexer, Units};
use std::fmt::Write;

/// A string as the dump writes it: printable ASCII as it is, `\\` for a backslash, `\uXXXX` for every
/// other UTF-16 unit and for the quote.
pub fn quote(units: &[u16]) -> String {
    let mut out = String::from("\"");
    for &c in units {
        if c == 0x5c {
            out.push_str("\\\\");
        } else if (0x20..=0x7e).contains(&c) && c != 0x22 {
            out.push(c as u8 as char);
        } else {
            let _ = write!(out, "\\u{c:04x}");
        }
    }
    out.push('"');
    out
}

pub struct Dumper<'a> {
    pub lx: &'a mut Lexer,
    pub out: String,
    /// The text of the binding of each identifier, by `Ident::uid`, when the dump has bindings.
    pub bindings: Option<Vec<Option<String>>>,
}

impl Dumper<'_> {
    fn head(&mut self, kind: &str, start: usize, end: usize) {
        let _ = write!(self.out, "({kind} {start} {end}");
    }

    fn loc(&mut self, offset: usize) -> String {
        let line = self.lx.line_at(offset as i64);
        format!(
            "{line}:{}",
            offset as i64 - self.lx.linestart[line] as i64 + 1
        )
    }

    fn opt_expr(&mut self, e: &Option<Expr>) {
        self.out.push(' ');
        match e {
            None => self.out.push_str("nil"),
            Some(e) => self.expr(e),
        }
    }

    fn opt_box(&mut self, e: &Option<Box<Expr>>) {
        self.out.push(' ');
        match e {
            None => self.out.push_str("nil"),
            Some(e) => self.expr(e),
        }
    }

    fn ident(&mut self, i: &Ident) {
        self.head("Identifier", i.start(), i.end());
        let _ = write!(self.out, " {}", quote(&i.name));
        if let Some(table) = &self.bindings {
            match table.get(i.uid).and_then(|b| b.as_ref()) {
                None => self.out.push_str(" -"),
                Some(b) => {
                    self.out.push(' ');
                    self.out.push_str(b);
                }
            }
        }
        self.out.push(')');
    }

    fn idents(&mut self, label: &str, list: &[Ident]) {
        let _ = write!(self.out, " ({label}");
        for i in list {
            self.out.push(' ');
            self.ident(i);
        }
        self.out.push(')');
    }

    fn docs(&mut self, d: &Option<Docs>) {
        self.out.push(' ');
        let Some(d) = d else {
            self.out.push_str("nil");
            return;
        };
        let first = self.lx.line_at(d.lines[0].0 as i64);
        let (last_off, last_text) = d.lines.last().expect("non-empty");
        let last = self.lx.line_at((last_off + last_text.len()) as i64);
        let mut text = Units::new();
        for (i, (_, t)) in d.lines.iter().enumerate() {
            if i > 0 {
                text.push(0x0a);
            }
            let prefix: Units = "#: ".encode_utf16().collect();
            text.extend(if t.starts_with(&prefix) {
                &t[3..]
            } else {
                &t[2..]
            });
        }
        let _ = write!(self.out, "(Docs {first} {last} {})", quote(&text));
    }

    fn block(&mut self, label: &str, list: &[Stmt]) {
        let _ = write!(self.out, " ({label}");
        for s in list {
            self.out.push(' ');
            self.stmt(s);
        }
        self.out.push(')');
    }

    fn params(&mut self, list: &[Param]) {
        self.out.push_str(" (Params");
        for p in list {
            self.out.push(' ');
            self.param(p);
        }
        self.out.push(')');
    }

    fn param(&mut self, p: &Param) {
        match p {
            Param::Mand { id, ty } => {
                self.head("PMand", p.start(), p.end().expect("end"));
                self.out.push(' ');
                self.ident(id);
                self.opt_expr(ty);
            }
            Param::Opt { id, ty, default } => {
                self.head("POpt", p.start(), p.end().expect("end"));
                self.out.push(' ');
                self.ident(id);
                self.opt_expr(ty);
                self.out.push(' ');
                self.expr(default);
            }
            Param::Star { id, ty, .. } => match id {
                None => {
                    let _ = write!(self.out, "(PStar {} bare", p.start());
                }
                Some(id) => {
                    self.head("PStar", p.start(), p.end().expect("end"));
                    self.out.push(' ');
                    self.ident(id);
                    self.opt_expr(ty);
                }
            },
            Param::StarStar { id, ty, .. } => {
                self.head("PStarStar", p.start(), p.end().expect("end"));
                self.out.push(' ');
                self.ident(id);
                self.opt_expr(ty);
            }
        }
        self.out.push(')');
    }

    fn entry(&mut self, e: &Entry) {
        self.head("Entry", e.start(), e.end());
        let loc = self.loc(e.colon);
        let _ = write!(self.out, " {loc} ");
        self.expr(&e.key);
        self.out.push(' ');
        self.expr(&e.value);
        self.out.push(')');
    }

    fn arg(&mut self, a: &Arg) {
        match a {
            Arg::Pos(v) => {
                self.head("Pos", a.start(), a.end());
                self.out.push(' ');
                self.expr(v);
            }
            Arg::Kw(id, v) => {
                self.head("Kw", a.start(), a.end());
                self.out.push(' ');
                self.ident(id);
                self.out.push(' ');
                self.expr(v);
            }
            Arg::Star(_, v) => {
                self.head("Star", a.start(), a.end());
                self.out.push(' ');
                self.expr(v);
            }
            Arg::StarStar(_, v) => {
                self.head("StarStar", a.start(), a.end());
                self.out.push(' ');
                self.expr(v);
            }
        }
        self.out.push(')');
    }

    pub fn expr(&mut self, e: &Expr) {
        let (s, en) = (e.start(), e.end());
        match e {
            Expr::Ident(i) => self.ident(i),
            Expr::Int { value, .. } => {
                self.head("Int", s, en);
                match value {
                    Num::Int(i) => {
                        let _ = write!(self.out, " i{i})");
                    }
                    Num::Long(l) => {
                        let _ = write!(self.out, " l{l})");
                    }
                    Num::Big(b) => {
                        let _ = write!(self.out, " b{b})");
                    }
                }
            }
            Expr::Float { value, .. } => {
                self.head("Float", s, en);
                let _ = write!(self.out, " d{:016x})", value.to_bits());
            }
            Expr::Str(lit) => {
                self.head("String", s, en);
                let _ = write!(self.out, " {})", quote(&lit.value));
            }
            Expr::Ellipsis(_) => {
                self.head("Ellipsis", s, en);
                self.out.push(')');
            }
            Expr::List { tuple, elems, .. } => {
                self.head(if *tuple { "Tuple" } else { "List" }, s, en);
                for x in elems {
                    self.out.push(' ');
                    self.expr(x);
                }
                self.out.push(')');
            }
            Expr::Dict { entries, .. } => {
                self.head("Dict", s, en);
                for x in entries {
                    self.out.push(' ');
                    self.entry(x);
                }
                self.out.push(')');
            }
            Expr::Comp {
                is_dict,
                body,
                clauses,
                ..
            } => {
                self.head(if *is_dict { "DictComp" } else { "Comp" }, s, en);
                self.out.push(' ');
                match &**body {
                    CompBody::Expr(x) => self.expr(x),
                    CompBody::Entry(x) => self.entry(x),
                }
                for c in clauses {
                    self.out.push(' ');
                    match c {
                        Clause::For { vars, seq, .. } => {
                            self.head("CFor", c.start(), c.end());
                            self.out.push(' ');
                            self.expr(vars);
                            self.out.push(' ');
                            self.expr(seq);
                        }
                        Clause::If { cond, .. } => {
                            self.head("CIf", c.start(), c.end());
                            self.out.push(' ');
                            self.expr(cond);
                        }
                    }
                    self.out.push(')');
                }
                self.out.push(')');
            }
            Expr::Unary { op, x, .. } => {
                self.head("Unary", s, en);
                let _ = write!(self.out, " {op} ");
                self.expr(x);
                self.out.push(')');
            }
            Expr::Binary { x, op, op_off, y } => {
                self.head("Binary", s, en);
                let loc = self.loc(*op_off);
                let _ = write!(self.out, " {op} {loc} ");
                self.expr(x);
                self.out.push(' ');
                self.expr(y);
                self.out.push(')');
            }
            Expr::Cond { then, cond, other } => {
                self.head("Cond", s, en);
                for x in [then, cond, other] {
                    self.out.push(' ');
                    self.expr(x);
                }
                self.out.push(')');
            }
            Expr::Call {
                function,
                lparen,
                args,
                ..
            } => {
                self.head("Call", s, en);
                let loc = self.loc(*lparen);
                let _ = write!(self.out, " {loc} ");
                self.expr(function);
                for a in args {
                    self.out.push(' ');
                    self.arg(a);
                }
                self.out.push(')');
            }
            Expr::Dot { object, dot, field } => {
                self.head("Dot", s, en);
                let loc = self.loc(*dot);
                let _ = write!(self.out, " {loc} ");
                self.expr(object);
                self.out.push(' ');
                self.ident(field);
                self.out.push(')');
            }
            Expr::Index {
                object,
                lbracket,
                key,
                ..
            } => {
                self.head("Index", s, en);
                let loc = self.loc(*lbracket);
                let _ = write!(self.out, " {loc} ");
                self.expr(object);
                self.out.push(' ');
                self.expr(key);
                self.out.push(')');
            }
            Expr::Slice {
                object,
                lbracket,
                start,
                stop,
                step,
                ..
            } => {
                self.head("Slice", s, en);
                let loc = self.loc(*lbracket);
                let _ = write!(self.out, " {loc} ");
                self.expr(object);
                self.opt_box(start);
                self.opt_box(stop);
                self.opt_box(step);
                self.out.push(')');
            }
            Expr::Lambda { params, body, .. } => {
                self.head("Lambda", s, en);
                self.params(params);
                self.out.push(' ');
                self.expr(body);
                self.out.push(')');
            }
            Expr::Cast { ty, value, .. } => {
                self.head("Cast", s, en);
                self.out.push(' ');
                self.expr(ty);
                self.out.push(' ');
                self.expr(value);
                self.out.push(')');
            }
            Expr::IsInstance { value, ty, .. } => {
                self.head("IsInstance", s, en);
                self.out.push(' ');
                self.expr(value);
                self.out.push(' ');
                self.expr(ty);
                self.out.push(')');
            }
            Expr::TypeApp {
                constructor, args, ..
            } => {
                self.head("TypeApp", s, en);
                self.out.push(' ');
                self.ident(constructor);
                for x in args {
                    self.out.push(' ');
                    self.expr(x);
                }
                self.out.push(')');
            }
        }
    }

    pub fn stmt(&mut self, st: &Stmt) {
        let (s, en) = (st.start(), st.end());
        match st {
            Stmt::Assign {
                lhs,
                ty,
                op,
                op_off,
                rhs,
                docs,
            } => {
                self.head("Assign", s, en);
                let loc = self.loc(*op_off);
                let _ = write!(self.out, " {} {loc} ", op.unwrap_or("nil"));
                self.expr(lhs);
                self.opt_expr(ty);
                self.out.push(' ');
                self.expr(rhs);
                self.docs(docs);
                self.out.push(')');
            }
            Stmt::Expr(e) => {
                self.head("ExprStmt", s, en);
                self.out.push(' ');
                self.expr(e);
                self.out.push(')');
            }
            Stmt::Flow { kind, .. } => {
                self.head("Flow", s, en);
                let _ = write!(self.out, " {kind})");
            }
            Stmt::For {
                vars,
                collection,
                body,
                ..
            } => {
                self.head("ForStmt", s, en);
                self.out.push(' ');
                self.expr(vars);
                self.out.push(' ');
                self.expr(collection);
                self.block("Block", body);
                self.out.push(')');
            }
            Stmt::If {
                elif,
                cond,
                then,
                other,
                ..
            } => {
                self.head(if *elif { "Elif" } else { "IfStmt" }, s, en);
                self.out.push(' ');
                self.expr(cond);
                self.block("Block", then);
                match other {
                    None => self.out.push_str(" nil"),
                    Some(b) => self.block("Block", b),
                }
                self.out.push(')');
            }
            Stmt::Def {
                id,
                type_params,
                params,
                ret,
                body,
                ..
            } => {
                self.head("Def", s, en);
                self.out.push(' ');
                self.ident(id);
                self.idents("TypeParams", type_params);
                self.params(params);
                self.opt_expr(ret);
                self.block("Block", body);
                self.out.push(')');
            }
            Stmt::Load {
                module, bindings, ..
            } => {
                self.head("Load", s, en);
                self.head_string(module);
                self.out.push_str(" (Bindings");
                for (l, o) in bindings {
                    self.out.push_str(" (B ");
                    self.ident(l);
                    self.out.push(' ');
                    self.ident(o);
                    self.out.push(')');
                }
                self.out.push_str("))");
            }
            Stmt::Return { result, .. } => {
                self.head("Return", s, en);
                self.opt_expr(result);
                self.out.push(')');
            }
            Stmt::TypeAlias {
                id,
                params,
                definition,
                ..
            } => {
                self.head("TypeAlias", s, en);
                self.out.push(' ');
                self.ident(id);
                self.idents("TypeParams", params);
                self.out.push(' ');
                self.expr(definition);
                self.out.push(')');
            }
            Stmt::Var { id, ty, docs } => {
                self.head("Var", s, en);
                self.out.push(' ');
                self.ident(id);
                self.out.push(' ');
                self.expr(ty);
                self.docs(docs);
                self.out.push(')');
            }
        }
    }

    fn head_string(&mut self, lit: &StrLit) {
        self.out.push(' ');
        self.head("String", lit.start, lit.end);
        let _ = write!(self.out, " {})", quote(&lit.value));
    }
}
