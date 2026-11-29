//! Starlark's recursive-descent parser (`net.starlark.java.syntax.Parser`), function by function.

use super::ast::*;
use super::labels::label;
use super::lexer::{Lexer, Units, Value, u};

pub struct Options {
    pub allow_type_syntax: bool,
    pub tolerate_invalid_type_exprs: bool,
}

type Set = &'static [&'static str];

const STATEMENT_TERMINATOR_SET: Set = &["EOF", "NEWLINE", "DOC_COMMENT_TRAILING", "SEMI"];
const LIST_TERMINATOR_SET: Set = &["EOF", "RBRACKET", "SEMI"];
const DICT_TERMINATOR_SET: Set = &["EOF", "RBRACE", "SEMI"];
const EXPR_LIST_TERMINATOR_SET: Set = &[
    "EOF",
    "NEWLINE",
    "DOC_COMMENT_TRAILING",
    "EQUALS",
    "RBRACE",
    "RBRACKET",
    "RPAREN",
    "SEMI",
];
const EXPR_TERMINATOR_SET: Set = &[
    "COLON", "COMMA", "EOF", "FOR", "MINUS", "PERCENT", "PLUS", "RBRACKET", "RPAREN", "SLASH",
];
const FORBIDDEN_KEYWORDS: Set = &[
    "AS", "ASSERT", "CLASS", "DEL", "EXCEPT", "FINALLY", "FROM", "GLOBAL", "IMPORT", "IS",
    "NONLOCAL", "RAISE", "TRY", "WITH", "WHILE", "YIELD",
];
const OPERATOR_PRECEDENCE: &[&[&str]] = &[
    &["OR"],
    &["AND"],
    &["NOT"],
    &[
        "EQUALS_EQUALS",
        "NOT_EQUALS",
        "LESS",
        "LESS_EQUALS",
        "GREATER",
        "GREATER_EQUALS",
        "IN",
        "NOT_IN",
    ],
    &["PIPE"],
    &["CARET"],
    &["AMPERSAND"],
    &["GREATER_GREATER", "LESS_LESS"],
    &["MINUS", "PLUS"],
    &["SLASH", "SLASH_SLASH", "STAR", "PERCENT"],
];

fn augmented(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "PLUS_EQUALS" => "PLUS",
        "MINUS_EQUALS" => "MINUS",
        "STAR_EQUALS" => "STAR",
        "SLASH_EQUALS" => "SLASH",
        "SLASH_SLASH_EQUALS" => "SLASH_SLASH",
        "PERCENT_EQUALS" => "PERCENT",
        "AMPERSAND_EQUALS" => "AMPERSAND",
        "CARET_EQUALS" => "CARET",
        "PIPE_EQUALS" => "PIPE",
        "GREATER_GREATER_EQUALS" => "GREATER_GREATER",
        "LESS_LESS_EQUALS" => "LESS_LESS",
        _ => return None,
    })
}

/// `Double.toString`, for a token's value in an error message.
pub fn java_double(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.into();
    }
    let json = serde_json::to_string(&x.abs()).unwrap_or_default();
    let (mantissa, exponent) = match json.find(['e', 'E']) {
        Some(i) => (&json[..i], json[i + 1..].parse::<i64>().unwrap_or(0)),
        None => (json.as_str(), 0),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all = format!("{int}{frac}");
    let lead = all.len() - all.trim_start_matches('0').len();
    let mut digits = all[lead..].trim_end_matches('0').to_string();
    // value = 0.DIGITS * 10^n
    let mut n = int.len() as i64 - lead as i64 + exponent;
    if digits.len() == 1 {
        // `Double.toString` writes at least two digits: when one would do, it takes the two-digit
        // decimal closest to the value (4.9E-324 for the smallest subnormal, not 5.0E-324).
        let two = format!("{:.1e}", x.abs());
        if let Some((mant, exp)) = two.split_once('e') {
            digits = mant.replace('.', "").trim_end_matches('0').to_string();
            n = exp.parse::<i64>().unwrap_or(0) + 1;
        }
    }
    let sci = n - 1;
    let sign = if x < 0.0 { "-" } else { "" };
    if (-3..7).contains(&sci) {
        if n > 0 {
            let n = n as usize;
            let int_part = if digits.len() >= n {
                digits[..n].to_string()
            } else {
                format!("{digits}{}", "0".repeat(n - digits.len()))
            };
            let frac_part = if digits.len() > n { &digits[n..] } else { "0" };
            format!("{sign}{int_part}.{frac_part}")
        } else {
            format!("{sign}0.{}{digits}", "0".repeat((-n) as usize))
        }
    } else {
        let rest = if digits.len() > 1 { &digits[1..] } else { "0" };
        format!("{sign}{}.{rest}E{sci}", &digits[..1])
    }
}

fn doc_texts(lines: &[(usize, Units)]) -> Units {
    let mut out = Units::new();
    for (i, (_, t)) in lines.iter().enumerate() {
        if i > 0 {
            out.push(0x0a);
        }
        out.extend(t);
    }
    out
}

/// `tokenString`: a token as an error message names it.
fn token_string(kind: &str, value: &Option<Value>) -> Units {
    if kind == "STRING" {
        let mut out = u("\"");
        if let Some(Value::Str(s)) = value {
            out.extend(s);
        }
        out.push(b'"' as u16);
        return out;
    }
    match value {
        None => u(label(kind)),
        Some(Value::Str(s)) => s.clone(),
        Some(Value::Int(i)) => u(&i.to_string()),
        Some(Value::Long(l)) => u(&l.to_string()),
        Some(Value::Big(b)) => u(b),
        Some(Value::Float(f)) => u(&java_double(*f)),
        Some(Value::Doc(lines)) => doc_texts(lines),
    }
}

