//! Statements, declarations, classes, imports and exports (`pp$8` in acorn.js).
use super::node::{F, N};
use super::tokens::Tt;
use super::{
    Bind, DestructuringErrors as DE, ForInit, Label, Parser, PrivateNames, R,
    SCOPE_CLASS_FIELD_INIT, SCOPE_CLASS_STATIC_BLOCK, SCOPE_SIMPLE_CATCH, SCOPE_SUPER, TokVal,
    function_flags, has_line_break, is_identifier_char, is_identifier_start,
};
use std::collections::HashSet;
use std::rc::Rc;

pub(crate) type Exports = HashSet<Rc<str>>;

const FUNC_STATEMENT: u32 = 1;
const FUNC_HANGING_STATEMENT: u32 = 2;
const FUNC_NULLABLE_ID: u32 = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClassMode {
    Expression,
    Declaration,
    /// `isStatement === "nullableID"` (`export default class {}`)
    DeclarationNullableId,
}

fn is_high_surrogate_start(c: i32) -> bool {
    c > 0xd7ff && c < 0xdc00
}

fn check_key_name(node: &N, name: &str) -> bool {
    if node.flag("computed") {
        return false;
    }
    let Some(key) = node.node("key") else {
        return false;
    };
    (key.is("Identifier") && key.name().as_deref() == Some(name))
        || (key.is("Literal") && key.lit_str().as_deref() == Some(name))
}

/// The name an export is known by: an identifier's name or a string literal's value.
fn export_name(node: &N) -> Rc<str> {
    if node.is("Identifier") {
        node.name().unwrap_or_else(|| Rc::from("undefined"))
    } else {
        node.lit_str().unwrap_or_else(|| Rc::from("undefined"))
    }
}

/// `lone surrogate` test of acorn's `loneSurrogate` regexp.
fn has_lone_surrogate(units: &[u16]) -> bool {
    let mut i = 0;
    while i < units.len() {
        let u = units[i];
        if (0xD800..0xDC00).contains(&u) {
            if i + 1 < units.len() && (0xDC00..0xE000).contains(&units[i + 1]) {
                i += 2;
                continue;
            }
            return true;
        }
        if (0xDC00..0xE000).contains(&u) {
            return true;
        }
        i += 1;
    }
    false
}

impl Parser {
    // ### Statement parsing

    /// Parse a program. Reads any number of statements and wraps them in a Program node;
    /// when `node` is an existing `Program`, the statements are appended to its body.
    pub fn parse_top_level(&mut self, node: N) -> R<N> {
        let mut exports: Exports = HashSet::new();
        if !node.has("body") {
            node.set("body", F::List(Vec::new()));
        }
        while self.ty != Tt::Eof {
            let stmt = self.parse_statement(None, true, Some(&mut exports))?;
            node.list_push("body", Some(stmt));
        }
        if self.in_module
            && let Some((name, id)) = self.undefined_exports.first()
        {
            let (name, start) = (name.clone(), id.start());
            return self.raise_recoverable(start, &format!("Export '{name}' is not defined"));
        }
        let body = node.list("body");
        self.adapt_directive_prologue(&body);
        self.next(false)?;
        node.set_str(
            "sourceType",
            if self.opts.module { "module" } else { "script" },
        );
        Ok(self.finish_node(&node, "Program"))
    }

    pub fn is_let(&self, context: Option<&str>) -> bool {
        if self.ev < 6 || !self.is_contextual("let") {
            return false;
        }
        let next = self.skip_white_space(self.pos);
        let mut next_ch = self.ch(next);
        // For ambiguous cases, determine if a LexicalDeclaration (or only a Statement) is allowed
        // here. If context is not empty then only a Statement is allowed. However, `let [` is an
        // explicit negative lookahead for ExpressionStatement, so special-case it first.
        if next_ch == 91 || next_ch == 92 {
            return true;
        }
        if context.is_some() {
            return false;
        }
        if next_ch == 123 || is_high_surrogate_start(next_ch) {
            return true;
        }
        if is_identifier_start(next_ch, true) {
            let mut pos = next + 1;
            loop {
                next_ch = self.ch(pos);
                if !is_identifier_char(next_ch, true) {
                    break;
                }
                pos += 1;
            }
            if next_ch == 92 || is_high_surrogate_start(next_ch) {
                return true;
            }
            let ident = self.slice(next, pos);
            let is_in = ident == [105, 110]; // "in"
            let is_instanceof = ident == "instanceof".encode_utf16().collect::<Vec<u16>>();
            if !(is_in || is_instanceof) {
                return true;
            }
        }
        false
    }

    /// Check `async [no LineTerminator here] function`.
    pub fn is_async_function(&self) -> bool {
        if self.ev < 8 || !self.is_contextual("async") {
            return false;
        }
        let next = self.skip_white_space(self.pos);
        if has_line_break(self.slice(self.pos, next)) {
            return false;
        }
        let fun: Vec<u16> = "function".encode_utf16().collect();
        if self.slice(next, next + 8) != fun.as_slice() {
            return false;
        }
        if next + 8 == self.input.len() {
            return true;
        }
        let after = self.ch(next + 8);
        !(is_identifier_char(after, true) || is_high_surrogate_start(after))
    }

    fn is_using_keyword(&self, is_await_using: bool, is_for: bool) -> bool {
        if self.ev < 17 || !self.is_contextual(if is_await_using { "await" } else { "using" }) {
            return false;
        }
        let next = self.skip_white_space(self.pos);
        if has_line_break(self.slice(self.pos, next)) {
            return false;
        }
        if is_await_using {
            let await_end_pos = next + 5;
            let using: Vec<u16> = "using".encode_utf16().collect();
            if self.slice(next, await_end_pos) != using.as_slice()
                || await_end_pos == self.input.len()
                || is_identifier_char(self.ch(await_end_pos), true)
                || is_high_surrogate_start(self.ch(await_end_pos))
            {
                return false;
            }
            let after_using = self.skip_white_space(await_end_pos);
            if has_line_break(self.slice(await_end_pos, after_using)) {
                return false;
            }
        }
        if is_for {
            let of_end_pos = next + 2;
            if self.slice(next, of_end_pos) == [111, 102]
                && (of_end_pos == self.input.len()
                    || (!is_identifier_char(self.ch(of_end_pos), true)
                        && !is_high_surrogate_start(self.ch(of_end_pos))))
            {
                return false;
            }
        }
        let ch = self.ch(next);
        is_identifier_start(ch, true) || ch == 92
    }

    fn is_await_using(&self, is_for: bool) -> bool {
        self.is_using_keyword(true, is_for)
    }

    fn is_using(&self, is_for: bool) -> bool {
        self.is_using_keyword(false, is_for)
    }

