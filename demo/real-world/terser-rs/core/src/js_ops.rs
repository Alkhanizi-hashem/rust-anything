//! JavaScript values as `Terser`'s evaluator sees them (`Ev`), and the conversions and operators of
//! the language on them: `ToNumber`, `ToString`, `ToPrimitive`, `==`, `<`, `+`, `**`, the bitwise
//! operators, `typeof`, number to string in any radix, `parseInt`, `parseFloat`.
//!
//! `Ev` is what `_eval` returns in `lib/compress/evaluate.js`: either an AST node (`this`, "not
//! evaluated") or a JavaScript value (string, number, boolean, bigint, `undefined`, `null`, a
//! `RegExp`, an array, an object, a function).
use crate::js;
use crate::js_bigint::BigInt;
use crate::node::Node;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;

/// A thrown JavaScript exception (`TypeError`, `RangeError`...). The evaluator catches every one of
/// them where Terser has a `try`/`catch`, and never needs the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thrown;

/// A function value made by `AST_Function._eval` under `unsafe` (`fn.node = this`).
pub struct JsFunc {
    pub node: Node,
}

/// A plain object (`{}`): own enumerable data properties in insertion order.
#[derive(Default)]
pub struct JsObject {
    pub props: Vec<(Rc<str>, Ev)>,
    /// The prototype is not `Object.prototype` (or an object that inherits from it): `{__proto__: null}`.
    /// Terser's evaluator throws or does something unusual with such an object when it calls a method
    /// on it or converts it, so the calls on it are left alone.
    pub exotic_proto: bool,
}

impl JsObject {
    pub fn get(&self, k: &str) -> Option<Ev> {
        self.props
            .iter()
            .find(|(n, _)| &**n == k)
            .map(|(_, v)| v.clone())
    }
    pub fn set(&mut self, k: Rc<str>, v: Ev) {
        if let Some(slot) = self.props.iter_mut().find(|(n, _)| *n == k) {
            slot.1 = v;
        } else {
            self.props.push((k, v));
        }
    }
}

/// A `RegExp` object: `source` and `flags` as the engine reports them, and `lastIndex`.
pub struct JsRegExp {
    pub source: Rc<str>,
    pub flags: Rc<str>,
    pub last_index: Cell<f64>,
}

impl JsRegExp {
    pub fn new(source: &str, flags: &str) -> JsRegExp {
        JsRegExp {
            source: Rc::from(source),
            flags: Rc::from(crate::js_regex::canonical_flags(flags)),
            last_index: Cell::new(0.0),
        }
    }
    pub fn has_flag(&self, f: char) -> bool {
        self.flags.contains(f)
    }
}

pub type ArrayRef = Rc<RefCell<Vec<Ev>>>;
pub type ObjRef = Rc<RefCell<JsObject>>;

