//! The Rust port of Starlark's static types (`net.starlark.java.syntax.Types`, `StarlarkType`,
//! `TypeConstructor`), compared through `TypesDump.run`: one operation on types written as
//! s-expressions per call.
//!
//! The types themselves are in `port/types.rs`, which later units include by path.

#![forbid(unsafe_code)]
#![allow(dead_code)]

#[path = "port/types.rs"]
pub mod types;

use types::*;

/// The context the operations run with (`TypesDump.CONTEXT`).
struct DumpContext;

impl Context for DumpContext {
    fn str_field(&self, name: &str) -> Option<Ty> {
        match name {
            "upper" => simple_callable(vec![], false, str_()).ok(),
            "join" => simple_callable(vec![sequence(str_())], false, str_()).ok(),
            "size" => Some(int()),
            _ => None,
        }
    }
    fn list_field(&self, name: &str) -> Option<Ty> {
        match name {
            "append" => simple_callable(vec![any()], false, none()).ok(),
            "count" => simple_callable(vec![any()], false, int()).ok(),
            _ => None,
        }
    }
    fn dict_field(&self, name: &str) -> Option<Ty> {
        match name {
            "keys" => simple_callable(vec![], false, list(any())).ok(),
            "get" => simple_callable(vec![any()], false, any()).ok(),
            _ => None,
        }
    }
    fn set_field(&self, name: &str) -> Option<Ty> {
        match name {
            "add" => simple_callable(vec![any()], false, none()).ok(),
            _ => None,
        }
    }
}

struct Tokens {
    tokens: Vec<String>,
    pos: usize,
}

fn iae(message: impl Into<String>) -> Exc {
    illegal_argument(message.into())
}

impl Tokens {
    fn new(line: &str) -> Tokens {
        let mut tokens = Vec::new();
        let mut word = String::new();
        for c in line.chars() {
            if c == ' ' || c == '\t' || c == '\n' {
                flush(&mut tokens, &mut word);
            } else if "()[]{}".contains(c) {
                flush(&mut tokens, &mut word);
                tokens.push(c.to_string());
            } else {
                word.push(c);
            }
        }
        flush(&mut tokens, &mut word);
        Tokens { tokens, pos: 0 }
    }

    fn at_end(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    fn peek(&self) -> R<&str> {
        self.tokens
            .get(self.pos)
            .map(String::as_str)
            .ok_or_else(|| iae("unexpected end of input"))
    }

    fn next(&mut self) -> R<String> {
        let t = self.peek()?.to_string();
        self.pos += 1;
        Ok(t)
    }

    fn number(&mut self) -> R<i64> {
        let t = self.next()?;
        let digits = t.strip_prefix('-').unwrap_or(&t);
        if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(iae(format!("bad number {t}")));
        }
        Ok(t.parse::<i64>().expect("up to six digits"))
    }

    fn expect(&mut self, t: &str) -> R<()> {
        let got = self.next()?;
        if got == t {
            Ok(())
        } else {
            Err(iae(format!("expected {t}, got {got}")))
        }
    }
}

fn flush(tokens: &mut Vec<String>, word: &mut String) {
    if !word.is_empty() {
        tokens.push(std::mem::take(word));
    }
}

/// Guava's `ImmutableMap.Builder.buildOrThrow`: no key twice.
fn check_distinct<'a, V: 'a>(
    entries: impl Iterator<Item = (&'a str, &'a V)>,
    show: impl Fn(&V) -> String,
) -> R<()> {
    let mut seen: Vec<(&str, String)> = Vec::new();
    for (k, v) in entries {
        let v = show(v);
        if let Some((_, first)) = seen.iter().find(|(sk, _)| *sk == k) {
            return Err(iae(format!(
                "Multiple entries with same key: {k}={first} and {k}={v}"
            )));
        }
        seen.push((k, v));
    }
    Ok(())
}