    /// Parse a single statement.
    ///
    /// If expecting a statement and finding a slash operator, parse a regular expression
    /// literal. This is to handle cases like `if (foo) /blah/.exec(foo)`, where looking at the
    /// previous token does not help.
    pub fn parse_statement(
        &mut self,
        context: Option<&str>,
        top_level: bool,
        exports: Option<&mut Exports>,
    ) -> R<N> {
        let mut starttype = self.ty;
        let node = self.start_node();
        let mut kind: Option<Rc<str>> = None;

        if self.is_let(context) {
            starttype = Tt::Var;
            kind = Some(Rc::from("let"));
        }

        // Most types of statements are recognized by the keyword they start with. Many are
        // trivial to parse, some require a bit of complexity.
        match starttype {
            Tt::Break | Tt::Continue => {
                let kw = starttype.keyword().unwrap_or("break");
                self.parse_break_continue_statement(node, kw)
            }
            Tt::Debugger => self.parse_debugger_statement(node),
            Tt::Do => self.parse_do_statement(node),
            Tt::For => self.parse_for_statement(node),
            Tt::Function => {
                // Function as sole body of either an if statement or a labeled statement works,
                // but not when it is part of a labeled statement that is the sole body of an if
                // statement.
                if let Some(c) = context
                    && (self.strict || (c != "if" && c != "label"))
                    && self.ev >= 6
                {
                    return self.unexpected(None);
                }
                self.parse_function_statement(node, false, context.is_none())
            }
            Tt::Class => {
                if context.is_some() {
                    return self.unexpected(None);
                }
                self.parse_class(node, ClassMode::Declaration)
            }
            Tt::If => self.parse_if_statement(node),
            Tt::Return => self.parse_return_statement(node),
            Tt::Switch => self.parse_switch_statement(node),
            Tt::Throw => self.parse_throw_statement(node),
            Tt::Try => self.parse_try_statement(node),
            Tt::Const | Tt::Var => {
                let kind = kind.unwrap_or_else(|| self.value_str());
                if context.is_some() && &*kind != "var" {
                    return self.unexpected(None);
                }
                self.parse_var_statement(node, &kind, false)
            }
            Tt::While => self.parse_while_statement(node),
            Tt::With => self.parse_with_statement(node),
            Tt::BraceL => self.parse_block(true, Some(node), false),
            Tt::Semi => self.parse_empty_statement(node),
            Tt::Export | Tt::Import => {
                if self.ev > 10 && starttype == Tt::Import {
                    let next = self.skip_white_space(self.pos);
                    let next_ch = self.ch(next);
                    if next_ch == 40 || next_ch == 46 {
                        // '(' or '.'
                        let e = self.parse_expression(ForInit::No, None)?;
                        return self.parse_expression_statement(node, e);
                    }
                }

                if !self.opts.allow_import_export_everywhere {
                    if !top_level {
                        return self.raise(
                            self.start,
                            "'import' and 'export' may only appear at the top level",
                        );
                    }
                    if !self.in_module {
                        return self.raise(
                            self.start,
                            "'import' and 'export' may appear only with 'sourceType: module'",
                        );
                    }
                }
                if starttype == Tt::Import {
                    self.parse_import(node)
                } else {
                    self.parse_export(node, exports)
                }
            }
            // If the statement does not start with a statement keyword or a brace, it's an
            // ExpressionStatement or LabeledStatement. We simply start parsing an expression, and
            // afterwards, if the next token is a colon and the expression was a simple Identifier
            // node, we switch to interpreting it as a label.
            _ => {
                if self.is_async_function() {
                    if context.is_some() {
                        return self.unexpected(None);
                    }
                    self.next(false)?;
                    return self.parse_function_statement(node, true, context.is_none());
                }

                let using_kind = if self.is_await_using(false) {
                    Some("await using")
                } else if self.is_using(false) {
                    Some("using")
                } else {
                    None
                };
                if let Some(using_kind) = using_kind {
                    if top_level && !self.opts.module {
                        return self.raise(
                            self.start,
                            "Using declaration cannot appear in the top level when source type is `script`",
                        );
                    }
                    if using_kind == "await using" {
                        if !self.can_await() {
                            return self.raise(
                                self.start,
                                "Await using cannot appear outside of async function",
                            );
                        }
                        self.next(false)?;
                    }
                    self.next(false)?;
                    self.parse_var(&node, false, using_kind, false)?;
                    self.semicolon()?;
                    return Ok(self.finish_node(&node, "VariableDeclaration"));
                }

                let maybe_name = self.value.clone();
                let expr = self.parse_expression(ForInit::No, None)?;
                if starttype == Tt::Name && expr.is("Identifier") && self.eat(Tt::Colon)? {
                    let name = match maybe_name {
                        TokVal::Str(s) => s,
                        _ => Rc::from(""),
                    };
                    self.parse_labeled_statement(node, name, expr, context)
                } else {
                    self.parse_expression_statement(node, expr)
                }
            }
        }
    }

    fn parse_break_continue_statement(&mut self, node: N, keyword: &'static str) -> R<N> {
        let is_break = keyword == "break";
        self.next(false)?;
        if self.eat(Tt::Semi)? || self.insert_semicolon() {
            node.set("label", F::Null);
        } else if self.ty != Tt::Name {
            return self.unexpected(None);
        } else {
            let l = self.parse_ident(false)?;
            node.set_node("label", &l);
            self.semicolon()?;
        }

        // Verify that there is an actual destination to break or continue to.
        let label = node.node("label");
        let mut i = 0;
        while i < self.labels.len() {
            let lab = &self.labels[i];
            let matches = match &label {
                None => true,
                Some(l) => lab.name.is_some() && lab.name == l.name(),
            };
            if matches {
                if lab.kind.is_some() && (is_break || lab.kind == Some("loop")) {
                    break;
                }
                if label.is_some() && is_break {
                    break;
                }
            }
            i += 1;
        }
        if i == self.labels.len() {
            return self.raise(node.start(), &format!("Unsyntactic {keyword}"));
        }
        Ok(self.finish_node(
            &node,
            if is_break {
                "BreakStatement"
            } else {
                "ContinueStatement"
            },
        ))
    }

    fn parse_debugger_statement(&mut self, node: N) -> R<N> {
        self.next(false)?;
        self.semicolon()?;
        Ok(self.finish_node(&node, "DebuggerStatement"))
    }

    fn parse_do_statement(&mut self, node: N) -> R<N> {
        self.next(false)?;
        self.labels.push(Label {
            kind: Some("loop"),
            name: None,
            statement_start: None,
        });
        let body = self.parse_statement(Some("do"), false, None)?;
        node.set_node("body", &body);
        self.labels.pop();
        self.expect(Tt::While)?;
        let test = self.parse_paren_expression()?;
        node.set_node("test", &test);
        if self.ev >= 6 {
            self.eat(Tt::Semi)?;
        } else {
            self.semicolon()?;
        }
        Ok(self.finish_node(&node, "DoWhileStatement"))
    }