/// A value of `_eval`.
#[derive(Clone)]
pub enum Ev {
    /// An AST node: the evaluation did not produce a constant (`this`).
    Node(Node),
    Undef,
    Null,
    Bool(bool),
    Num(f64),
    Str(Rc<str>),
    Big(Rc<BigInt>),
    Regex(Rc<JsRegExp>),
    Array(ArrayRef),
    Object(ObjRef),
    Func(Rc<JsFunc>),
    /// `global_objs[name]`: one of `Array`, `Math`, `Number`, `Object`, `String` (the namespace or
    /// constructor itself, as `evaluate.js` keeps them).
    Global(&'static str),
    /// `const nullish = Symbol(...)`.
    Nullish,
    /// A hole of an array (`Array(3)`, which `[].constructor(3)` makes): an element that is not
    /// there. It only ever lives inside an `Ev::Array`; reading it gives `undefined`.
    Hole,
}

impl Ev {
    pub fn str(s: &str) -> Ev {
        Ev::Str(Rc::from(s))
    }
    pub fn string(s: String) -> Ev {
        Ev::Str(Rc::from(s))
    }
    pub fn array(items: Vec<Ev>) -> Ev {
        Ev::Array(Rc::new(RefCell::new(items)))
    }
    pub fn big(b: BigInt) -> Ev {
        Ev::Big(Rc::new(b))
    }
    /// `value === node`.
    pub fn is_same_node(&self, n: &Node) -> bool {
        matches!(self, Ev::Node(m) if m.same(n))
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Ev::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn is_undef(&self) -> bool {
        matches!(self, Ev::Undef)
    }
    /// `x == null`: `null` or `undefined` (a node is neither).
    pub fn is_nullish_value(&self) -> bool {
        matches!(self, Ev::Undef | Ev::Null)
    }
    /// JS truthiness (a node is an object, so truthy).
    pub fn truthy(&self) -> bool {
        match self {
            Ev::Undef | Ev::Null | Ev::Nullish | Ev::Hole => false,
            Ev::Bool(b) => *b,
            Ev::Num(n) => !(*n == 0.0 || n.is_nan()),
            Ev::Str(s) => !s.is_empty(),
            Ev::Big(b) => !b.is_zero(),
            _ => true,
        }
    }
    /// `typeof x`.
    pub fn type_of(&self) -> &'static str {
        match self {
            Ev::Undef | Ev::Hole => "undefined",
            Ev::Null => "object",
            Ev::Bool(_) => "boolean",
            Ev::Num(_) => "number",
            Ev::Str(_) => "string",
            Ev::Big(_) => "bigint",
            Ev::Func(_) => "function",
            Ev::Global(g)
                if *g == "Array" || *g == "Number" || *g == "Object" || *g == "String" =>
            {
                "function"
            }
            // `Symbol(...)`, and `Math`
            Ev::Nullish => "symbol",
            _ => "object",
        }
    }
    /// `typeof x === "object" || "function" || "symbol"`: a value with identity (the `has_identity`
    /// of `evaluate.js`).
    pub fn has_identity(&self) -> bool {
        matches!(self.type_of(), "object" | "function" | "symbol")
    }
    /// An object (anything `ToPrimitive` has to convert).
    pub fn is_object(&self) -> bool {
        matches!(
            self,
            Ev::Node(_) | Ev::Regex(_) | Ev::Array(_) | Ev::Object(_) | Ev::Func(_) | Ev::Global(_)
        )
    }
    /// Object identity (`===` on two objects).
    pub fn same_object(&self, o: &Ev) -> bool {
        match (self, o) {
            (Ev::Node(a), Ev::Node(b)) => a.same(b),
            (Ev::Regex(a), Ev::Regex(b)) => Rc::ptr_eq(a, b),
            (Ev::Array(a), Ev::Array(b)) => Rc::ptr_eq(a, b),
            (Ev::Object(a), Ev::Object(b)) => Rc::ptr_eq(a, b),
            (Ev::Func(a), Ev::Func(b)) => Rc::ptr_eq(a, b),
            (Ev::Global(a), Ev::Global(b)) => a == b,
            _ => false,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Numbers and strings

/// `WhiteSpace` or `LineTerminator` of ECMAScript (what `trim`, `\s` and `StringToNumber` skip).
pub fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\u{9}'
            | '\u{a}'
            | '\u{b}'
            | '\u{c}'
            | '\u{d}'
            | '\u{20}'
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// The shortest digits that read back as the positive finite `x`, and the decimal exponent of the
/// first one (`x = d.ddd * 10^exp`), as V8's `DoubleToCString` produces them. Rust's `{:e}` gives the
/// closest of the shortest candidates, and rounds a tie *up*; V8's bignum algorithm rounds the last digit
/// *to even* when `x` lies exactly half-way between two candidates (`1646771811201719.25` is
/// `1646771811201719.2` there). Such a tie needs the exact decimal expansion to be one digit longer
/// than the shortest one, so it can only happen for 16 or more digits and a few fraction bits.
pub fn shortest_digits(x: f64) -> (String, i64) {
    let sci = format!("{:e}", x);
    // `{:e}` always has the shape `d.ddde-5`
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i64 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    if digits.len() >= 16
        && let Some(down) = tie_candidate(x, digits, exp)
    {
        return (down, exp);
    }
    (digits.to_string(), exp)
}

/// When `x` is exactly half-way between the shortest `digits` (rounded up by Rust) and the digits one
/// unit lower, the lower candidate if its last digit is even (V8's choice) and it reads back as `x`.
fn tie_candidate(x: f64, digits: &str, exp: i64) -> Option<String> {
    let bits = x.to_bits();
    let mut e = ((bits >> 52) & 0x7ff) as i64;
    let mut m = bits & ((1u64 << 52) - 1);
    if e == 0 {
        e = -1074;
    } else {
        m |= 1u64 << 52;
        e -= 1075;
    }
    while m.is_multiple_of(2) && e < 0 {
        m /= 2;
        e += 1;
    }
    // the exact decimal expansion `exact * 10^-scale`, when it fits in 128 bits
    let (exact, scale): (u128, i64) = if e >= 0 {
        if e > 70 {
            return None;
        }
        ((m as u128) << e, 0)
    } else {
        if -e > 32 {
            return None;
        }
        ((m as u128) * 5u128.pow((-e) as u32), -e)
    };
    let text = exact.to_string();
    let exact_exp = text.len() as i64 - 1 - scale;
    let trimmed = text.trim_end_matches('0');
    let k = digits.len();
    if exact_exp != exp || trimmed.len() != k + 1 || !trimmed.ends_with('5') {
        return None;
    }
    let down = &trimmed[..k];
    if down.as_bytes()[k - 1] % 2 != 0 {
        return None;
    }
    let candidate = down.trim_end_matches('0');
    let back: f64 = format!("{}e{}", candidate, exp - candidate.len() as i64 + 1)
        .parse()
        .ok()?;
    (back == x).then(|| candidate.to_string())
}

/// `String(x)` for a number: `Number::toString`.
pub fn number_to_string(x: f64) -> String {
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
    let (digits, exp) = shortest_digits(x.abs());
    let digits = digits.as_str();
    let k = digits.len() as i64;
    let n = exp + 1;
    let mut out = String::with_capacity(digits.len() + 8);
    if x < 0.0 {
        out.push('-');
    }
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

fn next_double(x: f64) -> f64 {
    // x >= 0 and finite
    f64::from_bits(x.to_bits() + 1)
}

/// `x.toString(radix)` (V8's `DoubleToRadixCString`), radix 2..=36.
pub fn number_to_string_radix(value: f64, radix: u32) -> String {
    if radix == 10 {
        return number_to_string(value);
    }
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if value == 0.0 {
        return "0".into();
    }
    const CHARS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let negative = value < 0.0;
    let value = value.abs();
    let mut integer = value.floor();
    let mut fraction = value - integer;
    let mut delta = 0.5 * (next_double(value) - value);
    delta = delta.max(next_double(0.0));
    let r = radix as f64;
    let mut frac_digits: Vec<u8> = Vec::new();
    if fraction >= delta {
        loop {
            fraction *= r;
            delta *= r;
            let digit = fraction as usize;
            frac_digits.push(CHARS[digit]);
            fraction -= digit as f64;
            if (fraction > 0.5 || (fraction == 0.5 && (digit & 1) == 1)) && fraction + delta > 1.0 {
                // carry over into the digits already written
                loop {
                    match frac_digits.pop() {
                        None => {
                            integer += 1.0;
                            break;
                        }
                        Some(c) => {
                            let d = if c > b'9' {
                                (c - b'a' + 10) as u32
                            } else {
                                (c - b'0') as u32
                            };
                            if d + 1 < radix {
                                frac_digits.push(CHARS[(d + 1) as usize]);
                                break;
                            }
                        }
                    }
                }
                break;
            }
            if fraction < delta {
                break;
            }
        }
    }
    let mut int_digits: Vec<u8> = Vec::new();
    // `Double(integer / radix).Exponent() > 0`: the quotient is still 2^53 or more
    while integer / r >= 9007199254740992.0 {
        integer /= r;
        int_digits.push(b'0');
    }
    loop {
        let remainder = integer % r;
        int_digits.push(CHARS[remainder as usize]);
        integer = (integer - remainder) / r;
        if integer <= 0.0 {
            break;
        }
    }
    let mut s = String::new();
    if negative {
        s.push('-');
    }
    for c in int_digits.iter().rev() {
        s.push(*c as char);
    }
    if !frac_digits.is_empty() {
        s.push('.');
        for c in &frac_digits {
            s.push(*c as char);
        }
    }
    s
}

fn parse_radix_digits(digits: &str, radix: u32) -> f64 {
    // power of two: exact with round-half-even
    let mut mag = BigInt::zero();
    let r = BigInt::from_i64(radix as i64);
    for c in digits.chars() {
        let d = c.to_digit(radix).unwrap_or(0) as i64;
        mag = mag.mul(&r).add(&BigInt::from_i64(d));
    }
    mag.to_f64()
}

/// `StringToNumber` (`Number("...")`, `+"..."`).
pub fn string_to_number(s: &str) -> f64 {
    let t = s.trim_matches(is_js_whitespace);
    if t.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if let Some(rest) = t.strip_prefix(prefix) {
            if rest.is_empty() || !rest.chars().all(|c| c.is_digit(radix)) {
                return f64::NAN;
            }
            return parse_radix_digits(rest, radix);
        }
    }
    let (sign, body) = match t.as_bytes()[0] {
        b'+' => (1.0, &t[1..]),
        b'-' => (-1.0, &t[1..]),
        _ => (1.0, t),
    };
    if body == "Infinity" {
        return sign * f64::INFINITY;
    }
    match decimal_prefix(body) {
        Some(n) if n == body.len() => body.parse::<f64>().map_or(f64::NAN, |v| sign * v),
        _ => f64::NAN,
    }
}

/// The length of the longest `StrDecimalLiteral` (without sign or `Infinity`) at the start of `s`.
fn decimal_prefix(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let start = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > start {
            i = j;
        }
    }
    Some(i)
}

/// `parseFloat(s)`.
pub fn parse_float(s: &str) -> f64 {
    let t = s.trim_start_matches(is_js_whitespace);
    let (sign, body) = match t.as_bytes().first() {
        Some(b'+') => (1.0, &t[1..]),
        Some(b'-') => (-1.0, &t[1..]),
        _ => (1.0, t),
    };
    if body.starts_with("Infinity") {
        return sign * f64::INFINITY;
    }
    match decimal_prefix(body) {
        Some(n) => body[..n].parse::<f64>().map_or(f64::NAN, |v| sign * v),
        None => f64::NAN,
    }
}

/// `parseInt(s, radix)` with `radix` already converted by `ToInt32`.
pub fn parse_int(s: &str, radix: i32) -> f64 {
    let t = s.trim_start_matches(is_js_whitespace);
    let (sign, mut body) = match t.as_bytes().first() {
        Some(b'+') => (1.0, &t[1..]),
        Some(b'-') => (-1.0, &t[1..]),
        _ => (1.0, t),
    };
    let mut radix = radix;
    let mut strip_prefix = true;
    if radix != 0 {
        if !(2..=36).contains(&radix) {
            return f64::NAN;
        }
        if radix != 16 {
            strip_prefix = false;
        }
    } else {
        radix = 10;
    }
    if strip_prefix && (body.starts_with("0x") || body.starts_with("0X")) {
        body = &body[2..];
        radix = 16;
    }
    let r = radix as u32;
    let end = body
        .char_indices()
        .find(|(_, c)| !c.is_digit(r))
        .map_or(body.len(), |(i, _)| i);
    let digits = &body[..end];
    if digits.is_empty() {
        return f64::NAN;
    }
    let v = if r == 10 {
        digits.parse::<f64>().unwrap_or(f64::NAN)
    } else if r.is_power_of_two() {
        parse_radix_digits(digits, r)
    } else {
        // V8's chunked accumulation (conversions.cc, NumberParseIntHelper::HandleGenericCase)
        let mut number = 0.0f64;
        let chars: Vec<u32> = digits.chars().map(|c| c.to_digit(r).unwrap_or(0)).collect();
        let mut i = 0;
        while i < chars.len() {
            let mut part: u32 = 0;
            let mut multiplier: u32 = 1;
            while i < chars.len() {
                let m = multiplier.wrapping_mul(r);
                if m > 0xFFFF_FFFF / 36 {
                    break;
                }
                part = part * r + chars[i];
                multiplier = m;
                i += 1;
            }
            number = number * multiplier as f64 + part as f64;
        }
        number
    };
    sign * v
}

/// `ToInt32`.
pub fn to_int32(n: f64) -> i32 {
    if !n.is_finite() {
        return 0;
    }
    let m = n.trunc().rem_euclid(4294967296.0);
    (m as u64 as u32) as i32
}

/// `ToUint32`.
pub fn to_uint32(n: f64) -> u32 {
    to_int32(n) as u32
}

/// `ToIntegerOrInfinity`.
pub fn to_integer_or_infinity(n: f64) -> f64 {
    if n.is_nan() {
        0.0
    } else if n.is_infinite() {
        n
    } else {
        let t = n.trunc();
        if t == 0.0 { 0.0 } else { t }
    }
}

// ---------------------------------------------------------------------------------------------
// Conversions of values

/// A regexp's `source`, as V8 reports it (`EscapeRegExpSource`).
pub fn regexp_source_for_display(source: &str) -> String {
    if source.is_empty() {
        return "(?:)".into();
    }
    let mut out = String::new();
    let mut in_class = false;
    let mut chars = source.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                out.push(c);
                if let Some(n) = chars.next() {
                    match n {
                        '\n' => out.push('n'),
                        '\r' => out.push('r'),
                        '\u{2028}' => out.push_str("u2028"),
                        '\u{2029}' => out.push_str("u2029"),
                        _ => out.push(n),
                    }
                }
            }
            '/' if !in_class => out.push_str("\\/"),
            '[' => {
                in_class = true;
                out.push(c);
            }
            ']' => {
                in_class = false;
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            _ => out.push(c),
        }
    }
    out
}

/// `Array.prototype.join`.
pub fn array_join(items: &[Ev], sep: &str) -> String {
    let mut out = String::new();
    for (i, it) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(sep);
        }
        match it {
            Ev::Undef | Ev::Null | Ev::Hole => {}
            other => out.push_str(&to_js_string(other)),
        }
    }
    out
}

