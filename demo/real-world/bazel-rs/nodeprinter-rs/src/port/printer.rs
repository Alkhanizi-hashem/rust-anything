//! `NodePrinter` and the `toString` methods of the syntax nodes that override it.

use super::ast::*;
use super::labels::label;
use super::lexer::{Units, u};
use super::parser::java_double;

pub struct Printer {
    pub buf: Units,
    indent: usize,
}

fn push(buf: &mut Units, s: &str) {
    buf.extend(s.encode_utf16());
}

impl Printer {
    pub fn new() -> Printer {
        Printer {
            buf: Units::new(),
            indent: 0,
        }
    }

    fn s(&mut self, text: &str) {
        push(&mut self.buf, text);
    }

    fn print_suite(&mut self, statements: &[Stmt]) {
        self.indent += 1;
        for s in statements {
            self.print_stmt(s);
        }
        self.indent -= 1;
    }

    fn print_indent(&mut self) {
        for _ in 0..self.indent {
            self.s("  ");
        }
    }

    fn print_argument(&mut self, arg: &Arg) {
        match arg {
            Arg::Pos(_) => {}
            Arg::Kw(id, _) => {
                self.buf.extend(&id.name);
                self.s(" = ");
            }
            Arg::Star(..) => self.s("*"),
            Arg::StarStar(..) => self.s("**"),
        }
        let value = match arg {
            Arg::Pos(v) | Arg::Kw(_, v) | Arg::Star(_, v) | Arg::StarStar(_, v) => v,
        };
        self.print_expr(value, true);
    }

    fn print_parameter(&mut self, param: &Param) {
        match param {
            Param::Mand { id, .. } => self.buf.extend(&id.name),
            Param::Opt { id, default, .. } => {
                self.buf.extend(&id.name);
                self.s("=");
                self.print_expr(default, false);
            }
            Param::Star { id, .. } => {
                self.s("*");
                if let Some(id) = id {
                    self.buf.extend(&id.name);
                }
            }
            Param::StarStar { id, .. } => {
                self.s("**");
                self.buf.extend(&id.name);
            }
        }
    }

    fn print_dict_entry(&mut self, e: &Entry) {
        self.print_expr(&e.key, false);
        self.s(": ");
        self.print_expr(&e.value, false);
    }

    fn print_def_signature(
        &mut self,
        id: &Ident,
        type_params: &[Ident],
        params: &[Param],
        ret: &Option<Expr>,
    ) {
        self.s("def ");
        self.buf.extend(&id.name);
        if !type_params.is_empty() {
            self.s("[");
            for (i, p) in type_params.iter().enumerate() {
                if i > 0 {
                    self.s(", ");
                }
                self.buf.extend(&p.name);
            }
            self.s("]");
        }
        self.s("(");
        for (i, p) in params.iter().enumerate() {
            if i > 0 {
                self.s(", ");
            }
            self.print_parameter(p);
            let ty = match p {
                Param::Mand { ty, .. }
                | Param::Opt { ty, .. }
                | Param::Star { ty, .. }
                | Param::StarStar { ty, .. } => ty,
            };
            if let Some(ty) = ty {
                self.s(": ");
                self.print_expr(ty, true);
            }
        }
        self.s(")");
        if let Some(ret) = ret {
            self.s(" -> ");
            self.print_expr(ret, true);
        }
        self.s(":");
    }

    pub fn print_stmt(&mut self, st: &Stmt) {
        self.print_indent();
        match st {
            Stmt::Assign {
                lhs, ty, op, rhs, ..
            } => {
                self.print_expr(lhs, false);
                if let Some(ty) = ty {
                    self.s(" : ");
                    self.print_expr(ty, false);
                }
                self.s(" ");
                if let Some(op) = op {
                    self.s(label(op));
                }
                self.s("= ");
                self.print_expr(rhs, false);
                self.s("\n");
            }
            Stmt::Expr(e) => {
                self.print_expr(e, false);
                self.s("\n");
            }
            Stmt::Flow { kind, .. } => {
                self.s(label(kind));
                self.s("\n");
            }
            Stmt::For {
                vars,
                collection,
                body,
                ..
            } => {
                self.s("for ");
                self.print_expr(vars, false);
                self.s(" in ");
                self.print_expr(collection, false);
                self.s(":\n");
                self.print_suite(body);
            }
            Stmt::Def {
                id,
                type_params,
                params,
                ret,
                body,
                ..
            } => {
                self.print_def_signature(id, type_params, params, ret);
                self.s("\n");
                self.print_suite(body);
            }
            Stmt::If {
                elif,
                cond,
                then,
                other,
                ..
            } => {
                self.s(if *elif { "elif " } else { "if " });
                self.print_expr(cond, false);
                self.s(":\n");
                self.print_suite(then);
                if let Some(else_block) = other {
                    if let [Stmt::If { elif: true, .. }] = else_block.as_slice() {
                        self.print_stmt(&else_block[0]);
                    } else {
                        self.print_indent();
                        self.s("else:\n");
                        self.print_suite(else_block);
                    }
                }
            }
            Stmt::Load {
                module, bindings, ..
            } => {
                self.s("load(");
                self.print_string_literal(&module.value);
                for (local, original) in bindings {
                    self.s(", ");
                    if original.name == local.name {
                        self.s("\"");
                        self.buf.extend(&local.name);
                        self.s("\"");
                    } else {
                        self.buf.extend(&local.name);
                        self.s("=\"");
                        self.buf.extend(&original.name);
                        self.s("\"");
                    }
                }
                self.s(")\n");
            }
            Stmt::Return { result, .. } => {
                self.s("return");
                if let Some(r) = result {
                    self.s(" ");
                    self.print_expr(r, false);
                }
                self.s("\n");
            }
            Stmt::TypeAlias {
                id,
                params,
                definition,
                ..
            } => {
                self.s("type ");
                self.buf.extend(&id.name);
                if !params.is_empty() {
                    self.s("[");
                    for (i, p) in params.iter().enumerate() {
                        if i > 0 {
                            self.s(", ");
                        }
                        self.buf.extend(&p.name);
                    }
                    self.s("]");
                }
                self.s(" = ");
                self.print_expr(definition, true);
                self.s("\n");
            }
            Stmt::Var { id, ty, .. } => {
                self.buf.extend(&id.name);
                self.s(" : ");
                self.print_expr(ty, false);
                self.s("\n");
            }
        }
    }

