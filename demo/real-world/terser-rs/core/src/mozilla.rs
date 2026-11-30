//! `lib/mozilla-ast.js`: the SpiderMonkey (ESTree) AST to Terser's AST (`from_mozilla_ast`) and back
//! (`to_mozilla_ast`), for `-p spidermonkey`, `-o spidermonkey` and `format.spidermonkey`.
//!
//! The ESTree side is a [`JsValue`] tree, as `JSON.parse` makes it; both directions follow the
//! JavaScript handler by handler, down to the order of the keys of the objects they write (the CLI
//! prints them as JSON). A tree that is not valid ESTree throws what the JavaScript throws where that
//! is cheap to reproduce (`Invalid node type for destructuring`, `Multiple catch clauses`), and a
//! `TypeError` of the same text for a missing property or array.
//!
//! Tokens: Terser 5.51.4's tokens carry no end position, so `loc.end` is always `null` and `range`
//! is never written; `loc.source` is the token's file.
use crate::js_bigint::BigInt;
use crate::jsvalue::{JsValue, Obj, Thrown, json_stringify, number_to_string, string_to_number};
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::unicode::is_basic_identifier_string;
use crate::val::{Token, Val};
use std::rc::Rc;

type R<T> = Result<T, Thrown>;

fn err(message: impl Into<String>) -> Thrown {
    Thrown::error(message)
}

/// `String(v)`.
fn string_of(v: &JsValue) -> String {
    v.to_js_string()
}

/// A JSON-like value as a node property: only what a literal can hold.
fn cv(v: &JsValue) -> Val {
    match v {
        JsValue::Null => Val::Null,
        JsValue::Bool(b) => Val::Bool(*b),
        JsValue::Num(n) => Val::Num(*n),
        JsValue::Str(s) => Val::Str(s.clone()),
        _ => Val::Undef,
    }
}

/// The other way: a property of a node as a value of the output tree.
fn vj(v: &Val) -> JsValue {
    match v {
        Val::Null => JsValue::Null,
        Val::Bool(b) => JsValue::Bool(*b),
        Val::Num(n) => JsValue::Num(*n),
        Val::Str(s) => JsValue::Str(s.clone()),
        _ => JsValue::Undef,
    }
}

fn typeof_str(v: &JsValue) -> &'static str {
    v.type_of()
}