/// `String(x)` for any value (an object goes through `ToPrimitive`).
pub fn to_js_string(v: &Ev) -> String {
    match v {
        Ev::Undef | Ev::Hole => "undefined".into(),
        Ev::Null => "null".into(),
        Ev::Bool(b) => b.to_string(),
        Ev::Num(n) => number_to_string(*n),
        Ev::Str(s) => s.to_string(),
        Ev::Big(b) => b.to_decimal(),
        Ev::Array(a) => array_join(&a.borrow(), ","),
        Ev::Object(_) | Ev::Node(_) => "[object Object]".into(),
        Ev::Regex(r) => format!("/{}/{}", regexp_source_for_display(&r.source), r.flags),
        Ev::Func(f) => crate::compress::utils::print_to_string(&f.node),
        Ev::Global(g) => match *g {
            "Math" => "[object Math]".into(),
            other => format!("function {other}() {{ [native code] }}"),
        },
        Ev::Nullish => "Symbol(This AST_Chain is nullish)".into(),
    }
}

/// An element of an array as a value: a hole reads as `undefined`.
pub fn element_value(e: &Ev) -> Ev {
    if matches!(e, Ev::Hole) {
        Ev::Undef
    } else {
        e.clone()
    }
}

/// `ToPrimitive(v)`: objects become strings (`valueOf` gives the object back, so `toString` wins).
pub fn to_primitive(v: &Ev) -> Ev {
    if v.is_object() {
        Ev::string(to_js_string(v))
    } else {
        v.clone()
    }
}