    /// Disambiguating between a `for` and a `for`/`in` or `for`/`of` loop is non-trivial.
    /// Basically, we have to parse the init `var` statement or expression, disallowing the `in`
    /// operator, and then check whether the next token is `in` or `of`. When there is no init part
    /// (semicolon immediately after the opening parenthesis), it is a regular `for` loop.
    fn parse_for_statement(&mut self, node: N) -> R<N> {
        self.next(false)?;
        let await_at: i64 = if self.ev >= 9 && self.can_await() && self.eat_contextual("await")? {
            self.last_tok_start as i64
        } else {
            -1
        };
        self.labels.push(Label {
            kind: Some("loop"),
            name: None,
            statement_start: None,
        });
        self.enter_scope(0);
        self.expect(Tt::ParenL)?;
        if self.ty == Tt::Semi {
            if await_at > -1 {
                return self.unexpected(Some(await_at as usize));
            }
            return self.parse_for(node, None);
        }
        let is_let = self.is_let(None);
        if self.ty == Tt::Var || self.ty == Tt::Const || is_let {
            let init = self.start_node();
            let kind: Rc<str> = if is_let {
                Rc::from("let")
            } else {
                self.value_str()
            };
            self.next(false)?;
            self.parse_var(&init, true, &kind, false)?;
            self.finish_node(&init, "VariableDeclaration");
            return self.parse_for_after_init(node, init, await_at);
        }
        let starts_with_let = self.is_contextual("let");
        let mut is_for_of = false;

        let using_kind = if self.is_using(true) {
            Some("using")
        } else if self.is_await_using(true) {
            Some("await using")
        } else {
            None
        };
        if let Some(using_kind) = using_kind {
            let init = self.start_node();
            self.next(false)?;
            if using_kind == "await using" {
                self.next(false)?;
            }
            self.parse_var(&init, true, using_kind, false)?;
            self.finish_node(&init, "VariableDeclaration");
            return self.parse_for_after_init(node, init, await_at);
        }
        let contains_esc = self.contains_esc;
        let mut re = DE::new();
        let init_pos = self.start;
        let init = if await_at > -1 {
            self.parse_expr_subscripts(Some(&mut re), ForInit::Await)?
        } else {
            self.parse_expression(ForInit::Yes, Some(&mut re))?
        };
        if self.ty == Tt::In || {
            is_for_of = self.ev >= 6 && self.is_contextual("of");
            is_for_of
        } {
            if await_at > -1 {
                // implies `ecmaVersion >= 9` (see declaration of awaitAt)
                if self.ty == Tt::In {
                    return self.unexpected(Some(await_at as usize));
                }
                node.set_bool("await", true);
            } else if is_for_of && self.ev >= 8 {
                if init.start() == init_pos
                    && !contains_esc
                    && init.is("Identifier")
                    && init.name().as_deref() == Some("async")
                {
                    return self.unexpected(None);
                } else if self.ev >= 9 {
                    node.set_bool("await", false);
                }
            }
            if starts_with_let && is_for_of {
                return self.raise(
                    init.start(),
                    "The left-hand side of a for-of loop may not start with 'let'.",
                );
            }
            self.to_assignable(&init, false, Some(&re))?;
            self.check_lval_pattern(&init, Bind::None, None)?;
            return self.parse_for_in(node, init);
        } else {
            self.check_expression_errors(Some(&re), true)?;
        }
        if await_at > -1 {
            return self.unexpected(Some(await_at as usize));
        }
        self.parse_for(node, Some(init))
    }

    /// Helper method to parse for loop after variable initialization.
    fn parse_for_after_init(&mut self, node: N, init: N, await_at: i64) -> R<N> {
        if (self.ty == Tt::In || (self.ev >= 6 && self.is_contextual("of")))
            && init.list_len("declarations") == 1
        {
            if self.ev >= 9 {
                if self.ty == Tt::In {
                    if await_at > -1 {
                        return self.unexpected(Some(await_at as usize));
                    }
                } else {
                    node.set_bool("await", await_at > -1);
                }
            }
            return self.parse_for_in(node, init);
        }
        if await_at > -1 {
            return self.unexpected(Some(await_at as usize));
        }
        self.parse_for(node, Some(init))
    }

    fn parse_function_statement(
        &mut self,
        node: N,
        is_async: bool,
        declaration_position: bool,
    ) -> R<N> {
        self.next(false)?;
        self.parse_function(
            node,
            FUNC_STATEMENT
                | if declaration_position {
                    0
                } else {
                    FUNC_HANGING_STATEMENT
                },
            false,
            is_async,
            ForInit::No,
        )
    }

    fn parse_if_statement(&mut self, node: N) -> R<N> {
        self.next(false)?;
        let test = self.parse_paren_expression()?;
        node.set_node("test", &test);
        // allow function declarations in branches, but only in non-strict mode
        let cons = self.parse_statement(Some("if"), false, None)?;
        node.set_node("consequent", &cons);
        if self.eat(Tt::Else)? {
            let alt = self.parse_statement(Some("if"), false, None)?;
            node.set_node("alternate", &alt);
        } else {
            node.set("alternate", F::Null);
        }
        Ok(self.finish_node(&node, "IfStatement"))
    }

    fn parse_return_statement(&mut self, node: N) -> R<N> {
        if !self.in_function() && !self.opts.allow_return_outside_function {
            return self.raise(self.start, "'return' outside of function");
        }
        self.next(false)?;

        // In `return` (and `break`/`continue`), the keywords with optional arguments, we eagerly
        // look for a semicolon or the possibility to insert one.
        if self.eat(Tt::Semi)? || self.insert_semicolon() {
            node.set("argument", F::Null);
        } else {
            let a = self.parse_expression(ForInit::No, None)?;
            node.set_node("argument", &a);
            self.semicolon()?;
        }
        Ok(self.finish_node(&node, "ReturnStatement"))
    }

    fn parse_switch_statement(&mut self, node: N) -> R<N> {
        self.next(false)?;
        let d = self.parse_paren_expression()?;
        node.set_node("discriminant", &d);
        node.set("cases", F::List(Vec::new()));
        self.expect(Tt::BraceL)?;
        self.labels.push(Label {
            kind: Some("switch"),
            name: None,
            statement_start: None,
        });
        self.enter_scope(0);

        // Statements under must be grouped (by label) in SwitchCase nodes. `cur` is used to keep
        // the node that we are currently adding statements to.
        let mut cur: Option<N> = None;
        let mut saw_default = false;
        while self.ty != Tt::BraceR {
            if self.ty == Tt::Case || self.ty == Tt::Default {
                let is_case = self.ty == Tt::Case;
                if let Some(c) = &cur {
                    self.finish_node(c, "SwitchCase");
                }
                let c = self.start_node();
                node.list_push("cases", Some(c.clone()));
                c.set("consequent", F::List(Vec::new()));
                cur = Some(c.clone());
                self.next(false)?;
                if is_case {
                    let t = self.parse_expression(ForInit::No, None)?;
                    c.set_node("test", &t);
                } else {
                    if saw_default {
                        return self
                            .raise_recoverable(self.last_tok_start, "Multiple default clauses");
                    }
                    saw_default = true;
                    c.set("test", F::Null);
                }
                self.expect(Tt::Colon)?;
            } else {
                let Some(c) = &cur else {
                    return self.unexpected(None);
                };
                let s = self.parse_statement(None, false, None)?;
                c.list_push("consequent", Some(s));
            }
        }
        self.exit_scope();
        if let Some(c) = &cur {
            self.finish_node(c, "SwitchCase");
        }
        self.next(false)?; // Closing brace
        self.labels.pop();
        Ok(self.finish_node(&node, "SwitchStatement"))
    }

    fn parse_throw_statement(&mut self, node: N) -> R<N> {
        self.next(false)?;
        if has_line_break(self.slice(self.last_tok_end, self.start)) {
            return self.raise(self.last_tok_end, "Illegal newline after throw");
        }
        let a = self.parse_expression(ForInit::No, None)?;
        node.set_node("argument", &a);
        self.semicolon()?;
        Ok(self.finish_node(&node, "ThrowStatement"))
    }

    fn parse_catch_clause_param(&mut self) -> R<N> {
        let param = self.parse_binding_atom()?;
        let simple = param.is("Identifier");
        self.enter_scope(if simple { SCOPE_SIMPLE_CATCH } else { 0 });
        self.check_lval_pattern(
            &param,
            if simple {
                Bind::SimpleCatch
            } else {
                Bind::Lexical
            },
            None,
        )?;
        self.expect(Tt::ParenR)?;
        Ok(param)
    }