fn list_vals(v: &Val) -> Vec<Val> {
    match v {
        Val::List(l) => l.borrow().clone(),
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------------------------------------
// ESTree -> Terser
// ---------------------------------------------------------------------------------------------

pub struct FromMoz {
    labels: Vec<Node>,
}

/// `AST_Node.from_mozilla_ast(node)`.
pub fn from_mozilla_ast(node: &JsValue) -> R<Val> {
    FromMoz { labels: Vec::new() }.from_moz(node)
}

fn mk(kind: Kind, props: Vec<(Prop, Val)>) -> Val {
    Val::Node(Node::new(kind, &props))
}

fn mkn(kind: Kind, props: Vec<(Prop, Val)>) -> Node {
    Node::new(kind, &props)
}

/// `my_start_token` / `my_end_token`: a token from `loc` (the line and column of the start or the
/// end), `range[0]` or `start`/`end`, and `loc.source`.
fn moz_token(m: &JsValue, end: bool) -> R<Val> {
    let loc = m.get_prop("loc")?;
    let at = if loc.truthy() {
        loc.get_prop(if end { "end" } else { "start" })?
    } else {
        JsValue::Undef
    };
    let range = m.get_prop("range")?;
    let (mut line, mut col) = (0usize, 0usize);
    if at.truthy() {
        let l = at.get_prop("line")?;
        if l.truthy() {
            line = l.to_number().max(0.0) as usize;
        }
        let c = at.get_prop("column")?;
        if c.truthy() {
            col = c.to_number().max(0.0) as usize;
        }
    }
    let pos = if range.truthy() {
        range.get_prop("0")?
    } else {
        m.get_prop(if end { "end" } else { "start" })?
    };
    let pos = match pos {
        JsValue::Num(n) if n >= 0.0 => n as usize,
        _ => 0,
    };
    let mut t = Token::new("", Val::str(""), line, col, pos, false);
    *t.comments_before.borrow_mut() = Some(Rc::new(std::cell::RefCell::new(Vec::new())));
    *t.comments_after.borrow_mut() = Some(Rc::new(std::cell::RefCell::new(Vec::new())));
    if loc.truthy()
        && let JsValue::Str(s) = loc.get_prop("source")?
    {
        t.file = Some(s);
    }
    Ok(Val::Token(Rc::new(t)))
}

/// `[start, end]` as the property pairs every constructor call starts with.
fn se(m: &JsValue) -> R<Vec<(Prop, Val)>> {
    Ok(vec![
        (Prop::start, moz_token(m, false)?),
        (Prop::end, moz_token(m, true)?),
    ])
}

fn with(mut base: Vec<(Prop, Val)>, more: Vec<(Prop, Val)>) -> Vec<(Prop, Val)> {
    base.extend(more);
    base
}

fn type_error_reading(v: &JsValue, key: &str) -> Thrown {
    Thrown::type_error(format!(
        "Cannot read properties of {} (reading '{key}')",
        v.to_js_string()
    ))
}

/// `M.<key>.map(f)`.
fn each<T>(
    this: &mut FromMoz,
    m: &JsValue,
    key: &str,
    mut f: impl FnMut(&mut FromMoz, &JsValue) -> R<T>,
) -> R<Vec<T>> {
    let arr = m.get_prop(key)?;
    let JsValue::Arr(a) = &arr else {
        return Err(if arr.is_nullish() {
            type_error_reading(&arr, "map")
        } else {
            Thrown::type_error(format!("M.{key}.map is not a function"))
        });
    };
    let items = a.borrow().clone();
    items.iter().map(|x| f(this, x)).collect()
}

fn quote_of(key: &JsValue, computed: &JsValue) -> R<Val> {
    let is_string = !computed.truthy()
        && key.get_prop("type")?.as_str() == Some("Literal")
        && typeof_str(&key.get_prop("value")?) == "string";
    Ok(Val::str(if is_string { "\"" } else { "" }))
}

impl FromMoz {
    pub fn from_moz(&mut self, node: &JsValue) -> R<Val> {
        if node.is_nullish() {
            return Ok(Val::Null);
        }
        let ty = node.get_prop("type")?;
        let Some(ty) = ty.as_str() else {
            return Err(Thrown::type_error("MOZ_TO_ME[node.type] is not a function"));
        };
        self.dispatch(ty, node)
    }

    /// `x && from_moz_symbol(...)`: the value itself when it is null or undefined.
    fn symbol_or_nullish(&mut self, kind: Kind, m: &JsValue) -> R<Val> {
        if !m.truthy() {
            return Ok(cv(m));
        }
        Ok(Val::Node(self.symbol(kind, m, false)?))
    }

    fn symbol(&mut self, kind: Kind, m: &JsValue, has_quote: bool) -> R<Node> {
        let name = if m.get_prop("type")?.as_str() == Some("Identifier") {
            cv(&m.get_prop("name")?)
        } else {
            Val::str(&string_of(&m.get_prop("value")?))
        };
        Ok(mkn(
            kind,
            vec![
                (Prop::start, moz_token(m, false)?),
                (
                    Prop::quote,
                    if has_quote {
                        Val::str("\"")
                    } else {
                        Val::Undef
                    },
                ),
                (Prop::name, name),
                (Prop::end, moz_token(m, true)?),
            ],
        ))
    }

    fn lambda(&mut self, m: &JsValue, is_method: bool) -> R<Val> {
        let name = {
            let id = m.get_prop("id")?;
            self.symbol_or_nullish(
                if is_method {
                    Kind::SymbolMethod
                } else {
                    Kind::SymbolLambda
                },
                &id,
            )?
        };
        let argnames = each(self, m, "params", |t, p| t.pattern(p, Kind::SymbolFunarg))?;
        let body = self.from_moz(&m.get_prop("body")?)?;
        let body = self.body_of(&body)?;
        Ok(mk(
            if is_method {
                Kind::Accessor
            } else {
                Kind::Function
            },
            with(
                se(m)?,
                vec![
                    (Prop::name, name),
                    (Prop::argnames, Val::list(argnames)),
                    (Prop::is_generator, cv(&m.get_prop("generator")?)),
                    (Prop::async_, cv(&m.get_prop("async")?)),
                    (Prop::body, Val::list(normalize_directives(body))),
                ],
            ),
        ))
    }

    /// `from_moz(...).body`.
    fn body_of(&self, v: &Val) -> R<Vec<Val>> {
        match v {
            Val::Node(n) => Ok(list_vals(&n.get(Prop::body))),
            other => Err(type_error_reading(
                &if matches!(other, Val::Null) {
                    JsValue::Null
                } else {
                    JsValue::Undef
                },
                "body",
            )),
        }
    }

    fn pattern(&mut self, m: &JsValue, sym: Kind) -> R<Val> {
        let ty = m.get_prop("type")?;
        match ty.as_str().unwrap_or("") {
            "ObjectPattern" => {
                let names = each(self, m, "properties", |t, p| t.pattern(p, sym))?;
                Ok(mk(
                    Kind::Destructuring,
                    with(
                        se(m)?,
                        vec![
                            (Prop::names, Val::list(names)),
                            (Prop::is_array, Val::Bool(false)),
                        ],
                    ),
                ))
            }
            "Property" => {
                let key = m.get_prop("key")?;
                let value = m.get_prop("value")?;
                let start_of = if key.truthy() { &key } else { &value };
                let key_ty = key.get_prop("type")?;
                let mut k = if key_ty.as_str() == Some("Identifier") {
                    cv(&key.get_prop("name")?)
                } else {
                    Val::str(&string_of(&key.get_prop("value")?))
                };
                let quote = !m.get_prop("computed")?.truthy()
                    && key_ty.as_str() == Some("Literal")
                    && typeof_str(&key.get_prop("value")?) == "string";
                let start = moz_token(start_of, false)?;
                let end = moz_token(&value, true)?;
                let value_node = self.pattern(&value, sym)?;
                if m.get_prop("computed")?.truthy() {
                    k = self.from_moz(&m.get_prop("key")?)?;
                }
                Ok(mk(
                    Kind::ObjectKeyVal,
                    vec![
                        (Prop::start, start),
                        (Prop::end, end),
                        (Prop::key, k),
                        (Prop::quote, Val::str(if quote { "\"" } else { "" })),
                        (Prop::value, value_node),
                    ],
                ))
            }
            "ArrayPattern" => {
                let names = each(self, m, "elements", |t, e| {
                    if matches!(e, JsValue::Null) {
                        Ok(mk(Kind::Hole, vec![]))
                    } else {
                        t.pattern(e, sym)
                    }
                })?;
                Ok(mk(
                    Kind::Destructuring,
                    with(
                        se(m)?,
                        vec![
                            (Prop::names, Val::list(names)),
                            (Prop::is_array, Val::Bool(true)),
                        ],
                    ),
                ))
            }
            "SpreadElement" | "RestElement" => {
                let e = self.pattern(&m.get_prop("argument")?, sym)?;
                Ok(mk(
                    Kind::Expansion,
                    with(se(m)?, vec![(Prop::expression, e)]),
                ))
            }
            "AssignmentPattern" => {
                let left = self.pattern(&m.get_prop("left")?, sym)?;
                let right = self.from_moz(&m.get_prop("right")?)?;
                Ok(mk(
                    Kind::DefaultAssign,
                    with(
                        se(m)?,
                        vec![
                            (Prop::left, left),
                            (Prop::operator, Val::str("=")),
                            (Prop::right, right),
                        ],
                    ),
                ))
            }
            "Identifier" => Ok(mk(
                sym,
                with(se(m)?, vec![(Prop::name, cv(&m.get_prop("name")?))]),
            )),
            other => Err(err(format!(
                "Invalid node type for destructuring: {}",
                if ty.is_undef() { "undefined" } else { other }
            ))),
        }
    }

    fn label_ref(&mut self, m: &JsValue) -> R<Val> {
        if !m.truthy() {
            return Ok(Val::Null);
        }
        let label = self.symbol(Kind::LabelRef, m, false)?;
        let name = label.get(Prop::name);
        for origin in self.labels.iter().rev() {
            if let (Val::Str(a), Val::Str(b)) = (&name, &origin.get(Prop::name))
                && a == b
            {
                label.set(Prop::thedef, Val::Node(origin.clone()));
                break;
            }
        }
        Ok(Val::Node(label))
    }

    fn import_attributes(&mut self, attrs: &JsValue) -> R<Val> {
        let len = if attrs.truthy() {
            attrs.get_prop("length")?
        } else {
            JsValue::Undef
        };
        if !(attrs.truthy() && len.to_number() > 0.0) {
            return Ok(Val::Null);
        }
        let JsValue::Arr(a) = attrs else {
            return Err(Thrown::type_error("attributes.map is not a function"));
        };
        let items = a.borrow().clone();
        let mut props = Vec::new();
        for attr in &items {
            let key = attr.get_prop("key")?;
            let name = key.get_prop("name")?;
            let k = if name.truthy() {
                name
            } else {
                key.get_prop("value")?
            };
            let value = self.from_moz(&attr.get_prop("value")?)?;
            props.push(mk(
                Kind::ObjectKeyVal,
                with(se(attr)?, vec![(Prop::key, cv(&k)), (Prop::value, value)]),
            ));
        }
        Ok(mk(
            Kind::Object,
            with(se(attrs)?, vec![(Prop::properties, Val::list(props))]),
        ))
    }

    fn dispatch(&mut self, ty: &str, m: &JsValue) -> R<Val> {
        let g = |k: &str| m.get_prop(k);
        Ok(match ty {
            "Program" => {
                let body = each(self, m, "body", |t, x| t.from_moz(x))?;
                mk(
                    Kind::Toplevel,
                    with(
                        se(m)?,
                        vec![(Prop::body, Val::list(normalize_directives(body)))],
                    ),
                )
            }
            "ArrayPattern" => {
                let names = each(self, m, "elements", |t, e| {
                    if matches!(e, JsValue::Null) {
                        Ok(mk(Kind::Hole, vec![]))
                    } else {
                        t.from_moz(e)
                    }
                })?;
                mk(
                    Kind::Destructuring,
                    with(
                        se(m)?,
                        vec![
                            (Prop::names, Val::list(names)),
                            (Prop::is_array, Val::Bool(true)),
                        ],
                    ),
                )
            }
            "ObjectPattern" => {
                let names = each(self, m, "properties", |t, x| t.from_moz(x))?;
                mk(
                    Kind::Destructuring,
                    with(
                        se(m)?,
                        vec![
                            (Prop::names, Val::list(names)),
                            (Prop::is_array, Val::Bool(false)),
                        ],
                    ),
                )
            }
            "AssignmentPattern" => {
                let left = self.from_moz(&g("left")?)?;
                let right = self.from_moz(&g("right")?)?;
                mk(
                    Kind::DefaultAssign,
                    with(
                        se(m)?,
                        vec![
                            (Prop::left, left),
                            (Prop::operator, Val::str("=")),
                            (Prop::right, right),
                        ],
                    ),
                )
            }
            "SpreadElement" | "RestElement" => {
                let e = self.from_moz(&g("argument")?)?;
                mk(Kind::Expansion, with(se(m)?, vec![(Prop::expression, e)]))
            }
            "TemplateElement" => {
                let value = g("value")?;
                mk(
                    Kind::TemplateSegment,
                    with(
                        se(m)?,
                        vec![
                            (Prop::value, cv(&value.get_prop("cooked")?)),
                            (Prop::raw, cv(&value.get_prop("raw")?)),
                        ],
                    ),
                )
            }
            "TemplateLiteral" => {
                let quasis = g("quasis")?;
                let expressions = g("expressions")?;
                let JsValue::Arr(qs) = &quasis else {
                    return Err(type_error_reading(&quasis, "length"));
                };
                let qs = qs.borrow().clone();
                let mut segments = Vec::new();
                for (i, q) in qs.iter().enumerate() {
                    segments.push(self.from_moz(q)?);
                    let e = expressions.get_prop(&i.to_string())?;
                    if e.truthy() {
                        segments.push(self.from_moz(&e)?);
                    }
                }
                mk(
                    Kind::TemplateString,
                    with(se(m)?, vec![(Prop::segments, Val::list(segments))]),
                )
            }
            "TaggedTemplateExpression" => {
                let template = self.from_moz(&g("quasi")?)?;
                let prefix = self.from_moz(&g("tag")?)?;
                mk(
                    Kind::PrefixedTemplateString,
                    with(
                        se(m)?,
                        vec![(Prop::template_string, template), (Prop::prefix, prefix)],
                    ),
                )
            }
            "FunctionDeclaration" => {
                let id = g("id")?;
                let name = self.symbol_or_nullish(Kind::SymbolDefun, &id)?;
                let argnames = each(self, m, "params", |t, p| t.pattern(p, Kind::SymbolFunarg))?;
                let body = self.from_moz(&g("body")?)?;
                let body = self.body_of(&body)?;
                mk(
                    Kind::Defun,
                    with(
                        se(m)?,
                        vec![
                            (Prop::name, name),
                            (Prop::argnames, Val::list(argnames)),
                            (Prop::is_generator, cv(&g("generator")?)),
                            (Prop::async_, cv(&g("async")?)),
                            (Prop::body, Val::list(normalize_directives(body))),
                        ],
                    ),
                )
            }
            "FunctionExpression" => self.lambda(m, false)?,
            "ArrowFunctionExpression" => {
                let body_m = g("body")?;
                let body = if body_m.get_prop("type")?.as_str() == Some("BlockStatement") {
                    let b = self.from_moz(&body_m)?;
                    self.body_of(&b)?
                } else {
                    let value = self.from_moz(&body_m)?;
                    vec![mk(Kind::Return, vec![(Prop::value, value)])]
                };
                let argnames = each(self, m, "params", |t, p| t.pattern(p, Kind::SymbolFunarg))?;
                mk(
                    Kind::Arrow,
                    with(
                        se(m)?,
                        vec![
                            (Prop::argnames, Val::list(argnames)),
                            (Prop::body, Val::list(body)),
                            (Prop::async_, cv(&g("async")?)),
                        ],
                    ),
                )
            }
            "ExpressionStatement" => {
                let body = self.from_moz(&g("expression")?)?;
                mk(
                    Kind::SimpleStatement,
                    with(se(m)?, vec![(Prop::body, body)]),
                )
            }
            "TryStatement" => {
                let handlers = {
                    let h = g("handlers")?;
                    if h.truthy() {
                        h
                    } else {
                        JsValue::arr(vec![g("handler")?])
                    }
                };
                let count = handlers.get_prop("length")?.to_number();
                let guarded = g("guardedHandlers")?;
                if count > 1.0 || (guarded.truthy() && guarded.get_prop("length")?.truthy()) {
                    return Err(err("Multiple catch clauses are not supported."));
                }
                let block = self.from_moz(&g("block")?)?;
                let body = block_like(Kind::TryBlock, &block)?;
                let bcatch = self.from_moz(&handlers.get_prop("0")?)?;
                let finalizer = g("finalizer")?;
                let bfinally = if finalizer.truthy() {
                    let f = self.from_moz(&finalizer)?;
                    Val::Node(block_like(Kind::Finally, &f)?)
                } else {
                    Val::Null
                };
                mk(
                    Kind::Try,
                    with(
                        se(m)?,
                        vec![
                            (Prop::body, Val::Node(body)),
                            (Prop::bcatch, bcatch),
                            (Prop::bfinally, bfinally),
                        ],
                    ),
                )
            }
            "Property" => {
                let key = g("key")?;
                let value = g("value")?;
                let kind = g("kind")?;
                let method = g("method")?;
                let computed = g("computed")?;
                let start_of = if key.truthy() {
                    key.clone()
                } else {
                    value.clone()
                };
                if kind.as_str() == Some("init") && !method.truthy() {
                    let start = moz_token(&start_of, false)?;
                    let end = moz_token(&value, true)?;
                    let k = if computed.truthy() {
                        self.from_moz(&key)?
                    } else {
                        key_text(&key)?
                    };
                    let quote = quote_of(&key, &computed)?;
                    let v = self.from_moz(&value)?;
                    mk(
                        Kind::ObjectKeyVal,
                        vec![
                            (Prop::start, start),
                            (Prop::end, end),
                            (Prop::key, k),
                            (Prop::quote, quote),
                            (Prop::static_, Val::Bool(false)),
                            (Prop::value, v),
                        ],
                    )
                } else {
                    let v = self.lambda(&value, true)?;
                    let start = moz_token(&start_of, false)?;
                    let end = moz_token(&value, true)?;
                    let k = if computed.truthy() {
                        self.from_moz(&key)?
                    } else {
                        Val::Node(self.symbol(Kind::SymbolMethod, &key, false)?)
                    };
                    let quote = quote_of(&key, &computed)?;
                    let props = vec![
                        (Prop::start, start),
                        (Prop::end, end),
                        (Prop::key, k),
                        (Prop::quote, quote),
                        (Prop::static_, Val::Bool(false)),
                        (Prop::value, v),
                    ];
                    match kind.as_str() {
                        Some("get") => mk(Kind::ObjectGetter, props),
                        Some("set") => mk(Kind::ObjectSetter, props),
                        _ if method.truthy() => mk(Kind::ConciseMethod, props),
                        _ => Val::Undef,
                    }
                }
            }
            "MethodDefinition" => {
                let key = g("key")?;
                let is_private = key.get_prop("type")?.as_str() == Some("PrivateIdentifier");
                let computed = g("computed")?;
                let k = if computed.truthy() {
                    self.from_moz(&key)?
                } else {
                    let name = key.get_prop("name")?;
                    let text = if name.truthy() {
                        cv(&name)
                    } else {
                        Val::str(&string_of(&key.get_prop("value")?))
                    };
                    mk(Kind::SymbolMethod, vec![(Prop::name, text)])
                };
                let quote = quote_of(&key, &computed)?;
                let value = self.lambda(&g("value")?, true)?;
                let props = with(
                    se(m)?,
                    vec![
                        (Prop::key, k),
                        (Prop::quote, quote),
                        (Prop::value, value),
                        (Prop::static_, cv(&g("static")?)),
                    ],
                );
                let kind = g("kind")?;
                let strip = |p: Vec<(Prop, Val)>| -> Vec<(Prop, Val)> {
                    p.into_iter().filter(|(k, _)| *k != Prop::quote).collect()
                };
                match (kind.as_str(), is_private) {
                    (Some("get"), true) => mk(Kind::PrivateGetter, strip(props)),
                    (Some("get"), false) => mk(Kind::ObjectGetter, props),
                    (Some("set"), true) => mk(Kind::PrivateSetter, strip(props)),
                    (Some("set"), false) => mk(Kind::ObjectSetter, props),
                    (_, true) => mk(Kind::PrivateMethod, strip(props)),
                    (_, false) => mk(Kind::ConciseMethod, props),
                }
            }
            "FieldDefinition" => {
                let key = g("key")?;
                let computed = g("computed")?;
                if !computed.truthy() && key.get_prop("type")?.as_str() != Some("Identifier") {
                    return Err(err("Non-Identifier key in FieldDefinition"));
                }
                let k = self.from_moz(&key)?;
                let quote = quote_of(&key, &computed)?;
                let value = self.from_moz(&g("value")?)?;
                mk(
                    Kind::ClassProperty,
                    with(
                        se(m)?,
                        vec![
                            (Prop::quote, quote),
                            (Prop::key, k),
                            (Prop::value, value),
                            (Prop::static_, cv(&g("static")?)),
                        ],
                    ),
                )
            }
            "PropertyDefinition" => {
                let key = g("key")?;
                let computed = g("computed")?;
                if !computed.truthy() && key.get_prop("type")?.as_str() == Some("PrivateIdentifier")
                {
                    let k = self.from_moz(&key)?;
                    let value = self.from_moz(&g("value")?)?;
                    return Ok(mk(
                        Kind::ClassPrivateProperty,
                        with(
                            se(m)?,
                            vec![
                                (Prop::key, k),
                                (Prop::value, value),
                                (Prop::static_, cv(&g("static")?)),
                            ],
                        ),
                    ));
                }
                let k = if computed.truthy() {
                    self.from_moz(&key)?
                } else {
                    Val::Node(self.symbol(Kind::SymbolClassProperty, &key, false)?)
                };
                let quote = quote_of(&key, &computed)?;
                let value = self.from_moz(&g("value")?)?;
                mk(
                    Kind::ClassProperty,
                    with(
                        se(m)?,
                        vec![
                            (Prop::quote, quote),
                            (Prop::key, k),
                            (Prop::value, value),
                            (Prop::static_, cv(&g("static")?)),
                        ],
                    ),
                )
            }
            "PrivateIdentifier" => mk(
                Kind::SymbolPrivateProperty,
                with(se(m)?, vec![(Prop::name, cv(&g("name")?))]),
            ),
            "StaticBlock" => {
                let body = each(self, m, "body", |t, x| t.from_moz(x))?;
                mk(
                    Kind::ClassStaticBlock,
                    with(se(m)?, vec![(Prop::body, Val::list(body))]),
                )
            }
            "ArrayExpression" => {
                let elements = each(self, m, "elements", |t, e| {
                    if matches!(e, JsValue::Null) {
                        Ok(mk(Kind::Hole, vec![]))
                    } else {
                        t.from_moz(e)
                    }
                })?;
                mk(
                    Kind::Array,
                    with(se(m)?, vec![(Prop::elements, Val::list(elements))]),
                )
            }
            "ObjectExpression" => {
                let properties = each(self, m, "properties", |t, prop| {
                    if prop.get_prop("type")?.as_str() == Some("SpreadElement") {
                        return t.from_moz(prop);
                    }
                    prop.set_prop("type", JsValue::str("Property"))?;
                    t.from_moz(prop)
                })?;
                mk(
                    Kind::Object,
                    with(se(m)?, vec![(Prop::properties, Val::list(properties))]),
                )
            }
            "SequenceExpression" => {
                let expressions = each(self, m, "expressions", |t, x| t.from_moz(x))?;
                mk(
                    Kind::Sequence,
                    with(se(m)?, vec![(Prop::expressions, Val::list(expressions))]),
                )
            }
            "MemberExpression" => {
                let property = g("property")?;
                let optional = {
                    let o = g("optional")?;
                    if o.truthy() { cv(&o) } else { Val::Bool(false) }
                };
                if property.get_prop("type")?.as_str() == Some("PrivateIdentifier") {
                    let expression = self.from_moz(&g("object")?)?;
                    return Ok(mk(
                        Kind::DotHash,
                        with(
                            se(m)?,
                            vec![
                                (Prop::property, cv(&property.get_prop("name")?)),
                                (Prop::expression, expression),
                                (Prop::optional, optional),
                            ],
                        ),
                    ));
                }
                let computed = g("computed")?.truthy();
                let prop_val = if computed {
                    self.from_moz(&property)?
                } else {
                    cv(&property.get_prop("name")?)
                };
                let expression = self.from_moz(&g("object")?)?;
                mk(
                    if computed { Kind::Sub } else { Kind::Dot },
                    with(
                        se(m)?,
                        vec![
                            (Prop::property, prop_val),
                            (Prop::expression, expression),
                            (Prop::optional, optional),
                        ],
                    ),
                )
            }
            "ChainExpression" => {
                let e = self.from_moz(&g("expression")?)?;
                mk(Kind::Chain, with(se(m)?, vec![(Prop::expression, e)]))
            }
            "SwitchCase" => {
                let test = g("test")?;
                let expression = self.from_moz(&test)?;
                let body = each(self, m, "consequent", |t, x| t.from_moz(x))?;
                mk(
                    if test.truthy() {
                        Kind::Case
                    } else {
                        Kind::Default
                    },
                    with(
                        se(m)?,
                        if test.truthy() {
                            vec![
                                (Prop::expression, expression),
                                (Prop::body, Val::list(body)),
                            ]
                        } else {
                            vec![(Prop::body, Val::list(body))]
                        },
                    ),
                )
            }
            "VariableDeclaration" => {
                let (decl, sym, using) = match g("kind")?.as_str() {
                    Some("const") => (Kind::Const, Kind::SymbolConst, false),
                    Some("let") => (Kind::Let, Kind::SymbolLet, false),
                    Some("using") | Some("await using") => (Kind::Using, Kind::SymbolUsing, true),
                    _ => (Kind::Var, Kind::SymbolVar, false),
                };
                let await_using = g("kind")?.as_str() == Some("await using");
                let definitions = each(self, m, "declarations", |t, d| {
                    let name = t.pattern(&d.get_prop("id")?, sym)?;
                    let value = t.from_moz(&d.get_prop("init")?)?;
                    Ok(mk(
                        if using { Kind::UsingDef } else { Kind::VarDef },
                        with(se(d)?, vec![(Prop::name, name), (Prop::value, value)]),
                    ))
                })?;
                let mut props = with(se(m)?, vec![(Prop::definitions, Val::list(definitions))]);
                if decl == Kind::Using {
                    props.push((Prop::await_, Val::Bool(await_using)));
                }
                mk(decl, props)
            }
            "ImportDeclaration" => {
                let specifiers = g("specifiers")?;
                let mut imported_name = Val::Null;
                let mut imported_names: Option<Vec<Val>> = None;
                let JsValue::Arr(specs) = &specifiers else {
                    return Err(Thrown::type_error("M.specifiers.forEach is not a function"));
                };
                let specs = specs.borrow().clone();
                for s in &specs {
                    match s.get_prop("type")?.as_str() {
                        Some("ImportSpecifier") | Some("ImportNamespaceSpecifier") => {
                            let v = self.from_moz(s)?;
                            imported_names.get_or_insert_with(Vec::new).push(v);
                        }
                        Some("ImportDefaultSpecifier") => imported_name = self.from_moz(s)?,
                        _ => {}
                    }
                }
                let module_name = self.from_moz(&g("source")?)?;
                let attrs = {
                    let a = g("attributes")?;
                    if a.truthy() { a } else { g("assertions")? }
                };
                let attributes = self.import_attributes(&attrs)?;
                let phase = {
                    let p = g("phase")?;
                    if p.truthy() { cv(&p) } else { Val::Null }
                };
                mk(
                    Kind::Import,
                    with(
                        se(m)?,
                        vec![
                            (Prop::imported_name, imported_name),
                            (
                                Prop::imported_names,
                                imported_names.map_or(Val::Null, Val::list),
                            ),
                            (Prop::module_name, module_name),
                            (Prop::attributes, attributes),
                            (Prop::phase, phase),
                        ],
                    ),
                )
            }
            "ImportSpecifier" => {
                let imported = g("imported")?;
                let is_literal = imported.get_prop("type")?.as_str() == Some("Literal");
                let foreign = self.symbol(Kind::SymbolImportForeign, &imported, is_literal)?;
                let name = self.symbol(Kind::SymbolImport, &g("local")?, false)?;
                mk(
                    Kind::NameMapping,
                    with(
                        se(m)?,
                        vec![
                            (Prop::foreign_name, Val::Node(foreign)),
                            (Prop::name, Val::Node(name)),
                        ],
                    ),
                )
            }
            "ImportDefaultSpecifier" => {
                Val::Node(self.symbol(Kind::SymbolImport, &g("local")?, false)?)
            }
            "ImportNamespaceSpecifier" => {
                let name = self.symbol(Kind::SymbolImport, &g("local")?, false)?;
                mk(
                    Kind::NameMapping,
                    with(
                        se(m)?,
                        vec![
                            (
                                Prop::foreign_name,
                                mk(Kind::SymbolImportForeign, vec![(Prop::name, Val::str("*"))]),
                            ),
                            (Prop::name, Val::Node(name)),
                        ],
                    ),
                )
            }
            "ImportExpression" => {
                let mut args = vec![self.from_moz(&g("source")?)?];
                let options = g("options")?;
                if options.truthy() {
                    args.push(self.from_moz(&options)?);
                }
                mk(
                    Kind::DynamicImport,
                    with(
                        se(m)?,
                        vec![
                            (Prop::phase, cv(&g("phase")?)),
                            (Prop::args, Val::list(args)),
                        ],
                    ),
                )
            }
            "ExportAllDeclaration" => {
                let exported = g("exported")?;
                let foreign = if exported.is_nullish() {
                    mk(Kind::SymbolExportForeign, vec![(Prop::name, Val::str("*"))])
                } else {
                    let lit = exported.get_prop("type")?.as_str() == Some("Literal");
                    Val::Node(self.symbol(Kind::SymbolExportForeign, &exported, lit)?)
                };
                let module_name = self.from_moz(&g("source")?)?;
                let attrs = {
                    let a = g("attributes")?;
                    if a.truthy() { a } else { g("assertions")? }
                };
                let attributes = self.import_attributes(&attrs)?;
                let mapping = mk(
                    Kind::NameMapping,
                    with(
                        se(m)?,
                        vec![
                            (
                                Prop::name,
                                mk(Kind::SymbolExport, vec![(Prop::name, Val::str("*"))]),
                            ),
                            (Prop::foreign_name, foreign),
                        ],
                    ),
                );
                mk(
                    Kind::Export,
                    with(
                        se(m)?,
                        vec![
                            (Prop::exported_names, Val::list(vec![mapping])),
                            (Prop::module_name, module_name),
                            (Prop::attributes, attributes),
                        ],
                    ),
                )
            }
            "ExportNamedDeclaration" => {
                let declaration = g("declaration")?;
                if declaration.truthy() {
                    let def = self.from_moz(&declaration)?;
                    mk(
                        Kind::Export,
                        with(
                            se(m)?,
                            vec![
                                (Prop::exported_definition, def),
                                (Prop::exported_names, Val::Null),
                                (Prop::module_name, Val::Null),
                                (Prop::attributes, Val::Null),
                            ],
                        ),
                    )
                } else {
                    let specifiers = g("specifiers")?;
                    let names = if specifiers.truthy() && specifiers.get_prop("length")?.truthy() {
                        Val::list(each(self, m, "specifiers", |t, x| t.from_moz(x))?)
                    } else {
                        Val::list(vec![])
                    };
                    let module_name = self.from_moz(&g("source")?)?;
                    let attrs = {
                        let a = g("attributes")?;
                        if a.truthy() { a } else { g("assertions")? }
                    };
                    let attributes = self.import_attributes(&attrs)?;
                    mk(
                        Kind::Export,
                        with(
                            se(m)?,
                            vec![
                                (Prop::exported_definition, Val::Null),
                                (Prop::exported_names, names),
                                (Prop::module_name, module_name),
                                (Prop::attributes, attributes),
                            ],
                        ),
                    )
                }
            }
            "ExportDefaultDeclaration" => {
                let value = self.from_moz(&g("declaration")?)?;
                mk(
                    Kind::Export,
                    with(
                        se(m)?,
                        vec![
                            (Prop::exported_value, value),
                            (Prop::is_default, Val::Bool(true)),
                        ],
                    ),
                )
            }
            "ExportSpecifier" => {
                let exported = g("exported")?;
                let local = g("local")?;
                let foreign = self.symbol(
                    Kind::SymbolExportForeign,
                    &exported,
                    exported.get_prop("type")?.as_str() == Some("Literal"),
                )?;
                let name = self.symbol(
                    Kind::SymbolExport,
                    &local,
                    local.get_prop("type")?.as_str() == Some("Literal"),
                )?;
                mk(
                    Kind::NameMapping,
                    with(
                        se(m)?,
                        vec![
                            (Prop::foreign_name, Val::Node(foreign)),
                            (Prop::name, Val::Node(name)),
                        ],
                    ),
                )
            }
            "Literal" => self.literal(m)?,
            "MetaProperty" => {
                let meta = g("meta")?.get_prop("name")?;
                let property = g("property")?.get_prop("name")?;
                match (meta.as_str(), property.as_str()) {
                    (Some("new"), Some("target")) => mk(Kind::NewTarget, se(m)?),
                    (Some("import"), Some("meta")) => mk(Kind::ImportMeta, se(m)?),
                    _ => Val::Undef,
                }
            }
            "Identifier" => mk(
                Kind::SymbolRef,
                with(se(m)?, vec![(Prop::name, cv(&g("name")?))]),
            ),
            "EmptyStatement" => mk(Kind::EmptyStatement, se(m)?),
            "BlockStatement" => {
                let body = each(self, m, "body", |t, x| t.from_moz(x))?;
                mk(
                    Kind::BlockStatement,
                    with(se(m)?, vec![(Prop::body, Val::list(body))]),
                )
            }
            "IfStatement" => {
                let condition = self.from_moz(&g("test")?)?;
                let body = self.from_moz(&g("consequent")?)?;
                let alternative = self.from_moz(&g("alternate")?)?;
                mk(
                    Kind::If,
                    with(
                        se(m)?,
                        vec![
                            (Prop::condition, condition),
                            (Prop::body, body),
                            (Prop::alternative, alternative),
                        ],
                    ),
                )
            }
            "LabeledStatement" => {
                let label = self.symbol(Kind::Label, &g("label")?, false)?;
                self.labels.push(label.clone());
                let body = self.from_moz(&g("body")?);
                self.labels.pop();
                let body = body?;
                mk(
                    Kind::LabeledStatement,
                    with(
                        se(m)?,
                        vec![(Prop::label, Val::Node(label)), (Prop::body, body)],
                    ),
                )
            }
            "BreakStatement" | "ContinueStatement" => {
                let label = self.label_ref(&g("label")?)?;
                mk(
                    if ty == "BreakStatement" {
                        Kind::Break
                    } else {
                        Kind::Continue
                    },
                    with(se(m)?, vec![(Prop::label, label)]),
                )
            }
            "WithStatement" => {
                let expression = self.from_moz(&g("object")?)?;
                let body = self.from_moz(&g("body")?)?;
                mk(
                    Kind::With,
                    with(
                        se(m)?,
                        vec![(Prop::expression, expression), (Prop::body, body)],
                    ),
                )
            }
            "SwitchStatement" => {
                let expression = self.from_moz(&g("discriminant")?)?;
                let body = each(self, m, "cases", |t, x| t.from_moz(x))?;
                mk(
                    Kind::Switch,
                    with(
                        se(m)?,
                        vec![
                            (Prop::expression, expression),
                            (Prop::body, Val::list(body)),
                        ],
                    ),
                )
            }
            "ReturnStatement" | "ThrowStatement" => {
                let value = self.from_moz(&g("argument")?)?;
                mk(
                    if ty == "ReturnStatement" {
                        Kind::Return
                    } else {
                        Kind::Throw
                    },
                    with(se(m)?, vec![(Prop::value, value)]),
                )
            }
            "WhileStatement" | "DoWhileStatement" => {
                let condition = self.from_moz(&g("test")?)?;
                let body = self.from_moz(&g("body")?)?;
                mk(
                    if ty == "WhileStatement" {
                        Kind::While
                    } else {
                        Kind::Do
                    },
                    with(
                        se(m)?,
                        vec![(Prop::condition, condition), (Prop::body, body)],
                    ),
                )
            }
            "ForStatement" => {
                let init = self.from_moz(&g("init")?)?;
                let condition = self.from_moz(&g("test")?)?;
                let step = self.from_moz(&g("update")?)?;
                let body = self.from_moz(&g("body")?)?;
                mk(
                    Kind::For,
                    with(
                        se(m)?,
                        vec![
                            (Prop::init, init),
                            (Prop::condition, condition),
                            (Prop::step, step),
                            (Prop::body, body),
                        ],
                    ),
                )
            }
            "ForInStatement" | "ForOfStatement" => {
                let init = self.from_moz(&g("left")?)?;
                let object = self.from_moz(&g("right")?)?;
                let body = self.from_moz(&g("body")?)?;
                let mut props = with(
                    se(m)?,
                    vec![
                        (Prop::init, init),
                        (Prop::object, object),
                        (Prop::body, body),
                    ],
                );
                if ty == "ForOfStatement" {
                    props.push((Prop::await_, cv(&g("await")?)));
                }
                mk(
                    if ty == "ForInStatement" {
                        Kind::ForIn
                    } else {
                        Kind::ForOf
                    },
                    props,
                )
            }
            "AwaitExpression" => {
                let e = self.from_moz(&g("argument")?)?;
                mk(Kind::Await, with(se(m)?, vec![(Prop::expression, e)]))
            }
            "YieldExpression" => {
                let e = self.from_moz(&g("argument")?)?;
                mk(
                    Kind::Yield,
                    with(
                        se(m)?,
                        vec![(Prop::expression, e), (Prop::is_star, cv(&g("delegate")?))],
                    ),
                )
            }
            "DebuggerStatement" => mk(Kind::Debugger, se(m)?),
            "CatchClause" => {
                let param = g("param")?;
                let argname = if param.truthy() {
                    self.pattern(&param, Kind::SymbolCatch)?
                } else {
                    Val::Null
                };
                let body = self.from_moz(&g("body")?)?;
                let body = self.body_of(&body)?;
                mk(
                    Kind::Catch,
                    with(
                        se(m)?,
                        vec![(Prop::argname, argname), (Prop::body, Val::list(body))],
                    ),
                )
            }
            "ThisExpression" => mk(
                Kind::This,
                with(se(m)?, vec![(Prop::name, Val::str("this"))]),
            ),
            "Super" => mk(
                Kind::Super,
                with(se(m)?, vec![(Prop::name, Val::str("super"))]),
            ),
            "BinaryExpression" => {
                let left = g("left")?;
                if left.get_prop("type")?.as_str() == Some("PrivateIdentifier") {
                    let value = self.from_moz(&g("right")?)?;
                    return Ok(mk(
                        Kind::PrivateIn,
                        with(
                            se(m)?,
                            vec![
                                (
                                    Prop::key,
                                    mk(
                                        Kind::SymbolPrivateProperty,
                                        with(
                                            se(&left)?,
                                            vec![(Prop::name, cv(&left.get_prop("name")?))],
                                        ),
                                    ),
                                ),
                                (Prop::value, value),
                            ],
                        ),
                    ));
                }
                let l = self.from_moz(&left)?;
                let r = self.from_moz(&g("right")?)?;
                mk(
                    Kind::Binary,
                    with(
                        se(m)?,
                        vec![
                            (Prop::operator, cv(&g("operator")?)),
                            (Prop::left, l),
                            (Prop::right, r),
                        ],
                    ),
                )
            }
            "LogicalExpression" => {
                let l = self.from_moz(&g("left")?)?;
                let r = self.from_moz(&g("right")?)?;
                mk(
                    Kind::Binary,
                    with(
                        se(m)?,
                        vec![
                            (Prop::operator, cv(&g("operator")?)),
                            (Prop::left, l),
                            (Prop::right, r),
                        ],
                    ),
                )
            }
            "AssignmentExpression" => {
                let operator = g("operator")?;
                let logical = matches!(operator.as_str(), Some("??=" | "&&=" | "||="));
                let l = self.from_moz(&g("left")?)?;
                let r = self.from_moz(&g("right")?)?;
                mk(
                    Kind::Assign,
                    with(
                        se(m)?,
                        vec![
                            (Prop::operator, cv(&operator)),
                            (Prop::logical, Val::Bool(logical)),
                            (Prop::left, l),
                            (Prop::right, r),
                        ],
                    ),
                )
            }
            "ConditionalExpression" => {
                let condition = self.from_moz(&g("test")?)?;
                let consequent = self.from_moz(&g("consequent")?)?;
                let alternative = self.from_moz(&g("alternate")?)?;
                mk(
                    Kind::Conditional,
                    with(
                        se(m)?,
                        vec![
                            (Prop::condition, condition),
                            (Prop::consequent, consequent),
                            (Prop::alternative, alternative),
                        ],
                    ),
                )
            }
            "NewExpression" | "CallExpression" => {
                let expression = self.from_moz(&g("callee")?)?;
                let optional = if ty == "CallExpression" {
                    Some(cv(&g("optional")?))
                } else {
                    None
                };
                let args = each(self, m, "arguments", |t, x| t.from_moz(x))?;
                let mut props = with(
                    se(m)?,
                    vec![
                        (Prop::expression, expression),
                        (Prop::args, Val::list(args)),
                    ],
                );
                if let Some(o) = optional {
                    props.push((Prop::optional, o));
                }
                mk(
                    if ty == "NewExpression" {
                        Kind::New
                    } else {
                        Kind::Call
                    },
                    props,
                )
            }
            "UpdateExpression" | "UnaryExpression" => {
                let prefix = if m.has_prop("prefix") {
                    g("prefix")?.truthy()
                } else {
                    ty == "UnaryExpression"
                };
                let e = self.from_moz(&g("argument")?)?;
                mk(
                    if prefix {
                        Kind::UnaryPrefix
                    } else {
                        Kind::UnaryPostfix
                    },
                    with(
                        se(m)?,
                        vec![(Prop::operator, cv(&g("operator")?)), (Prop::expression, e)],
                    ),
                )
            }
            "ClassDeclaration" | "ClassExpression" => {
                let decl = ty == "ClassDeclaration";
                let id = g("id")?;
                let name = self.symbol_or_nullish(
                    if decl {
                        Kind::SymbolDefClass
                    } else {
                        Kind::SymbolClass
                    },
                    &id,
                )?;
                let extends = self.from_moz(&g("superClass")?)?;
                let body = g("body")?;
                let properties = each(self, &body, "body", |t, x| t.from_moz(x))?;
                mk(
                    if decl {
                        Kind::DefClass
                    } else {
                        Kind::ClassExpression
                    },
                    with(
                        se(m)?,
                        vec![
                            (Prop::name, name),
                            (Prop::extends_, extends),
                            (Prop::properties, Val::list(properties)),
                        ],
                    ),
                )
            }
            _ => return Err(Thrown::type_error("MOZ_TO_ME[node.type] is not a function")),
        })
    }

    fn literal(&mut self, m: &JsValue) -> R<Val> {
        let val = m.get_prop("value")?;
        let args = se(m)?;
        let rx = m.get_prop("regex")?;
        if rx.truthy() {
            let pattern = rx.get_prop("pattern")?;
            let (source, flags) = if pattern.truthy() {
                (string_of(&pattern), string_of(&rx.get_prop("flags")?))
            } else {
                // legacy RegExp: `raw` (or the value) is `/source/flags`
                let raw = m.get_prop("raw")?;
                let text = if raw.truthy() { raw } else { val.clone() };
                let text = match &text {
                    JsValue::Str(s) => s.to_string(),
                    _ => return Err(Thrown::type_error("rx_source.match is not a function")),
                };
                match legacy_regex(&text) {
                    Some(p) => p,
                    None => return Err(err(format!("Invalid regex source {text}"))),
                }
            };
            return Ok(mk(
                Kind::RegExp,
                with(
                    args,
                    vec![(
                        Prop::value,
                        Val::Regex(Rc::new((
                            Rc::from(source.as_str()),
                            Rc::from(flags.as_str()),
                        ))),
                    )],
                ),
            ));
        }
        let bigint = m.get_prop("bigint")?;
        if let JsValue::Str(bi) = &bigint {
            return Ok(mk(
                Kind::BigInt,
                with(
                    args,
                    vec![
                        (Prop::value, Val::Str(bi.clone())),
                        (Prop::raw, cv(&m.get_prop("raw")?)),
                    ],
                ),
            ));
        }
        Ok(match &val {
            JsValue::Null => mk(Kind::Null, args),
            JsValue::Str(s) => mk(
                Kind::String,
                with(
                    args,
                    vec![
                        (Prop::quote, Val::str("\"")),
                        (Prop::value, Val::Str(s.clone())),
                    ],
                ),
            ),
            JsValue::Num(n) => {
                let raw = m.get_prop("raw")?;
                let raw = if raw.truthy() {
                    cv(&raw)
                } else {
                    Val::str(&number_to_string(*n))
                };
                mk(
                    Kind::Number,
                    with(args, vec![(Prop::value, Val::Num(*n)), (Prop::raw, raw)]),
                )
            }
            JsValue::Bool(b) => mk(if *b { Kind::True } else { Kind::False }, args),
            _ => Val::Undef,
        })
    }
}

/// `new AST_TryBlock(from_moz(M.block))`: the constructor takes the block's own properties.
fn block_like(kind: Kind, block: &Val) -> R<Node> {
    let Val::Node(b) = block else {
        return Ok(mkn(kind, vec![]));
    };
    Ok(mkn(
        kind,
        vec![
            (Prop::start, b.get(Prop::start)),
            (Prop::end, b.get(Prop::end)),
            (Prop::body, b.get(Prop::body)),
        ],
    ))
}

/// `M.key.name || String(M.key.value)`.
fn key_text(key: &JsValue) -> R<Val> {
    let name = key.get_prop("name")?;
    if name.truthy() {
        return Ok(cv(&name));
    }
    Ok(Val::str(&string_of(&key.get_prop("value")?)))
}

/// `/^\/(.*)\/(\w*)$/.exec(text)`: the source and flags.
fn legacy_regex(text: &str) -> Option<(String, String)> {
    let rest = text.strip_prefix('/')?;
    let at = rest.rfind('/')?;
    let (source, flags) = (&rest[..at], &rest[at + 1..]);
    let line_end = |c: char| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}');
    if source.contains(line_end) || !flags.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some((source.to_string(), flags.to_string()))
}

/// `normalize_directives`: leading string statements become directives.
fn normalize_directives(mut body: Vec<Val>) -> Vec<Val> {
    for item in body.iter_mut() {
        let Val::Node(n) = item else { break };
        if !n.is(Kind::Statement) {
            break;
        }
        let Val::Node(inner) = n.get(Prop::body) else {
            break;
        };
        if !inner.is(Kind::String) {
            break;
        }
        *item = mk(
            Kind::Directive,
            vec![
                (Prop::start, n.get(Prop::start)),
                (Prop::end, n.get(Prop::end)),
                (Prop::quote, Val::str("\"")),
                (Prop::value, inner.get(Prop::value)),
            ],
        );
    }
    body
}

// ---------------------------------------------------------------------------------------------
// Terser -> ESTree
// ---------------------------------------------------------------------------------------------

pub struct ToMoz {
    stack: Vec<Node>,
    /// `loc.end` from the end token's own end (what acorn writes), where Terser writes `null`.
    ends: bool,
}

/// `node.to_mozilla_ast()`.
pub fn to_mozilla_ast(node: &Node) -> R<JsValue> {
    let mut t = ToMoz {
        stack: Vec::new(),
        ends: false,
    };
    t.to_moz(&Some(node.clone()))
}

/// [`to_mozilla_ast`] with `loc.end` filled in, as acorn's trees have it (for the `-p acorn` stand-in).
pub fn to_mozilla_ast_with_ends(node: &Node) -> R<JsValue> {
    let mut t = ToMoz {
        stack: Vec::new(),
        ends: true,
    };
    t.to_moz(&Some(node.clone()))
}

fn obj(fields: Vec<(&str, JsValue)>) -> JsValue {
    let mut o = Obj::new();
    for (k, v) in fields {
        o.define(k, v);
    }
    JsValue::obj(o)
}

fn text(s: &str) -> JsValue {
    JsValue::str(s)
}

fn val_str(v: &Val) -> JsValue {
    match v {
        Val::Str(s) => JsValue::Str(s.clone()),
        other => vj(other),
    }
}

/// The class whose `to_mozilla_ast` a node gets: the nearest one up the chain that has one.
fn handler(kind: Kind) -> Option<Kind> {
    for c in kind.chain() {
        let h = match c {
            Kind::Boolean | Kind::Null => Kind::Constant,
            Kind::Block => Kind::BlockStatement,
            Kind::Lambda => Kind::Function,
            Kind::EmptyStatement
            | Kind::BlockStatement
            | Kind::If
            | Kind::LabeledStatement
            | Kind::Break
            | Kind::Continue
            | Kind::With
            | Kind::Switch
            | Kind::Return
            | Kind::Throw
            | Kind::While
            | Kind::Do
            | Kind::For
            | Kind::ForIn
            | Kind::ForOf
            | Kind::Await
            | Kind::Yield
            | Kind::Debugger
            | Kind::VarDefLike
            | Kind::This
            | Kind::Super
            | Kind::Conditional
            | Kind::New
            | Kind::Call
            | Kind::DynamicImport
            | Kind::Toplevel
            | Kind::Expansion
            | Kind::PrefixedTemplateString
            | Kind::TemplateString
            | Kind::Defun
            | Kind::Function
            | Kind::Arrow
            | Kind::Destructuring
            | Kind::DefaultAssign
            | Kind::Directive
            | Kind::SimpleStatement
            | Kind::SwitchBranch
            | Kind::Try
            | Kind::Catch
            | Kind::DefinitionsLike
            | Kind::Export
            | Kind::Import
            | Kind::ImportMeta
            | Kind::Sequence
            | Kind::DotHash
            | Kind::PropAccess
            | Kind::Chain
            | Kind::Unary
            | Kind::Binary
            | Kind::Assign
            | Kind::PrivateIn
            | Kind::Array
            | Kind::Object
            | Kind::ObjectProperty
            | Kind::ObjectKeyVal
            | Kind::ConciseMethod
            | Kind::PrivateMethod
            | Kind::Class
            | Kind::ClassStaticBlock
            | Kind::NewTarget
            | Kind::Symbol
            | Kind::RegExp
            | Kind::Constant
            | Kind::Atom
            | Kind::BigInt
            | Kind::Hole => c,
            _ => continue,
        };
        return Some(h);
    }
    None
}

/// `node.print_to_string()`: a readonly stream, so no comments.
fn print_str(n: &Node) -> R<String> {
    let mut out = crate::output::OutputStream::new(None).map_err(err)?;
    n.print(&mut out, false);
    if let Some(e) = out.error() {
        return Err(Thrown::type_error(e));
    }
    Ok(out.get())
}

fn key_name(key: &Val) -> Val {
    match key {
        Val::Str(_) => key.clone(),
        Val::Node(n) => n.get(Prop::name),
        _ => Val::Undef,
    }
}

#[allow(clippy::wrong_self_convention)]
impl ToMoz {
    fn to_moz(&mut self, node: &Option<Node>) -> R<JsValue> {
        let Some(n) = node else {
            return Ok(JsValue::Null);
        };
        self.stack.push(n.clone());
        let r = self.convert(n);
        self.stack.pop();
        r
    }

    fn tv(&mut self, v: &Val) -> R<JsValue> {
        self.to_moz(&v.as_node())
    }

    fn tp(&mut self, n: &Node, p: Prop) -> R<JsValue> {
        self.to_moz(&n.node(p))
    }

    fn tl(&mut self, n: &Node, p: Prop) -> R<JsValue> {
        let mut out = Vec::new();
        for c in list_vals(&n.get(p)) {
            out.push(self.tv(&c)?);
        }
        Ok(JsValue::arr(out))
    }

    fn parent(&self) -> Option<Node> {
        let len = self.stack.len();
        if len >= 2 {
            Some(self.stack[len - 2].clone())
        } else {
            None
        }
    }

    fn in_destructuring(&self) -> bool {
        self.stack.iter().any(|n| n.is(Kind::Destructuring))
    }

    /// A location for something that starts where `n` does and ends there too.
    fn key_loc(&self, n: &Node, moz: JsValue) -> JsValue {
        let Val::Token(start) = n.get(Prop::start) else {
            return moz;
        };
        if start.line == 0 {
            return moz;
        }
        let at = || {
            obj(vec![
                ("line", JsValue::Num(start.line as f64)),
                ("column", JsValue::Num(start.col as f64)),
            ])
        };
        let mut o = Obj::new();
        o.define("start", at());
        o.define("end", at());
        if let Some(f) = &start.file
            && !f.is_empty()
        {
            o.define("source", JsValue::Str(f.clone()));
        }
        let _ = moz.set_prop("loc", JsValue::obj(o));
        moz
    }

    /// `set_moz_loc`.
    fn loc(&self, n: &Node, moz: JsValue) -> JsValue {
        let (Val::Token(start), Val::Token(end)) = (n.get(Prop::start), n.get(Prop::end)) else {
            return moz;
        };
        if start.line != 0 {
            let mut o = Obj::new();
            o.define(
                "start",
                obj(vec![
                    ("line", JsValue::Num(start.line as f64)),
                    ("column", JsValue::Num(start.col as f64)),
                ]),
            );
            if self.ends && end.end_at.get().0 != 0 {
                let (line, col) = end.end_at.get();
                o.define(
                    "end",
                    obj(vec![
                        ("line", JsValue::Num(line as f64)),
                        ("column", JsValue::Num(col as f64)),
                    ]),
                );
            } else {
                o.define("end", JsValue::Null);
            }
            if let Some(f) = &start.file
                && !f.is_empty()
            {
                o.define("source", JsValue::Str(f.clone()));
            }
            let _ = moz.set_prop("loc", JsValue::obj(o));
        }
        moz
    }

    fn convert(&mut self, n: &Node) -> R<JsValue> {
        let Some(h) = handler(n.kind()) else {
            return Err(Thrown::type_error("node.to_mozilla_ast is not a function"));
        };
        if h == Kind::Hole {
            return Ok(JsValue::Null);
        }
        let moz = self.handle(h, n)?;
        Ok(self.loc(n, moz))
    }

    fn scope(&mut self, ty: &str, n: &Node) -> R<JsValue> {
        let nodes = n.nodes(Prop::body);
        let mut body = Vec::new();
        for c in &nodes {
            body.push(self.to_moz(&Some(c.clone()))?);
        }
        if let Some(first) = nodes.first()
            && first.is(Kind::SimpleStatement)
            && first.node(Prop::body).is_some_and(|b| b.is(Kind::String))
        {
            let empty = mkn(
                Kind::EmptyStatement,
                vec![
                    (Prop::start, first.get(Prop::start)),
                    (Prop::end, first.get(Prop::end)),
                ],
            );
            body.insert(0, self.to_moz(&Some(empty))?);
        }
        Ok(obj(vec![("type", text(ty)), ("body", JsValue::arr(body))]))
    }

    fn block(&mut self, n: &Node) -> R<JsValue> {
        Ok(obj(vec![
            ("type", text("BlockStatement")),
            ("body", self.tl(n, Prop::body)?),
        ]))
    }

    fn pattern(&mut self, n: &Node) -> R<JsValue> {
        if n.is(Kind::Expansion) {
            let e = n.node(Prop::expression);
            let arg = match e {
                Some(e) => self.pattern(&e)?,
                None => return Err(Thrown::type_error("Cannot read properties of undefined")),
            };
            return Ok(obj(vec![("type", text("RestElement")), ("argument", arg)]));
        }
        if n.is(Kind::Symbol)
            || n.is(Kind::Destructuring)
            || n.is(Kind::DefaultAssign)
            || n.is(Kind::PropAccess)
        {
            return self.to_moz(&Some(n.clone()));
        }
        Err(err(&n.kind().name()[4..]))
    }

    fn patterns(&mut self, n: &Node, p: Prop) -> R<JsValue> {
        let mut out = Vec::new();
        for c in n.nodes(p) {
            out.push(self.pattern(&c)?);
        }
        Ok(JsValue::arr(out))
    }

    fn property_key(
        &mut self,
        key: &Val,
        computed: bool,
        quote: &Val,
        value: &Val,
    ) -> R<(bool, JsValue)> {
        if computed {
            return Ok((false, self.tv(key)?));
        }
        let name = key_name(key);
        let here = self.stack.last().cloned();
        let name_js = val_str(&name);
        let name_text = match &name {
            Val::Str(s) => Some(s.to_string()),
            _ => None,
        };
        let moz_key;
        let mut identifier = false;
        if quote.truthy() {
            let raw = json_stringify(&name_js, 0).unwrap_or_default();
            moz_key = obj(vec![
                ("type", text("Literal")),
                ("value", name_js.clone()),
                ("raw", text(&raw)),
            ]);
        } else if let Some(t) = &name_text
            && number_to_string(string_to_number(t)) == *t
            && string_to_number(t) >= 0.0
        {
            let num = JsValue::Num(string_to_number(t));
            let raw = json_stringify(&num, 0).unwrap_or_default();
            moz_key = obj(vec![
                ("type", text("Literal")),
                ("value", num),
                ("raw", text(&raw)),
            ]);
        } else {
            identifier = true;
            moz_key = obj(vec![
                ("type", text("Identifier")),
                ("name", name_js.clone()),
            ]);
        }
        // acorn's key has a location of its own (the start is the property's, the best this tree knows)
        let moz_key = match (&here, self.ends) {
            (Some(n), true) => self.key_loc(n, moz_key),
            _ => moz_key,
        };
        let shorthand = identifier
            && match (&name_text, value) {
                (Some(k), Val::Node(v)) => {
                    let same = |x: &Val| matches!(x, Val::Str(s) if &**s == k.as_str());
                    (v.is(Kind::Symbol) && same(&v.get(Prop::name)))
                        || (v.is(Kind::DefaultAssign)
                            && v.node(Prop::left).is_some_and(|l| same(&l.get(Prop::name))))
                }
                _ => false,
            };
        Ok((shorthand, moz_key))
    }

    fn import_attributes(&mut self, attrs: &Val) -> R<JsValue> {
        let mut out = Vec::new();
        if let Val::Node(a) = attrs {
            for p in a.nodes(Prop::properties) {
                let key = p.get(Prop::key);
                let key_moz = match &key {
                    Val::Str(k) if is_basic_identifier_string(k) => obj(vec![
                        ("type", text("Identifier")),
                        ("name", JsValue::Str(k.clone())),
                    ]),
                    other => {
                        let k = val_str(other);
                        let raw = json_stringify(&k, 0).unwrap_or_default();
                        obj(vec![
                            ("type", text("Literal")),
                            ("value", k),
                            ("raw", text(&raw)),
                        ])
                    }
                };
                let value = self.tp(&p, Prop::value)?;
                out.push(obj(vec![
                    ("type", text("ImportAttribute")),
                    ("key", key_moz),
                    ("value", value),
                ]));
            }
        }
        Ok(JsValue::arr(out))
    }

    fn handle(&mut self, h: Kind, m: &Node) -> R<JsValue> {
        Ok(match h {
            Kind::EmptyStatement => obj(vec![("type", text("EmptyStatement"))]),
            Kind::BlockStatement => self.block(m)?,
            Kind::If => obj(vec![
                ("type", text("IfStatement")),
                ("test", self.tp(m, Prop::condition)?),
                ("consequent", self.tp(m, Prop::body)?),
                ("alternate", self.tp(m, Prop::alternative)?),
            ]),
            Kind::LabeledStatement => obj(vec![
                ("type", text("LabeledStatement")),
                ("label", self.tp(m, Prop::label)?),
                ("body", self.tp(m, Prop::body)?),
            ]),
            Kind::Break => obj(vec![
                ("type", text("BreakStatement")),
                ("label", self.tp(m, Prop::label)?),
            ]),
            Kind::Continue => obj(vec![
                ("type", text("ContinueStatement")),
                ("label", self.tp(m, Prop::label)?),
            ]),
            Kind::With => obj(vec![
                ("type", text("WithStatement")),
                ("object", self.tp(m, Prop::expression)?),
                ("body", self.tp(m, Prop::body)?),
            ]),
            Kind::Switch => obj(vec![
                ("type", text("SwitchStatement")),
                ("discriminant", self.tp(m, Prop::expression)?),
                ("cases", self.tl(m, Prop::body)?),
            ]),
            Kind::Return => obj(vec![
                ("type", text("ReturnStatement")),
                ("argument", self.tp(m, Prop::value)?),
            ]),
            Kind::Throw => obj(vec![
                ("type", text("ThrowStatement")),
                ("argument", self.tp(m, Prop::value)?),
            ]),
            Kind::While => obj(vec![
                ("type", text("WhileStatement")),
                ("test", self.tp(m, Prop::condition)?),
                ("body", self.tp(m, Prop::body)?),
            ]),
            Kind::Do => obj(vec![
                ("type", text("DoWhileStatement")),
                ("test", self.tp(m, Prop::condition)?),
                ("body", self.tp(m, Prop::body)?),
            ]),
            Kind::For => obj(vec![
                ("type", text("ForStatement")),
                ("init", self.tp(m, Prop::init)?),
                ("test", self.tp(m, Prop::condition)?),
                ("update", self.tp(m, Prop::step)?),
                ("body", self.tp(m, Prop::body)?),
            ]),
            Kind::ForIn => obj(vec![
                ("type", text("ForInStatement")),
                ("left", self.tp(m, Prop::init)?),
                ("right", self.tp(m, Prop::object)?),
                ("body", self.tp(m, Prop::body)?),
            ]),
            Kind::ForOf => obj(vec![
                ("type", text("ForOfStatement")),
                ("left", self.tp(m, Prop::init)?),
                ("right", self.tp(m, Prop::object)?),
                ("body", self.tp(m, Prop::body)?),
                ("await", vj(&m.get(Prop::await_))),
            ]),
            Kind::Await => obj(vec![
                ("type", text("AwaitExpression")),
                ("argument", self.tp(m, Prop::expression)?),
            ]),
            Kind::Yield => obj(vec![
                ("type", text("YieldExpression")),
                ("argument", self.tp(m, Prop::expression)?),
                ("delegate", vj(&m.get(Prop::is_star))),
            ]),
            Kind::Debugger => obj(vec![("type", text("DebuggerStatement"))]),
            Kind::VarDefLike => obj(vec![
                ("type", text("VariableDeclarator")),
                ("id", self.tp(m, Prop::name)?),
                ("init", self.tp(m, Prop::value)?),
            ]),
            Kind::This => obj(vec![("type", text("ThisExpression"))]),
            Kind::Super => obj(vec![("type", text("Super"))]),
            Kind::Conditional => obj(vec![
                ("type", text("ConditionalExpression")),
                ("test", self.tp(m, Prop::condition)?),
                ("consequent", self.tp(m, Prop::consequent)?),
                ("alternate", self.tp(m, Prop::alternative)?),
            ]),
            Kind::New => obj(vec![
                ("type", text("NewExpression")),
                ("callee", self.tp(m, Prop::expression)?),
                ("arguments", self.tl(m, Prop::args)?),
            ]),
            Kind::Call => obj(vec![
                ("type", text("CallExpression")),
                ("callee", self.tp(m, Prop::expression)?),
                ("optional", vj(&m.get(Prop::optional))),
                ("arguments", self.tl(m, Prop::args)?),
            ]),
            Kind::DynamicImport => {
                let mut moz = Vec::new();
                for a in m.nodes(Prop::args) {
                    moz.push(self.to_moz(&Some(a))?);
                }
                let mut it = moz.into_iter();
                let source = it.next().unwrap_or(JsValue::Undef);
                let options = it.next();
                obj(vec![
                    ("type", text("ImportExpression")),
                    ("source", source),
                    (
                        "options",
                        options.filter(|o| o.truthy()).unwrap_or(JsValue::Null),
                    ),
                    ("phase", vj(&m.get(Prop::phase))),
                ])
            }
            Kind::Toplevel => self.scope("Program", m)?,
            Kind::Expansion => obj(vec![
                (
                    "type",
                    text(if self.in_destructuring() {
                        "RestElement"
                    } else {
                        "SpreadElement"
                    }),
                ),
                ("argument", self.tp(m, Prop::expression)?),
            ]),
            Kind::PrefixedTemplateString => obj(vec![
                ("type", text("TaggedTemplateExpression")),
                ("tag", self.tp(m, Prop::prefix)?),
                ("quasi", self.tp(m, Prop::template_string)?),
            ]),
            Kind::TemplateString => {
                let segments = list_vals(&m.get(Prop::segments));
                let mut quasis = Vec::new();
                let mut expressions = Vec::new();
                for (i, s) in segments.iter().enumerate() {
                    if i % 2 != 0 {
                        expressions.push(self.tv(s)?);
                    } else {
                        let n = s.as_node();
                        let (raw, cooked) = match &n {
                            Some(n) => (n.get(Prop::raw), n.get(Prop::value)),
                            None => (Val::Undef, Val::Undef),
                        };
                        quasis.push(obj(vec![
                            ("type", text("TemplateElement")),
                            (
                                "value",
                                obj(vec![("raw", val_str(&raw)), ("cooked", val_str(&cooked))]),
                            ),
                            ("tail", JsValue::Bool(i == segments.len() - 1)),
                        ]));
                    }
                }
                obj(vec![
                    ("type", text("TemplateLiteral")),
                    ("quasis", JsValue::arr(quasis)),
                    ("expressions", JsValue::arr(expressions)),
                ])
            }
            Kind::Defun => obj(vec![
                ("type", text("FunctionDeclaration")),
                ("id", self.tp(m, Prop::name)?),
                ("params", self.patterns(m, Prop::argnames)?),
                ("generator", vj(&m.get(Prop::is_generator))),
                ("async", vj(&m.get(Prop::async_))),
                ("body", self.scope("BlockStatement", m)?),
            ]),
            Kind::Function => obj(vec![
                ("type", text("FunctionExpression")),
                ("id", self.tp(m, Prop::name)?),
                ("params", self.patterns(m, Prop::argnames)?),
                (
                    "generator",
                    JsValue::Bool(m.get(Prop::is_generator).truthy()),
                ),
                ("async", JsValue::Bool(m.get(Prop::async_).truthy())),
                ("body", self.scope("BlockStatement", m)?),
            ]),
            Kind::Arrow => {
                let body_nodes = m.nodes(Prop::body);
                let single = body_nodes.len() == 1
                    && body_nodes[0].is(Kind::Return)
                    && body_nodes[0].get(Prop::value).truthy();
                let body = if single {
                    self.tv(&body_nodes[0].get(Prop::value))?
                } else {
                    obj(vec![
                        ("type", text("BlockStatement")),
                        ("body", self.tl(m, Prop::body)?),
                    ])
                };
                obj(vec![
                    ("type", text("ArrowFunctionExpression")),
                    ("params", self.patterns(m, Prop::argnames)?),
                    ("async", vj(&m.get(Prop::async_))),
                    ("body", body),
                ])
            }
            Kind::Destructuring => {
                if m.get(Prop::is_array).truthy() {
                    let mut elements = Vec::new();
                    for c in m.nodes(Prop::names) {
                        elements.push(if c.is(Kind::Hole) {
                            JsValue::Null
                        } else {
                            self.pattern(&c)?
                        });
                    }
                    obj(vec![
                        ("type", text("ArrayPattern")),
                        ("elements", JsValue::arr(elements)),
                    ])
                } else {
                    let mut properties = Vec::new();
                    for c in m.nodes(Prop::names) {
                        if c.is(Kind::ObjectKeyVal) {
                            let computed = computed_key(&c);
                            let (shorthand, key) = self.property_key(
                                &c.get(Prop::key),
                                computed,
                                &c.get(Prop::quote),
                                &c.get(Prop::value),
                            )?;
                            let value = match c.node(Prop::value) {
                                Some(v) => self.pattern(&v)?,
                                None => {
                                    return Err(Thrown::type_error(
                                        "Cannot read properties of undefined (reading 'TYPE')",
                                    ));
                                }
                            };
                            properties.push(obj(vec![
                                ("type", text("Property")),
                                ("computed", JsValue::Bool(computed)),
                                ("kind", text("init")),
                                ("key", key),
                                ("method", JsValue::Bool(false)),
                                ("shorthand", JsValue::Bool(shorthand)),
                                ("value", value),
                            ]));
                        } else {
                            properties.push(self.pattern(&c)?);
                        }
                    }
                    obj(vec![
                        ("type", text("ObjectPattern")),
                        ("properties", JsValue::arr(properties)),
                    ])
                }
            }
            Kind::DefaultAssign => {
                let left = match m.node(Prop::left) {
                    Some(l) => self.pattern(&l)?,
                    None => {
                        return Err(Thrown::type_error(
                            "Cannot read properties of undefined (reading 'TYPE')",
                        ));
                    }
                };
                obj(vec![
                    ("type", text("AssignmentPattern")),
                    ("left", left),
                    ("right", self.tp(m, Prop::right)?),
                ])
            }
            Kind::Directive => {
                let value = val_str(&m.get(Prop::value));
                obj(vec![
                    ("type", text("ExpressionStatement")),
                    (
                        "expression",
                        obj(vec![
                            ("type", text("Literal")),
                            ("value", value.clone()),
                            ("raw", text(&print_str(m)?)),
                        ]),
                    ),
                    ("directive", value),
                ])
            }
            Kind::SimpleStatement => obj(vec![
                ("type", text("ExpressionStatement")),
                ("expression", self.tp(m, Prop::body)?),
            ]),
            Kind::SwitchBranch => obj(vec![
                ("type", text("SwitchCase")),
                ("test", self.tp(m, Prop::expression)?),
                ("consequent", self.tl(m, Prop::body)?),
            ]),
            Kind::Try => {
                let block = match m.node(Prop::body) {
                    Some(b) => self.block(&b)?,
                    None => {
                        return Err(Thrown::type_error(
                            "Cannot read properties of undefined (reading 'body')",
                        ));
                    }
                };
                obj(vec![
                    ("type", text("TryStatement")),
                    ("block", block),
                    ("handler", self.tp(m, Prop::bcatch)?),
                    ("guardedHandlers", JsValue::arr(vec![])),
                    ("finalizer", self.tp(m, Prop::bfinally)?),
                ])
            }
            Kind::Catch => {
                let param = match m.node(Prop::argname) {
                    Some(a) => self.pattern(&a)?,
                    None => JsValue::Null,
                };
                obj(vec![
                    ("type", text("CatchClause")),
                    ("param", param),
                    ("body", self.block(m)?),
                ])
            }
            Kind::DefinitionsLike => {
                let kind = if m.is(Kind::Const) {
                    "const"
                } else if m.is(Kind::Let) {
                    "let"
                } else if m.is(Kind::Using) {
                    if m.get(Prop::await_).truthy() {
                        "await using"
                    } else {
                        "using"
                    }
                } else {
                    "var"
                };
                obj(vec![
                    ("type", text("VariableDeclaration")),
                    ("kind", text(kind)),
                    ("declarations", self.tl(m, Prop::definitions)?),
                ])
            }
            Kind::Export => self.export(m)?,
            Kind::Import => self.import(m)?,
            Kind::ImportMeta => obj(vec![
                ("type", text("MetaProperty")),
                (
                    "meta",
                    obj(vec![("type", text("Identifier")), ("name", text("import"))]),
                ),
                (
                    "property",
                    obj(vec![("type", text("Identifier")), ("name", text("meta"))]),
                ),
            ]),
            Kind::Sequence => obj(vec![
                ("type", text("SequenceExpression")),
                ("expressions", self.tl(m, Prop::expressions)?),
            ]),
            Kind::DotHash => obj(vec![
                ("type", text("MemberExpression")),
                ("object", self.tp(m, Prop::expression)?),
                ("computed", JsValue::Bool(false)),
                (
                    "property",
                    obj(vec![
                        ("type", text("PrivateIdentifier")),
                        ("name", val_str(&m.get(Prop::property))),
                    ]),
                ),
                ("optional", vj(&m.get(Prop::optional))),
            ]),
            Kind::PropAccess => {
                let computed = m.is(Kind::Sub);
                let object = self.tp(m, Prop::expression)?;
                let property = if computed {
                    self.tp(m, Prop::property)?
                } else {
                    obj(vec![
                        ("type", text("Identifier")),
                        ("name", val_str(&m.get(Prop::property))),
                    ])
                };
                obj(vec![
                    ("type", text("MemberExpression")),
                    ("object", object),
                    ("computed", JsValue::Bool(computed)),
                    ("property", property),
                    ("optional", vj(&m.get(Prop::optional))),
                ])
            }
            Kind::Chain => obj(vec![
                ("type", text("ChainExpression")),
                ("expression", self.tp(m, Prop::expression)?),
            ]),
            Kind::Unary => {
                let op = m.get(Prop::operator);
                let update = matches!(op.as_str_val(), Some("++" | "--"));
                obj(vec![
                    (
                        "type",
                        text(if update {
                            "UpdateExpression"
                        } else {
                            "UnaryExpression"
                        }),
                    ),
                    ("operator", val_str(&op)),
                    ("prefix", JsValue::Bool(m.is(Kind::UnaryPrefix))),
                    ("argument", self.tp(m, Prop::expression)?),
                ])
            }
            Kind::Binary => {
                let op = m.get(Prop::operator);
                if op.as_str_val() == Some("=") && self.in_destructuring() {
                    return Ok(obj(vec![
                        ("type", text("AssignmentPattern")),
                        ("left", self.tp(m, Prop::left)?),
                        ("right", self.tp(m, Prop::right)?),
                    ]));
                }
                let logical = matches!(op.as_str_val(), Some("&&" | "||" | "??"));
                obj(vec![
                    (
                        "type",
                        text(if logical {
                            "LogicalExpression"
                        } else {
                            "BinaryExpression"
                        }),
                    ),
                    ("left", self.tp(m, Prop::left)?),
                    ("operator", val_str(&op)),
                    ("right", self.tp(m, Prop::right)?),
                ])
            }
            Kind::Assign => obj(vec![
                ("type", text("AssignmentExpression")),
                ("operator", val_str(&m.get(Prop::operator))),
                ("left", self.tp(m, Prop::left)?),
                ("right", self.tp(m, Prop::right)?),
            ]),
            Kind::PrivateIn => {
                let name = m
                    .node(Prop::key)
                    .map_or(JsValue::Undef, |k| val_str(&k.get(Prop::name)));
                obj(vec![
                    ("type", text("BinaryExpression")),
                    (
                        "left",
                        obj(vec![("type", text("PrivateIdentifier")), ("name", name)]),
                    ),
                    ("operator", text("in")),
                    ("right", self.tp(m, Prop::value)?),
                ])
            }
            Kind::Array => obj(vec![
                ("type", text("ArrayExpression")),
                ("elements", self.tl(m, Prop::elements)?),
            ]),
            Kind::Object => obj(vec![
                ("type", text("ObjectExpression")),
                ("properties", self.tl(m, Prop::properties)?),
            ]),
            Kind::ObjectProperty => self.object_property(m)?,
            Kind::ObjectKeyVal => {
                let computed = computed_key(m);
                let (shorthand, key) = self.property_key(
                    &m.get(Prop::key),
                    computed,
                    &m.get(Prop::quote),
                    &m.get(Prop::value),
                )?;
                obj(vec![
                    ("type", text("Property")),
                    ("computed", JsValue::Bool(computed)),
                    ("shorthand", JsValue::Bool(shorthand)),
                    ("method", JsValue::Bool(false)),
                    ("kind", text("init")),
                    ("key", key),
                    ("value", self.tp(m, Prop::value)?),
                ])
            }
            Kind::ConciseMethod => {
                let computed = computed_key(m);
                let (_, key) = self.property_key(
                    &m.get(Prop::key),
                    computed,
                    &m.get(Prop::quote),
                    &m.get(Prop::value),
                )?;
                let parent = self.parent();
                if parent.as_ref().is_some_and(|p| p.is(Kind::Object)) {
                    obj(vec![
                        ("type", text("Property")),
                        ("kind", text("init")),
                        ("computed", JsValue::Bool(computed)),
                        ("method", JsValue::Bool(true)),
                        ("shorthand", JsValue::Bool(false)),
                        ("key", key),
                        ("value", self.tp(m, Prop::value)?),
                    ])
                } else {
                    let is_constructor = !computed
                        && m.node(Prop::key)
                            .is_some_and(|k| k.get(Prop::name).as_str_val() == Some("constructor"));
                    obj(vec![
                        ("type", text("MethodDefinition")),
                        (
                            "kind",
                            text(if is_constructor {
                                "constructor"
                            } else {
                                "method"
                            }),
                        ),
                        ("computed", JsValue::Bool(computed)),
                        ("key", key),
                        ("value", self.tp(m, Prop::value)?),
                        ("static", vj(&m.get(Prop::static_))),
                    ])
                }
            }
            Kind::PrivateMethod => obj(vec![
                ("type", text("MethodDefinition")),
                ("kind", text("method")),
                ("key", private_key(m)),
                ("value", self.tp(m, Prop::value)?),
                ("computed", JsValue::Bool(false)),
                ("static", vj(&m.get(Prop::static_))),
            ]),
            Kind::Class => {
                let ty = if m.is(Kind::ClassExpression) {
                    "ClassExpression"
                } else {
                    "ClassDeclaration"
                };
                let super_class = self.tp(m, Prop::extends_)?;
                let id = if m.get(Prop::name).truthy() {
                    self.tp(m, Prop::name)?
                } else {
                    JsValue::Null
                };
                obj(vec![
                    ("type", text(ty)),
                    ("superClass", super_class),
                    ("id", id),
                    (
                        "body",
                        obj(vec![
                            ("type", text("ClassBody")),
                            ("body", self.tl(m, Prop::properties)?),
                        ]),
                    ),
                ])
            }
            Kind::ClassStaticBlock => obj(vec![
                ("type", text("StaticBlock")),
                ("body", self.tl(m, Prop::body)?),
            ]),
            Kind::NewTarget => obj(vec![
                ("type", text("MetaProperty")),
                (
                    "meta",
                    obj(vec![("type", text("Identifier")), ("name", text("new"))]),
                ),
                (
                    "property",
                    obj(vec![("type", text("Identifier")), ("name", text("target"))]),
                ),
            ]),
            Kind::Symbol => {
                let parent = self.parent();
                let quoted_method = m.is(Kind::SymbolMethod)
                    && parent.as_ref().is_some_and(|p| p.get(Prop::quote).truthy());
                let quoted_foreign = (m.is(Kind::SymbolImportForeign)
                    || m.is(Kind::SymbolExportForeign)
                    || m.is(Kind::SymbolExport))
                    && m.get(Prop::quote).truthy();
                if quoted_method || quoted_foreign {
                    return Ok(obj(vec![
                        ("type", text("Literal")),
                        ("value", val_str(&m.get(Prop::name))),
                    ]));
                }
                let name = match m.definition() {
                    Some(def) => match &def.borrow().mangled_name {
                        Some(mangled) if !mangled.is_empty() => JsValue::Str(mangled.clone()),
                        _ => JsValue::Str(def.borrow().name.clone()),
                    },
                    None => val_str(&m.get(Prop::name)),
                };
                obj(vec![("type", text("Identifier")), ("name", name)])
            }
            Kind::RegExp => {
                let (source, flags) = match m.get(Prop::value) {
                    Val::Regex(r) => (JsValue::Str(r.0.clone()), JsValue::Str(r.1.clone())),
                    _ => (JsValue::Undef, JsValue::Undef),
                };
                obj(vec![
                    ("type", text("Literal")),
                    ("value", JsValue::Null),
                    ("raw", text(&print_str(m)?)),
                    ("regex", obj(vec![("pattern", source), ("flags", flags)])),
                ])
            }
            Kind::Constant => {
                let raw = m.get(Prop::raw);
                let raw = if raw.truthy() {
                    val_str(&raw)
                } else {
                    text(&print_str(m)?)
                };
                // `true`, `false` and `null` keep their value on the prototype
                let value = match m.kind() {
                    Kind::True => JsValue::Bool(true),
                    Kind::False => JsValue::Bool(false),
                    Kind::Null => JsValue::Null,
                    _ => val_str(&m.get(Prop::value)),
                };
                obj(vec![
                    ("type", text("Literal")),
                    ("value", value),
                    ("raw", raw),
                ])
            }
            Kind::Atom => {
                let name = match m.kind() {
                    Kind::NaN => "NaN",
                    Kind::Infinity => "Infinity",
                    _ => "undefined",
                };
                obj(vec![("type", text("Identifier")), ("name", text(name))])
            }
            Kind::BigInt => {
                let value = m.get(Prop::value);
                let bigint = match &value {
                    Val::Str(s) => match BigInt::parse(s) {
                        Some(b) => JsValue::str(&b.to_decimal()),
                        None => {
                            return Err(Thrown::new(
                                "SyntaxError",
                                format!("Cannot convert {s} to a BigInt"),
                            ));
                        }
                    },
                    other => val_str(other),
                };
                obj(vec![
                    ("type", text("Literal")),
                    ("value", JsValue::Null),
                    ("bigint", bigint),
                    ("raw", val_str(&m.get(Prop::raw))),
                ])
            }
            _ => return Err(Thrown::type_error("node.to_mozilla_ast is not a function")),
        })
    }

    fn export(&mut self, m: &Node) -> R<JsValue> {
        let names = m.get(Prop::exported_names);
        if names.truthy() {
            let list = list_vals(&names);
            let first = list.first().and_then(Val::as_node);
            if let Some(first) = &first {
                let name = first.node(Prop::name);
                let is_star = name.as_ref().is_some_and(|n| {
                    n.get(Prop::name).as_str_val() == Some("*") && !n.get(Prop::quote).truthy()
                });
                if is_star {
                    let foreign = first.node(Prop::foreign_name);
                    let exported = match &foreign {
                        Some(f)
                            if f.get(Prop::name).as_str_val() == Some("*")
                                && !f.get(Prop::quote).truthy() =>
                        {
                            JsValue::Null
                        }
                        other => self.to_moz(&other.clone())?,
                    };
                    let source = self.tp(m, Prop::module_name)?;
                    let attributes = self.import_attributes(&m.get(Prop::attributes))?;
                    return Ok(obj(vec![
                        ("type", text("ExportAllDeclaration")),
                        ("source", source),
                        ("exported", exported),
                        ("attributes", attributes),
                    ]));
                }
            }
            let mut specifiers = Vec::new();
            for mapping in list.iter().filter_map(Val::as_node) {
                specifiers.push(obj(vec![
                    ("type", text("ExportSpecifier")),
                    ("exported", self.tp(&mapping, Prop::foreign_name)?),
                    ("local", self.tp(&mapping, Prop::name)?),
                ]));
            }
            return Ok(obj(vec![
                ("type", text("ExportNamedDeclaration")),
                ("specifiers", JsValue::arr(specifiers)),
                ("declaration", self.tp(m, Prop::exported_definition)?),
                ("source", self.tp(m, Prop::module_name)?),
                (
                    "attributes",
                    self.import_attributes(&m.get(Prop::attributes))?,
                ),
            ]));
        }
        let declaration = {
            let v = m.get(Prop::exported_value);
            if v.truthy() {
                v
            } else {
                m.get(Prop::exported_definition)
            }
        };
        if m.get(Prop::is_default).truthy() {
            Ok(obj(vec![
                ("type", text("ExportDefaultDeclaration")),
                ("declaration", self.tv(&declaration)?),
            ]))
        } else {
            Ok(obj(vec![
                ("type", text("ExportNamedDeclaration")),
                ("declaration", self.tv(&declaration)?),
                ("specifiers", JsValue::arr(vec![])),
                ("source", JsValue::Null),
            ]))
        }
    }

    fn import(&mut self, m: &Node) -> R<JsValue> {
        let mut specifiers = Vec::new();
        if m.get(Prop::imported_name).truthy() {
            specifiers.push(obj(vec![
                ("type", text("ImportDefaultSpecifier")),
                ("local", self.tp(m, Prop::imported_name)?),
            ]));
        }
        let names = m.get(Prop::imported_names);
        if names.truthy() {
            let list: Vec<Node> = list_vals(&names).iter().filter_map(Val::as_node).collect();
            let first_foreign = list.first().and_then(|n| n.node(Prop::foreign_name));
            let star = first_foreign.as_ref().is_some_and(|f| {
                f.get(Prop::name).as_str_val() == Some("*") && !f.get(Prop::quote).truthy()
            });
            if star {
                specifiers.push(obj(vec![
                    ("type", text("ImportNamespaceSpecifier")),
                    ("local", self.tp(&list[0], Prop::name)?),
                ]));
            } else {
                for mapping in &list {
                    specifiers.push(obj(vec![
                        ("type", text("ImportSpecifier")),
                        ("local", self.tp(mapping, Prop::name)?),
                        ("imported", self.tp(mapping, Prop::foreign_name)?),
                    ]));
                }
            }
        }
        let source = self.tp(m, Prop::module_name)?;
        let attributes = self.import_attributes(&m.get(Prop::attributes))?;
        let moz = obj(vec![
            ("type", text("ImportDeclaration")),
            ("specifiers", JsValue::arr(specifiers)),
            ("source", source),
            ("attributes", attributes),
        ]);
        let phase = m.get(Prop::phase);
        if phase.truthy() {
            moz.set_prop("phase", val_str(&phase))?;
        }
        Ok(moz)
    }

    /// `To_Moz_Property`: getters, setters, class fields and private members.
    fn object_property(&mut self, m: &Node) -> R<JsValue> {
        let computed = computed_key(m);
        let (shorthand, key) = self.property_key(
            &m.get(Prop::key),
            computed,
            &m.get(Prop::quote),
            &m.get(Prop::value),
        )?;
        let kind = if m.is(Kind::ObjectGetter) {
            Some("get")
        } else if m.is(Kind::ObjectSetter) {
            Some("set")
        } else {
            None
        };
        let kind_js = kind.map_or(JsValue::Undef, text);
        if m.is(Kind::PrivateGetter) || m.is(Kind::PrivateSetter) {
            let k = if m.is(Kind::PrivateGetter) {
                "get"
            } else {
                "set"
            };
            return Ok(obj(vec![
                ("type", text("MethodDefinition")),
                ("computed", JsValue::Bool(false)),
                ("kind", text(k)),
                ("static", vj(&m.get(Prop::static_))),
                ("key", private_key(m)),
                ("value", self.tp(m, Prop::value)?),
            ]));
        }
        if m.is(Kind::ClassPrivateProperty) {
            return Ok(obj(vec![
                ("type", text("PropertyDefinition")),
                ("key", private_key(m)),
                ("value", self.tp(m, Prop::value)?),
                ("computed", JsValue::Bool(false)),
                ("static", vj(&m.get(Prop::static_))),
            ]));
        }
        if m.is(Kind::ClassProperty) {
            return Ok(obj(vec![
                ("type", text("PropertyDefinition")),
                ("key", key),
                ("value", self.tp(m, Prop::value)?),
                ("computed", JsValue::Bool(computed)),
                ("static", vj(&m.get(Prop::static_))),
            ]));
        }
        if self.parent().is_some_and(|p| p.is(Kind::Class)) {
            return Ok(obj(vec![
                ("type", text("MethodDefinition")),
                ("computed", JsValue::Bool(computed)),
                ("kind", kind_js),
                ("static", vj(&m.get(Prop::static_))),
                ("key", self.tp(m, Prop::key)?),
                ("value", self.tp(m, Prop::value)?),
            ]));
        }
        Ok(obj(vec![
            ("type", text("Property")),
            ("computed", JsValue::Bool(computed)),
            ("method", JsValue::Bool(false)),
            ("shorthand", JsValue::Bool(shorthand)),
            ("kind", kind_js),
            ("key", key),
            ("value", self.tp(m, Prop::value)?),
        ]))
    }
}

/// `{ type: "PrivateIdentifier", name: M.key.name }`.
fn private_key(m: &Node) -> JsValue {
    let name = m
        .node(Prop::key)
        .map_or(JsValue::Undef, |k| val_str(&k.get(Prop::name)));
    obj(vec![("type", text("PrivateIdentifier")), ("name", name)])
}

/// `node.computed_key()`.
fn computed_key(n: &Node) -> bool {
    let key = n.get(Prop::key);
    for c in n.kind().chain() {
        match c {
            Kind::PrivateSetter
            | Kind::PrivateGetter
            | Kind::PrivateMethod
            | Kind::ClassPrivateProperty => return false,
            Kind::ObjectSetter | Kind::ObjectGetter | Kind::ConciseMethod => {
                return !key.as_node().is_some_and(|k| k.is(Kind::SymbolMethod));
            }
            Kind::ClassProperty => {
                return !key
                    .as_node()
                    .is_some_and(|k| k.is(Kind::SymbolClassProperty));
            }
            Kind::ObjectKeyVal => return key.as_node().is_some(),
            _ => {}
        }
    }
    key.as_node().is_some()
}

trait AsStrVal {
    fn as_str_val(&self) -> Option<&str>;
}

impl AsStrVal for Val {
    fn as_str_val(&self) -> Option<&str> {
        match self {
            Val::Str(s) => Some(s),
            _ => None,
        }
    }
}
