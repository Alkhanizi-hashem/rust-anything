//! Port of `lib/parse.js` (Terser 5.51.4): the tokenizer and the parser, function by function.
//!
//! Text is read as UTF-16 code units, as the JavaScript does, so `line`, `col` and `pos` of tokens
//! and errors count units. The names of the JavaScript functions are kept in snake_case, so the
//! two files can be read side by side. `experimental_typescript` is not ported (it defaults to
//! `false`, and every `typescript_*` function of parse.js returns at once when it is off), except
//! where the original's behavior with it off is observable and is mirrored on purpose: see
//! [`ParseOptions`] and the `type`/`interface` statement in [`Parser::statement`].
// The collapsible lints would fold the nested `if`s of parse.js into other shapes; the
// port keeps them as written so the two files read alike.
#![allow(
    clippy::collapsible_if,
    clippy::collapsible_match,
    clippy::needless_late_init,
    clippy::while_let_loop,
    clippy::wrong_self_convention,
    clippy::needless_return
)]
use crate::js;
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::unicode::{
    char_len, char_units, from_char_code_units, get_full_char_cp, get_full_char_length_units,
    is_identifier_char_broad_cp, is_identifier_start_broad_cp,
};
use crate::val::{List, Token, Val};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

type Tok = Rc<Token>;
/// A character as the tokenizer sees it: `None` is `""`.
type Ch = Option<u32>;

/* -----[ Public API ]----- */

/// Terser's `parse()` options (defaults as in `parse()`; `experimental_typescript` is not
/// supported and is always off).
#[derive(Clone)]
pub struct ParseOptions {
    pub bare_returns: bool,
    /// `ecma`: only stored (`null` by default), the parser never reads it.
    pub ecma: Option<u32>,
    pub expression: bool,
    pub filename: Option<String>,
    pub html5_comments: bool,
    pub module: bool,
    pub shebang: bool,
    pub strict: bool,
    pub toplevel: Option<Node>,
}

impl Default for ParseOptions {
    fn default() -> Self {
        ParseOptions {
            bare_returns: false,
            ecma: None,
            expression: false,
            filename: None,
            html5_comments: true,
            module: false,
            shebang: true,
            strict: false,
            toplevel: None,
        }
    }
}

/// `JS_Parse_Error`: `message` is exactly the original's text.
#[derive(Clone, Debug, PartialEq)]
pub struct JsParseError {
    pub message: String,
    pub filename: Option<String>,
    pub line: usize,
    pub col: usize,
    pub pos: usize,
}

impl std::fmt::Display for JsParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", js::encode(&self.message))
    }
}
impl std::error::Error for JsParseError {}

type PR<T> = Result<T, JsParseError>;

/// Parses `text` and returns the `AST_Toplevel` (or, with `options.expression`, the expression).
pub fn parse(text: &str, opts: &ParseOptions) -> Result<Node, JsParseError> {
    let mut p = Parser::new(text, opts)?;
    p.run()
}

/* -----[ Constants ]----- */

fn is_keyword(s: &str) -> bool {
    matches!(
        s,
        "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "export"
            | "extends"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "in"
            | "instanceof"
            | "let"
            | "new"
            | "return"
            | "switch"
            | "throw"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
    )
}
fn is_keyword_atom(s: &str) -> bool {
    matches!(s, "false" | "null" | "true")
}
fn is_reserved_word(s: &str) -> bool {
    matches!(s, "enum" | "import" | "super" | "this") || is_keyword_atom(s) || is_keyword(s)
}
/// `ALL_RESERVED_WORDS` (exported by parse.js, used by other modules).
pub fn is_all_reserved_word(s: &str) -> bool {
    matches!(
        s,
        "implements" | "interface" | "package" | "private" | "protected" | "public" | "static"
    ) || is_reserved_word(s)
}
fn is_keyword_before_expression(s: &str) -> bool {
    matches!(
        s,
        "return" | "new" | "delete" | "throw" | "else" | "case" | "yield" | "await"
    )
}
fn is_operator(s: &str) -> bool {
    matches!(
        s,
        "in" | "instanceof"
            | "typeof"
            | "new"
            | "void"
            | "delete"
            | "++"
            | "--"
            | "+"
            | "-"
            | "!"
            | "~"
            | "&"
            | "|"
            | "^"
            | "*"
            | "**"
            | "/"
            | "%"
            | ">>"
            | "<<"
            | ">>>"
            | "<"
            | ">"
            | "<="
            | ">="
            | "=="
            | "==="
            | "!="
            | "!=="
            | "?"
            | "="
            | "+="
            | "-="
            | "||="
            | "&&="
            | "??="
            | "/="
            | "*="
            | "**="
            | "%="
            | ">>="
            | "<<="
            | ">>>="
            | "|="
            | "^="
            | "&="
            | "&&"
            | "??"
            | "||"
    )
}
fn is_operator_char(c: u32) -> bool {
    matches!(
        char::from_u32(c),
        Some('+' | '-' | '*' | '&' | '%' | '=' | '<' | '>' | '!' | '?' | '|' | '~' | '^')
    )
}
fn is_whitespace_char(c: Ch) -> bool {
    match c {
        Some(c) => matches!(
            c,
            0x20 | 0xa0 | 0x0a | 0x0d | 0x09 | 0x0c | 0x0b | 0x200b | 0x2000
                ..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff
        ),
        None => false,
    }
}
fn is_newline_char(c: Ch) -> bool {
    matches!(c, Some(0x0a | 0x0d | 0x2028 | 0x2029))
}
fn is_punc_char(c: u32) -> bool {
    matches!(
        char::from_u32(c),
        Some('[' | ']' | '{' | '}' | '(' | ')' | ',' | ';' | ':')
    )
}
fn is_punc_before_expression(s: &str) -> bool {
    matches!(s, "[" | "{" | "(" | "," | ";" | ":")
}
fn is_punc_after_expression(s: &str) -> bool {
    matches!(s, ";" | "]" | ")" | "," | ":")
}
fn is_unary_prefix(s: &str) -> bool {
    matches!(
        s,
        "typeof" | "void" | "delete" | "--" | "++" | "!" | "~" | "-" | "+"
    )
}
fn is_unary_postfix(s: &str) -> bool {
    matches!(s, "--" | "++")
}
fn is_assignment(s: &str) -> bool {
    matches!(
        s,
        "=" | "+="
            | "-="
            | "??="
            | "&&="
            | "||="
            | "/="
            | "*="
            | "**="
            | "%="
            | ">>="
            | "<<="
            | ">>>="
            | "|="
            | "^="
            | "&="
    )
}
fn is_logical_assignment(s: &str) -> bool {
    matches!(s, "??=" | "&&=" | "||=")
}
fn precedence(op: &str) -> Option<i32> {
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
fn is_atomic_start_token(t: &str) -> bool {
    matches!(t, "atom" | "num" | "big_int" | "string" | "regexp" | "name")
}

const ANN_PURE: u32 = 1;
const ANN_INLINE: u32 = 2;
const ANN_NOINLINE: u32 = 4;
const ANN_KEY: u32 = 8;
const ANN_MANGLEPROP: u32 = 16;

/* -----[ Small JS helpers ]----- */

fn jstr(units: &[u16]) -> Val {
    Val::Str(Rc::from(js::from_units(units).as_str()))
}
fn rcstr(s: &str) -> Rc<str> {
    Rc::from(s)
}
fn is_digit_cp(c: Ch) -> bool {
    matches!(c, Some(48..=57))
}
fn cp_is(c: Ch, ch: char) -> bool {
    c == Some(ch as u32)
}
fn push_ch(out: &mut Vec<u16>, c: Ch) {
    if let Some(cp) = c {
        out.extend(char_units(cp));
    }
}
fn ch_to_string(c: Ch) -> String {
    c.map(|cp| js::from_units(&char_units(cp)))
        .unwrap_or_default()
}

/// `Number.prototype.toString` (copied from `utils-rs/src/js.rs`; `js.rs` will grow its own).
fn number_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x.fract() == 0.0 && x.abs() < 9007199254740992.0 {
        return (x as i64).to_string();
    }
    let json = serde_json::to_string(&x).unwrap_or_default();
    let (sign, json) = match json.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", json.as_str()),
    };
    let (mantissa, exponent) = match json.find(['e', 'E']) {
        Some(i) => (&json[..i], json[i + 1..].parse::<i64>().unwrap_or(0)),
        None => (json, 0),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all = format!("{int}{frac}");
    let lead = all.len() - all.trim_start_matches('0').len();
    let digits = all[lead..].trim_end_matches('0');
    let k = digits.len() as i64;
    let n = int.len() as i64 - lead as i64 + exponent;
    let mut out = String::with_capacity(digits.len() + 8);
    out.push_str(sign);
    if k <= n && n <= 21 {
        out.push_str(digits);
        out.extend(std::iter::repeat_n('0', (n - k) as usize));
    } else if 0 < n && n <= 21 {
        out.push_str(&digits[..n as usize]);
        out.push('.');
        out.push_str(&digits[n as usize..]);
    } else if -6 < n && n <= 0 {
        out.push_str("0.");
        out.extend(std::iter::repeat_n('0', (-n) as usize));
        out.push_str(digits);
    } else {
        let e = n - 1;
        out.push_str(&digits[..1]);
        if k > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if e < 0 { '-' } else { '+' });
        out.push_str(&e.abs().to_string());
    }
    out
}

/// `String(value)` / `"" + value` for a token value.
fn val_to_js_string(v: &Val) -> String {
    match v {
        Val::Undef => "undefined".into(),
        Val::Null => "null".into(),
        Val::Bool(b) => b.to_string(),
        Val::Num(n) => number_to_string(*n),
        Val::Str(s) => s.to_string(),
        _ => "[object Object]".into(),
    }
}

/// `/^0x[0-9a-f]+$/i`
fn re_hex_number(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() > 2
        && b[0] == b'0'
        && (b[1] == b'x' || b[1] == b'X')
        && b[2..].iter().all(|c| c.is_ascii_hexdigit())
}
/// `/^0[0-7]+$/`
fn re_oct_number(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() > 1 && b[0] == b'0' && b[1..].iter().all(|c| (b'0'..=b'7').contains(c))
}
/// `/^0o[0-7]+$/i`
fn re_es6_oct_number(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() > 2
        && b[0] == b'0'
        && (b[1] == b'o' || b[1] == b'O')
        && b[2..].iter().all(|c| (b'0'..=b'7').contains(c))
}
/// `/^0b[01]+$/i`
fn re_bin_number(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() > 2
        && b[0] == b'0'
        && (b[1] == b'b' || b[1] == b'B')
        && b[2..].iter().all(|c| *c == b'0' || *c == b'1')
}
/// `/^\d*\.?\d*(?:e[+-]?\d*(?:\d\.?|\.?\d)\d*)?$/i`
fn re_dec_number(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
    }
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i == b.len() {
        return true;
    }
    if b[i] != b'e' && b[i] != b'E' {
        return false;
    }
    i += 1;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let rest = &b[i..];
    let dots = rest.iter().filter(|c| **c == b'.').count();
    let digits = rest.iter().filter(|c| c.is_ascii_digit()).count();
    dots <= 1 && digits >= 1 && dots + digits == rest.len()
}
/// `/^(0[xob])?[0-9a-f]+n$/i`
fn re_big_int(s: &str) -> bool {
    let b = s.as_bytes();
    if b.last() != Some(&b'n') && b.last() != Some(&b'N') {
        return false;
    }
    let body = &b[..b.len() - 1];
    // the optional prefix is tried first, then without it (backtracking)
    let hexdigits = |x: &[u8]| !x.is_empty() && x.iter().all(|c| c.is_ascii_hexdigit());
    if body.len() >= 2
        && body[0] == b'0'
        && matches!(body[1], b'x' | b'o' | b'b' | b'X' | b'O' | b'B')
        && hexdigits(&body[2..])
    {
        return true;
    }
    hexdigits(body)
}

/// `parseInt(digits, radix)` for a radix that is a power of two and digits already validated.
fn parse_int_pow2(digits: &str, bits: u32) -> f64 {
    let mut v: Vec<u8> = Vec::new();
    for c in digits.chars() {
        let d = c.to_digit(16).unwrap_or(0);
        for k in (0..bits).rev() {
            let b = ((d >> k) & 1) as u8;
            if !v.is_empty() || b == 1 {
                v.push(b);
            }
        }
    }
    let n = v.len();
    if n == 0 {
        return 0.0;
    }
    if n <= 53 {
        return v.iter().fold(0u64, |a, b| (a << 1) | *b as u64) as f64;
    }
    let mut mant = v[..53].iter().fold(0u64, |a, b| (a << 1) | *b as u64);
    let half = v[53] == 1;
    let sticky = v[54..].contains(&1);
    if half && (sticky || mant & 1 == 1) {
        mant += 1;
    }
    let exp = (n - 53) as i32;
    if exp > 1100 {
        return f64::INFINITY;
    }
    mant as f64 * 2f64.powi(exp)
}

/// `parseFloat(s)`: the longest decimal prefix, NaN when there is none.
fn parse_float(s: &str) -> f64 {
    let t = s.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    let b = t.as_bytes();
    let mut i = 0;
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    if t[i..].starts_with("Infinity") {
        return if neg {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let ms = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let int_digits = i - ms;
    let mut frac_digits = 0;
    let mut frac_start = i;
    if i < b.len() && b[i] == b'.' {
        frac_start = i + 1;
        let mut j = i + 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        frac_digits = j - (i + 1);
        if int_digits > 0 || frac_digits > 0 {
            i = j;
        }
    }
    if int_digits == 0 && frac_digits == 0 {
        return f64::NAN;
    }
    let mant_end = i;
    let mut exp_str = String::new();
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        let mut sign = "";
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            if b[j] == b'-' {
                sign = "-";
            }
            j += 1;
        }
        let ds = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > ds {
            exp_str = format!("e{}{}", sign, &t[ds..j]);
        }
    }
    let int_part = &t[ms..ms + int_digits];
    let frac_part = if frac_digits > 0 {
        &t[frac_start..frac_start + frac_digits]
    } else {
        ""
    };
    let _ = mant_end;
    let clean = format!(
        "{}.{}{}",
        if int_part.is_empty() { "0" } else { int_part },
        if frac_part.is_empty() { "0" } else { frac_part },
        exp_str
    );
    let v = clean.parse::<f64>().unwrap_or(f64::NAN);
    if neg { -v } else { v }
}