    fn parse_try_statement(&mut self, node: N) -> R<N> {
        self.next(false)?;
        let block = self.parse_block(true, None, false)?;
        node.set_node("block", &block);
        node.set("handler", F::Null);
        if self.ty == Tt::Catch {
            let clause = self.start_node();
            self.next(false)?;
            if self.eat(Tt::ParenL)? {
                let p = self.parse_catch_clause_param()?;
                clause.set_node("param", &p);
            } else {
                if self.ev < 10 {
                    return self.unexpected(None);
                }
                clause.set("param", F::Null);
                self.enter_scope(0);
            }
            let body = self.parse_block(false, None, false)?;
            clause.set_node("body", &body);
            self.exit_scope();
            let h = self.finish_node(&clause, "CatchClause");
            node.set_node("handler", &h);
        }
        if self.eat(Tt::Finally)? {
            let f = self.parse_block(true, None, false)?;
            node.set_node("finalizer", &f);
        } else {
            node.set("finalizer", F::Null);
        }
        if node.is_nullish("handler") && node.is_nullish("finalizer") {
            return self.raise(node.start(), "Missing catch or finally clause");
        }
        Ok(self.finish_node(&node, "TryStatement"))
    }

    fn parse_var_statement(
        &mut self,
        node: N,
        kind: &str,
        allow_missing_initializer: bool,
    ) -> R<N> {
        self.next(false)?;
        self.parse_var(&node, false, kind, allow_missing_initializer)?;
        self.semicolon()?;
        Ok(self.finish_node(&node, "VariableDeclaration"))
    }

    fn parse_while_statement(&mut self, node: N) -> R<N> {
        self.next(false)?;
        let t = self.parse_paren_expression()?;
        node.set_node("test", &t);
        self.labels.push(Label {
            kind: Some("loop"),
            name: None,
            statement_start: None,
        });
        let b = self.parse_statement(Some("while"), false, None)?;
        node.set_node("body", &b);
        self.labels.pop();
        Ok(self.finish_node(&node, "WhileStatement"))
    }

    fn parse_with_statement(&mut self, node: N) -> R<N> {
        if self.strict {
            return self.raise(self.start, "'with' in strict mode");
        }
        self.next(false)?;
        let o = self.parse_paren_expression()?;
        node.set_node("object", &o);
        let b = self.parse_statement(Some("with"), false, None)?;
        node.set_node("body", &b);
        Ok(self.finish_node(&node, "WithStatement"))
    }

    fn parse_empty_statement(&mut self, node: N) -> R<N> {
        self.next(false)?;
        Ok(self.finish_node(&node, "EmptyStatement"))
    }

    fn parse_labeled_statement(
        &mut self,
        node: N,
        maybe_name: Rc<str>,
        expr: N,
        context: Option<&str>,
    ) -> R<N> {
        for label in &self.labels {
            if label.name.as_deref() == Some(&*maybe_name) {
                return self.raise(
                    expr.start(),
                    &format!("Label '{maybe_name}' is already declared"),
                );
            }
        }
        let kind = if self.ty.is_loop() {
            Some("loop")
        } else if self.ty == Tt::Switch {
            Some("switch")
        } else {
            None
        };
        let mut i = self.labels.len();
        while i > 0 {
            i -= 1;
            if self.labels[i].statement_start == Some(node.start()) {
                // Update information about previous labels on this node
                self.labels[i].statement_start = Some(self.start);
                self.labels[i].kind = kind;
            } else {
                break;
            }
        }
        self.labels.push(Label {
            kind,
            name: Some(maybe_name),
            statement_start: Some(self.start),
        });
        let ctx: String = match context {
            Some(c) => {
                if c.contains("label") {
                    c.to_string()
                } else {
                    format!("{c}label")
                }
            }
            None => "label".to_string(),
        };
        let body = self.parse_statement(Some(&ctx), false, None)?;
        node.set_node("body", &body);
        self.labels.pop();
        node.set_node("label", &expr);
        Ok(self.finish_node(&node, "LabeledStatement"))
    }

    fn parse_expression_statement(&mut self, node: N, expr: N) -> R<N> {
        node.set_node("expression", &expr);
        self.semicolon()?;
        Ok(self.finish_node(&node, "ExpressionStatement"))
    }

    /// Parse a semicolon-enclosed block of statements, handling `"use strict"` declarations when
    /// `exit_strict` is set (used for function bodies).
    pub fn parse_block(
        &mut self,
        create_new_lexical_scope: bool,
        node: Option<N>,
        exit_strict: bool,
    ) -> R<N> {
        let node = match node {
            Some(n) => n,
            None => self.start_node(),
        };
        node.set("body", F::List(Vec::new()));
        self.expect(Tt::BraceL)?;
        if create_new_lexical_scope {
            self.enter_scope(0);
        }
        while self.ty != Tt::BraceR {
            let stmt = self.parse_statement(None, false, None)?;
            node.list_push("body", Some(stmt));
        }
        if exit_strict {
            self.strict = false;
        }
        self.next(false)?;
        if create_new_lexical_scope {
            self.exit_scope();
        }
        Ok(self.finish_node(&node, "BlockStatement"))
    }

    /// Parse a regular `for` loop. The disambiguation code in `parseStatement` will already have
    /// parsed the init statement or expression.
    fn parse_for(&mut self, node: N, init: Option<N>) -> R<N> {
        node.set_opt("init", init);
        self.expect(Tt::Semi)?;
        if self.ty == Tt::Semi {
            node.set("test", F::Null);
        } else {
            let t = self.parse_expression(ForInit::No, None)?;
            node.set_node("test", &t);
        }
        self.expect(Tt::Semi)?;
        if self.ty == Tt::ParenR {
            node.set("update", F::Null);
        } else {
            let u = self.parse_expression(ForInit::No, None)?;
            node.set_node("update", &u);
        }
        self.expect(Tt::ParenR)?;
        let b = self.parse_statement(Some("for"), false, None)?;
        node.set_node("body", &b);
        self.exit_scope();
        self.labels.pop();
        Ok(self.finish_node(&node, "ForStatement"))
    }

    /// Parse a `for`/`in` and `for`/`of` loop, which are almost same from parser's perspective.
    fn parse_for_in(&mut self, node: N, init: N) -> R<N> {
        let is_for_in = self.ty == Tt::In;
        self.next(false)?;

        if init.is("VariableDeclaration")
            && let Some(d0) = init.list_get("declarations", 0)
            && !d0.is_nullish("init")
            && (!is_for_in
                || self.ev < 8
                || self.strict
                || init.str("kind").as_deref() != Some("var")
                || !d0.node("id").is_some_and(|id| id.is("Identifier")))
        {
            return self.raise(
                init.start(),
                &format!(
                    "{} loop variable declaration may not have an initializer",
                    if is_for_in { "for-in" } else { "for-of" }
                ),
            );
        }
        node.set_node("left", &init);
        let right = if is_for_in {
            self.parse_expression(ForInit::No, None)?
        } else {
            self.parse_maybe_assign(ForInit::No, None)?
        };
        node.set_node("right", &right);
        self.expect(Tt::ParenR)?;
        let b = self.parse_statement(Some("for"), false, None)?;
        node.set_node("body", &b);
        self.exit_scope();
        self.labels.pop();
        Ok(self.finish_node(
            &node,
            if is_for_in {
                "ForInStatement"
            } else {
                "ForOfStatement"
            },
        ))
    }