    pub fn print_expr(&mut self, expr: &Expr, can_skip_parenthesis: bool) {
        match expr {
            Expr::Binary { x, op, y, .. } => {
                if !can_skip_parenthesis {
                    self.s("(");
                }
                self.print_expr(x, false);
                self.s(" ");
                self.s(label(op));
                self.s(" ");
                self.print_expr(y, false);
                if !can_skip_parenthesis {
                    self.s(")");
                }
            }
            Expr::Comp {
                is_dict,
                body,
                clauses,
                ..
            } => {
                self.s(if *is_dict { "{" } else { "[" });
                match &**body {
                    CompBody::Expr(e) => self.print_expr(e, false),
                    CompBody::Entry(e) => self.print_dict_entry(e),
                }
                for clause in clauses {
                    self.s(" ");
                    match clause {
                        Clause::For { vars, seq, .. } => {
                            self.s("for ");
                            self.print_expr(vars, false);
                            self.s(" in ");
                            self.print_expr(seq, false);
                        }
                        Clause::If { cond, .. } => {
                            self.s("if ");
                            self.print_expr(cond, false);
                        }
                    }
                }
                self.s(if *is_dict { "}" } else { "]" });
            }
            Expr::Cond { then, cond, other } => {
                self.print_expr(then, false);
                self.s(" if ");
                self.print_expr(cond, false);
                self.s(" else ");
                self.print_expr(other, false);
            }
            Expr::Dict { entries, .. } => {
                self.s("{");
                for (i, e) in entries.iter().enumerate() {
                    if i > 0 {
                        self.s(", ");
                    }
                    self.print_dict_entry(e);
                }
                self.s("}");
            }
            Expr::Dot { object, field, .. } => {
                self.print_expr(object, false);
                self.s(".");
                self.buf.extend(&field.name);
            }
            Expr::Call { function, args, .. } => {
                self.print_expr(function, false);
                self.s("(");
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        self.s(", ");
                    }
                    self.print_argument(a);
                }
                self.s(")");
            }
            Expr::Cast { ty, value, .. } => {
                self.s("cast(");
                self.print_expr(ty, true);
                self.s(", ");
                self.print_expr(value, true);
                self.s(")");
            }
            Expr::Ellipsis(_) => self.s("..."),
            Expr::Ident(id) => self.buf.extend(&id.name),
            Expr::Index { object, key, .. } => {
                self.print_expr(object, false);
                self.s("[");
                self.print_expr(key, false);
                self.s("]");
            }
            Expr::Int { value, .. } => match value {
                Num::Int(i) => self.s(&i.to_string()),
                Num::Long(l) => self.s(&l.to_string()),
                Num::Big(b) => self.s(b),
            },
            Expr::IsInstance { value, ty, .. } => {
                self.s("isinstance(");
                self.print_expr(value, true);
                self.s(", ");
                self.print_expr(ty, true);
                self.s(")");
            }
            Expr::Float { value, .. } => self.s(&java_double(*value)),
            Expr::Lambda { params, body, .. } => {
                self.s("lambda");
                let mut sep = " ";
                for p in params {
                    self.s(sep);
                    sep = ", ";
                    self.print_parameter(p);
                }
                self.s(": ");
                self.print_expr(body, false);
            }
            Expr::List { tuple, elems, .. } => {
                self.s(if *tuple { "(" } else { "[" });
                for (i, e) in elems.iter().enumerate() {
                    if i > 0 {
                        self.s(", ");
                    }
                    self.print_expr(e, true);
                }
                if *tuple && elems.len() == 1 {
                    self.s(",");
                }
                self.s(if *tuple { ")" } else { "]" });
            }
            Expr::Slice {
                object,
                start,
                stop,
                step,
                ..
            } => {
                self.print_expr(object, false);
                self.s("[");
                if let Some(e) = start {
                    self.print_expr(e, false);
                }
                self.s(":");
                if let Some(e) = stop {
                    self.print_expr(e, false);
                }
                if let Some(e) = step {
                    self.s(":");
                    self.print_expr(e, false);
                }
                self.s("]");
            }
            Expr::Str(lit) => self.print_string_literal(&lit.value),
            Expr::Unary { op, x, .. } => {
                self.s(if *op == "NOT" { "not " } else { label(op) });
                if !can_skip_parenthesis {
                    self.s("(");
                }
                self.print_expr(x, false);
                if !can_skip_parenthesis {
                    self.s(")");
                }
            }
            Expr::TypeApp {
                constructor, args, ..
            } => {
                self.buf.extend(&constructor.name);
                self.s("[");
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        self.s(", ");
                    }
                    self.print_expr(a, true);
                }
                self.s("]");
            }
        }
    }

    fn print_string_literal(&mut self, value: &[u16]) {
        self.s("\"");
        for &c in value {
            match c {
                0x22 => self.s("\\\""),
                0x5c => self.s("\\\\"),
                0x0d => self.s("\\r"),
                0x0a => self.s("\\n"),
                0x09 => self.s("\\t"),
                c if c < 32 => self.s(&format!("\\x{c:02x}")),
                c => self.buf.push(c),
            }
        }
        self.s("\"");
    }
}

