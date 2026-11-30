//! Expression parsing (`pp$5` in acorn.js).
use super::node::{F, N, Pos};
use super::tokens::{Ctx, Tt};
use super::{
    AllowReserved, Bind, DestructuringErrors as DE, ForInit, Parser, R, SCOPE_ARROW,
    SCOPE_DIRECT_SUPER, SCOPE_SUPER, SCOPE_VAR, TokVal, function_flags, has_line_break, units_str,
};
use std::collections::HashSet;
use std::rc::Rc;

/// `propHash` of `parseObj`.
#[derive(Default)]
pub(crate) struct PropHash {
    proto: bool,
    /// ES5 only: `$name` -> (init, get, set)
    named: Vec<(String, [bool; 3])>,
}

fn is_local_variable_access(node: &N) -> bool {
    node.is("Identifier")
        || (node.is("ParenthesizedExpression")
            && node
                .node("expression")
                .is_some_and(|e| is_local_variable_access(&e)))
}

fn is_private_field_access(node: &N) -> bool {
    (node.is("MemberExpression")
        && node
            .node("property")
            .is_some_and(|p| p.is("PrivateIdentifier")))
        || (node.is("ChainExpression")
            && node
                .node("expression")
                .is_some_and(|e| is_private_field_access(&e)))
        || (node.is("ParenthesizedExpression")
            && node
                .node("expression")
                .is_some_and(|e| is_private_field_access(&e)))
}

/// `.replace(/\r\n?/g, "\n")`.
fn normalize_newlines(units: &[u16]) -> Vec<u16> {
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        if units[i] == 13 {
            out.push(10);
            if units.get(i + 1) == Some(&10) {
                i += 1;
            }
        } else {
            out.push(units[i]);
        }
        i += 1;
    }
    out
}

impl Parser {
    pub fn value_str(&self) -> Rc<str> {
        match &self.value {
            TokVal::Str(s) => s.clone(),
            _ => Rc::from(""),
        }
    }

    /// Check if property name clashes with already added. Object/class getters and setters are not
    /// allowed to clash, and in strict mode, init properties are also not allowed to be repeated.
    fn check_prop_clash(&self, prop: &N, prop_hash: &mut PropHash, re: Option<&mut DE>) -> R<()> {
        if self.ev >= 9 && prop.is("SpreadElement") {
            return Ok(());
        }
        if self.ev >= 6 && (prop.flag("computed") || prop.flag("method") || prop.flag("shorthand"))
        {
            return Ok(());
        }
        let Some(key) = prop.node("key") else {
            return Ok(());
        };
        let name: String = match key.ty() {
            "Identifier" => key.name().map(|n| n.to_string()).unwrap_or_default(),
            "Literal" => {
                // `String(key.value)`
                let node = key.0.borrow();
                match node.fields.iter().find(|(k, _)| *k == "value") {
                    Some((_, F::Str(s))) => s.to_string(),
                    Some((_, F::Num(n))) => crate::jsnum::number_to_string(*n),
                    Some((_, F::Bool(b))) => b.to_string(),
                    Some((_, F::Null)) => "null".to_string(),
                    Some((_, F::RegExp(p, f))) => format!("/{p}/{f}"),
                    Some((_, F::BigInt)) => {
                        key.str("bigint").map(|s| s.to_string()).unwrap_or_default()
                    }
                    _ => "undefined".to_string(),
                }
            }
            _ => return Ok(()),
        };
        let kind = prop.str("kind").unwrap_or_else(|| Rc::from(""));
        if self.ev >= 6 {
            if name == "__proto__" && &*kind == "init" {
                if prop_hash.proto {
                    if let Some(re) = re {
                        if re.double_proto < 0 {
                            re.double_proto = key.start() as i64;
                        }
                    } else {
                        return self
                            .raise_recoverable(key.start(), "Redefinition of __proto__ property");
                    }
                }
                prop_hash.proto = true;
            }
            return Ok(());
        }
        let name = format!("${name}");
        let kind_ix = match &*kind {
            "init" => 0,
            "get" => 1,
            _ => 2,
        };
        if let Some(slot) = prop_hash.named.iter_mut().find(|(n, _)| *n == name) {
            let other = &mut slot.1;
            let redefinition = if kind_ix == 0 {
                (self.strict && other[0]) || other[1] || other[2]
            } else {
                other[0] || other[kind_ix]
            };
            if redefinition {
                return self.raise_recoverable(key.start(), "Redefinition of property");
            }
            other[kind_ix] = true;
        } else {
            let mut other = [false; 3];
            other[kind_ix] = true;
            prop_hash.named.push((name, other));
        }
        Ok(())
    }

    // ### Expression parsing

    /// Parse a full expression. `for_init` forbids the `in` operator (in for loops); `re` stores
    /// the position of an `=` inside a shorthand property in contexts where both an object
    /// expression and an object pattern might appear.
    pub fn parse_expression(&mut self, for_init: ForInit, mut re: Option<&mut DE>) -> R<N> {
        let start_pos = self.start;
        let start_loc = self.start_loc;
        let expr = self.parse_maybe_assign(for_init, re.as_deref_mut())?;
        if self.ty == Tt::Comma {
            let node = self.start_node_at(start_pos, start_loc);
            let mut exprs = vec![Some(expr)];
            while self.eat(Tt::Comma)? {
                exprs.push(Some(self.parse_maybe_assign(for_init, re.as_deref_mut())?));
            }
            node.set("expressions", F::List(exprs));
            return Ok(self.finish_node(&node, "SequenceExpression"));
        }
        Ok(expr)
    }

    /// Parse an assignment expression. This includes applications of operators like `+=`.
    pub fn parse_maybe_assign(&mut self, for_init: ForInit, re: Option<&mut DE>) -> R<N> {
        if self.is_contextual("yield") {
            if self.in_generator() {
                return self.parse_yield(for_init);
            }
            // The tokenizer will assume an expression is allowed after `yield`, but this isn't
            // that kind of yield
            self.expr_allowed = false;
        }

        let mut own = DE::new();
        let own_flag = re.is_none();
        let mut old_paren_assign = -1;
        let mut old_trailing_comma = -1;
        let mut old_double_proto = -1;
        let re: &mut DE = match re {
            Some(r) => {
                old_paren_assign = r.parenthesized_assign;
                old_trailing_comma = r.trailing_comma;
                old_double_proto = r.double_proto;
                r.parenthesized_assign = -1;
                r.trailing_comma = -1;
                r
            }
            None => &mut own,
        };

        let start_pos = self.start;
        let start_loc = self.start_loc;
        if self.ty == Tt::ParenL || self.ty == Tt::Name {
            self.potential_arrow_at = self.start as i64;
            self.potential_arrow_in_for_await = for_init == ForInit::Await;
        }
        let left = self.parse_maybe_conditional(for_init, Some(&mut *re))?;
        if self.ty.is_assign() {
            let node = self.start_node_at(start_pos, start_loc);
            node.set("operator", F::Str(self.value_str()));
            if self.ty == Tt::Eq {
                self.to_assignable(&left, false, Some(&*re))?;
            }
            if !own_flag {
                re.parenthesized_assign = -1;
                re.trailing_comma = -1;
                re.double_proto = -1;
            }
            if re.shorthand_assign >= left.start() as i64 {
                re.shorthand_assign = -1; // reset because shorthand default was used correctly
            }
            if self.ty == Tt::Eq {
                self.check_lval_pattern(&left, Bind::None, None)?;
            } else {
                self.check_lval_simple(&left, Bind::None, None)?;
            }
            node.set_node("left", &left);
            self.next(false)?;
            let right = self.parse_maybe_assign(for_init, None)?;
            node.set_node("right", &right);
            if old_double_proto > -1 {
                re.double_proto = old_double_proto;
            }
            return Ok(self.finish_node(&node, "AssignmentExpression"));
        } else if own_flag {
            self.check_expression_errors(Some(&*re), true)?;
        }
        if old_paren_assign > -1 {
            re.parenthesized_assign = old_paren_assign;
        }
        if old_trailing_comma > -1 {
            re.trailing_comma = old_trailing_comma;
        }
        Ok(left)
    }