fn cat(parts: &[&[u16]]) -> Units {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

pub struct Parser {
    pub lx: Lexer,
    options: Options,
    errors_count: usize,
    recovery_mode: bool,
    most_recent_doc: Option<Docs>,
    inside_type_expr: bool,
    /// Numbers the identifier nodes, for the resolver's table of bindings.
    pub next_uid: usize,
}

impl Parser {
    pub fn new(mut lx: Lexer, options: Options) -> Parser {
        lx.next_token();
        let mut p = Parser {
            lx,
            options,
            errors_count: 0,
            recovery_mode: false,
            most_recent_doc: None,
            inside_type_expr: false,
            next_uid: 0,
        };
        p.check_forbidden_keywords();
        p
    }

    // ---- token access ------------------------------------------------------------------------

    fn kind(&self) -> &'static str {
        self.lx.kind.expect("a token")
    }

    fn is(&self, kind: &str) -> bool {
        self.lx.kind == Some(kind)
    }

    fn start(&self) -> usize {
        self.lx.start
    }

    fn value(&self) -> Option<Value> {
        self.lx.value.clone()
    }

    fn str_value(&self) -> Units {
        match &self.lx.value {
            Some(Value::Str(s)) => s.clone(),
            _ => Units::new(),
        }
    }

    // ---- errors ------------------------------------------------------------------------------

    fn report_error(&mut self, offset: usize, message: Units) {
        self.errors_count += 1;
        // Limit the number of reported errors to avoid spamming output.
        if self.errors_count <= 5 {
            self.lx.error_units(message, offset as i64);
        }
    }

    fn syntax_error(&mut self, message: &str) {
        let (start, kind, value) = (self.start(), self.kind(), self.value());
        self.syntax_error_at(start, kind, &value, message);
    }

    fn syntax_error_at(&mut self, offset: usize, kind: &str, value: &Option<Value>, message: &str) {
        if !self.recovery_mode {
            if kind == "INDENT" {
                self.report_error(offset, u("indentation error"));
            } else {
                let text = cat(&[
                    &u("syntax error at '"),
                    &token_string(kind, value),
                    &u("': "),
                    &u(message),
                ]);
                self.report_error(offset, text);
            }
            self.recovery_mode = true;
        }
    }

    // Consumes the current token and returns its position, like nextToken.
    fn expect(&mut self, kind: &'static str) -> usize {
        if !self.is(kind) {
            self.syntax_error(&format!("expected {}", label(kind)));
        }
        self.next_token()
    }

    fn expect_and_recover(&mut self, kind: &'static str) -> usize {
        if !self.is(kind) {
            self.syntax_error(&format!("expected {}", label(kind)));
        } else {
            self.recovery_mode = false;
        }
        self.next_token()
    }

    fn sync_past(&mut self, terminating: Set) -> usize {
        while !terminating.contains(&self.kind()) {
            self.next_token();
        }
        let end = self.lx.end;
        // read past the synchronization token
        self.next_token();
        end
    }

    fn sync_to(&mut self, terminating: Set) -> usize {
        // read past the problematic token
        let mut previous = self.lx.end;
        self.next_token();
        let mut current = previous;
        while !terminating.contains(&self.kind()) {
            self.next_token();
            previous = current;
            current = self.lx.end;
        }
        previous
    }

    fn check_forbidden_keywords(&mut self) {
        let kind = self.kind();
        if !FORBIDDEN_KEYWORDS.contains(&kind) {
            return;
        }
        let message = match kind {
            "ASSERT" => "'assert' not supported, use 'fail' instead".to_string(),
            "DEL" => {
                "'del' not supported, use '.pop()' to delete an item from a dictionary or a list"
                    .to_string()
            }
            "IMPORT" => "'import' not supported, use 'load' instead".to_string(),
            "IS" => "'is' not supported, use '==' instead".to_string(),
            "RAISE" => "'raise' not supported, use 'fail' instead".to_string(),
            "TRY" => "'try' not supported, all exceptions are fatal".to_string(),
            "WHILE" => "'while' not supported, use 'for' instead".to_string(),
            _ => format!("keyword '{}' not supported", label(kind)),
        };
        let start = self.start();
        self.report_error(start, u(&message));
    }

    fn next_token(&mut self) -> usize {
        let prev = self.lx.start;
        if self.kind() != "EOF" {
            self.lx.next_token();
        }
        self.check_forbidden_keywords();
        prev
    }

    fn new_ident(&mut self, name: Units, off: usize) -> Ident {
        let uid = self.next_uid;
        self.next_uid += 1;
        Ident { name, off, uid }
    }

    fn make_error_expression(&mut self, start: usize, end: usize) -> Ident {
        let end = end.max(start);
        let name = self.lx.slice(start, end);
        self.new_ident(name, start)
    }

    // ---- arguments and parameters ------------------------------------------------------------

    fn parse_argument(&mut self) -> Arg {
        if self.is("STAR_STAR") {
            let off = self.next_token();
            let expr = self.parse_test();
            return Arg::StarStar(off, expr);
        }
        if self.is("STAR") {
            let off = self.next_token();
            let expr = self.parse_test();
            return Arg::Star(off, expr);
        }
        // A parenthesized identifier parses to the same Identifier node as a bare one, so the name
        // of a keyword argument has to be recognized before the expression is parsed.
        let bare_identifier = self.is("IDENTIFIER");
        let expr = self.parse_test();
        if let Expr::Ident(id) = &expr
            && self.is("EQUALS")
        {
            if !bare_identifier {
                self.syntax_error("keyword argument must have form name=expr");
            }
            self.next_token();
            let arg = self.parse_test();
            return Arg::Kw(id.clone(), arg);
        }
        Arg::Pos(expr)
    }

    fn parse_parameter(&mut self, def_statement: bool) -> Param {
        let mut ty = None;
        if self.is("STAR_STAR") {
            let off = self.next_token();
            let id = self.parse_ident();
            if def_statement {
                ty = self.maybe_parse_type_annotation_after("COLON");
            }
            return Param::StarStar { off, id, ty };
        }
        if self.is("STAR") {
            let off = self.next_token();
            if self.is("IDENTIFIER") {
                let id = self.parse_ident();
                if def_statement {
                    ty = self.maybe_parse_type_annotation_after("COLON");
                }
                return Param::Star {
                    off,
                    id: Some(id),
                    ty,
                };
            }
            return Param::Star {
                off,
                id: None,
                ty: None,
            };
        }
        let id = self.parse_ident();
        if def_statement {
            ty = self.maybe_parse_type_annotation_after("COLON");
        }
        if self.is("EQUALS") {
            self.next_token();
            let default = self.parse_test();
            return Param::Opt { id, ty, default };
        }
        Param::Mand { id, ty }
    }

    fn parse_call_suffix(&mut self, function: Expr) -> Expr {
        let mut args = Vec::new();
        let lparen = self.expect("LPAREN");
        if !self.is("RPAREN") {
            args = self.parse_arguments();
        }
        let rparen = self.expect("RPAREN");
        Expr::Call {
            function: Box::new(function),
            lparen,
            args,
            rparen,
        }
    }

    fn parse_cast_expression(&mut self) -> Expr {
        let (start, kind, value) = (self.start(), self.kind(), self.value());
        self.check_allow_type_syntax(start, kind, &value);
        let off = self.expect("CAST");
        self.expect("LPAREN");
        let ty = self.parse_type_expr_with_fallback();
        self.expect("COMMA");
        let value = self.parse_test();
        if self.is("COMMA") {
            self.expect("COMMA");
        }
        let rparen = self.expect("RPAREN");
        Expr::Cast {
            off,
            ty: Box::new(ty),
            value: Box::new(value),
            rparen,
        }
    }

    fn parse_is_instance_expression(&mut self) -> Expr {
        let (start, kind, value) = (self.start(), self.kind(), self.value());
        self.check_allow_type_syntax(start, kind, &value);
        let off = self.expect("ISINSTANCE");
        self.expect("LPAREN");
        let value = self.parse_test();
        self.expect("COMMA");
        let ty = self.parse_type_expr_with_fallback();
        if self.is("COMMA") {
            self.expect("COMMA");
        }
        let rparen = self.expect("RPAREN");
        Expr::IsInstance {
            off,
            value: Box::new(value),
            ty: Box::new(ty),
            rparen,
        }
    }

    fn parse_arguments(&mut self) -> Vec<Arg> {
        let mut seen_arg = false;
        let mut list = Vec::new();
        while !self.is("RPAREN") && !self.is("EOF") {
            if seen_arg {
                // f(expr for vars in expr) -- Python generator expression?
                if self.is("FOR") {
                    self.syntax_error(
                        "Starlark does not support Python-style generator expressions",
                    );
                }
                self.expect("COMMA");
                // If nonempty, the list may end with a comma.
                if self.is("RPAREN") {
                    break;
                }
            }
            list.push(self.parse_argument());
            seen_arg = true;
        }
        list
    }

    fn parse_selector_suffix(&mut self, e: Expr) -> Expr {
        let dot = self.expect("DOT");
        if self.is("IDENTIFIER") {
            let field = self.parse_ident();
            return Expr::Dot {
                object: Box::new(e),
                dot,
                field,
            };
        }
        self.syntax_error("expected identifier after dot");
        self.sync_to(EXPR_TERMINATOR_SET);
        e
    }

    fn parse_expr_list(&mut self, list: &mut Vec<Expr>, trailing_comma_allowed: bool) {
        while self.is("COMMA") {
            self.expect("COMMA");
            if EXPR_LIST_TERMINATOR_SET.contains(&self.kind()) {
                if !trailing_comma_allowed {
                    let start = self.start();
                    self.report_error(
                        start,
                        u("Trailing comma is allowed only in parenthesized tuples."),
                    );
                }
                break;
            }
            list.push(self.parse_test());
        }
    }

    fn parse_dict_entry_list(&mut self) -> Vec<Entry> {
        let mut list = Vec::new();
        while !self.is("RBRACE") {
            list.push(self.parse_dict_entry());
            if self.is("COMMA") {
                self.next_token();
            } else {
                break;
            }
        }
        list
    }

    fn parse_dict_entry(&mut self) -> Entry {
        let key = self.parse_test();
        let colon = self.expect("COLON");
        let value = self.parse_test();
        Entry { key, colon, value }
    }

    fn parse_string_literal(&mut self) -> StrLit {
        let literal = StrLit {
            start: self.lx.start,
            value: self.str_value(),
            end: self.lx.end,
        };
        self.next_token();
        if self.is("STRING") {
            let start = self.start();
            self.report_error(
                start,
                u("Implicit string concatenation is forbidden, use the + operator"),
            );
        }
        literal
    }

    // ---- expressions -------------------------------------------------------------------------

    fn parse_primary(&mut self) -> Expr {
        match self.kind() {
            "INT" => {
                let value = match self.value() {
                    Some(Value::Int(i)) => Num::Int(i),
                    Some(Value::Long(l)) => Num::Long(l),
                    Some(Value::Big(b)) => Num::Big(b),
                    _ => unreachable!("an int token has a number"),
                };
                let e = Expr::Int {
                    start: self.lx.start,
                    end: self.lx.end,
                    value,
                };
                self.next_token();
                e
            }
            "FLOAT" => {
                let value = match self.value() {
                    Some(Value::Float(f)) => f,
                    _ => unreachable!("a float token has a double"),
                };
                let e = Expr::Float {
                    start: self.lx.start,
                    end: self.lx.end,
                    value,
                };
                self.next_token();
                e
            }
            "STRING" => Expr::Str(self.parse_string_literal()),
            "IDENTIFIER" => Expr::Ident(self.parse_ident()),
            "LBRACKET" => self.parse_list_maker(),
            "LBRACE" => self.parse_dict_expression(),
            "LPAREN" => {
                let lparen = self.next_token();
                // empty tuple: ()
                if self.is("RPAREN") {
                    let rparen = self.next_token();
                    return Expr::List {
                        tuple: true,
                        lbracket: lparen as i64,
                        elems: Vec::new(),
                        rbracket: rparen as i64,
                    };
                }
                let e = self.parse_test();
                // parenthesized expression: (e)
                if self.is("RPAREN") {
                    self.next_token();
                    return e;
                }
                // non-empty tuple: (e,) or (e, ..., e)
                if self.is("COMMA") {
                    let mut elems = vec![e];
                    self.parse_expr_list(&mut elems, true);
                    let rparen = self.expect("RPAREN");
                    return Expr::List {
                        tuple: true,
                        lbracket: lparen as i64,
                        elems,
                        rbracket: rparen as i64,
                    };
                }
                // (expr for vars in expr) -- Python generator expression?
                if self.is("FOR") {
                    self.syntax_error(
                        "Starlark does not support Python-style generator expressions",
                    );
                }
                self.expect("RPAREN");
                let end = self.sync_to(EXPR_TERMINATOR_SET);
                Expr::Ident(self.make_error_expression(lparen, end))
            }
            "MINUS" => {
                let off = self.next_token();
                let x = self.parse_primary_with_suffix();
                // Optimize int and float literals to contain the negative value directly.
                match &x {
                    Expr::Int { end, value, .. } => {
                        return Expr::Int {
                            start: off,
                            end: *end,
                            value: negate(value),
                        };
                    }
                    Expr::Float { end, value, .. } => {
                        return Expr::Float {
                            start: off,
                            end: *end,
                            value: -*value,
                        };
                    }
                    _ => {}
                }
                Expr::Unary {
                    op: "MINUS",
                    off,
                    x: Box::new(x),
                }
            }
            "PLUS" | "TILDE" => {
                let op = self.kind();
                let off = self.next_token();
                let x = self.parse_primary_with_suffix();
                Expr::Unary {
                    op,
                    off,
                    x: Box::new(x),
                }
            }
            "CAST" => self.parse_cast_expression(),
            "ISINSTANCE" => self.parse_is_instance_expression(),
            "ELLIPSIS" => {
                if !self.inside_type_expr {
                    self.syntax_error("ellipsis ('...') is not allowed outside type expressions");
                }
                let off = self.next_token();
                Expr::Ellipsis(off)
            }
            _ => {
                let start = self.start();
                self.syntax_error("expected expression");
                let end = self.sync_to(EXPR_TERMINATOR_SET);
                Expr::Ident(self.make_error_expression(start, end))
            }
        }
    }

    fn parse_primary_with_suffix(&mut self) -> Expr {
        let mut e = self.parse_primary();
        loop {
            if self.is("DOT") {
                e = self.parse_selector_suffix(e);
            } else if self.is("LBRACKET") {
                e = self.parse_slice_suffix(e);
            } else if self.is("LPAREN") {
                e = self.parse_call_suffix(e);
            } else {
                return e;
            }
        }
    }

    fn parse_slice_suffix(&mut self, e: Expr) -> Expr {
        let lbracket = self.expect("LBRACKET");
        let mut start = None;
        let mut end = None;
        let mut step = None;
        if !self.is("COLON") {
            let s = self.parse_expr();
            // index x[i]
            if self.is("RBRACKET") {
                let rbracket = self.expect("RBRACKET");
                return Expr::Index {
                    object: Box::new(e),
                    lbracket,
                    key: Box::new(s),
                    rbracket,
                };
            }
            start = Some(Box::new(s));
        }
        // slice or substring x[i:j] or x[i:j:k]
        self.expect("COLON");
        if !self.is("COLON") && !self.is("RBRACKET") {
            end = Some(Box::new(self.parse_test()));
        }
        if self.is("COLON") {
            self.expect("COLON");
            if !self.is("RBRACKET") {
                step = Some(Box::new(self.parse_test()));
            }
        }
        let rbracket = self.expect("RBRACKET");
        Expr::Slice {
            object: Box::new(e),
            lbracket,
            start,
            stop: end,
            step,
            rbracket,
        }
    }

    fn parse_for_loop_variables(&mut self) -> Expr {
        // parseExpr would parse the 'in' operator: "for i in e: pass" wants only "i" here.
        let e1 = self.parse_primary_with_suffix();
        if !self.is("COMMA") {
            return e1;
        }
        // unparenthesized tuple
        let mut elems = vec![e1];
        while self.is("COMMA") {
            self.expect("COMMA");
            if EXPR_LIST_TERMINATOR_SET.contains(&self.kind()) {
                break;
            }
            elems.push(self.parse_primary_with_suffix());
        }
        Expr::List {
            tuple: true,
            lbracket: -1,
            elems,
            rbracket: -1,
        }
    }

    fn parse_comprehension_suffix(
        &mut self,
        loffset: usize,
        body: CompBody,
        closing: &'static str,
    ) -> Expr {
        let mut clauses = Vec::new();
        loop {
            if self.is("FOR") {
                let off = self.next_token();
                let vars = self.parse_for_loop_variables();
                self.expect("IN");
                // The expression cannot be a ternary expression ('x if y else z') due to
                // conflicts in Python grammar ('if' is used by the comprehension).
                let seq = self.parse_test_prec(0);
                clauses.push(Clause::For { off, vars, seq });
            } else if self.is("IF") {
                let off = self.next_token();
                let cond = self.parse_test_no_cond();
                clauses.push(Clause::If { off, cond });
            } else if self.is(closing) {
                break;
            } else {
                self.syntax_error(&format!("expected '{}', 'for' or 'if'", label(closing)));
                let end = self.sync_past(LIST_TERMINATOR_SET);
                return Expr::Ident(self.make_error_expression(loffset, end));
            }
        }
        let is_dict = closing == "RBRACE";
        let roffset = self.expect(closing);
        Expr::Comp {
            is_dict,
            lbracket: loffset,
            body: Box::new(body),
            clauses,
            rbracket: roffset,
        }
    }

    fn parse_list_maker(&mut self) -> Expr {
        let lbracket = self.expect("LBRACKET");
        if self.is("RBRACKET") {
            // empty List
            let rbracket = self.next_token();
            return Expr::List {
                tuple: false,
                lbracket: lbracket as i64,
                elems: Vec::new(),
                rbracket: rbracket as i64,
            };
        }
        let expression = self.parse_test();
        match self.kind() {
            "RBRACKET" => {
                // [e], singleton list
                let rbracket = self.next_token();
                Expr::List {
                    tuple: false,
                    lbracket: lbracket as i64,
                    elems: vec![expression],
                    rbracket: rbracket as i64,
                }
            }
            "FOR" => {
                // [e for x in y], list comprehension
                self.parse_comprehension_suffix(lbracket, CompBody::Expr(expression), "RBRACKET")
            }
            "COMMA" => {
                // [e, ...], list expression
                let mut elems = vec![expression];
                self.parse_expr_list(&mut elems, true);
                if self.is("RBRACKET") {
                    let rbracket = self.next_token();
                    return Expr::List {
                        tuple: false,
                        lbracket: lbracket as i64,
                        elems,
                        rbracket: rbracket as i64,
                    };
                }
                self.expect("RBRACKET");
                let end = self.sync_past(LIST_TERMINATOR_SET);
                Expr::Ident(self.make_error_expression(lbracket, end))
            }
            _ => {
                self.syntax_error("expected ',', 'for' or ']'");
                let end = self.sync_past(LIST_TERMINATOR_SET);
                Expr::Ident(self.make_error_expression(lbracket, end))
            }
        }
    }

    fn parse_dict_expression(&mut self) -> Expr {
        let lbrace = self.expect("LBRACE");
        if self.is("RBRACE") {
            // empty Dict
            let rbrace = self.next_token();
            return Expr::Dict {
                lbrace,
                entries: Vec::new(),
                rbrace,
            };
        }
        let entry = self.parse_dict_entry();
        if self.is("FOR") {
            // Dict comprehension
            return self.parse_comprehension_suffix(lbrace, CompBody::Entry(entry), "RBRACE");
        }
        let mut entries = vec![entry];
        if self.is("COMMA") {
            self.expect("COMMA");
            entries.extend(self.parse_dict_entry_list());
        }
        if self.is("RBRACE") {
            let rbrace = self.next_token();
            return Expr::Dict {
                lbrace,
                entries,
                rbrace,
            };
        }
        self.expect("RBRACE");
        let end = self.sync_past(DICT_TERMINATOR_SET);
        Expr::Ident(self.make_error_expression(lbrace, end))
    }

    fn parse_ident(&mut self) -> Ident {
        if !self.is("IDENTIFIER") {
            let start = self.start();
            let end = self.expect("IDENTIFIER");
            return self.make_error_expression(start, end);
        }
        let name = self.str_value();
        let off = self.next_token();
        self.new_ident(name, off)
    }

    // This function takes care of precedence between operators (see OPERATOR_PRECEDENCE for the
    // order), and it assumes left-to-right associativity.
    fn parse_bin_op_expression(&mut self, prec: usize) -> Expr {
        let mut x = self.parse_test_prec(prec + 1);
        let mut last_op: Option<&'static str> = None;
        loop {
            if self.is("NOT") {
                // If NOT appears when we expect a binary operator, it must be followed by IN.
                self.expect("NOT");
                if !self.is("IN") {
                    self.syntax_error("expected 'in'");
                }
                self.lx.kind = Some("NOT_IN");
            }
            let op = self.kind();
            if !OPERATOR_PRECEDENCE[prec].contains(&op) {
                return x;
            }
            // Operator '==' and other operators of the same precedence (e.g. '<', 'in') are not
            // associative.
            if let Some(last) = last_op
                && OPERATOR_PRECEDENCE[prec].contains(&"EQUALS_EQUALS")
            {
                let start = self.start();
                self.report_error(
                    start,
                    u(&format!(
                        "Operator '{}' is not associative with operator '{}'. Use parens.",
                        label(last),
                        label(op)
                    )),
                );
            }
            let op_off = self.next_token();
            let y = self.parse_test_prec(prec + 1);
            x = self.optimize_bin_op_expression(x, op, op_off, y);
            last_op = Some(op);
        }
    }

    // string literal + string literal can be concatenated into one string literal
    fn optimize_bin_op_expression(
        &self,
        x: Expr,
        op: &'static str,
        op_off: usize,
        y: Expr,
    ) -> Expr {
        if op == "PLUS"
            && let (Expr::Str(xs), Expr::Str(ys)) = (&x, &y)
        {
            let mut value = xs.value.clone();
            value.extend(&ys.value);
            return Expr::Str(StrLit {
                start: x.start(),
                value,
                end: y.end(),
            });
        }
        Expr::Binary {
            x: Box::new(x),
            op,
            op_off,
            y: Box::new(y),
        }
    }

    // ---- type syntax -------------------------------------------------------------------------

    fn check_allow_type_syntax(
        &mut self,
        offset: usize,
        kind: &str,
        value: &Option<Value>,
    ) -> bool {
        if self.options.allow_type_syntax {
            true
        } else {
            self.syntax_error_at(offset, kind, value, "type annotations are disallowed");
            false
        }
    }

    fn maybe_parse_type_annotation_after(&mut self, expected: &'static str) -> Option<Expr> {
        if self.is(expected) {
            let (start, kind, value) = (self.start(), self.kind(), self.value());
            if self.check_allow_type_syntax(start, kind, &value) {
                self.next_token();
                return Some(self.parse_type_expr_with_fallback());
            }
        }
        None
    }

    fn parse_type_expr_with_fallback(&mut self) -> Expr {
        self.inside_type_expr = true;
        let result = if self.options.tolerate_invalid_type_exprs {
            self.parse_test()
        } else {
            self.parse_type_expr()
        };
        self.inside_type_expr = false;
        result
    }

    // TypeExpr = TypeAtom {'|' TypeAtom}.
    fn parse_type_expr(&mut self) -> Expr {
        if !self.is("IDENTIFIER") {
            let start = self.start();
            self.syntax_error("expected a type");
            let end = self.sync_to(EXPR_TERMINATOR_SET);
            return Expr::Ident(self.make_error_expression(start, end));
        }
        let type_or_constructor = self.parse_ident();
        let mut expr = if self.is("LBRACKET") {
            self.parse_type_application(type_or_constructor)
        } else {
            Expr::Ident(type_or_constructor)
        };
        while self.is("PIPE") {
            let op_off = self.next_token();
            let second = self.parse_ident();
            let y = if self.is("LBRACKET") {
                self.parse_type_application(second)
            } else {
                Expr::Ident(second)
            };
            expr = Expr::Binary {
                x: Box::new(expr),
                op: "PIPE",
                op_off,
                y: Box::new(y),
            };
        }
        expr
    }

    // TypeArgument = TypeExpr | ListOfTypes | DictOfTypes | '(' ')' | string | ellipsis
    fn parse_type_argument(&mut self) -> Expr {
        match self.kind() {
            "LBRACKET" => return self.parse_type_list(),
            "LBRACE" => return self.parse_type_dict(),
            "LPAREN" => {
                let lparen = self.expect("LPAREN");
                let rparen = self.expect("RPAREN");
                return Expr::List {
                    tuple: true,
                    lbracket: lparen as i64,
                    elems: Vec::new(),
                    rbracket: rparen as i64,
                };
            }
            "STRING" => return Expr::Str(self.parse_string_literal()),
            "ELLIPSIS" => return self.parse_primary(),
            _ => {}
        }
        if !self.is("IDENTIFIER") {
            let start = self.start();
            self.syntax_error("expected a type argument");
            let end = self.sync_to(EXPR_TERMINATOR_SET);
            return Expr::Ident(self.make_error_expression(start, end));
        }
        self.parse_type_expr()
    }

    fn parse_type_list(&mut self) -> Expr {
        let lbracket = self.expect("LBRACKET");
        let mut elems = Vec::new();
        if !self.is("RBRACKET") {
            elems.push(self.parse_type_argument());
        }
        while !self.is("RBRACKET") && !self.is("EOF") {
            self.expect("COMMA");
            if self.is("RBRACKET") {
                break;
            }
            elems.push(self.parse_type_argument());
        }
        let rbracket = self.next_token();
        Expr::List {
            tuple: false,
            lbracket: lbracket as i64,
            elems,
            rbracket: rbracket as i64,
        }
    }

    fn parse_type_dict_entry(&mut self) -> Entry {
        let key = if self.is("STRING") {
            Expr::Str(self.parse_string_literal())
        } else {
            let start = self.start();
            self.syntax_error(&format!("expected {}", label("STRING")));
            let end = self.sync_to(EXPR_TERMINATOR_SET);
            Expr::Ident(self.make_error_expression(start, end))
        };
        let colon = self.expect("COLON");
        let value = self.parse_type_argument();
        Entry { key, colon, value }
    }

    fn parse_type_dict(&mut self) -> Expr {
        let lbrace = self.expect("LBRACE");
        let mut entries = Vec::new();
        if !self.is("RBRACE") {
            entries.push(self.parse_type_dict_entry());
        }
        while !self.is("RBRACE") && !self.is("EOF") {
            self.expect("COMMA");
            if self.is("RBRACE") {
                break;
            }
            entries.push(self.parse_type_dict_entry());
        }
        let rbrace = self.next_token();
        Expr::Dict {
            lbrace,
            entries,
            rbrace,
        }
    }

    fn parse_type_application(&mut self, constructor: Ident) -> Expr {
        self.expect("LBRACKET");
        let mut args = vec![self.parse_type_argument()];
        while !self.is("RBRACKET") && !self.is("EOF") {
            self.expect("COMMA");
            args.push(self.parse_type_argument());
        }
        let rbracket = self.expect("RBRACKET");
        Expr::TypeApp {
            constructor,
            args,
            rbracket,
        }
    }

    // type_alias_stmt_tail = identifier optional_type_params '=' TypeExpr; 'type' is consumed.
    fn parse_type_alias_statement_tail(&mut self, type_keyword: &Ident) -> Stmt {
        let off = type_keyword.start();
        // For user-friendliness, mark the error as if it was detected at 'type'
        self.check_allow_type_syntax(off, "IDENTIFIER", &Some(Value::Str(u("type"))));
        let id = self.parse_ident();
        let params = self.parse_optional_type_parameters();
        self.expect("EQUALS");
        let definition = self.parse_type_expr_with_fallback();
        Stmt::TypeAlias {
            off,
            id,
            params,
            definition,
        }
    }

    // optional_type_params = ['[' identifier {',' identifier} [','] ']']
    fn parse_optional_type_parameters(&mut self) -> Vec<Ident> {
        if !self.is("LBRACKET") {
            return Vec::new();
        }
        let (start, kind, value) = (self.start(), self.kind(), self.value());
        self.check_allow_type_syntax(start, kind, &value);
        self.next_token();
        let mut parameters = Vec::new();
        let mut unique: Vec<Units> = Vec::new();
        parameters.push(self.parse_type_parameter(&mut unique));
        while !self.is("RBRACKET") && !self.is("EOF") {
            self.expect("COMMA");
            if self.is("RBRACKET") {
                break;
            }
            parameters.push(self.parse_type_parameter(&mut unique));
        }
        self.expect("RBRACKET");
        parameters
    }

    fn parse_type_parameter(&mut self, unique: &mut Vec<Units>) -> Ident {
        let (token_start, token_kind, token_value) = (self.start(), self.kind(), self.value());
        let ident = self.parse_ident();
        if is_valid(&ident.name) {
            if unique.contains(&ident.name) {
                self.syntax_error_at(
                    token_start,
                    token_kind,
                    &token_value,
                    "duplicate type parameter",
                );
            } else {
                unique.push(ident.name.clone());
            }
        }
        ident
    }

    // ---- tests and operators -----------------------------------------------------------------

    // Parses any expression except for an unparenthesized tuple.
    pub fn parse_test(&mut self) -> Expr {
        let start = self.start();
        if self.is("LAMBDA") {
            return self.parse_lambda(true);
        }
        let expr = self.parse_test_prec(0);
        if self.is("IF") {
            self.next_token();
            let condition = self.parse_test_prec(0);
            if self.is("ELSE") {
                self.next_token();
                let other = self.parse_test();
                return Expr::Cond {
                    then: Box::new(expr),
                    cond: Box::new(condition),
                    other: Box::new(other),
                };
            }
            self.report_error(
                start,
                u("missing else clause in conditional expression or semicolon before if"),
            );
            return expr; // Try to recover from error: drop the if and the expression after it.
        }
        expr
    }

    fn parse_test_prec(&mut self, prec: usize) -> Expr {
        if prec >= OPERATOR_PRECEDENCE.len() {
            return self.parse_primary_with_suffix();
        }
        if self.is("NOT") && OPERATOR_PRECEDENCE[prec].contains(&"NOT") {
            return self.parse_not_expression(prec);
        }
        self.parse_bin_op_expression(prec)
    }

    fn parse_lambda(&mut self, allow_cond: bool) -> Expr {
        let off = self.expect("LAMBDA");
        let params = self.parse_parameters(false);
        self.expect("COLON");
        let body = if allow_cond {
            self.parse_test()
        } else {
            self.parse_test_no_cond()
        };
        Expr::Lambda {
            off,
            params,
            body: Box::new(body),
        }
    }

    fn parse_test_no_cond(&mut self) -> Expr {
        if self.is("LAMBDA") {
            return self.parse_lambda(false);
        }
        self.parse_test_prec(0)
    }

    fn parse_not_expression(&mut self, prec: usize) -> Expr {
        let off = self.expect("NOT");
        let x = self.parse_test_prec(prec);
        Expr::Unary {
            op: "NOT",
            off,
            x: Box::new(x),
        }
    }

    // Parses every kind of expression, including unparenthesized tuples.
    pub fn parse_expr(&mut self) -> Expr {
        let e = self.parse_test();
        if !self.is("COMMA") {
            return e;
        }
        // unparenthesized tuple
        let mut elems = vec![e];
        self.parse_expr_list(&mut elems, false);
        Expr::List {
            tuple: true,
            lbracket: -1,
            elems,
            rbracket: -1,
        }
    }

    // ---- statements --------------------------------------------------------------------------

    fn parse_statement(&mut self, list: &mut Vec<Stmt>) {
        if self.is("DEF") {
            let s = self.parse_def_statement();
            list.push(s);
        } else if self.is("IF") {
            let s = self.parse_if_statement();
            list.push(s);
        } else if self.is("FOR") {
            let s = self.parse_for_statement();
            list.push(s);
        } else {
            self.parse_simple_statement(list);
        }
    }

    // Saves the last doc comment block, so that it may be attached to the next assignment.
    fn maybe_parse_doc_comment_block(&mut self) {
        while self.is("DOC_COMMENT_BLOCK") {
            if let Some(Value::Doc(lines)) = self.value() {
                self.most_recent_doc = Some(Docs { lines });
            }
            self.next_token();
        }
    }

    fn doc_end_line(&mut self, docs: &Docs) -> usize {
        let (offset, text) = docs.lines.last().expect("non-empty");
        self.lx.line_at((offset + text.len()) as i64)
    }

    fn doc_comment_block_on_previous_line(&mut self, line: usize) -> Option<Docs> {
        let docs = self.most_recent_doc.clone()?;
        if self.doc_end_line(&docs) + 1 == line {
            Some(docs)
        } else {
            None
        }
    }

    // file_input = EOF | ('\n' | DOC_COMMENT_BLOCK | stmt)* '\n' EOF
    pub fn parse_file_input(&mut self) -> Vec<Stmt> {
        let mut list = Vec::new();
        while !self.is("EOF") {
            if self.is("NEWLINE") {
                self.expect_and_recover("NEWLINE");
            } else if self.recovery_mode {
                // If there was a parse error, recover here before starting a new top-level
                // statement.
                self.sync_to(STATEMENT_TERMINATOR_SET);
                self.recovery_mode = false;
            } else {
                self.maybe_parse_doc_comment_block();
                if self.is("EOF") {
                    break;
                }
                self.parse_statement(&mut list);
            }
        }
        list
    }

    /// `parseValueOrTypeExpr`: an expression (or a type expression) and nothing after it.
    pub fn parse_value_or_type_expr(&mut self, is_type_expr: bool) -> Expr {
        // Skip preceding doc comments (no-ops for an expression).
        while self.is("DOC_COMMENT_BLOCK") {
            self.next_token();
        }
        let result = if is_type_expr {
            self.parse_type_expr_with_fallback()
        } else {
            self.parse_expr()
        };
        // Skip following doc comments and newlines (no-ops for an expression).
        while self.is("NEWLINE") || self.is("DOC_COMMENT_BLOCK") || self.is("DOC_COMMENT_TRAILING")
        {
            self.next_token();
        }
        self.expect("EOF");
        result
    }

    // load '(' STRING (COMMA [IDENTIFIER EQUALS] STRING)+ COMMA? ')'
    fn parse_load_statement(&mut self) -> Stmt {
        let load = self.expect("LOAD");
        self.expect("LPAREN");
        if !self.is("STRING") {
            // error: module is not a string literal.
            let module = StrLit {
                start: self.lx.start,
                value: Units::new(),
                end: self.lx.end,
            };
            self.expect("STRING");
            return Stmt::Load {
                off: load,
                module,
                bindings: Vec::new(),
                rparen: self.lx.end,
            };
        }
        let module = self.parse_string_literal();
        if self.is("RPAREN") {
            self.syntax_error("expected at least one symbol to load");
            return Stmt::Load {
                off: load,
                module,
                bindings: Vec::new(),
                rparen: self.lx.end,
            };
        }
        self.expect("COMMA");
        let mut bindings = Vec::new();
        // At least one symbol is required.
        self.parse_load_symbol(&mut bindings);
        while !self.is("RPAREN") && !self.is("EOF") {
            // A trailing comma is permitted after the last symbol.
            self.expect("COMMA");
            if self.is("RPAREN") {
                break;
            }
            self.parse_load_symbol(&mut bindings);
        }
        let rparen = self.expect("RPAREN");
        Stmt::Load {
            off: load,
            module,
            bindings,
            rparen,
        }
    }

    fn parse_load_symbol(&mut self, symbols: &mut Vec<(Ident, Ident)>) {
        if !self.is("STRING") && !self.is("IDENTIFIER") {
            self.syntax_error("expected either a literal string or an identifier");
            return;
        }
        let name = self.str_value();
        let name_offset = self.lx.start + usize::from(self.is("STRING"));
        let local = self.new_ident(name, name_offset);
        let original = if self.is("STRING") {
            // load(..., "name")
            local.clone()
        } else {
            // load(..., local = "orig"): the name "orig" must be a quoted string literal.
            self.expect("IDENTIFIER");
            self.expect("EQUALS");
            if !self.is("STRING") {
                self.syntax_error("expected string");
                return;
            }
            let name = self.str_value();
            let off = self.lx.start + 1;
            self.new_ident(name, off)
        };
        self.next_token();
        symbols.push((local, original));
    }

    // simple_stmt = small_stmt (';' small_stmt)* ';'? DOC_COMMENT_TRAILING? NEWLINE
    fn parse_simple_statement(&mut self, list: &mut Vec<Stmt>) {
        let s = self.parse_small_statement();
        list.push(s);
        self.most_recent_doc = None;
        while self.is("SEMI") {
            self.next_token();
            if self.is("NEWLINE") || self.is("DOC_COMMENT_TRAILING") {
                break;
            }
            let s = self.parse_small_statement();
            list.push(s);
        }
        if self.is("DOC_COMMENT_TRAILING") {
            // Absorb trailing doc comments that weren't attached to an assignment.
            self.next_token();
        }
        self.expect_and_recover("NEWLINE");
    }

    fn maybe_parse_trailing_doc_comment(&mut self, statement_start: usize) -> Option<Docs> {
        if self.is("DOC_COMMENT_TRAILING") {
            let result = match self.value() {
                Some(Value::Doc(lines)) => Some(Docs { lines }),
                _ => None,
            };
            self.next_token();
            result
        } else {
            let line = self.lx.line_at(statement_start as i64);
            self.doc_comment_block_on_previous_line(line)
        }
    }

    fn parse_small_statement(&mut self) -> Stmt {
        // return
        if self.is("RETURN") {
            return self.parse_return_statement();
        }
        // control flow
        if self.is("BREAK") || self.is("CONTINUE") || self.is("PASS") {
            let kind = self.kind();
            let off = self.next_token();
            return Stmt::Flow { kind, off };
        }
        // load
        if self.is("LOAD") {
            return self.parse_load_statement();
        }

        // All other cases require an expression. Parse it now.
        let lhs = self.parse_expr();

        // Type alias: the first identifier is the soft keyword `type`.
        if self.is("IDENTIFIER")
            && let Expr::Ident(id) = &lhs
            && id.name == u("type")
        {
            let id = id.clone();
            return self.parse_type_alias_statement_tail(&id);
        }

        // Possible type expression for var statement or assignment.
        let colon_offset = self.start();
        let mut ty = self.maybe_parse_type_annotation_after("COLON");

        // If it's an assignment, the equals or augmented-equals operator will be next.
        let op = augmented(self.kind());
        if self.is("EQUALS") || op.is_some() {
            let op_off = self.next_token();
            let rhs = self.parse_expr();
            let docs = self.maybe_parse_trailing_doc_comment(lhs.start());
            // Validate usage of type annotation if present.
            if ty.is_some() {
                if !matches!(lhs, Expr::Ident(_)) {
                    self.syntax_error_at(
                        colon_offset,
                        "COLON",
                        &None,
                        "type annotations must have a single identifier on the left-hand side",
                    );
                    ty = None;
                }
                if op.is_some() {
                    self.syntax_error_at(
                        colon_offset,
                        "COLON",
                        &None,
                        "type annotations not allowed on augmented assignment statements",
                    );
                    ty = None;
                }
            }
            Stmt::Assign {
                lhs,
                ty,
                op,
                op_off,
                rhs,
                docs,
            }
        } else if let Some(ty) = ty {
            // Var statement.
            let docs = self.maybe_parse_trailing_doc_comment(lhs.start());
            let Expr::Ident(id) = lhs else {
                self.syntax_error_at(
                    colon_offset,
                    "COLON",
                    &None,
                    "type annotations must have a single identifier on the left-hand side",
                );
                return Stmt::Expr(Expr::Ident(
                    self.make_error_expression(lhs.start(), ty.end()),
                ));
            };
            Stmt::Var { id, ty, docs }
        } else {
            // Not an assignment or var statement, so must be an expression.
            Stmt::Expr(lhs)
        }
    }

    // if_stmt = IF expr ':' suite [ELIF expr ':' suite]* [ELSE ':' suite]?
    fn parse_if_statement(&mut self) -> Stmt {
        let if_offset = self.expect("IF");
        let cond = self.parse_test();
        self.expect("COLON");
        let body = self.parse_suite();
        let mut elifs: Vec<(usize, Expr, Vec<Stmt>)> = Vec::new();
        while self.is("ELIF") {
            let elif_offset = self.expect("ELIF");
            let cond = self.parse_test();
            self.expect("COLON");
            let body = self.parse_suite();
            elifs.push((elif_offset, cond, body));
        }
        let mut tail: Option<Vec<Stmt>> = None;
        if self.is("ELSE") {
            self.expect("ELSE");
            self.expect("COLON");
            tail = Some(self.parse_suite());
        }
        // each elif is the sole statement in the else block of the one before it
        for (off, cond, then) in elifs.into_iter().rev() {
            tail = Some(vec![Stmt::If {
                elif: true,
                off,
                cond,
                then,
                other: tail,
            }]);
        }
        Stmt::If {
            elif: false,
            off: if_offset,
            cond,
            then: body,
            other: tail,
        }
    }

    // for_stmt = FOR IDENTIFIER IN expr ':' suite
    fn parse_for_statement(&mut self) -> Stmt {
        let off = self.expect("FOR");
        let vars = self.parse_for_loop_variables();
        self.expect("IN");
        let collection = self.parse_expr();
        self.expect("COLON");
        let body = self.parse_suite();
        Stmt::For {
            off,
            vars,
            collection,
            body,
        }
    }

    // def_stmt = DEF IDENTIFIER optional_type_parameters '(' arguments ')' ['->' TypeExpr] ':' suite
    fn parse_def_statement(&mut self) -> Stmt {
        let off = self.expect("DEF");
        let id = self.parse_ident();
        let type_params = self.parse_optional_type_parameters();
        self.expect("LPAREN");
        let params = self.parse_parameters(true);
        self.expect("RPAREN");
        let ret = self.maybe_parse_type_annotation_after("RARROW");
        self.expect("COLON");
        let body = self.parse_suite();
        Stmt::Def {
            off,
            id,
            type_params,
            params,
            ret,
            body,
        }
    }

    fn parse_parameters(&mut self, def_statement: bool) -> Vec<Param> {
        let mut has_param = false;
        let mut list = Vec::new();
        while !self.is("RPAREN") && !self.is("COLON") && !self.is("EOF") {
            if has_param {
                self.expect("COMMA");
                // The list may end with a comma.
                if self.is("RPAREN") {
                    break;
                }
            }
            let param = self.parse_parameter(def_statement);
            has_param = true;
            list.push(param);
        }
        list
    }

    // suite is typically what follows a colon (e.g. after def or for).
    fn parse_suite(&mut self) -> Vec<Stmt> {
        let mut list = Vec::new();
        if self.is("DOC_COMMENT_TRAILING") {
            self.next_token();
        }
        if self.is("NEWLINE") {
            self.expect("NEWLINE");
            self.maybe_parse_doc_comment_block();
            if !self.is("INDENT") {
                let start = self.start();
                self.report_error(start, u("expected an indented block"));
                return list;
            }
            self.expect("INDENT");
            while !self.is("OUTDENT") && !self.is("EOF") {
                self.parse_statement(&mut list);
                // On the final iteration we may meet a doc comment block that is to be attached to
                // the (dedented) assignment after the end of the suite.
                self.maybe_parse_doc_comment_block();
            }
            self.expect_and_recover("OUTDENT");
        } else {
            self.parse_simple_statement(&mut list);
        }
        list
    }

    fn parse_return_statement(&mut self) -> Stmt {
        let off = self.expect("RETURN");
        let mut result = None;
        if !STATEMENT_TERMINATOR_SET.contains(&self.kind()) {
            result = Some(self.parse_expr());
        }
        Stmt::Return { off, result }
    }
}