/// `ToNumber(v)`; `Err` for a BigInt (`TypeError`).
pub fn to_number(v: &Ev) -> Result<f64, Thrown> {
    match to_primitive(v) {
        Ev::Undef => Ok(f64::NAN),
        Ev::Null => Ok(0.0),
        Ev::Bool(b) => Ok(if b { 1.0 } else { 0.0 }),
        Ev::Num(n) => Ok(n),
        Ev::Str(s) => Ok(string_to_number(&s)),
        Ev::Big(_) | Ev::Nullish => Err(Thrown),
        _ => Ok(f64::NAN),
    }
}

/// `ToPropertyKey` for the non-symbol values we have.
pub fn to_property_key(v: &Ev) -> Rc<str> {
    match v {
        Ev::Str(s) => s.clone(),
        other => Rc::from(to_js_string(other)),
    }
}

// ---------------------------------------------------------------------------------------------
// Equality and comparison

/// `a === b`.
pub fn strict_equals(a: &Ev, b: &Ev) -> bool {
    match (a, b) {
        (Ev::Undef, Ev::Undef) | (Ev::Null, Ev::Null) => true,
        (Ev::Bool(x), Ev::Bool(y)) => x == y,
        (Ev::Num(x), Ev::Num(y)) => x == y,
        (Ev::Str(x), Ev::Str(y)) => x == y,
        (Ev::Big(x), Ev::Big(y)) => x.compare(y) == Ordering::Equal,
        (Ev::Nullish, Ev::Nullish) => true,
        _ => a.is_object() && a.same_object(b),
    }
}