/// `Number(string)` for the strings `parse_js_number` can see.
fn js_to_number(s: &str) -> f64 {
    let t = s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if t.is_empty() {
        return 0.0;
    }
    // (the `0x`, `0o` and `0b` forms never get here: `parse_js_number` has taken them)
    let (neg, body) = match t.as_bytes()[0] {
        b'+' => (false, &t[1..]),
        b'-' => (true, &t[1..]),
        _ => (false, t),
    };
    if body == "Infinity" {
        return if neg {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    // StrDecimalLiteral: digits [. digits] [e[+-]digits] or . digits ...
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let int_digits = i;
    let mut frac = 0;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let s0 = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        frac = i - s0;
    }
    if int_digits == 0 && frac == 0 {
        return f64::NAN;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let s0 = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == s0 {
            return f64::NAN;
        }
    }
    if i != b.len() {
        return f64::NAN;
    }
    let v = parse_float(body);
    if neg { -v } else { v }
}

/// `parse_js_number(num, allow_e)`: NaN stands for `undefined`/`NaN` (both are `isNaN`).
fn parse_js_number(num: &str, allow_e: bool) -> f64 {
    if !allow_e && num.contains('e') {
        return f64::NAN;
    }
    if re_hex_number(num) {
        parse_int_pow2(&num[2..], 4)
    } else if re_oct_number(num) {
        parse_int_pow2(&num[1..], 3)
    } else if re_es6_oct_number(num) {
        parse_int_pow2(&num[2..], 3)
    } else if re_bin_number(num) {
        parse_int_pow2(&num[2..], 1)
    } else if re_dec_number(num) {
        parse_float(num)
    } else {
        let val = parse_float(num);
        if val == js_to_number(num) {
            val
        } else {
            f64::NAN
        }
    }
}

/* -----[ Tokenizer ]----- */

enum TErr {
    /// `EX_EOF`
    Eof,
    Err(JsParseError),
}
type TR<T> = Result<T, TErr>;

/// `tokenizer(...)`: the closure state `S` and the functions that close over it.
struct Tokenizer {
    text: Vec<u16>,
    filename: Option<Rc<str>>,
    html5_comments: bool,
    shebang: bool,
    pos: usize,
    tokpos: usize,
    line: usize,
    tokline: usize,
    col: usize,
    tokcol: usize,
    newline_before: bool,
    regex_allowed: bool,
    brace_counter: i64,
    template_braces: Vec<i64>,
    comments_before: List,
    /// `S.directives` (only the counts; every key behaves alike).
    directives: HashMap<String, i64>,
    directive_stack: Vec<Vec<String>>,
    prev_was_dot: bool,
    previous_token: Option<Tok>,
    /// `LATEST_RAW`: raw text of the last number or string read (also of a peeked one).
    latest_raw: Rc<str>,
}

fn new_list() -> List {
    Rc::new(RefCell::new(Vec::new()))
}

/// A position found by `peek_next_token_start_or_newline`.
#[derive(Clone, Copy, PartialEq)]
enum PosChar {
    /// `null`
    Null,
    /// `""`
    Empty,
    Ch(u32),
}

impl Tokenizer {
    fn new(text: &str, filename: Option<&str>, html5_comments: bool, shebang: bool) -> Tokenizer {
        Tokenizer {
            text: js::units(text),
            filename: filename.map(rcstr),
            html5_comments,
            shebang,
            pos: 0,
            tokpos: 0,
            line: 1,
            tokline: 0,
            col: 0,
            tokcol: 0,
            newline_before: false,
            regex_allowed: false,
            brace_counter: 0,
            template_braces: Vec::new(),
            comments_before: new_list(),
            directives: HashMap::new(),
            directive_stack: Vec::new(),
            prev_was_dot: false,
            previous_token: None,
            latest_raw: rcstr(""),
        }
    }

    fn peek(&self) -> Ch {
        get_full_char_cp(&self.text, self.pos)
    }

    /// Used because parsing `?.` involves a lookahead for a digit.
    fn is_option_chain_op(&self) -> bool {
        let must_be_dot = self.text.get(self.pos + 1) == Some(&46);
        if !must_be_dot {
            return false;
        }
        // `cannot_be_digit < 48 || cannot_be_digit > 57`: both comparisons are false for NaN
        // (charCodeAt past the end), so `a?.` at the end of the text is not `?.`.
        match self.text.get(self.pos + 2) {
            Some(&c) => !(48..=57).contains(&c),
            None => false,
        }
    }

    fn next(&mut self, signal_eof: bool, in_string: bool) -> TR<Ch> {
        let mut ch = get_full_char_cp(&self.text, self.pos);
        self.pos += 1;
        if signal_eof && ch.is_none() {
            return Err(TErr::Eof);
        }
        if is_newline_char(ch) {
            self.newline_before = self.newline_before || !in_string;
            self.line += 1;
            self.col = 0;
            if cp_is(ch, '\r') && cp_is(self.peek(), '\n') {
                // treat a \r\n sequence as a single \n
                self.pos += 1;
                ch = Some(10);
            }
        } else {
            if char_len(ch) > 1 {
                self.pos += 1;
                self.col += 1;
            }
            self.col += 1;
        }
        Ok(ch)
    }

    fn forward(&mut self, mut i: usize) {
        while i > 0 {
            i -= 1;
            let _ = self.next(false, false);
        }
    }

    fn looking_at(&self, s: &str) -> bool {
        let u: Vec<u16> = s.encode_utf16().collect();
        self.text.get(self.pos..self.pos + u.len()) == Some(&u[..])
    }

    fn find_eol(&self) -> Option<usize> {
        (self.pos..self.text.len()).find(|&i| is_newline_char(Some(self.text[i] as u32)))
    }

    /// `S.text.indexOf(what, S.pos)` with `signal_eof`: `EX_EOF` when absent (both callers ask for it).
    fn find(&self, what: &str) -> TR<usize> {
        let w: Vec<u16> = what.encode_utf16().collect();
        let n = self.text.len();
        let mut i = self.pos;
        while i + w.len() <= n {
            if self.text[i..i + w.len()] == w[..] {
                return Ok(i);
            }
            i += 1;
        }
        Err(TErr::Eof)
    }

    fn start_token(&mut self) {
        self.tokline = self.line;
        self.tokcol = self.col;
        self.tokpos = self.pos;
    }

    fn token(&mut self, ty: &str, value: Val, is_comment: bool) -> Tok {
        let vs = value.as_str().unwrap_or("");
        self.regex_allowed = (ty == "operator" && !is_unary_postfix(vs))
            || (ty == "keyword" && is_keyword_before_expression(vs))
            || (ty == "punc" && is_punc_before_expression(vs))
            || ty == "arrow";
        if ty == "punc" && (vs == "." || vs == "?.") {
            self.prev_was_dot = true;
        } else if !is_comment {
            self.prev_was_dot = false;
        }
        let (cb, ca) = if !is_comment {
            let cb = self.comments_before.clone();
            let ca = new_list();
            self.comments_before = ca.clone();
            (cb, ca)
        } else {
            (new_list(), new_list())
        };
        let nlb = self.newline_before;
        self.newline_before = false;
        let mut t = Token::new(ty, value, self.tokline, self.tokcol, self.tokpos, nlb);
        t.file = self.filename.clone();
        t.end_at.set((self.line, self.col));
        *t.comments_before.borrow_mut() = Some(cb);
        *t.comments_after.borrow_mut() = Some(ca);
        let t = Rc::new(t);
        if !is_comment {
            self.previous_token = Some(t.clone());
        }
        t
    }

    fn skip_whitespace(&mut self) {
        while is_whitespace_char(self.peek()) {
            let _ = self.next(false, false);
        }
    }

    fn peek_next_token_start_or_newline(&self) -> (PosChar, i64) {
        let text = &self.text;
        let mut pos = self.pos;
        let mut in_multiline_comment = false;
        // `charAt` inside the text: always a character
        let to_pc = |c: Ch| c.map_or(PosChar::Empty, PosChar::Ch);
        while pos < text.len() {
            let ch = get_full_char_cp(text, pos);
            if is_newline_char(ch) {
                return (to_pc(ch), pos as i64);
            } else if in_multiline_comment {
                if cp_is(ch, '*') && cp_is(get_full_char_cp(text, pos + 1), '/') {
                    pos += 2;
                    in_multiline_comment = false;
                } else {
                    pos += 1;
                }
            } else if !is_whitespace_char(ch) {
                if cp_is(ch, '/') {
                    let next_ch = get_full_char_cp(text, pos + 1);
                    if cp_is(next_ch, '/') {
                        return match self.find_eol() {
                            Some(p) => (to_pc(get_full_char_cp(text, p)), p as i64),
                            // find_eol() is -1: charAt(-1) is ""
                            None => (PosChar::Empty, -1),
                        };
                    } else if cp_is(next_ch, '*') {
                        in_multiline_comment = true;
                        pos += 2;
                        continue;
                    }
                }
                return (to_pc(ch), pos as i64);
            } else {
                pos += 1;
            }
        }
        (PosChar::Null, pos as i64)
    }

    fn ch_starts_binding_identifier(&self, ch: PosChar, pos: i64) -> bool {
        match ch {
            PosChar::Ch(c) if c == '\\' as u32 => true,
            // `null` is tested as the string "null" by the regexp, which starts like an identifier
            PosChar::Null => self.relational_keyword_check(pos),
            PosChar::Empty => false,
            PosChar::Ch(c) => {
                if is_identifier_start_broad_cp(c) {
                    self.relational_keyword_check(pos)
                } else {
                    false
                }
            }
        }
    }

    fn relational_keyword_check(&self, pos: i64) -> bool {
        // RE_KEYWORD_RELATIONAL_OPERATORS = /in(?:stanceof)?/y with lastIndex = pos
        let p = pos.max(0) as usize;
        let at = |s: &str| -> bool {
            let u: Vec<u16> = s.encode_utf16().collect();
            self.text.get(p..p + u.len()) == Some(&u[..])
        };
        let end = if at("instanceof") {
            Some(p + 10)
        } else if at("in") {
            Some(p + 2)
        } else {
            None
        };
        if let Some(e) = end {
            let after = get_full_char_cp(&self.text, e);
            let is_cont = after.is_some_and(is_identifier_char_broad_cp);
            if !is_cont && !cp_is(after, '\\') {
                // "in" or "instanceof" are keywords, not binding identifiers
                return false;
            }
        }
        true
    }

    fn parse_error<T>(&self, msg: &str) -> TR<T> {
        Err(TErr::Err(self.error(msg)))
    }

    fn error(&self, msg: &str) -> JsParseError {
        JsParseError {
            message: msg.to_string(),
            filename: self.filename.as_ref().map(|f| f.to_string()),
            line: self.tokline,
            col: self.tokcol,
            pos: self.tokpos,
        }
    }

    /// `with_eof_error(eof_error, cont)`
    fn with_eof<T>(&self, r: TR<T>, eof_error: &str) -> TR<T> {
        match r {
            Err(TErr::Eof) => self.parse_error(eof_error),
            other => other,
        }
    }

    fn has_directive(&self, d: &str) -> bool {
        self.directives.get(d).copied().unwrap_or(0) > 0
    }

    fn read_num(&mut self, prefix: Option<&str>) -> TR<Tok> {
        let mut has_e = false;
        let mut after_e = false;
        let mut has_x = false;
        let mut has_dot = prefix == Some(".");
        let mut is_big_int = false;
        let mut numeric_separator = false;
        let mut num = String::new();
        loop {
            let ch = self.peek();
            let Some(cp) = ch else { break };
            // pred(ch, i): the first unit of the character
            let code = if cp >= 0x10000 {
                0xD800 + ((cp - 0x10000) >> 10)
            } else {
                cp
            };
            let cont = if is_big_int {
                false
            } else {
                match code {
                    95 => {
                        numeric_separator = true;
                        true
                    }
                    98 | 66 => {
                        has_x = true;
                        true
                    }
                    111 | 79 | 120 | 88 => {
                        if has_x {
                            false
                        } else {
                            has_x = true;
                            true
                        }
                    }
                    101 | 69 => {
                        if has_x {
                            true
                        } else if has_e {
                            false
                        } else {
                            has_e = true;
                            after_e = true;
                            true
                        }
                    }
                    // `i == 0 && !prefix`: a number starts with a digit, or with a `.` and its prefix
                    45 => after_e,
                    43 => after_e,
                    _ => {
                        // `case (after_e = false, 46)` runs for every code that got this far
                        after_e = false;
                        if code == 46 {
                            if !has_dot && !has_x && !has_e {
                                has_dot = true;
                                true
                            } else {
                                false
                            }
                        } else if code == 110 {
                            is_big_int = true;
                            true
                        } else {
                            (48..=57).contains(&code)
                                || (97..=102).contains(&code)
                                || (65..=70).contains(&code)
                        }
                    }
                }
            };
            if !cont {
                break;
            }
            let c = self.next(false, false)?;
            // every accepted character is ASCII
            num.extend(c.and_then(char::from_u32));
        }
        if let Some(p) = prefix {
            num = format!("{p}{num}");
        }

        self.latest_raw = rcstr(&num);

        if re_oct_number(&num) && self.has_directive("use strict") {
            return self.parse_error("Legacy octal literals are not allowed in strict mode");
        }
        if numeric_separator {
            if num.ends_with('_') {
                return self.parse_error(
                    "Numeric separators are not allowed at the end of numeric literals",
                );
            } else if num.contains("__") {
                return self.parse_error("Only one underscore is allowed as numeric separator");
            }
            num = num.replace('_', "");
        }
        if is_big_int {
            let without_n = &num[..num.len() - 1];
            let allow_e = re_hex_number(without_n);
            let valid = parse_js_number(without_n, allow_e);
            if !has_dot && re_big_int(&num) && !valid.is_nan() {
                return Ok(self.token("big_int", Val::str(without_n), false));
            }
            return self.parse_error("Invalid or unexpected token");
        }
        let valid = parse_js_number(&num, true);
        if !valid.is_nan() {
            Ok(self.token("num", Val::Num(valid), false))
        } else {
            self.parse_error(&format!("Invalid syntax: {num}"))
        }
    }

    fn is_octal(ch: Ch) -> bool {
        matches!(ch, Some(48..=55))
    }

    fn read_escaped_char(
        &mut self,
        in_string: bool,
        strict_hex: bool,
        template_string: bool,
    ) -> TR<Vec<u16>> {
        let ch = self.next(true, in_string)?;
        let first = ch.map(|cp| {
            if cp >= 0x10000 {
                0xD800 + ((cp - 0x10000) >> 10)
            } else {
                cp
            }
        });
        match first {
            Some(110) => return Ok(vec![10]),
            Some(114) => return Ok(vec![13]),
            Some(116) => return Ok(vec![9]),
            Some(98) => return Ok(vec![8]),
            Some(118) => return Ok(vec![11]),
            Some(102) => return Ok(vec![12]),
            Some(120) => {
                let n = self.hex_bytes(2, strict_hex)?;
                return Ok(vec![n as u16]);
            }
            Some(117) => {
                if cp_is(self.peek(), '{') {
                    self.next(true, false)?;
                    if cp_is(self.peek(), '}') {
                        return self.parse_error("Expecting hex-character between {}");
                    }
                    while cp_is(self.peek(), '0') {
                        self.next(true, false)?;
                    }
                    let close = self.find("}")?;
                    let length = close as i64 - self.pos as i64;
                    // Avoid 32 bit integer overflow (1 << 32 === 1)
                    // We know first character isn't 0 and thus out of range anyway
                    let result;
                    if length > 6 {
                        return self.parse_error("Unicode reference out of bounds");
                    }
                    result = self.hex_bytes(length.max(0) as usize, strict_hex)?;
                    if result > 0x10FFFF {
                        return self.parse_error("Unicode reference out of bounds");
                    }
                    self.next(true, false)?;
                    return Ok(from_char_code_units(result));
                }
                let n = self.hex_bytes(4, strict_hex)?;
                return Ok(vec![n as u16]);
            }
            Some(10) => return Ok(Vec::new()), // newline
            // `\` + `\r\n`: `next()` has turned the pair into `\n` (a lone `\r` falls through, as in parse.js)
            _ => {}
        }
        if Self::is_octal(ch) {
            if template_string && strict_hex {
                let represents_null_character = cp_is(ch, '0') && !Self::is_octal(self.peek());
                if !represents_null_character {
                    return self
                        .parse_error("Octal escape sequences are not allowed in template strings");
                }
            }
            return self.read_octal_escape_sequence(ch, strict_hex);
        }
        Ok(ch.map(char_units).unwrap_or_default())
    }

    fn read_octal_escape_sequence(&mut self, ch: Ch, strict_octal: bool) -> TR<Vec<u16>> {
        // Read
        let mut digits: Vec<u8> = vec![ch.map_or(b'0', |c| c as u8)];
        let p = self.peek();
        if Self::is_octal(p) {
            let c = self.next(true, false)?;
            digits.push(c.map_or(b'0', |c| c as u8));
            if digits[0] <= b'3' && Self::is_octal(self.peek()) {
                let c = self.next(true, false)?;
                digits.push(c.map_or(b'0', |c| c as u8));
            }
        }

        // Parse
        if digits == b"0" {
            return Ok(vec![0]);
        }
        if self.has_directive("use strict") && strict_octal {
            return self
                .parse_error("Legacy octal escape sequences are not allowed in strict mode");
        }
        let v = digits.iter().fold(0u32, |a, d| a * 8 + (*d - b'0') as u32);
        Ok(vec![v as u16])
    }

    /// `hex_bytes`: the number read (the JavaScript's `""` is 0).
    fn hex_bytes(&mut self, mut n: usize, strict_hex: bool) -> TR<u32> {
        let mut num: u64 = 0;
        let mut any = false;
        while n > 0 {
            let p = self.peek();
            let is_hex = |c: Ch| {
                c.and_then(char::from_u32)
                    .is_some_and(|c| c.is_ascii_hexdigit())
            };
            if !strict_hex && !is_hex(p) {
                return Ok(num as u32);
            }
            let digit = self.next(true, false)?;
            if !is_hex(digit) {
                return self.parse_error("Invalid hex-character pattern in string");
            }
            let d = digit
                .and_then(char::from_u32)
                .and_then(|c| c.to_digit(16))
                .unwrap_or(0);
            num = num * 16 + d as u64;
            any = true;
            n -= 1;
        }
        let _ = any;
        Ok(num as u32)
    }

    fn read_string(&mut self) -> TR<Tok> {
        let r = self.read_string_inner();
        self.with_eof(r, "Unterminated string constant")
    }

    fn read_string_inner(&mut self) -> TR<Tok> {
        let start_pos = self.pos;
        let quote = self.next(false, false)?;
        let mut ret: Vec<u16> = Vec::new();
        loop {
            let mut ch = self.next(true, true)?;
            let mut esc: Option<Vec<u16>> = None;
            if cp_is(ch, '\\') {
                esc = Some(self.read_escaped_char(true, true, false)?);
            } else if cp_is(ch, '\r') || cp_is(ch, '\n') {
                return self.parse_error("Unterminated string constant");
            } else if ch == quote {
                break;
            }
            match esc {
                Some(e) => ret.extend(e),
                None => push_ch(&mut ret, ch.take()),
            }
        }
        let tok = self.token("string", jstr(&ret), false);
        self.latest_raw = rcstr(&js::from_units(
            &self.text[start_pos..self.pos.min(self.text.len())],
        ));
        *tok.quote.borrow_mut() = rcstr(&ch_to_string(quote));
        Ok(tok)
    }

    fn read_template_characters(&mut self, begin: bool) -> TR<Tok> {
        let r = self.read_template_characters_inner(begin);
        self.with_eof(r, "Unterminated template")
    }

    fn read_template_characters_inner(&mut self, begin: bool) -> TR<Tok> {
        if begin {
            self.template_braces.push(self.brace_counter);
        }
        let mut content: Vec<u16> = Vec::new();
        let mut raw: Vec<u16> = Vec::new();
        self.next(true, true)?;
        loop {
            let mut ch = self.next(true, true)?;
            if cp_is(ch, '`') {
                break;
            }
            if cp_is(ch, '\r') {
                // a lone `\r` (`next()` has turned `\r\n` into `\n`)
                ch = Some(10);
            } else if cp_is(ch, '$') && cp_is(self.peek(), '{') {
                self.next(true, true)?;
                self.brace_counter += 1;
                let tok = self.token(
                    if begin {
                        "template_head"
                    } else {
                        "template_cont"
                    },
                    jstr(&content),
                    false,
                );
                *tok.raw.borrow_mut() = Some(rcstr(&js::from_units(&raw)));
                tok.template_end.set(false);
                return Ok(tok);
            }

            push_ch(&mut raw, ch);
            let mut piece: Vec<u16> = Vec::new();
            if cp_is(ch, '\\') {
                let tmp = self.pos;
                let prev_is_tag = match &self.previous_token {
                    Some(t) => {
                        &*t.ty == "name"
                            || (&*t.ty == "punc"
                                && matches!(t.value.as_str(), Some(")") | Some("]")))
                    }
                    None => false,
                };
                piece = self.read_escaped_char(true, !prev_is_tag, true)?;
                let end = self.pos.min(self.text.len());
                let start = tmp.min(end);
                raw.extend_from_slice(&self.text[start..end]);
            } else {
                push_ch(&mut piece, ch);
            }
            content.extend(piece);
        }
        self.template_braces.pop();
        let tok = self.token(
            if begin {
                "template_head"
            } else {
                "template_cont"
            },
            jstr(&content),
            false,
        );
        *tok.raw.borrow_mut() = Some(rcstr(&js::from_units(&raw)));
        tok.template_end.set(true);
        Ok(tok)
    }

    fn skip_line_comment(&mut self, ty: &str) {
        let regex_allowed = self.regex_allowed;
        let ret: Vec<u16>;
        match self.find_eol() {
            None => {
                ret = self.text[self.pos.min(self.text.len())..].to_vec();
                self.pos = self.text.len();
            }
            Some(i) => {
                ret = self.text[self.pos..i].to_vec();
                self.pos = i;
            }
        }
        self.col = self.tokcol + (self.pos - self.tokpos);
        let t = self.token(ty, jstr(&ret), true);
        self.comments_before.borrow_mut().push(Val::Token(t));
        self.regex_allowed = regex_allowed;
    }

    fn skip_multiline_comment(&mut self) -> TR<()> {
        let r = self.skip_multiline_comment_inner();
        self.with_eof(r, "Unterminated multiline comment")
    }

    fn skip_multiline_comment_inner(&mut self) -> TR<()> {
        let regex_allowed = self.regex_allowed;
        let i = self.find("*/")?;
        let raw = &self.text[self.pos..i];
        let mut text: Vec<u16> = Vec::with_capacity(raw.len());
        let mut k = 0;
        while k < raw.len() {
            let c = raw[k];
            if c == 13 {
                text.push(10);
                if raw.get(k + 1) == Some(&10) {
                    k += 1;
                }
            } else if c == 0x2028 || c == 0x2029 {
                text.push(10);
            } else {
                text.push(c);
            }
            k += 1;
        }
        // update stream position
        // text length doesn't count \r\n as 2 char while S.pos - i does
        self.forward(get_full_char_length_units(&text) + 2);
        let t = self.token("comment2", jstr(&text), true);
        self.comments_before.borrow_mut().push(Val::Token(t));
        self.newline_before = self.newline_before || text.contains(&10);
        self.regex_allowed = regex_allowed;
        Ok(())
    }

    fn read_name(&mut self) -> TR<Vec<u16>> {
        let start = self.pos;
        let mut end = start;
        // while ((ch = S.text.charAt(++end)) && (ch >= "a" && ch <= "z" || ch >= "A" && ch <= "Z"));
        let mut ch: Option<u16>;
        loop {
            ch = self.text.get(end).copied();
            match ch {
                Some(c) if (97..=122).contains(&c) || (65..=90).contains(&c) => end += 1,
                _ => break,
            }
        }
        // 0x7F is very rare in actual code, so we compare it to "~" (0x7E)
        if end > start + 1 {
            if let Some(c) = ch {
                if c != 92 && !is_identifier_char_broad_cp(c as u32) && c <= 0x7e {
                    self.pos += end - start;
                    self.col += end - start;
                    return Ok(self.text[start..self.pos].to_vec());
                }
            }
        }
        self.read_name_hard()
    }

    fn read_name_hard(&mut self) -> TR<Vec<u16>> {
        let r = self.read_name_hard_inner();
        self.with_eof(r, "Unterminated identifier name")
    }

    fn read_escaped_identifier_char(&mut self, escaped: &mut bool) -> TR<Vec<u16>> {
        *escaped = true;
        self.next(false, false)?;
        if !cp_is(self.peek(), 'u') {
            return self.parse_error("Expecting UnicodeEscapeSequence -- uXXXX or u{XXXX}");
        }
        self.read_escaped_char(false, true, false)
    }

    fn read_name_hard_inner(&mut self) -> TR<Vec<u16>> {
        let mut name: Vec<u16> = Vec::new();
        let mut escaped = false;

        // Read first character (ID_Start)
        let ch = self.peek();
        if cp_is(ch, '\\') {
            let c = self.read_escaped_identifier_char(&mut escaped)?;
            if !unit_str_is(&c, is_identifier_start_broad_cp) {
                return self.parse_error("First identifier char is an invalid identifier char");
            }
            name.extend(c);
        } else if ch.is_some_and(is_identifier_start_broad_cp) {
            self.next(false, false)?;
            push_ch(&mut name, ch);
        } else {
            return Ok(Vec::new());
        }

        // Read ID_Continue
        loop {
            let ch = self.peek();
            if cp_is(ch, '\\') {
                let c = self.read_escaped_identifier_char(&mut escaped)?;
                if !unit_str_is(&c, is_identifier_char_broad_cp) {
                    return self.parse_error("Invalid escaped identifier char");
                }
                name.extend(c);
            } else {
                if !ch.is_some_and(is_identifier_char_broad_cp) {
                    break;
                }
                self.next(false, false)?;
                push_ch(&mut name, ch);
            }
        }
        if escaped && is_reserved_word(&js::from_units(&name)) {
            return self.parse_error("Escaped characters are not allowed in keywords");
        }
        Ok(name)
    }

    fn read_regexp(&mut self, source: Vec<u16>) -> TR<Tok> {
        let r = self.read_regexp_inner(source);
        self.with_eof(r, "Unterminated regular expression")
    }

    fn read_regexp_inner(&mut self, mut source: Vec<u16>) -> TR<Tok> {
        let mut prev_backslash = false;
        let mut in_class = false;
        loop {
            let ch = self.next(true, false)?;
            if is_newline_char(ch) {
                return self.parse_error("Unexpected line terminator");
            } else if prev_backslash {
                if ch.is_some_and(|c| c <= 0x7f) {
                    source.push(b'\\' as u16);
                    push_ch(&mut source, ch);
                } else {
                    // Remove the useless slash before the escape, but only for characters that won't be added to regexp syntax
                    push_ch(&mut source, ch);
                }
                prev_backslash = false;
            } else if cp_is(ch, '[') {
                in_class = true;
                push_ch(&mut source, ch);
            } else if cp_is(ch, ']') && in_class {
                in_class = false;
                push_ch(&mut source, ch);
            } else if cp_is(ch, '/') && !in_class {
                break;
            } else if cp_is(ch, '\\') {
                prev_backslash = true;
            } else {
                push_ch(&mut source, ch);
            }
        }
        let flags = self.read_name()?;
        let mut v = vec![b'/' as u16];
        v.extend(source);
        v.push(b'/' as u16);
        v.extend(flags);
        Ok(self.token("regexp", jstr(&v), false))
    }

    fn read_operator(&mut self, prefix: Option<&str>) -> TR<Tok> {
        let mut op: String = match prefix {
            Some(p) => p.to_string(),
            None => ch_to_string(self.next(false, false)?),
        };
        loop {
            let Some(p) = self.peek() else { break };
            let bigger = match char::from_u32(p) {
                Some(c) if c.is_ascii() => format!("{op}{c}"),
                _ => break,
            };
            if is_operator(&bigger) {
                self.next(false, false)?;
                op = bigger;
            } else {
                break;
            }
        }
        Ok(self.token("operator", Val::str(&op), false))
    }

    /// `None` is the JavaScript's `next_token` marker (a comment was skipped: keep reading).
    fn handle_slash(&mut self) -> TR<Option<Tok>> {
        self.next(false, false)?;
        match self.peek() {
            Some(47) => {
                self.next(false, false)?;
                self.skip_line_comment("comment1");
                return Ok(None);
            }
            Some(42) => {
                self.next(false, false)?;
                self.skip_multiline_comment()?;
                return Ok(None);
            }
            _ => {}
        }
        if self.regex_allowed {
            self.read_regexp(Vec::new()).map(Some)
        } else {
            self.read_operator(Some("/")).map(Some)
        }
    }

    fn handle_eq_sign(&mut self) -> TR<Tok> {
        self.next(false, false)?;
        if cp_is(self.peek(), '>') {
            self.next(false, false)?;
            Ok(self.token("arrow", Val::str("=>"), false))
        } else {
            self.read_operator(Some("="))
        }
    }

    fn handle_dot(&mut self) -> TR<Tok> {
        self.next(false, false)?;
        if is_digit_cp(self.peek()) {
            return self.read_num(Some("."));
        }
        if cp_is(self.peek(), '.') {
            self.next(false, false)?; // Consume second dot
            self.next(false, false)?; // Consume third dot
            return Ok(self.token("expand", Val::str("..."), false));
        }
        Ok(self.token("punc", Val::str("."), false))
    }

    fn read_word(&mut self) -> TR<Tok> {
        let word = self.read_name()?;
        let w = js::from_units(&word);
        if self.prev_was_dot {
            return Ok(self.token("name", Val::str(&w), false));
        }
        Ok(if is_keyword_atom(&w) {
            self.token("atom", Val::str(&w), false)
        } else if !is_keyword(&w) {
            self.token("name", Val::str(&w), false)
        } else if is_operator(&w) {
            self.token("operator", Val::str(&w), false)
        } else {
            self.token("keyword", Val::str(&w), false)
        })
    }

    fn read_private_word(&mut self) -> TR<Tok> {
        self.next(false, false)?;
        let n = self.read_name()?;
        Ok(self.token("privatename", jstr(&n), false))
    }

    /// `next_token(force_regexp)`
    fn next_token(&mut self, force_regexp: Option<Vec<u16>>) -> PR<Tok> {
        match self.next_token_inner(force_regexp) {
            Ok(t) => Ok(t),
            Err(TErr::Err(e)) => Err(e),
            // EX_EOF outside with_eof_error: cannot happen (every `next(true)` is wrapped)
            Err(TErr::Eof) => Err(self.error("Unexpected end of input")),
        }
    }

    fn next_token_inner(&mut self, force_regexp: Option<Vec<u16>>) -> TR<Tok> {
        if let Some(src) = force_regexp {
            return self.read_regexp(src);
        }
        if self.shebang && self.pos == 0 && self.looking_at("#!") {
            self.start_token();
            self.forward(2);
            self.skip_line_comment("comment5");
        }
        loop {
            self.skip_whitespace();
            self.start_token();
            if self.html5_comments {
                if self.looking_at("<!--") {
                    self.forward(4);
                    self.skip_line_comment("comment3");
                    continue;
                }
                if self.looking_at("-->") && self.newline_before {
                    self.forward(3);
                    self.skip_line_comment("comment4");
                    continue;
                }
            }
            let ch = self.peek();
            let Some(cp) = ch else {
                return Ok(self.token("eof", Val::Undef, false));
            };
            let code = if cp >= 0x10000 {
                0xD800 + ((cp - 0x10000) >> 10)
            } else {
                cp
            };
            match code {
                34 | 39 => return self.read_string(),
                46 => return self.handle_dot(),
                47 => {
                    if let Some(tok) = self.handle_slash()? {
                        return Ok(tok);
                    }
                    continue;
                }
                61 => return self.handle_eq_sign(),
                63 => {
                    if self.is_option_chain_op() {
                        self.next(false, false)?; // ?
                        self.next(false, false)?; // .
                        return Ok(self.token("punc", Val::str("?."), false));
                    }
                    // Handled below
                }
                96 => return self.read_template_characters(true),
                123 => self.brace_counter += 1,
                125 => {
                    self.brace_counter -= 1;
                    if self.template_braces.last() == Some(&self.brace_counter) {
                        return self.read_template_characters(false);
                    }
                }
                _ => {}
            }
            if (48..=57).contains(&code) {
                return self.read_num(None);
            }
            if is_punc_char(cp) {
                let c = self.next(false, false)?;
                return Ok(self.token("punc", Val::Str(rcstr(&ch_to_string(c))), false));
            }
            if is_operator_char(cp) {
                return self.read_operator(None);
            }
            if code == 92 || is_identifier_start_broad_cp(cp) {
                return self.read_word();
            }
            if code == 35 {
                return self.read_private_word();
            }
            break;
        }
        let ch = self.peek();
        let _ = ch;
        self.parse_error(&format!(
            "Unexpected character '{}'",
            ch_to_string(self.peek())
        ))
    }

    /// `add_directive`: a directive is only read inside a program, a function body or a class body, each
    /// of which has pushed its stack (parse.js throws a TypeError for the one place without: none).
    fn add_directive(&mut self, directive: &str) {
        self.directive_stack
            .last_mut()
            .into_iter()
            .for_each(|top| top.push(directive.to_string()));
        *self.directives.entry(directive.to_string()).or_insert(0) += 1;
    }

    fn push_directives_stack(&mut self) {
        self.directive_stack.push(Vec::new());
    }

    fn pop_directives_stack(&mut self) {
        // pushed and popped in pairs (a function body, the program)
        for d in self.directive_stack.pop().unwrap_or_default() {
            *self.directives.entry(d).or_insert(0) -= 1;
        }
    }
}

/// `UNICODE_BROAD.<set>.test(str)` for a string known to be one character.
fn unit_str_is(units: &[u16], pred: fn(u32) -> bool) -> bool {
    get_full_char_cp(units, 0).is_some_and(pred)
}

/* -----[ Node construction helpers ]----- */

/// `new AST_<kind>({ ...props })`: properties the class does not declare are ignored, as the
/// constructor ignores them; `Call`/`New` start with `_annotations = 0` and `Label` with
/// `references = []`, `thedef = this` (their `initialize()`).
fn mk(kind: Kind, props: &[(Prop, Val)]) -> Node {
    let n = Node::new(kind, &[]);
    for (p, v) in props {
        if n.has(*p) {
            n.set(*p, v.clone());
        }
    }
    if (kind == Kind::Call || kind == Kind::New) && n.get(Prop::u_annotations).is_nullish() {
        n.set(Prop::u_annotations, Val::Num(0.0));
    }
    if kind == Kind::Label {
        n.set(Prop::references, Val::list(Vec::new()));
        n.set(Prop::thedef, Val::Node(n.clone()));
    }
    n
}

/// `new AST_<kind>(other_node)`: the constructor reads the same-named properties of the node.
fn mk_from(kind: Kind, src: &Node) -> Node {
    let props: Vec<(Prop, Val)> = kind.props().iter().map(|p| (*p, src.get(*p))).collect();
    mk(kind, &props)
}

fn tv(t: &Tok) -> Val {
    Val::Token(t.clone())
}
fn nv(n: &Node) -> Val {
    Val::Node(n.clone())
}
/// `null` for none.
fn onv(n: &Option<Node>) -> Val {
    match n {
        Some(n) => Val::Node(n.clone()),
        None => Val::Null,
    }
}
fn bv(b: Option<bool>) -> Val {
    match b {
        Some(b) => Val::Bool(b),
        None => Val::Undef,
    }
}
fn vecv(v: &[Node]) -> Val {
    Val::nodes(v.iter().cloned())
}
fn tok_of(v: &Val) -> Option<Tok> {
    match v {
        Val::Token(t) => Some(t.clone()),
        _ => None,
    }
}
fn start_tok(n: &Node) -> Option<Tok> {
    tok_of(&n.get(Prop::start))
}
fn end_tok(n: &Node) -> Option<Tok> {
    tok_of(&n.get(Prop::end))
}
fn name_of(n: &Node) -> Option<Rc<str>> {
    n.str(Prop::name)
}

/// `/[@#]__<name>/` anywhere in `s`.
fn has_marker(s: &str, name: &str) -> bool {
    let pat = format!("__{name}");
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if (b[i] == b'@' || b[i] == b'#') && s[i + 1..].starts_with(&pat) {
            return true;
        }
        i += 1;
    }
    false
}

