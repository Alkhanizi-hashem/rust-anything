//! A port of Terser's `lib/output.js`: the code generator (`OutputStream` and the `print` methods of
//! every node), written as a transliteration of the JavaScript.
//!
//! Strings are JS strings (UTF-16 semantics, see [`crate::js`]); the output buffer is kept in UTF-16
//! units because `max_line_len` inserts at UTF-16 offsets as the JavaScript does.
//!
//! Source maps: `OutputOptions::sink` receives the mappings (`sourcemap.rs`); the `source_map` flag
//! alone, without a sink, is an error. Not ported: a `comments` option that is a JavaScript function
//! (see [`Comments::Function`]).
use crate::fxhash::HashMap;
use crate::js;
use crate::jsnum::{integer_to_hex_string, number_to_string};
use crate::jsregex::JsRegex;
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::parse::is_all_reserved_word;
use crate::sourcemap::SourceMap;
use crate::unicode_out::{
    is_basic_identifier_string, is_identifier_char, is_identifier_char_broad, is_identifier_start,
    is_identifier_start_broad, is_identifier_string, is_unicode_id_continue, is_unicode_id_start,
};
use crate::utils::{
    ParentStack, WalkAction, first_in_statement, left_is_object, regexp_source_fix,
    sort_regexp_flags, walk,
};
use crate::val::{List, Token, Val};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/* -----[ source maps ]----- */

/// The `name` argument of `output.add_mapping(token, name)`.
#[derive(Clone)]
pub enum MapName {
    /// `undefined`
    Unset,
    /// `false`: no name, whatever the token is
    False,
    /// a string (`this.name`, a property key)
    Str(String),
    /// an `AST_Symbol` (its `name`)
    Symbol(String),
    /// any other value: not a name
    Other,
}

/// A mapping waiting for the line to be final (`max_line_len` can move it).
struct Mapping {
    token: Rc<Token>,
    name: MapName,
    line: i64,
    col: i64,
}

/* -----[ options ]----- */

/// A `comments` option that is a function `(node, comment_token) -> bool`. JavaScript passes the
/// node as `this` and the token as the argument. (TODO: nothing can build one from JSON; Rust callers
/// such as the compressor can.)
pub type CommentsFn = Rc<dyn Fn(&Node, &Token) -> bool>;

/// The `comments` option.
#[derive(Clone, Default)]
pub enum Comments {
    /// `false` (and `null`, `0`, `""`): drop every comment.
    None,
    /// `true` or any string other than `"some"` or `"/re/flags"`: keep every comment.
    All,
    /// `"some"` (the default): comments with `@preserve`, `@copyright`, `@lic`, `@cc_on` or `!`.
    #[default]
    Some,
    /// A regular expression (or a string `"/source/flags"`), tested against the comment's text.
    Regex { source: String, flags: String },
    /// A function; see [`CommentsFn`].
    Function(CommentsFn),
}

impl std::fmt::Debug for Comments {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Comments::None => write!(f, "None"),
            Comments::All => write!(f, "All"),
            Comments::Some => write!(f, "Some"),
            Comments::Regex { source, flags } => write!(f, "Regex(/{source}/{flags})"),
            Comments::Function(_) => write!(f, "Function(..)"),
        }
    }
}

/// The options of `OutputStream` (`lib/output.js`), with its defaults.
#[derive(Clone, Debug)]
pub struct OutputOptions {
    pub ascii_only: bool,
    pub beautify: bool,
    pub braces: bool,
    pub comments: Comments,
    /// `ecma`: 5, 2015...; as in `defaults()`, a value from 6 to 2014 means `value + 2009`.
    pub ecma: i64,
    pub ie8: bool,
    pub indent_level: f64,
    pub indent_start: f64,
    pub inline_script: bool,
    pub keep_numbers: bool,
    pub keep_quoted_props: bool,
    /// `max_line_len`: `false` (0) or a column.
    pub max_line_len: f64,
    pub preamble: Option<String>,
    /// `preamble` was truthy but not a string: printing the first comment throws.
    pub preamble_not_a_string: bool,
    pub preserve_annotations: bool,
    pub quote_keys: bool,
    pub quote_style: i64,
    pub safari10: bool,
    pub semicolons: bool,
    pub shebang: bool,
    /// `shorthand: undefined` means `ecma > 5`.
    pub shorthand: Option<bool>,
    /// A source map was asked for; source maps are not ported, so printing fails.
    pub source_map: bool,
    /// The printer's own map, which `minify` makes when `sourceMap` is on.
    pub sink: Option<Rc<RefCell<SourceMap>>>,
    pub webkit: bool,
    pub width: f64,
    pub wrap_iife: bool,
    pub wrap_func_args: bool,
    pub destroy_ast: bool,
}

impl Default for OutputOptions {
    fn default() -> Self {
        OutputOptions {
            ascii_only: false,
            beautify: false,
            braces: false,
            comments: Comments::Some,
            ecma: 5,
            ie8: false,
            indent_level: 4.0,
            indent_start: 0.0,
            inline_script: true,
            keep_numbers: false,
            keep_quoted_props: false,
            max_line_len: 0.0,
            preamble: None,
            preamble_not_a_string: false,
            preserve_annotations: false,
            quote_keys: false,
            quote_style: 0,
            safari10: false,
            semicolons: true,
            shebang: true,
            shorthand: None,
            source_map: false,
            sink: None,
            webkit: false,
            width: 80.0,
            wrap_iife: false,
            wrap_func_args: false,
            destroy_ast: false,
        }
    }
}

fn json_truthy(v: &serde_json::Value) -> bool {
    use serde_json::Value;
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// `String(v)` of a JSON value (`Array.prototype.join` for a list).
fn json_to_js_string(v: &serde_json::Value) -> String {
    use serde_json::Value;
    match v {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .map(json_to_js_string)
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// `Number(v)`: what a comparison or `|` makes of an option that is not a number.
fn json_to_number(v: &serde_json::Value) -> f64 {
    use serde_json::Value;
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::Null | Value::Bool(false) => 0.0,
        Value::Bool(true) => 1.0,
        Value::Object(_) => f64::NAN,
        other => js_string_to_number(&json_to_js_string(other)),
    }
}

/// `v | 0`
fn to_int32(x: f64) -> i32 {
    if !x.is_finite() {
        return 0;
    }
    (x.trunc().rem_euclid(4294967296.0) as u32) as i32
}

fn json_number(v: &serde_json::Value, name: &str) -> Result<f64, String> {
    use serde_json::Value;
    match v {
        Value::Number(n) => Ok(n.as_f64().unwrap_or(f64::NAN)),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Null => Ok(0.0),
        _ => Err(format!("`{name}` must be a number")),
    }
}

impl OutputOptions {
    /// Options from a JSON object, with `defaults(options, {...}, true)`'s check: an unknown key is an
    /// error. A regular expression is `{"$regex": [source, flags]}` as in the AST dumps.
    pub fn from_json(v: &serde_json::Value) -> Result<OutputOptions, String> {
        use serde_json::Value;
        let mut o = OutputOptions::default();
        let obj = match v {
            Value::Object(m) => m,
            Value::Null | Value::Bool(true) => return Ok(o),
            _ => return Err("options must be an object".into()),
        };
        for (k, v) in obj {
            let b = || json_truthy(v);
            match k.as_str() {
                "ascii_only" => o.ascii_only = b(),
                "beautify" => o.beautify = b(),
                "braces" => o.braces = b(),
                "comments" => {
                    o.comments = match v {
                        Value::Object(m) if m.contains_key("$regex") => {
                            let r = m.get("$regex").and_then(|r| r.as_array());
                            let source = r
                                .and_then(|r| r.first())
                                .and_then(|s| s.as_str())
                                .unwrap_or("");
                            let flags = r
                                .and_then(|r| r.get(1))
                                .and_then(|s| s.as_str())
                                .unwrap_or("");
                            Comments::Regex {
                                source: source.to_string(),
                                flags: flags.to_string(),
                            }
                        }
                        Value::String(s) if s == "some" => Comments::Some,
                        Value::String(s) if is_regex_string(s) => {
                            let pos = s.rfind('/').unwrap_or(0);
                            Comments::Regex {
                                source: s[1..pos].to_string(),
                                flags: s[pos + 1..].to_string(),
                            }
                        }
                        _ if b() => Comments::All,
                        _ => Comments::None,
                    }
                }
                "ecma" => {
                    // `defaults()`: `args.ecma | 0`
                    let mut ecma = to_int32(json_to_number(v)) as i64;
                    if ecma > 5 && ecma < 2015 {
                        ecma += 2009;
                    }
                    o.ecma = ecma;
                }
                "ie8" => o.ie8 = b(),
                "indent_level" => o.indent_level = json_number(v, k)?,
                "indent_start" => o.indent_start = json_number(v, k)?,
                "inline_script" => o.inline_script = b(),
                "keep_numbers" => o.keep_numbers = b(),
                "keep_quoted_props" => o.keep_quoted_props = b(),
                "max_line_len" => o.max_line_len = if b() { json_to_number(v) } else { 0.0 },
                "preamble" => {
                    // a truthy preamble that is not a string: `preamble.replace` is not a function
                    // when the first comment is printed
                    o.preamble_not_a_string = !matches!(v, Value::String(_)) && b();
                    o.preamble = match v {
                        Value::String(s) => Some(s.clone()),
                        _ => None,
                    }
                }
                "preserve_annotations" => o.preserve_annotations = b(),
                "quote_keys" => o.quote_keys = b(),
                // `switch (options.quote_style)` compares with `===`: only 0, 1, 2 and 3 are cases
                "quote_style" => {
                    o.quote_style = match v {
                        Value::Number(n) => n
                            .as_f64()
                            .filter(|n| n.fract() == 0.0 && n.abs() < 1e9)
                            .map_or(-1, |n| n as i64),
                        _ => -1,
                    }
                }
                "safari10" => o.safari10 = b(),
                "semicolons" => o.semicolons = b(),
                "shebang" => o.shebang = b(),
                "shorthand" => o.shorthand = if v.is_null() { None } else { Some(b()) },
                "source_map" => o.source_map = b(),
                "webkit" => o.webkit = b(),
                "width" => o.width = json_to_number(v),
                "wrap_iife" => o.wrap_iife = b(),
                "wrap_func_args" => o.wrap_func_args = b(),
                "_destroy_ast" => o.destroy_ast = b(),
                _ => return Err(format!("`{k}` is not a supported option")),
            }
        }
        Ok(o)
    }
}

/// `/^\/.*\/[a-zA-Z]*$/.test(s)`.
fn is_regex_string(s: &str) -> bool {
    if !s.starts_with('/') {
        return false;
    }
    let pos = s.rfind('/').unwrap_or(0);
    // `.*` stops at a line terminator: the whole text between the slashes must have none.
    pos >= 1
        && !s[1..pos]
            .chars()
            .any(|c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
        && s[pos + 1..].chars().all(|c| c.is_ascii_alphabetic())
}

/* -----[ small JS helpers ]----- */

const CODE_LINE_BREAK: u16 = 10;
const CODE_SPACE: u16 = 32;

/// `/\s/`: the JavaScript white space and line terminators.
pub(crate) fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

fn is_js_space_unit(u: u16) -> bool {
    char::from_u32(u as u32).is_some_and(is_js_space)
}

/// `String(v)` for the values a node property can hold.
fn js_to_string(v: &Val) -> String {
    match v {
        Val::Undef => "undefined".into(),
        Val::Null => "null".into(),
        Val::Bool(b) => b.to_string(),
        Val::Num(n) => number_to_string(*n),
        Val::Str(s) => s.to_string(),
        // `Array.prototype.join`: a hole, `undefined` and `null` are empty
        Val::List(l) => l
            .borrow()
            .iter()
            .map(|v| match v {
                Val::Undef | Val::Null => String::new(),
                other => js_to_string(other),
            })
            .collect::<Vec<_>>()
            .join(","),
        Val::Node(_) | Val::Token(_) | Val::Regex(_) | Val::Any(_) => "[object Object]".into(),
    }
}

/// `+v` for the values a node property can hold (what `v < 0` and `v >= 0` make of them).
fn val_to_number(v: &Val) -> f64 {
    match v {
        Val::Num(n) => *n,
        Val::Bool(b) => f64::from(u8::from(*b)),
        Val::Null => 0.0,
        // text, an array (`String([1, 2])` is "1,2") and an object ("[object Object]", `NaN`)
        other => js_string_to_number(&js_to_string(other)),
    }
}

fn units_to_string(u: &[u16]) -> String {
    js::from_units(u)
}

fn push_str_units(out: &mut Vec<u16>, s: &str) {
    for c in s.chars() {
        let cp = c as u32;
        if (0x10D800..0x10E000).contains(&cp) {
            out.push((cp - 0x10D800 + 0xD800) as u16);
        } else if cp < 0x10000 {
            out.push(cp as u16);
        } else {
            let mut buf = [0u16; 2];
            out.extend_from_slice(c.encode_utf16(&mut buf));
        }
    }
}

fn str_units(s: &str) -> Vec<u16> {
    let mut v = Vec::with_capacity(s.len());
    push_str_units(&mut v, s);
    v
}

fn ascii_units(s: &str) -> impl Iterator<Item = u16> + '_ {
    s.bytes().map(u16::from)
}

fn hex_lower(n: u32) -> String {
    format!("{n:x}")
}

/// `get_full_char_code(str, pos)` where a surrogate pair starts at `pos` (the only way it is called).
fn full_char_code(u: &[u16], pos: usize) -> u32 {
    0x10000 + (((u[pos] as u32) - 0xd800) << 10) + ((u[pos + 1] as u32) - 0xdc00)
}

fn is_surrogate_head(u: u16) -> bool {
    (0xd800..=0xdbff).contains(&u)
}

fn is_surrogate_tail(u: u16) -> bool {
    (0xdc00..=0xdfff).contains(&u)
}

/// `/[@#]__(PURE|INLINE|NOINLINE)__/`: the position and length of the first match.
fn find_annotation(s: &[u16]) -> Option<(usize, usize)> {
    let words: [&str; 3] = ["PURE", "INLINE", "NOINLINE"];
    for i in 0..s.len() {
        if s[i] != u16::from(b'@') && s[i] != u16::from(b'#') {
            continue;
        }
        let rest = &s[i + 1..];
        if !(rest.len() >= 2 && rest[0] == 95 && rest[1] == 95) {
            continue;
        }
        for w in words {
            let w: Vec<u16> = ascii_units(w).collect();
            let r = &rest[2..];
            if r.len() >= w.len() + 2
                && r[..w.len()] == w[..]
                && r[w.len()] == 95
                && r[w.len() + 1] == 95
            {
                return Some((i, 1 + 2 + w.len() + 2));
            }
        }
    }
    None
}

/// `/@preserve|@copyright|@lic|@cc_on|^\**!/i.test(value)`.
fn matches_some_comment(value: &str) -> bool {
    let lower: Vec<char> = value
        .chars()
        .map(|c| {
            if c.is_ascii() {
                c.to_ascii_lowercase()
            } else {
                c
            }
        })
        .collect();
    let has = |needle: &str| {
        let n: Vec<char> = needle.chars().collect();
        lower.windows(n.len()).any(|w| w == n.as_slice())
    };
    if has("@preserve") || has("@copyright") || has("@lic") || has("@cc_on") {
        return true;
    }
    let stars = lower.iter().take_while(|c| **c == '*').count();
    lower.get(stars) == Some(&'!')
}

fn is_some_comments(c: &Token) -> bool {
    (&*c.ty == "comment2" || &*c.ty == "comment1")
        && matches_some_comment(c.value.as_str().unwrap_or(""))
}

fn is_comment134(ty: &str) -> bool {
    ty.contains("comment1") || ty.contains("comment3") || ty.contains("comment4")
}

/// `PRECEDENCE[op]` of `lib/parse.js`; `None` is `undefined`.
pub fn precedence(op: &str) -> Option<u32> {
    Some(match op {
        "||" => 1,
        "??" => 2,
        "&&" => 3,
        "|" => 4,
        "^" => 5,
        "&" => 6,
        "==" | "===" | "!=" | "!==" => 7,
        "<" | ">" | "<=" | ">=" | "in" | "instanceof" => 8,
        ">>" | "<<" | ">>>" => 9,
        "+" | "-" => 10,
        "*" | "/" | "%" => 11,
        "**" => 12,
        _ => return None,
    })
}

/// A hook for the definition of a symbol (`node.definition()`): the scope analysis that fills
/// `thedef` registers one with [`set_definition_hook`]. Without a hook, symbols print their name.
pub struct SymbolDefName {
    /// `def.name`
    pub name: Rc<str>,
    /// `def.mangled_name`
    pub mangled_name: Option<Rc<str>>,
}

type DefinitionHook = fn(&Node) -> Option<SymbolDefName>;

thread_local! {
    static DEFINITION_HOOK: Cell<Option<DefinitionHook>> = const { Cell::new(None) };
}

/// Registers the function that reads a symbol's `SymbolDef` (`def.name`, `def.mangled_name`).
pub fn set_definition_hook(hook: Option<fn(&Node) -> Option<SymbolDefName>>) {
    DEFINITION_HOOK.with(|h| h.set(hook));
}

fn symbol_definition(node: &Node) -> Option<SymbolDefName> {
    DEFINITION_HOOK.with(|h| h.get()).and_then(|f| f(node))
}

/// `def ? def.mangled_name || def.name : node.name`.
fn symbol_print_name(node: &Node) -> String {
    match symbol_definition(node) {
        Some(d) => match d.mangled_name {
            Some(m) if !m.is_empty() => m.to_string(),
            _ => d.name.to_string(),
        },
        None => js_to_string(&node.get(Prop::name)),
    }
}

/* -----[ numbers ]----- */

fn best_of(a: Vec<String>) -> String {
    let mut it = a.into_iter();
    let mut best = it.next().unwrap_or_default();
    let mut len = js::length(&best);
    for s in it {
        let l = js::length(&s);
        if l < len {
            best = s;
            len = l;
        }
    }
    best
}

/// `make_num(num)` for the text `str = num.toString(10)` (`num` is `Some` for a real number: only a
/// number gets the hexadecimal candidate; a string, as an object key is, never `=== Math.floor`).
fn make_num_from(text: String, num: Option<f64>) -> String {
    let mut str = match text.strip_prefix("0.") {
        Some(rest) => format!(".{rest}"),
        None => text,
    };
    str = str.replacen("e+", "e", 1);
    let mut candidates = vec![str.clone()];
    if let Some(n) = num
        && n.floor() == n
    {
        if n < 0.0 {
            candidates.push(format!("-0x{}", integer_to_hex_string(-n).to_lowercase()));
        } else {
            candidates.push(format!("0x{}", integer_to_hex_string(n).to_lowercase()));
        }
    }
    let b = str.as_bytes();
    if b.first() == Some(&b'.') && b.get(1) == Some(&b'0') {
        let zeros = b[1..].iter().take_while(|c| **c == b'0').count();
        let len = 1 + zeros;
        let digits = &str[len..];
        candidates.push(format!("{digits}e-{}", digits.len() + len - 1));
    } else if b.last() == Some(&b'0') {
        let len = b.iter().rev().take_while(|c| **c == b'0').count();
        candidates.push(format!("{}e{len}", &str[..str.len() - len]));
    } else if let Some(c) = exp_form(&str) {
        candidates.push(c);
    }
    best_of(candidates)
}

/// `/^(\d)\.(\d+)e(-?\d+)$/` and the candidate built from it.
fn exp_form(s: &str) -> Option<String> {
    let b = s.as_bytes();
    if b.len() < 5 || !b[0].is_ascii_digit() || b[1] != b'.' {
        return None;
    }
    let e = s.find('e')?;
    let frac = &s[2..e];
    let exp = &s[e + 1..];
    if frac.is_empty() || !frac.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let digits = exp.strip_prefix('-').unwrap_or(exp);
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let exp_n: f64 = exp.parse().ok()?;
    Some(format!(
        "{}{}e{}",
        &s[..1],
        frac,
        number_to_string(exp_n - frac.len() as f64)
    ))
}

/// `make_num(num)` of output.js for a number.
pub fn make_num(num: f64) -> String {
    make_num_from(number_to_string(num), Some(num))
}

/// `Number(s)`, for a string.
fn js_string_to_number(s: &str) -> f64 {
    let t = s.trim_matches(is_js_space);
    if t.is_empty() {
        return 0.0;
    }
    let radix = |digits: &str, r: u32| -> f64 {
        if digits.is_empty() || !digits.chars().all(|c| c.is_digit(r)) {
            return f64::NAN;
        }
        let mut v = 0f64;
        for c in digits.chars() {
            v = v * r as f64 + c.to_digit(r).unwrap_or(0) as f64;
        }
        v
    };
    if let Some(r) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return radix(r, 16);
    }
    if let Some(r) = t.strip_prefix("0o").or_else(|| t.strip_prefix("0O")) {
        return radix(r, 8);
    }
    if let Some(r) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        return radix(r, 2);
    }
    let (sign, body) = match t.as_bytes()[0] {
        b'-' => (-1.0, &t[1..]),
        b'+' => (1.0, &t[1..]),
        _ => (1.0, t),
    };
    if body == "Infinity" {
        return sign * f64::INFINITY;
    }
    // StrUnsignedDecimalLiteral: digits [. digits] [exp] | . digits [exp]
    let b = body.as_bytes();
    let mut i = 0;
    let int_digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
    i += int_digits;
    let mut frac_digits = 0;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        frac_digits = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
        i += frac_digits;
    }
    if int_digits + frac_digits == 0 {
        return f64::NAN;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let ed = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
        if ed == 0 {
            return f64::NAN;
        }
        i += ed;
    }
    if i != b.len() {
        return f64::NAN;
    }
    body.parse::<f64>().map_or(f64::NAN, |v| sign * v)
}