/// `a == b`.
pub fn loose_equals(a: &Ev, b: &Ev) -> bool {
    let same_type = |a: &Ev, b: &Ev| {
        std::mem::discriminant(a) == std::mem::discriminant(b) || (a.is_object() && b.is_object())
    };
    if same_type(a, b) {
        return strict_equals(a, b);
    }
    match (a, b) {
        (Ev::Undef | Ev::Null, Ev::Undef | Ev::Null) => true,
        (Ev::Undef | Ev::Null, _) | (_, Ev::Undef | Ev::Null) => false,
        (Ev::Num(x), Ev::Str(s)) => *x == string_to_number(s),
        (Ev::Str(s), Ev::Num(y)) => string_to_number(s) == *y,
        (Ev::Big(x), Ev::Str(s)) | (Ev::Str(s), Ev::Big(x)) => {
            BigInt::parse(s).is_some_and(|y| x.compare(&y) == Ordering::Equal)
        }
        (Ev::Big(x), Ev::Num(y)) | (Ev::Num(y), Ev::Big(x)) => {
            x.compare_f64(*y) == Some(Ordering::Equal)
        }
        (Ev::Bool(x), other) => loose_equals(&Ev::Num(if *x { 1.0 } else { 0.0 }), other),
        (other, Ev::Bool(y)) => loose_equals(other, &Ev::Num(if *y { 1.0 } else { 0.0 })),
        (x, y) if x.is_object() && !y.is_object() => loose_equals(&to_primitive(x), y),
        (x, y) if y.is_object() && !x.is_object() => loose_equals(x, &to_primitive(y)),
        _ => false,
    }
}

/// `SameValueZero` (`Array.prototype.includes`).
pub fn same_value_zero(a: &Ev, b: &Ev) -> bool {
    if let (Ev::Num(x), Ev::Num(y)) = (a, b)
        && x.is_nan()
        && y.is_nan()
    {
        return true;
    }
    strict_equals(a, b)
}

/// `SameValue` (`Object.is`).
pub fn same_value(a: &Ev, b: &Ev) -> bool {
    if let (Ev::Num(x), Ev::Num(y)) = (a, b) {
        if x.is_nan() && y.is_nan() {
            return true;
        }
        return x == y && x.is_sign_negative() == y.is_sign_negative();
    }
    strict_equals(a, b)
}

/// Compare two JS strings by UTF-16 code units.
pub fn compare_strings(a: &str, b: &str) -> Ordering {
    js::units(a).cmp(&js::units(b))
}

/// `IsLessThan(x, y)`: `None` is `undefined`.
fn is_less_than(x: &Ev, y: &Ev) -> Result<Option<bool>, Thrown> {
    let px = to_primitive(x);
    let py = to_primitive(y);
    if let (Ev::Str(a), Ev::Str(b)) = (&px, &py) {
        return Ok(Some(compare_strings(a, b) == Ordering::Less));
    }
    match (&px, &py) {
        (Ev::Big(a), Ev::Str(s)) => {
            return Ok(BigInt::parse(s).map(|b| a.compare(&b) == Ordering::Less));
        }
        (Ev::Str(s), Ev::Big(b)) => {
            return Ok(BigInt::parse(s).map(|a| a.compare(b) == Ordering::Less));
        }
        (Ev::Big(a), other) => {
            let n = to_number(other)?;
            return Ok(a.compare_f64(n).map(|o| o == Ordering::Less));
        }
        (other, Ev::Big(b)) => {
            let n = to_number(other)?;
            return Ok(b.compare_f64(n).map(|o| o == Ordering::Greater));
        }
        _ => {}
    }
    let nx = to_number(&px)?;
    let ny = to_number(&py)?;
    if nx.is_nan() || ny.is_nan() {
        return Ok(None);
    }
    Ok(Some(nx < ny))
}

