//! Patterns: converting expressions to assignment targets and parsing binding patterns
//! (`toAssignable`, `parseBindingAtom`, `checkLVal*`).
use super::node::{F, N};
use super::tokens::Tt;
use super::{Bind, DestructuringErrors, Parser, R};
use std::collections::HashSet;
use std::rc::Rc;

pub(crate) type Clashes<'a> = Option<&'a mut HashSet<Rc<str>>>;

fn reborrow<'a, 'b>(c: &'a mut Clashes<'b>) -> Clashes<'a> {
    c.as_deref_mut()
}

impl Parser {
    /// Convert an existing expression atom to an assignable pattern if possible.
    #[allow(clippy::wrong_self_convention)]
    pub fn to_assignable(
        &mut self,
        node: &N,
        is_binding: bool,
        re: Option<&DestructuringErrors>,
    ) -> R<()> {
        if self.ev >= 6 {
            match node.ty() {
                "Identifier" => {
                    if self.in_async() && node.name().as_deref() == Some("await") {
                        return self.raise(
                            node.start(),
                            "Cannot use 'await' as identifier inside an async function",
                        );
                    }
                }
                "ObjectPattern" | "ArrayPattern" | "AssignmentPattern" | "RestElement" => {}
                "ObjectExpression" => {
                    node.set_ty("ObjectPattern");
                    if re.is_some() {
                        self.check_pattern_errors(re, true)?;
                    }
                    for prop in node.list("properties").into_iter().flatten() {
                        self.to_assignable(&prop, is_binding, None)?;
                        // Early error: AssignmentRestProperty's DestructuringAssignmentTarget
                        // must not be an ArrayLiteral or an ObjectLiteral.
                        if prop.is("RestElement")
                            && let Some(arg) = prop.node("argument")
                            && (arg.is("ArrayPattern") || arg.is("ObjectPattern"))
                        {
                            return self.raise(arg.start(), "Unexpected token");
                        }
                    }
                }
                "Property" => {
                    // AssignmentProperty has type === "Property"
                    if node.str("kind").as_deref() != Some("init") {
                        let key_start = node.node("key").map_or(0, |k| k.start());
                        return self
                            .raise(key_start, "Object pattern can't contain getter or setter");
                    }
                    if let Some(v) = node.node("value") {
                        self.to_assignable(&v, is_binding, None)?;
                    }
                }
                "ArrayExpression" => {
                    node.set_ty("ArrayPattern");
                    if re.is_some() {
                        self.check_pattern_errors(re, true)?;
                    }
                    self.to_assignable_list(&node.list("elements"), is_binding)?;
                }
                "SpreadElement" => {
                    node.set_ty("RestElement");
                    if let Some(arg) = node.node("argument") {
                        self.to_assignable(&arg, is_binding, None)?;
                        if arg.is("AssignmentPattern") {
                            return self
                                .raise(arg.start(), "Rest elements cannot have a default value");
                        }
                    }
                }
                "AssignmentExpression" => {
                    if node.str("operator").as_deref() != Some("=") {
                        let left_end = node.node("left").map_or(0, |l| l.end());
                        return self.raise(
                            left_end,
                            "Only '=' operator can be used for specifying default value.",
                        );
                    }
                    node.set_ty("AssignmentPattern");
                    node.remove("operator");
                    if let Some(l) = node.node("left") {
                        self.to_assignable(&l, is_binding, None)?;
                    }
                }
                "ParenthesizedExpression" => {
                    if let Some(e) = node.node("expression") {
                        self.to_assignable(&e, is_binding, re)?;
                    }
                }
                "ChainExpression" => {
                    return self.raise_recoverable(
                        node.start(),
                        "Optional chaining cannot appear in left-hand side",
                    );
                }
                "MemberExpression" if !is_binding => {}
                _ => return self.raise(node.start(), "Assigning to rvalue"),
            }
        } else if re.is_some() {
            self.check_pattern_errors(re, true)?;
        }
        Ok(())
    }

    /// Convert a list of expression atoms to a binding list.
    #[allow(clippy::wrong_self_convention)]
    pub fn to_assignable_list(&mut self, expr_list: &[Option<N>], is_binding: bool) -> R<()> {
        for elt in expr_list.iter().flatten() {
            self.to_assignable(elt, is_binding, None)?;
        }
        if let Some(Some(last)) = expr_list.last()
            && self.ev == 6
            && is_binding
            && last.is("RestElement")
            && let Some(arg) = last.node("argument")
            && !arg.is("Identifier")
        {
            return self.unexpected(Some(arg.start()));
        }
        Ok(())
    }

    /// Parses spread element.
    pub fn parse_spread(&mut self, re: Option<&mut DestructuringErrors>) -> R<N> {
        let node = self.start_node();
        self.next(false)?;
        let arg = self.parse_maybe_assign(super::ForInit::No, re)?;
        node.set_node("argument", &arg);
        Ok(self.finish_node(&node, "SpreadElement"))
    }

    pub fn parse_rest_binding(&mut self) -> R<N> {
        let node = self.start_node();
        self.next(false)?;
        // RestElement inside of a function parameter must be an identifier
        if self.ev == 6 && self.ty != Tt::Name {
            return self.unexpected(None);
        }
        let arg = self.parse_binding_atom()?;
        node.set_node("argument", &arg);
        Ok(self.finish_node(&node, "RestElement"))
    }

    /// Parses lvalue (assignable) atom.
    pub fn parse_binding_atom(&mut self) -> R<N> {
        if self.ev >= 6 {
            match self.ty {
                Tt::BracketL => {
                    let node = self.start_node();
                    self.next(false)?;
                    let elements = self.parse_binding_list(Tt::BracketR, true, true)?;
                    node.set("elements", F::List(elements));
                    return Ok(self.finish_node(&node, "ArrayPattern"));
                }
                Tt::BraceL => return self.parse_obj(true, None),
                _ => {}
            }
        }
        self.parse_ident(false)
    }