    /// Parse a list of variable declarations.
    pub fn parse_var(
        &mut self,
        node: &N,
        is_for: bool,
        kind: &str,
        allow_missing_initializer: bool,
    ) -> R<N> {
        node.set("declarations", F::List(Vec::new()));
        node.set_str("kind", kind);
        loop {
            let decl = self.start_node();
            self.parse_var_id(&decl, kind)?;
            if self.eat(Tt::Eq)? {
                let i =
                    self.parse_maybe_assign(if is_for { ForInit::Yes } else { ForInit::No }, None)?;
                decl.set_node("init", &i);
            } else if !allow_missing_initializer
                && kind == "const"
                && !(self.ty == Tt::In || (self.ev >= 6 && self.is_contextual("of")))
            {
                return self.unexpected(None);
            } else if !allow_missing_initializer
                && (kind == "using" || kind == "await using")
                && self.ev >= 17
                && self.ty != Tt::In
                && !self.is_contextual("of")
            {
                return self.raise(
                    self.last_tok_end,
                    &format!("Missing initializer in {kind} declaration"),
                );
            } else if !allow_missing_initializer
                && !decl.node("id").is_some_and(|id| id.is("Identifier"))
                && !(is_for && (self.ty == Tt::In || self.is_contextual("of")))
            {
                return self.raise(
                    self.last_tok_end,
                    "Complex binding patterns require an initialization value",
                );
            } else {
                decl.set("init", F::Null);
            }
            let d = self.finish_node(&decl, "VariableDeclarator");
            node.list_push("declarations", Some(d));
            if !self.eat(Tt::Comma)? {
                break;
            }
        }
        Ok(node.clone())
    }

    fn parse_var_id(&mut self, decl: &N, kind: &str) -> R<()> {
        let id = if kind == "using" || kind == "await using" {
            self.parse_ident(false)?
        } else {
            self.parse_binding_atom()?
        };
        decl.set_node("id", &id);
        self.check_lval_pattern(
            &id,
            if kind == "var" {
                Bind::Var
            } else {
                Bind::Lexical
            },
            None,
        )
    }

    /// Parse a function declaration or literal (depending on the `statement & FUNC_STATEMENT`).
    pub fn parse_function(
        &mut self,
        node: N,
        statement: u32,
        _allow_expression_body: bool,
        is_async: bool,
        _for_init: ForInit,
    ) -> R<N> {
        self.init_function(&node);
        if self.ev >= 9 || (self.ev >= 6 && !is_async) {
            if self.ty == Tt::Star && statement & FUNC_HANGING_STATEMENT != 0 {
                return self.unexpected(None);
            }
            let g = self.eat(Tt::Star)?;
            node.set_bool("generator", g);
        }
        if self.ev >= 8 {
            node.set_bool("async", is_async);
        }

        if statement & FUNC_STATEMENT != 0 {
            if statement & FUNC_NULLABLE_ID != 0 && self.ty != Tt::Name {
                node.set("id", F::Null);
            } else {
                let id = self.parse_ident(false)?;
                node.set_node("id", &id);
            }
            if let Some(id) = node.node("id")
                && statement & FUNC_HANGING_STATEMENT == 0
            {
                // If it is a regular function declaration in sloppy mode, then it is subject to
                // Annex B semantics (BIND_FUNCTION). Otherwise, the binding mode depends on
                // properties of the current scope (see treatFunctionsAsVar).
                let bt = if self.strict || node.flag("generator") || node.flag("async") {
                    if self.treat_functions_as_var() {
                        Bind::Var
                    } else {
                        Bind::Lexical
                    }
                } else {
                    Bind::Function
                };
                self.check_lval_simple(&id, bt, None)?;
            }
        }

        let old_yield_pos = self.yield_pos;
        let old_await_pos = self.await_pos;
        let old_await_ident_pos = self.await_ident_pos;
        self.yield_pos = 0;
        self.await_pos = 0;
        self.await_ident_pos = 0;
        self.enter_scope(function_flags(node.flag("async"), node.flag("generator")));

        if statement & FUNC_STATEMENT == 0 {
            if self.ty == Tt::Name {
                let id = self.parse_ident(false)?;
                node.set_node("id", &id);
            } else {
                node.set("id", F::Null);
            }
        }

        self.parse_function_params(&node)?;
        self.parse_function_body(&node, false, false, _for_init)?;

        self.yield_pos = old_yield_pos;
        self.await_pos = old_await_pos;
        self.await_ident_pos = old_await_ident_pos;
        Ok(self.finish_node(
            &node,
            if statement & FUNC_STATEMENT != 0 {
                "FunctionDeclaration"
            } else {
                "FunctionExpression"
            },
        ))
    }

    fn parse_function_params(&mut self, node: &N) -> R<()> {
        self.expect(Tt::ParenL)?;
        let params = self.parse_binding_list(Tt::ParenR, false, self.ev >= 8)?;
        node.set("params", F::List(params));
        self.check_yield_await_in_default_params()
    }

    /// Parse a class declaration or literal (depending on the `mode`).
    pub fn parse_class(&mut self, node: N, mode: ClassMode) -> R<N> {
        self.next(false)?;

        // ecma-262 14.6 Class Definitions: A class definition is always strict mode code.
        let old_strict = self.strict;
        self.strict = true;

        self.parse_class_id(&node, mode)?;
        self.parse_class_super(&node)?;
        let private_name_map = self.enter_class_body();
        let class_body = self.start_node();
        let mut had_constructor = false;
        class_body.set("body", F::List(Vec::new()));
        self.expect(Tt::BraceL)?;
        while self.ty != Tt::BraceR {
            let element = self.parse_class_element(!node.is_nullish("superClass"))?;
            if let Some(element) = element {
                class_body.list_push("body", Some(element.clone()));
                if element.is("MethodDefinition")
                    && element.str("kind").as_deref() == Some("constructor")
                {
                    if had_constructor {
                        return self.raise_recoverable(
                            element.start(),
                            "Duplicate constructor in the same class",
                        );
                    }
                    had_constructor = true;
                } else if let Some(key) = element.node("key")
                    && key.is("PrivateIdentifier")
                    && self.is_private_name_conflicted(private_name_map, &element)
                {
                    return self.raise_recoverable(
                        key.start(),
                        &format!(
                            "Identifier '#{}' has already been declared",
                            key.name().unwrap_or_else(|| Rc::from(""))
                        ),
                    );
                }
            }
        }
        self.strict = old_strict;
        self.next(false)?;
        let cb = self.finish_node(&class_body, "ClassBody");
        node.set_node("body", &cb);
        self.exit_class_body()?;
        Ok(self.finish_node(
            &node,
            if mode == ClassMode::Expression {
                "ClassExpression"
            } else {
                "ClassDeclaration"
            },
        ))
    }