fn read_type(inp: &mut Tokens) -> R<Ty> {
    let t = inp.next()?;
    if t != "(" {
        return Ok(match t.as_str() {
            "Any" => any(),
            "object" => object(),
            "Never" => never(),
            "None" => none(),
            "bool" => bool_(),
            "int" => int(),
            "float" => float(),
            "str" => str_(),
            "Type" => type_(),
            "Callable" => any_callable(),
            "NUMERIC" => numeric(),
            "EMPTY_TUPLE" => empty_tuple(),
            "ANY_STRUCT" => any_struct(),
            "EMPTY_STRUCT" => struct_(vec![]),
            "NO_PARAMS" => general_callable(vec![], vec![], 0, 0, &[], None, None, any())?,
            "ANY_TUPLE" => homogeneous_tuple_of_any(),
            "ANY_COLLECTION" => collection_of_any(),
            _ => return Err(iae(format!("unknown type {t}"))),
        });
    }
    let head = inp.next()?;
    let result = match head.as_str() {
        "list" => list(read_type(inp)?),
        "listr" => list_rvalue(read_type(inp)?),
        "set" => set(read_type(inp)?),
        "htuple" => homogeneous_tuple(read_type(inp)?),
        "coll" => collection(read_type(inp)?),
        "seq" => sequence(read_type(inp)?),
        "dict" => {
            let k = read_type(inp)?;
            dict(k, read_type(inp)?)
        }
        "dictr" => {
            let k = read_type(inp)?;
            dict_rvalue(k, read_type(inp)?)
        }
        "map" => {
            let k = read_type(inp)?;
            mapping(k, read_type(inp)?)
        }
        "tuple" => tuple(read_types(inp)?),
        "union" => union(&read_types(inp)?),
        "struct" | "pstruct" => {
            let mut fields: Vec<(String, Ty)> = Vec::new();
            while inp.peek()? != ")" {
                inp.expect("(")?;
                let name = inp.next()?;
                let t = read_type(inp)?;
                fields.push((name, t));
                inp.expect(")")?;
            }
            check_distinct(fields.iter().map(|(k, v)| (k.as_str(), v)), Ty::repr)?;
            if head == "struct" {
                struct_(fields)
            } else {
                partial_struct(fields)
            }
        }
        "sfn" => {
            let ret = read_type(inp)?;
            simple_callable(read_types(inp)?, false, ret)?
        }
        "vfn" => simple_callable(vec![], true, read_type(inp)?)?,
        "gfn" => {
            let ret = read_type(inp)?;
            let posonly = inp.number()?;
            let pos = inp.number()?;
            inp.expect("(")?;
            let mut mandatory: Vec<String> = Vec::new();
            while inp.peek()? != ")" {
                let name = inp.next()?;
                if !mandatory.contains(&name) {
                    mandatory.push(name);
                }
            }
            inp.expect(")")?;
            let varargs = read_optional_type(inp)?;
            let kwargs = read_optional_type(inp)?;
            let mut names = Vec::new();
            let mut types = Vec::new();
            while inp.peek()? != ")" {
                inp.expect("(")?;
                names.push(inp.next()?);
                types.push(read_type(inp)?);
                inp.expect(")")?;
            }
            general_callable(names, types, posonly, pos, &mandatory, varargs, kwargs, ret)?
        }
        _ => return Err(iae(format!("unknown type constructor {head}"))),
    };
    inp.expect(")")?;
    Ok(result)
}

fn read_optional_type(inp: &mut Tokens) -> R<Option<Ty>> {
    if inp.peek()? == "_" {
        inp.next()?;
        Ok(None)
    } else {
        Ok(Some(read_type(inp)?))
    }
}

fn read_types(inp: &mut Tokens) -> R<Vec<Ty>> {
    let mut out = Vec::new();
    while inp.peek()? != ")" {
        out.push(read_type(inp)?);
    }
    Ok(out)
}

fn read_term(inp: &mut Tokens) -> R<Term> {
    let t = inp.peek()?.to_string();
    if t == "..." {
        inp.next()?;
        return Ok(Term::Ellipsis);
    }
    if t == "(" && inp.tokens.get(inp.pos + 1).is_some_and(|n| n == ")") {
        inp.next()?;
        inp.next()?;
        return Ok(Term::EmptyTuple);
    }
    if t == "[" {
        inp.next()?;
        let mut terms = Vec::new();
        while inp.peek()? != "]" {
            terms.push(read_term(inp)?);
        }
        inp.next()?;
        return Ok(Term::List(terms));
    }
    if t == "{" {
        inp.next()?;
        let mut map: Vec<(String, Term)> = Vec::new();
        while inp.peek()? != "}" {
            let key = inp.next()?;
            let value = read_term(inp)?;
            map.push((key, value));
        }
        inp.next()?;
        check_distinct(map.iter().map(|(k, v)| (k.as_str(), v)), Term::repr)?;
        return Ok(Term::Dict(map));
    }
    Ok(Term::Ty(read_type(inp)?))
}