// ---------------------------------------------------------------------------------------------
// Operators

/// `x ** y` as `Number::exponentiate` defines it (on top of V8's `pow`).
pub fn js_pow(x: f64, y: f64) -> f64 {
    if y.is_nan() {
        return f64::NAN;
    }
    if y == 0.0 {
        return 1.0;
    }
    if (x == 1.0 || x == -1.0) && y.is_infinite() {
        return f64::NAN;
    }
    crate::js_math::pow(x, y)
}

/// `left <op> right` for the binary operators `Terser`'s `evaluate` folds (everything except the
/// lazy ones), on two values that are both BigInts or neither is. `Err` is a JS exception.
pub fn binary_op(op: &str, left: &Ev, right: &Ev) -> Result<Ev, Thrown> {
    // BigInt arithmetic
    if let (Ev::Big(a), Ev::Big(b)) = (left, right) {
        return big_op(op, a, b);
    }
    match op {
        "+" => {
            let pl = to_primitive(left);
            let pr = to_primitive(right);
            if matches!(pl, Ev::Str(_)) || matches!(pr, Ev::Str(_)) {
                let mut s = to_js_string(&pl);
                s.push_str(&to_js_string(&pr));
                Ok(Ev::string(s))
            } else {
                Ok(Ev::Num(to_number(&pl)? + to_number(&pr)?))
            }
        }
        "-" => Ok(Ev::Num(to_number(left)? - to_number(right)?)),
        "*" => Ok(Ev::Num(to_number(left)? * to_number(right)?)),
        "/" => Ok(Ev::Num(to_number(left)? / to_number(right)?)),
        "%" => Ok(Ev::Num(to_number(left)? % to_number(right)?)),
        "**" => Ok(Ev::Num(js_pow(to_number(left)?, to_number(right)?))),
        "|" => Ok(Ev::Num(
            (to_int32(to_number(left)?) | to_int32(to_number(right)?)) as f64,
        )),
        "&" => Ok(Ev::Num(
            (to_int32(to_number(left)?) & to_int32(to_number(right)?)) as f64,
        )),
        "^" => Ok(Ev::Num(
            (to_int32(to_number(left)?) ^ to_int32(to_number(right)?)) as f64,
        )),
        "<<" => {
            let l = to_int32(to_number(left)?);
            let r = to_uint32(to_number(right)?) & 31;
            Ok(Ev::Num(l.wrapping_shl(r) as f64))
        }
        ">>" => {
            let l = to_int32(to_number(left)?);
            let r = to_uint32(to_number(right)?) & 31;
            Ok(Ev::Num((l >> r) as f64))
        }
        ">>>" => {
            let l = to_uint32(to_number(left)?);
            let r = to_uint32(to_number(right)?) & 31;
            Ok(Ev::Num((l >> r) as f64))
        }
        "==" => Ok(Ev::Bool(loose_equals(left, right))),
        "!=" => Ok(Ev::Bool(!loose_equals(left, right))),
        "===" => Ok(Ev::Bool(strict_equals(left, right))),
        "!==" => Ok(Ev::Bool(!strict_equals(left, right))),
        "<" => Ok(Ev::Bool(is_less_than(left, right)? == Some(true))),
        ">" => Ok(Ev::Bool(is_less_than(right, left)? == Some(true))),
        "<=" => Ok(Ev::Bool(is_less_than(right, left)? == Some(false))),
        ">=" => Ok(Ev::Bool(is_less_than(left, right)? == Some(false))),
        _ => Err(Thrown),
    }
}