    fn parse_class_element(&mut self, constructor_allows_super: bool) -> R<Option<N>> {
        if self.eat(Tt::Semi)? {
            return Ok(None);
        }

        let ecma = self.ev;
        let node = self.start_node();
        let mut key_name: Option<Rc<str>> = None;
        let mut is_generator = false;
        let mut is_async = false;
        let mut kind: Rc<str> = Rc::from("method");
        let mut is_static = false;

        if self.eat_contextual("static")? {
            // Parse static init block
            if ecma >= 13 && self.eat(Tt::BraceL)? {
                self.parse_class_static_block(&node)?;
                return Ok(Some(node));
            }
            if self.is_class_element_name_start() || self.ty == Tt::Star {
                is_static = true;
            } else {
                key_name = Some(Rc::from("static"));
            }
        }
        node.set_bool("static", is_static);
        if key_name.is_none() && ecma >= 8 && self.eat_contextual("async")? {
            if (self.is_class_element_name_start() || self.ty == Tt::Star)
                && !self.can_insert_semicolon()
            {
                is_async = true;
            } else {
                key_name = Some(Rc::from("async"));
            }
        }
        if key_name.is_none() && (ecma >= 9 || !is_async) && self.eat(Tt::Star)? {
            is_generator = true;
        }
        if key_name.is_none() && !is_async && !is_generator {
            let last_value = self.value_str();
            if self.eat_contextual("get")? || self.eat_contextual("set")? {
                if self.is_class_element_name_start() {
                    kind = last_value;
                } else {
                    key_name = Some(last_value);
                }
            }
        }

        // Parse element name
        if let Some(key_name) = key_name {
            // 'async', 'get', 'set', or 'static' were not a keyword contextually. The last token is
            // any of those. Make it the element name.
            node.set_bool("computed", false);
            let key = self.start_node_at(self.last_tok_start, self.last_tok_start_loc);
            key.set("name", F::Str(key_name));
            self.finish_node(&key, "Identifier");
            node.set_node("key", &key);
        } else {
            self.parse_class_element_name(&node)?;
        }

        // Parse element value
        if ecma < 13 || self.ty == Tt::ParenL || &*kind != "method" || is_generator || is_async {
            let is_constructor = !node.flag("static") && check_key_name(&node, "constructor");
            let allows_direct_super = is_constructor && constructor_allows_super;
            // Couldn't move this check into the 'parseClassMethod' method for backward compatibility.
            if is_constructor && &*kind != "method" {
                let ks = node.node("key").map_or(0, |k| k.start());
                return self.raise(ks, "Constructor can't have get/set modifier");
            }
            node.set(
                "kind",
                F::Str(if is_constructor {
                    Rc::from("constructor")
                } else {
                    kind
                }),
            );
            self.parse_class_method(&node, is_generator, is_async, allows_direct_super)?;
        } else {
            self.parse_class_field(&node)?;
        }

        Ok(Some(node))
    }

    fn is_class_element_name_start(&self) -> bool {
        matches!(
            self.ty,
            Tt::Name | Tt::PrivateId | Tt::Num | Tt::String | Tt::BracketL
        ) || self.ty.is_keyword()
    }

    fn parse_class_element_name(&mut self, element: &N) -> R<()> {
        if self.ty == Tt::PrivateId {
            if self.value_is("constructor") {
                return self.raise(
                    self.start,
                    "Classes can't have an element named '#constructor'",
                );
            }
            element.set_bool("computed", false);
            let k = self.parse_private_ident()?;
            element.set_node("key", &k);
        } else {
            self.parse_property_name(element)?;
        }
        Ok(())
    }

    fn parse_class_method(
        &mut self,
        method: &N,
        is_generator: bool,
        is_async: bool,
        allows_direct_super: bool,
    ) -> R<N> {
        // Check key and flags
        let key_start = method.node("key").map_or(0, |k| k.start());
        let kind = method.str("kind").unwrap_or_else(|| Rc::from(""));
        if &*kind == "constructor" {
            if is_generator {
                return self.raise(key_start, "Constructor can't be a generator");
            }
            if is_async {
                return self.raise(key_start, "Constructor can't be an async method");
            }
        } else if method.flag("static") && check_key_name(method, "prototype") {
            return self.raise(
                key_start,
                "Classes may not have a static property named prototype",
            );
        }

        // Parse value
        let value = self.parse_method(is_generator, is_async, allows_direct_super)?;
        method.set_node("value", &value);

        // Check value
        if &*kind == "get" && value.list_len("params") != 0 {
            return self.raise_recoverable(value.start(), "getter should have no params");
        }
        if &*kind == "set" && value.list_len("params") != 1 {
            return self.raise_recoverable(value.start(), "setter should have exactly one param");
        }
        if &*kind == "set"
            && let Some(p) = value.list_get("params", 0)
            && p.is("RestElement")
        {
            return self.raise_recoverable(p.start(), "Setter cannot use rest params");
        }

        Ok(self.finish_node(method, "MethodDefinition"))
    }

    fn parse_class_field(&mut self, field: &N) -> R<N> {
        let key_start = field.node("key").map_or(0, |k| k.start());
        if check_key_name(field, "constructor") {
            return self.raise(key_start, "Classes can't have a field named 'constructor'");
        } else if field.flag("static") && check_key_name(field, "prototype") {
            return self.raise(
                key_start,
                "Classes can't have a static field named 'prototype'",
            );
        }

        if self.eat(Tt::Eq)? {
            // To raise SyntaxError if 'arguments' exists in the initializer.
            self.enter_scope(SCOPE_CLASS_FIELD_INIT | SCOPE_SUPER);
            let v = self.parse_maybe_assign(ForInit::No, None)?;
            field.set_node("value", &v);
            self.exit_scope();
        } else {
            field.set("value", F::Null);
        }
        self.semicolon()?;

        Ok(self.finish_node(field, "PropertyDefinition"))
    }

    fn parse_class_static_block(&mut self, node: &N) -> R<N> {
        node.set("body", F::List(Vec::new()));

        let old_labels = std::mem::take(&mut self.labels);
        self.enter_scope(SCOPE_CLASS_STATIC_BLOCK | SCOPE_SUPER);
        while self.ty != Tt::BraceR {
            let stmt = self.parse_statement(None, false, None)?;
            node.list_push("body", Some(stmt));
        }
        self.next(false)?;
        self.exit_scope();
        self.labels = old_labels;

        Ok(self.finish_node(node, "StaticBlock"))
    }

    fn parse_class_id(&mut self, node: &N, mode: ClassMode) -> R<()> {
        if self.ty == Tt::Name {
            let id = self.parse_ident(false)?;
            node.set_node("id", &id);
            if mode != ClassMode::Expression {
                self.check_lval_simple(&id, Bind::Lexical, None)?;
            }
        } else {
            if mode == ClassMode::Declaration {
                return self.unexpected(None);
            }
            node.set("id", F::Null);
        }
        Ok(())
    }

    fn parse_class_super(&mut self, node: &N) -> R<()> {
        if self.eat(Tt::Extends)? {
            let s = self.parse_expr_subscripts(None, ForInit::No)?;
            node.set_node("superClass", &s);
        } else {
            node.set("superClass", F::Null);
        }
        Ok(())
    }

    /// Returns the index of the class's entry in the private name stack.
    fn enter_class_body(&mut self) -> usize {
        self.private_name_stack.push(PrivateNames {
            declared: Vec::new(),
            used: Vec::new(),
        });
        self.private_name_stack.len() - 1
    }

    fn exit_class_body(&mut self) -> R<()> {
        let Some(top) = self.private_name_stack.pop() else {
            return Ok(());
        };
        if !self.opts.check_private_fields {
            return Ok(());
        }
        for id in top.used {
            let name = id.name().unwrap_or_else(|| Rc::from(""));
            if !top.declared.iter().any(|(n, _)| *n == name) {
                if let Some(parent) = self.private_name_stack.last_mut() {
                    parent.used.push(id);
                } else {
                    return self.raise_recoverable(
                        id.start(),
                        &format!("Private field '#{name}' must be declared in an enclosing class"),
                    );
                }
            }
        }
        Ok(())
    }

    fn is_private_name_conflicted(&mut self, idx: usize, element: &N) -> bool {
        let name = element
            .node("key")
            .and_then(|k| k.name())
            .unwrap_or_else(|| Rc::from(""));
        let curr = self.private_name_stack[idx]
            .declared
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| *v);