fn show(t: &Option<Ty>) -> String {
    match t {
        None => "null".to_string(),
        Some(t) => format!("{} {} ~ {}", t.class_name(), t.repr(), t.deep()),
    }
}

fn shown(t: &Ty) -> String {
    show(&Some(t.clone()))
}

/// Every `TokenKind` of the lexer, for `TokenKind.valueOf`.
const TOKEN_KINDS: &[&str] = &[
    "AMPERSAND",
    "AMPERSAND_EQUALS",
    "AND",
    "AS",
    "ASSERT",
    "BREAK",
    "CARET",
    "CARET_EQUALS",
    "CAST",
    "CLASS",
    "COLON",
    "COMMA",
    "CONTINUE",
    "DEF",
    "DEL",
    "DOC_COMMENT_BLOCK",
    "DOC_COMMENT_TRAILING",
    "DOT",
    "ELIF",
    "ELLIPSIS",
    "ELSE",
    "EOF",
    "EQUALS",
    "EQUALS_EQUALS",
    "EXCEPT",
    "FINALLY",
    "FLOAT",
    "FOR",
    "FROM",
    "GLOBAL",
    "GREATER",
    "GREATER_EQUALS",
    "GREATER_GREATER",
    "GREATER_GREATER_EQUALS",
    "IDENTIFIER",
    "IF",
    "ILLEGAL",
    "IMPORT",
    "IN",
    "INDENT",
    "INT",
    "IS",
    "ISINSTANCE",
    "LAMBDA",
    "LBRACE",
    "LBRACKET",
    "LESS",
    "LESS_EQUALS",
    "LESS_LESS",
    "LESS_LESS_EQUALS",
    "LOAD",
    "LPAREN",
    "MINUS",
    "MINUS_EQUALS",
    "NEWLINE",
    "NONLOCAL",
    "NOT",
    "NOT_EQUALS",
    "NOT_IN",
    "OR",
    "OUTDENT",
    "PASS",
    "PERCENT",
    "PERCENT_EQUALS",
    "PIPE",
    "PIPE_EQUALS",
    "PLUS",
    "PLUS_EQUALS",
    "RAISE",
    "RARROW",
    "RBRACE",
    "RBRACKET",
    "RETURN",
    "RPAREN",
    "SEMI",
    "SLASH",
    "SLASH_EQUALS",
    "SLASH_SLASH",
    "SLASH_SLASH_EQUALS",
    "STAR",
    "STAR_EQUALS",
    "STAR_STAR",
    "STRING",
    "TILDE",
    "TRY",
    "WHILE",
    "WITH",
    "YIELD",
];

fn token_kind(name: &str) -> R<&str> {
    if TOKEN_KINDS.contains(&name) {
        Ok(name)
    } else {
        Err(iae(format!(
            "No enum constant net.starlark.java.syntax.TokenKind.{name}"
        )))
    }
}

fn to_text(b: bool) -> String {
    b.to_string()
}

/// Port of `run` (`TypesDump.java`).
pub fn run(line: String) -> Result<String, String> {
    let result = std::thread::Builder::new()
        .stack_size(1 << 28)
        .spawn(move || execute(&line))
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "types panicked".to_string())?;
    Ok(match result {
        Ok(text) => text,
        Err(e) => format!("EXC {}: {}", e.class, e.message),
    })
}