fn big_op(op: &str, a: &BigInt, b: &BigInt) -> Result<Ev, Thrown> {
    Ok(match op {
        "+" => Ev::big(a.add(b)),
        "-" => Ev::big(a.sub(b)),
        "*" => Ev::big(a.mul(b)),
        "/" => Ev::big(a.divrem(b).ok_or(Thrown)?.0),
        "%" => Ev::big(a.divrem(b).ok_or(Thrown)?.1),
        "&" => Ev::big(a.and(b)),
        "|" => Ev::big(a.or(b)),
        "^" => Ev::big(a.xor(b)),
        "<<" => Ev::big(a.shl(b).ok_or(Thrown)?),
        ">>" => Ev::big(a.shr(b).ok_or(Thrown)?),
        "==" | "===" => Ev::Bool(a.compare(b) == Ordering::Equal),
        "!=" | "!==" => Ev::Bool(a.compare(b) != Ordering::Equal),
        "<" => Ev::Bool(a.compare(b) == Ordering::Less),
        "<=" => Ev::Bool(a.compare(b) != Ordering::Greater),
        ">" => Ev::Bool(a.compare(b) == Ordering::Greater),
        ">=" => Ev::Bool(a.compare(b) != Ordering::Less),
        _ => return Err(Thrown),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_print() {
        assert_eq!(number_to_string(1e21), "1e+21");
        assert_eq!(number_to_string(-0.0), "0");
        assert_eq!(number_to_string(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(
            number_to_string(123456789012345680000.0),
            "123456789012345680000"
        );
        assert_eq!(number_to_string(5e-324), "5e-324");
        assert_eq!(number_to_string_radix(255.0, 16), "ff");
        assert_eq!(number_to_string_radix(0.5, 2), "0.1");
        assert_eq!(number_to_string_radix(-255.5, 16), "-ff.8");
        // V8 fills the digits it cannot represent with zeros
        assert_eq!(number_to_string_radix(1e21, 36), "5v1j4f4ds7c000");
        assert_eq!(
            number_to_string_radix(1234567890123456789.0, 8),
            "104420417217572300400"
        );
    }

    /// V8 rounds the last digit to even when the number is exactly half-way between two shortest
    /// candidates (Rust's `{:e}` rounds up).
    #[test]
    #[allow(clippy::excessive_precision)]
    fn half_way_digits_round_to_even() {
        assert_eq!(number_to_string(1646771811201719.25), "1646771811201719.2");
        assert_eq!(number_to_string(-8999916512158.3125), "-8999916512158.312");
        assert_eq!(number_to_string(1646771811201719.75), "1646771811201719.8");
        assert_eq!(
            shortest_digits(1214463687185186.25),
            ("12144636871851862".to_string(), 15)
        );
        assert_eq!(
            shortest_digits(1214463687185186.75),
            ("12144636871851868".to_string(), 15)
        );
        assert_eq!(number_to_string(9007199254740994.0), "9007199254740994");
        assert_eq!(
            number_to_string(1.7976931348623157e308),
            "1.7976931348623157e+308"
        );
        assert_eq!(number_to_string(2f64.powi(70)), "1.1805916207174113e+21");
        assert_eq!(number_to_string(0.1 + 0.7), "0.7999999999999999");
        assert_eq!(
            number_to_string(2.225073858507201e-308),
            "2.225073858507201e-308"
        );
        assert_eq!(number_to_string(-5e-324), "-5e-324");
    }

    #[test]
    fn bigints_compare_with_numbers_exactly() {
        let big = |t: &str| Ev::big(BigInt::parse(t).unwrap());
        let n = |x: f64| Ev::Num(x);
        let r = |op: &str, a: &Ev, b: &Ev| binary_op(op, a, b).ok().map(|v| to_js_string(&v));
        assert_eq!(
            r("<", &n(9007199254740992.0), &big("9007199254740993")).as_deref(),
            Some("true")
        );
        assert_eq!(
            r(">=", &n(9007199254740992.0), &big("9007199254740993")).as_deref(),
            Some("false")
        );
        assert_eq!(r("<", &big("1"), &n(1.5)).as_deref(), Some("true"));
        assert_eq!(r(">", &big("-1"), &n(-1.5)).as_deref(), Some("true"));
        assert_eq!(r("<", &big("5"), &n(f64::NAN)).as_deref(), Some("false"));
        assert_eq!(
            r("<", &big("5"), &n(f64::INFINITY)).as_deref(),
            Some("true")
        );
        assert_eq!(
            r("<", &n(f64::NEG_INFINITY), &big("5")).as_deref(),
            Some("true")
        );
        assert_eq!(
            r("==", &big("9007199254740993"), &n(9007199254740992.0)).as_deref(),
            Some("false")
        );
        assert_eq!(r("==", &big("2"), &n(2.0)).as_deref(), Some("true"));
        assert_eq!(r("==", &big("0"), &n(-0.0)).as_deref(), Some("true"));
        assert_eq!(r("==", &big("2"), &n(2.5)).as_deref(), Some("false"));
        assert_eq!(
            r("==", &big("16"), &Ev::str("0x10")).as_deref(),
            Some("true")
        );
        assert_eq!(r("<", &big("16"), &Ev::str("x")).as_deref(), Some("false"));
        assert!(r("+", &big("1"), &n(1.0)).is_none());
    }

    #[test]
    fn strings_read_as_numbers() {
        assert_eq!(string_to_number(" 12 "), 12.0);
        assert_eq!(string_to_number("0x1f"), 31.0);
        assert!(string_to_number("1_0").is_nan());
        assert!(string_to_number("-0x1").is_nan());
        assert_eq!(string_to_number(""), 0.0);
        assert_eq!(string_to_number("-Infinity"), f64::NEG_INFINITY);
        assert_eq!(parse_int("12px", 0), 12.0);
        assert_eq!(parse_int("0x1f", 0), 31.0);
        assert_eq!(parse_int("101", 2), 5.0);
        assert!(parse_int("z", 10).is_nan());
        assert_eq!(parse_float("3.5e2x"), 350.0);
        assert_eq!(parse_float("-.5"), -0.5);
    }

    #[test]
    fn the_operators_follow_the_language() {
        let n = |x: f64| Ev::Num(x);
        let s = |x: &str| Ev::str(x);
        let eq = |a: &Ev, b: &Ev| loose_equals(a, b);
        assert!(eq(&s(""), &n(0.0)));
        assert!(eq(&Ev::Null, &Ev::Undef));
        assert!(!eq(&Ev::Null, &n(0.0)));
        assert!(eq(&Ev::array(vec![n(1.0), n(2.0)]), &s("1,2")));
        assert!(!eq(&n(f64::NAN), &n(f64::NAN)));
        let r = |op: &str, a: &Ev, b: &Ev| binary_op(op, a, b).ok().map(|v| to_js_string(&v));
        assert_eq!(r("+", &n(1.0), &s("2")).as_deref(), Some("12"));
        assert_eq!(
            r("+", &Ev::array(vec![]), &Ev::array(vec![])).as_deref(),
            Some("")
        );
        assert_eq!(r("<", &s("10"), &s("9")).as_deref(), Some("true"));
        assert_eq!(r("<", &n(10.0), &s("9")).as_deref(), Some("false"));
        assert_eq!(r(">>>", &n(-1.0), &n(0.0)).as_deref(), Some("4294967295"));
        assert_eq!(r("<<", &n(1.0), &n(33.0)).as_deref(), Some("2"));
        assert_eq!(r("%", &n(-5.0), &n(3.0)).as_deref(), Some("-2"));
        assert_eq!(r("**", &n(2.0), &n(10.0)).as_deref(), Some("1024"));
        assert_eq!(r("**", &n(1.0), &n(f64::INFINITY)).as_deref(), Some("NaN"));
        let big = |t: &str| Ev::big(BigInt::parse(t).unwrap());
        assert_eq!(
            r("*", &big("123456789012345678901"), &big("10")).as_deref(),
            Some("1234567890123456789010")
        );
        assert_eq!(r("/", &big("-7"), &big("2")).as_deref(), Some("-3"));
    }

    #[test]
    fn regexp_sources_show_as_v8_does() {
        assert_eq!(regexp_source_for_display(""), "(?:)");
        assert_eq!(regexp_source_for_display("a/b"), "a\\/b");
        assert_eq!(regexp_source_for_display("[/]"), "[/]");
        assert_eq!(regexp_source_for_display("a\\/b"), "a\\/b");
    }

    #[test]
    fn typeof_and_identity_of_every_kind_of_value() {
        let f = Ev::Func(Rc::new(JsFunc {
            node: Node::new(crate::kinds::Kind::Function, &[]),
        }));
        let g = Ev::Func(Rc::new(JsFunc {
            node: Node::new(crate::kinds::Kind::Function, &[]),
        }));
        assert_eq!(f.type_of(), "function");
        assert!(f.same_object(&f.clone()));
        assert!(!f.same_object(&g));
        assert!(strict_equals(&f, &f.clone()));
        assert!(!strict_equals(&f, &g));
        // `typeof Math`, `typeof Array`... (Node says object, function, function, function, function)
        for (name, ty) in [
            ("Math", "object"),
            ("Array", "function"),
            ("Number", "function"),
            ("Object", "function"),
            ("String", "function"),
        ] {
            assert_eq!(Ev::Global(name).type_of(), ty, "{name}");
            assert!(Ev::Global(name).same_object(&Ev::Global(name)));
            assert!(Ev::Global(name).has_identity());
        }
        assert!(!Ev::Global("Math").same_object(&Ev::Global("Array")));
        assert_eq!(Ev::Null.type_of(), "object");
        assert_eq!(Ev::Nullish.type_of(), "symbol");
        assert!(Ev::str("a").as_str() == Some("a") && Ev::Num(1.0).as_str().is_none());
        assert_eq!(to_js_string(&Ev::Global("Math")), "[object Math]");
        assert_eq!(
            to_js_string(&Ev::Global("Array")),
            "function Array() { [native code] }"
        );
        assert_eq!(
            to_js_string(&Ev::Nullish),
            "Symbol(This AST_Chain is nullish)"
        );
        assert!(strict_equals(&Ev::Nullish, &Ev::Nullish));
        assert!(!strict_equals(&Ev::Nullish, &Ev::Undef));
        assert!(to_number(&Ev::Nullish).is_err());
        // a node is an object, so two nodes are the same when they are the same node
        let n = Node::new(crate::kinds::Kind::Number, &[]);
        assert!(Ev::Node(n.clone()).same_object(&Ev::Node(n.clone())));
        assert!(!Ev::Node(n).same_object(&Ev::Node(Node::new(crate::kinds::Kind::Number, &[]))));
        assert!(!Ev::Num(1.0).same_object(&Ev::Num(1.0)));
    }

    #[test]
    fn regexp_sources_escape_line_terminators_as_v8_does() {
        // `new RegExp("a\nb").source` is `a\nb` (backslash, n), and so on
        assert_eq!(regexp_source_for_display("a\nb"), "a\\nb");
        assert_eq!(regexp_source_for_display("a\rb"), "a\\rb");
        assert_eq!(regexp_source_for_display("a\u{2028}"), "a\\u2028");
        assert_eq!(regexp_source_for_display("a\u{2029}"), "a\\u2029");
        assert_eq!(regexp_source_for_display("\\\n"), "\\n");
        assert_eq!(regexp_source_for_display("\\\r"), "\\r");
        assert_eq!(regexp_source_for_display("\\\u{2028}"), "\\u2028");
        assert_eq!(regexp_source_for_display("\\\u{2029}"), "\\u2029");
    }
}