impl Default for Printer {
    fn default() -> Self {
        Self::new()
    }
}

/// `Node.prettyPrint()` of a statement.
pub fn pretty_stmt(s: &Stmt) -> Units {
    let mut p = Printer::new();
    p.print_stmt(s);
    p.buf
}

/// `Argument.toString()` (the default `prettyPrint`).
fn arg_string(a: &Arg) -> Units {
    let mut p = Printer::new();
    p.print_argument(a);
    p.buf
}

/// `ListExpression.appendNodes`: elements comma-separated, abbreviated at 32 units or 4 elements.
fn append_nodes(buf: &mut Units, elements: &[Units]) {
    let n = elements.len();
    for (i, e) in elements.iter().enumerate() {
        if i > 0 {
            push(buf, ", ");
        }
        let mark = buf.len();
        buf.extend(e);
        if buf.len() >= 32 || (i == 4 && i + 1 < n) {
            buf.truncate(mark);
            push(buf, &format!("+{} more", n - i));
            break;
        }
    }
}

/// `expression.toString()`: the override of the classes that have one, `NodePrinter` for the rest.
pub fn to_string(e: &Expr) -> Units {
    let mut buf = Units::new();
    match e {
        Expr::Binary { x, op, y, .. } => {
            buf.extend(to_string(x));
            push(&mut buf, " ");
            push(&mut buf, label(op));
            push(&mut buf, " ");
            buf.extend(to_string(y));
        }
        Expr::Unary { op, x, .. } => {
            push(&mut buf, if *op == "NOT" { "not " } else { label(op) });
            buf.extend(to_string(x));
        }
        Expr::Call { function, args, .. } => {
            buf.extend(to_string(function));
            push(&mut buf, "(");
            let items: Vec<Units> = args.iter().map(arg_string).collect();
            append_nodes(&mut buf, &items);
            push(&mut buf, ")");
        }
        Expr::List { tuple, elems, .. } => {
            push(&mut buf, if *tuple { "(" } else { "[" });
            let items: Vec<Units> = elems.iter().map(to_string).collect();
            append_nodes(&mut buf, &items);
            if *tuple && elems.len() == 1 {
                push(&mut buf, ",");
            }
            push(&mut buf, if *tuple { ")" } else { "]" });
        }
        Expr::TypeApp {
            constructor, args, ..
        } => {
            buf.extend(&constructor.name);
            push(&mut buf, "[");
            let items: Vec<Units> = args.iter().map(to_string).collect();
            append_nodes(&mut buf, &items);
            push(&mut buf, "]");
        }
        Expr::Cast { ty, value, .. } => {
            push(&mut buf, "cast(");
            buf.extend(to_string(ty));
            push(&mut buf, ", ");
            buf.extend(to_string(value));
            push(&mut buf, ")");
        }
        Expr::IsInstance { value, ty, .. } => {
            push(&mut buf, "isinstance(");
            buf.extend(to_string(value));
            push(&mut buf, ", ");
            buf.extend(to_string(ty));
            push(&mut buf, ")");
        }
        other => {
            let mut p = Printer::new();
            p.print_expr(other, false);
            buf = p.buf;
        }
    }
    let _ = u;
    buf
}