fn execute(line: &str) -> R<String> {
    let ctx = DumpContext;
    let ctx: &dyn Context = &ctx;
    let mut inp = Tokens::new(line);
    let op = inp.next()?;
    let inp = &mut inp;
    Ok(match op.as_str() {
        "repr" => read_type(inp)?.repr(),
        "show" => shown(&read_type(inp)?),
        "eq" => {
            let a = read_type(inp)?;
            to_text(a == read_type(inp)?)
        }
        "hash" => {
            let a = read_type(inp)?;
            to_text(a == read_type(inp)?)
        }
        "assign" => {
            let a = read_type(inp)?;
            to_text(assignable_from(&a, &read_type(inp)?, ctx)?)
        }
        "consistent" => {
            let a = read_type(inp)?;
            to_text(consistent_equals(&a, &read_type(inp)?, ctx)?)
        }
        "comparable" => {
            let a = read_type(inp)?;
            to_text(comparable(&a, &read_type(inp)?, ctx)?)
        }
        "lv" => shown(&read_type(inp)?.to_lvalue()),
        "rv" => shown(&read_type(inp)?.to_rvalue()),
        "bin" => {
            let a = read_type(inp)?;
            let kind = inp.next()?;
            let kind = token_kind(&kind)?;
            show(&infer_binary_operator(&a, kind, &read_type(inp)?))
        }
        "binh" => {
            let a = read_type(inp)?;
            let kind = inp.next()?;
            let kind = token_kind(&kind)?;
            let b = read_type(inp)?;
            let left = inp.next()? == "L";
            show(&a.infer_binary(kind, &b, left))
        }
        "supers" => {
            let supers = read_type(inp)?.supertypes(ctx);
            let mut out = supers.len().to_string();
            for s in &supers {
                out.push('\n');
                out.push_str(&shown(s));
            }
            out
        }
        "field" => {
            let t = read_type(inp)?;
            let name = inp.next()?;
            show(&t.get_field(&name, ctx))
        }
        "setidx" => to_text(read_type(inp)?.has_set_index()),
        "setfield" => to_text(read_type(inp)?.has_set_field()),
        "iscoll" => to_text(is_collection(&read_type(inp)?, ctx)?),
        "unfold" => {
            let parts = unfold_union(&read_type(inp)?);
            let mut out = parts.len().to_string();
            for s in &parts {
                out.push('\n');
                out.push_str(&shown(s));
            }
            out
        }
        "union" => {
            inp.tokens.push(")".to_string());
            shown(&union(&read_types(inp)?))
        }
        "sig" => {
            let t = read_type(inp)?;
            if t.is_callable_type() {
                t.signature_string()
            } else {
                "n/a".into()
            }
        }
        "wret" => {
            let t = read_type(inp)?;
            let r = read_type(inp)?;
            if t.is_callable_type() {
                shown(&t.with_return_type(r)?)
            } else {
                "n/a".into()
            }
        }
        "tocall" => show(&to_callable_type(&read_type(inp)?, ctx)),
        "homog" => {
            let t = read_type(inp)?;
            if t.is_tuple_type() {
                shown(&t.to_homogeneous())
            } else {
                "n/a".into()
            }
        }
        "repeat" => {
            let t = read_type(inp)?;
            let n = inp.number()?;
            if t.is_tuple_type() {
                shown(&t.repeat(n))
            } else {
                "n/a".into()
            }
        }
        "concat" => {
            let a = read_type(inp)?;
            let b = read_type(inp)?;
            if a.is_tuple_type() && b.is_tuple_type() {
                shown(&a.concatenate(&b))
            } else {
                "n/a".into()
            }
        }
        "elem" => {
            let t = read_type(inp)?;
            if t.is_abstract_collection() {
                shown(&t.element_type())
            } else {
                "n/a".into()
            }
        }
        "cinfo" => {
            let t = read_type(inp)?;
            if !t.is_callable_type() {
                "n/a".into()
            } else {
                format!(
                    "names=[{}] nonres={} posonly={} pos={} mand={} va={} kw={} ret={}",
                    t.param_names().join(", "),
                    t.num_non_residual(),
                    t.num_positional_only(),
                    t.num_positional(),
                    t.num_mandatory(),
                    show(&t.varargs_type()),
                    show(&t.kwargs_type()),
                    shown(&t.return_type())
                )
            }
        }
        "ptype" => {
            let t = read_type(inp)?;
            let i = inp.number()?;
            if t.is_callable_type() {
                shown(&t.param_type(i)?)
            } else {
                "n/a".into()
            }
        }
        "ismand" => {
            let t = read_type(inp)?;
            let i = inp.number()?;
            if t.is_callable_type() {
                to_text(t.is_mandatory(i)?)
            } else {
                "n/a".into()
            }
        }
        "kwidx" => {
            let t = read_type(inp)?;
            let name = inp.next()?;
            if t.is_callable_type() {
                t.keyword_parameter_index(&name).to_string()
            } else {
                "n/a".into()
            }
        }
        "ctor" => {
            let name = inp.next()?;
            if name != "struct" && !TYPE_UNIVERSE.contains(&name.as_str()) {
                return Err(iae(format!("unknown constructor {name}")));
            }
            let mut args = Vec::new();
            while !inp.at_end() {
                args.push(read_term(inp)?);
            }
            match create_type(&name, &args) {
                Ok(t) => shown(&t),
                Err(Failure(message)) => format!("FAIL {message}"),
            }
        }
        _ => return Err(iae(format!("unknown operation {op}"))),
    })
}