        let mut next: &'static str = "true";
        if element.is("MethodDefinition") {
            let kind = element.str("kind");
            let is_static = element.flag("static");
            match kind.as_deref() {
                Some("get") => next = if is_static { "sget" } else { "iget" },
                Some("set") => next = if is_static { "sset" } else { "iset" },
                _ => {}
            }
        }

        let set = |p: &mut Parser, v: &'static str| {
            let declared = &mut p.private_name_stack[idx].declared;
            if let Some(slot) = declared.iter_mut().find(|(n, _)| *n == name) {
                slot.1 = v;
            } else {
                declared.push((name.clone(), v));
            }
        };
        // `class { get #a(){}; static set #a(_){} }` is also conflict.
        if matches!(
            (curr, next),
            (Some("iget"), "iset")
                | (Some("iset"), "iget")
                | (Some("sget"), "sset")
                | (Some("sset"), "sget")
        ) {
            set(self, "true");
            false
        } else if curr.is_none() {
            set(self, next);
            false
        } else {
            true
        }
    }

    // Parses module export declaration.

    fn parse_export_all_declaration(&mut self, node: N, exports: Option<&mut Exports>) -> R<N> {
        if self.ev >= 11 {
            if self.eat_contextual("as")? {
                let e = self.parse_module_export_name()?;
                node.set_node("exported", &e);
                self.check_export(exports, &export_name(&e), self.last_tok_start)?;
            } else {
                node.set("exported", F::Null);
            }
        }
        self.expect_contextual("from")?;
        if self.ty != Tt::String {
            return self.unexpected(None);
        }
        let s = self.parse_expr_atom(None, ForInit::No, false)?;
        node.set_node("source", &s);
        if self.ev >= 16 {
            let a = self.parse_with_clause()?;
            node.set("attributes", F::List(a));
        }
        self.semicolon()?;
        Ok(self.finish_node(&node, "ExportAllDeclaration"))
    }

    fn parse_export(&mut self, node: N, mut exports: Option<&mut Exports>) -> R<N> {
        self.next(false)?;
        // export * from '...'
        if self.eat(Tt::Star)? {
            return self.parse_export_all_declaration(node, exports);
        }
        if self.eat(Tt::Default)? {
            // export default ...
            self.check_export(exports.as_deref_mut(), "default", self.last_tok_start)?;
            let d = self.parse_export_default_declaration()?;
            node.set_node("declaration", &d);
            return Ok(self.finish_node(&node, "ExportDefaultDeclaration"));
        }
        // export var|const|let|function|class ...
        if self.should_parse_export_statement() {
            let decl = self.parse_statement(None, false, None)?;
            node.set_node("declaration", &decl);
            if decl.is("VariableDeclaration") {
                self.check_variable_export(exports.as_deref_mut(), &decl.list("declarations"))?;
            } else if let Some(id) = decl.node("id") {
                self.check_export(exports.as_deref_mut(), &export_name(&id), id.start())?;
            }
            node.set("specifiers", F::List(Vec::new()));
            node.set("source", F::Null);
            if self.ev >= 16 {
                node.set("attributes", F::List(Vec::new()));
            }
        } else {
            // export { x, y as z } [from '...']
            node.set("declaration", F::Null);
            let specs = self.parse_export_specifiers(exports)?;
            node.set("specifiers", F::List(specs.clone()));
            if self.eat_contextual("from")? {
                if self.ty != Tt::String {
                    return self.unexpected(None);
                }
                let s = self.parse_expr_atom(None, ForInit::No, false)?;
                node.set_node("source", &s);
                if self.ev >= 16 {
                    let a = self.parse_with_clause()?;
                    node.set("attributes", F::List(a));
                }
            } else {
                for spec in specs.iter().flatten() {
                    // check for keywords used as local names
                    let Some(local) = spec.node("local") else {
                        continue;
                    };
                    self.check_unreserved(&local)?;
                    // check if export is defined
                    self.check_local_export(&local);

                    if local.is("Literal") {
                        return self.raise(
                            local.start(),
                            "A string literal cannot be used as an exported binding without `from`.",
                        );
                    }
                }

                node.set("source", F::Null);
                if self.ev >= 16 {
                    node.set("attributes", F::List(Vec::new()));
                }
            }
            self.semicolon()?;
        }
        Ok(self.finish_node(&node, "ExportNamedDeclaration"))
    }

    fn parse_export_default_declaration(&mut self) -> R<N> {
        let mut is_async = false;
        if self.ty == Tt::Function || {
            is_async = self.is_async_function();
            is_async
        } {
            let f_node = self.start_node();
            self.next(false)?;
            if is_async {
                self.next(false)?;
            }
            self.parse_function(
                f_node,
                FUNC_STATEMENT | FUNC_NULLABLE_ID,
                false,
                is_async,
                ForInit::No,
            )
        } else if self.ty == Tt::Class {
            let c_node = self.start_node();
            self.parse_class(c_node, ClassMode::DeclarationNullableId)
        } else {
            let declaration = self.parse_maybe_assign(ForInit::No, None)?;
            self.semicolon()?;
            Ok(declaration)
        }
    }

    fn check_export(&self, exports: Option<&mut Exports>, name: &str, pos: usize) -> R<()> {
        let Some(exports) = exports else {
            return Ok(());
        };
        if exports.contains(name) {
            return self.raise_recoverable(pos, &format!("Duplicate export '{name}'"));
        }
        exports.insert(Rc::from(name));
        Ok(())
    }

    fn check_pattern_export(&self, mut exports: Option<&mut Exports>, pat: &N) -> R<()> {
        match pat.ty() {
            "Identifier" => {
                self.check_export(exports.as_deref_mut(), &export_name(pat), pat.start())?
            }
            "ObjectPattern" => {
                for prop in pat.list("properties").into_iter().flatten() {
                    self.check_pattern_export(exports.as_deref_mut(), &prop)?;
                }
            }
            "ArrayPattern" => {
                for elt in pat.list("elements").into_iter().flatten() {
                    self.check_pattern_export(exports.as_deref_mut(), &elt)?;
                }
            }
            "Property" => {
                if let Some(v) = pat.node("value") {
                    self.check_pattern_export(exports, &v)?;
                }
            }
            "AssignmentPattern" => {
                if let Some(v) = pat.node("left") {
                    self.check_pattern_export(exports, &v)?;
                }
            }
            "RestElement" => {
                if let Some(v) = pat.node("argument") {
                    self.check_pattern_export(exports, &v)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn check_variable_export(
        &self,
        mut exports: Option<&mut Exports>,
        decls: &[Option<N>],
    ) -> R<()> {
        if exports.is_none() {
            return Ok(());
        }
        for decl in decls.iter().flatten() {
            if let Some(id) = decl.node("id") {
                self.check_pattern_export(exports.as_deref_mut(), &id)?;
            }
        }
        Ok(())
    }

    fn should_parse_export_statement(&self) -> bool {
        matches!(self.ty, Tt::Var | Tt::Const | Tt::Class | Tt::Function)
            || self.is_let(None)
            || self.is_async_function()
    }

    // Parses a comma-separated list of module exports.

    fn parse_export_specifier(&mut self, exports: Option<&mut Exports>) -> R<N> {
        let node = self.start_node();
        let local = self.parse_module_export_name()?;
        node.set_node("local", &local);

        let exported = if self.eat_contextual("as")? {
            self.parse_module_export_name()?
        } else {
            local.clone()
        };
        node.set_node("exported", &exported);
        self.check_export(exports, &export_name(&exported), exported.start())?;

        Ok(self.finish_node(&node, "ExportSpecifier"))
    }

    fn parse_export_specifiers(&mut self, mut exports: Option<&mut Exports>) -> R<Vec<Option<N>>> {
        let mut nodes = Vec::new();
        let mut first = true;
        // export { x, y as z } [from '...']
        self.expect(Tt::BraceL)?;
        while !self.eat(Tt::BraceR)? {
            if !first {
                self.expect(Tt::Comma)?;
                if self.after_trailing_comma(Tt::BraceR, false)? {
                    break;
                }
            } else {
                first = false;
            }

            nodes.push(Some(self.parse_export_specifier(exports.as_deref_mut())?));
        }
        Ok(nodes)
    }

    // Parses import declaration.

    fn parse_import(&mut self, node: N) -> R<N> {
        self.next(false)?;

        // import '...'
        if self.ty == Tt::String {
            node.set("specifiers", F::List(Vec::new()));
            let s = self.parse_expr_atom(None, ForInit::No, false)?;
            node.set_node("source", &s);
        } else {
            let specs = self.parse_import_specifiers()?;
            node.set("specifiers", F::List(specs));
            self.expect_contextual("from")?;
            if self.ty == Tt::String {
                let s = self.parse_expr_atom(None, ForInit::No, false)?;
                node.set_node("source", &s);
            } else {
                return self.unexpected(None);
            }
        }
        if self.ev >= 16 {
            let a = self.parse_with_clause()?;
            node.set("attributes", F::List(a));
        }
        self.semicolon()?;
        Ok(self.finish_node(&node, "ImportDeclaration"))
    }

    // Parses a comma-separated list of module imports.

    fn parse_import_specifier(&mut self) -> R<N> {
        let node = self.start_node();
        let imported = self.parse_module_export_name()?;
        node.set_node("imported", &imported);

        if self.eat_contextual("as")? {
            let l = self.parse_ident(false)?;
            node.set_node("local", &l);
        } else {
            self.check_unreserved(&imported)?;
            node.set_node("local", &imported);
        }
        if let Some(l) = node.node("local") {
            self.check_lval_simple(&l, Bind::Lexical, None)?;
        }

        Ok(self.finish_node(&node, "ImportSpecifier"))
    }

    fn parse_import_default_specifier(&mut self) -> R<N> {
        // import defaultObj, { x, y as z } from '...'
        let node = self.start_node();
        let l = self.parse_ident(false)?;
        node.set_node("local", &l);
        self.check_lval_simple(&l, Bind::Lexical, None)?;
        Ok(self.finish_node(&node, "ImportDefaultSpecifier"))
    }

    fn parse_import_namespace_specifier(&mut self) -> R<N> {
        let node = self.start_node();
        self.next(false)?;
        self.expect_contextual("as")?;
        let l = self.parse_ident(false)?;
        node.set_node("local", &l);
        self.check_lval_simple(&l, Bind::Lexical, None)?;
        Ok(self.finish_node(&node, "ImportNamespaceSpecifier"))
    }

    fn parse_import_specifiers(&mut self) -> R<Vec<Option<N>>> {
        let mut nodes = Vec::new();
        let mut first = true;
        if self.ty == Tt::Name {
            nodes.push(Some(self.parse_import_default_specifier()?));
            if !self.eat(Tt::Comma)? {
                return Ok(nodes);
            }
        }
        if self.ty == Tt::Star {
            nodes.push(Some(self.parse_import_namespace_specifier()?));
            return Ok(nodes);
        }
        self.expect(Tt::BraceL)?;
        while !self.eat(Tt::BraceR)? {
            if !first {
                self.expect(Tt::Comma)?;
                if self.after_trailing_comma(Tt::BraceR, false)? {
                    break;
                }
            } else {
                first = false;
            }

            nodes.push(Some(self.parse_import_specifier()?));
        }
        Ok(nodes)
    }

    fn parse_with_clause(&mut self) -> R<Vec<Option<N>>> {
        let mut nodes = Vec::new();
        if !self.eat(Tt::With)? {
            return Ok(nodes);
        }
        self.expect(Tt::BraceL)?;
        let mut attribute_keys: HashSet<Rc<str>> = HashSet::new();
        let mut first = true;
        while !self.eat(Tt::BraceR)? {
            if !first {
                self.expect(Tt::Comma)?;
                if self.after_trailing_comma(Tt::BraceR, false)? {
                    break;
                }
            } else {
                first = false;
            }

            let attr = self.parse_import_attribute()?;
            let key = attr.node("key");
            let key_name: Rc<str> = match &key {
                Some(k) if k.is("Identifier") => k.name().unwrap_or_else(|| Rc::from("undefined")),
                Some(k) => k.lit_str().unwrap_or_else(|| Rc::from("undefined")),
                None => Rc::from("undefined"),
            };
            if attribute_keys.contains(&key_name) {
                return self.raise_recoverable(
                    key.map_or(0, |k| k.start()),
                    &format!("Duplicate attribute key '{key_name}'"),
                );
            }
            attribute_keys.insert(key_name);
            nodes.push(Some(attr));
        }
        Ok(nodes)
    }

    fn parse_import_attribute(&mut self) -> R<N> {
        let node = self.start_node();
        let key = if self.ty == Tt::String {
            self.parse_expr_atom(None, ForInit::No, false)?
        } else {
            self.parse_ident(self.allow_reserved != super::AllowReserved::Never)?
        };
        node.set_node("key", &key);
        self.expect(Tt::Colon)?;
        if self.ty != Tt::String {
            return self.unexpected(None);
        }
        let v = self.parse_expr_atom(None, ForInit::No, false)?;
        node.set_node("value", &v);
        Ok(self.finish_node(&node, "ImportAttribute"))
    }

    fn parse_module_export_name(&mut self) -> R<N> {
        if self.ev >= 13 && self.ty == Tt::String {
            let string_literal = self.parse_literal()?;
            if let Some(v) = string_literal.lit_str()
                && has_lone_surrogate(&crate::js::units(&v))
            {
                return self.raise(
                    string_literal.start(),
                    "An export name cannot include a lone surrogate.",
                );
            }
            return Ok(string_literal);
        }
        self.parse_ident(true)
    }

    /// Set `ExpressionStatement#directive` property for directive prologues.
    pub fn adapt_directive_prologue(&self, statements: &[Option<N>]) {
        for st in statements.iter().flatten() {
            if !self.is_directive_candidate(st) {
                break;
            }
            if let Some(expr) = st.node("expression")
                && let Some(raw) = expr.str("raw")
            {
                // `raw.slice(1, -1)`
                let units = crate::js::units(&raw);
                if units.len() >= 2 {
                    let d = crate::js::from_units(&units[1..units.len() - 1]);
                    st.set_str("directive", &d);
                } else {
                    st.set_str("directive", "");
                }
            }
        }
    }

    fn is_directive_candidate(&self, statement: &N) -> bool {
        if !(self.ev >= 5 && statement.is("ExpressionStatement")) {
            return false;
        }
        let Some(expr) = statement.node("expression") else {
            return false;
        };
        if !expr.is("Literal") {
            return false;
        }
        let is_string = {
            let n = expr.0.borrow();
            n.fields
                .iter()
                .any(|(k, v)| *k == "value" && matches!(v, F::Str(_)))
        };
        // Reject parenthesized strings.
        is_string && {
            let c = self.ch(statement.start());
            c == b'"' as i32 || c == b'\'' as i32
        }
    }
}