    /// Parse a ternary conditional (`?:`) operator.
    fn parse_maybe_conditional(&mut self, for_init: ForInit, mut re: Option<&mut DE>) -> R<N> {
        let start_pos = self.start;
        let start_loc = self.start_loc;
        let expr = self.parse_expr_ops(for_init, re.as_deref_mut())?;
        if self.check_expression_errors(re.as_deref(), false)? {
            return Ok(expr);
        }
        if self.eat(Tt::Question)? {
            let node = self.start_node_at(start_pos, start_loc);
            node.set_node("test", &expr);
            let consequent = self.parse_maybe_assign(ForInit::No, None)?;
            node.set_node("consequent", &consequent);
            self.expect(Tt::Colon)?;
            let alternate = self.parse_maybe_assign(for_init, None)?;
            node.set_node("alternate", &alternate);
            return Ok(self.finish_node(&node, "ConditionalExpression"));
        }
        Ok(expr)
    }

    /// Start the precedence parser.
    fn parse_expr_ops(&mut self, for_init: ForInit, mut re: Option<&mut DE>) -> R<N> {
        let start_pos = self.start;
        let start_loc = self.start_loc;
        let expr = self.parse_maybe_unary(re.as_deref_mut(), false, false, for_init)?;
        if self.check_expression_errors(re.as_deref(), false)? {
            return Ok(expr);
        }
        if expr.start() == start_pos && expr.is("ArrowFunctionExpression") {
            Ok(expr)
        } else {
            self.parse_expr_op(expr, start_pos, start_loc, -1, for_init)
        }
    }

    /// Parse binary operators with the operator precedence parsing algorithm. `left` is the
    /// left-hand side of the operator; `min_prec` stops at operators of lower precedence.
    fn parse_expr_op(
        &mut self,
        left: N,
        left_start_pos: usize,
        left_start_loc: Pos,
        min_prec: i32,
        for_init: ForInit,
    ) -> R<N> {
        let prec = self.ty.binop();
        if let Some(prec) = prec
            && (!for_init.on() || self.ty != Tt::In)
            && prec as i32 > min_prec
        {
            let logical = self.ty == Tt::LogicalOR || self.ty == Tt::LogicalAND;
            let coalesce = self.ty == Tt::Coalesce;
            // Handle the precedence of `tt.coalesce` as equal to the range of logical expressions.
            let prec = if coalesce {
                Tt::LogicalAND.binop().unwrap_or(2)
            } else {
                prec
            };
            let op = self.value_str();
            self.next(false)?;
            let start_pos = self.start;
            let start_loc = self.start_loc;
            let unary = self.parse_maybe_unary(None, false, false, for_init)?;
            let right = self.parse_expr_op(unary, start_pos, start_loc, prec as i32, for_init)?;
            let node = self.build_binary(
                left_start_pos,
                left_start_loc,
                left,
                right,
                &op,
                logical || coalesce,
            )?;
            if (logical && self.ty == Tt::Coalesce)
                || (coalesce && (self.ty == Tt::LogicalOR || self.ty == Tt::LogicalAND))
            {
                return self.raise_recoverable(
                    self.start,
                    "Logical expressions and coalesce expressions cannot be mixed. Wrap either by parentheses",
                );
            }
            return self.parse_expr_op(node, left_start_pos, left_start_loc, min_prec, for_init);
        }
        Ok(left)
    }

    fn build_binary(
        &mut self,
        start_pos: usize,
        start_loc: Pos,
        left: N,
        right: N,
        op: &str,
        logical: bool,
    ) -> R<N> {
        if right.is("PrivateIdentifier") {
            return self.raise(
                right.start(),
                "Private identifier can only be left side of binary expression",
            );
        }
        let node = self.start_node_at(start_pos, start_loc);
        node.set_node("left", &left);
        node.set_str("operator", op);
        node.set_node("right", &right);
        Ok(self.finish_node(
            &node,
            if logical {
                "LogicalExpression"
            } else {
                "BinaryExpression"
            },
        ))
    }

    /// Parse unary operators, both prefix and postfix.
    pub fn parse_maybe_unary(
        &mut self,
        mut re: Option<&mut DE>,
        mut saw_unary: bool,
        inc_dec: bool,
        for_init: ForInit,
    ) -> R<N> {
        let start_pos = self.start;
        let start_loc = self.start_loc;
        let mut expr;
        if self.is_contextual("await") && self.can_await() {
            expr = self.parse_await(for_init)?;
            saw_unary = true;
        } else if self.ty.prefix() {
            let node = self.start_node();
            let update = self.ty == Tt::IncDec;
            node.set("operator", F::Str(self.value_str()));
            node.set_bool("prefix", true);
            self.next(false)?;
            let arg = self.parse_maybe_unary(None, true, update, for_init)?;
            node.set_node("argument", &arg);
            self.check_expression_errors(re.as_deref(), true)?;
            let is_delete = node.str("operator").as_deref() == Some("delete");
            if update {
                self.check_lval_simple(&arg, Bind::None, None)?;
            } else if self.strict && is_delete && is_local_variable_access(&arg) {
                return self
                    .raise_recoverable(node.start(), "Deleting local variable in strict mode");
            } else if is_delete && is_private_field_access(&arg) {
                return self.raise_recoverable(node.start(), "Private fields can not be deleted");
            } else {
                saw_unary = true;
            }
            expr = self.finish_node(
                &node,
                if update {
                    "UpdateExpression"
                } else {
                    "UnaryExpression"
                },
            );
        } else if !saw_unary && self.ty == Tt::PrivateId {
            if (for_init.on() || self.private_name_stack.is_empty())
                && self.opts.check_private_fields
            {
                return self.unexpected(None);
            }
            expr = self.parse_private_ident()?;
            // only could be private fields in 'in', such as #x in obj
            if self.ty != Tt::In {
                return self.unexpected(None);
            }
        } else {
            expr = self.parse_expr_subscripts(re.as_deref_mut(), for_init)?;
            if self.check_expression_errors(re.as_deref(), false)? {
                return Ok(expr);
            }
            while self.ty.postfix() && !self.can_insert_semicolon() {
                let node = self.start_node_at(start_pos, start_loc);
                node.set("operator", F::Str(self.value_str()));
                node.set_bool("prefix", false);
                node.set_node("argument", &expr);
                self.check_lval_simple(&expr, Bind::None, None)?;
                self.next(false)?;
                expr = self.finish_node(&node, "UpdateExpression");
            }
        }

        if !inc_dec && self.eat(Tt::StarStar)? {
            if saw_unary {
                self.unexpected(Some(self.last_tok_start))
            } else {
                let right = self.parse_maybe_unary(None, false, false, for_init)?;
                self.build_binary(start_pos, start_loc, expr, right, "**", false)
            }
        } else {
            Ok(expr)
        }
    }