/// `set_annotation(node, annotation)`: `node._annotations |= annotation`. `Call`/`New` declare the
/// property; on every other class it is a property added on the fly (read it with `x("_annotations")`).
pub fn set_annotation(node: &Node, annotation: u32) {
    if node.has(Prop::u_annotations) {
        let cur = node.get(Prop::u_annotations).as_num().unwrap_or(0.0) as u32;
        node.set(Prop::u_annotations, Val::Num((cur | annotation) as f64));
    } else {
        let cur = node.x("_annotations").as_num().unwrap_or(0.0) as u32;
        node.set_x("_annotations", Val::Num((cur | annotation) as f64));
    }
}

pub const PURE: u32 = ANN_PURE;
pub const INLINE: u32 = ANN_INLINE;
pub const NOINLINE: u32 = ANN_NOINLINE;
pub const KEY: u32 = ANN_KEY;
pub const MANGLEPROP: u32 = ANN_MANGLEPROP;

fn is_token(t: &Tok, ty: &str, val: Option<&str>) -> bool {
    &*t.ty == ty
        && match val {
            None => true,
            Some(v) => matches!(&t.value, Val::Str(s) if &**s == v),
        }
}

/// The result of `as_property_name`: a string, a computed-key expression or `null`.
#[derive(Clone)]
enum PName {
    Null,
    Str(Rc<str>),
    Node(Node),
}
impl PName {
    fn val(&self) -> Val {
        match self {
            PName::Null => Val::Null,
            PName::Str(s) => Val::Str(s.clone()),
            PName::Node(n) => Val::Node(n.clone()),
        }
    }
    fn is(&self, s: &str) -> bool {
        matches!(self, PName::Str(x) if &**x == s)
    }
}

/// `UsedParametersTracker`
struct UsedParams {
    is_parameter: bool,
    duplicates_ok: bool,
    parameters: HashSet<Rc<str>>,
    duplicate: Option<Tok>,
    default_assignment: Option<Tok>,
    spread: Option<Tok>,
    strict_mode: bool,
}
type UP = Rc<RefCell<UsedParams>>;

fn new_up(is_parameter: bool, strict: bool, duplicates_ok: bool) -> UP {
    Rc::new(RefCell::new(UsedParams {
        is_parameter,
        duplicates_ok,
        parameters: HashSet::new(),
        duplicate: None,
        default_assignment: None,
        spread: None,
        strict_mode: strict,
    }))
}

/// The depth at which the parser gives up with a `RangeError` (the JavaScript runs out of stack at
/// a similar nesting; a Rust thread would crash instead). Run deep inputs on a thread with a big stack.
pub const MAX_DEPTH: usize = 2500;

/* -----[ Parser ]----- */

struct Parser {
    opts: ParseOptions,
    input: Tokenizer,
    token: Tok,
    prev: Option<Tok>,
    peeked: Option<Tok>,
    in_function: i64,
    in_async: i64,
    in_generator: i64,
    in_directives: bool,
    in_loop: i64,
    labels: Vec<Node>,
    in_class: bool,
    /// maps start tokens to count of comments found outside of their parens
    /// Example: /* I count */ ( /* I don't */ foo() )
    /// Useful because comments_before property of call with parens outside
    /// contains both comments inside and outside these parens. Used to find the
    /// right #__PURE__ comments for an expression
    outer_comments_before_counts: HashMap<usize, (Tok, usize)>,
    depth: usize,
}

impl Parser {
    fn new(text: &str, opts: &ParseOptions) -> PR<Parser> {
        let input = Tokenizer::new(
            text,
            opts.filename.as_deref(),
            opts.html5_comments,
            opts.shebang,
        );
        let dummy = Rc::new(Token::new("eof", Val::Undef, 0, 0, 0, false));
        let mut p = Parser {
            opts: opts.clone(),
            input,
            token: dummy,
            prev: None,
            peeked: None,
            in_function: 0,
            in_async: -1,
            in_generator: -1,
            in_directives: true,
            in_loop: 0,
            labels: Vec::new(),
            in_class: false,
            outer_comments_before_counts: HashMap::new(),
            depth: 0,
        };
        // S.token = next();
        p.next()?;
        p.prev = None;
        Ok(p)
    }

    fn run(&mut self) -> PR<Node> {
        if self.opts.expression {
            return self.expression(true, false);
        }
        self.parse_toplevel()
    }

    fn parse_toplevel(&mut self) -> PR<Node> {
        let start = self.token.clone();
        let mut body: Vec<Node> = Vec::new();
        self.input.push_directives_stack();
        if self.opts.module {
            self.input.add_directive("use strict");
        }
        while !self.is("eof", None) {
            let before = self.token.clone();
            body.push(self.statement(false, false, false)?);
            self.check_progress(&before)?;
        }
        self.input.pop_directives_stack();
        let end = self.prev.clone();
        let toplevel = match self.opts.toplevel.clone() {
            Some(t) => {
                let mut all = t.nodes(Prop::body);
                all.extend(body);
                t.set(Prop::body, vecv(&all));
                t.set(Prop::end, end.as_ref().map_or(Val::Null, tv));
                t
            }
            None => mk(
                Kind::Toplevel,
                &[
                    (Prop::start, tv(&start)),
                    (Prop::body, vecv(&body)),
                    (Prop::end, end.as_ref().map_or(Val::Null, tv)),
                ],
            ),
        };
        Ok(toplevel)
    }

    /// parse.js loops forever on `type x` / `interface x` without TypeScript support (its
    /// `typescript_type_statement()` returns without reading anything and `statement()` returns an
    /// empty statement). A statement list that made no progress is that loop.
    fn check_progress(&self, before: &Tok) -> PR<()> {
        if Rc::ptr_eq(before, &self.token) {
            return Err(JsParseError {
                message: "InternalError: parse.js does not terminate here (type/interface statement without TypeScript support)".into(),
                filename: self.opts.filename.clone(),
                line: 0,
                col: 0,
                pos: 0,
            });
        }
        Ok(())
    }