/* -----[ the output stream ]----- */

/// What `printed_comments` (a `Set` of arrays and tokens) holds: it keeps them alive, so an address
/// cannot be reused while it is in the set.
enum Printed {
    List(#[allow(dead_code)] List),
    Token(#[allow(dead_code)] Rc<Token>),
}

fn list_key(l: &List) -> usize {
    Rc::as_ptr(l) as *const u8 as usize
}

fn token_key(t: &Rc<Token>) -> usize {
    Rc::as_ptr(t) as *const u8 as usize
}

enum CommentFilter {
    /// `return_false`: throw all comments away.
    False,
    All,
    Some,
    Regex(JsRegex),
    Function(CommentsFn),
}

/// `OutputStream(options)`: the state of one printing.
pub struct OutputStream {
    options: OutputOptions,
    readonly: bool,
    comment_filter: CommentFilter,
    filter_is_return_false: bool,
    indentation: f64,
    current_col: i64,
    current_line: i64,
    current_pos: i64,
    output: Vec<u16>,
    printed: HashMap<usize, Printed>,
    has_parens: bool,
    might_need_space: bool,
    might_need_semicolon: bool,
    might_add_newline: usize,
    mapping_token: Option<Rc<Token>>,
    mapping_name: MapName,
    mappings: Option<Vec<Mapping>>,
    need_newline_indented: bool,
    need_space: bool,
    newline_insert: i64,
    last: String,
    stack: Vec<Node>,
    /// `output.in_directive`
    pub in_directive: bool,
    /// `output.use_asm`
    pub use_asm: Option<Node>,
    /// `output.active_scope`
    pub active_scope: Option<Node>,
    /// The first thing the JavaScript would have thrown (a TypeError on a malformed tree), if any.
    error: Option<String>,
    /// `compute_char_frequency` replaces `AST_Node.prototype.print` and looks at each node after its
    /// `_print`; with this set, every node is pushed here as its `print` ends (the caller runs its
    /// hook over the list, which gives the same totals: the hook only adds to a frequency table).
    pub printed_log: Option<Vec<Node>>,
}

impl ParentStack for OutputStream {
    fn parent(&self, n: i32) -> Option<Node> {
        OutputStream::parent(self, n)
    }
}

impl OutputStream {
    /// `OutputStream(options)`. `None` is `OutputStream()` with no options: the default options,
    /// and `prepend_comments`/`append_comments` do nothing (a "readonly" stream, as the compressor
    /// uses to print a node to a string).
    pub fn new(options: Option<&OutputOptions>) -> Result<OutputStream, String> {
        let readonly = options.is_none();
        let mut o = options.cloned().unwrap_or_default();
        if o.source_map && o.sink.is_none() {
            return Err("source maps are not supported by this port".into());
        }
        if o.shorthand.is_none() {
            o.shorthand = Some(o.ecma > 5);
        }
        let mut comment_filter = CommentFilter::False;
        match &o.comments {
            Comments::None => {}
            Comments::All => comment_filter = CommentFilter::All,
            Comments::Some => comment_filter = CommentFilter::Some,
            Comments::Regex { source, flags } => {
                comment_filter = CommentFilter::Regex(JsRegex::new(source, flags)?);
            }
            Comments::Function(f) => comment_filter = CommentFilter::Function(f.clone()),
        }
        let mut filter_is_return_false = matches!(comment_filter, CommentFilter::False);
        if o.preserve_annotations {
            filter_is_return_false = false;
        }
        let sink_present = o.sink.is_some();
        Ok(OutputStream {
            options: o,
            readonly,
            comment_filter,
            filter_is_return_false,
            indentation: 0.0,
            current_col: 0,
            current_line: 1,
            current_pos: 0,
            output: Vec::new(),
            printed: HashMap::default(),
            has_parens: false,
            might_need_space: false,
            might_need_semicolon: false,
            might_add_newline: 0,
            mapping_token: None,
            mapping_name: MapName::Unset,
            mappings: sink_present.then(Vec::new),
            need_newline_indented: false,
            need_space: false,
            newline_insert: -1,
            last: String::new(),
            stack: Vec::new(),
            in_directive: false,
            use_asm: None,
            active_scope: None,
            error: None,
            printed_log: None,
        })
    }

    /// The options in force (`output.option(name)` reads one of them).
    pub fn options(&self) -> &OutputOptions {
        &self.options
    }

    fn shorthand(&self) -> bool {
        self.options.shorthand.unwrap_or(false)
    }

    /// Records what the JavaScript would have thrown; printing goes on, and [`OutputStream::error`]
    /// reports the first one.
    pub fn fail(&mut self, message: &str) {
        if self.error.is_none() {
            self.error = Some(message.to_string());
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /* ---- the buffer ---- */

    fn char_code_at(&self, index: usize) -> Option<u16> {
        self.output.get(index).copied()
    }

    /// `OUTPUT.expectDirective()`: `/^$|[;{][\s\n]*$/` (spaces and newlines only).
    fn expect_directive(&self) -> bool {
        let mut n = self.output.len();
        if n == 0 {
            return true;
        }
        let mut ch;
        loop {
            if n == 0 {
                ch = None;
                break;
            }
            n -= 1;
            ch = self.char_code_at(n);
            match ch {
                Some(c) if c != 0 && (c == CODE_SPACE || c == CODE_LINE_BREAK) => continue,
                _ => break,
            }
        }
        match ch {
            None | Some(0) => true,
            Some(c) => c == 59 || c == 123,
        }
    }

    /// `OUTPUT.hasNLB()`.
    fn has_nlb(&self) -> bool {
        let mut n = self.output.len() as i64 - 1;
        while n >= 0 {
            let code = self.output[n as usize];
            n -= 1;
            if code == CODE_LINE_BREAK {
                return true;
            }
            if code != CODE_SPACE {
                return false;
            }
        }
        true
    }

    fn append_units(&mut self, s: &str) {
        push_str_units(&mut self.output, s);
    }

    /* ---- strings ---- */

    /// `to_utf8(str, identifier, regexp)`.
    pub fn to_utf8(&self, s: &str, identifier: bool, regexp: bool) -> String {
        units_to_string(&self.to_utf8_units(&str_units(s), identifier, regexp))
    }

    fn to_utf8_units(&self, input: &[u16], identifier: bool, regexp: bool) -> Vec<u16> {
        let mut out: Vec<u16> = Vec::with_capacity(input.len());
        if self.options.ascii_only {
            // Pairs first (`\u{...}`), then every unit that is control or above U+007E.
            let mut stage: Vec<u16> = Vec::with_capacity(input.len());
            let braces = self.options.ecma >= 2015 && !self.options.safari10 && !regexp;
            let mut i = 0;
            while i < input.len() {
                let u = input[i];
                if braces
                    && is_surrogate_head(u)
                    && i + 1 < input.len()
                    && is_surrogate_tail(input[i + 1])
                {
                    let code = full_char_code(input, i);
                    stage.extend(ascii_units("\\u{"));
                    stage.extend(ascii_units(&hex_lower(code)));
                    stage.push(u16::from(b'}'));
                    i += 2;
                } else {
                    stage.push(u);
                    i += 1;
                }
            }
            for &u in &stage {
                if u <= 0x1f || u >= 0x7f {
                    let code = hex_lower(u as u32);
                    if code.len() <= 2 && !identifier {
                        out.extend(ascii_units("\\x"));
                        out.extend(ascii_units(&format!("{code:0>2}")));
                    } else {
                        out.extend(ascii_units("\\u"));
                        out.extend(ascii_units(&format!("{code:0>4}")));
                    }
                } else {
                    out.push(u);
                }
            }
        } else {
            let mut i = 0;
            while i < input.len() {
                let u = input[i];
                if is_surrogate_head(u) && i + 1 < input.len() && is_surrogate_tail(input[i + 1]) {
                    out.push(u);
                    out.push(input[i + 1]);
                    i += 2;
                } else if is_surrogate_head(u) || is_surrogate_tail(u) {
                    out.extend(ascii_units("\\u"));
                    out.extend(ascii_units(&hex_lower(u as u32)));
                    i += 1;
                } else {
                    out.push(u);
                    i += 1;
                }
            }
        }
        out
    }

    /// `ident_to_utf8(str)` (as `make_name` calls it).
    fn ident_to_utf8(&self, s: &str) -> String {
        if self.options.ascii_only {
            return self.to_utf8(s, true, false);
        }
        // /^(?![\u0000-ÿ]+$)([\p{ID_Start}][\p{ID_Continue}]*)$/u
        let chars: Vec<char> = s.chars().collect();
        let high = !chars.is_empty()
            && !chars.iter().all(|c| (*c as u32) <= 0xff)
            && is_unicode_id_start(chars[0])
            && chars[1..].iter().all(|c| is_unicode_id_continue(*c));
        if !high {
            return s.to_string();
        }
        let escape = |c: char| {
            let cp = c as u32;
            if cp <= 0xffff {
                format!("\\u{cp:04x}")
            } else {
                format!("\\u{{{cp:x}}}")
            }
        };
        let mut escaped = String::new();
        let first = chars[0];
        if is_identifier_start_broad(first) && !is_identifier_start(first) {
            escaped.push_str(&escape(first));
        } else {
            escaped.push(first);
        }
        for &c in &chars[1..] {
            if is_identifier_char_broad(c) && !is_identifier_char(c) {
                escaped.push_str(&escape(c));
            } else {
                escaped.push(c);
            }
        }
        escaped
    }

    /// `make_string(str, quote)`.
    fn make_string(&self, s: &str, quote: &str) -> String {
        let input = str_units(s);
        let mut dq = 0;
        let mut sq = 0;
        let mut out: Vec<u16> = Vec::with_capacity(input.len() + 2);
        for (i, &u) in input.iter().enumerate() {
            match u {
                0x22 => {
                    dq += 1;
                    out.push(u);
                }
                0x27 => {
                    sq += 1;
                    out.push(u);
                }
                0x5c => out.extend(ascii_units("\\\\")),
                0x0a => out.extend(ascii_units("\\n")),
                0x0d => out.extend(ascii_units("\\r")),
                0x09 => out.extend(ascii_units("\\t")),
                0x08 => out.extend(ascii_units("\\b")),
                0x0c => out.extend(ascii_units("\\f")),
                0x0b => out.extend(ascii_units(if self.options.ie8 { "\\x0B" } else { "\\v" })),
                0x2028 => out.extend(ascii_units("\\u2028")),
                0x2029 => out.extend(ascii_units("\\u2029")),
                0xfeff => out.extend(ascii_units("\\ufeff")),
                0 => {
                    let next_is_digit = input.get(i + 1).is_some_and(|d| (0x30..=0x39).contains(d));
                    out.extend(ascii_units(if next_is_digit { "\\x00" } else { "\\0" }));
                }
                _ => out.push(u),
            }
        }
        let body = self.to_utf8_units(&out, false, false);
        let wrap = |q: u16| -> String {
            let mut v: Vec<u16> = Vec::with_capacity(body.len() + 2);
            v.push(q);
            for &u in &body {
                if u == q {
                    v.push(0x5c);
                }
                v.push(u);
            }
            v.push(q);
            units_to_string(&v)
        };
        if quote == "`" {
            return wrap(0x60);
        }
        match self.options.quote_style {
            1 => wrap(0x27),
            2 => wrap(0x22),
            3 => {
                if quote == "'" {
                    wrap(0x27)
                } else {
                    wrap(0x22)
                }
            }
            _ => {
                if dq > sq {
                    wrap(0x27)
                } else {
                    wrap(0x22)
                }
            }
        }
    }

    /// `encode_string(str, quote)`.
    pub fn encode_string(&self, s: &str, quote: &str) -> String {
        let ret = self.make_string(s, quote);
        if !self.options.inline_script {
            return ret;
        }
        let u = str_units(&ret);
        let mut out: Vec<u16> = Vec::with_capacity(u.len());
        let lower = |c: u16| {
            if (0x41..=0x5a).contains(&c) {
                c + 32
            } else {
                c
            }
        };
        let script: Vec<u16> = ascii_units("script").collect();
        let mut i = 0;
        // `</script` followed by one of `>/\t\n\f\r `: `<\/script`, then `<!--` and `-->`.
        while i < u.len() {
            if u[i] == 0x3c
                && u.get(i + 1) == Some(&0x2f)
                && u.len() > i + 2 + 6
                && u[i + 2..i + 8]
                    .iter()
                    .zip(&script)
                    .all(|(a, b)| lower(*a) == *b)
                && matches!(u[i + 8], 0x3e | 0x2f | 0x09 | 0x0a | 0x0c | 0x0d | 0x20)
            {
                out.extend([0x3c, 0x5c, 0x2f]);
                out.extend_from_slice(&u[i + 2..i + 9]);
                i += 9;
            } else {
                out.push(u[i]);
                i += 1;
            }
        }
        let u = out;
        let mut out: Vec<u16> = Vec::with_capacity(u.len());
        let mut i = 0;
        while i < u.len() {
            if u[i..].starts_with(&[0x3c, 0x21, 0x2d, 0x2d]) {
                out.extend(ascii_units("\\x3c!--"));
                i += 4;
            } else {
                out.push(u[i]);
                i += 1;
            }
        }
        let u = out;
        let mut out: Vec<u16> = Vec::with_capacity(u.len());
        let mut i = 0;
        while i < u.len() {
            if u[i..].starts_with(&[0x2d, 0x2d, 0x3e]) {
                out.extend(ascii_units("--\\x3e"));
                i += 3;
            } else {
                out.push(u[i]);
                i += 1;
            }
        }
        units_to_string(&out)
    }

    fn make_name(&self, name: &str) -> String {
        self.ident_to_utf8(name)
    }

    fn make_indent(&mut self, back: f64) -> String {
        let n = self.options.indent_start + self.indentation - back * self.options.indent_level;
        if n.is_nan() {
            return String::new();
        }
        // `" ".repeat(n)`: n is truncated first, so -0.5 is a count of 0, not a RangeError
        if n.trunc() < 0.0 || n.is_infinite() {
            self.fail(&format!("Invalid count value: {}", number_to_string(n)));
            return String::new();
        }
        // V8's longest string
        if n.trunc() > 536_870_888.0 {
            self.fail("Invalid string length");
            return String::new();
        }
        " ".repeat(n.trunc() as usize)
    }

    /* ---- printing ---- */

    fn ensure_line_len(&mut self) {
        if self.options.max_line_len == 0.0 || self.options.max_line_len.is_nan() {
            return;
        }
        if self.current_col as f64 > self.options.max_line_len && self.might_add_newline != 0 {
            let at = self.might_add_newline.min(self.output.len());
            self.output.insert(at, 10);
            let len_after_newline = self.output.len() as i64 - self.might_add_newline as i64 - 1;
            if let Some(ms) = self.mappings.as_mut() {
                let delta = len_after_newline - self.current_col;
                for m in ms.iter_mut() {
                    m.line += 1;
                    m.col += delta;
                }
            }
            self.current_line += 1;
            self.current_pos += 1;
            self.current_col = len_after_newline;
        }
        if self.might_add_newline != 0 {
            self.might_add_newline = 0;
            self.do_add_mapping();
        }
    }

    /// `add_mapping(token, name)`: the next thing printed is mapped to `token`.
    pub fn add_mapping(&mut self, token: Option<Rc<Token>>, name: MapName) {
        if self.mappings.is_some() {
            self.mapping_token = token;
            self.mapping_name = name;
        }
    }

    /// `add_mapping(node.start, name)`.
    pub fn map_start(&mut self, node: &Node, name: MapName) {
        self.add_mapping(Self::token_of(node, Prop::start), name);
    }

    /// `add_mapping(node.end, name)`.
    pub fn map_end(&mut self, node: &Node, name: MapName) {
        self.add_mapping(Self::token_of(node, Prop::end), name);
    }

    /// `do_add_mapping()`: hands the waiting mappings to the source map.
    fn do_add_mapping(&mut self) {
        let Some(ms) = self.mappings.as_mut() else {
            return;
        };
        let pending = std::mem::take(ms);
        let Some(sink) = self.options.sink.clone() else {
            return;
        };
        for m in pending {
            let token = &m.token;
            let token_text = token.value.as_str().map(str::to_string);
            let mut name: Option<String> = match &m.name {
                MapName::Str(s) => Some(s.clone()),
                _ => None,
            };
            if !matches!(m.name, MapName::False) {
                if &*token.ty == "name" || &*token.ty == "privatename" {
                    name = token_text.clone();
                } else if let MapName::Symbol(sym) = &m.name {
                    name = if &*token.ty == "string" {
                        token_text.clone()
                    } else {
                        Some(sym.clone())
                    };
                }
            }
            let name = name.filter(|n| is_basic_identifier_string(n));
            sink.borrow_mut().add(
                token.file.as_deref(),
                m.line,
                m.col,
                token.line as i64,
                token.col as i64,
                name.as_deref(),
            );
        }
    }

    /// `print(str)`.
    pub fn print(&mut self, s: &str) {
        let ch: Option<char> = s.chars().next();
        if self.need_newline_indented && ch.is_some() {
            self.need_newline_indented = false;
            if ch != Some('\n') {
                self.print("\n");
                self.indent(false);
            }
        }
        if self.need_space && ch.is_some() {
            self.need_space = false;
            let c = ch.unwrap_or(' ');
            if !(is_js_space(c) || c == ';' || c == '}' || c == ')') {
                self.space();
            }
        }
        self.newline_insert = -1;
        // `last.charAt(last.length - 1)`: one UTF-16 unit, so half of an astral character is no
        // identifier character at all.
        let prev: Option<char> = self
            .last
            .chars()
            .next_back()
            .map(|c| if (c as u32) >= 0x10000 { '\u{ffff}' } else { c });
        if self.might_need_semicolon {
            self.might_need_semicolon = false;
            let semi_or_brace = matches!(ch, Some(';') | Some('}'));
            if (prev == Some(':') && ch == Some('}'))
                || ((ch.is_none() || !semi_or_brace) && prev != Some(';'))
            {
                let require = matches!(
                    ch,
                    Some('(' | '[' | '+' | '*' | '/' | '-' | ',' | '.' | '`')
                );
                if self.options.semicolons || require {
                    self.output.push(59);
                    self.current_col += 1;
                    self.current_pos += 1;
                } else {
                    self.ensure_line_len();
                    if self.current_col > 0 {
                        self.output.push(10);
                        self.current_pos += 1;
                        self.current_line += 1;
                        self.current_col = 0;
                    }
                    if !s.is_empty() && s.chars().all(is_js_space) {
                        // reset the semicolon flag, since we didn't print one now and might still
                        // have to later
                        self.might_need_semicolon = true;
                    }
                }
                if !self.options.beautify {
                    self.might_need_space = false;
                }
            }
        }
        if self.might_need_space {
            let prev_id = prev.is_some_and(is_identifier_char_broad);
            let ch_id = ch.is_some_and(is_identifier_char_broad);
            let single_sign = matches!(ch, Some('+') | Some('-'))
                && self.last.chars().count() == 1
                && self.last.chars().next() == ch;
            if (prev_id && (ch_id || ch == Some('\\')))
                || (ch == Some('/') && ch == prev)
                || single_sign
            {
                self.output.push(32);
                self.current_col += 1;
                self.current_pos += 1;
            }
            self.might_need_space = false;
        }
        if let Some(token) = self.mapping_token.take() {
            let name = std::mem::replace(&mut self.mapping_name, MapName::Unset);
            if let Some(ms) = self.mappings.as_mut() {
                ms.push(Mapping {
                    token,
                    name,
                    line: self.current_line,
                    col: self.current_col,
                });
            }
            if self.might_add_newline == 0 {
                self.do_add_mapping();
            }
        }
        self.append_units(s);
        self.has_parens = s.ends_with('(');
        // `str.length`, and `str.split(/\r?\n/)` for the line and column.
        let mut len = 0i64;
        let mut first_line_len = 0i64;
        let mut line_len = 0i64;
        let mut newlines = 0i64;
        let mut prev_cr = false;
        for c in s.chars() {
            let cp = c as u32;
            let w = if cp < 0x10000 || (0x10D800..0x10E000).contains(&cp) {
                1
            } else {
                2
            };
            len += w;
            if c == '\n' {
                if newlines == 0 {
                    first_line_len = line_len - if prev_cr { 1 } else { 0 };
                }
                newlines += 1;
                line_len = 0;
            } else {
                line_len += w;
            }
            prev_cr = c == '\r';
        }
        if newlines == 0 {
            first_line_len = line_len;
        }
        self.current_pos += len;
        self.current_line += newlines;
        self.current_col += first_line_len;
        if newlines > 0 {
            self.ensure_line_len();
            self.current_col = line_len;
        }
        self.last.clear();
        self.last.push_str(s);
    }

    pub fn star(&mut self) {
        self.print("*");
    }

    pub fn space(&mut self) {
        if self.options.beautify {
            self.print(" ");
        } else {
            self.might_need_space = true;
        }
    }

    /// `indent(half)`.
    pub fn indent(&mut self, half: bool) {
        if self.options.beautify {
            let s = self.make_indent(if half { 0.5 } else { 0.0 });
            self.print(&s);
        }
    }

    /// `with_indent(col, cont)`; `col` is what `next_indent()` returns for `with_indent(true, ...)`.
    pub fn with_indent<R>(&mut self, col: f64, cont: impl FnOnce(&mut OutputStream) -> R) -> R {
        if !self.options.beautify {
            return cont(self);
        }
        let save = self.indentation;
        self.indentation = col;
        let ret = cont(self);
        self.indentation = save;
        ret
    }

    pub fn newline(&mut self) {
        if self.options.beautify {
            if self.newline_insert < 0 {
                self.print("\n");
                return;
            }
            let at = self.newline_insert as usize;
            if self.char_code_at(at) != Some(10) {
                self.output.insert(at.min(self.output.len()), 10);
                self.current_pos += 1;
                self.current_line += 1;
            }
            self.newline_insert += 1;
        } else if self.options.max_line_len != 0.0 && !self.options.max_line_len.is_nan() {
            self.ensure_line_len();
            self.might_add_newline = self.output.len();
        }
    }

    pub fn semicolon(&mut self) {
        if self.options.beautify {
            self.print(";");
        } else {
            self.might_need_semicolon = true;
        }
    }

    pub fn force_semicolon(&mut self) {
        self.might_need_semicolon = false;
        self.print(";");
    }

    pub fn next_indent(&self) -> f64 {
        self.indentation + self.options.indent_level
    }

    pub fn with_block<R>(&mut self, cont: impl FnOnce(&mut OutputStream) -> R) -> R {
        self.print("{");
        self.newline();
        let col = self.next_indent();
        let ret = self.with_indent(col, cont);
        self.indent(false);
        self.print("}");
        ret
    }

    pub fn with_parens<R>(&mut self, cont: impl FnOnce(&mut OutputStream) -> R) -> R {
        self.print("(");
        let ret = cont(self);
        self.print(")");
        ret
    }

    pub fn with_square<R>(&mut self, cont: impl FnOnce(&mut OutputStream) -> R) -> R {
        self.print("[");
        let ret = cont(self);
        self.print("]");
        ret
    }

    pub fn comma(&mut self) {
        self.print(",");
        self.space();
    }

    pub fn colon(&mut self) {
        self.print(":");
        self.space();
    }

    /// `get()` / `toString()`: the text printed so far.
    pub fn get(&mut self) -> String {
        if self.might_add_newline != 0 {
            self.ensure_line_len();
        }
        units_to_string(&self.output)
    }

    pub fn indentation(&self) -> f64 {
        self.indentation
    }

    pub fn current_width(&self) -> f64 {
        self.current_col as f64 - self.indentation
    }

    pub fn should_break(&self) -> bool {
        self.options.width != 0.0
            && !self.options.width.is_nan()
            && self.current_width() >= self.options.width
    }

    pub fn has_parens(&self) -> bool {
        self.has_parens
    }

    /// `output.last()`: the last string printed.
    pub fn last(&self) -> &str {
        &self.last
    }

    pub fn print_name(&mut self, name: &str) {
        let n = self.make_name(name);
        self.print(&n);
    }

    /// `print_string(str, quote, escape_directive)`.
    pub fn print_string(&mut self, s: &str, quote: &str, escape_directive: bool) {
        let encoded = self.encode_string(s, quote);
        if escape_directive && !encoded.contains('\\') {
            // Insert semicolons to break directive prologue
            if !self.expect_directive() {
                self.force_semicolon();
            }
            self.force_semicolon();
        }
        self.print(&encoded);
    }

    pub fn print_template_string_chars(&mut self, s: &str) {
        let encoded = self.encode_string(s, "`").replace("${", "\\${");
        let u = str_units(&encoded);
        // `encoded.substr(1, encoded.length - 2)`: the quotes off
        let inner = u.get(1..u.len().saturating_sub(1)).unwrap_or_default();
        let s = units_to_string(inner);
        self.print(&s);
    }

    /// `output.option(name)` for the options the code generator reads.
    pub fn option_bool(&self, name: &str) -> bool {
        let o = &self.options;
        match name {
            "ascii_only" => o.ascii_only,
            "beautify" => o.beautify,
            "braces" => o.braces,
            "ie8" => o.ie8,
            "inline_script" => o.inline_script,
            "keep_numbers" => o.keep_numbers,
            "keep_quoted_props" => o.keep_quoted_props,
            "preserve_annotations" => o.preserve_annotations,
            "quote_keys" => o.quote_keys,
            "safari10" => o.safari10,
            "semicolons" => o.semicolons,
            "shebang" => o.shebang,
            "shorthand" => self.shorthand(),
            "webkit" => o.webkit,
            "wrap_iife" => o.wrap_iife,
            "wrap_func_args" => o.wrap_func_args,
            "_destroy_ast" => o.destroy_ast,
            _ => false,
        }
    }

    pub fn line(&self) -> i64 {
        self.current_line
    }

    pub fn col(&self) -> i64 {
        self.current_col
    }

    pub fn pos(&self) -> i64 {
        self.current_pos
    }

    pub fn push_node(&mut self, node: Node) {
        self.stack.push(node);
    }

    pub fn pop_node(&mut self) -> Option<Node> {
        self.stack.pop()
    }

    /// `parent(n)`: `parent(-1)` is the node being printed, `parent(0)` its parent.
    pub fn parent(&self, n: i32) -> Option<Node> {
        let idx = self.stack.len() as i64 - 2 - n as i64;
        if idx < 0 {
            None
        } else {
            self.stack.get(idx as usize).cloned()
        }
    }

    /// `gc_scope(scope)` (`_destroy_ast`): empties the body and the arguments of a printed function.
    pub fn gc_scope(&self, scope: &Node) {
        if self.options.destroy_ast {
            for p in [Prop::body, Prop::argnames] {
                if let Val::List(l) = scope.get(p) {
                    // the printed function is not read again: cut the cycles of its symbols
                    if crate::scope::release_enabled() {
                        for n in l.borrow().iter().filter_map(Val::as_node) {
                            crate::scope::release_links(&n);
                        }
                    }
                    l.borrow_mut().clear();
                }
            }
        }
    }

    /* ---- comments ---- */

    fn printed_has_list(&self, l: &List) -> bool {
        self.printed.contains_key(&list_key(l))
    }

    fn printed_has_token(&self, t: &Rc<Token>) -> bool {
        self.printed.contains_key(&token_key(t))
    }

    fn printed_add_list(&mut self, l: &List) {
        self.printed.insert(list_key(l), Printed::List(l.clone()));
    }

    fn printed_add_token(&mut self, t: &Rc<Token>) {
        self.printed.insert(token_key(t), Printed::Token(t.clone()));
    }

    /// `comment_filter.call(node, comment)`.
    fn filter_passes(&self, node: &Node, c: &Token) -> bool {
        let value = c.value.as_str().unwrap_or("");
        if self.options.preserve_annotations && find_annotation(&str_units(value)).is_some() {
            return true;
        }
        match &self.comment_filter {
            CommentFilter::False => false,
            CommentFilter::All => true,
            CommentFilter::Some => is_some_comments(c),
            CommentFilter::Regex(re) => &*c.ty != "comment5" && re.test(value),
            CommentFilter::Function(f) => &*c.ty != "comment5" && f(node, c),
        }
    }

    /// `filter_comment(comment)`.
    fn filter_comment(&self, comment: &str) -> String {
        let mut u = str_units(comment);
        if !self.options.preserve_annotations
            && let Some((at, len)) = find_annotation(&u)
        {
            u.splice(at..at + len, [32u16]);
        }
        if u.iter().all(|c| is_js_space_unit(*c)) {
            return String::new();
        }
        // comment.replace(/(<\s*\/\s*)(script)/i, "<\\/$2")
        let script: Vec<u16> = ascii_units("script").collect();
        let lower = |c: u16| {
            if (0x41..=0x5a).contains(&c) {
                c + 32
            } else {
                c
            }
        };
        let mut i = 0;
        while i < u.len() {
            if u[i] == 0x3c {
                let mut j = i + 1;
                while j < u.len() && is_js_space_unit(u[j]) {
                    j += 1;
                }
                if j < u.len() && u[j] == 0x2f {
                    j += 1;
                    while j < u.len() && is_js_space_unit(u[j]) {
                        j += 1;
                    }
                    if j + 6 <= u.len()
                        && u[j..j + 6]
                            .iter()
                            .zip(&script)
                            .all(|(a, b)| lower(*a) == *b)
                    {
                        let tail: Vec<u16> = u[j..j + 6].to_vec();
                        let mut r: Vec<u16> = vec![0x3c, 0x5c, 0x2f];
                        r.extend(tail);
                        u.splice(i..j + 6, r);
                        break;
                    }
                }
            }
            i += 1;
        }
        units_to_string(&u)
    }

    fn token_of(node: &Node, p: Prop) -> Option<Rc<Token>> {
        match node.get(p) {
            Val::Token(t) => Some(t),
            _ => None,
        }
    }

    /// `prepend_comments(node)`.
    pub fn prepend_comments(&mut self, node: &Node) {
        if self.readonly {
            return;
        }
        let Some(start) = Self::token_of(node, Prop::start) else {
            return;
        };

        // There cannot be a newline between return/yield and its value.
        let keyword_with_value: Option<Node> = if node.is(Kind::Exit) {
            node.node(Prop::value)
        } else if node.is(Kind::Await) || node.is(Kind::Yield) {
            node.node(Prop::expression)
        } else {
            None
        };

        let existing = start.comments_before.borrow().clone();
        if let Some(l) = &existing
            && self.printed_has_list(l)
        {
            if keyword_with_value.is_some() {
                *start.comments_before.borrow_mut() = Some(Rc::new(RefCell::new(Vec::new())));
            } else {
                return;
            }
        }

        let current = start.comments_before.borrow().clone();
        let mut comments: List = match current {
            Some(l) => l,
            None => {
                let l: List = Rc::new(RefCell::new(Vec::new()));
                *start.comments_before.borrow_mut() = Some(l.clone());
                l
            }
        };
        self.printed_add_list(&comments);

        if let Some(kwv) = &keyword_with_value {
            // tw.push(node); keyword_with_value.walk(tw): follow the leftmost spine. The walker of
            // parse.js prunes every child that is not one of those `comment_walk_child` returns (the
            // left of a binary, the callee of a call, the first of a sequence, ...), so the walk
            // is the chain of those children.
            let mut x = kwv.clone();
            loop {
                if let Some(xs) = Self::token_of(&x, Prop::start) {
                    let text = xs.comments_before.borrow().clone();
                    if let Some(text) = text
                        && !self.printed_has_list(&text)
                    {
                        self.printed_add_list(&text);
                        let mut joined = comments.borrow().clone();
                        joined.extend(text.borrow().iter().cloned());
                        comments = Rc::new(RefCell::new(joined));
                    }
                }
                let Some(next) = comment_walk_child(&x) else {
                    break;
                };
                x = next;
            }
        }

        if self.current_pos == 0 {
            let first_shebang = {
                let c = comments.borrow();
                match c.first() {
                    Some(Val::Token(t))
                        if self.options.shebang
                            && &*t.ty == "comment5"
                            && !self.printed_has_token(t) =>
                    {
                        Some(t.clone())
                    }
                    _ => None,
                }
            };
            if let Some(t) = first_shebang {
                comments.borrow_mut().remove(0);
                let text = format!("#!{}\n", js_to_string(&t.value));
                self.print(&text);
                self.indent(false);
            }
            if self.options.preamble_not_a_string {
                self.fail("preamble.replace is not a function");
            } else if let Some(preamble) = self.options.preamble.clone()
                && !preamble.is_empty()
            {
                let fixed = preamble_fix(&preamble);
                self.print(&fixed);
            }
        }

        let list: Vec<Rc<Token>> = comments
            .borrow()
            .iter()
            .filter_map(|v| match v {
                Val::Token(t) => Some(t.clone()),
                _ => None,
            })
            .filter(|t| self.filter_passes(node, t))
            .filter(|t| !self.printed_has_token(t))
            .collect();
        if list.is_empty() {
            return;
        }
        let mut last_nlb = self.has_nlb();
        for (i, c) in list.iter().enumerate() {
            self.printed_add_token(c);
            if !last_nlb {
                if c.nlb.get() {
                    self.print("\n");
                    self.indent(false);
                    last_nlb = true;
                } else if i > 0 {
                    self.space();
                }
            }
            if is_comment134(&c.ty) {
                let value = self.filter_comment(c.value.as_str().unwrap_or(""));
                if !value.is_empty() {
                    self.print(&format!("//{value}\n"));
                    self.indent(false);
                }
                last_nlb = true;
            } else if &*c.ty == "comment2" {
                let value = self.filter_comment(c.value.as_str().unwrap_or(""));
                if !value.is_empty() {
                    self.print(&format!("/*{value}*/"));
                }
                last_nlb = false;
            }
        }
        if !last_nlb {
            if start.nlb.get() {
                self.print("\n");
                self.indent(false);
            } else {
                self.space();
            }
        }
    }

    /// `append_comments(node, tail)`.
    pub fn append_comments(&mut self, node: &Node, tail: bool) {
        if self.readonly || self.filter_is_return_false {
            return;
        }
        let Some(token) = Self::token_of(node, Prop::end) else {
            return;
        };
        let comments = if tail {
            token.comments_before.borrow().clone()
        } else {
            token.comments_after.borrow().clone()
        };
        let Some(comments) = comments else { return };
        if self.printed_has_list(&comments) {
            return;
        }
        let all: Vec<Rc<Token>> = comments
            .borrow()
            .iter()
            .filter_map(|v| match v {
                Val::Token(t) => Some(t.clone()),
                _ => None,
            })
            .collect();
        if !(node.is(Kind::Statement) || all.iter().all(|c| !is_comment134(&c.ty))) {
            return;
        }
        self.printed_add_list(&comments);
        let insert = self.output.len() as i64;
        let filtered: Vec<Rc<Token>> = all
            .into_iter()
            .filter(|c| self.filter_passes(node, c))
            .collect();
        for (i, c) in filtered.iter().enumerate() {
            if self.printed_has_token(c) {
                continue;
            }
            self.printed_add_token(c);
            self.need_space = false;
            if self.need_newline_indented {
                self.print("\n");
                self.indent(false);
                self.need_newline_indented = false;
            } else if c.nlb.get() && (i > 0 || !self.has_nlb()) {
                self.print("\n");
                self.indent(false);
            } else if i > 0 || !tail {
                self.space();
            }
            if is_comment134(&c.ty) {
                let value = self.filter_comment(c.value.as_str().unwrap_or(""));
                if !value.is_empty() {
                    self.print(&format!("//{value}"));
                }
                self.need_newline_indented = true;
            } else if &*c.ty == "comment2" {
                let value = self.filter_comment(c.value.as_str().unwrap_or(""));
                if !value.is_empty() {
                    self.print(&format!("/*{value}*/"));
                }
                self.need_space = true;
            }
        }
        if self.output.len() as i64 > insert {
            self.newline_insert = insert;
        }
    }
}

/// The one child of `x` that `prepend_comments`' walk goes on to: its callback returns `true` (prunes) for
/// every other child, and for any child of a node that is not one of these.
fn comment_walk_child(x: &Node) -> Option<Node> {
    let k = x.kind();
    if k.is_a(Kind::Exit) {
        x.node(Prop::value)
    } else if k.is_a(Kind::Await)
        || k.is_a(Kind::Yield)
        || k.is_a(Kind::Dot)
        || k.is_a(Kind::Sub)
        || k.is_a(Kind::UnaryPostfix)
        || k == Kind::Call
    {
        x.node(Prop::expression)
    } else if k.is_a(Kind::Binary) {
        x.node(Prop::left)
    } else if k.is_a(Kind::Conditional) {
        x.node(Prop::condition)
    } else if k.is_a(Kind::Sequence) {
        x.nodes(Prop::expressions).first().cloned()
    } else {
        None
    }
}

/// `preamble.replace(/\r\n?|[\n  ]|\s*$/g, "\n")`.
fn preamble_fix(s: &str) -> String {
    let u = str_units(s);
    let n = u.len();
    let mut out: Vec<u16> = Vec::with_capacity(n + 2);
    let mut i = 0;
    while i <= n {
        if i < n && u[i] == 13 {
            out.push(10);
            i += if u.get(i + 1) == Some(&10) { 2 } else { 1 };
        } else if i < n && matches!(u[i], 10 | 0x2028 | 0x2029) {
            out.push(10);
            i += 1;
        } else {
            let mut j = i;
            while j < n && is_js_space_unit(u[j]) {
                j += 1;
            }
            if j == n {
                out.push(10);
                if j == i {
                    // an empty match at the end: nothing left to copy
                    break;
                }
                i = j;
            } else {
                // (`i < n` here: at `i == n` the `\s*$` branch above has matched)
                out.push(u[i]);
                i += 1;
            }
        }
    }
    units_to_string(&out)
}

/* -----[ code generators ]----- */

fn val_is(v: &Val, n: &Node) -> bool {
    matches!(v, Val::Node(m) if m.same(n))
}

fn gt(a: Option<u32>, b: Option<u32>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a > b)
}

impl Node {
    /// `node.print(output, force_parens)`.
    pub fn print(&self, out: &mut OutputStream, force_parens: bool) {
        self.print_underscore(out, force_parens);
        if let Some(log) = out.printed_log.as_mut() {
            log.push(self.clone());
        }
    }

    /// `node._print(output, force_parens)`: `print` before `compute_char_frequency` replaces it.
    fn print_underscore(&self, out: &mut OutputStream, force_parens: bool) {
        if self.is(Kind::Scope) {
            out.active_scope = Some(self.clone());
        } else if out.use_asm.is_none()
            && self.is(Kind::Directive)
            && self.get(Prop::value).as_str() == Some("use asm")
        {
            out.use_asm = out.active_scope.clone();
        }
        out.push_node(self.clone());
        if force_parens || needs_parens(self, out) {
            out.with_parens(|o| print_doit(self, o));
        } else {
            print_doit(self, out);
        }
        out.pop_node();
        if out.use_asm.as_ref().is_some_and(|a| a.same(self)) {
            out.use_asm = None;
        }
    }

    /// `node.print_to_string(options)`.
    pub fn print_to_string(&self, options: &OutputOptions) -> Result<String, String> {
        let mut output = OutputStream::new(Some(options))?;
        self.print(&mut output, false);
        if let Some(e) = output.error() {
            return Err(e.to_string());
        }
        Ok(output.get())
    }
}

/// `AST_BlockStatement.prototype._codegen.call(node, node, stream)`: the braced body of `node`.
pub fn block_codegen(node: &Node, out: &mut OutputStream) {
    print_braced(node, out, false);
}

/// `node.print_to_string(options)`.
pub fn print_to_string(node: &Node, options: &OutputOptions) -> Result<String, String> {
    node.print_to_string(options)
}

fn print_doit(node: &Node, out: &mut OutputStream) {
    out.prepend_comments(node);
    add_source_map(node, out);
    codegen(node, out);
    out.append_comments(node, false);
}

/// `node.add_source_map(output)`: which nodes map the position they start at (the DEFMAP lists of
/// `lib/output.js`; the most specific class wins).
fn add_source_map(node: &Node, out: &mut OutputStream) {
    if out.mappings.is_none() {
        return;
    }
    for k in node.kind().chain() {
        match k {
            Kind::LabeledStatement | Kind::Toplevel => return,
            Kind::ObjectGetter
            | Kind::ObjectSetter
            | Kind::PrivateGetter
            | Kind::PrivateSetter
            | Kind::ConciseMethod
            | Kind::PrivateMethod => {
                out.map_start(node, MapName::False);
                return;
            }
            Kind::SymbolMethod | Kind::SymbolPrivateProperty => {
                let end = OutputStream::token_of(node, Prop::end);
                match end {
                    Some(t) if &*t.ty == "name" || &*t.ty == "privatename" => {
                        out.add_mapping(Some(t), MapName::Str(str_of(node, Prop::name)));
                    }
                    t => out.add_mapping(t, MapName::Unset),
                }
                return;
            }
            Kind::ObjectProperty => {
                let name = match node.get(Prop::key) {
                    Val::Str(s) => MapName::Str(s.to_string()),
                    Val::Node(n) if n.is(Kind::Symbol) => MapName::Symbol(str_of(&n, Prop::name)),
                    Val::Undef => MapName::Unset,
                    _ => MapName::Other,
                };
                out.map_start(node, name);
                return;
            }
            Kind::Array
            | Kind::BlockStatement
            | Kind::Catch
            | Kind::Class
            | Kind::Constant
            | Kind::Debugger
            | Kind::DefinitionsLike
            | Kind::Directive
            | Kind::Finally
            | Kind::Jump
            | Kind::Lambda
            | Kind::New
            | Kind::Object
            | Kind::StatementWithBody
            | Kind::Symbol
            | Kind::Switch
            | Kind::SwitchBranch
            | Kind::TemplateString
            | Kind::TemplateSegment
            | Kind::Try => {
                out.map_start(node, MapName::Unset);
                return;
            }
            _ => {}
        }
    }
}

/* -----[ PARENTHESES ]----- */

fn needs_parens(node: &Node, out: &OutputStream) -> bool {
    for k in node.kind().chain() {
        match k {
            Kind::Function => return parens_function(node, out),
            Kind::Arrow => return parens_arrow(node, out),
            Kind::Object => return !out.has_parens() && first_in_statement(out),
            Kind::ClassExpression => return first_in_statement(out),
            Kind::Unary => return parens_unary(node, out),
            Kind::Await => return parens_await(node, out),
            Kind::Sequence => return parens_sequence(node, out),
            Kind::Binary => return parens_binary(node, out),
            Kind::PrivateIn => return parens_private_in(node, out),
            Kind::Yield => return parens_yield(node, out),
            Kind::Chain => {
                let Some(p) = out.parent(0) else { return false };
                if !(p.is(Kind::Call) || p.is(Kind::PropAccess)) {
                    return false;
                }
                return val_is(&p.get(Prop::expression), node);
            }
            Kind::PropAccess => {
                let Some(p) = out.parent(0) else { return false };
                if p.is(Kind::New) && val_is(&p.get(Prop::expression), node) {
                    // new (foo.bar().baz): a call inside needs the parens
                    return walk(node, |n| {
                        if n.is(Kind::Scope) {
                            WalkAction::SkipChildren
                        } else if n.is(Kind::Call) {
                            WalkAction::Abort
                        } else {
                            WalkAction::Continue
                        }
                    });
                }
                return false;
            }
            Kind::PrefixedTemplateString => {
                let Some(p) = out.parent(0) else { return false };
                return p.is(Kind::New) && val_is(&p.get(Prop::expression), node);
            }
            Kind::New => return parens_new(node, out),
            Kind::Call => return parens_call(node, out),
            Kind::Number => {
                let Some(p) = out.parent(0) else { return false };
                if p.is(Kind::PropAccess) && val_is(&p.get(Prop::expression), node) {
                    // `value < 0 || /^0/.test(make_num(value))`: `value` may be text, which `<` reads as a number
                    let v = node.get(Prop::value);
                    return val_to_number(&v) < 0.0
                        || match v {
                            Val::Num(n) => make_num(n),
                            other => make_num_from(js_to_string(&other), None),
                        }
                        .starts_with('0');
                }
                return false;
            }
            Kind::BigInt => {
                let Some(p) = out.parent(0) else { return false };
                if p.is(Kind::PropAccess) && val_is(&p.get(Prop::expression), node) {
                    return node
                        .get(Prop::value)
                        .as_str()
                        .is_some_and(|v| v.starts_with('-'));
                }
                return false;
            }
            Kind::Assign | Kind::Conditional => return parens_assign_conditional(node, out),
            _ => {}
        }
    }
    false
}

fn parens_function(node: &Node, out: &OutputStream) -> bool {
    if !out.has_parens() && first_in_statement(out) {
        return true;
    }
    let p = out.parent(0);
    if out.options().webkit
        && let Some(p) = &p
        && p.is(Kind::PropAccess)
        && val_is(&p.get(Prop::expression), node)
    {
        return true;
    }
    if out.options().wrap_iife
        && let Some(p) = &p
        && p.is(Kind::Call)
        && val_is(&p.get(Prop::expression), node)
    {
        return true;
    }
    if out.options().wrap_func_args
        && let Some(p) = &p
        && p.is(Kind::Call)
        && p.nodes(Prop::args).iter().any(|a| a.same(node))
    {
        return true;
    }
    false
}

fn parens_arrow(node: &Node, out: &OutputStream) -> bool {
    let Some(p) = out.parent(0) else { return false };
    if out.options().wrap_func_args
        && p.is(Kind::Call)
        && p.nodes(Prop::args).iter().any(|a| a.same(node))
    {
        return true;
    }
    (p.is(Kind::PropAccess) && val_is(&p.get(Prop::expression), node))
        || (p.is(Kind::Conditional) && val_is(&p.get(Prop::condition), node))
}

fn parens_unary(node: &Node, out: &OutputStream) -> bool {
    let Some(p) = out.parent(0) else { return false };
    let op = node.str(Prop::operator);
    (p.is(Kind::PropAccess) && val_is(&p.get(Prop::expression), node))
        || (p.is(Kind::Call) && val_is(&p.get(Prop::expression), node))
        || (p.is(Kind::Binary)
            && p.str(Prop::operator).as_deref() == Some("**")
            && node.is(Kind::UnaryPrefix)
            && val_is(&p.get(Prop::left), node)
            && op.as_deref() != Some("++")
            && op.as_deref() != Some("--"))
}

fn parens_await(node: &Node, out: &OutputStream) -> bool {
    let Some(p) = out.parent(0) else { return false };
    (p.is(Kind::PropAccess) && val_is(&p.get(Prop::expression), node))
        || (p.is(Kind::Call) && val_is(&p.get(Prop::expression), node))
        || (p.is(Kind::Binary)
            && p.str(Prop::operator).as_deref() == Some("**")
            && val_is(&p.get(Prop::left), node))
        || (out.options().safari10 && p.is(Kind::UnaryPrefix))
}

fn parens_sequence(node: &Node, out: &OutputStream) -> bool {
    let Some(p) = out.parent(0) else { return false };
    p.is(Kind::Call)
        || p.is(Kind::Unary)
        || p.is(Kind::Binary)
        || p.is(Kind::VarDefLike)
        || (p.is(Kind::PropAccess) && !val_is(&p.get(Prop::property), node))
        || p.is(Kind::Array)
        || p.is(Kind::ObjectProperty)
        || p.is(Kind::Conditional)
        || p.is(Kind::Arrow)
        || p.is(Kind::DefaultAssign)
        || p.is(Kind::Expansion)
        || (p.is(Kind::ForOf) && val_is(&p.get(Prop::object), node))
        || p.is(Kind::Yield)
        || p.is(Kind::Export)
}

fn parens_binary(node: &Node, out: &OutputStream) -> bool {
    let Some(p) = out.parent(0) else { return false };
    // (foo && bar)()
    if p.is(Kind::Call) && val_is(&p.get(Prop::expression), node) {
        return true;
    }
    // typeof (foo && bar)
    if p.is(Kind::Unary) {
        return true;
    }
    // (foo && bar)["prop"], (foo && bar).prop
    if p.is(Kind::PropAccess) && val_is(&p.get(Prop::expression), node) {
        return true;
    }
    // this deals with precedence: 3 * (2 + 1)
    if p.is(Kind::Binary) {
        let parent_op = p.str(Prop::operator);
        let parent_op = parent_op.as_deref().unwrap_or("");
        let op = node.str(Prop::operator);
        let op = op.as_deref().unwrap_or("");
        // It is forbidden for ?? to be used with || or && without parens.
        if op == "??" && (parent_op == "||" || parent_op == "&&") {
            return true;
        }
        if parent_op == "??" && (op == "||" || op == "&&") {
            return true;
        }
        let pp = precedence(parent_op);
        let sp = precedence(op);
        if gt(pp, sp) || (pp == sp && (val_is(&p.get(Prop::right), node) || parent_op == "**")) {
            return true;
        }
    }
    if p.is(Kind::PrivateIn) {
        let op = node.str(Prop::operator);
        let pp = precedence("in");
        let sp = precedence(op.as_deref().unwrap_or(""));
        if gt(pp, sp) || (pp == sp && val_is(&p.get(Prop::value), node)) {
            return true;
        }
    }
    false
}

fn parens_private_in(node: &Node, out: &OutputStream) -> bool {
    let Some(p) = out.parent(0) else { return false };
    if p.is(Kind::Call) && val_is(&p.get(Prop::expression), node) {
        return true;
    }
    if p.is(Kind::Unary) {
        return true;
    }
    if p.is(Kind::PropAccess) && val_is(&p.get(Prop::expression), node) {
        return true;
    }
    if p.is(Kind::Binary) {
        let parent_op = p.str(Prop::operator);
        let parent_op = parent_op.as_deref().unwrap_or("");
        let pp = precedence(parent_op);
        let sp = precedence("in");
        if gt(pp, sp) || (pp == sp && (val_is(&p.get(Prop::right), node) || parent_op == "**")) {
            return true;
        }
    }
    p.is(Kind::PrivateIn) && val_is(&p.get(Prop::value), node)
}

fn parens_yield(node: &Node, out: &OutputStream) -> bool {
    let Some(p) = out.parent(0) else { return false };
    (p.is(Kind::Binary) && p.str(Prop::operator).as_deref() != Some("="))
        || (p.is(Kind::Call) && val_is(&p.get(Prop::expression), node))
        || (p.is(Kind::Conditional) && val_is(&p.get(Prop::condition), node))
        || p.is(Kind::Unary)
        || (p.is(Kind::PropAccess) && val_is(&p.get(Prop::expression), node))
}

fn parens_call(node: &Node, out: &OutputStream) -> bool {
    let Some(p) = out.parent(0) else { return false };
    let expr = node.node(Prop::expression);
    if (p.is(Kind::New) && val_is(&p.get(Prop::expression), node))
        || (p.is(Kind::Export)
            && p.flag(Prop::is_default)
            && expr.as_ref().is_some_and(|e| e.is(Kind::Function)))
    {
        return true;
    }
    // workaround for Safari bug.
    // https://bugs.webkit.org/show_bug.cgi?id=123506
    if expr.as_ref().is_some_and(|e| e.is(Kind::Function))
        && p.is(Kind::PropAccess)
        && val_is(&p.get(Prop::expression), node)
        && let Some(p1) = out.parent(1)
    {
        return p1.is(Kind::Assign) && val_is(&p1.get(Prop::left), &p);
    }
    false
}

fn parens_new(node: &Node, out: &OutputStream) -> bool {
    let Some(p) = out.parent(0) else { return false };
    node.nodes(Prop::args).is_empty()
        && (p.is(Kind::PropAccess)
            || (p.is(Kind::Call) && val_is(&p.get(Prop::expression), node))
            || (p.is(Kind::PrefixedTemplateString) && val_is(&p.get(Prop::prefix), node)))
}

fn parens_assign_conditional(node: &Node, out: &OutputStream) -> bool {
    // (a node printed on its own has no parent, and may still be `({a, b} = c)`)
    let by_parent = out.parent(0).is_some_and(|p| {
        // !(a = false) → true
        p.is(Kind::Unary)
            // 1 + (a = 2) + 3 → 6, side effect setting a = 2
            || (p.is(Kind::Binary) && !p.is(Kind::Assign))
            // (a = func)() —or— new (a = Object)()
            || (p.is(Kind::Call) && val_is(&p.get(Prop::expression), node))
            // (a = foo) ? bar : baz
            || (p.is(Kind::Conditional) && val_is(&p.get(Prop::condition), node))
            // (a = foo)["prop"] —or— (a = foo).prop
            || (p.is(Kind::PropAccess) && val_is(&p.get(Prop::expression), node))
    });
    // ({a, b} = {a: 1, b: 2}), a destructuring assignment
    by_parent
        || (node.is(Kind::Assign)
            && node.node(Prop::left).is_some_and(|left| {
                left.is(Kind::Destructuring) && matches!(left.get(Prop::is_array), Val::Bool(false))
            }))
}

/* -----[ PRINTERS ]----- */

const MISSING_PRINT: &str = "Cannot read properties of undefined (reading 'print')";

/// The child node `p` of `node`, or a recorded TypeError.
fn must(node: &Node, p: Prop, out: &mut OutputStream) -> Option<Node> {
    let r = node.node(p);
    if r.is_none() {
        out.fail(MISSING_PRINT);
    }
    r
}

fn print_prop(node: &Node, p: Prop, out: &mut OutputStream) {
    if let Some(c) = must(node, p, out) {
        c.print(out, false);
    }
}

fn print_args(list: &[Node], out: &mut OutputStream) {
    for (i, arg) in list.iter().enumerate() {
        if i > 0 {
            out.comma();
        }
        arg.print(out, false);
    }
}

fn str_of(node: &Node, p: Prop) -> String {
    match node.get(p) {
        Val::Str(s) => s.to_string(),
        other => js_to_string(&other),
    }
}

fn quote_of(node: &Node) -> String {
    match node.get(Prop::quote) {
        Val::Str(s) => s.to_string(),
        _ => String::new(),
    }
}

fn codegen(node: &Node, out: &mut OutputStream) {
    for k in node.kind().chain() {
        match k {
            Kind::Directive => {
                let value = str_of(node, Prop::value);
                out.print_string(&value, &quote_of(node), false);
                out.semicolon();
            }
            Kind::Expansion => {
                out.print("...");
                print_prop(node, Prop::expression, out);
            }
            Kind::Destructuring => {
                out.print(if node.flag(Prop::is_array) { "[" } else { "{" });
                let names = node.nodes(Prop::names);
                let len = names.len();
                for (i, name) in names.iter().enumerate() {
                    if i > 0 {
                        out.comma();
                    }
                    name.print(out, false);
                    // If the final element is a hole, we need to make sure it doesn't look like a
                    // trailing comma, by inserting an actual trailing comma.
                    if i + 1 == len && name.is(Kind::Hole) {
                        out.comma();
                    }
                }
                out.print(if node.flag(Prop::is_array) { "]" } else { "}" });
            }
            Kind::Debugger => {
                out.print("debugger");
                out.semicolon();
            }
            Kind::Toplevel => {
                display_body(&node.nodes(Prop::body), true, out, true);
                out.print("");
            }
            Kind::LabeledStatement => {
                print_prop(node, Prop::label, out);
                out.colon();
                print_prop(node, Prop::body, out);
            }
            Kind::SimpleStatement => {
                print_prop(node, Prop::body, out);
                out.semicolon();
            }
            Kind::BlockStatement => print_braced(node, out, false),
            Kind::EmptyStatement => out.semicolon(),
            Kind::Do => {
                out.print("do");
                out.space();
                make_block(node.node(Prop::body).as_ref(), out);
                out.space();
                out.print("while");
                out.space();
                out.with_parens(|o| print_prop(node, Prop::condition, o));
                out.semicolon();
            }
            Kind::While => {
                out.print("while");
                out.space();
                out.with_parens(|o| print_prop(node, Prop::condition, o));
                out.space();
                do_print_body(node, out);
            }
            Kind::For => print_for(node, out),
            Kind::ForIn => {
                out.print("for");
                if node.flag(Prop::await_) {
                    out.space();
                    out.print("await");
                }
                out.space();
                out.with_parens(|o| {
                    print_prop(node, Prop::init, o);
                    o.space();
                    o.print(if node.is(Kind::ForOf) { "of" } else { "in" });
                    o.space();
                    print_prop(node, Prop::object, o);
                });
                out.space();
                do_print_body(node, out);
            }
            Kind::With => {
                out.print("with");
                out.space();
                out.with_parens(|o| print_prop(node, Prop::expression, o));
                out.space();
                do_print_body(node, out);
            }
            Kind::Arrow => arrow_do_print(node, out),
            Kind::Lambda => {
                lambda_do_print(node, out, false);
                out.gc_scope(node);
            }
            Kind::PrefixedTemplateString => {
                let tag = node.node(Prop::prefix);
                let parenthesize_tag = tag.as_ref().is_some_and(|t| {
                    t.is(Kind::Lambda)
                        || t.is(Kind::Binary)
                        || t.is(Kind::Conditional)
                        || t.is(Kind::Sequence)
                        || t.is(Kind::Unary)
                        || t.is(Kind::Await)
                        || t.is(Kind::Yield)
                        || (t.is(Kind::Dot)
                            && t.node(Prop::expression).is_some_and(|e| e.is(Kind::Object)))
                });
                if parenthesize_tag {
                    out.print("(");
                }
                print_prop(node, Prop::prefix, out);
                if parenthesize_tag {
                    out.print(")");
                }
                print_prop(node, Prop::template_string, out);
            }
            Kind::TemplateString => {
                let is_tagged = out
                    .parent(0)
                    .is_some_and(|p| p.is(Kind::PrefixedTemplateString));
                out.print("`");
                for seg in node.nodes(Prop::segments) {
                    if !seg.is(Kind::TemplateSegment) {
                        out.print("${");
                        seg.print(out, false);
                        out.print("}");
                    } else if is_tagged {
                        let raw = js_to_string(&seg.get(Prop::raw));
                        out.print(&raw);
                    } else {
                        out.print_template_string_chars(&str_of(&seg, Prop::value));
                    }
                }
                out.print("`");
            }
            Kind::TemplateSegment => out.print_template_string_chars(&str_of(node, Prop::value)),
            Kind::Return => exit_do_print(node, out, "return"),
            Kind::Throw => exit_do_print(node, out, "throw"),
            Kind::Yield => {
                out.print(if node.flag(Prop::is_star) {
                    "yield*"
                } else {
                    "yield"
                });
                if let Some(e) = node.node(Prop::expression) {
                    out.space();
                    e.print(out, false);
                }
            }
            Kind::Await => {
                out.print("await");
                out.space();
                let e = node.node(Prop::expression);
                let parens = !e.as_ref().is_some_and(|e| {
                    e.is(Kind::Call)
                        || e.is(Kind::SymbolRef)
                        || e.is(Kind::PropAccess)
                        || e.is(Kind::Unary)
                        || e.is(Kind::Constant)
                        || e.is(Kind::Await)
                        || e.is(Kind::Object)
                });
                if parens {
                    out.print("(");
                }
                print_prop(node, Prop::expression, out);
                if parens {
                    out.print(")");
                }
            }
            Kind::Break => loop_control_do_print(node, out, "break"),
            Kind::Continue => loop_control_do_print(node, out, "continue"),
            Kind::If => print_if(node, out),
            Kind::Switch => {
                out.print("switch");
                out.space();
                out.with_parens(|o| print_prop(node, Prop::expression, o));
                out.space();
                let body = node.nodes(Prop::body);
                if body.is_empty() {
                    print_braced_empty(node, out);
                } else {
                    let last = body.len() - 1;
                    out.with_block(|o| {
                        for (i, branch) in body.iter().enumerate() {
                            o.indent(true);
                            branch.print(o, false);
                            if i < last && !branch.nodes(Prop::body).is_empty() {
                                o.newline();
                            }
                        }
                    });
                }
            }
            Kind::Default => {
                out.print("default:");
                do_print_body(node, out);
            }
            Kind::Case => {
                out.print("case");
                out.space();
                print_prop(node, Prop::expression, out);
                out.print(":");
                do_print_body(node, out);
            }
            Kind::Try => {
                out.print("try");
                out.space();
                print_prop(node, Prop::body, out);
                if let Some(c) = node.node(Prop::bcatch) {
                    out.space();
                    c.print(out, false);
                }
                if let Some(f) = node.node(Prop::bfinally) {
                    out.space();
                    f.print(out, false);
                }
            }
            Kind::TryBlock => print_braced(node, out, false),
            Kind::Catch => {
                out.print("catch");
                if let Some(arg) = node.node(Prop::argname) {
                    out.space();
                    out.with_parens(|o| arg.print(o, false));
                }
                out.space();
                print_braced(node, out, false);
            }
            Kind::Finally => {
                out.print("finally");
                out.space();
                print_braced(node, out, false);
            }
            Kind::Let => definitions_do_print(node, out, "let"),
            Kind::Var => definitions_do_print(node, out, "var"),
            Kind::Const => definitions_do_print(node, out, "const"),
            Kind::Using => definitions_do_print(
                node,
                out,
                if node.flag(Prop::await_) {
                    "await using"
                } else {
                    "using"
                },
            ),
            Kind::Import => print_import(node, out),
            Kind::ImportMeta => out.print("import.meta"),
            Kind::DynamicImport => {
                match node.str(Prop::phase) {
                    Some(phase) if !phase.is_empty() => out.print(&format!("import.{phase}")),
                    _ => out.print("import"),
                }
                out.with_parens(|o| print_args(&node.nodes(Prop::args), o));
            }
            Kind::NameMapping => print_name_mapping(node, out),
            Kind::Export => print_export(node, out),
            Kind::VarDefLike => {
                print_prop(node, Prop::name, out);
                if let Some(value) = node.node(Prop::value) {
                    out.space();
                    out.print("=");
                    out.space();
                    let p = out.parent(1);
                    let noin = p.is_some_and(|p| p.is(Kind::For) || p.is(Kind::ForIn));
                    parenthesize_for_noin(&value, out, noin);
                }
            }
            Kind::New => {
                out.print("new");
                out.space();
                print_call(node, out);
            }
            Kind::Call => print_call(node, out),
            Kind::Sequence => {
                for (index, n) in node.nodes(Prop::expressions).iter().enumerate() {
                    if index > 0 {
                        out.comma();
                        if out.should_break() {
                            out.newline();
                            out.indent(false);
                        }
                    }
                    n.print(out, false);
                }
            }
            Kind::Dot => print_dot(node, out),
            Kind::DotHash => {
                print_prop(node, Prop::expression, out);
                let prop = str_of(node, Prop::property);
                if node.flag(Prop::optional) {
                    out.print("?");
                }
                out.print(".#");
                out.map_end(node, MapName::Unset);
                out.print_name(&prop);
            }
            Kind::Sub => {
                print_prop(node, Prop::expression, out);
                if node.flag(Prop::optional) {
                    out.print("?.");
                }
                out.print("[");
                print_prop(node, Prop::property, out);
                out.print("]");
            }
            Kind::Chain => print_prop(node, Prop::expression, out),
            Kind::UnaryPrefix => {
                let op = str_of(node, Prop::operator);
                if op == "--" && out.last().ends_with('!') {
                    // avoid printing "<!--"
                    out.print(" ");
                }
                out.print(&op);
                let expr = node.node(Prop::expression);
                let starts_alpha = op.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
                let ends_sign = op.ends_with('+') || op.ends_with('-');
                let inner_sign = expr.as_ref().is_some_and(|e| {
                    e.is(Kind::UnaryPrefix)
                        && e.str(Prop::operator)
                            .is_some_and(|o| o.starts_with('+') || o.starts_with('-'))
                });
                if starts_alpha || (ends_sign && inner_sign) {
                    out.space();
                }
                print_prop(node, Prop::expression, out);
            }
            Kind::UnaryPostfix => {
                print_prop(node, Prop::expression, out);
                out.print(&str_of(node, Prop::operator));
            }
            Kind::Binary => {
                let op = str_of(node, Prop::operator);
                print_prop(node, Prop::left, out);
                if op.starts_with('>') && out.last().ends_with("--") {
                    // space is mandatory to avoid outputting -->
                    out.print(" ");
                } else {
                    // the space is optional depending on "beautify"
                    out.space();
                }
                out.print(&op);
                out.space();
                print_prop(node, Prop::right, out);
            }
            Kind::Conditional => {
                print_prop(node, Prop::condition, out);
                out.space();
                out.print("?");
                out.space();
                print_prop(node, Prop::consequent, out);
                out.space();
                out.colon();
                print_prop(node, Prop::alternative, out);
            }
            Kind::Array => {
                out.with_square(|o| {
                    let a = node.nodes(Prop::elements);
                    let len = a.len();
                    if len > 0 {
                        o.space();
                    }
                    for (i, exp) in a.iter().enumerate() {
                        if i > 0 {
                            o.comma();
                        }
                        exp.print(o, false);
                        // If the final element is a hole, we need to make sure it doesn't look like a
                        // trailing comma, by inserting an actual trailing comma.
                        if i + 1 == len && exp.is(Kind::Hole) {
                            o.comma();
                        }
                    }
                    if len > 0 {
                        o.space();
                    }
                });
            }
            Kind::Object => {
                let props = node.nodes(Prop::properties);
                if !props.is_empty() {
                    out.with_block(|o| {
                        for (i, prop) in props.iter().enumerate() {
                            if i > 0 {
                                o.print(",");
                                o.newline();
                            }
                            o.indent(false);
                            prop.print(o, false);
                        }
                        o.newline();
                    });
                } else {
                    print_braced_empty(node, out);
                }
            }
            Kind::Class => print_class(node, out),
            Kind::NewTarget => out.print("new.target"),
            Kind::ObjectKeyVal => print_object_key_val(node, out),
            Kind::ClassPrivateProperty => {
                if node.flag(Prop::static_) {
                    out.print("static");
                    out.space();
                }
                out.print("#");
                let key_name = node
                    .node(Prop::key)
                    .map(|k| str_of(&k, Prop::name))
                    .unwrap_or_default();
                print_property_name(&key_name, "", out);
                if let Some(v) = node.node(Prop::value) {
                    out.print("=");
                    v.print(out, false);
                }
                out.semicolon();
            }
            Kind::ClassProperty => {
                if node.flag(Prop::static_) {
                    out.print("static");
                    out.space();
                }
                let key = node.node(Prop::key);
                if let Some(key) = key.as_ref().filter(|k| k.is(Kind::SymbolClassProperty)) {
                    print_property_name(&str_of(key, Prop::name), &quote_of(node), out);
                } else {
                    out.print("[");
                    print_prop(node, Prop::key, out);
                    out.print("]");
                }
                if let Some(v) = node.node(Prop::value) {
                    out.print("=");
                    v.print(out, false);
                }
                out.semicolon();
            }
            Kind::ObjectSetter => print_getter_setter(node, Some("set"), false, out),
            Kind::ObjectGetter => print_getter_setter(node, Some("get"), false, out),
            Kind::PrivateSetter => print_getter_setter(node, Some("set"), true, out),
            Kind::PrivateGetter => print_getter_setter(node, Some("get"), true, out),
            Kind::ConciseMethod => print_getter_setter(node, method_type(node, out), false, out),
            Kind::PrivateMethod => print_getter_setter(node, method_type(node, out), true, out),
            Kind::PrivateIn => {
                print_prop(node, Prop::key, out);
                out.space();
                out.print("in");
                out.space();
                print_prop(node, Prop::value, out);
            }
            Kind::SymbolPrivateProperty => {
                let name = js_to_string(&node.get(Prop::name));
                out.print(&format!("#{name}"));
            }
            Kind::ClassStaticBlock => {
                out.print("static");
                out.space();
                print_braced(node, out, false);
            }
            Kind::This | Kind::Super => out.print(if k == Kind::This { "this" } else { "super" }),
            Kind::Symbol => out.print_name(&symbol_print_name(node)),
            Kind::Hole => {}
            Kind::String => {
                let value = str_of(node, Prop::value);
                let in_directive = out.in_directive;
                out.print_string(&value, &quote_of(node), in_directive);
            }
            Kind::Number => {
                let raw = node.get(Prop::raw);
                if (out.options().keep_numbers || out.use_asm.is_some()) && raw.truthy() {
                    out.print(&js_to_string(&raw));
                } else {
                    let v = node.get(Prop::value);
                    match v {
                        Val::Num(n) => out.print(&make_num(n)),
                        // `num.toString(10)` of `make_num`
                        Val::Undef => {
                            out.fail("Cannot read properties of undefined (reading 'toString')")
                        }
                        Val::Null => {
                            out.fail("Cannot read properties of null (reading 'toString')")
                        }
                        other => out.print(&make_num_from(js_to_string(&other), None)),
                    }
                }
            }
            Kind::BigInt => {
                let raw = node.get(Prop::raw);
                if out.options().keep_numbers && raw.truthy() {
                    out.print(&js_to_string(&raw));
                } else {
                    let v = js_to_string(&node.get(Prop::value));
                    out.print(&format!("{v}n"));
                }
            }
            Kind::RegExp => print_regexp(node, out),
            Kind::Null => out.print("null"),
            Kind::True => out.print("true"),
            Kind::False => out.print("false"),
            Kind::NaN => out.print("NaN"),
            Kind::Infinity => out.print("Infinity"),
            Kind::Undefined => out.print("undefined"),
            Kind::Constant => {
                // `output.print(self.getValue())` for a constant that is none of the above.
                let v = js_to_string(&node.get(Prop::value));
                out.print(&v);
            }
            Kind::Statement => {
                print_prop(node, Prop::body, out);
                out.semicolon();
            }
            _ => {}
        }
        // The nearest class that has a generator wins.
        if printer_exists(k) {
            return;
        }
    }
    out.fail("generator is not a function");
}

/// Whether `codegen` has an arm for the class (kept in step with the match above).
fn printer_exists(k: Kind) -> bool {
    matches!(
        k,
        Kind::Directive
            | Kind::Expansion
            | Kind::Destructuring
            | Kind::Debugger
            | Kind::Toplevel
            | Kind::LabeledStatement
            | Kind::SimpleStatement
            | Kind::BlockStatement
            | Kind::EmptyStatement
            | Kind::Do
            | Kind::While
            | Kind::For
            | Kind::ForIn
            | Kind::With
            | Kind::Arrow
            | Kind::Lambda
            | Kind::PrefixedTemplateString
            | Kind::TemplateString
            | Kind::TemplateSegment
            | Kind::Return
            | Kind::Throw
            | Kind::Yield
            | Kind::Await
            | Kind::Break
            | Kind::Continue
            | Kind::If
            | Kind::Switch
            | Kind::Default
            | Kind::Case
            | Kind::Try
            | Kind::TryBlock
            | Kind::Catch
            | Kind::Finally
            | Kind::Let
            | Kind::Var
            | Kind::Const
            | Kind::Using
            | Kind::Import
            | Kind::ImportMeta
            | Kind::DynamicImport
            | Kind::NameMapping
            | Kind::Export
            | Kind::VarDefLike
            | Kind::New
            | Kind::Call
            | Kind::Sequence
            | Kind::Dot
            | Kind::DotHash
            | Kind::Sub
            | Kind::Chain
            | Kind::UnaryPrefix
            | Kind::UnaryPostfix
            | Kind::Binary
            | Kind::Conditional
            | Kind::Array
            | Kind::Object
            | Kind::Class
            | Kind::NewTarget
            | Kind::ObjectKeyVal
            | Kind::ClassPrivateProperty
            | Kind::ClassProperty
            | Kind::ObjectSetter
            | Kind::ObjectGetter
            | Kind::PrivateSetter
            | Kind::PrivateGetter
            | Kind::ConciseMethod
            | Kind::PrivateMethod
            | Kind::PrivateIn
            | Kind::SymbolPrivateProperty
            | Kind::ClassStaticBlock
            | Kind::This
            | Kind::Super
            | Kind::Symbol
            | Kind::Hole
            | Kind::String
            | Kind::Number
            | Kind::BigInt
            | Kind::RegExp
            | Kind::Null
            | Kind::True
            | Kind::False
            | Kind::NaN
            | Kind::Infinity
            | Kind::Undefined
            | Kind::Constant
            | Kind::Statement
    )
}

fn method_type(node: &Node, out: &mut OutputStream) -> Option<&'static str> {
    let value = node.node(Prop::value);
    if value.is_none() {
        // `self.value.is_generator` is the first thing the printer reads
        out.fail("Cannot read properties of undefined (reading 'is_generator')");
    }
    let generator = value.as_ref().is_some_and(|v| v.flag(Prop::is_generator));
    let is_async = value.as_ref().is_some_and(|v| v.flag(Prop::async_));
    if generator && is_async {
        Some("async*")
    } else if generator {
        Some("*")
    } else if is_async {
        Some("async")
    } else {
        None
    }
}

fn display_body(body: &[Node], is_toplevel: bool, out: &mut OutputStream, allow_directives: bool) {
    let last = body.len() as i64 - 1;
    out.in_directive = allow_directives;
    for (i, stmt) in body.iter().enumerate() {
        let is_string_stmt = stmt.is(Kind::SimpleStatement)
            && stmt.node(Prop::body).is_some_and(|b| b.is(Kind::String));
        if out.in_directive
            && !(stmt.is(Kind::Directive) || stmt.is(Kind::EmptyStatement) || is_string_stmt)
        {
            out.in_directive = false;
        }
        if !stmt.is(Kind::EmptyStatement) {
            out.indent(false);
            stmt.print(out, false);
            if !(i as i64 == last && is_toplevel) {
                out.newline();
                if is_toplevel {
                    out.newline();
                }
            }
        }
        if out.in_directive && is_string_stmt {
            out.in_directive = false;
        }
    }
    out.in_directive = false;
}

/// `_do_print_body`: a statement with a body prints it (braced or not); a switch branch prints its
/// statements.
fn do_print_body(node: &Node, out: &mut OutputStream) {
    if node.is(Kind::SwitchBranch) {
        out.newline();
        for stmt in node.nodes(Prop::body) {
            out.indent(false);
            stmt.print(out, false);
            out.newline();
        }
    } else {
        print_maybe_braced_body(node.node(Prop::body).as_ref(), out);
    }
}

fn print_braced_empty(node: &Node, out: &mut OutputStream) {
    out.print("{");
    let col = out.next_indent();
    out.with_indent(col, |o| o.append_comments(node, true));
    out.map_end(node, MapName::Unset);
    out.print("}");
}

fn print_braced(node: &Node, out: &mut OutputStream, allow_directives: bool) {
    let body = node.nodes(Prop::body);
    if !body.is_empty() {
        out.with_block(|o| {
            display_body(&body, false, o, allow_directives);
            o.map_end(node, MapName::Unset);
        });
    } else {
        print_braced_empty(node, out);
    }
}

fn print_for(node: &Node, out: &mut OutputStream) {
    out.print("for");
    out.space();
    out.with_parens(|o| {
        if let Some(init) = node.node(Prop::init) {
            if init.is(Kind::DefinitionsLike) {
                init.print(o, false);
            } else {
                parenthesize_for_noin(&init, o, true);
            }
            o.print(";");
            o.space();
        } else {
            o.print(";");
        }
        if let Some(c) = node.node(Prop::condition) {
            c.print(o, false);
            o.print(";");
            o.space();
        } else {
            o.print(";");
        }
        if let Some(step) = node.node(Prop::step) {
            step.print(o, false);
        }
    });
    out.space();
    do_print_body(node, out);
}

/* -----[ functions ]----- */

fn lambda_do_print(node: &Node, out: &mut OutputStream, nokeyword: bool) {
    let name = node.node(Prop::name);
    if !nokeyword {
        if node.flag(Prop::async_) {
            out.print("async");
            out.space();
        }
        out.print("function");
        if node.flag(Prop::is_generator) {
            out.star();
        }
        if name.is_some() {
            out.space();
        }
    }
    if let Some(name) = &name {
        if name.is(Kind::Symbol) {
            name.print(out, false);
        } else if nokeyword {
            out.with_square(|o| name.print(o, false)); // Computed method name
        }
    }
    out.with_parens(|o| print_args(&node.nodes(Prop::argnames), o));
    out.space();
    print_braced(node, out, true);
}

fn arrow_do_print(node: &Node, out: &mut OutputStream) {
    let parent = out.parent(0);
    let needs_parens = parent.as_ref().is_some_and(|p| {
        (p.is(Kind::Binary) && !p.is(Kind::Assign) && !p.is(Kind::DefaultAssign))
            || p.is(Kind::Unary)
            || (p.is(Kind::Call) && val_is(&p.get(Prop::expression), node))
    });
    if needs_parens {
        out.print("(");
    }
    if node.flag(Prop::async_) {
        out.print("async");
        out.space();
    }
    let argnames = node.nodes(Prop::argnames);
    if argnames.len() == 1 && argnames[0].is(Kind::Symbol) {
        argnames[0].print(out, false);
    } else {
        out.with_parens(|o| print_args(&argnames, o));
    }
    out.space();
    out.print("=>");
    out.space();
    let body = node.nodes(Prop::body);
    if body.len() == 1 && body[0].is(Kind::Return) {
        match body[0].node(Prop::value) {
            None => out.print("{}"),
            Some(returned) => {
                if left_is_object(&returned) {
                    out.print("(");
                    returned.print(out, false);
                    out.print(")");
                } else {
                    returned.print(out, false);
                }
            }
        }
    } else {
        print_braced(node, out, false);
    }
    if needs_parens {
        out.print(")");
    }
    out.gc_scope(node);
}

fn exit_do_print(node: &Node, out: &mut OutputStream, kind: &str) {
    out.print(kind);
    if let Some(value) = node.node(Prop::value) {
        out.space();
        let comments = match value.get(Prop::start) {
            Val::Token(t) => t.comments_before.borrow().clone(),
            _ => {
                out.fail("Cannot read properties of undefined (reading 'comments_before')");
                None
            }
        };
        let unprinted =
            comments.is_some_and(|c| !c.borrow().is_empty() && !out.printed_has_list(&c));
        if unprinted {
            out.print("(");
            value.print(out, false);
            out.print(")");
        } else {
            value.print(out, false);
        }
    }
    out.semicolon();
}

fn loop_control_do_print(node: &Node, out: &mut OutputStream, kind: &str) {
    out.print(kind);
    if let Some(label) = node.node(Prop::label) {
        out.space();
        label.print(out, false);
    }
    out.semicolon();
}

/* -----[ if ]----- */

fn make_then(node: &Node, out: &mut OutputStream) {
    let mut b = node.node(Prop::body);
    if out.options().braces || (out.options().ie8 && b.as_ref().is_some_and(|b| b.is(Kind::Do))) {
        make_block(b.as_ref(), out);
        return;
    }
    // The squeezer replaces "block"-s that contain only a single statement with the statement itself;
    // technically, the AST is correct, but this can create problems when we output an IF having an ELSE
    // clause where the THEN clause ends in an IF *without* an ELSE block (then the outer ELSE would
    // refer to the inner IF). This function checks for this case and adds the block braces if needed.
    if b.is_none() {
        out.force_semicolon();
        return;
    }
    loop {
        match &b {
            Some(n) if n.is(Kind::If) => {
                if n.node(Prop::alternative).is_none() {
                    make_block(node.node(Prop::body).as_ref(), out);
                    return;
                }
                b = n.node(Prop::alternative);
            }
            Some(n) if n.is(Kind::StatementWithBody) => b = n.node(Prop::body),
            _ => break,
        }
    }
    print_maybe_braced_body(node.node(Prop::body).as_ref(), out);
}

fn print_if(node: &Node, out: &mut OutputStream) {
    out.print("if");
    out.space();
    out.with_parens(|o| print_prop(node, Prop::condition, o));
    out.space();
    if let Some(alt) = node.node(Prop::alternative) {
        make_then(node, out);
        out.space();
        out.print("else");
        out.space();
        if alt.is(Kind::If) {
            alt.print(out, false);
        } else {
            print_maybe_braced_body(Some(&alt), out);
        }
    } else {
        do_print_body(node, out);
    }
}

/* -----[ var/const, import/export ]----- */

fn definitions_do_print(node: &Node, out: &mut OutputStream, kind: &str) {
    out.print(kind);
    out.space();
    print_args(&node.nodes(Prop::definitions), out);
    let p = out.parent(0);
    let in_for = p
        .as_ref()
        .is_some_and(|p| p.is(Kind::For) || p.is(Kind::ForIn));
    let output_semicolon = !in_for
        || p.as_ref()
            .is_some_and(|p| !val_is(&p.get(Prop::init), node));
    if output_semicolon {
        out.semicolon();
    }
}

fn print_import(node: &Node, out: &mut OutputStream) {
    out.print("import");
    out.space();
    if let Some(phase) = node.str(Prop::phase).filter(|p| !p.is_empty()) {
        out.print(&phase);
        out.space();
    }
    let imported_name = node.node(Prop::imported_name);
    if let Some(n) = &imported_name {
        n.print(out, false);
    }
    let has_names = node.get(Prop::imported_names).truthy();
    if imported_name.is_some() && has_names {
        out.print(",");
        out.space();
    }
    if has_names {
        let names = node.nodes(Prop::imported_names);
        let single_star = names.len() == 1
            && names[0].node(Prop::foreign_name).is_some_and(|f| {
                f.str(Prop::name).as_deref() == Some("*") && !f.get(Prop::quote).truthy()
            });
        if single_star {
            names[0].print(out, false);
        } else {
            out.print("{");
            for (i, name_import) in names.iter().enumerate() {
                out.space();
                name_import.print(out, false);
                if i + 1 < names.len() {
                    out.print(",");
                }
            }
            out.space();
            out.print("}");
        }
    }
    if imported_name.is_some() || has_names {
        out.space();
        out.print("from");
        out.space();
    }
    print_prop(node, Prop::module_name, out);
    if let Some(attrs) = node.node(Prop::attributes) {
        out.print("with");
        attrs.print(out, false);
    }
    out.semicolon();
}

fn print_name_mapping(node: &Node, out: &mut OutputStream) {
    let is_import = out.parent(0).is_some_and(|p| p.is(Kind::Import));
    let Some(name) = must(node, Prop::name, out) else {
        return;
    };
    let Some(foreign_name) = must(node, Prop::foreign_name, out) else {
        return;
    };
    let definition = symbol_definition(&name);
    let mangled = definition
        .and_then(|d| d.mangled_name)
        .filter(|m| !m.is_empty());
    let name_text = match mangled {
        Some(m) => m.to_string(),
        None => js_to_string(&name.get(Prop::name)),
    };
    let foreign_text = js_to_string(&foreign_name.get(Prop::name));
    let mut names_are_different = name_text != foreign_text;
    let foreign_quote = foreign_name.get(Prop::quote).truthy();
    let name_quote = name.get(Prop::quote).truthy();
    if !names_are_different && foreign_text == "*" && foreign_quote != name_quote {
        // export * as "*"
        names_are_different = true;
    }
    let foreign_name_is_name = !foreign_quote;
    let print_foreign = |o: &mut OutputStream| {
        if foreign_name_is_name {
            o.print(&foreign_text);
        } else {
            o.print_string(&foreign_text, &quote_of(&foreign_name), false);
        }
    };
    let print_name = |o: &mut OutputStream| {
        if !name_quote {
            name.print(o, false);
        } else {
            o.print_string(
                &js_to_string(&name.get(Prop::name)),
                &quote_of(&name),
                false,
            );
        }
    };
    if names_are_different {
        if is_import {
            print_foreign(out);
        } else {
            print_name(out);
        }
        out.space();
        out.print("as");
        out.space();
        if is_import {
            name.print(out, false);
        } else {
            print_foreign(out);
        }
    } else {
        print_name(out);
    }
}

fn print_export(node: &Node, out: &mut OutputStream) {
    out.print("export");
    out.space();
    if node.flag(Prop::is_default) {
        out.print("default");
        out.space();
    }
    let exported_value = node.node(Prop::exported_value);
    if node.get(Prop::exported_names).truthy() {
        let names = node.nodes(Prop::exported_names);
        let single_star = names.len() == 1
            && names[0].node(Prop::name).is_some_and(|n| {
                n.str(Prop::name).as_deref() == Some("*") && !n.get(Prop::quote).truthy()
            });
        if single_star {
            names[0].print(out, false);
        } else {
            out.print("{");
            for (i, name_export) in names.iter().enumerate() {
                out.space();
                name_export.print(out, false);
                if i + 1 < names.len() {
                    out.print(",");
                }
            }
            out.space();
            out.print("}");
        }
    } else if let Some(v) = &exported_value {
        v.print(out, false);
    } else if let Some(d) = node.node(Prop::exported_definition) {
        d.print(out, false);
        if d.is(Kind::Definitions) {
            return;
        }
    }
    if let Some(m) = node.node(Prop::module_name) {
        out.space();
        out.print("from");
        out.space();
        m.print(out, false);
    }
    if let Some(attrs) = node.node(Prop::attributes) {
        out.print("with");
        attrs.print(out, false);
    }
    let value_needs_semicolon = exported_value
        .as_ref()
        .is_some_and(|v| !(v.is(Kind::Defun) || v.is(Kind::Function) || v.is(Kind::Class)));
    if value_needs_semicolon
        || node.get(Prop::module_name).truthy()
        || node.get(Prop::exported_names).truthy()
    {
        out.semicolon();
    }
}

fn parenthesize_for_noin(node: &Node, out: &mut OutputStream, noin: bool) {
    let mut parens = false;
    // need to take some precautions here: https://github.com/mishoo/UglifyJS2/issues/60
    if noin {
        parens = walk(node, |n| {
            // Don't go into scopes -- except arrow functions:
            // https://github.com/terser/terser/issues/1019#issuecomment-877642607
            if n.is(Kind::Scope) && !n.is(Kind::Arrow) {
                return WalkAction::SkipChildren;
            }
            if (n.is(Kind::Binary) && n.str(Prop::operator).as_deref() == Some("in"))
                || n.is(Kind::PrivateIn)
            {
                return WalkAction::Abort;
            }
            WalkAction::Continue
        });
    }
    node.print(out, parens);
}

/* -----[ other expressions ]----- */

fn print_call(node: &Node, out: &mut OutputStream) {
    print_prop(node, Prop::expression, out);
    if node.is(Kind::New) && node.nodes(Prop::args).is_empty() {
        return;
    }
    if let Some(e) = node.node(Prop::expression)
        && (e.is(Kind::Call) || e.is(Kind::Lambda))
    {
        out.map_start(node, MapName::Unset);
    }
    if node.flag(Prop::optional) {
        out.print("?.");
    }
    out.with_parens(|o| print_args(&node.nodes(Prop::args), o));
}

fn print_dot(node: &Node, out: &mut OutputStream) {
    let expr = node.node(Prop::expression);
    match &expr {
        Some(e) => e.print(out, false),
        None => out.fail(MISSING_PRINT),
    }
    let prop = str_of(node, Prop::property);
    let print_computed = if is_all_reserved_word(&prop) {
        out.options().ie8
    } else {
        !is_identifier_string(&prop, out.options().ecma >= 2015 && !out.options().safari10)
    };
    let optional = node.flag(Prop::optional);
    if optional {
        out.print("?.");
    }
    if print_computed {
        out.print("[");
        out.map_end(node, MapName::Unset);
        out.print_string(&prop, "", false);
        out.print("]");
    } else {
        if let Some(e) = &expr
            && e.is(Kind::Number)
            && val_to_number(&e.get(Prop::value)) >= 0.0
        {
            let has = out.last().chars().any(|c| {
                matches!(c, 'x' | 'X' | '.' | ')') || c.is_ascii_hexdigit() && !c.is_ascii_digit()
            });
            if !has {
                out.print(".");
            }
        }
        if !optional {
            out.print(".");
        }
        out.map_end(node, MapName::Unset);
        out.print_name(&prop);
    }
}

fn print_regexp(node: &Node, out: &mut OutputStream) {
    let (source, flags) = match node.get(Prop::value) {
        Val::Regex(r) => (r.0.to_string(), r.1.to_string()),
        _ => (String::new(), String::new()),
    };
    let source = regexp_source_fix(&source);
    let flags = if flags.is_empty() {
        String::new()
    } else {
        sort_regexp_flags(&flags)
    };
    // Avoid outputting end of script tag: source.replace(/(<\s*\/\s*script)/i, ($, $1) => $1.replace("/", "\\/"))
    let source = escape_script_close(&source);
    // /^\s*script/i.test(source)
    let starts_script = {
        let t: Vec<char> = source
            .chars()
            .skip_while(|c| is_js_space(*c))
            .take(6)
            .collect();
        t.len() == 6
            && t.iter()
                .zip("script".chars())
                .all(|(a, b)| a.to_ascii_lowercase() == b && a.is_ascii())
    };
    if starts_script && out.last().ends_with('<') {
        out.print(" ");
    }
    let text = out.to_utf8(&format!("/{source}/{flags}"), false, true);
    out.print(&text);
    if let Some(parent) = out.parent(0) {
        let op = parent.str(Prop::operator);
        if parent.is(Kind::Binary)
            && op.as_deref().is_some_and(|o| {
                o.chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            })
            && val_is(&parent.get(Prop::left), node)
        {
            out.print(" ");
        }
    }
}

/// `source.replace(/(<\s*\/\s*script)/i, ($, $1) => $1.replace("/", "\\/"))`: the first match only.
fn escape_script_close(source: &str) -> String {
    let u = str_units(source);
    let script: Vec<u16> = ascii_units("script").collect();
    let lower = |c: u16| {
        if (0x41..=0x5a).contains(&c) {
            c + 32
        } else {
            c
        }
    };
    for i in 0..u.len() {
        if u[i] != 0x3c {
            continue;
        }
        let mut j = i + 1;
        while j < u.len() && is_js_space_unit(u[j]) {
            j += 1;
        }
        if j >= u.len() || u[j] != 0x2f {
            continue;
        }
        let slash = j;
        j += 1;
        while j < u.len() && is_js_space_unit(u[j]) {
            j += 1;
        }
        if j + 6 <= u.len()
            && u[j..j + 6]
                .iter()
                .zip(&script)
                .all(|(a, b)| lower(*a) == *b)
        {
            let mut r: Vec<u16> = u[..slash].to_vec();
            r.push(0x5c);
            r.extend_from_slice(&u[slash..]);
            return units_to_string(&r);
        }
    }
    source.to_string()
}

/* -----[ classes and properties ]----- */

fn print_class(node: &Node, out: &mut OutputStream) {
    out.print("class");
    out.space();
    if let Some(name) = node.node(Prop::name) {
        name.print(out, false);
        out.space();
    }
    if let Some(ext) = node.node(Prop::extends_) {
        let parens = !(ext.is(Kind::SymbolRef)
            || ext.is(Kind::PropAccess)
            || ext.is(Kind::ClassExpression)
            || ext.is(Kind::Function));
        out.print("extends");
        if parens {
            out.print("(");
        } else {
            out.space();
        }
        ext.print(out, false);
        if parens {
            out.print(")");
        } else {
            out.space();
        }
    }
    let props = node.nodes(Prop::properties);
    if !props.is_empty() {
        out.with_block(|o| {
            for (i, prop) in props.iter().enumerate() {
                if i > 0 {
                    o.newline();
                }
                o.indent(false);
                prop.print(o, false);
            }
            o.newline();
        });
    } else {
        out.print("{}");
    }
}

/// `print_property_name(key, quote, output)`: prints a property name; returns whether it can be used as
/// a shorthand.
fn print_property_name(key: &str, quote: &str, out: &mut OutputStream) -> bool {
    if out.options().quote_keys {
        out.print_string(key, "", false);
        return false;
    }
    // "" + +key == key && key >= 0
    let n = js_string_to_number(key);
    if number_to_string(n) == key && n >= 0.0 {
        if out.options().keep_numbers {
            out.print(key);
            return false;
        }
        out.print(&make_num_from(key.to_string(), None));
        return false;
    }
    let print_string = if is_all_reserved_word(key) {
        out.options().ie8
    } else if out.options().ecma < 2015 || out.options().safari10 {
        !is_basic_identifier_string(key)
    } else {
        !is_identifier_string(key, true)
    };
    if print_string || (!quote.is_empty() && out.options().keep_quoted_props) {
        out.print_string(key, quote, false);
        return false;
    }
    out.print_name(key);
    true
}

fn symbol_name_for_shorthand(node: &Node) -> String {
    symbol_print_name(node)
}

fn print_object_key_val(node: &Node, out: &mut OutputStream) {
    let key = node.get(Prop::key);
    let key_is_node = matches!(key, Val::Node(_));
    let try_shorthand = out.shorthand() && !key_is_node;
    let key_str = js_to_string(&key);
    let value = node.node(Prop::value);
    let quote = quote_of(node);
    if try_shorthand
        && value
            .as_ref()
            .is_some_and(|v| v.is(Kind::Symbol) && symbol_name_for_shorthand(v) == key_str)
        && !is_all_reserved_word(&key_str)
    {
        let was_shorthand = print_property_name(&key_str, &quote, out);
        if !was_shorthand {
            out.colon();
            print_prop(node, Prop::value, out);
        }
    } else if try_shorthand
        && value.as_ref().is_some_and(|v| {
            v.is(Kind::DefaultAssign)
                && v.node(Prop::left)
                    .is_some_and(|l| l.is(Kind::Symbol) && symbol_name_for_shorthand(&l) == key_str)
        })
    {
        let v = value.unwrap_or_else(|| node.clone());
        let was_shorthand = print_property_name(&key_str, &quote, out);
        if !was_shorthand {
            out.colon();
            print_prop(&v, Prop::left, out);
        }
        out.space();
        out.print("=");
        out.space();
        print_prop(&v, Prop::right, out);
    } else {
        if let Val::Node(k) = &key {
            out.with_square(|o| k.print(o, false));
        } else {
            print_property_name(&key_str, &quote, out);
        }
        out.colon();
        print_prop(node, Prop::value, out);
    }
}

fn print_getter_setter(node: &Node, ty: Option<&str>, is_private: bool, out: &mut OutputStream) {
    if node.flag(Prop::static_) {
        out.print("static");
        out.space();
    }
    if let Some(t) = ty {
        out.print(t);
        out.space();
    }
    let key = node.node(Prop::key);
    match key {
        Some(k) if k.is(Kind::SymbolMethod) => {
            if is_private {
                out.print("#");
            }
            print_property_name(&str_of(&k, Prop::name), &quote_of(node), out);
            add_source_map(&k, out);
        }
        Some(k) => out.with_square(|o| k.print(o, false)),
        None => out.fail(MISSING_PRINT),
    }
    match node.node(Prop::value) {
        Some(v) => lambda_do_print(&v, out, true),
        None => out.fail("Cannot read properties of undefined (reading '_do_print')"),
    }
}

/* -----[ blocks ]----- */

/// `if, for, while, may or may not have braces surrounding its body`.
fn print_maybe_braced_body(stat: Option<&Node>, out: &mut OutputStream) {
    if out.options().braces {
        make_block(stat, out);
    } else {
        match stat {
            None => out.force_semicolon(),
            Some(s) if s.is(Kind::EmptyStatement) => out.force_semicolon(),
            Some(s) if (s.is(Kind::DefinitionsLike) && !s.is(Kind::Var)) || s.is(Kind::Class) => {
                make_block(Some(s), out)
            }
            Some(s) => s.print(out, false),
        }
    }
}

fn make_block(stmt: Option<&Node>, out: &mut OutputStream) {
    match stmt {
        None => out.print("{}"),
        Some(s) if s.is(Kind::EmptyStatement) => out.print("{}"),
        Some(s) if s.is(Kind::BlockStatement) => s.print(out, false),
        Some(s) => out.with_block(|o| {
            o.indent(false);
            s.print(o, false);
            o.newline();
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::astjson::node_from_json;
    use serde_json::json;

    fn print(tree: serde_json::Value, opts: serde_json::Value) -> Result<String, String> {
        let o = OutputOptions::from_json(&opts)?;
        print_to_string(&node_from_json(&tree), &o)
    }

    fn sym(name: &str) -> serde_json::Value {
        json!({"_": "SymbolRef", "name": name})
    }

    #[test]
    fn numbers_print_the_shortest_way() {
        for (n, s) in [
            (1e21, "1e21"),
            (0.5, ".5"),
            (1000.0, "1e3"),
            (100.0, "100"),
            (0.0001, "1e-4"),
            (4294967295.0, "4294967295"),
            (1e300, "1e300"),
            (1.5e300, "1.5e300"),
            (123456789012345680000.0, "0x6b14e9f812f368000"),
            (0.000001, "1e-6"),
            (1.5e-7, "15e-8"),
            (12e4, "12e4"),
            (-0.0, "0"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
        ] {
            assert_eq!(make_num(n), s, "{n:e}");
        }
    }

    #[test]
    fn strings_choose_the_quote_that_needs_fewer_escapes() {
        let out = OutputStream::new(Some(&OutputOptions::default())).unwrap();
        assert_eq!(out.encode_string("a\"b", ""), "'a\"b'");
        assert_eq!(out.encode_string("a'b\"c'", ""), "\"a'b\\\"c'\"");
        assert_eq!(out.encode_string("</script>", ""), "\"<\\/script>\"");
        assert_eq!(out.encode_string("\0\u{1}1", ""), "\"\\0\u{1}1\"");
        assert_eq!(out.encode_string("\0", ""), "\"\\0\"");
        assert_eq!(out.encode_string("\u{0}7", ""), "\"\\x007\"");
        let ascii = OutputOptions {
            ascii_only: true,
            ..Default::default()
        };
        let out = OutputStream::new(Some(&ascii)).unwrap();
        assert_eq!(
            out.encode_string("é€😀\u{7f}", ""),
            "\"\\xe9\\u20ac\\ud83d\\ude00\\x7f\""
        );
        let ascii15 = OutputOptions {
            ascii_only: true,
            ecma: 2015,
            ..Default::default()
        };
        let out = OutputStream::new(Some(&ascii15)).unwrap();
        assert_eq!(out.encode_string("😀", ""), "\"\\u{1f600}\"");
        let lone = js::from_units(&[0x61, 0xd800]);
        let plain = OutputStream::new(Some(&OutputOptions::default())).unwrap();
        assert_eq!(plain.encode_string(&lone, ""), "\"a\\ud800\"");
    }

    #[test]
    fn options_are_checked_like_defaults_does() {
        assert_eq!(
            OutputOptions::from_json(&json!({"beautfy": true})).unwrap_err(),
            "`beautfy` is not a supported option"
        );
        assert_eq!(
            OutputOptions::from_json(&json!({"ecma": 6})).unwrap().ecma,
            2015
        );
        let o = OutputOptions::from_json(&json!({"comments": "/a\\/b/i"})).unwrap();
        assert!(
            matches!(o.comments, Comments::Regex { ref source, ref flags } if source == "a\\/b" && flags == "i")
        );
        assert!(matches!(
            OutputOptions::from_json(&json!({"comments": false}))
                .unwrap()
                .comments,
            Comments::None
        ));
        assert!(matches!(
            OutputOptions::from_json(&json!({"comments": "whatever"}))
                .unwrap()
                .comments,
            Comments::All
        ));
    }

    #[test]
    fn a_source_map_is_an_error() {
        let tree = json!({"_": "Toplevel", "body": []});
        assert!(
            print(tree, json!({"source_map": {}}))
                .unwrap_err()
                .contains("source maps")
        );
    }

    #[test]
    fn a_tree_without_tokens_prints() {
        let tree = json!({"_": "Toplevel", "body": [
            {"_": "SimpleStatement", "body": {"_": "Binary", "operator": "*",
                "left": {"_": "Binary", "operator": "+", "left": sym("a"), "right": sym("b")},
                "right": {"_": "Number", "value": 0.5}}},
            {"_": "SimpleStatement", "body": {"_": "Dot", "expression": {"_": "Number", "value": 1},
                "property": "toString"}}
        ]});
        assert_eq!(
            print(tree.clone(), json!({})).unwrap(),
            "(a+b)*.5;1..toString;"
        );
        assert_eq!(
            print(tree, json!({"beautify": true})).unwrap(),
            "(a + b) * .5;\n\n1..toString;"
        );
    }

    #[test]
    fn a_missing_child_is_an_error_not_a_panic() {
        let tree = json!({"_": "Toplevel", "body": [{"_": "SimpleStatement"}]});
        assert!(print(tree, json!({})).is_err());
    }

    #[test]
    fn mangled_names_come_from_the_definition_hook() {
        fn hook(n: &Node) -> Option<SymbolDefName> {
            let name = n.str(Prop::name)?;
            (&*name == "a").then(|| SymbolDefName {
                name,
                mangled_name: Some(Rc::from("z")),
            })
        }
        set_definition_hook(Some(hook));
        let tree = json!({"_": "Toplevel", "body": [
            {"_": "SimpleStatement", "body": {"_": "Binary", "operator": "+", "left": sym("a"), "right": sym("b")}},
            {"_": "SimpleStatement", "body": {"_": "Object", "properties": [
                {"_": "ObjectKeyVal", "key": "a", "value": sym("a")},
                {"_": "ObjectKeyVal", "key": "b", "value": sym("b")}]}}
        ]});
        let r = print(tree, json!({"ecma": 2015}));
        set_definition_hook(None);
        assert_eq!(r.unwrap(), "z+b;({a:z,b});");
    }

    #[test]
    fn preambles_end_in_a_newline() {
        assert_eq!(preamble_fix("/* x */"), "/* x */\n");
        assert_eq!(preamble_fix("a\r\nb "), "a\nb\n\n");
        assert_eq!(preamble_fix("a  b "), "a  b\n\n");
    }

    #[test]
    fn strings_read_as_numbers() {
        assert_eq!(js_string_to_number(" 12 "), 12.0);
        assert_eq!(js_string_to_number("0x10"), 16.0);
        assert_eq!(js_string_to_number("1e3"), 1000.0);
        assert!(js_string_to_number("1_0").is_nan());
        assert!(js_string_to_number("inf").is_nan());
        assert_eq!(js_string_to_number(""), 0.0);
        assert_eq!(js_string_to_number("Infinity"), f64::INFINITY);
    }

    /// `scripts/check-coverage/gen-output-helpers.mjs`: what V8 gives for `Number(string)`, `x | 0` and
    /// the `comments` regexp of output.js.
    fn helper_table() -> serde_json::Value {
        serde_json::from_str(include_str!(
            "../../scripts/check-coverage/fixtures/output_helpers.json"
        ))
        .unwrap()
    }

    fn recorded_number(v: &serde_json::Value) -> f64 {
        match v.as_str() {
            Some("nan") => f64::NAN,
            Some("inf") => f64::INFINITY,
            Some("-inf") => f64::NEG_INFINITY,
            Some("-0") => -0.0,
            _ => v.as_f64().unwrap(),
        }
    }

    #[test]
    fn number_of_a_string_is_javascripts() {
        let t = helper_table();
        let rows = t["numbers"].as_array().unwrap();
        assert!(rows.len() > 1000);
        for e in rows {
            let s = e["s"].as_str().unwrap();
            let (got, want) = (js_string_to_number(s), recorded_number(&e["n"]));
            assert!(
                (got.is_nan() && want.is_nan()) || got.to_bits() == want.to_bits(),
                "Number({s:?}): {got} instead of {want}"
            );
        }
    }

    #[test]
    fn or_zero_is_javascripts() {
        for e in helper_table()["int32"].as_array().unwrap() {
            let x = f64::from_bits((e["hi"].as_u64().unwrap() << 32) | e["lo"].as_u64().unwrap());
            assert_eq!(to_int32(x) as i64, e["v"].as_i64().unwrap(), "{x} | 0");
        }
    }

    #[test]
    fn comments_regexp_strings_are_those_of_output_js() {
        for e in helper_table()["regex_strings"].as_array().unwrap() {
            let s = e["s"].as_str().unwrap();
            assert_eq!(is_regex_string(s), e["r"].as_bool().unwrap(), "{s:?}");
        }
    }

    #[test]
    fn json_options_convert_like_javascript_values() {
        let n = |v| json_to_number(&v);
        assert_eq!(n(json!([])), 0.0);
        assert_eq!(n(json!([3])), 3.0);
        assert_eq!(n(json!(["2"])), 2.0);
        assert_eq!(n(json!([null])), 0.0);
        assert_eq!(n(json!([[5]])), 5.0);
        assert!(n(json!([1, 2])).is_nan());
        assert!(n(json!({})).is_nan());
        assert!(n(json!("x")).is_nan());
        assert_eq!(n(json!(null)), 0.0);
        assert_eq!(n(json!(true)), 1.0);
        assert_eq!(n(json!(false)), 0.0);
        assert_eq!(n(json!(" 7 ")), 7.0);
        assert_eq!(json_to_js_string(&json!([null, 1, [2, 3]])), ",1,2,3");
        assert_eq!(json_to_js_string(&json!({})), "[object Object]");
        assert_eq!(json_to_js_string(&json!(true)), "true");
        // `defaults()` reads `ecma` with `| 0` and adds 2009 to 6..2014
        let ecma = |v| {
            OutputOptions::from_json(&json!({ "ecma": v }))
                .unwrap()
                .ecma
        };
        assert_eq!(ecma(json!("2015")), 2015);
        assert_eq!(ecma(json!([6])), 2015);
        assert_eq!(ecma(json!(true)), 1);
        assert_eq!(ecma(json!({})), 0);
        assert_eq!(ecma(json!(2014.9)), 2014 + 2009);
    }

    #[test]
    fn options_of_the_wrong_type_are_errors_or_javascripts_reading() {
        let err = |o| OutputOptions::from_json(&o).unwrap_err();
        assert_eq!(err(json!(5)), "options must be an object");
        assert_eq!(err(json!("x")), "options must be an object");
        assert_eq!(
            err(json!({"indent_level": "2"})),
            "`indent_level` must be a number"
        );
        assert_eq!(
            err(json!({"indent_start": []})),
            "`indent_start` must be a number"
        );
        assert!(OutputOptions::from_json(&json!(null)).is_ok());
        assert!(OutputOptions::from_json(&json!(true)).is_ok());
        let o =
            OutputOptions::from_json(&json!({"indent_level": true, "indent_start": null})).unwrap();
        assert_eq!((o.indent_level, o.indent_start), (1.0, 0.0));
        let o = OutputOptions::from_json(&json!({"width": "20", "max_line_len": "30"})).unwrap();
        assert_eq!((o.width, o.max_line_len), (20.0, 30.0));
        let o = OutputOptions::from_json(&json!({"max_line_len": false})).unwrap();
        assert_eq!(o.max_line_len, 0.0);
        for (v, want) in [
            (json!(1), 1),
            (json!(3), 3),
            (json!(1.5), -1),
            (json!("1"), -1),
            (json!(null), -1),
            (json!(true), -1),
            (json!(1e300), -1),
        ] {
            let o = OutputOptions::from_json(&json!({ "quote_style": v })).unwrap();
            assert_eq!(o.quote_style, want);
        }
        let o = OutputOptions::from_json(&json!({"preamble": 1})).unwrap();
        assert!(o.preamble_not_a_string && o.preamble.is_none());
        let o = OutputOptions::from_json(&json!({"preamble": 0})).unwrap();
        assert!(!o.preamble_not_a_string);
        let o = OutputOptions::from_json(&json!({"preamble": "/* a */"})).unwrap();
        assert!(!o.preamble_not_a_string && o.preamble.as_deref() == Some("/* a */"));
        let o = OutputOptions::from_json(&json!({"shorthand": null})).unwrap();
        assert_eq!(o.shorthand, None);
        let o = OutputOptions::from_json(&json!({"comments": {"$regex": ["x", "gi"]}})).unwrap();
        assert!(
            matches!(o.comments, Comments::Regex { ref source, ref flags } if source == "x" && flags == "gi")
        );
    }

    #[test]
    fn comments_have_a_debug_form_and_a_function_filter_is_kept() {
        let f: CommentsFn = Rc::new(|_, _| true);
        for (c, text) in [
            (Comments::None, "None"),
            (Comments::All, "All"),
            (Comments::Some, "Some"),
            (
                Comments::Regex {
                    source: "a".into(),
                    flags: "g".into(),
                },
                "Regex(/a/g)",
            ),
            (Comments::Function(f), "Function(..)"),
        ] {
            assert_eq!(format!("{c:?}"), text);
        }
        assert!(format!("{:?}", OutputOptions::default()).contains("comments: Some"));
    }

    #[test]
    fn a_node_printed_on_its_own_is_parenthesized_by_what_it_is_not_by_its_parent() {
        // `({a, b} = c)`: parentheses that do not depend on a parent (found by printing subtrees)
        let top = crate::parse::parse(
            "({a} = b); [a] = b; x = 1; ({a: [b]} = c)",
            &crate::parse::ParseOptions::default(),
        )
        .unwrap();
        let texts: Vec<String> = top
            .nodes(Prop::body)
            .iter()
            .map(|st| {
                let e = st.node(Prop::body).unwrap();
                print_to_string(&e, &OutputOptions::default()).unwrap()
            })
            .collect();
        assert_eq!(texts, ["({a:a}=b)", "[a]=b", "x=1", "({a:[b]}=c)"]);
    }

    #[test]
    fn a_negative_indentation_that_rounds_to_zero_is_not_an_error() {
        // `" ".repeat(-0.5)` is `""`: `indent(true)` with `indent_level: 1` asks for -0.5 spaces
        let mut out = OutputStream::new(Some(&OutputOptions {
            beautify: true,
            indent_level: 1.0,
            ..OutputOptions::default()
        }))
        .unwrap();
        out.indent(true);
        out.print("x");
        assert_eq!((out.line(), out.col(), out.pos()), (1, 1, 1));
        let text = out.get();
        assert_eq!((out.error(), text.as_str()), (None, "x"));
        // ... and a count that is negative, infinite or longer than V8's longest string is
        let message = |indent_start: f64| {
            let mut out = OutputStream::new(Some(&OutputOptions {
                beautify: true,
                indent_start,
                ..OutputOptions::default()
            }))
            .unwrap();
            out.indent(false);
            out.error().map(str::to_string)
        };
        assert_eq!(message(-2.0).as_deref(), Some("Invalid count value: -2"));
        assert_eq!(
            message(f64::INFINITY).as_deref(),
            Some("Invalid count value: Infinity")
        );
        assert_eq!(message(1e21).as_deref(), Some("Invalid string length"));
        assert_eq!(message(f64::NAN), None);
    }

    #[test]
    fn a_number_whose_value_is_text_is_read_as_a_number_where_javascript_compares_it() {
        // `value < 0` and `value >= 0` convert the text: the expected texts are Terser's own
        let dot = |v: serde_json::Value| {
            let tree = json!({"_": "Toplevel", "body": [{"_": "SimpleStatement", "body":
                {"_": "Assign", "operator": "=", "left": sym("x"),
                 "right": {"_": "Dot", "expression": {"_": "Number", "value": v}, "property": "a"}}}]});
            print(tree, json!({})).unwrap()
        };
        for (v, want) in [
            (json!("-1"), "x=(-1).a;"),
            (json!(" 5 "), "x= 5 ..a;"),
            (json!("5"), "x=5..a;"),
            (json!("0x10"), "x=(0x10).a;"),
            (json!("0.5"), "x=.5.a;"),
            (json!("abc"), "x=abc.a;"),
            (json!("1e3"), "x=1e3.a;"),
            (json!(-1), "x=(-1).a;"),
            (json!(5), "x=5..a;"),
            (json!("-0"), "x=-0..a;"),
            (json!([]), "x=..a;"),
            (json!([1]), "x=1..a;"),
            (json!([1, 2]), "x=1,2.a;"),
            (json!(["a"]), "x=a.a;"),
            (json!([[]]), "x=..a;"),
            (json!([null, 1]), "x=,1.a;"),
            (json!([true, false]), "x=true,false.a;"),
        ] {
            assert_eq!(dot(v.clone()), want, "{v}");
        }
    }

    #[test]
    fn the_text_of_a_number_value_is_printed_as_terser_does() {
        // what `make_num` makes of the text of a Number whose value is a string (recorded from Terser)
        let rows = helper_table()["make_num_strings"]
            .as_array()
            .unwrap()
            .clone();
        assert!(rows.len() > 400);
        for e in rows {
            let s = e["s"].as_str().unwrap();
            let tree = json!({"_": "Toplevel", "body": [{"_": "SimpleStatement", "body": {"_": "Number", "value": s}}]});
            // (Terser prints every one of them: the table has no error)
            let want = e["out"]["ok"].as_str().unwrap();
            assert_eq!(print(tree, json!({})).unwrap(), want, "{s:?}");
        }
    }

    #[test]
    fn a_number_without_a_usable_value_is_a_type_error_as_in_terser() {
        let number = |v: serde_json::Value| {
            let tree = json!({"_": "Toplevel", "body": [{"_": "SimpleStatement", "body":
                {"_": "Assign", "operator": "=", "left": sym("x"),
                 "right": {"_": "Dot", "expression": {"_": "Number", "value": v}, "property": "a"}}}]});
            print(tree, json!({}))
        };
        assert_eq!(number(json!(true)).unwrap(), "x=true.a;");
        assert_eq!(number(json!(false)).unwrap(), "x=false.a;");
        assert_eq!(
            number(json!(null)).unwrap_err(),
            "Cannot read properties of null (reading 'toString')"
        );
        let tree =
            json!({"_": "Toplevel", "body": [{"_": "SimpleStatement", "body": {"_": "Number"}}]});
        assert_eq!(
            print(tree, json!({})).unwrap_err(),
            "Cannot read properties of undefined (reading 'toString')"
        );
    }
}