    /// Parse call, dot, and `[]`-subscript expressions.
    pub fn parse_expr_subscripts(&mut self, mut re: Option<&mut DE>, for_init: ForInit) -> R<N> {
        let start_pos = self.start;
        let start_loc = self.start_loc;
        let expr = self.parse_expr_atom(re.as_deref_mut(), for_init, false)?;
        if expr.is("ArrowFunctionExpression")
            && self.slice(self.last_tok_start, self.last_tok_end) != [b')' as u16]
        {
            return Ok(expr);
        }
        let result = self.parse_subscripts(expr, start_pos, start_loc, false, for_init)?;
        if let Some(re) = re
            && result.is("MemberExpression")
        {
            let rs = result.start() as i64;
            if re.parenthesized_assign >= rs {
                re.parenthesized_assign = -1;
            }
            if re.parenthesized_bind >= rs {
                re.parenthesized_bind = -1;
            }
            if re.trailing_comma >= rs {
                re.trailing_comma = -1;
            }
        }
        Ok(result)
    }

    pub fn parse_subscripts(
        &mut self,
        mut base: N,
        start_pos: usize,
        start_loc: Pos,
        no_calls: bool,
        for_init: ForInit,
    ) -> R<N> {
        let maybe_async_arrow = self.ev >= 8
            && base.is("Identifier")
            && base.name().as_deref() == Some("async")
            && self.last_tok_end == base.end()
            && !self.can_insert_semicolon()
            && base.end() - base.start() == 5
            && self.potential_arrow_at == base.start() as i64;
        let mut optional_chained = false;

        loop {
            let mut element = self.parse_subscript(
                &base,
                start_pos,
                start_loc,
                no_calls,
                maybe_async_arrow,
                optional_chained,
                for_init,
            )?;
            if element.flag("optional") {
                optional_chained = true;
            }
            if element.same(&base) || element.is("ArrowFunctionExpression") {
                if optional_chained {
                    let chain = self.start_node_at(start_pos, start_loc);
                    chain.set_node("expression", &element);
                    element = self.finish_node(&chain, "ChainExpression");
                }
                return Ok(element);
            }
            base = element;
        }
    }