/// `Identifier.isValid`.
pub fn is_valid(name: &[u16]) -> bool {
    !name.is_empty()
        && name.iter().enumerate().all(|(i, &c)| {
            (b'a' as u16..=b'z' as u16).contains(&c)
                || (b'A' as u16..=b'Z' as u16).contains(&c)
                || (i > 0 && (b'0' as u16..=b'9' as u16).contains(&c))
                || c == b'_' as u16
        })
}

/// The negated value of an int literal, narrowed as `Parser.narrowNumberType` does.
fn negate(value: &Num) -> Num {
    match value {
        Num::Int(i) => narrow(-(*i as i64)),
        Num::Long(l) => {
            // `BigInteger.valueOf(l).negate()`, then narrowed by bit length: -2^31 is an int.
            let v = -(*l as i128);
            let bits = bit_length(v);
            if bits >= 64 {
                Num::Big(v.to_string())
            } else if bits >= 32 {
                Num::Long(v as i64)
            } else {
                Num::Int(v as i32)
            }
        }
        Num::Big(b) => {
            // Magnitude of at least 2^63 (or a negative one from an earlier minus).
            if let Some(positive) = b.strip_prefix('-') {
                Num::Big(positive.to_string())
            } else if b == "9223372036854775808" {
                // exactly 2^63 negates to Long.MIN_VALUE (63 bits); more stays big
                Num::Long(i64::MIN)
            } else {
                Num::Big(format!("-{b}"))
            }
        }
    }
}

fn narrow(v: i64) -> Num {
    if let Ok(i) = i32::try_from(v) {
        Num::Int(i)
    } else {
        Num::Long(v)
    }
}

/// `BigInteger.bitLength()`.
fn bit_length(v: i128) -> u32 {
    let m = if v < 0 { !v } else { v };
    128 - m.leading_zeros()
}