    pub fn parse_binding_list(
        &mut self,
        close: Tt,
        allow_empty: bool,
        allow_trailing_comma: bool,
    ) -> R<Vec<Option<N>>> {
        let mut elts = Vec::new();
        let mut first = true;
        while !self.eat(close)? {
            if first {
                first = false;
            } else {
                self.expect(Tt::Comma)?;
            }
            if allow_empty && self.ty == Tt::Comma {
                elts.push(None);
            } else if allow_trailing_comma && self.after_trailing_comma(close, false)? {
                break;
            } else if self.ty == Tt::Ellipsis {
                let rest = self.parse_rest_binding()?;
                elts.push(Some(rest));
                if self.ty == Tt::Comma {
                    return self.raise_recoverable(
                        self.start,
                        "Comma is not permitted after the rest element",
                    );
                }
                self.expect(close)?;
                break;
            } else {
                let elem = self.parse_assignable_list_item()?;
                elts.push(Some(elem));
            }
        }
        Ok(elts)
    }

    pub fn parse_assignable_list_item(&mut self) -> R<N> {
        self.parse_maybe_default(self.start, self.start_loc, None)
    }

    /// Parses assignment pattern around given atom if possible.
    pub fn parse_maybe_default(
        &mut self,
        start_pos: usize,
        start_loc: super::node::Pos,
        left: Option<N>,
    ) -> R<N> {
        let left = match left {
            Some(l) => l,
            None => self.parse_binding_atom()?,
        };
        if self.ev < 6 || !self.eat(Tt::Eq)? {
            return Ok(left);
        }
        let node = self.start_node_at(start_pos, start_loc);
        node.set_node("left", &left);
        let right = self.parse_maybe_assign(super::ForInit::No, None)?;
        node.set_node("right", &right);
        Ok(self.finish_node(&node, "AssignmentPattern"))
    }

    pub fn check_lval_simple(
        &mut self,
        expr: &N,
        binding_type: Bind,
        mut check_clashes: Clashes<'_>,
    ) -> R<()> {
        let is_bind = binding_type != Bind::None;
        match expr.ty() {
            "Identifier" => {
                let name: Rc<str> = expr.name().unwrap_or_else(|| Rc::from("undefined"));
                if self.strict && self.reserved_strict_bind.iter().any(|w| **w == *name) {
                    return self.raise_recoverable(
                        expr.start(),
                        &format!(
                            "{}{} in strict mode",
                            if is_bind { "Binding " } else { "Assigning to " },
                            name
                        ),
                    );
                }
                if is_bind {
                    if binding_type == Bind::Lexical && &*name == "let" {
                        return self.raise_recoverable(
                            expr.start(),
                            "let is disallowed as a lexically bound name",
                        );
                    }
                    if let Some(cc) = check_clashes.as_deref_mut() {
                        if cc.contains(&name) {
                            return self.raise_recoverable(expr.start(), "Argument name clash");
                        }
                        cc.insert(name.clone());
                    }
                    if binding_type != Bind::Outside {
                        self.declare_name(&name, binding_type, expr.start())?;
                    }
                }
            }
            "ChainExpression" => {
                return self.raise_recoverable(
                    expr.start(),
                    "Optional chaining cannot appear in left-hand side",
                );
            }
            "MemberExpression" => {
                if is_bind {
                    return self.raise_recoverable(expr.start(), "Binding member expression");
                }
            }
            "ParenthesizedExpression" => {
                if is_bind {
                    return self
                        .raise_recoverable(expr.start(), "Binding parenthesized expression");
                }
                if let Some(e) = expr.node("expression") {
                    return self.check_lval_simple(&e, binding_type, check_clashes);
                }
            }
            _ => {
                return self.raise(
                    expr.start(),
                    &format!(
                        "{} rvalue",
                        if is_bind { "Binding" } else { "Assigning to" }
                    ),
                );
            }
        }
        Ok(())
    }

    pub fn check_lval_pattern(
        &mut self,
        expr: &N,
        binding_type: Bind,
        mut check_clashes: Clashes<'_>,
    ) -> R<()> {
        match expr.ty() {
            "ObjectPattern" => {
                for prop in expr.list("properties").into_iter().flatten() {
                    self.check_lval_inner_pattern(
                        &prop,
                        binding_type,
                        reborrow(&mut check_clashes),
                    )?;
                }
            }
            "ArrayPattern" => {
                for elem in expr.list("elements").into_iter().flatten() {
                    self.check_lval_inner_pattern(
                        &elem,
                        binding_type,
                        reborrow(&mut check_clashes),
                    )?;
                }
            }
            _ => self.check_lval_simple(expr, binding_type, check_clashes)?,
        }
        Ok(())
    }

    pub fn check_lval_inner_pattern(
        &mut self,
        expr: &N,
        binding_type: Bind,
        check_clashes: Clashes<'_>,
    ) -> R<()> {
        match expr.ty() {
            "Property" => {
                // AssignmentProperty has type === "Property"
                if let Some(v) = expr.node("value") {
                    self.check_lval_inner_pattern(&v, binding_type, check_clashes)?;
                }
            }
            "AssignmentPattern" => {
                if let Some(l) = expr.node("left") {
                    self.check_lval_pattern(&l, binding_type, check_clashes)?;
                }
            }
            "RestElement" => {
                if let Some(a) = expr.node("argument") {
                    self.check_lval_pattern(&a, binding_type, check_clashes)?;
                }
            }
            _ => self.check_lval_pattern(expr, binding_type, check_clashes)?,
        }
        Ok(())
    }
}