    fn should_parse_async_arrow(&mut self) -> R<bool> {
        Ok(!self.can_insert_semicolon() && self.eat(Tt::Arrow)?)
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_subscript(
        &mut self,
        base: &N,
        start_pos: usize,
        start_loc: Pos,
        no_calls: bool,
        maybe_async_arrow: bool,
        optional_chained: bool,
        for_init: ForInit,
    ) -> R<N> {
        let optional_supported = self.ev >= 11;
        let optional = optional_supported && self.eat(Tt::QuestionDot)?;
        if no_calls && optional {
            return self.raise(
                self.last_tok_start,
                "Optional chaining cannot appear in the callee of new expressions",
            );
        }

        let computed = self.eat(Tt::BracketL)?;
        if computed
            || (optional && self.ty != Tt::ParenL && self.ty != Tt::BackQuote)
            || self.eat(Tt::Dot)?
        {
            let node = self.start_node_at(start_pos, start_loc);
            node.set_node("object", base);
            if computed {
                let p = self.parse_expression(ForInit::No, None)?;
                node.set_node("property", &p);
                self.expect(Tt::BracketR)?;
            } else if self.ty == Tt::PrivateId && !base.is("Super") {
                let p = self.parse_private_ident()?;
                node.set_node("property", &p);
            } else {
                let p = self.parse_ident(self.allow_reserved != AllowReserved::Never)?;
                node.set_node("property", &p);
            }
            node.set_bool("computed", computed);
            if optional_supported {
                node.set_bool("optional", optional);
            }
            return Ok(self.finish_node(&node, "MemberExpression"));
        } else if !no_calls && self.eat(Tt::ParenL)? {
            let mut re = DE::new();
            let old_yield_pos = self.yield_pos;
            let old_await_pos = self.await_pos;
            let old_await_ident_pos = self.await_ident_pos;
            self.yield_pos = 0;
            self.await_pos = 0;
            self.await_ident_pos = 0;
            let expr_list = self.parse_expr_list(Tt::ParenR, self.ev >= 8, false, Some(&mut re))?;
            if maybe_async_arrow && !optional && self.should_parse_async_arrow()? {
                self.check_pattern_errors(Some(&re), false)?;
                self.check_yield_await_in_default_params()?;
                if self.await_ident_pos > 0 {
                    return self.raise(
                        self.await_ident_pos,
                        "Cannot use 'await' as identifier inside an async function",
                    );
                }
                self.yield_pos = old_yield_pos;
                self.await_pos = old_await_pos;
                self.await_ident_pos = old_await_ident_pos;
                let n = self.start_node_at(start_pos, start_loc);
                return self.parse_arrow_expression(n, expr_list, true, for_init);
            }
            self.check_expression_errors(Some(&re), true)?;
            self.yield_pos = if old_yield_pos != 0 {
                old_yield_pos
            } else {
                self.yield_pos
            };
            self.await_pos = if old_await_pos != 0 {
                old_await_pos
            } else {
                self.await_pos
            };
            self.await_ident_pos = if old_await_ident_pos != 0 {
                old_await_ident_pos
            } else {
                self.await_ident_pos
            };
            let node = self.start_node_at(start_pos, start_loc);
            node.set_node("callee", base);
            node.set("arguments", F::List(expr_list));
            if optional_supported {
                node.set_bool("optional", optional);
            }
            return Ok(self.finish_node(&node, "CallExpression"));
        } else if self.ty == Tt::BackQuote {
            if optional || optional_chained {
                return self.raise(
                    self.start,
                    "Optional chaining cannot appear in the tag of tagged template expressions",
                );
            }
            let node = self.start_node_at(start_pos, start_loc);
            node.set_node("tag", base);
            let quasi = self.parse_template(true)?;
            node.set_node("quasi", &quasi);
            return Ok(self.finish_node(&node, "TaggedTemplateExpression"));
        }
        Ok(base.clone())
    }

    /// Parse an atomic expression: a single token that is an expression, an expression started by
    /// a keyword like `function` or `new`, or an expression wrapped in punctuation like `()`,
    /// `[]`, or `{}`.
    pub fn parse_expr_atom(
        &mut self,
        re: Option<&mut DE>,
        for_init: ForInit,
        for_new: bool,
    ) -> R<N> {
        // If a division operator appears in an expression position, the tokenizer got confused,
        // and we force it to read a regexp instead.
        if self.ty == Tt::Slash {
            self.read_regexp()?;
        }

        let can_be_arrow = self.potential_arrow_at == self.start as i64;
        match self.ty {
            Tt::Super => {
                if !self.allow_super() {
                    return self.raise(self.start, "'super' keyword outside a method");
                }
                let node = self.start_node();
                self.next(false)?;
                if self.ty == Tt::ParenL && !self.allow_direct_super() {
                    return self.raise(
                        node.start(),
                        "super() call outside constructor of a subclass",
                    );
                }
                // The `super` keyword can appear at below:
                // SuperProperty: super [ Expression ] | super . IdentifierName
                // SuperCall: super ( Arguments )
                if self.ty != Tt::Dot && self.ty != Tt::BracketL && self.ty != Tt::ParenL {
                    return self.unexpected(None);
                }
                Ok(self.finish_node(&node, "Super"))
            }
            Tt::This => {
                let node = self.start_node();
                self.next(false)?;
                Ok(self.finish_node(&node, "ThisExpression"))
            }
            Tt::Name => {
                let start_pos = self.start;
                let start_loc = self.start_loc;
                let contains_esc = self.contains_esc;
                let mut id = self.parse_ident(false)?;
                if self.ev >= 8
                    && !contains_esc
                    && id.name().as_deref() == Some("async")
                    && !self.can_insert_semicolon()
                    && self.eat(Tt::Function)?
                {
                    self.override_context(Ctx::FExpr);
                    let n = self.start_node_at(start_pos, start_loc);
                    return self.parse_function(n, 0, false, true, for_init);
                }
                if can_be_arrow && !self.can_insert_semicolon() {
                    if self.eat(Tt::Arrow)? {
                        let n = self.start_node_at(start_pos, start_loc);
                        return self.parse_arrow_expression(n, vec![Some(id)], false, for_init);
                    }
                    if self.ev >= 8
                        && id.name().as_deref() == Some("async")
                        && self.ty == Tt::Name
                        && !contains_esc
                        && (!self.potential_arrow_in_for_await
                            || !self.value_is("of")
                            || self.contains_esc)
                    {
                        id = self.parse_ident(false)?;
                        if self.can_insert_semicolon() || !self.eat(Tt::Arrow)? {
                            return self.unexpected(None);
                        }
                        let n = self.start_node_at(start_pos, start_loc);
                        return self.parse_arrow_expression(n, vec![Some(id)], true, for_init);
                    }
                }
                Ok(id)
            }
            Tt::Regexp => {
                let TokVal::Regex(rx) = self.value.clone() else {
                    return self.unexpected(None);
                };
                // `value` is `new RegExp(pattern, flags)`, or null when V8 refuses it (a pattern that
                // acorn accepts but V8 does not: nothing here checks the `\p{..}` names V8 knows)
                let compiles = !rx.v8_rejects
                    && !matches!(
                        crate::js_regex::Regex::new(&rx.pattern, &rx.flags),
                        Err(crate::js_regex::RegexError::Invalid)
                    );
                let value = if compiles {
                    F::RegExp(rx.pattern.clone(), rx.flags.clone())
                } else {
                    F::Null
                };
                let node = self.parse_literal_with(value, None)?;
                node.set("regex", F::RegexInfo(rx.pattern.clone(), rx.flags.clone()));
                Ok(node)
            }
            Tt::Num | Tt::String => self.parse_literal(),
            Tt::Null | Tt::True | Tt::False => {
                let node = self.start_node();
                node.set(
                    "value",
                    match self.ty {
                        Tt::Null => F::Null,
                        t => F::Bool(t == Tt::True),
                    },
                );
                node.set_str("raw", self.ty.keyword().unwrap_or(""));
                self.next(false)?;
                Ok(self.finish_node(&node, "Literal"))
            }
            Tt::ParenL => {
                let start = self.start;
                let expr = self.parse_paren_and_distinguish_expression(can_be_arrow, for_init)?;
                if let Some(re) = re {
                    if re.parenthesized_assign < 0 && !self.is_simple_assign_target(&expr) {
                        re.parenthesized_assign = start as i64;
                    }
                    if re.parenthesized_bind < 0 {
                        re.parenthesized_bind = start as i64;
                    }
                }
                Ok(expr)
            }
            Tt::BracketL => {
                let node = self.start_node();
                self.next(false)?;
                let elements = self.parse_expr_list(Tt::BracketR, true, true, re)?;
                node.set("elements", F::List(elements));
                Ok(self.finish_node(&node, "ArrayExpression"))
            }
            Tt::BraceL => {
                self.override_context(Ctx::BExpr);
                self.parse_obj(false, re)
            }
            Tt::Function => {
                let node = self.start_node();
                self.next(false)?;
                self.parse_function(node, 0, false, false, ForInit::No)
            }
            Tt::Class => {
                let n = self.start_node();
                self.parse_class(n, super::statement::ClassMode::Expression)
            }
            Tt::New => self.parse_new(),
            Tt::BackQuote => self.parse_template(false),
            Tt::Import => {
                if self.ev >= 11 {
                    self.parse_expr_import(for_new)
                } else {
                    self.unexpected(None)
                }
            }
            _ => self.unexpected(None),
        }
    }

    fn parse_expr_import(&mut self, for_new: bool) -> R<N> {
        let node = self.start_node();

        // Consume `import` as an identifier for `import.meta`. Because `this.parseIdent(true)`
        // doesn't check escape sequences, it needs the check of `this.containsEsc`.
        if self.contains_esc {
            return self.raise_recoverable(self.start, "Escape sequence in keyword import");
        }
        self.next(false)?;

        if self.ty == Tt::ParenL && !for_new {
            self.parse_dynamic_import(node)
        } else if self.ty == Tt::Dot {
            let meta = self.start_node_at(node.start(), node.loc_start().unwrap_or(self.start_loc));
            meta.set_str("name", "import");
            let meta = self.finish_node(&meta, "Identifier");
            node.set_node("meta", &meta);
            self.parse_import_meta(node)
        } else {
            self.unexpected(None)
        }
    }

    fn parse_dynamic_import(&mut self, node: N) -> R<N> {
        self.next(false)?; // skip `(`

        // Parse node.source.
        let source = self.parse_maybe_assign(ForInit::No, None)?;
        node.set_node("source", &source);

        if self.ev >= 16 {
            if !self.eat(Tt::ParenR)? {
                self.expect(Tt::Comma)?;
                if !self.after_trailing_comma(Tt::ParenR, false)? {
                    let o = self.parse_maybe_assign(ForInit::No, None)?;
                    node.set_node("options", &o);
                    if !self.eat(Tt::ParenR)? {
                        self.expect(Tt::Comma)?;
                        if !self.after_trailing_comma(Tt::ParenR, false)? {
                            return self.unexpected(None);
                        }
                    }
                } else {
                    node.set("options", F::Null);
                }
            } else {
                node.set("options", F::Null);
            }
        } else {
            // Verify ending.
            if !self.eat(Tt::ParenR)? {
                let error_pos = self.start;
                if self.eat(Tt::Comma)? && self.eat(Tt::ParenR)? {
                    return self
                        .raise_recoverable(error_pos, "Trailing comma is not allowed in import()");
                } else {
                    return self.unexpected(Some(error_pos));
                }
            }
        }

        Ok(self.finish_node(&node, "ImportExpression"))
    }

    fn parse_import_meta(&mut self, node: N) -> R<N> {
        self.next(false)?; // skip `.`

        let contains_esc = self.contains_esc;
        let prop = self.parse_ident(true)?;
        node.set_node("property", &prop);

        if prop.name().as_deref() != Some("meta") {
            return self.raise_recoverable(
                prop.start(),
                "The only valid meta property for import is 'import.meta'",
            );
        }
        if contains_esc {
            return self.raise_recoverable(
                node.start(),
                "'import.meta' must not contain escaped characters",
            );
        }
        if !self.opts.module && !self.opts.allow_import_export_everywhere {
            return self
                .raise_recoverable(node.start(), "Cannot use 'import.meta' outside a module");
        }

        Ok(self.finish_node(&node, "MetaProperty"))
    }

    /// `parseLiteral(this.value)` for a number or string token.
    pub fn parse_literal(&mut self) -> R<N> {
        let (value, bigint) = match &self.value {
            TokVal::Num(n) => (F::Num(*n), None),
            TokVal::Str(s) => (F::Str(s.clone()), None),
            TokVal::BigInt(b) => (F::BigInt, Some(b.clone())),
            _ => (F::Null, None),
        };
        self.parse_literal_with(value, bigint)
    }

    fn parse_literal_with(&mut self, value: F, bigint: Option<Rc<str>>) -> R<N> {
        let node = self.start_node();
        node.set("value", value);
        let raw = units_str(self.slice(self.start, self.end));
        node.set_str("raw", &raw);
        if raw.ends_with('n') {
            // `node.value != null ? node.value.toString() : raw.slice(0, -1).replace(/_/g, "")`
            let b = match bigint {
                Some(b) => b,
                None => Rc::from(raw[..raw.len() - 1].replace('_', "").as_str()),
            };
            node.set("bigint", F::Str(b));
        }
        self.next(false)?;
        Ok(self.finish_node(&node, "Literal"))
    }

    pub fn parse_paren_expression(&mut self) -> R<N> {
        self.expect(Tt::ParenL)?;
        let val = self.parse_expression(ForInit::No, None)?;
        self.expect(Tt::ParenR)?;
        Ok(val)
    }

    fn should_parse_arrow(&self) -> bool {
        !self.can_insert_semicolon()
    }

    fn parse_paren_and_distinguish_expression(
        &mut self,
        can_be_arrow: bool,
        for_init: ForInit,
    ) -> R<N> {
        let start_pos = self.start;
        let start_loc = self.start_loc;
        let val;
        let allow_trailing_comma = self.ev >= 8;
        if self.ev >= 6 {
            self.next(false)?;

            let inner_start_pos = self.start;
            let inner_start_loc = self.start_loc;
            let mut expr_list: Vec<Option<N>> = Vec::new();
            let mut first = true;
            let mut last_is_comma = false;
            let mut re = DE::new();
            let old_yield_pos = self.yield_pos;
            let old_await_pos = self.await_pos;
            let mut spread_start = 0usize;
            self.yield_pos = 0;
            self.await_pos = 0;
            // Do not save awaitIdentPos to allow checking awaits nested in parameters
            while self.ty != Tt::ParenR {
                if first {
                    first = false;
                } else {
                    self.expect(Tt::Comma)?;
                }
                if allow_trailing_comma && self.after_trailing_comma(Tt::ParenR, true)? {
                    last_is_comma = true;
                    break;
                } else if self.ty == Tt::Ellipsis {
                    spread_start = self.start;
                    let rest = self.parse_rest_binding()?;
                    expr_list.push(Some(rest));
                    if self.ty == Tt::Comma {
                        return self.raise_recoverable(
                            self.start,
                            "Comma is not permitted after the rest element",
                        );
                    }
                    break;
                } else {
                    let e = self.parse_maybe_assign(ForInit::No, Some(&mut re))?;
                    expr_list.push(Some(e));
                }
            }
            let inner_end_pos = self.last_tok_end;
            let inner_end_loc = self.last_tok_end_loc;
            self.expect(Tt::ParenR)?;

            if can_be_arrow && self.should_parse_arrow() && self.eat(Tt::Arrow)? {
                self.check_pattern_errors(Some(&re), false)?;
                self.check_yield_await_in_default_params()?;
                self.yield_pos = old_yield_pos;
                self.await_pos = old_await_pos;
                let n = self.start_node_at(start_pos, start_loc);
                return self.parse_arrow_expression(n, expr_list, false, for_init);
            }

            if expr_list.is_empty() || last_is_comma {
                return self.unexpected(Some(self.last_tok_start));
            }
            if spread_start != 0 {
                return self.unexpected(Some(spread_start));
            }
            self.check_expression_errors(Some(&re), true)?;
            self.yield_pos = if old_yield_pos != 0 {
                old_yield_pos
            } else {
                self.yield_pos
            };
            self.await_pos = if old_await_pos != 0 {
                old_await_pos
            } else {
                self.await_pos
            };

            if expr_list.len() > 1 {
                let v = self.start_node_at(inner_start_pos, inner_start_loc);
                v.set("expressions", F::List(expr_list));
                val = self.finish_node_at(&v, "SequenceExpression", inner_end_pos, inner_end_loc);
            } else {
                val = expr_list.remove(0).unwrap_or_else(|| self.start_node());
            }
        } else {
            val = self.parse_paren_expression()?;
        }

        if self.opts.preserve_parens {
            let par = self.start_node_at(start_pos, start_loc);
            par.set_node("expression", &val);
            Ok(self.finish_node(&par, "ParenthesizedExpression"))
        } else {
            Ok(val)
        }
    }

    /// New's precedence is slightly tricky. It must allow its argument to be a `[]` or dot
    /// subscript expression, but not a call, at least not without wrapping it in parentheses.
    fn parse_new(&mut self) -> R<N> {
        if self.contains_esc {
            return self.raise_recoverable(self.start, "Escape sequence in keyword new");
        }
        let node = self.start_node();
        self.next(false)?;
        if self.ev >= 6 && self.ty == Tt::Dot {
            let meta = self.start_node_at(node.start(), node.loc_start().unwrap_or(self.start_loc));
            meta.set_str("name", "new");
            let meta = self.finish_node(&meta, "Identifier");
            node.set_node("meta", &meta);
            self.next(false)?;
            let contains_esc = self.contains_esc;
            let prop = self.parse_ident(true)?;
            node.set_node("property", &prop);
            if prop.name().as_deref() != Some("target") {
                return self.raise_recoverable(
                    prop.start(),
                    "The only valid meta property for new is 'new.target'",
                );
            }
            if contains_esc {
                return self.raise_recoverable(
                    node.start(),
                    "'new.target' must not contain escaped characters",
                );
            }
            if !self.allow_new_dot_target() {
                return self.raise_recoverable(
                    node.start(),
                    "'new.target' can only be used in functions and class static block",
                );
            }
            return Ok(self.finish_node(&node, "MetaProperty"));
        }
        let start_pos = self.start;
        let start_loc = self.start_loc;
        let atom = self.parse_expr_atom(None, ForInit::No, true)?;
        let callee = self.parse_subscripts(atom, start_pos, start_loc, true, ForInit::No)?;
        node.set_node("callee", &callee);
        if self.eat(Tt::ParenL)? {
            let args = self.parse_expr_list(Tt::ParenR, self.ev >= 8, false, None)?;
            node.set("arguments", F::List(args));
        } else {
            node.set("arguments", F::List(Vec::new()));
        }
        Ok(self.finish_node(&node, "NewExpression"))
    }

    // Parse template expression.

    fn parse_template_element(&mut self, is_tagged: bool) -> R<N> {
        let elem = self.start_node();
        if self.ty == Tt::InvalidTemplate {
            if !is_tagged {
                return self.raise_recoverable(
                    self.start,
                    "Bad escape sequence in untagged template literal",
                );
            }
            let raw = normalize_newlines(&crate::js::units(&self.value_str()));
            elem.set(
                "value",
                F::Template(Rc::from(units_str(&raw).as_str()), None),
            );
        } else {
            let raw = normalize_newlines(self.slice(self.start, self.end));
            elem.set(
                "value",
                F::Template(Rc::from(units_str(&raw).as_str()), Some(self.value_str())),
            );
        }
        self.next(false)?;
        elem.set_bool("tail", self.ty == Tt::BackQuote);
        Ok(self.finish_node(&elem, "TemplateElement"))
    }

    pub fn parse_template(&mut self, is_tagged: bool) -> R<N> {
        let node = self.start_node();
        self.next(false)?;
        node.set("expressions", F::List(Vec::new()));
        let mut cur_elt = self.parse_template_element(is_tagged)?;
        node.set("quasis", F::List(vec![Some(cur_elt.clone())]));
        while !cur_elt.flag("tail") {
            if self.ty == Tt::Eof {
                return self.raise(self.pos, "Unterminated template literal");
            }
            self.expect(Tt::DollarBraceL)?;
            let e = self.parse_expression(ForInit::No, None)?;
            node.list_push("expressions", Some(e));
            self.expect(Tt::BraceR)?;
            cur_elt = self.parse_template_element(is_tagged)?;
            node.list_push("quasis", Some(cur_elt.clone()));
        }
        self.next(false)?;
        Ok(self.finish_node(&node, "TemplateLiteral"))
    }

    fn is_async_prop(&self, prop: &N) -> bool {
        !prop.flag("computed")
            && prop
                .node("key")
                .is_some_and(|k| k.is("Identifier") && k.name().as_deref() == Some("async"))
            && (self.ty == Tt::Name
                || self.ty == Tt::Num
                || self.ty == Tt::String
                || self.ty == Tt::BracketL
                || self.ty.is_keyword()
                || (self.ev >= 9 && self.ty == Tt::Star))
            && !has_line_break(self.slice(self.last_tok_end, self.start))
    }

    /// Parse an object literal or binding pattern.
    pub fn parse_obj(&mut self, is_pattern: bool, mut re: Option<&mut DE>) -> R<N> {
        let node = self.start_node();
        let mut first = true;
        let mut prop_hash = PropHash::default();
        node.set("properties", F::List(Vec::new()));
        self.next(false)?;
        while !self.eat(Tt::BraceR)? {
            if !first {
                self.expect(Tt::Comma)?;
                if self.ev >= 5 && self.after_trailing_comma(Tt::BraceR, false)? {
                    break;
                }
            } else {
                first = false;
            }

            let prop = self.parse_property(is_pattern, re.as_deref_mut())?;
            if !is_pattern {
                self.check_prop_clash(&prop, &mut prop_hash, re.as_deref_mut())?;
            }
            node.list_push("properties", Some(prop));
        }
        Ok(self.finish_node(
            &node,
            if is_pattern {
                "ObjectPattern"
            } else {
                "ObjectExpression"
            },
        ))
    }

    fn parse_property(&mut self, is_pattern: bool, mut re: Option<&mut DE>) -> R<N> {
        let prop = self.start_node();
        let mut is_generator = false;
        let is_async;
        let mut start_pos: Option<usize> = None;
        let mut start_loc: Option<Pos> = None;
        if self.ev >= 9 && self.eat(Tt::Ellipsis)? {
            if is_pattern {
                let arg = self.parse_ident(false)?;
                prop.set_node("argument", &arg);
                if self.ty == Tt::Comma {
                    return self.raise_recoverable(
                        self.start,
                        "Comma is not permitted after the rest element",
                    );
                }
                return Ok(self.finish_node(&prop, "RestElement"));
            }
            // Parse argument.
            let arg = self.parse_maybe_assign(ForInit::No, re.as_deref_mut())?;
            prop.set_node("argument", &arg);
            // To disallow trailing comma via `this.toAssignable()`.
            if self.ty == Tt::Comma
                && let Some(re) = re.as_deref_mut()
                && re.trailing_comma < 0
            {
                re.trailing_comma = self.start as i64;
            }
            // Finish
            return Ok(self.finish_node(&prop, "SpreadElement"));
        }
        if self.ev >= 6 {
            prop.set_bool("method", false);
            prop.set_bool("shorthand", false);
            if is_pattern || re.is_some() {
                start_pos = Some(self.start);
                start_loc = Some(self.start_loc);
            }
            if !is_pattern {
                is_generator = self.eat(Tt::Star)?;
            }
        }
        let contains_esc = self.contains_esc;
        self.parse_property_name(&prop)?;
        if !is_pattern
            && !contains_esc
            && self.ev >= 8
            && !is_generator
            && self.is_async_prop(&prop)
        {
            is_async = true;
            is_generator = self.ev >= 9 && self.eat(Tt::Star)?;
            self.parse_property_name(&prop)?;
        } else {
            is_async = false;
        }
        self.parse_property_value(
            &prop,
            is_pattern,
            is_generator,
            is_async,
            start_pos,
            start_loc,
            re,
            contains_esc,
        )?;
        Ok(self.finish_node(&prop, "Property"))
    }

    fn parse_getter_setter(&mut self, prop: &N) -> R<()> {
        let kind = prop
            .node("key")
            .and_then(|k| k.name())
            .unwrap_or_else(|| Rc::from(""));
        self.parse_property_name(prop)?;
        let value = self.parse_method(false, false, false)?;
        prop.set_node("value", &value);
        prop.set_str("kind", &kind);
        let param_count = if &*kind == "get" { 0 } else { 1 };
        if value.list_len("params") != param_count {
            let start = value.start();
            if &*kind == "get" {
                return self.raise_recoverable(start, "getter should have no params");
            } else {
                return self.raise_recoverable(start, "setter should have exactly one param");
            }
        } else if &*kind == "set"
            && let Some(p) = value.list_get("params", 0)
            && p.is("RestElement")
        {
            return self.raise_recoverable(p.start(), "Setter cannot use rest params");
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_property_value(
        &mut self,
        prop: &N,
        is_pattern: bool,
        is_generator: bool,
        is_async: bool,
        start_pos: Option<usize>,
        start_loc: Option<Pos>,
        re: Option<&mut DE>,
        contains_esc: bool,
    ) -> R<()> {
        if (is_generator || is_async) && self.ty == Tt::Colon {
            return self.unexpected(None);
        }

        let key = prop.node("key");
        let key_is_ident = key.as_ref().is_some_and(|k| k.is("Identifier"));
        let key_name = key.as_ref().and_then(|k| k.name());
        if self.eat(Tt::Colon)? {
            let v = if is_pattern {
                self.parse_maybe_default(self.start, self.start_loc, None)?
            } else {
                self.parse_maybe_assign(ForInit::No, re)?
            };
            prop.set_node("value", &v);
            prop.set_str("kind", "init");
        } else if self.ev >= 6 && self.ty == Tt::ParenL {
            if is_pattern {
                return self.unexpected(None);
            }
            prop.set_bool("method", true);
            let v = self.parse_method(is_generator, is_async, false)?;
            prop.set_node("value", &v);
            prop.set_str("kind", "init");
        } else if !is_pattern
            && !contains_esc
            && self.ev >= 5
            && !prop.flag("computed")
            && key_is_ident
            && matches!(key_name.as_deref(), Some("get") | Some("set"))
            && (self.ty != Tt::Comma && self.ty != Tt::BraceR && self.ty != Tt::Eq)
        {
            if is_generator || is_async {
                return self.unexpected(None);
            }
            self.parse_getter_setter(prop)?;
        } else if self.ev >= 6 && !prop.flag("computed") && key_is_ident {
            if is_generator || is_async {
                return self.unexpected(None);
            }
            let Some(key) = key else {
                return self.unexpected(None);
            };
            self.check_unreserved(&key)?;
            if key_name.as_deref() == Some("await") && self.await_ident_pos == 0 {
                self.await_ident_pos = start_pos.unwrap_or(0);
            }
            let (sp, sl) = (start_pos.unwrap_or(0), start_loc.unwrap_or_default());
            if is_pattern {
                let copy = self.copy_node(&key);
                let v = self.parse_maybe_default(sp, sl, Some(copy))?;
                prop.set_node("value", &v);
            } else if self.ty == Tt::Eq && re.is_some() {
                if let Some(re) = re
                    && re.shorthand_assign < 0
                {
                    re.shorthand_assign = self.start as i64;
                }
                let copy = self.copy_node(&key);
                let v = self.parse_maybe_default(sp, sl, Some(copy))?;
                prop.set_node("value", &v);
            } else {
                let copy = self.copy_node(&key);
                prop.set_node("value", &copy);
            }
            prop.set_str("kind", "init");
            prop.set_bool("shorthand", true);
        } else {
            return self.unexpected(None);
        }
        Ok(())
    }

    pub fn parse_property_name(&mut self, prop: &N) -> R<()> {
        if self.ev >= 6 {
            if self.eat(Tt::BracketL)? {
                prop.set_bool("computed", true);
                let k = self.parse_maybe_assign(ForInit::No, None)?;
                prop.set_node("key", &k);
                self.expect(Tt::BracketR)?;
                return Ok(());
            } else {
                prop.set_bool("computed", false);
            }
        }
        let k = if self.ty == Tt::Num || self.ty == Tt::String {
            self.parse_expr_atom(None, ForInit::No, false)?
        } else {
            self.parse_ident(self.allow_reserved != AllowReserved::Never)?
        };
        prop.set_node("key", &k);
        Ok(())
    }

    /// Initialize empty function node.
    pub fn init_function(&self, node: &N) {
        node.set("id", F::Null);
        if self.ev >= 6 {
            node.set_bool("generator", false);
            node.set_bool("expression", false);
        }
        if self.ev >= 8 {
            node.set_bool("async", false);
        }
    }

    /// Parse object or class method.
    pub fn parse_method(
        &mut self,
        is_generator: bool,
        is_async: bool,
        allow_direct_super: bool,
    ) -> R<N> {
        let node = self.start_node();
        let old_yield_pos = self.yield_pos;
        let old_await_pos = self.await_pos;
        let old_await_ident_pos = self.await_ident_pos;

        self.init_function(&node);
        if self.ev >= 6 {
            node.set_bool("generator", is_generator);
        }
        if self.ev >= 8 {
            node.set_bool("async", is_async);
        }

        self.yield_pos = 0;
        self.await_pos = 0;
        self.await_ident_pos = 0;
        self.enter_scope(
            function_flags(is_async, node.flag("generator"))
                | SCOPE_SUPER
                | if allow_direct_super {
                    SCOPE_DIRECT_SUPER
                } else {
                    0
                },
        );

        self.expect(Tt::ParenL)?;
        let params = self.parse_binding_list(Tt::ParenR, false, self.ev >= 8)?;
        node.set("params", F::List(params));
        self.check_yield_await_in_default_params()?;
        self.parse_function_body(&node, false, true, ForInit::No)?;

        self.yield_pos = old_yield_pos;
        self.await_pos = old_await_pos;
        self.await_ident_pos = old_await_ident_pos;
        Ok(self.finish_node(&node, "FunctionExpression"))
    }

    /// Parse arrow function expression with given parameters.
    pub fn parse_arrow_expression(
        &mut self,
        node: N,
        params: Vec<Option<N>>,
        is_async: bool,
        for_init: ForInit,
    ) -> R<N> {
        let old_yield_pos = self.yield_pos;
        let old_await_pos = self.await_pos;
        let old_await_ident_pos = self.await_ident_pos;

        self.enter_scope(function_flags(is_async, false) | SCOPE_ARROW);
        self.init_function(&node);
        if self.ev >= 8 {
            node.set_bool("async", is_async);
        }

        self.yield_pos = 0;
        self.await_pos = 0;
        self.await_ident_pos = 0;

        self.to_assignable_list(&params, true)?;
        node.set("params", F::List(params));
        self.parse_function_body(&node, true, false, for_init)?;

        self.yield_pos = old_yield_pos;
        self.await_pos = old_await_pos;
        self.await_ident_pos = old_await_ident_pos;
        Ok(self.finish_node(&node, "ArrowFunctionExpression"))
    }

    /// Parse function body and check parameters.
    pub fn parse_function_body(
        &mut self,
        node: &N,
        is_arrow_function: bool,
        is_method: bool,
        for_init: ForInit,
    ) -> R<()> {
        let is_expression = is_arrow_function && self.ty != Tt::BraceL;
        let old_strict = self.strict;
        let mut use_strict = false;

        if is_expression {
            let b = self.parse_maybe_assign(for_init, None)?;
            node.set_node("body", &b);
            node.set_bool("expression", true);
            self.check_params(node, false)?;
        } else {
            let non_simple = self.ev >= 7 && !self.is_simple_param_list(node);
            if !old_strict || non_simple {
                use_strict = self.strict_directive(self.end);
                // If this is a strict mode function, verify that argument names are not repeated,
                // and it does not try to bind the words `eval` or `arguments`.
                if use_strict && non_simple {
                    return self.raise_recoverable(
                        node.start(),
                        "Illegal 'use strict' directive in function with non-simple parameter list",
                    );
                }
            }
            // Start a new scope with regard to labels and the `inFunction` flag (restore them to
            // their old value afterwards).
            let old_labels = std::mem::take(&mut self.labels);
            if use_strict {
                self.strict = true;
            }

            // Add the params to varDeclaredNames to ensure that an error is thrown if a
            // let/const declaration in the function clashes with one of the params.
            let allow_dups = !old_strict
                && !use_strict
                && !is_arrow_function
                && !is_method
                && self.is_simple_param_list(node);
            self.check_params(node, allow_dups)?;
            // Ensure the function name isn't a forbidden identifier in strict mode, e.g. 'eval'
            if self.strict
                && let Some(id) = node.node("id")
            {
                self.check_lval_simple(&id, Bind::Outside, None)?;
            }
            let body = self.parse_block(false, None, use_strict && !old_strict)?;
            node.set_node("body", &body);
            node.set_bool("expression", false);
            self.adapt_directive_prologue(&body.list("body"));
            self.labels = old_labels;
        }
        self.exit_scope();
        Ok(())
    }

    fn is_simple_param_list(&self, node: &N) -> bool {
        node.list("params")
            .iter()
            .all(|p| p.as_ref().is_some_and(|p| p.is("Identifier")))
    }

    /// Checks function params for various disallowed patterns such as using "eval" or
    /// "arguments" and duplicate parameters.
    fn check_params(&mut self, node: &N, allow_duplicates: bool) -> R<()> {
        let mut name_hash: HashSet<Rc<str>> = HashSet::new();
        for param in node.list("params").into_iter().flatten() {
            let clashes = if allow_duplicates {
                None
            } else {
                Some(&mut name_hash)
            };
            self.check_lval_inner_pattern(&param, Bind::Var, clashes)?;
        }
        Ok(())
    }

    /// Parses a comma-separated list of expressions. `close` is the token type that ends the list,
    /// and `allow_empty` allows subsequent commas with nothing in between (array literals).
    pub fn parse_expr_list(
        &mut self,
        close: Tt,
        allow_trailing_comma: bool,
        allow_empty: bool,
        mut re: Option<&mut DE>,
    ) -> R<Vec<Option<N>>> {
        let mut elts = Vec::new();
        let mut first = true;
        while !self.eat(close)? {
            if !first {
                self.expect(Tt::Comma)?;
                if allow_trailing_comma && self.after_trailing_comma(close, false)? {
                    break;
                }
            } else {
                first = false;
            }

            let elt = if allow_empty && self.ty == Tt::Comma {
                None
            } else if self.ty == Tt::Ellipsis {
                let e = self.parse_spread(re.as_deref_mut())?;
                if let Some(re) = re.as_deref_mut()
                    && self.ty == Tt::Comma
                    && re.trailing_comma < 0
                {
                    re.trailing_comma = self.start as i64;
                }
                Some(e)
            } else {
                Some(self.parse_maybe_assign(ForInit::No, re.as_deref_mut())?)
            };
            elts.push(elt);
        }
        Ok(elts)
    }

    pub fn check_unreserved(&mut self, id: &N) -> R<()> {
        let start = id.start();
        let end = id.end();
        let Some(name) = id.name() else {
            return Ok(());
        };

        if self.in_generator() && &*name == "yield" {
            return self
                .raise_recoverable(start, "Cannot use 'yield' as identifier inside a generator");
        }
        if self.in_async() && &*name == "await" {
            return self.raise_recoverable(
                start,
                "Cannot use 'await' as identifier inside an async function",
            );
        }
        if self.current_this_scope_flags() & SCOPE_VAR == 0 && &*name == "arguments" {
            return self
                .raise_recoverable(start, "Cannot use 'arguments' in class field initializer");
        }
        if self.in_class_static_block() && (&*name == "arguments" || &*name == "await") {
            return self.raise(
                start,
                &format!("Cannot use {name} in class static initialization block"),
            );
        }
        if self.is_keyword_word(&name).is_some() {
            return self.raise(start, &format!("Unexpected keyword '{name}'"));
        }
        if self.ev < 6 && self.slice(start, end).contains(&92) {
            return Ok(());
        }
        let list = if self.strict {
            &self.reserved_strict
        } else {
            &self.reserved
        };
        let reserved = list.iter().any(|w| *w == &*name) || (list.is_empty() && name.is_empty());
        if reserved {
            if !self.in_async() && &*name == "await" {
                return self.raise_recoverable(
                    start,
                    "Cannot use keyword 'await' outside an async function",
                );
            }
            return self.raise_recoverable(start, &format!("The keyword '{name}' is reserved"));
        }
        Ok(())
    }

    /// Parse the next token as an identifier. If `liberal` is true (used when parsing properties),
    /// it will also convert keywords into identifiers.
    pub fn parse_ident(&mut self, liberal: bool) -> R<N> {
        let node = self.parse_ident_node()?;
        self.next(liberal)?;
        self.finish_node(&node, "Identifier");
        if !liberal {
            self.check_unreserved(&node)?;
            if node.name().as_deref() == Some("await") && self.await_ident_pos == 0 {
                self.await_ident_pos = node.start();
            }
        }
        Ok(node)
    }

    fn parse_ident_node(&mut self) -> R<N> {
        let node = self.start_node();
        if self.ty == Tt::Name {
            node.set("name", F::Str(self.value_str()));
        } else if let Some(kw) = self.ty.keyword() {
            node.set_str("name", kw);

            // To fix https://github.com/acornjs/acorn/issues/575: `class` and `function` keywords
            // push new context into this.context, but there is no chance to pop the context if the
            // keyword is consumed as an identifier such as a property name. If the previous token
            // is a dot, this does not apply because the context-managing code already ignored the
            // keyword.
            if (kw == "class" || kw == "function")
                && (self.last_tok_end != self.last_tok_start + 1
                    || self.ch(self.last_tok_start) != 46)
            {
                self.context.pop();
            }
            self.ty = Tt::Name;
        } else {
            return self.unexpected(None);
        }
        Ok(node)
    }

    pub fn parse_private_ident(&mut self) -> R<N> {
        let node = self.start_node();
        if self.ty == Tt::PrivateId {
            node.set("name", F::Str(self.value_str()));
        } else {
            return self.unexpected(None);
        }
        self.next(false)?;
        self.finish_node(&node, "PrivateIdentifier");

        // For validating existence
        if self.opts.check_private_fields {
            if self.private_name_stack.is_empty() {
                return self.raise(
                    node.start(),
                    &format!(
                        "Private field '#{}' must be declared in an enclosing class",
                        node.name().unwrap_or_else(|| Rc::from(""))
                    ),
                );
            } else if let Some(last) = self.private_name_stack.last_mut() {
                last.used.push(node.clone());
            }
        }

        Ok(node)
    }

    /// Parses yield expression inside generator.
    fn parse_yield(&mut self, for_init: ForInit) -> R<N> {
        if self.yield_pos == 0 {
            self.yield_pos = self.start;
        }

        let node = self.start_node();
        self.next(false)?;
        if self.ty == Tt::Semi
            || self.can_insert_semicolon()
            || (self.ty != Tt::Star && !self.ty.starts_expr())
        {
            node.set_bool("delegate", false);
            node.set("argument", F::Null);
        } else {
            let d = self.eat(Tt::Star)?;
            node.set_bool("delegate", d);
            let a = self.parse_maybe_assign(for_init, None)?;
            node.set_node("argument", &a);
        }
        Ok(self.finish_node(&node, "YieldExpression"))
    }

    fn parse_await(&mut self, for_init: ForInit) -> R<N> {
        if self.await_pos == 0 {
            self.await_pos = self.start;
        }

        let node = self.start_node();
        self.next(false)?;
        let a = self.parse_maybe_unary(None, true, false, for_init)?;
        node.set_node("argument", &a);
        Ok(self.finish_node(&node, "AwaitExpression"))
    }
}