    fn enter(&mut self) -> PR<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(JsParseError {
                message: "RangeError: Maximum call stack size exceeded".into(),
                filename: self.opts.filename.clone(),
                line: 0,
                col: 0,
                pos: 0,
            });
        }
        Ok(())
    }
    fn leave(&mut self) {
        self.depth -= 1;
    }

    fn type_error<T>(&self, msg: &str) -> PR<T> {
        Err(JsParseError {
            message: format!("TypeError: {msg}"),
            filename: self.opts.filename.clone(),
            line: 0,
            col: 0,
            pos: 0,
        })
    }

    /* ---- token stream ---- */

    fn is(&self, ty: &str, val: Option<&str>) -> bool {
        is_token(&self.token, ty, val)
    }
    fn isp(&self, v: &str) -> bool {
        self.is("punc", Some(v))
    }
    fn iso(&self, v: &str) -> bool {
        self.is("operator", Some(v))
    }
    fn isk(&self, v: &str) -> bool {
        self.is("keyword", Some(v))
    }
    fn isn(&self, v: &str) -> bool {
        self.is("name", Some(v))
    }
    fn is_type(&self, ty: &str) -> bool {
        self.is(ty, None)
    }

    fn peek(&mut self) -> PR<Tok> {
        if let Some(p) = &self.peeked {
            return Ok(p.clone());
        }
        let t = self.input.next_token(None)?;
        self.peeked = Some(t.clone());
        Ok(t)
    }

    fn next(&mut self) -> PR<Tok> {
        self.prev = Some(self.token.clone());
        self.token = self.peek()?;
        self.peeked = None;
        self.in_directives = self.in_directives && (&*self.token.ty == "string" || self.isp(";"));
        Ok(self.token.clone())
    }

    fn prev_val(&self) -> Val {
        self.prev.as_ref().map_or(Val::Null, tv)
    }

    fn prev_is(&self, ty: &str) -> bool {
        self.prev.as_ref().is_some_and(|p| &*p.ty == ty)
    }

    /// `prev()`: set by the first `next()`, which the parser makes before reading anything.
    fn prev_t(&self) -> Tok {
        self.prev.clone().unwrap_or_else(|| self.token.clone())
    }

    /// `node.start` of a node the parser built (statements get it from `embed_tokens`): the one
    /// case without is JavaScript's `undefined`, which `unexpected()` replaces by the current token.
    fn start_of(&self, node: Option<&Node>) -> Tok {
        node.and_then(start_tok)
            .unwrap_or_else(|| self.token.clone())
    }

    fn croak<T>(
        &self,
        msg: &str,
        line: Option<usize>,
        col: Option<usize>,
        pos: Option<usize>,
    ) -> PR<T> {
        Err(JsParseError {
            message: msg.to_string(),
            filename: self.input.filename.as_ref().map(|f| f.to_string()),
            line: line.unwrap_or(self.input.tokline),
            col: col.unwrap_or(self.input.tokcol),
            pos: pos.unwrap_or(self.input.tokpos),
        })
    }

    fn token_error<T>(&self, token: &Tok, msg: &str) -> PR<T> {
        self.croak(msg, Some(token.line), Some(token.col), None)
    }

    fn unexpected<T>(&self, token: Option<&Tok>) -> PR<T> {
        let t = token.unwrap_or(&self.token);
        self.token_error(
            t,
            &format!(
                "Unexpected token: {} ({})",
                t.ty,
                val_to_js_string(&t.value)
            ),
        )
    }

    fn expect_token(&mut self, ty: &str, val: Option<&str>) -> PR<Tok> {
        if self.is(ty, val) {
            return self.next();
        }
        let t = self.token.clone();
        self.token_error(
            &t,
            &format!(
                "Unexpected token {} «{}», expected {} «{}»",
                t.ty,
                val_to_js_string(&t.value),
                ty,
                val.unwrap_or("undefined")
            ),
        )
    }

    fn expect(&mut self, punc: &str) -> PR<Tok> {
        self.expect_token("punc", Some(punc))
    }

    fn has_newline_before(token: &Tok) -> bool {
        token.nlb.get()
            || (token.comments_before.borrow().as_ref()).is_some_and(|l| {
                l.borrow()
                    .iter()
                    .any(|c| matches!(c, Val::Token(c) if c.nlb.get()))
            })
    }

    fn can_insert_semicolon(&self) -> bool {
        !self.opts.strict
            && (self.is("eof", None) || self.isp("}") || Self::has_newline_before(&self.token))
    }

    fn is_in_generator(&self) -> bool {
        self.in_generator == self.in_function
    }

    fn is_in_async(&self) -> bool {
        self.in_async == self.in_function
    }

    fn can_await(&self) -> bool {
        self.in_async == self.in_function
            || (self.in_function == 0 && self.input.has_directive("use strict"))
    }

    fn semicolon(&mut self, optional: bool) -> PR<()> {
        if self.isp(";") {
            self.next()?;
        } else if !optional && !self.can_insert_semicolon() {
            return self.unexpected(None);
        }
        Ok(())
    }

    fn parenthesised(&mut self) -> PR<Node> {
        self.expect("(")?;
        let exp = self.expression(true, false)?;
        self.expect(")")?;
        Ok(exp)
    }

    fn handle_regexp(&mut self) -> PR<()> {
        if self.iso("/") || self.iso("/=") {
            self.peeked = None;
            let v = self.token.value.as_str().unwrap_or("").to_string();
            // S.token.value.substr(1)
            let rest: Vec<u16> = v.encode_utf16().skip(1).collect();
            self.token = self.input.next_token(Some(rest))?;
        }
        Ok(())
    }

    /* ---- statements ---- */

    /// `embed_tokens(function statement(...))`
    fn statement(
        &mut self,
        is_export_default: bool,
        is_for_body: bool,
        is_if_body: bool,
    ) -> PR<Node> {
        self.enter()?;
        let start = self.token.clone();
        let r = self.statement_inner(is_export_default, is_for_body, is_if_body);
        self.leave();
        let expr = r?;
        expr.set(Prop::start, tv(&start));
        expr.set(Prop::end, self.prev_val());
        Ok(expr)
    }

    /// `statement` as seen from inside its own body: `var statement = embed_tokens(function
    /// statement(...) {...})` makes the name inside the function the *unwrapped* function, so the
    /// bodies of `do`, `while` and `with` get no `start`/`end` (undefined in the original).
    fn statement_raw(
        &mut self,
        is_export_default: bool,
        is_for_body: bool,
        is_if_body: bool,
    ) -> PR<Node> {
        self.enter()?;
        let r = self.statement_inner(is_export_default, is_for_body, is_if_body);
        self.leave();
        r
    }

    fn statement_inner(
        &mut self,
        is_export_default: bool,
        is_for_body: bool,
        is_if_body: bool,
    ) -> PR<Node> {
        self.handle_regexp()?;
        let ty = self.token.ty.clone();
        match &*ty {
            "string" => {
                if self.in_directives {
                    let token = self.peek()?;
                    if !self.input.latest_raw.contains('\\')
                        && (is_token(&token, "punc", Some(";"))
                            || is_token(&token, "punc", Some("}"))
                            || Self::has_newline_before(&token)
                            || is_token(&token, "eof", None))
                    {
                        let v = self.token.value.as_str().unwrap_or("").to_string();
                        self.input.add_directive(&v);
                    } else {
                        self.in_directives = false;
                    }
                }
                let dir = self.in_directives;
                let stat = self.simple_statement()?;
                if let Some(b) = stat.node(Prop::body).filter(|b| dir && b.is(Kind::String)) {
                    return Ok(mk_from(Kind::Directive, &b));
                }
                return Ok(stat);
            }
            "template_head" | "num" | "big_int" | "regexp" | "operator" | "atom" => {
                return self.simple_statement();
            }
            "name" => {
                let value = self.token.value.as_str().unwrap_or("").to_string();
                if value == "async" && is_token(&self.peek()?, "keyword", Some("function")) {
                    self.next()?;
                    self.next()?;
                    if is_for_body {
                        return self.croak(
                            "functions are not allowed as the body of a loop",
                            None,
                            None,
                            None,
                        );
                    }
                    return self.function_(Kind::Defun, Some(false), Some(true), is_export_default);
                }
                if value == "import"
                    && !is_token(&self.peek()?, "punc", Some("("))
                    && !is_token(&self.peek()?, "punc", Some("."))
                {
                    self.next()?;
                    let node = self.import_statement()?;
                    self.semicolon(false)?;
                    return Ok(node);
                }
                if value == "using"
                    && is_token(&self.peek()?, "name", None)
                    && !Self::has_newline_before(&self.peek()?)
                {
                    self.next()?;
                    let node = self.using_(false)?;
                    self.semicolon(false)?;
                    return Ok(node);
                }
                if value == "await"
                    && self.can_await()
                    && is_token(&self.peek()?, "name", Some("using"))
                    && !Self::has_newline_before(&self.peek()?)
                {
                    let (ch, pos) = self.input.peek_next_token_start_or_newline();
                    if self.input.ch_starts_binding_identifier(ch, pos) {
                        self.next()?;
                        // The "using" token will be consumed by the await_using_ function.
                        let node = self.await_using_(false)?;
                        self.semicolon(false)?;
                        return Ok(node);
                    }
                }
                if value == "type"
                    && is_token(&self.peek()?, "name", None)
                    && !Self::has_newline_before(&self.peek()?)
                {
                    // typescript_type_statement() reads nothing when TypeScript is off
                    return Ok(mk(Kind::EmptyStatement, &[]));
                }
                if value == "interface"
                    && is_token(&self.peek()?, "name", None)
                    && !Self::has_newline_before(&self.peek()?)
                {
                    return Ok(mk(Kind::EmptyStatement, &[]));
                }
                return if is_token(&self.peek()?, "punc", Some(":")) {
                    self.labeled_statement()
                } else {
                    self.simple_statement()
                };
            }
            "privatename" => {
                if !self.in_class {
                    return self.croak(
                        "Private field must be used in an enclosing class",
                        None,
                        None,
                        None,
                    );
                }
                return self.simple_statement();
            }
            "punc" => {
                let v = self.token.value.as_str().unwrap_or("").to_string();
                match v.as_str() {
                    "{" => {
                        let start = self.token.clone();
                        let body = self.block_()?;
                        return Ok(mk(
                            Kind::BlockStatement,
                            &[
                                (Prop::start, tv(&start)),
                                (Prop::body, vecv(&body)),
                                (Prop::end, self.prev_val()),
                            ],
                        ));
                    }
                    "[" | "(" => return self.simple_statement(),
                    ";" => {
                        self.in_directives = false;
                        self.next()?;
                        return Ok(mk(Kind::EmptyStatement, &[]));
                    }
                    _ => return self.unexpected(None),
                }
            }
            "keyword" => {
                let v = self.token.value.as_str().unwrap_or("").to_string();
                match v.as_str() {
                    "break" => {
                        self.next()?;
                        return self.break_cont(Kind::Break);
                    }
                    "continue" => {
                        self.next()?;
                        return self.break_cont(Kind::Continue);
                    }
                    "debugger" => {
                        self.next()?;
                        self.semicolon(false)?;
                        return Ok(mk(Kind::Debugger, &[]));
                    }
                    "do" => {
                        self.next()?;
                        self.in_loop += 1;
                        let body = self.statement_raw(false, false, false)?;
                        self.in_loop -= 1;
                        self.expect_token("keyword", Some("while"))?;
                        let condition = self.parenthesised()?;
                        self.semicolon(true)?;
                        return Ok(mk(
                            Kind::Do,
                            &[(Prop::body, nv(&body)), (Prop::condition, nv(&condition))],
                        ));
                    }
                    "while" => {
                        self.next()?;
                        let condition = self.parenthesised()?;
                        self.in_loop += 1;
                        let body = self.statement_raw(false, true, false)?;
                        self.in_loop -= 1;
                        return Ok(mk(
                            Kind::While,
                            &[(Prop::condition, nv(&condition)), (Prop::body, nv(&body))],
                        ));
                    }
                    "for" => {
                        self.next()?;
                        return self.for_();
                    }
                    "class" => {
                        self.next()?;
                        if is_for_body {
                            return self.croak(
                                "classes are not allowed as the body of a loop",
                                None,
                                None,
                                None,
                            );
                        }
                        if is_if_body {
                            return self.croak(
                                "classes are not allowed as the body of an if",
                                None,
                                None,
                                None,
                            );
                        }
                        return self.class_(Kind::DefClass, is_export_default);
                    }
                    "function" => {
                        self.next()?;
                        if is_for_body {
                            return self.croak(
                                "functions are not allowed as the body of a loop",
                                None,
                                None,
                                None,
                            );
                        }
                        return self.function_(
                            Kind::Defun,
                            Some(false),
                            Some(false),
                            is_export_default,
                        );
                    }
                    "if" => {
                        self.next()?;
                        return self.if_();
                    }
                    "return" => {
                        if self.in_function == 0 && !self.opts.bare_returns {
                            return self.croak("'return' outside of function", None, None, None);
                        }
                        self.next()?;
                        let mut value: Option<Node> = None;
                        if self.isp(";") {
                            self.next()?;
                        } else if !self.can_insert_semicolon() {
                            value = Some(self.expression(true, false)?);
                            self.semicolon(false)?;
                        }
                        return Ok(mk(Kind::Return, &[(Prop::value, onv(&value))]));
                    }
                    "switch" => {
                        self.next()?;
                        let expression = self.parenthesised()?;
                        self.in_loop += 1;
                        let body = self.switch_body_()?;
                        self.in_loop -= 1;
                        return Ok(mk(
                            Kind::Switch,
                            &[
                                (Prop::expression, nv(&expression)),
                                (Prop::body, vecv(&body)),
                            ],
                        ));
                    }
                    "throw" => {
                        self.next()?;
                        if Self::has_newline_before(&self.token) {
                            return self.croak("Illegal newline after 'throw'", None, None, None);
                        }
                        let value = self.expression(true, false)?;
                        self.semicolon(false)?;
                        return Ok(mk(Kind::Throw, &[(Prop::value, nv(&value))]));
                    }
                    "try" => {
                        self.next()?;
                        return self.try_();
                    }
                    "var" => {
                        self.next()?;
                        let node = self.var_(false)?;
                        self.semicolon(false)?;
                        return Ok(node);
                    }
                    "let" => {
                        self.next()?;
                        let node = self.let_(false)?;
                        self.semicolon(false)?;
                        return Ok(node);
                    }
                    "const" => {
                        self.next()?;
                        let node = self.const_(false)?;
                        self.semicolon(false)?;
                        return Ok(node);
                    }
                    "with" => {
                        if self.input.has_directive("use strict") {
                            return self.croak(
                                "Strict mode may not include a with statement",
                                None,
                                None,
                                None,
                            );
                        }
                        self.next()?;
                        let expression = self.parenthesised()?;
                        let body = self.statement_raw(false, false, false)?;
                        return Ok(mk(
                            Kind::With,
                            &[(Prop::expression, nv(&expression)), (Prop::body, nv(&body))],
                        ));
                    }
                    "export" => {
                        if !is_token(&self.peek()?, "punc", Some("(")) {
                            self.next()?;
                            let node = self.export_statement()?;
                            if self.isp(";") {
                                self.semicolon(false)?;
                            }
                            return Ok(node);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        self.unexpected(None)
    }

    fn labeled_statement(&mut self) -> PR<Node> {
        let label = self.symbol(Kind::Label)?;
        let label_name = name_of(&label);
        if label_name.as_deref() == Some("await") && self.is_in_async() {
            let p = self.prev_t();
            return self.token_error(&p, "await cannot be used as label inside async function");
        }
        if self.labels.iter().any(|l| name_of(l) == label_name) {
            // ECMA-262, 12.12: An ECMAScript program is considered
            // syntactically incorrect if it contains a
            // LabelledStatement that is enclosed by a
            // LabelledStatement with the same Identifier as label.
            return self.croak(
                &format!(
                    "Label {} defined twice",
                    label_name.as_deref().unwrap_or("undefined")
                ),
                None,
                None,
                None,
            );
        }
        self.expect(":")?;
        self.labels.push(label.clone());
        let stat = self.statement(false, false, false)?;
        self.labels.pop();
        if !stat.is(Kind::IterationStatement) {
            // check for `continue` that refers to this label.
            // those should be reported as syntax errors.
            // https://github.com/mishoo/UglifyJS2/issues/287
            // `this: a` / `super: a`: the label is an AST_This, which has no `references`
            let Some(refs) = label.get(Prop::references).as_list() else {
                return self.type_error("Cannot read properties of undefined (reading 'forEach')");
            };
            let refs: Vec<Val> = refs.borrow().clone();
            // the first `continue` that refers to this label
            if let Some(r) = refs.into_iter().find_map(|v| match v {
                Val::Node(r) if r.is(Kind::Continue) => Some(r),
                _ => None,
            }) {
                let t = self.start_of(r.node(Prop::label).as_ref());
                return self.croak(
                    &format!(
                        "Continue label `{}` refers to non-IterationStatement.",
                        label_name.as_deref().unwrap_or("undefined")
                    ),
                    Some(t.line),
                    Some(t.col),
                    Some(t.pos),
                );
            }
        }
        Ok(mk(
            Kind::LabeledStatement,
            &[(Prop::body, nv(&stat)), (Prop::label, nv(&label))],
        ))
    }

    fn simple_statement(&mut self) -> PR<Node> {
        let tmp = self.expression(true, false)?;
        self.semicolon(false)?;
        Ok(mk(Kind::SimpleStatement, &[(Prop::body, nv(&tmp))]))
    }

    fn break_cont(&mut self, ty: Kind) -> PR<Node> {
        let mut label: Option<Node> = None;
        let mut ldef: Option<Node> = None;
        if !self.can_insert_semicolon() {
            label = self.as_symbol_noerror(Kind::LabelRef)?;
        }
        if let Some(l) = &label {
            let lname = name_of(l);
            ldef = self.labels.iter().find(|x| name_of(x) == lname).cloned();
            match &ldef {
                None => {
                    return self.croak(
                        &format!(
                            "Undefined label {}",
                            lname.as_deref().unwrap_or("undefined")
                        ),
                        None,
                        None,
                        None,
                    );
                }
                Some(d) => l.set(Prop::thedef, nv(d)),
            }
        } else if self.in_loop == 0 {
            let t = if ty == Kind::Break {
                "Break"
            } else {
                "Continue"
            };
            return self.croak(
                &format!("{t} not inside a loop or switch"),
                None,
                None,
                None,
            );
        }
        self.semicolon(false)?;
        let stat = mk(ty, &[(Prop::label, onv(&label))]);
        if let Some(d) = &ldef {
            match d.get(Prop::references).as_list() {
                Some(refs) => refs.borrow_mut().push(nv(&stat)),
                None => {
                    return self.type_error("Cannot read properties of undefined (reading 'push')");
                }
            }
        }
        Ok(stat)
    }

    fn for_(&mut self) -> PR<Node> {
        let for_await_error = "`for await` invalid in this context";
        let mut await_tok: Option<Tok> = Some(self.token.clone());
        if self.is("name", Some("await")) {
            if !self.can_await() {
                let t = self.token.clone();
                return self.token_error(&t, for_await_error);
            }
            self.next()?;
        } else {
            await_tok = None;
        }
        self.expect("(")?;
        let mut init: Option<Node> = None;
        if !self.isp(";") {
            let i = if self.isk("var") {
                self.next()?;
                self.var_(true)?
            } else if self.isk("let") {
                self.next()?;
                self.let_(true)?
            } else if self.isk("const") {
                self.next()?;
                self.const_(true)?
            } else if self.isn("using")
                && is_token(&self.peek()?, "name", None)
                && (self.peek()?.value.as_str() != Some("of") || {
                    let (c, _) = self.input.peek_next_token_start_or_newline();
                    c == PosChar::Ch('=' as u32)
                })
            {
                self.next()?;
                self.using_(true)?
            } else if self.isn("await")
                && self.can_await()
                && is_token(&self.peek()?, "name", Some("using"))
            {
                self.next()?;
                self.await_using_(true)?
            } else {
                self.expression(true, true)?
            };
            let is_in = self.iso("in");
            let is_of = self.isn("of");
            if let Some(at) = &await_tok {
                if !is_of {
                    return self.token_error(at, for_await_error);
                }
            }
            let mut init_n = i;
            if is_in || is_of {
                if init_n.is(Kind::DefinitionsLike) {
                    if init_n.nodes(Prop::definitions).len() > 1 {
                        return self.token_error(
                            &self.start_of(Some(&init_n)),
                            "Only one variable declaration allowed in for..in loop",
                        );
                    }
                    if is_in && init_n.is(Kind::Using) {
                        return self.token_error(
                            &self.start_of(Some(&init_n)),
                            "Invalid using declaration in for..in loop",
                        );
                    }
                } else if !(Self::is_assignable(&init_n) || {
                    init_n = self.to_destructuring(&init_n)?;
                    init_n.is(Kind::Destructuring)
                }) {
                    return self.token_error(
                        &self.start_of(Some(&init_n)),
                        "Invalid left-hand side in for..in loop",
                    );
                }
                self.next()?;
                return if is_in {
                    self.for_in(&init_n)
                } else {
                    self.for_of(&init_n, await_tok.is_some())
                };
            }
            init = Some(init_n);
        } else if let Some(at) = &await_tok {
            return self.token_error(at, for_await_error);
        }
        self.regular_for(init)
    }

    fn regular_for(&mut self, init: Option<Node>) -> PR<Node> {
        self.expect(";")?;
        let test = if self.isp(";") {
            None
        } else {
            Some(self.expression(true, false)?)
        };
        self.expect(";")?;
        let step = if self.isp(")") {
            None
        } else {
            Some(self.expression(true, false)?)
        };
        self.expect(")")?;
        self.in_loop += 1;
        let body = self.statement(false, true, false)?;
        self.in_loop -= 1;
        Ok(mk(
            Kind::For,
            &[
                (Prop::init, onv(&init)),
                (Prop::condition, onv(&test)),
                (Prop::step, onv(&step)),
                (Prop::body, nv(&body)),
            ],
        ))
    }

    fn for_of(&mut self, init: &Node, is_await: bool) -> PR<Node> {
        let lhs = if init.is(Kind::DefinitionsLike) {
            init.nodes(Prop::definitions)
                .first()
                .and_then(|d| d.node(Prop::name))
        } else {
            None
        };
        let obj = self.expression(true, false)?;
        self.expect(")")?;
        self.in_loop += 1;
        let body = self.statement(false, true, false)?;
        self.in_loop -= 1;
        Ok(mk(
            Kind::ForOf,
            &[
                (Prop::await_, Val::Bool(is_await)),
                (Prop::init, nv(init)),
                (Prop::name, onv(&lhs)),
                (Prop::object, nv(&obj)),
                (Prop::body, nv(&body)),
            ],
        ))
    }

    fn for_in(&mut self, init: &Node) -> PR<Node> {
        let obj = self.expression(true, false)?;
        self.expect(")")?;
        self.in_loop += 1;
        let body = self.statement(false, true, false)?;
        self.in_loop -= 1;
        Ok(mk(
            Kind::ForIn,
            &[
                (Prop::init, nv(init)),
                (Prop::object, nv(&obj)),
                (Prop::body, nv(&body)),
            ],
        ))
    }

    fn arrow_function(&mut self, start: &Tok, argnames: Vec<Node>, is_async: bool) -> PR<Node> {
        if Self::has_newline_before(&self.token) {
            return self.croak("Unexpected newline before arrow (=>)", None, None, None);
        }
        self.expect_token("arrow", Some("=>"))?;
        let block = self.isp("{");
        let body = self._function_body(block, false, Some(is_async), None, None)?;
        // `end: body.end`: `body` is an array, so this is undefined in the original
        Ok(mk(
            Kind::Arrow,
            &[
                (Prop::start, tv(start)),
                (Prop::async_, Val::Bool(is_async)),
                (Prop::argnames, vecv(&argnames)),
                (Prop::body, vecv(&body)),
            ],
        ))
    }

    fn function_(
        &mut self,
        ctor: Kind,
        is_generator: Option<bool>,
        is_async: Option<bool>,
        is_export_default: bool,
    ) -> PR<Node> {
        let mut ctor = ctor;
        let mut is_generator = is_generator;
        let in_statement = ctor == Kind::Defun;
        if self.iso("*") {
            is_generator = Some(true);
            self.next()?;
        }

        let name = if self.is_type("name") {
            Some(self.symbol(if in_statement {
                Kind::SymbolDefun
            } else {
                Kind::SymbolLambda
            })?)
        } else {
            None
        };
        if in_statement && name.is_none() {
            if is_export_default {
                ctor = Kind::Function;
            } else {
                return self.unexpected(None);
            }
        }

        if let Some(n) = &name {
            if ctor != Kind::Accessor && !n.is(Kind::SymbolDeclaration) {
                let p = self.prev_t();
                return self.unexpected(Some(&p));
            }
        }

        let mut args: Vec<Node> = Vec::new();
        let start = self.token.clone();
        let body = self._function_body(
            true,
            is_generator.unwrap_or(false),
            is_async,
            name.clone(),
            Some(&mut args),
        )?;
        Ok(mk(
            ctor,
            &[
                (Prop::start, tv(&start)),
                (Prop::is_generator, bv(is_generator)),
                (Prop::async_, bv(is_async)),
                (Prop::name, onv(&name)),
                (Prop::argnames, vecv(&args)),
                (Prop::body, vecv(&body)),
                (Prop::end, self.prev_val()),
            ],
        ))
    }

    /* ---- UsedParametersTracker ---- */

    fn up_add_parameter(&mut self, up: &UP, token: &Tok) -> PR<()> {
        let value: Rc<str> = Rc::from(val_to_js_string(&token.value).as_str());
        let has = up.borrow().parameters.contains(&value);
        if has {
            {
                let mut u = up.borrow_mut();
                if u.duplicate.is_none() {
                    u.duplicate = Some(token.clone());
                }
            }
            self.up_check_strict(up)?;
        } else {
            let (is_parameter, strict_mode) = {
                let mut u = up.borrow_mut();
                u.parameters.insert(value.clone());
                (u.is_parameter, u.strict_mode)
            };
            if is_parameter {
                match &*value {
                    "arguments" | "eval" | "yield" => {
                        if strict_mode {
                            return self.token_error(
                                token,
                                &format!(
                                    "Unexpected {value} identifier as parameter inside strict mode"
                                ),
                            );
                        }
                    }
                    _ => {
                        if is_reserved_word(&value) {
                            return self.unexpected(None);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn up_check_strict(&mut self, up: &UP) -> PR<()> {
        let (is_strict, dup, ok) = {
            let u = up.borrow();
            (
                u.default_assignment.is_some() || u.spread.is_some() || u.strict_mode,
                u.duplicate.clone(),
                u.duplicates_ok,
            )
        };
        if is_strict && !ok {
            if let Some(d) = dup {
                return self.token_error(
                    &d,
                    &format!("Parameter {} was used already", val_to_js_string(&d.value)),
                );
            }
        }
        Ok(())
    }

    fn parameters(&mut self, params: &mut Vec<Node>) -> PR<()> {
        let up = new_up(true, self.input.has_directive("use strict"), false);

        self.expect("(")?;

        while !self.isp(")") {
            let param = self.parameter(Some(up.clone()), None)?;
            let is_expansion = param.is(Kind::Expansion);
            params.push(param);

            if !self.isp(")") {
                self.expect(",")?;
            }

            if is_expansion {
                break;
            }
        }

        self.next()?;
        Ok(())
    }

    fn parameter(&mut self, used_parameters: Option<UP>, symbol_type: Option<Kind>) -> PR<Node> {
        let mut expand: Option<Tok> = None;
        let up = match used_parameters {
            Some(u) => u,
            None => new_up(true, self.input.has_directive("use strict"), false),
        };
        if self.is("expand", Some("...")) {
            expand = Some(self.token.clone());
            {
                let t = self.token.clone();
                up.borrow_mut().spread.get_or_insert(t);
            }
            self.next()?;
        }

        let mut param = self.binding_element(Some(up.clone()), symbol_type)?;

        if self.iso("=") && expand.is_none() {
            {
                let t = self.token.clone();
                up.borrow_mut().default_assignment.get_or_insert(t);
            }
            self.next()?;
            let start = param.get(Prop::start);
            let right = self.expression(false, false)?;
            param = mk(
                Kind::DefaultAssign,
                &[
                    (Prop::start, start),
                    (Prop::left, nv(&param)),
                    (Prop::operator, Val::str("=")),
                    (Prop::right, nv(&right)),
                    (Prop::end, tv(&self.token)),
                ],
            );
        }

        if let Some(e) = &expand {
            if !self.isp(")") {
                return self.unexpected(None);
            }
            param = mk(
                Kind::Expansion,
                &[
                    (Prop::start, tv(e)),
                    (Prop::expression, nv(&param)),
                    (Prop::end, tv(e)),
                ],
            );
        }
        self.up_check_strict(&up)?;

        Ok(param)
    }

    fn mark_spread(&self, up: &UP) {
        let t = self.token.clone();
        up.borrow_mut().spread.get_or_insert(t);
    }

    fn mark_default(&self, up: &UP) {
        let t = self.token.clone();
        up.borrow_mut().default_assignment.get_or_insert(t);
    }

    fn binding_element(
        &mut self,
        used_parameters: Option<UP>,
        symbol_type: Option<Kind>,
    ) -> PR<Node> {
        let mut elements: Vec<Node> = Vec::new();
        let mut first = true;
        let mut is_expand = false;
        let mut expand_token: Option<Tok> = None;
        let first_token = self.token.clone();
        let up = match used_parameters {
            Some(u) => u,
            None => {
                let strict = self.input.has_directive("use strict");
                let duplicates_ok = symbol_type == Some(Kind::SymbolVar);
                new_up(false, strict, duplicates_ok)
            }
        };
        let symbol_type = symbol_type.unwrap_or(Kind::SymbolFunarg);
        if self.isp("[") {
            self.next()?;
            while !self.isp("]") {
                if first {
                    first = false;
                } else {
                    self.expect(",")?;
                }

                if self.is("expand", Some("...")) {
                    is_expand = true;
                    expand_token = Some(self.token.clone());
                    self.mark_spread(&up);
                    self.next()?;
                }
                if self.is_type("punc") {
                    let v = self.token.value.as_str().unwrap_or("").to_string();
                    match v.as_str() {
                        "," => {
                            elements.push(mk(
                                Kind::Hole,
                                &[(Prop::start, tv(&self.token)), (Prop::end, tv(&self.token))],
                            ));
                            continue;
                        }
                        "]" => {} // Trailing comma after last element
                        "[" | "{" => {
                            elements
                                .push(self.binding_element(Some(up.clone()), Some(symbol_type))?);
                        }
                        _ => return self.unexpected(None),
                    }
                } else if self.is_type("name") {
                    let t = self.token.clone();
                    self.up_add_parameter(&up, &t)?;
                    elements.push(self.symbol(symbol_type)?);
                } else {
                    return self.croak("Invalid function parameter", None, None, None);
                }
                if self.iso("=") && !is_expand {
                    self.mark_default(&up);
                    self.next()?;
                    if let Some(last) = elements.last().cloned() {
                        let right = self.expression(false, false)?;
                        let idx = elements.len() - 1;
                        elements[idx] = mk(
                            Kind::DefaultAssign,
                            &[
                                (Prop::start, last.get(Prop::start)),
                                (Prop::left, nv(&last)),
                                (Prop::operator, Val::str("=")),
                                (Prop::right, nv(&right)),
                                (Prop::end, tv(&self.token)),
                            ],
                        );
                    }
                }
                if is_expand {
                    if !self.isp("]") {
                        return self.croak("Rest element must be last element", None, None, None);
                    }
                    if let (Some(last), Some(et)) = (elements.last().cloned(), &expand_token) {
                        let idx = elements.len() - 1;
                        elements[idx] = mk(
                            Kind::Expansion,
                            &[
                                (Prop::start, tv(et)),
                                (Prop::expression, nv(&last)),
                                (Prop::end, tv(et)),
                            ],
                        );
                    }
                }
            }
            self.expect("]")?;
            self.up_check_strict(&up)?;
            return Ok(mk(
                Kind::Destructuring,
                &[
                    (Prop::start, tv(&first_token)),
                    (Prop::names, vecv(&elements)),
                    (Prop::is_array, Val::Bool(true)),
                    (Prop::end, self.prev_val()),
                ],
            ));
        } else if self.isp("{") {
            self.next()?;
            while !self.isp("}") {
                if first {
                    first = false;
                } else {
                    self.expect(",")?;
                }
                if self.is("expand", Some("...")) {
                    is_expand = true;
                    expand_token = Some(self.token.clone());
                    self.mark_spread(&up);
                    self.next()?;
                }
                // `is("name") && (is_token(peek(), "punc") || ...)`: peek only for a name
                let shorthand = self.is_type("name") && {
                    let pk = self.peek()?;
                    (is_token(&pk, "punc", None) || is_token(&pk, "operator", None))
                        && matches!(pk.value.as_str(), Some(",") | Some("}") | Some("="))
                };
                if shorthand {
                    let t = self.token.clone();
                    self.up_add_parameter(&up, &t)?;
                    let start = self.prev.clone();
                    {
                        let value = self.symbol(symbol_type)?;
                        if is_expand {
                            elements.push(mk(
                                Kind::Expansion,
                                &[
                                    (Prop::start, expand_token.as_ref().map_or(Val::Undef, tv)),
                                    (Prop::expression, nv(&value)),
                                    (Prop::end, value.get(Prop::end)),
                                ],
                            ));
                        } else {
                            elements.push(mk(
                                Kind::ObjectKeyVal,
                                &[
                                    (Prop::start, start.as_ref().map_or(Val::Null, tv)),
                                    (Prop::key, value.get(Prop::name)),
                                    (Prop::value, nv(&value)),
                                    (Prop::end, value.get(Prop::end)),
                                ],
                            ));
                        }
                    }
                } else if self.isp("}") {
                    continue; // Allow trailing hole
                } else {
                    let property_token = self.token.clone();
                    let property = self.as_property_name(false)?;
                    if matches!(property, PName::Null) {
                        let p = self.prev_t();
                        return self.unexpected(Some(&p));
                    } else if self.prev_is("name") && !self.isp(":") {
                        let p = self.prev_t();
                        let sym = mk(
                            symbol_type,
                            &[
                                (Prop::start, tv(&p)),
                                (Prop::name, property.val()),
                                (Prop::end, tv(&p)),
                            ],
                        );
                        elements.push(mk(
                            Kind::ObjectKeyVal,
                            &[
                                (Prop::start, tv(&p)),
                                (Prop::key, property.val()),
                                (Prop::value, nv(&sym)),
                                (Prop::end, tv(&p)),
                            ],
                        ));
                    } else {
                        self.expect(":")?;
                        let value = self.binding_element(Some(up.clone()), Some(symbol_type))?;
                        elements.push(mk(
                            Kind::ObjectKeyVal,
                            &[
                                (Prop::start, tv(&property_token)),
                                (Prop::quote, Val::Str(property_token.quote.borrow().clone())),
                                (Prop::key, property.val()),
                                (Prop::value, nv(&value)),
                                (Prop::end, self.prev_val()),
                            ],
                        ));
                    }
                }
                if is_expand {
                    if !self.isp("}") {
                        return self.croak("Rest element must be last element", None, None, None);
                    }
                } else if self.iso("=") {
                    self.mark_default(&up);
                    self.next()?;
                    if let Some(last) = elements.last().cloned() {
                        let value = last.node(Prop::value);
                        let right = self.expression(false, false)?;
                        let da = mk(
                            Kind::DefaultAssign,
                            &[
                                (
                                    Prop::start,
                                    value.as_ref().map_or(Val::Undef, |v| v.get(Prop::start)),
                                ),
                                (Prop::left, value.as_ref().map_or(Val::Undef, nv)),
                                (Prop::operator, Val::str("=")),
                                (Prop::right, nv(&right)),
                                (Prop::end, tv(&self.token)),
                            ],
                        );
                        last.set(Prop::value, nv(&da));
                    }
                }
            }
            self.expect("}")?;
            self.up_check_strict(&up)?;
            return Ok(mk(
                Kind::Destructuring,
                &[
                    (Prop::start, tv(&first_token)),
                    (Prop::names, vecv(&elements)),
                    (Prop::is_array, Val::Bool(false)),
                    (Prop::end, self.prev_val()),
                ],
            ));
        } else if self.is_type("name") {
            let t = self.token.clone();
            self.up_add_parameter(&up, &t)?;
            self.symbol(symbol_type)
        } else {
            self.croak("Invalid function parameter", None, None, None)
        }
    }

    fn params_or_seq_(&mut self, allow_arrows: bool, maybe_sequence: bool) -> PR<Vec<Node>> {
        let mut spread_token: Option<Tok> = None;
        let mut invalid_sequence: Option<Tok> = None;
        let mut trailing_comma: Option<Tok> = None;
        let mut a: Vec<Node> = Vec::new();
        self.expect("(")?;
        while !self.isp(")") {
            if let Some(s) = &spread_token {
                let s = s.clone();
                return self.unexpected(Some(&s));
            }
            if self.is("expand", Some("...")) {
                spread_token = Some(self.token.clone());
                if maybe_sequence {
                    invalid_sequence = Some(self.token.clone());
                }
                self.next()?;
                let start = self.prev_val();
                let expression = self.expression(false, false)?;
                a.push(mk(
                    Kind::Expansion,
                    &[
                        (Prop::start, start),
                        (Prop::expression, nv(&expression)),
                        (Prop::end, tv(&self.token)),
                    ],
                ));
            } else {
                a.push(self.expression(false, false)?);
            }

            if !self.isp(")") {
                self.expect(",")?;
                if self.isp(")") {
                    trailing_comma = self.prev.clone();
                    if maybe_sequence {
                        invalid_sequence = trailing_comma.clone();
                    }
                }
            }
        }
        self.expect(")")?;
        if allow_arrows && self.is("arrow", Some("=>")) {
            if let (Some(_), Some(tc)) = (&spread_token, &trailing_comma) {
                let tc = tc.clone();
                return self.unexpected(Some(&tc));
            }
        } else if let Some(inv) = &invalid_sequence {
            let inv = inv.clone();
            return self.unexpected(Some(&inv));
        }
        Ok(a)
    }

    fn _function_body(
        &mut self,
        block: bool,
        generator: bool,
        is_async: Option<bool>,
        name: Option<Node>,
        args: Option<&mut Vec<Node>>,
    ) -> PR<Vec<Node>> {
        let loop_ = self.in_loop;
        let labels = std::mem::take(&mut self.labels);
        let current_generator = self.in_generator;
        let current_async = self.in_async;
        self.in_function += 1;
        if generator {
            self.in_generator = self.in_function;
        }
        if is_async == Some(true) {
            self.in_async = self.in_function;
        }
        let mut args = args;
        if let Some(a) = args.as_deref_mut() {
            self.parameters(a)?;
        }
        if block {
            self.in_directives = true;
        }
        self.in_loop = 0;
        self.labels = Vec::new();
        let a: Vec<Node>;
        if block {
            self.input.push_directives_stack();
            a = self.block_()?;
            if let Some(n) = &name {
                self._verify_symbol(n)?;
            }
            if let Some(args) = args.as_deref() {
                for s in args.iter() {
                    self._verify_symbol(s)?;
                }
            }
            self.input.pop_directives_stack();
        } else {
            let start = self.token.clone();
            let value = self.expression(false, false)?;
            a = vec![mk(
                Kind::Return,
                &[
                    (Prop::start, tv(&start)),
                    (Prop::value, nv(&value)),
                    (Prop::end, tv(&self.token)),
                ],
            )];
        }
        self.in_function -= 1;
        self.in_loop = loop_;
        self.labels = labels;
        self.in_generator = current_generator;
        self.in_async = current_async;
        Ok(a)
    }

    fn _await_expression(&mut self) -> PR<Node> {
        // Previous token must be "await" and not be interpreted as an identifier: `maybe_unary` is the
        // only caller and has tested `can_await()` (parse.js repeats the test here and croaks "Unexpected
        // await expression outside async function", which no input reaches)
        // the await expression is parsed as a unary expression in Babel
        let start = self.prev_val();
        let end = tv(&self.token);
        let expression = self.maybe_unary(true, false)?;
        Ok(mk(
            Kind::Await,
            &[
                (Prop::start, start),
                (Prop::end, end),
                (Prop::expression, nv(&expression)),
            ],
        ))
    }

    fn _yield_expression(&mut self) -> PR<Node> {
        let start = self.token.clone();
        let mut star = false;
        let mut has_expression = true;

        // Attempt to get expression or star (and then the mandatory expression)
        // behind yield on the same line.
        //
        // If nothing follows on the same line of the yieldExpression,
        // it should default to the value `undefined` for yield to return.
        // In that case, the `undefined` stored as `null` in ast.
        //
        // Note 1: It isn't allowed for yield* to close without an expression
        // Note 2: If there is a nlb between yield and star, it is interpret as
        //         yield <explicit undefined> <inserted automatic semicolon> *
        if self.can_insert_semicolon()
            || (self.is_type("punc")
                && is_punc_after_expression(self.token.value.as_str().unwrap_or("")))
            || self.is_type("template_cont")
        {
            has_expression = false;
        } else if self.iso("*") {
            star = true;
            self.next()?;
        }

        let expression = if has_expression {
            Some(self.expression(false, false)?)
        } else {
            None
        };
        Ok(mk(
            Kind::Yield,
            &[
                (Prop::start, tv(&start)),
                (Prop::is_star, Val::Bool(star)),
                (Prop::expression, onv(&expression)),
                (Prop::end, self.prev_val()),
            ],
        ))
    }

    fn if_(&mut self) -> PR<Node> {
        let cond = self.parenthesised()?;
        let body = self.statement(false, false, true)?;
        let mut belse: Option<Node> = None;
        if self.isk("else") {
            self.next()?;
            belse = Some(self.statement(false, false, true)?);
        }
        Ok(mk(
            Kind::If,
            &[
                (Prop::condition, nv(&cond)),
                (Prop::body, nv(&body)),
                (Prop::alternative, onv(&belse)),
            ],
        ))
    }

    fn block_(&mut self) -> PR<Vec<Node>> {
        self.expect("{")?;
        let mut a = Vec::new();
        while !self.isp("}") {
            if self.is("eof", None) {
                return self.unexpected(None);
            }
            let before = self.token.clone();
            a.push(self.statement(false, false, false)?);
            self.check_progress(&before)?;
        }
        self.next()?;
        Ok(a)
    }

    fn switch_body_(&mut self) -> PR<Vec<Node>> {
        self.expect("{")?;
        let mut a: Vec<Node> = Vec::new();
        let mut cur: Option<Val> = None;
        let mut branch: Option<Node> = None;
        while !self.isp("}") {
            if self.is("eof", None) {
                return self.unexpected(None);
            }
            if self.isk("case") {
                if let Some(b) = &branch {
                    b.set(Prop::end, self.prev_val());
                }
                let body = Val::list(Vec::new());
                cur = Some(body.clone());
                let tmp = self.token.clone();
                self.next()?;
                let expression = self.expression(true, false)?;
                let b = mk(
                    Kind::Case,
                    &[
                        (Prop::start, tv(&tmp)),
                        (Prop::expression, nv(&expression)),
                        (Prop::body, body),
                    ],
                );
                a.push(b.clone());
                branch = Some(b);
                self.expect(":")?;
            } else if self.isk("default") {
                if let Some(b) = &branch {
                    b.set(Prop::end, self.prev_val());
                }
                let body = Val::list(Vec::new());
                cur = Some(body.clone());
                let tmp = self.token.clone();
                self.next()?;
                self.expect(":")?;
                let b = mk(
                    Kind::Default,
                    &[(Prop::start, tv(&tmp)), (Prop::body, body)],
                );
                a.push(b.clone());
                branch = Some(b);
            } else {
                let Some(c) = cur.clone() else {
                    return self.unexpected(None);
                };
                let before = self.token.clone();
                let st = self.statement(false, false, false)?;
                self.check_progress(&before)?;
                if let Some(l) = c.as_list() {
                    l.borrow_mut().push(nv(&st));
                }
            }
        }
        if let Some(b) = &branch {
            b.set(Prop::end, self.prev_val());
        }
        self.next()?;
        Ok(a)
    }

    fn try_(&mut self) -> PR<Node> {
        let start = self.token.clone();
        let body_stmts = self.block_()?;
        let body = mk(
            Kind::TryBlock,
            &[
                (Prop::start, tv(&start)),
                (Prop::body, vecv(&body_stmts)),
                (Prop::end, self.prev_val()),
            ],
        );
        let mut bcatch: Option<Node> = None;
        let mut bfinally: Option<Node> = None;
        if self.isk("catch") {
            let start = self.token.clone();
            self.next()?;
            let name: Option<Node> = if self.isp("{") {
                None
            } else {
                self.expect("(")?;
                let n = self.parameter(None, Some(Kind::SymbolCatch))?;
                self.expect(")")?;
                Some(n)
            };
            let b = self.block_()?;
            bcatch = Some(mk(
                Kind::Catch,
                &[
                    (Prop::start, tv(&start)),
                    (Prop::argname, onv(&name)),
                    (Prop::body, vecv(&b)),
                    (Prop::end, self.prev_val()),
                ],
            ));
        }
        if self.isk("finally") {
            let start = self.token.clone();
            self.next()?;
            let b = self.block_()?;
            bfinally = Some(mk(
                Kind::Finally,
                &[
                    (Prop::start, tv(&start)),
                    (Prop::body, vecv(&b)),
                    (Prop::end, self.prev_val()),
                ],
            ));
        }
        if bcatch.is_none() && bfinally.is_none() {
            return self.croak("Missing catch/finally blocks", None, None, None);
        }
        Ok(mk(
            Kind::Try,
            &[
                (Prop::body, nv(&body)),
                (Prop::bcatch, onv(&bcatch)),
                (Prop::bfinally, onv(&bfinally)),
            ],
        ))
    }

    /// var
    ///   vardef1 = 2,
    ///   vardef2 = 3;
    fn vardefs(&mut self, no_in: bool, kind: &str) -> PR<Vec<Node>> {
        let mut var_defs = Vec::new();
        loop {
            let sym_type = match kind {
                "var" => Some(Kind::SymbolVar),
                "const" => Some(Kind::SymbolConst),
                "let" => Some(Kind::SymbolLet),
                // "using" and "await using" (the callers pass nothing else)
                _ => Some(Kind::SymbolUsing),
            };
            let def_type = if kind == "using" || kind == "await using" {
                Kind::UsingDef
            } else {
                Kind::VarDef
            };
            let start = self.token.clone();
            let name = if self.isp("{") || self.isp("[") {
                self.binding_element(None, sym_type)?
            } else {
                self.symbol(sym_type.unwrap_or(Kind::SymbolFunarg))?
            };

            if name_of(&name).as_deref() == Some("import") {
                return self.croak("Unexpected token: import", None, None, None);
            }

            let value = if self.iso("=") {
                self.next()?;
                Some(self.expression(false, no_in)?)
            } else {
                None
            };

            if value.is_none()
                && !no_in
                && (kind == "const" || kind == "using" || kind == "await using")
            {
                return self.croak(
                    &format!("Missing initializer in {kind} declaration"),
                    None,
                    None,
                    None,
                );
            }

            let def = mk(
                def_type,
                &[
                    (Prop::start, tv(&start)),
                    (Prop::name, nv(&name)),
                    (Prop::value, onv(&value)),
                    (Prop::end, self.prev_val()),
                ],
            );
            var_defs.push(def);
            if !self.isp(",") {
                break;
            }
            self.next()?;
        }
        Ok(var_defs)
    }

    fn var_(&mut self, no_in: bool) -> PR<Node> {
        let start = self.prev_val();
        let definitions = self.vardefs(no_in, "var")?;
        Ok(mk(
            Kind::Var,
            &[
                (Prop::start, start),
                (Prop::definitions, vecv(&definitions)),
                (Prop::end, self.prev_val()),
            ],
        ))
    }

    fn let_(&mut self, no_in: bool) -> PR<Node> {
        let start = self.prev_val();
        let definitions = self.vardefs(no_in, "let")?;
        Ok(mk(
            Kind::Let,
            &[
                (Prop::start, start),
                (Prop::definitions, vecv(&definitions)),
                (Prop::end, self.prev_val()),
            ],
        ))
    }

    fn const_(&mut self, no_in: bool) -> PR<Node> {
        let start = self.prev_val();
        let definitions = self.vardefs(no_in, "const")?;
        Ok(mk(
            Kind::Const,
            &[
                (Prop::start, start),
                (Prop::definitions, vecv(&definitions)),
                (Prop::end, self.prev_val()),
            ],
        ))
    }

    fn using_(&mut self, no_in: bool) -> PR<Node> {
        let start = self.prev_val();
        let definitions = self.vardefs(no_in, "using")?;
        Ok(mk(
            Kind::Using,
            &[
                (Prop::start, start),
                (Prop::await_, Val::Bool(false)),
                (Prop::definitions, vecv(&definitions)),
                (Prop::end, self.prev_val()),
            ],
        ))
    }

    fn await_using_(&mut self, no_in: bool) -> PR<Node> {
        // Assumption: When await_using_ is called, only the `await` token has been consumed.
        let start = self.prev_val();
        self.next()?;
        let definitions = self.vardefs(no_in, "await using")?;
        Ok(mk(
            Kind::Using,
            &[
                (Prop::start, start),
                (Prop::await_, Val::Bool(true)),
                (Prop::definitions, vecv(&definitions)),
                (Prop::end, self.prev_val()),
            ],
        ))
    }

    fn new_(&mut self, allow_calls: bool) -> PR<Node> {
        let start = self.token.clone();
        self.expect_token("operator", Some("new"))?;
        if self.isp(".") {
            self.next()?;
            self.expect_token("name", Some("target"))?;
            let nt = mk(
                Kind::NewTarget,
                &[(Prop::start, tv(&start)), (Prop::end, self.prev_val())],
            );
            return self.subscripts(nt, allow_calls, false);
        }
        let newexp = self.expr_atom(false, false)?;
        let args = if self.isp("(") {
            self.next()?;
            self.expr_list(")", true, false)?
        } else {
            Vec::new()
        };
        let call = mk(
            Kind::New,
            &[
                (Prop::start, tv(&start)),
                (Prop::expression, nv(&newexp)),
                (Prop::args, vecv(&args)),
                (Prop::end, self.prev_val()),
            ],
        );
        self.annotate(&call);
        self.subscripts(call, allow_calls, false)
    }

    fn as_atom_node(&mut self) -> PR<Node> {
        let tok = self.token.clone();
        let ret: Option<Node>;
        match &*tok.ty {
            "name" => {
                ret = Some(self._make_symbol(Kind::SymbolRef));
            }
            "num" => {
                let v = tok.value.as_num().unwrap_or(f64::NAN);
                if v == f64::INFINITY {
                    // very large float values are parsed as Infinity
                    ret = Some(mk(
                        Kind::Infinity,
                        &[(Prop::start, tv(&tok)), (Prop::end, tv(&tok))],
                    ));
                } else {
                    ret = Some(mk(
                        Kind::Number,
                        &[
                            (Prop::start, tv(&tok)),
                            (Prop::end, tv(&tok)),
                            (Prop::value, tok.value.clone()),
                            (Prop::raw, Val::Str(self.input.latest_raw.clone())),
                        ],
                    ));
                }
            }
            "big_int" => {
                ret = Some(mk(
                    Kind::BigInt,
                    &[
                        (Prop::start, tv(&tok)),
                        (Prop::end, tv(&tok)),
                        (Prop::value, tok.value.clone()),
                        (Prop::raw, Val::Str(self.input.latest_raw.clone())),
                    ],
                ));
            }
            "string" => {
                let n = mk(
                    Kind::String,
                    &[
                        (Prop::start, tv(&tok)),
                        (Prop::end, tv(&tok)),
                        (Prop::value, tok.value.clone()),
                        (Prop::quote, Val::Str(tok.quote.borrow().clone())),
                    ],
                );
                self.annotate(&n);
                ret = Some(n);
            }
            "regexp" => {
                let v = tok.value.as_str().unwrap_or("").to_string();
                // tok.value.match(/^\/(.*)\/(\w*)$/)
                match match_regexp_literal(&v) {
                    Some((source, flags)) => {
                        ret = Some(mk(
                            Kind::RegExp,
                            &[
                                (Prop::start, tv(&tok)),
                                (Prop::end, tv(&tok)),
                                (
                                    Prop::value,
                                    Val::Regex(Rc::new((rcstr(&source), rcstr(&flags)))),
                                ),
                            ],
                        ));
                    }
                    None => {
                        return self.type_error("object null is not iterable (cannot read property Symbol(Symbol.iterator))");
                    }
                }
            }
            "atom" => {
                ret = match tok.value.as_str() {
                    Some("false") => Some(mk(
                        Kind::False,
                        &[(Prop::start, tv(&tok)), (Prop::end, tv(&tok))],
                    )),
                    Some("true") => Some(mk(
                        Kind::True,
                        &[(Prop::start, tv(&tok)), (Prop::end, tv(&tok))],
                    )),
                    Some("null") => Some(mk(
                        Kind::Null,
                        &[(Prop::start, tv(&tok)), (Prop::end, tv(&tok))],
                    )),
                    _ => None,
                };
            }
            _ => ret = None,
        }
        self.next()?;
        match ret {
            Some(r) => Ok(r),
            None => self.type_error("Cannot read properties of undefined"),
        }
    }

    fn to_fun_args(&mut self, ex: &Node, default_seen_above: Option<Node>) -> PR<Node> {
        if ex.is(Kind::Object) {
            let mut names = Vec::new();
            for prop in ex.nodes(Prop::properties) {
                names.push(self.to_fun_args(&prop, None)?);
            }
            let d = mk(
                Kind::Destructuring,
                &[
                    (Prop::start, ex.get(Prop::start)),
                    (Prop::end, ex.get(Prop::end)),
                    (Prop::is_array, Val::Bool(false)),
                    (Prop::names, vecv(&names)),
                ],
            );
            Ok(Self::insert_default(d, default_seen_above))
        } else if ex.is(Kind::ObjectKeyVal) {
            self.map_child(ex, Prop::value, |p, v| p.to_fun_args(v, None))?;
            Ok(Self::insert_default(ex.clone(), default_seen_above))
        } else if ex.is(Kind::Hole) {
            Ok(ex.clone())
        } else if ex.is(Kind::Destructuring) {
            let mut names = Vec::new();
            for n in ex.nodes(Prop::names) {
                names.push(self.to_fun_args(&n, None)?);
            }
            ex.set(Prop::names, vecv(&names));
            Ok(Self::insert_default(ex.clone(), default_seen_above))
        } else if ex.is(Kind::SymbolRef) {
            let s = mk(
                Kind::SymbolFunarg,
                &[
                    (Prop::name, ex.get(Prop::name)),
                    (Prop::start, ex.get(Prop::start)),
                    (Prop::end, ex.get(Prop::end)),
                ],
            );
            Ok(Self::insert_default(s, default_seen_above))
        } else if ex.is(Kind::Expansion) {
            self.map_child(ex, Prop::expression, |p, e| p.to_fun_args(e, None))?;
            Ok(Self::insert_default(ex.clone(), default_seen_above))
        } else if ex.is(Kind::Array) {
            let mut names = Vec::new();
            for e in ex.nodes(Prop::elements) {
                names.push(self.to_fun_args(&e, None)?);
            }
            let d = mk(
                Kind::Destructuring,
                &[
                    (Prop::start, ex.get(Prop::start)),
                    (Prop::end, ex.get(Prop::end)),
                    (Prop::is_array, Val::Bool(true)),
                    (Prop::names, vecv(&names)),
                ],
            );
            Ok(Self::insert_default(d, default_seen_above))
        } else if ex.is(Kind::Assign) {
            let left = ex.node(Prop::left);
            let right = ex.node(Prop::right);
            let inner = match left {
                Some(l) => self.to_fun_args(&l, right)?,
                None => return self.croak("Invalid function parameter", None, None, None),
            };
            Ok(Self::insert_default(inner, default_seen_above))
        } else if ex.is(Kind::DefaultAssign) {
            self.map_child(ex, Prop::left, |p, l| p.to_fun_args(l, None))?;
            Ok(ex.clone())
        } else {
            let t = self.start_of(Some(ex));
            self.croak(
                "Invalid function parameter",
                Some(t.line),
                Some(t.col),
                None,
            )
        }
    }

    /// `node[prop] = f(node[prop])` for a child the parser always sets.
    fn map_child(
        &mut self,
        node: &Node,
        prop: Prop,
        f: impl FnOnce(&mut Self, &Node) -> PR<Node>,
    ) -> PR<()> {
        if let Some(child) = node.node(prop) {
            let r = f(self, &child)?;
            node.set(prop, nv(&r));
        }
        Ok(())
    }

    fn insert_default(ex: Node, default_value: Option<Node>) -> Node {
        if let Some(dv) = default_value {
            return mk(
                Kind::DefaultAssign,
                &[
                    (Prop::start, ex.get(Prop::start)),
                    (Prop::left, nv(&ex)),
                    (Prop::operator, Val::str("=")),
                    (Prop::right, nv(&dv)),
                    (Prop::end, dv.get(Prop::end)),
                ],
            );
        }
        ex
    }

    fn expr_atom(&mut self, allow_calls: bool, allow_arrows: bool) -> PR<Node> {
        if self.iso("new") {
            return self.new_(allow_calls);
        }
        if self.isn("import") {
            return self.import_expr(allow_calls);
        }
        let start = self.token.clone();
        let mut async_: Option<Node> = None;
        if self.isn("async") {
            let peeked = self.peek()?;
            if peeked.value.as_str() != Some("[") && &*peeked.ty != "arrow" {
                async_ = Some(self.as_atom_node()?);
            }
        }
        if self.is_type("punc") {
            let v = self.token.value.as_str().unwrap_or("").to_string();
            match v.as_str() {
                "(" => {
                    if !(async_.is_some() && !allow_calls) {
                        let exprs = self.params_or_seq_(allow_arrows, async_.is_none())?;
                        if allow_arrows && self.is("arrow", Some("=>")) {
                            let mut args = Vec::new();
                            for e in &exprs {
                                args.push(self.to_fun_args(e, None)?);
                            }
                            return self.arrow_function(&start, args, async_.is_some());
                        }
                        let ex = match &async_ {
                            Some(a) => mk(
                                Kind::Call,
                                &[(Prop::expression, nv(a)), (Prop::args, vecv(&exprs))],
                            ),
                            None => self.to_expr_or_sequence(&start, &exprs)?,
                        };
                        if let Some(ex_start) = start_tok(&ex) {
                            let outer_comments_before = list_len(&start.comments_before);
                            self.outer_comments_before_counts.insert(
                                Rc::as_ptr(&start) as usize,
                                (start.clone(), outer_comments_before),
                            );
                            // ex.start.comments_before.unshift(...start.comments_before);
                            let src: Vec<Val> = list_items(&start.comments_before);
                            ex_start.comments_before.borrow().iter().for_each(|dst| {
                                dst.borrow_mut().splice(0..0, src.clone());
                            });
                            // start.comments_before = ex.start.comments_before;
                            let new_cb = ex_start.comments_before.borrow().clone();
                            *start.comments_before.borrow_mut() = new_cb;
                            if outer_comments_before == 0 && list_len(&start.comments_before) > 0 {
                                list_items(&start.comments_before)
                                    .into_iter()
                                    .take(1)
                                    .filter_map(|v| match v {
                                        Val::Token(c) if !c.nlb.get() => Some(c),
                                        _ => None,
                                    })
                                    .for_each(|comment| {
                                        comment.nlb.set(start.nlb.get());
                                        start.nlb.set(false);
                                    });
                            }
                            let new_ca = ex_start.comments_after.borrow().clone();
                            *start.comments_after.borrow_mut() = new_ca;
                        }
                        ex.set(Prop::start, tv(&start));
                        let end = self.prev_t();
                        if let Some(ex_end) = end_tok(&ex) {
                            // end.comments_before = ex.end.comments_before;
                            let ecb = ex_end.comments_before.borrow().clone();
                            *end.comments_before.borrow_mut() = ecb;
                            // ex.end.comments_after.push(...end.comments_after);
                            let add: Vec<Val> = list_items(&end.comments_after);
                            ex_end.comments_after.borrow().iter().for_each(|l| {
                                l.borrow_mut().extend(add.clone());
                            });
                            // end.comments_after = ex.end.comments_after;
                            let eca = ex_end.comments_after.borrow().clone();
                            *end.comments_after.borrow_mut() = eca;
                        }
                        ex.set(Prop::end, tv(&end));
                        if ex.is(Kind::Call) {
                            self.annotate(&ex);
                        }
                        return self.subscripts(ex, allow_calls, false);
                    }
                }
                "[" => {
                    let a = self.array_()?;
                    return self.subscripts(a, allow_calls, false);
                }
                "{" => {
                    let o = self.object_or_destructuring_()?;
                    return self.subscripts(o, allow_calls, false);
                }
                _ => {}
            }
            if async_.is_none() {
                return self.unexpected(None);
            }
        }
        if allow_arrows && self.is_type("name") && is_token(&self.peek()?, "arrow", None) {
            let param = mk(
                Kind::SymbolFunarg,
                &[
                    (Prop::name, self.token.value.clone()),
                    (Prop::start, tv(&start)),
                    (Prop::end, tv(&start)),
                ],
            );
            self.next()?;
            return self.arrow_function(&start, vec![param], async_.is_some());
        }
        if self.isk("function") {
            self.next()?;
            let func =
                self.function_(Kind::Function, Some(false), Some(async_.is_some()), false)?;
            func.set(Prop::start, tv(&start));
            func.set(Prop::end, self.prev_val());
            return self.subscripts(func, allow_calls, false);
        }
        if let Some(a) = async_ {
            return self.subscripts(a, allow_calls, false);
        }
        if self.isk("class") {
            self.next()?;
            let cls = self.class_(Kind::ClassExpression, false)?;
            cls.set(Prop::start, tv(&start));
            cls.set(Prop::end, self.prev_val());
            return self.subscripts(cls, allow_calls, false);
        }
        if self.is_type("template_head") {
            let t = self.template_string()?;
            return self.subscripts(t, allow_calls, false);
        }
        if is_atomic_start_token(&self.token.ty) {
            let a = self.as_atom_node()?;
            return self.subscripts(a, allow_calls, false);
        }
        self.unexpected(None)
    }

    fn template_string(&mut self) -> PR<Node> {
        let mut segments: Vec<Node> = Vec::new();
        let start = self.token.clone();

        segments.push(self.template_segment());

        while !self.token.template_end.get() {
            self.next()?;
            self.handle_regexp()?;
            segments.push(self.expression(true, false)?);

            segments.push(self.template_segment());
        }
        self.next()?;

        Ok(mk(
            Kind::TemplateString,
            &[
                (Prop::start, tv(&start)),
                (Prop::segments, vecv(&segments)),
                (Prop::end, tv(&self.token)),
            ],
        ))
    }

    fn template_segment(&self) -> Node {
        let raw = match &*self.token.raw.borrow() {
            Some(r) => Val::Str(r.clone()),
            None => Val::Undef,
        };
        mk(
            Kind::TemplateSegment,
            &[
                (Prop::start, tv(&self.token)),
                (Prop::raw, raw),
                (Prop::value, self.token.value.clone()),
                (Prop::end, tv(&self.token)),
            ],
        )
    }

    fn expr_list(
        &mut self,
        closing: &str,
        allow_trailing_comma: bool,
        allow_empty: bool,
    ) -> PR<Vec<Node>> {
        let mut first = true;
        let mut a = Vec::new();
        while !self.isp(closing) {
            if first {
                first = false;
            } else {
                self.expect(",")?;
            }
            if allow_trailing_comma && self.isp(closing) {
                break;
            }
            if self.isp(",") && allow_empty {
                a.push(mk(
                    Kind::Hole,
                    &[(Prop::start, tv(&self.token)), (Prop::end, tv(&self.token))],
                ));
            } else if self.is("expand", Some("...")) {
                self.next()?;
                let start = self.prev_val();
                let expression = self.expression(false, false)?;
                a.push(mk(
                    Kind::Expansion,
                    &[
                        (Prop::start, start),
                        (Prop::expression, nv(&expression)),
                        (Prop::end, tv(&self.token)),
                    ],
                ));
            } else {
                a.push(self.expression(false, false)?);
            }
        }
        self.next()?;
        Ok(a)
    }

    /// `embed_tokens(function() { expect("["); ... })`
    fn array_(&mut self) -> PR<Node> {
        let start = self.token.clone();
        self.expect("[")?;
        let strict = self.opts.strict;
        let elements = self.expr_list("]", !strict, true)?;
        Ok(mk(
            Kind::Array,
            &[
                (Prop::start, tv(&start)),
                (Prop::elements, vecv(&elements)),
                (Prop::end, self.prev_val()),
            ],
        ))
    }

    /// `embed_tokens(function object_or_destructuring_() { ... })`
    fn object_or_destructuring_(&mut self) -> PR<Node> {
        let start0 = self.token.clone();
        let mut first = true;
        let mut a: Vec<Node> = Vec::new();
        self.expect("{")?;
        while !self.isp("}") {
            if first {
                first = false;
            } else {
                self.expect(",")?;
            }
            if !self.opts.strict && self.isp("}") {
                // allow trailing comma
                break;
            }

            let start = self.token.clone();
            if &*start.ty == "expand" {
                self.next()?;
                let expression = self.expression(false, false)?;
                a.push(mk(
                    Kind::Expansion,
                    &[
                        (Prop::start, tv(&start)),
                        (Prop::expression, nv(&expression)),
                        (Prop::end, self.prev_val()),
                    ],
                ));
                continue;
            }
            if self.is_type("privatename") {
                return self.croak(
                    "private fields are not allowed in an object",
                    None,
                    None,
                    None,
                );
            }
            let name = self.as_property_name(false)?;
            let mut value: Node;

            // Check property and fetch value
            if !self.isp(":") {
                let concise = self.object_or_class_property(name.clone(), &start, false)?;
                if let Some(c) = concise {
                    a.push(c);
                    continue;
                }

                let p = self.prev_val();
                value = mk(
                    Kind::SymbolRef,
                    &[
                        (Prop::start, p.clone()),
                        (Prop::name, name.val()),
                        (Prop::end, p),
                    ],
                );
            } else if matches!(name, PName::Null) {
                let p = self.prev_t();
                return self.unexpected(Some(&p));
            } else {
                self.next()?; // `:` - see first condition
                value = self.expression(false, false)?;
            }

            // Check for default value and alter value accordingly if necessary
            if self.iso("=") {
                self.next()?;
                let right = self.expression(false, false)?;
                value = mk(
                    Kind::Assign,
                    &[
                        (Prop::start, tv(&start)),
                        (Prop::left, nv(&value)),
                        (Prop::operator, Val::str("=")),
                        (Prop::right, nv(&right)),
                        (Prop::logical, Val::Bool(false)),
                        (Prop::end, self.prev_val()),
                    ],
                );
            }

            // Create property
            let kv = mk(
                Kind::ObjectKeyVal,
                &[
                    (Prop::start, tv(&start)),
                    (Prop::quote, Val::Str(start.quote.borrow().clone())),
                    (Prop::key, name.val()),
                    (Prop::value, nv(&value)),
                    (Prop::end, self.prev_val()),
                ],
            );
            self.annotate(&kv);
            a.push(kv);
        }
        self.next()?;
        let o = mk(Kind::Object, &[(Prop::properties, vecv(&a))]);
        o.set(Prop::start, tv(&start0));
        o.set(Prop::end, self.prev_val());
        Ok(o)
    }

    fn class_(&mut self, kind_of_class: Kind, is_export_default: bool) -> PR<Node> {
        let mut kind_of_class = kind_of_class;
        let mut start: Option<Tok> = None;
        let mut class_name: Option<Node> = None;
        let mut extends_: Option<Node> = None;
        let mut properties: Vec<Node> = Vec::new();

        self.input.push_directives_stack(); // Push directive stack, but not scope stack
        self.input.add_directive("use strict");

        if &*self.token.ty == "name" && self.token.value.as_str() != Some("extends") {
            class_name = Some(self.symbol(if kind_of_class == Kind::DefClass {
                Kind::SymbolDefClass
            } else {
                Kind::SymbolClass
            })?);
        }

        if kind_of_class == Kind::DefClass && class_name.is_none() {
            if is_export_default {
                kind_of_class = Kind::ClassExpression;
            } else {
                return self.unexpected(None);
            }
        }

        if self.token.value.as_str() == Some("extends") {
            self.next()?;
            extends_ = Some(self.expression(true, false)?);
        }

        self.expect("{")?;
        // mark in class feild,
        let save_in_class = self.in_class;
        self.in_class = true;
        while self.isp(";") {
            self.next()?;
        } // Leading semicolons are okay in class bodies.
        while !self.isp("}") {
            let s = self.token.clone();
            start = Some(s.clone());
            let pn = self.as_property_name(true)?;
            let method = self.object_or_class_property(pn, &s, true)?;
            match method {
                None => return self.unexpected(None),
                Some(m) => properties.push(m),
            }

            while self.isp(";") {
                self.next()?;
            }
        }
        // mark in class feild,
        self.in_class = save_in_class;

        self.input.pop_directives_stack();

        self.next()?;

        Ok(mk(
            kind_of_class,
            &[
                (Prop::start, start.as_ref().map_or(Val::Undef, tv)),
                (Prop::name, class_name.as_ref().map_or(Val::Undef, nv)),
                (Prop::extends_, extends_.as_ref().map_or(Val::Undef, nv)),
                (Prop::properties, vecv(&properties)),
                (Prop::end, self.prev_val()),
            ],
        ))
    }

    fn get_symbol_ast(&self, name: &PName, start: &Tok, symbol_class: Kind) -> PR<Node> {
        match name {
            PName::Str(s) => {
                let p = self.prev_val();
                Ok(mk(
                    symbol_class,
                    &[
                        (Prop::start, tv(start)),
                        (Prop::name, Val::Str(s.clone())),
                        (Prop::end, p),
                    ],
                ))
            }
            PName::Null => self.unexpected(None),
            PName::Node(n) => Ok(n.clone()),
        }
    }

    fn object_or_class_property(
        &mut self,
        name: PName,
        start: &Tok,
        is_class: bool,
    ) -> PR<Option<Node>> {
        let mut name = name;
        let mut is_private = self.prev_is("privatename");

        let mut is_async = false;
        let mut is_static = false;
        let mut is_generator = false;
        let mut accessor_type: Option<Rc<str>> = None;

        // `public`/`private`/`protected` and `readonly` are TypeScript: with it off nothing is eaten.
        if is_class && name.is("static") && self.is_not_method_start(is_private) {
            if let Some(sb) = self.class_static_block()? {
                return Ok(Some(sb));
            }
            is_static = true;
            name = self.as_property_name(true)?;
        }
        if name.is("async") && self.is_not_method_start(is_private) {
            is_async = true;
            name = self.as_property_name(false)?;
        }
        if self
            .prev
            .as_ref()
            .is_some_and(|p| &*p.ty == "operator" && p.value.as_str() == Some("*"))
        {
            is_generator = true;
            name = self.as_property_name(false)?;
        }
        if (name.is("get") || name.is("set")) && self.is_not_method_start(is_private) {
            if let PName::Str(s) = &name {
                accessor_type = Some(s.clone());
            }
            name = self.as_property_name(false)?;
        }
        if !is_private && self.prev_is("privatename") {
            is_private = true;
        }

        let property_token = self.prev_t();

        if let Some(acc) = accessor_type {
            let key = self.get_symbol_ast(&name, start, Kind::SymbolMethod)?;
            let accessor = self.function_(Kind::Accessor, None, None, false)?;
            let node = if !is_private {
                let accessor_class = if &*acc == "get" {
                    Kind::ObjectGetter
                } else {
                    Kind::ObjectSetter
                };
                let quote = if key.is(Kind::SymbolMethod) {
                    Val::Str(property_token.quote.borrow().clone())
                } else {
                    Val::Undef
                };
                mk(
                    accessor_class,
                    &[
                        (Prop::start, tv(start)),
                        (Prop::static_, Val::Bool(is_static)),
                        (Prop::key, nv(&key)),
                        (Prop::quote, quote),
                        (Prop::value, nv(&accessor)),
                        (Prop::end, self.prev_val()),
                    ],
                )
            } else {
                let accessor_class = if &*acc == "get" {
                    Kind::PrivateGetter
                } else {
                    Kind::PrivateSetter
                };
                mk(
                    accessor_class,
                    &[
                        (Prop::start, tv(start)),
                        (Prop::static_, Val::Bool(is_static)),
                        (Prop::key, nv(&key)),
                        (Prop::value, nv(&accessor)),
                        (Prop::end, self.prev_val()),
                    ],
                )
            };
            self.annotate(&node);
            return Ok(Some(node));
        }

        if self.isp("(") {
            let key = self.get_symbol_ast(&name, start, Kind::SymbolMethod)?;

            let variant = if is_private {
                Kind::PrivateMethod
            } else {
                Kind::ConciseMethod
            };

            let accessor =
                self.function_(Kind::Accessor, Some(is_generator), Some(is_async), false)?;
            let quote = if key.is(Kind::SymbolMethod) {
                Val::Str(property_token.quote.borrow().clone())
            } else {
                Val::Undef
            };
            let node = mk(
                variant,
                &[
                    (Prop::start, tv(start)),
                    (Prop::static_, Val::Bool(is_static)),
                    (Prop::key, nv(&key)),
                    (Prop::quote, quote),
                    (Prop::value, nv(&accessor)),
                    (Prop::end, self.prev_val()),
                ],
            );
            self.annotate(&node);
            return Ok(Some(node));
        }

        if is_class {
            let symbol_variant = if is_private {
                Kind::SymbolPrivateProperty
            } else {
                Kind::SymbolClassProperty
            };
            let property_variant = if is_private {
                Kind::ClassPrivateProperty
            } else {
                Kind::ClassProperty
            };

            let key = self.get_symbol_ast(&name, start, symbol_variant)?;
            let quote = if key.is(Kind::SymbolClassProperty) {
                Val::Str(property_token.quote.borrow().clone())
            } else {
                Val::Undef
            };
            if self.iso("=") {
                self.next()?;
                let value = self.expression(false, false)?;
                let node = mk(
                    property_variant,
                    &[
                        (Prop::start, tv(start)),
                        (Prop::static_, Val::Bool(is_static)),
                        (Prop::quote, quote),
                        (Prop::key, nv(&key)),
                        (Prop::value, nv(&value)),
                        (Prop::end, self.prev_val()),
                    ],
                );
                self.annotate(&node);
                return Ok(Some(node));
            } else if self.is_type("name")
                || self.is_type("privatename")
                || self.isp("[")
                || self.iso("*")
                || self.isp(";")
                || self.isp("}")
                || self.is_type("string")
                || self.is_type("num")
                || self.is_type("big_int")
            {
                let node = mk(
                    property_variant,
                    &[
                        (Prop::start, tv(start)),
                        (Prop::static_, Val::Bool(is_static)),
                        (Prop::quote, quote),
                        (Prop::key, nv(&key)),
                        (Prop::end, self.prev_val()),
                    ],
                );
                self.annotate(&node);
                return Ok(Some(node));
            }
        }
        Ok(None)
    }

    fn is_not_method_start(&self, is_private: bool) -> bool {
        !self.isp("(")
            && !self.isp(",")
            && !self.isp("}")
            && !self.isp(";")
            && !self.iso("=")
            && !is_private
    }

    fn class_static_block(&mut self) -> PR<Option<Node>> {
        if !self.isp("{") {
            return Ok(None);
        }

        let start = self.token.clone();
        let mut body = Vec::new();

        self.next()?;

        while !self.isp("}") {
            let before = self.token.clone();
            body.push(self.statement(false, false, false)?);
            self.check_progress(&before)?;
        }

        self.next()?;

        Ok(Some(mk(
            Kind::ClassStaticBlock,
            &[
                (Prop::start, tv(&start)),
                (Prop::body, vecv(&body)),
                (Prop::end, self.prev_val()),
            ],
        )))
    }

    fn maybe_import_attributes(&mut self) -> PR<Option<Node>> {
        if (self.isk("with") || self.isn("assert")) && !Self::has_newline_before(&self.token) {
            self.next()?;
            return Ok(Some(self.object_or_destructuring_()?));
        }
        Ok(None)
    }

    fn import_statement(&mut self) -> PR<Node> {
        let start = self.prev_val();

        // import source x from "..."
        // import defer * as x from "..."
        let mut phase = Val::Null;
        if self.isn("source") || self.isn("defer") {
            let peeked = self.peek()?;
            if !is_token(&peeked, "name", Some("from")) && !is_token(&peeked, "punc", Some(",")) {
                phase = self.token.value.clone();
                self.next()?;
            }
        }

        let mut imported_name: Option<Node> = None;
        if self.is_type("name") {
            imported_name = Some(self.symbol(Kind::SymbolImport)?);
        }

        if self.isp(",") {
            self.next()?;
        }

        let imported_names = self.map_names(true)?;

        if imported_names.is_some() || imported_name.is_some() {
            self.expect_token("name", Some("from"))?;
        }
        let mod_str = self.token.clone(); // expect_token("string");
        if &*mod_str.ty != "string" {
            return self.unexpected(None);
        }
        self.next()?;

        let attributes = self.maybe_import_attributes()?;

        let module_name = mk(
            Kind::String,
            &[
                (Prop::start, tv(&mod_str)),
                (Prop::value, mod_str.value.clone()),
                (Prop::quote, Val::Str(mod_str.quote.borrow().clone())),
                (Prop::end, tv(&mod_str)),
            ],
        );
        Ok(mk(
            Kind::Import,
            &[
                (Prop::start, start),
                (
                    Prop::imported_name,
                    imported_name.as_ref().map_or(Val::Undef, nv),
                ),
                (
                    Prop::imported_names,
                    imported_names.as_ref().map_or(Val::Undef, |v| vecv(v)),
                ),
                (Prop::module_name, nv(&module_name)),
                (Prop::attributes, onv(&attributes)),
                (Prop::phase, phase),
                (Prop::end, tv(&self.token)),
            ],
        ))
    }

    //   import()
    //   import.source("module")
    //   import.defer("module")
    //   import.meta
    fn import_expr(&mut self, allow_calls: bool) -> PR<Node> {
        let start = self.token.clone();
        self.expect_token("name", Some("import"))?;
        if self.isp("(") {
            self.next()?;
            let args = self.expr_list(")", false, false)?;
            let n = mk(
                Kind::DynamicImport,
                &[
                    (Prop::start, tv(&start)),
                    (Prop::args, vecv(&args)),
                    (Prop::phase, Val::Null),
                    (Prop::end, self.prev_val()),
                ],
            );
            return self.subscripts(n, allow_calls, false);
        }
        self.expect_token("punc", Some("."))?;
        if self.isn("source") || self.isn("defer") {
            let phase = self.token.value.clone();
            self.next()?;
            if !self.isp("(") {
                return self.croak(
                    &format!(
                        "'import.{}' can only be used in a dynamic import",
                        val_to_js_string(&phase)
                    ),
                    None,
                    None,
                    None,
                );
            }
            self.next()?;
            let args = self.expr_list(")", false, false)?;
            let n = mk(
                Kind::DynamicImport,
                &[
                    (Prop::start, tv(&start)),
                    (Prop::phase, phase),
                    (Prop::args, vecv(&args)),
                    (Prop::end, self.prev_val()),
                ],
            );
            return self.subscripts(n, allow_calls, false);
        }
        self.expect_token("name", Some("meta"))?;
        let n = mk(
            Kind::ImportMeta,
            &[(Prop::start, tv(&start)), (Prop::end, self.prev_val())],
        );
        self.subscripts(n, allow_calls, false)
    }

    fn map_name(&mut self, is_import: bool) -> PR<Node> {
        let foreign_type = if is_import {
            Kind::SymbolImportForeign
        } else {
            Kind::SymbolExportForeign
        };
        let ty = if is_import {
            Kind::SymbolImport
        } else {
            Kind::SymbolExport
        };
        let start = self.token.clone();
        let mut foreign_name: Option<Node> = None;
        let mut name: Option<Node> = None;

        let sq = Val::Str(start.quote.borrow().clone());
        if is_import {
            foreign_name = Some(self.map_name_make_symbol(foreign_type, &sq)?);
        } else {
            name = Some(self.map_name_make_symbol(ty, &sq)?);
        }
        if self.isn("as") {
            self.next()?; // The "as" word
            if is_import {
                name = Some(self.map_name_make_symbol(ty, &Val::Str(rcstr("")))?);
            } else {
                let q = Val::Str(self.token.quote.borrow().clone());
                foreign_name = Some(self.map_name_make_symbol(foreign_type, &q)?);
            }
        } else if is_import {
            name = foreign_name.as_ref().map(|f| mk_from(ty, f));
        } else {
            foreign_name = name.as_ref().map(|n| mk_from(foreign_type, n));
        }

        Ok(mk(
            Kind::NameMapping,
            &[
                (Prop::start, tv(&start)),
                (
                    Prop::foreign_name,
                    foreign_name.as_ref().map_or(Val::Undef, nv),
                ),
                (Prop::name, name.as_ref().map_or(Val::Undef, nv)),
                (Prop::end, self.prev_val()),
            ],
        ))
    }

    fn map_name_make_symbol(&mut self, ty: Kind, quote: &Val) -> PR<Node> {
        let name = self.as_property_name(false)?;
        let q = match quote {
            Val::Str(s) if s.is_empty() => Val::Undef,
            other => other.clone(),
        };
        let p = self.prev_val();
        Ok(mk(
            ty,
            &[
                (Prop::name, name.val()),
                (Prop::quote, q),
                (Prop::start, p.clone()),
                (Prop::end, p),
            ],
        ))
    }

    fn map_name_asterisk(
        &mut self,
        is_import: bool,
        import_or_export_foreign_name: Option<Node>,
    ) -> Node {
        let foreign_type = if is_import {
            Kind::SymbolImportForeign
        } else {
            Kind::SymbolExportForeign
        };
        let ty = if is_import {
            Kind::SymbolImport
        } else {
            Kind::SymbolExport
        };
        let start = self.token.clone();
        let end = self.prev_val();
        let mut name: Option<Node> = None;
        let mut foreign_name: Option<Node> = None;

        if is_import {
            name = import_or_export_foreign_name;
        } else {
            foreign_name = import_or_export_foreign_name;
        }

        let name = name.unwrap_or_else(|| {
            mk(
                ty,
                &[
                    (Prop::start, tv(&start)),
                    (Prop::name, Val::str("*")),
                    (Prop::end, end.clone()),
                ],
            )
        });
        let foreign_name = foreign_name.unwrap_or_else(|| {
            mk(
                foreign_type,
                &[
                    (Prop::start, tv(&start)),
                    (Prop::name, Val::str("*")),
                    (Prop::end, end.clone()),
                ],
            )
        });

        mk(
            Kind::NameMapping,
            &[
                (Prop::start, tv(&start)),
                (Prop::foreign_name, nv(&foreign_name)),
                (Prop::name, nv(&name)),
                (Prop::end, end),
            ],
        )
    }

    fn map_names(&mut self, is_import: bool) -> PR<Option<Vec<Node>>> {
        let mut names: Option<Vec<Node>> = None;
        if self.isp("{") {
            self.next()?;
            let mut v = Vec::new();
            while !self.isp("}") {
                v.push(self.map_name(is_import)?);
                if !self.isp("}") {
                    self.expect_token("punc", Some(","))?;
                }
            }
            self.next()?;
            names = Some(v);
        } else if self.iso("*") {
            let mut name: Option<Node> = None;
            self.next()?;
            if self.isn("as") {
                self.next()?; // The "as" word
                name = if is_import {
                    Some(self.symbol(Kind::SymbolImport)?)
                } else {
                    Some(self.as_symbol_or_string(Kind::SymbolExportForeign)?)
                };
            }
            names = Some(vec![self.map_name_asterisk(is_import, name)]);
        }
        Ok(names)
    }

    fn export_statement(&mut self) -> PR<Node> {
        let start = self.token.clone();
        let mut is_default: Option<bool> = None;

        if self.isn("type") || self.isn("interface") {
            // typescript_export_type_statement() reads nothing when TypeScript is off
            return Ok(mk(
                Kind::EmptyStatement,
                &[(Prop::start, tv(&start)), (Prop::end, self.prev_val())],
            ));
        }

        if self.isk("default") {
            is_default = Some(true);
            self.next()?;
        } else if let Some(exported_names) = self.map_names(false)? {
            if self.isn("from") {
                self.next()?;

                let mod_str = self.token.clone();
                if &*mod_str.ty != "string" {
                    return self.unexpected(None);
                }
                self.next()?;

                let attributes = self.maybe_import_attributes()?;

                let module_name = mk(
                    Kind::String,
                    &[
                        (Prop::start, tv(&mod_str)),
                        (Prop::value, mod_str.value.clone()),
                        (Prop::quote, Val::Str(mod_str.quote.borrow().clone())),
                        (Prop::end, tv(&mod_str)),
                    ],
                );
                return Ok(mk(
                    Kind::Export,
                    &[
                        (Prop::start, tv(&start)),
                        (Prop::is_default, bv(is_default)),
                        (Prop::exported_names, vecv(&exported_names)),
                        (Prop::module_name, nv(&module_name)),
                        (Prop::end, self.prev_val()),
                        (Prop::attributes, onv(&attributes)),
                    ],
                ));
            } else {
                return Ok(mk(
                    Kind::Export,
                    &[
                        (Prop::start, tv(&start)),
                        (Prop::is_default, bv(is_default)),
                        (Prop::exported_names, vecv(&exported_names)),
                        (Prop::end, self.prev_val()),
                    ],
                ));
            }
        }

        let mut exported_value: Option<Node> = None;
        let mut exported_definition: Option<Node> = None;
        if self.isp("{")
            || (is_default.is_some()
                && (self.isk("class") || self.isk("function"))
                && is_token(&self.peek()?, "punc", None))
        {
            exported_value = Some(self.expression(false, false)?);
            self.semicolon(false)?;
        } else {
            let node = self.statement(is_default.is_some(), false, false)?;
            if node.is(Kind::Definitions) && is_default.is_some() {
                // `unexpected(node.start)`: no start means the current token
                return self.unexpected(start_tok(&node).as_ref());
            } else if node.is(Kind::Definitions) || node.is(Kind::Defun) || node.is(Kind::DefClass)
            {
                exported_definition = Some(node);
            } else if node.is(Kind::ClassExpression) || node.is(Kind::Function) {
                exported_value = Some(node);
            } else if node.is(Kind::SimpleStatement) {
                exported_value = node.node(Prop::body);
            } else {
                // `unexpected(node.start)`: no start means the current token
                return self.unexpected(start_tok(&node).as_ref());
            }
        }

        Ok(mk(
            Kind::Export,
            &[
                (Prop::start, tv(&start)),
                (Prop::is_default, bv(is_default)),
                (
                    Prop::exported_value,
                    exported_value.as_ref().map_or(Val::Undef, nv),
                ),
                (
                    Prop::exported_definition,
                    exported_definition.as_ref().map_or(Val::Undef, nv),
                ),
                (Prop::end, self.prev_val()),
                (Prop::attributes, Val::Null),
            ],
        ))
    }

    fn as_property_name(&mut self, _typescript_class_index_notation: bool) -> PR<PName> {
        let tmp = self.token.clone();
        match &*tmp.ty {
            "punc" => {
                if tmp.value.as_str() == Some("[") {
                    self.next()?;
                    let ex = self.expression(false, false)?;
                    self.expect("]")?;
                    Ok(PName::Node(ex))
                } else {
                    self.unexpected(Some(&tmp))
                }
            }
            "operator" => {
                let v = tmp.value.as_str().unwrap_or("");
                if v == "*" {
                    self.next()?;
                    return Ok(PName::Null);
                }
                if !["delete", "in", "instanceof", "new", "typeof", "void"].contains(&v) {
                    return self.unexpected(Some(&tmp));
                }
                self.next()?;
                Ok(PName::Str(rcstr(v)))
            }
            "name" | "privatename" | "string" | "keyword" | "atom" => {
                self.next()?;
                Ok(PName::Str(rcstr(&val_to_js_string(&tmp.value))))
            }
            "num" | "big_int" => {
                self.next()?;
                Ok(PName::Str(rcstr(&val_to_js_string(&tmp.value))))
            }
            _ => self.unexpected(Some(&tmp)),
        }
    }

    fn as_name(&mut self) -> PR<Rc<str>> {
        let tmp = self.token.clone();
        if &*tmp.ty != "name" && &*tmp.ty != "privatename" {
            return self.unexpected(None);
        }
        self.next()?;
        Ok(rcstr(&val_to_js_string(&tmp.value)))
    }

    fn _make_symbol(&self, ty: Kind) -> Node {
        let name = val_to_js_string(&self.token.value);
        let kind = if name == "this" {
            Kind::This
        } else if name == "super" {
            Kind::Super
        } else {
            ty
        };
        mk(
            kind,
            &[
                (Prop::name, Val::str(&name)),
                (Prop::start, tv(&self.token)),
                (Prop::end, tv(&self.token)),
            ],
        )
    }

    fn _verify_symbol(&self, sym: &Node) -> PR<()> {
        let name = sym.str(Prop::name);
        let name = name.as_deref();
        if self.is_in_generator() && name == Some("yield") {
            return self.token_error(
                &self.start_of(Some(sym)),
                "Yield cannot be used as identifier inside generators",
            );
        }
        if self.input.has_directive("use strict") {
            if name == Some("yield") {
                return self.token_error(
                    &self.start_of(Some(sym)),
                    "Unexpected yield identifier inside strict mode",
                );
            }
            if sym.is(Kind::SymbolDeclaration)
                && (name == Some("arguments") || name == Some("eval"))
            {
                return self.token_error(
                    &self.start_of(Some(sym)),
                    &format!("Unexpected {} in strict mode", name.unwrap_or("")),
                );
            }
        }
        Ok(())
    }

    /// `as_symbol(type)`
    fn symbol(&mut self, ty: Kind) -> PR<Node> {
        if !self.is_type("name") {
            return self.croak("Name expected", None, None, None);
        }
        let sym = self._make_symbol(ty);
        self._verify_symbol(&sym)?;
        self.next()?;
        Ok(sym)
    }

    /// `as_symbol(type, true)`
    fn as_symbol_noerror(&mut self, ty: Kind) -> PR<Option<Node>> {
        if !self.is_type("name") {
            return Ok(None);
        }
        Ok(Some(self.symbol(ty)?))
    }

    fn as_symbol_or_string(&mut self, ty: Kind) -> PR<Node> {
        if !self.is_type("name") {
            if !self.is_type("string") {
                return self.croak("Name or string expected", None, None, None);
            }
            let tok = self.token.clone();
            let ret = mk(
                ty,
                &[
                    (Prop::start, tv(&tok)),
                    (Prop::end, tv(&tok)),
                    (Prop::name, tok.value.clone()),
                    (Prop::quote, Val::Str(tok.quote.borrow().clone())),
                ],
            );
            self.next()?;
            return Ok(ret);
        }
        let sym = self._make_symbol(ty);
        self._verify_symbol(&sym)?;
        self.next()?;
        Ok(sym)
    }

    /// Annotate AST_Call, AST_Lambda or AST_New with the special comments
    fn annotate(&self, node: &Node) {
        let Some(before_token) = start_tok(node) else {
            return;
        };
        let comments = list_items(&before_token.comments_before);
        let comments_outside_parens = self
            .outer_comments_before_counts
            .get(&(Rc::as_ptr(&before_token) as usize))
            .map(|(_, c)| *c);
        let mut i = comments_outside_parens.unwrap_or(comments.len());
        while i > 0 {
            i -= 1;
            let Some(Val::Token(comment)) = comments.get(i) else {
                continue;
            };
            let v = val_to_js_string(&comment.value);
            if has_marker(&v, "") {
                if has_marker(&v, "PURE__") {
                    set_annotation(node, ANN_PURE);
                    break;
                }
                if has_marker(&v, "INLINE__") {
                    set_annotation(node, ANN_INLINE);
                    break;
                }
                if has_marker(&v, "NOINLINE__") {
                    set_annotation(node, ANN_NOINLINE);
                    break;
                }
                if has_marker(&v, "KEY__") {
                    set_annotation(node, ANN_KEY);
                    break;
                }
                if has_marker(&v, "MANGLE_PROP__") {
                    set_annotation(node, ANN_MANGLEPROP);
                    break;
                }
            }
        }
    }

    fn subscripts(&mut self, expr: Node, allow_calls: bool, is_chain: bool) -> PR<Node> {
        self.enter()?;
        let r = self.subscripts_inner(expr, allow_calls, is_chain);
        self.leave();
        r
    }

    fn subscripts_inner(&mut self, expr: Node, allow_calls: bool, is_chain: bool) -> PR<Node> {
        let start = expr.get(Prop::start);
        if self.isp(".") {
            self.next()?;
            if self.is_type("privatename") && !self.in_class {
                return self.croak(
                    "Private field must be used in an enclosing class",
                    None,
                    None,
                    None,
                );
            }
            let variant = if self.is_type("privatename") {
                Kind::DotHash
            } else {
                Kind::Dot
            };
            let property = self.as_name()?;
            let d = mk(
                variant,
                &[
                    (Prop::start, start),
                    (Prop::expression, nv(&expr)),
                    (Prop::optional, Val::Bool(false)),
                    (Prop::property, Val::Str(property)),
                    (Prop::end, self.prev_val()),
                ],
            );
            let r = self.subscripts(d, allow_calls, is_chain)?;
            self.annotate(&r);
            return Ok(r);
        }
        if self.isp("[") {
            self.next()?;
            let prop = self.expression(true, false)?;
            self.expect("]")?;
            let s = mk(
                Kind::Sub,
                &[
                    (Prop::start, start),
                    (Prop::expression, nv(&expr)),
                    (Prop::optional, Val::Bool(false)),
                    (Prop::property, nv(&prop)),
                    (Prop::end, self.prev_val()),
                ],
            );
            let r = self.subscripts(s, allow_calls, is_chain)?;
            self.annotate(&r);
            return Ok(r);
        }
        if allow_calls && self.isp("(") {
            self.next()?;
            let args = self.call_args()?;
            let call = mk(
                Kind::Call,
                &[
                    (Prop::start, start),
                    (Prop::expression, nv(&expr)),
                    (Prop::optional, Val::Bool(false)),
                    (Prop::args, vecv(&args)),
                    (Prop::end, self.prev_val()),
                ],
            );
            self.annotate(&call);
            return self.subscripts(call, true, is_chain);
        }

        // Optional chain
        if self.isp("?.") {
            self.next()?;

            let chain_contents: Option<Node>;

            if allow_calls && self.isp("(") {
                self.next()?;

                let args = self.call_args()?;
                let call = mk(
                    Kind::Call,
                    &[
                        (Prop::start, start.clone()),
                        (Prop::optional, Val::Bool(true)),
                        (Prop::expression, nv(&expr)),
                        (Prop::args, vecv(&args)),
                        (Prop::end, self.prev_val()),
                    ],
                );
                self.annotate(&call);

                chain_contents = Some(self.subscripts(call, true, true)?);
            } else if self.is_type("name") || self.is_type("privatename") {
                if self.is_type("privatename") && !self.in_class {
                    return self.croak(
                        "Private field must be used in an enclosing class",
                        None,
                        None,
                        None,
                    );
                }
                let variant = if self.is_type("privatename") {
                    Kind::DotHash
                } else {
                    Kind::Dot
                };
                let property = self.as_name()?;
                let d = mk(
                    variant,
                    &[
                        (Prop::start, start.clone()),
                        (Prop::expression, nv(&expr)),
                        (Prop::optional, Val::Bool(true)),
                        (Prop::property, Val::Str(property)),
                        (Prop::end, self.prev_val()),
                    ],
                );
                let r = self.subscripts(d, allow_calls, true)?;
                self.annotate(&r);
                chain_contents = Some(r);
            } else if self.isp("[") {
                self.next()?;
                let property = self.expression(true, false)?;
                self.expect("]")?;
                let s = mk(
                    Kind::Sub,
                    &[
                        (Prop::start, start.clone()),
                        (Prop::expression, nv(&expr)),
                        (Prop::optional, Val::Bool(true)),
                        (Prop::property, nv(&property)),
                        (Prop::end, self.prev_val()),
                    ],
                );
                let r = self.subscripts(s, allow_calls, true)?;
                self.annotate(&r);
                chain_contents = Some(r);
            } else {
                chain_contents = None;
            }

            let Some(chain_contents) = chain_contents else {
                return self.unexpected(None);
            };

            if chain_contents.is(Kind::Chain) {
                return Ok(chain_contents);
            }

            return Ok(mk(
                Kind::Chain,
                &[
                    (Prop::start, start),
                    (Prop::expression, nv(&chain_contents)),
                    (Prop::end, self.prev_val()),
                ],
            ));
        }

        if self.is_type("template_head") {
            if is_chain {
                // a?.b`c` is a syntax error
                return self.unexpected(None);
            }

            let ts = self.template_string()?;
            let p = mk(
                Kind::PrefixedTemplateString,
                &[
                    (Prop::start, start),
                    (Prop::prefix, nv(&expr)),
                    (Prop::template_string, nv(&ts)),
                    (Prop::end, self.prev_val()),
                ],
            );
            return self.subscripts(p, allow_calls, false);
        }
        Ok(expr)
    }

    fn call_args(&mut self) -> PR<Vec<Node>> {
        let mut args = Vec::new();
        while !self.isp(")") {
            if self.is("expand", Some("...")) {
                self.next()?;
                let start = self.prev_val();
                let expression = self.expression(false, false)?;
                args.push(mk(
                    Kind::Expansion,
                    &[
                        (Prop::start, start),
                        (Prop::expression, nv(&expression)),
                        (Prop::end, self.prev_val()),
                    ],
                ));
            } else {
                args.push(self.expression(false, false)?);
            }
            if !self.isp(")") {
                self.expect(",")?;
            }
        }
        self.next()?;
        Ok(args)
    }

    fn maybe_unary(&mut self, allow_calls: bool, allow_arrows: bool) -> PR<Node> {
        self.enter()?;
        let r = self.maybe_unary_inner(allow_calls, allow_arrows);
        self.leave();
        r
    }

    fn maybe_unary_inner(&mut self, allow_calls: bool, allow_arrows: bool) -> PR<Node> {
        let start = self.token.clone();
        if &*start.ty == "name" && start.value.as_str() == Some("await") && self.can_await() {
            self.next()?;
            return self._await_expression();
        }
        if self.is_type("operator") && is_unary_prefix(start.value.as_str().unwrap_or("")) {
            self.next()?;
            self.handle_regexp()?;
            let operand = self.maybe_unary(allow_calls, false)?;
            let ex = self.make_unary(Kind::UnaryPrefix, &start, operand)?;
            ex.set(Prop::start, tv(&start));
            ex.set(Prop::end, self.prev_val());
            return Ok(ex);
        }
        let mut val = self.expr_atom(allow_calls, allow_arrows)?;
        while self.is_type("operator")
            && is_unary_postfix(self.token.value.as_str().unwrap_or(""))
            && !Self::has_newline_before(&self.token)
        {
            if val.is(Kind::Arrow) {
                return self.unexpected(None);
            }
            let t = self.token.clone();
            val = self.make_unary(Kind::UnaryPostfix, &t, val)?;
            val.set(Prop::start, tv(&start));
            val.set(Prop::end, tv(&self.token));
            self.next()?;
        }
        Ok(val)
    }

    fn make_unary(&self, ctor: Kind, token: &Tok, expr: Node) -> PR<Node> {
        let op = val_to_js_string(&token.value);
        match op.as_str() {
            "++" | "--" => {
                if !Self::is_assignable(&expr) {
                    return self.croak(
                        &format!("Invalid use of {op} operator"),
                        Some(token.line),
                        Some(token.col),
                        Some(token.pos),
                    );
                }
            }
            "delete" => {
                if expr.is(Kind::SymbolRef) && self.input.has_directive("use strict") {
                    let t = self.start_of(Some(&expr));
                    return self.croak(
                        "Calling delete on expression not allowed in strict mode",
                        Some(t.line),
                        Some(t.col),
                        Some(t.pos),
                    );
                }
            }
            _ => {}
        }
        Ok(mk(
            ctor,
            &[
                (Prop::operator, Val::str(&op)),
                (Prop::expression, nv(&expr)),
            ],
        ))
    }

    fn expr_op(&mut self, left: Node, min_prec: i32, no_in: bool) -> PR<Node> {
        let mut left = left;
        // the JavaScript recurses on `expr_op(new AST_Binary(...), min_prec, no_in)`: a loop here
        loop {
            let mut op: Option<String> = if self.is_type("operator") {
                Some(val_to_js_string(&self.token.value))
            } else {
                None
            };
            if op.as_deref() == Some("in") && no_in {
                op = None;
            }
            if op.as_deref() == Some("**")
                && left.is(Kind::UnaryPrefix)
                /* unary token in front not allowed - parenthesis required */
                && !start_tok(&left).is_some_and(|t| is_token(&t, "punc", Some("(")))
                && left.str(Prop::operator).as_deref() != Some("--")
                && left.str(Prop::operator).as_deref() != Some("++")
            {
                return self.unexpected(start_tok(&left).as_ref());
            }
            let prec = op.as_deref().and_then(precedence);
            match (&op, prec) {
                (Some(op), Some(prec)) if prec > min_prec || (op == "**" && min_prec == prec) => {
                    self.next()?;
                    let right = self.expr_ops(no_in, prec, true, false)?;
                    left = mk(
                        Kind::Binary,
                        &[
                            (Prop::start, left.get(Prop::start)),
                            (Prop::left, nv(&left)),
                            (Prop::operator, Val::str(op)),
                            (Prop::right, nv(&right)),
                            (Prop::end, right.get(Prop::end)),
                        ],
                    );
                }
                _ => return Ok(left),
            }
        }
    }

    fn expr_ops(
        &mut self,
        no_in: bool,
        min_prec: i32,
        allow_calls: bool,
        allow_arrows: bool,
    ) -> PR<Node> {
        // maybe_unary won't return us a AST_SymbolPrivateProperty
        let prec_in = precedence("in").unwrap_or(0);
        if !no_in && min_prec < prec_in && self.is_type("privatename") {
            if !self.in_class {
                return self.croak(
                    "Private field must be used in an enclosing class",
                    None,
                    None,
                    None,
                );
            }

            let start = self.token.clone();
            let key = mk(
                Kind::SymbolPrivateProperty,
                &[
                    (Prop::start, tv(&start)),
                    (Prop::name, start.value.clone()),
                    (Prop::end, tv(&start)),
                ],
            );
            self.next()?;
            self.expect_token("operator", Some("in"))?;

            let value = self.expr_ops(no_in, prec_in, true, false)?;
            let private_in = mk(
                Kind::PrivateIn,
                &[
                    (Prop::start, tv(&start)),
                    (Prop::key, nv(&key)),
                    (Prop::value, nv(&value)),
                    (Prop::end, self.prev_val()),
                ],
            );

            self.expr_op(private_in, 0, no_in)
        } else {
            let u = self.maybe_unary(allow_calls, allow_arrows)?;
            self.expr_op(u, min_prec, no_in)
        }
    }

    fn maybe_conditional(&mut self, no_in: bool) -> PR<Node> {
        let start = self.token.clone();
        let expr = self.expr_ops(no_in, 0, true, true)?;
        if self.iso("?") {
            self.next()?;
            let yes = self.expression(false, false)?;
            self.expect(":")?;
            let alternative = self.expression(false, no_in)?;
            return Ok(mk(
                Kind::Conditional,
                &[
                    (Prop::start, tv(&start)),
                    (Prop::condition, nv(&expr)),
                    (Prop::consequent, nv(&yes)),
                    (Prop::alternative, nv(&alternative)),
                    (Prop::end, self.prev_val()),
                ],
            ));
        }
        Ok(expr)
    }

    fn is_assignable(expr: &Node) -> bool {
        expr.is(Kind::PropAccess) || expr.is(Kind::SymbolRef)
    }

    fn to_destructuring(&mut self, node: &Node) -> PR<Node> {
        if node.is(Kind::Object) {
            let mut names = Vec::new();
            for p in node.nodes(Prop::properties) {
                names.push(self.to_destructuring(&p)?);
            }
            Ok(mk(
                Kind::Destructuring,
                &[
                    (Prop::start, node.get(Prop::start)),
                    (Prop::names, vecv(&names)),
                    (Prop::is_array, Val::Bool(false)),
                    (Prop::end, node.get(Prop::end)),
                ],
            ))
        } else if node.is(Kind::Array) {
            let mut names = Vec::new();

            let elements = node.nodes(Prop::elements);
            for (i, el) in elements.iter().enumerate() {
                // Only allow expansion as last element
                if el.is(Kind::Expansion) {
                    if i + 1 != elements.len() {
                        return self.token_error(
                            &self.start_of(Some(el)),
                            "Spread must the be last element in destructuring array",
                        );
                    }
                    self.map_child(el, Prop::expression, |p, e| p.to_destructuring(e))?;
                }

                names.push(self.to_destructuring(el)?);
            }

            Ok(mk(
                Kind::Destructuring,
                &[
                    (Prop::start, node.get(Prop::start)),
                    (Prop::names, vecv(&names)),
                    (Prop::is_array, Val::Bool(true)),
                    (Prop::end, node.get(Prop::end)),
                ],
            ))
        } else if node.is(Kind::ObjectProperty) {
            self.map_child(node, Prop::value, |p, v| p.to_destructuring(v))?;
            Ok(node.clone())
        } else if node.is(Kind::Assign) {
            Ok(mk(
                Kind::DefaultAssign,
                &[
                    (Prop::start, node.get(Prop::start)),
                    (Prop::left, node.get(Prop::left)),
                    (Prop::operator, Val::str("=")),
                    (Prop::right, node.get(Prop::right)),
                    (Prop::end, node.get(Prop::end)),
                ],
            ))
        } else {
            Ok(node.clone())
        }
    }

    /// In ES6, AssignmentExpression can also be an ArrowFunction
    fn maybe_assign(&mut self, no_in: bool) -> PR<Node> {
        self.enter()?;
        let r = self.maybe_assign_inner(no_in);
        self.leave();
        r
    }

    fn maybe_assign_inner(&mut self, no_in: bool) -> PR<Node> {
        self.handle_regexp()?;
        let start = self.token.clone();

        if &*start.ty == "name" && start.value.as_str() == Some("yield") {
            if self.is_in_generator() {
                self.next()?;
                return self._yield_expression();
            } else if self.input.has_directive("use strict") {
                let t = self.token.clone();
                return self.token_error(&t, "Unexpected yield identifier inside strict mode");
            }
        }

        let mut left = self.maybe_conditional(no_in)?;
        let val = self.token.value.clone();

        if self.is_type("operator") && is_assignment(val.as_str().unwrap_or("")) {
            let ok = Self::is_assignable(&left) || {
                left = self.to_destructuring(&left)?;
                left.is(Kind::Destructuring)
            };
            if ok {
                self.next()?;

                let op = val.as_str().unwrap_or("").to_string();
                let right = self.maybe_assign(no_in)?;
                return Ok(mk(
                    Kind::Assign,
                    &[
                        (Prop::start, tv(&start)),
                        (Prop::left, nv(&left)),
                        (Prop::operator, Val::str(&op)),
                        (Prop::right, nv(&right)),
                        (Prop::logical, Val::Bool(is_logical_assignment(&op))),
                        (Prop::end, self.prev_val()),
                    ],
                ));
            }
            return self.croak("Invalid assignment", None, None, None);
        }
        Ok(left)
    }

    fn to_expr_or_sequence(&mut self, start: &Tok, exprs: &[Node]) -> PR<Node> {
        if exprs.len() == 1 {
            Ok(exprs[0].clone())
        } else if exprs.len() > 1 {
            let end = self.peek()?;
            Ok(mk(
                Kind::Sequence,
                &[
                    (Prop::start, tv(start)),
                    (Prop::expressions, vecv(exprs)),
                    (Prop::end, tv(&end)),
                ],
            ))
        } else {
            self.croak("Invalid parenthesized expression", None, None, None)
        }
    }

    fn expression(&mut self, commas: bool, no_in: bool) -> PR<Node> {
        let start = self.token.clone();
        let mut exprs = Vec::new();
        loop {
            exprs.push(self.maybe_assign(no_in)?);
            if !commas || !self.isp(",") {
                break;
            }
            self.next()?;
        }
        self.to_expr_or_sequence(&start, &exprs)
    }
}

fn list_len(cell: &RefCell<Option<List>>) -> usize {
    cell.borrow().as_ref().map_or(0, |l| l.borrow().len())
}

fn list_items(cell: &RefCell<Option<List>>) -> Vec<Val> {
    cell.borrow()
        .as_ref()
        .map_or_else(Vec::new, |l| l.borrow().clone())
}

/// `value.match(/^\/(.*)\/(\w*)$/)` of a regexp token: the source and the flags.
fn match_regexp_literal(v: &str) -> Option<(String, String)> {
    let chars: Vec<char> = v.chars().collect();
    if chars.first() != Some(&'/') {
        return None;
    }
    // greedy `.*` then `\/` then `\w*` to the end: the last slash, flags all `\w`
    let j = chars.iter().rposition(|c| *c == '/')?;
    if j == 0 {
        return None;
    }
    let flags: String = chars[j + 1..].iter().collect();
    if !flags.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let source: String = chars[1..j].iter().collect();
    if source
        .chars()
        .any(|c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
    {
        return None;
    }
    Some((source, flags))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(src: &str) -> Result<Node, JsParseError> {
        parse(src, &ParseOptions::default())
    }

    #[test]
    fn parses_a_program() {
        let t = p("var a = 1; function f(x) { return x + /re/g.test('a') }").unwrap();
        assert_eq!(t.nodes(Prop::body).len(), 2);
    }

    #[test]
    fn errors_carry_the_original_message_and_position() {
        let e = p("var a = ;\nx").unwrap_err();
        assert_eq!(e.message, "Unexpected token: punc (;)");
        assert_eq!((e.line, e.col, e.pos), (1, 8, 8));
        let e = p("'abc").unwrap_err();
        assert_eq!(e.message, "Unterminated string constant");
    }

    #[test]
    fn columns_count_utf16_units() {
        let e = p("'\u{1F600}' @").unwrap_err();
        assert_eq!((e.col, e.pos), (5, 5));
    }

    #[test]
    fn type_statement_does_not_loop_forever() {
        let e = p("type x = 1").unwrap_err();
        assert!(e.message.starts_with("InternalError"));
    }

    #[test]
    fn deep_nesting_is_an_error_not_a_crash() {
        let src = "(".repeat(100_000);
        let msg = std::thread::Builder::new()
            .stack_size(512 << 20)
            .spawn(move || p(&src).err().map(|e| e.message))
            .unwrap()
            .join()
            .unwrap();
        assert!(msg.unwrap().starts_with("RangeError"));
    }

    /// `scripts/check-coverage/gen-parse-helpers.mjs` records Terser's own `RE_*` regexps and
    /// `parse_js_number` (from the source text of parse.js) and V8's `Number#toString`.
    fn helper_table() -> serde_json::Value {
        serde_json::from_str(include_str!(
            "../../scripts/check-coverage/fixtures/parse_helpers.json"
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

    fn same_number(a: f64, b: f64) -> bool {
        (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
    }

    #[test]
    fn number_regexps_and_parse_js_number_match_terser() {
        let t = helper_table();
        let rows = t["numbers"].as_array().unwrap();
        assert!(rows.len() > 1500);
        for e in rows {
            let s = e["s"].as_str().unwrap();
            let b = |k: &str| e[k].as_bool().unwrap();
            assert_eq!(re_hex_number(s), b("hex"), "RE_HEX_NUMBER {s:?}");
            assert_eq!(re_oct_number(s), b("oct"), "RE_OCT_NUMBER {s:?}");
            assert_eq!(re_es6_oct_number(s), b("es6oct"), "RE_ES6_OCT_NUMBER {s:?}");
            assert_eq!(re_bin_number(s), b("bin"), "RE_BIN_NUMBER {s:?}");
            assert_eq!(re_dec_number(s), b("dec"), "RE_DEC_NUMBER {s:?}");
            assert_eq!(re_big_int(s), b("big"), "RE_BIG_INT {s:?}");
            let (e1, e2) = (recorded_number(&e["e"]), recorded_number(&e["noe"]));
            assert!(
                same_number(parse_js_number(s, true), e1),
                "parse_js_number({s:?})"
            );
            assert!(
                same_number(parse_js_number(s, false), e2),
                "parse_js_number({s:?}, false)"
            );
        }
    }

    #[test]
    fn regexp_literal_match_is_that_of_parse_js() {
        let t = helper_table();
        let rows = t["regexps"].as_array().unwrap();
        assert!(rows.len() > 500);
        for e in rows {
            let s = e["s"].as_str().unwrap();
            let want = e["m"].as_array().map(|m| {
                (
                    m[0].as_str().unwrap().to_string(),
                    m[1].as_str().unwrap().to_string(),
                )
            });
            assert_eq!(match_regexp_literal(s), want, "{s:?}");
        }
    }

    #[test]
    fn number_to_string_matches_v8() {
        let t = helper_table();
        let rows = t["doubles"].as_array().unwrap();
        assert!(rows.len() > 500);
        for e in rows {
            let bits = (e["hi"].as_u64().unwrap() << 32) | e["lo"].as_u64().unwrap();
            let x = f64::from_bits(bits);
            assert_eq!(number_to_string(x), e["s"].as_str().unwrap(), "{bits:#x}");
        }
    }

    #[test]
    fn string_of_a_token_value_is_javascripts() {
        assert_eq!(val_to_js_string(&Val::Undef), "undefined");
        assert_eq!(val_to_js_string(&Val::Null), "null");
        assert_eq!(val_to_js_string(&Val::Bool(true)), "true");
        assert_eq!(val_to_js_string(&Val::Bool(false)), "false");
        assert_eq!(val_to_js_string(&Val::Num(1e21)), "1e+21");
        assert_eq!(val_to_js_string(&Val::str("a")), "a");
        assert_eq!(
            val_to_js_string(&Val::Node(Node::new(Kind::Node, &[]))),
            "[object Object]"
        );
    }

    #[test]
    fn an_error_prints_as_its_message_with_lone_surrogates_replaced() {
        let e = p("a b").unwrap_err();
        assert_eq!(e.to_string(), "Unexpected token: name (b)");
        let e = p("\u{0}").unwrap_err();
        assert_eq!(format!("{e}"), e.message);
        let lone = js::from_units(&[0xd800]);
        let e = JsParseError {
            message: format!("Unexpected character '{lone}'"),
            ..e
        };
        assert_eq!(e.to_string(), "Unexpected character '\u{fffd}'");
    }

    #[test]
    fn reserved_words_are_those_of_parse_js() {
        for w in [
            "implements",
            "interface",
            "package",
            "private",
            "protected",
            "public",
            "static",
            "enum",
            "import",
            "super",
            "this",
            "null",
            "true",
            "false",
            "if",
            "with",
            "typeof",
        ] {
            assert!(is_all_reserved_word(w), "{w}");
        }
        for w in [
            "let2",
            "yield",
            "await",
            "async",
            "of",
            "get",
            "undefined",
            "",
            "If",
        ] {
            assert!(!is_all_reserved_word(w), "{w}");
        }
    }
}
