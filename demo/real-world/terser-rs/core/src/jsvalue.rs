//! Dynamic JavaScript values for the option objects the driver passes around, and the few
//! pieces of the JS runtime it needs: `JSON.parse` / `JSON.stringify`, `ToNumber`, `|0`,
//! property access with V8's error messages, and Terser's `defaults()` (`lib/utils/index.js`).
//!
//! Terser's options are plain JS objects, and the driver's behavior depends on details of how
//! JS treats them (key order, `typeof null`, a boolean where an object was expected), so they
//! are modelled as a dynamic value, not a typed struct.
use crate::js;
use crate::node::Node;
use std::cell::RefCell;
use std::rc::Rc;

pub type ObjRef = Rc<RefCell<Obj>>;
pub type ArrRef = Rc<RefCell<Vec<JsValue>>>;
/// A JS `Map` with string keys, in insertion order.
pub type MapRef = Rc<RefCell<Vec<(Rc<str>, JsValue)>>>;

#[derive(Clone, Default, Debug)]
pub enum JsValue {
    #[default]
    Undef,
    Null,
    Bool(bool),
    Num(f64),
    /// Lone surrogates are stored as `js.rs` does.
    Str(Rc<str>),
    Arr(ArrRef),
    Obj(ObjRef),
    Map(MapRef),
    /// A `RegExp`: source and flags.
    Regex(Rc<(String, String)>),
    Node(Node),
    /// An object that is not data (`base54`, the default `nth_identifier`): it prints as `{}`.
    Opaque(Rc<str>),
}

/// A JS exception: `name`, `message`, and own enumerable properties that `console.error` shows.
#[derive(Clone, Debug)]
pub struct Thrown {
    pub name: String,
    pub message: String,
    pub props: Vec<(String, JsValue)>,
    /// `error.defs` of a `DefaultsError`.
    pub defs: Option<Defs>,
}

impl Thrown {
    pub fn new(name: &str, message: impl Into<String>) -> Thrown {
        Thrown {
            name: name.into(),
            message: message.into(),
            props: Vec::new(),
            defs: None,
        }
    }
    pub fn error(message: impl Into<String>) -> Thrown {
        Thrown::new("Error", message)
    }
    pub fn type_error(message: impl Into<String>) -> Thrown {
        Thrown::new("TypeError", message)
    }
}

impl std::fmt::Display for Thrown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.name, self.message)
    }
}

/// The defaults table of a `defaults(args, defs)` call, in order.
pub type Defs = Rc<Vec<(&'static str, JsValue)>>;

/// An object with JS own-property order: integer-like keys ascending first, then the others
/// in insertion order.
#[derive(Default, Clone, Debug)]
pub struct Obj {
    props: Vec<(Rc<str>, JsValue)>,
}

fn array_index(k: &str) -> Option<u32> {
    if k.is_empty() || k.len() > 10 || (k.len() > 1 && k.starts_with('0')) {
        return None;
    }
    if !k.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = k.parse().ok()?;
    if n < 4294967295 { Some(n as u32) } else { None }
}

impl Obj {
    pub fn new() -> Obj {
        Obj::default()
    }
    pub fn into_ref(self) -> ObjRef {
        Rc::new(RefCell::new(self))
    }
    pub fn get(&self, k: &str) -> Option<&JsValue> {
        self.props.iter().find(|(n, _)| &**n == k).map(|(_, v)| v)
    }
    /// `HOP(obj, k)`.
    pub fn has(&self, k: &str) -> bool {
        self.get(k).is_some()
    }
    /// `obj[k]`: `undefined` when absent.
    pub fn at(&self, k: &str) -> JsValue {
        self.get(k).cloned().unwrap_or(JsValue::Undef)
    }
    /// An own property definition (`JSON.parse`, object literals).
    pub fn define(&mut self, k: &str, v: JsValue) {
        if let Some(slot) = self.props.iter_mut().find(|(n, _)| &**n == k) {
            slot.1 = v;
        } else {
            self.props.push((Rc::from(k), v));
        }
    }
    /// `obj[k] = v`. Assigning `__proto__` changes the prototype and creates no property.
    pub fn set(&mut self, k: &str, v: JsValue) {
        if k == "__proto__" {
            return;
        }
        self.define(k, v);
    }
    pub fn remove(&mut self, k: &str) {
        self.props.retain(|(n, _)| &**n != k);
    }
    /// Own keys in `for...in` order.
    pub fn keys(&self) -> Vec<Rc<str>> {
        self.entries().into_iter().map(|(k, _)| k).collect()
    }
    pub fn entries(&self) -> Vec<(Rc<str>, JsValue)> {
        let mut idx: Vec<(u32, &(Rc<str>, JsValue))> = Vec::new();
        let mut rest: Vec<&(Rc<str>, JsValue)> = Vec::new();
        for p in &self.props {
            match array_index(&p.0) {
                Some(i) => idx.push((i, p)),
                None => rest.push(p),
            }
        }
        idx.sort_by_key(|(i, _)| *i);
        idx.into_iter()
            .map(|(_, p)| p)
            .chain(rest)
            .map(|p| (p.0.clone(), p.1.clone()))
            .collect()
    }
    pub fn len(&self) -> usize {
        self.props.len()
    }
    pub fn is_empty(&self) -> bool {
        self.props.is_empty()
    }
}

impl JsValue {
    pub fn str(s: &str) -> JsValue {
        JsValue::Str(Rc::from(s))
    }
    pub fn obj(o: Obj) -> JsValue {
        JsValue::Obj(o.into_ref())
    }
    pub fn empty_obj() -> JsValue {
        JsValue::obj(Obj::new())
    }
    pub fn arr(items: Vec<JsValue>) -> JsValue {
        JsValue::Arr(Rc::new(RefCell::new(items)))
    }
    pub fn is_undef(&self) -> bool {
        matches!(self, JsValue::Undef)
    }
    /// `x == null`.
    pub fn is_nullish(&self) -> bool {
        matches!(self, JsValue::Undef | JsValue::Null)
    }
    pub fn truthy(&self) -> bool {
        match self {
            JsValue::Undef | JsValue::Null => false,
            JsValue::Bool(b) => *b,
            JsValue::Num(n) => !(*n == 0.0 || n.is_nan()),
            JsValue::Str(s) => !s.is_empty(),
            _ => true,
        }
    }
    /// `typeof x`.
    pub fn type_of(&self) -> &'static str {
        match self {
            JsValue::Undef => "undefined",
            JsValue::Bool(_) => "boolean",
            JsValue::Num(_) => "number",
            JsValue::Str(_) => "string",
            _ => "object",
        }
    }
    /// `typeof x == "object"` (so `null` counts).
    pub fn is_object_type(&self) -> bool {
        self.type_of() == "object"
    }
    pub fn is_array(&self) -> bool {
        matches!(self, JsValue::Arr(_))
    }
    pub fn as_obj(&self) -> Option<ObjRef> {
        match self {
            JsValue::Obj(o) => Some(o.clone()),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsValue::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn is_true(&self) -> bool {
        matches!(self, JsValue::Bool(true))
    }

    /// `String(x)` (`x + ""`) for the values the driver meets.
    pub fn to_js_string(&self) -> String {
        match self {
            JsValue::Undef => "undefined".into(),
            JsValue::Null => "null".into(),
            JsValue::Bool(b) => b.to_string(),
            JsValue::Num(n) => number_to_string(*n),
            JsValue::Str(s) => s.to_string(),
            JsValue::Arr(a) => a
                .borrow()
                .iter()
                .map(|v| {
                    if v.is_nullish() {
                        String::new()
                    } else {
                        v.to_js_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(","),
            JsValue::Regex(r) => format!("/{}/{}", r.0, r.1),
            JsValue::Node(_) => "[object Object]".into(),
            JsValue::Obj(_) | JsValue::Map(_) | JsValue::Opaque(_) => "[object Object]".into(),
        }
    }

    /// `ToNumber(x)`.
    pub fn to_number(&self) -> f64 {
        match self {
            JsValue::Undef => f64::NAN,
            JsValue::Null => 0.0,
            JsValue::Bool(b) => *b as u8 as f64,
            JsValue::Num(n) => *n,
            JsValue::Str(s) => string_to_number(s),
            JsValue::Arr(a) => {
                let a = a.borrow();
                match a.len() {
                    0 => 0.0,
                    1 => {
                        if a[0].is_nullish() {
                            0.0
                        } else {
                            string_to_number(&a[0].to_js_string())
                        }
                    }
                    _ => f64::NAN,
                }
            }
            _ => f64::NAN,
        }
    }

    /// `x | 0`.
    pub fn to_int32(&self) -> i32 {
        to_int32(self.to_number())
    }

    /// `x.<key>`, with V8's TypeError for `null` and `undefined`.
    pub fn get_prop(&self, key: &str) -> Result<JsValue, Thrown> {
        Ok(match self {
            JsValue::Undef | JsValue::Null => {
                return Err(Thrown::type_error(format!(
                    "Cannot read properties of {} (reading '{}')",
                    self.to_js_string(),
                    key
                )));
            }
            JsValue::Obj(o) => o.borrow().at(key),
            JsValue::Arr(a) => {
                if key == "length" {
                    JsValue::Num(a.borrow().len() as f64)
                } else {
                    array_index(key)
                        .and_then(|i| a.borrow().get(i as usize).cloned())
                        .unwrap_or(JsValue::Undef)
                }
            }
            JsValue::Str(s) => {
                if key == "length" {
                    JsValue::Num(js::length(s) as f64)
                } else {
                    JsValue::Undef
                }
            }
            JsValue::Regex(r) => match key {
                "source" => JsValue::str(&r.0),
                "flags" => JsValue::str(&r.1),
                _ => JsValue::Undef,
            },
            _ => JsValue::Undef,
        })
    }

    /// `x.<key> = v` in strict mode (the modules are ES modules).
    pub fn set_prop(&self, key: &str, v: JsValue) -> Result<(), Thrown> {
        match self {
            JsValue::Undef | JsValue::Null => Err(Thrown::type_error(format!(
                "Cannot set properties of {} (setting '{}')",
                self.to_js_string(),
                key
            ))),
            JsValue::Obj(o) => {
                o.borrow_mut().set(key, v);
                Ok(())
            }
            JsValue::Arr(a) => {
                if let Some(i) = array_index(key) {
                    let mut a = a.borrow_mut();
                    let i = i as usize;
                    if i >= a.len() {
                        a.resize(i + 1, JsValue::Undef);
                    }
                    a[i] = v;
                }
                Ok(())
            }
            JsValue::Bool(_) | JsValue::Num(_) => Err(Thrown::type_error(format!(
                "Cannot create property '{}' on {} '{}'",
                key,
                self.type_of(),
                self.to_js_string()
            ))),
            JsValue::Str(s) => Err(Thrown::type_error(format!(
                "Cannot create property '{key}' on string '{s}'"
            ))),
            _ => Ok(()),
        }
    }

    /// `key in x` for the object-like values: own keys only.
    pub fn has_prop(&self, key: &str) -> bool {
        match self {
            JsValue::Obj(o) => o.borrow().has(key),
            JsValue::Arr(a) => {
                key == "length" || array_index(key).is_some_and(|i| (i as usize) < a.borrow().len())
            }
            _ => false,
        }
    }

    /// `delete x.<key>`.
    pub fn delete_prop(&self, key: &str) {
        if let JsValue::Obj(o) = self {
            o.borrow_mut().remove(key);
        }
    }

    /// `for (const k in x) if (HOP(x, k))`: the own enumerable keys.
    pub fn own_keys(&self) -> Vec<Rc<str>> {
        match self {
            JsValue::Obj(o) => o.borrow().keys(),
            JsValue::Arr(a) => (0..a.borrow().len())
                .map(|i| Rc::from(i.to_string().as_str()))
                .collect(),
            JsValue::Str(s) => (0..js::length(s))
                .map(|i| Rc::from(i.to_string().as_str()))
                .collect(),
            _ => Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// numbers

/// JS `Number.prototype.toString()`. The digits come from serde_json's shortest round-trip
/// printer, which breaks ties as V8 does (see `docs/pitfalls.md`, "Number formatting picked the
/// wrong digit on ties"); same routine as `utils-rs/src/js.rs`.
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

/// `WhiteSpace` and `LineTerminator` of ECMAScript (what `String.prototype.trim` and `\s` use).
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

/// `StringToNumber`.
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
            return rest.chars().fold(0.0, |acc, c| {
                acc * radix as f64 + c.to_digit(radix).unwrap_or(0) as f64
            });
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
    // StrDecimalLiteral: digits [. digits] [e[+-]digits] | . digits [e...]
    let b = body.as_bytes();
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
        return f64::NAN;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return f64::NAN;
        }
    }
    if i != b.len() {
        return f64::NAN;
    }
    body.parse::<f64>().map_or(f64::NAN, |v| sign * v)
}

/// `ToInt32`.
pub fn to_int32(n: f64) -> i32 {
    if !n.is_finite() {
        return 0;
    }
    let m = n.trunc().rem_euclid(4294967296.0);
    (m as u64 as u32) as i32
}

// ---------------------------------------------------------------------------------------------
// JSON.stringify

fn quote_json(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        let cp = c as u32;
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ if cp < 0x20 => out.push_str(&format!("\\u{cp:04x}")),
            c if (0x10D800..0x10E000).contains(&(c as u32)) => {
                out.push_str(&format!("\\u{:04x}", cp - 0x10D800 + 0xD800));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `JSON.stringify(v, null, indent)`; `None` is `undefined`.
pub fn json_stringify(v: &JsValue, indent: usize) -> Option<String> {
    let mut out = String::new();
    if stringify_into(v, indent, 0, &mut out) {
        Some(out)
    } else {
        None
    }
}

fn newline(out: &mut String, indent: usize, depth: usize) {
    if indent > 0 {
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', indent * depth));
    }
}

fn stringify_into(v: &JsValue, indent: usize, depth: usize, out: &mut String) -> bool {
    match v {
        JsValue::Undef => false,
        JsValue::Null => {
            out.push_str("null");
            true
        }
        JsValue::Bool(b) => {
            out.push_str(if *b { "true" } else { "false" });
            true
        }
        JsValue::Num(n) => {
            out.push_str(&if n.is_finite() {
                number_to_string(*n)
            } else {
                "null".into()
            });
            true
        }
        JsValue::Str(s) => {
            quote_json(s, out);
            true
        }
        JsValue::Arr(a) => {
            let a = a.borrow();
            if a.is_empty() {
                out.push_str("[]");
                return true;
            }
            out.push('[');
            for (i, item) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, indent, depth + 1);
                if !stringify_into(item, indent, depth + 1, out) {
                    out.push_str("null");
                }
            }
            newline(out, indent, depth);
            out.push(']');
            true
        }
        JsValue::Obj(o) => {
            let entries = o.borrow().entries();
            let mut first = true;
            out.push('{');
            for (k, val) in entries {
                let mark = out.len();
                if !first {
                    out.push(',');
                }
                newline(out, indent, depth + 1);
                quote_json(&k, out);
                out.push(':');
                if indent > 0 {
                    out.push(' ');
                }
                if stringify_into(&val, indent, depth + 1, out) {
                    first = false;
                } else {
                    out.truncate(mark);
                }
            }
            if !first {
                newline(out, indent, depth);
            }
            out.push('}');
            true
        }
        JsValue::Map(_) | JsValue::Regex(_) | JsValue::Opaque(_) | JsValue::Node(_) => {
            out.push_str("{}");
            true
        }
    }
}

// ---------------------------------------------------------------------------------------------
// JSON.parse, with V8's (Node 22) error messages

struct JsonParser<'a> {
    u: &'a [u16],
    pos: usize,
}

type JResult<T> = Result<T, String>;

impl JsonParser<'_> {
    fn line_col(&self, pos: usize) -> (usize, usize) {
        let mut line = 1;
        let mut col = 1;
        let mut i = 0;
        while i < pos && i < self.u.len() {
            match self.u[i] {
                0x0a => {
                    line += 1;
                    col = 1;
                }
                0x0d => {
                    if self.u.get(i + 1) == Some(&0x0a) && i + 1 < pos {
                        i += 1;
                    }
                    line += 1;
                    col = 1;
                }
                _ => col += 1,
            }
            i += 1;
        }
        (line, col)
    }
    fn at(&self, what: &str, pos: usize) -> String {
        let (l, c) = self.line_col(pos);
        format!("{what} in JSON at position {pos} (line {l} column {c})")
    }
    fn unexpected_token(&self, pos: usize) -> String {
        let tok = String::from_utf16_lossy(&self.u[pos..pos + 1]);
        let len = self.u.len();
        let src = |a: usize, b: usize| String::from_utf16_lossy(&self.u[a..b]);
        if len < 21 {
            return format!(
                "Unexpected token '{tok}', \"{}\" is not valid JSON",
                src(0, len)
            );
        }
        let start = pos.saturating_sub(10);
        let end = (pos + 10).min(len);
        match (start == 0, end == len) {
            (true, _) => format!(
                "Unexpected token '{tok}', \"{}\"... is not valid JSON",
                src(0, end)
            ),
            (false, true) => format!(
                "Unexpected token '{tok}', ...\"{}\" is not valid JSON",
                src(start, len)
            ),
            (false, false) => format!(
                "Unexpected token '{tok}', ...\"{}\"... is not valid JSON",
                src(start, end)
            ),
        }
    }
    fn ws(&mut self) {
        while self.pos < self.u.len() && matches!(self.u[self.pos], 0x20 | 0x09 | 0x0a | 0x0d) {
            self.pos += 1;
        }
    }
    fn peek(&self) -> Option<u16> {
        self.u.get(self.pos).copied()
    }
    fn value(&mut self) -> JResult<JsValue> {
        self.ws();
        let Some(c) = self.peek() else {
            return Err("Unexpected end of JSON input".into());
        };
        match c {
            0x7b => self.object(),
            0x5b => self.array(),
            0x22 => Ok(JsValue::Str(Rc::from(self.string()?.as_str()))),
            0x2d | 0x30..=0x39 => self.number(),
            0x74 => self.literal("true", JsValue::Bool(true)),
            0x66 => self.literal("false", JsValue::Bool(false)),
            0x6e => self.literal("null", JsValue::Null),
            _ => {
                let rest = String::from_utf16_lossy(self.u);
                if self.pos == 0 && matches!(rest.trim(), "undefined" | "NaN" | "Infinity") {
                    return Err(format!("\"{}\" is not valid JSON", rest.trim()));
                }
                Err(self.unexpected_token(self.pos))
            }
        }
    }
    fn literal(&mut self, word: &str, v: JsValue) -> JResult<JsValue> {
        for (i, b) in word.bytes().enumerate() {
            match self.u.get(self.pos + i) {
                None => return Err("Unexpected end of JSON input".into()),
                Some(&c) if c == b as u16 => {}
                Some(_) => return Err(self.unexpected_token(self.pos + i)),
            }
        }
        self.pos += word.len();
        Ok(v)
    }
    fn number(&mut self) -> JResult<JsValue> {
        let start = self.pos;
        if self.peek() == Some(0x2d) {
            self.pos += 1;
            if !matches!(self.peek(), Some(0x30..=0x39)) {
                return Err(self.at("No number after minus sign", self.pos));
            }
        }
        if self.peek() == Some(0x30) {
            self.pos += 1;
            if matches!(self.peek(), Some(0x30..=0x39)) {
                return Err(self.at("Unexpected number", self.pos));
            }
        } else {
            while matches!(self.peek(), Some(0x30..=0x39)) {
                self.pos += 1;
            }
        }
        if self.peek() == Some(0x2e) {
            self.pos += 1;
            if !matches!(self.peek(), Some(0x30..=0x39)) {
                return Err(self.at("Unterminated fractional number", self.pos));
            }
            while matches!(self.peek(), Some(0x30..=0x39)) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(0x65 | 0x45)) {
            self.pos += 1;
            if matches!(self.peek(), Some(0x2b | 0x2d)) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(0x30..=0x39)) {
                return Err(self.at("Exponent part is missing a number", self.pos));
            }
            while matches!(self.peek(), Some(0x30..=0x39)) {
                self.pos += 1;
            }
        }
        let text = String::from_utf16_lossy(&self.u[start..self.pos]);
        Ok(JsValue::Num(text.parse::<f64>().unwrap_or(f64::NAN)))
    }
    fn string(&mut self) -> JResult<String> {
        self.pos += 1;
        let mut units: Vec<u16> = Vec::new();
        loop {
            let Some(c) = self.peek() else {
                return Err(self.at("Unterminated string", self.u.len()));
            };
            match c {
                0x22 => {
                    self.pos += 1;
                    return Ok(js::from_units(&units));
                }
                0x5c => {
                    self.pos += 1;
                    let Some(e) = self.peek() else {
                        return Err("Unexpected end of JSON input".into());
                    };
                    match e {
                        0x22 | 0x5c | 0x2f => units.push(e),
                        0x62 => units.push(8),
                        0x66 => units.push(12),
                        0x6e => units.push(10),
                        0x72 => units.push(13),
                        0x74 => units.push(9),
                        0x75 => {
                            let mut v: u16 = 0;
                            for k in 1..=4 {
                                let Some(h) = self.u.get(self.pos + k).copied() else {
                                    return Err(self.at("Bad Unicode escape", self.u.len()));
                                };
                                let Some(d) = char::from_u32(h as u32).and_then(|c| c.to_digit(16))
                                else {
                                    return Err(self.at("Bad Unicode escape", self.pos + k));
                                };
                                v = v * 16 + d as u16;
                            }
                            units.push(v);
                            self.pos += 4;
                        }
                        _ => return Err(self.at("Bad escaped character", self.pos)),
                    }
                    self.pos += 1;
                }
                c if c < 0x20 => {
                    return Err(self.at("Bad control character in string literal", self.pos));
                }
                c => {
                    units.push(c);
                    self.pos += 1;
                }
            }
        }
    }
    fn array(&mut self) -> JResult<JsValue> {
        self.pos += 1;
        let mut items = Vec::new();
        self.ws();
        if self.peek() == Some(0x5d) {
            self.pos += 1;
            return Ok(JsValue::arr(items));
        }
        loop {
            items.push(self.value()?);
            self.ws();
            match self.peek() {
                Some(0x2c) => self.pos += 1,
                Some(0x5d) => {
                    self.pos += 1;
                    return Ok(JsValue::arr(items));
                }
                _ => return Err(self.at("Expected ',' or ']' after array element", self.pos)),
            }
        }
    }
    fn object(&mut self) -> JResult<JsValue> {
        self.pos += 1;
        let mut obj = Obj::new();
        self.ws();
        if self.peek() == Some(0x7d) {
            self.pos += 1;
            return Ok(JsValue::obj(obj));
        }
        let mut first = true;
        loop {
            self.ws();
            if self.peek() != Some(0x22) {
                let what = if first {
                    "Expected property name or '}'"
                } else {
                    "Expected double-quoted property name"
                };
                return Err(self.at(what, self.pos));
            }
            first = false;
            let key = self.string()?;
            self.ws();
            if self.peek() != Some(0x3a) {
                return Err(self.at("Expected ':' after property name", self.pos));
            }
            self.pos += 1;
            let v = self.value()?;
            obj.define(&key, v);
            self.ws();
            match self.peek() {
                Some(0x2c) => self.pos += 1,
                Some(0x7d) => {
                    self.pos += 1;
                    return Ok(JsValue::obj(obj));
                }
                _ => return Err(self.at("Expected ',' or '}' after property value", self.pos)),
            }
        }
    }
}

/// `JSON.parse(text)`; the `Err` is the `SyntaxError` message.
pub fn json_parse(text: &str) -> Result<JsValue, Thrown> {
    let u: Vec<u16> = js::units(text);
    let mut p = JsonParser { u: &u, pos: 0 };
    let v = p.value().map_err(|m| Thrown::new("SyntaxError", m))?;
    p.ws();
    if p.pos < u.len() {
        let (l, c) = p.line_col(p.pos);
        return Err(Thrown::new(
            "SyntaxError",
            format!(
                "Unexpected non-whitespace character after JSON at position {} (line {l} column {c})",
                p.pos
            ),
        ));
    }
    Ok(v)
}

// ---------------------------------------------------------------------------------------------
// defaults()

/// `format_object` of `lib/cli.js`: the table printed under "Supported options:".
pub fn format_object(defs: &Defs) -> String {
    let mut padding = 0;
    let rows: Vec<(String, String)> = defs
        .iter()
        .map(|(name, v)| {
            padding = padding.max(name.len());
            (
                name.to_string(),
                json_stringify(v, 0).unwrap_or_else(|| "undefined".into()),
            )
        })
        .collect();
    // `padding.slice(name.length - 2)` of a run of `max` spaces.
    rows.iter()
        .map(|(n, v)| {
            let start = (n.len() as isize - 2).max(-(padding as isize));
            let start = if start < 0 {
                padding as isize + start
            } else {
                start
            };
            let pad = (padding as isize - start).max(0) as usize;
            format!("  {n}{}{v}", " ".repeat(pad))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn defaults_error(i: &str, defs: &Defs) -> Thrown {
    let mut t = Thrown::new("DefaultsError", format!("`{i}` is not a supported option"));
    t.defs = Some(defs.clone());
    t
}

/// `defaults(args, defs, croak)` of `lib/utils/index.js`. Returns the object `ret`.
pub fn defaults(args: &JsValue, defs: &Defs, croak: bool) -> Result<JsValue, Thrown> {
    // args === true → {}; an object → a shallow copy; anything else is used as it is.
    let args_v: JsValue = match args {
        JsValue::Bool(true) => JsValue::empty_obj(),
        JsValue::Obj(o) => JsValue::Obj(Rc::new(RefCell::new(o.borrow().clone()))),
        JsValue::Arr(a) => {
            let mut o = Obj::new();
            for (i, v) in a.borrow().iter().enumerate() {
                o.define(&i.to_string(), v.clone());
            }
            JsValue::obj(o)
        }
        other => other.clone(),
    };
    // ret = args || {}
    let ret = if args_v.truthy() {
        args_v.clone()
    } else {
        JsValue::empty_obj()
    };
    let has_args = args_v.truthy();
    let hop_defs = |k: &str| defs.iter().any(|(n, _)| *n == k);
    if croak {
        for k in ret.own_keys() {
            if !hop_defs(&k) {
                return Err(defaults_error(&k, defs));
            }
        }
    }
    for (i, d) in defs.iter() {
        let has = has_args && args_v.has_prop(i);
        if !has {
            ret.set_prop(i, d.clone())?;
        } else if *i == "ecma" || *i == "builtins_ecma" {
            let mut ecma = args_v.get_prop(i)?.to_int32();
            if ecma > 5 && ecma < 2015 {
                ecma += 2009;
            }
            ret.set_prop(i, JsValue::Num(ecma as f64))?;
        } else {
            let v = args_v.get_prop(i)?;
            ret.set_prop(i, v)?;
        }
    }
    if croak {
        TRACE.with(|t| {
            if let Some(log) = t.borrow_mut().as_mut() {
                let keys: Vec<&str> = defs.iter().map(|(k, _)| *k).collect();
                log.push(format!(
                    "defaults [{}] => {}",
                    keys.join(","),
                    dump(&ret, &|n| crate::deps::print_to_string(n, true)
                        .unwrap_or_default())
                ));
            }
        });
    }
    Ok(ret)
}

thread_local! {
    static TRACE: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// Starts recording every `defaults(.., croak = true)` call (its keys and its result), to compare
/// with the same calls logged from the original.
pub fn trace_start() {
    TRACE.with(|t| *t.borrow_mut() = Some(Vec::new()));
}

/// Adds a line to the log when recording.
pub fn trace_line(line: String) {
    TRACE.with(|t| {
        if let Some(log) = t.borrow_mut().as_mut() {
            log.push(line);
        }
    });
}

/// Stops recording and returns the log.
pub fn trace_take() -> Vec<String> {
    TRACE.with(|t| t.borrow_mut().take().unwrap_or_default())
}

// ---------------------------------------------------------------------------------------------
// canonical dump, to compare option objects with the original's

/// The compact JSON text both the original (scratch instrumentation) and this port print for an
/// options object: keys in JS order, `undefined` as `{"$undef":1}`, nodes as their class and printed
/// source, regular expressions and maps tagged.
pub fn dump(v: &JsValue, node_src: &dyn Fn(&Node) -> String) -> String {
    let mut out = String::new();
    dump_into(v, node_src, &mut out);
    out
}

fn dump_into(v: &JsValue, node_src: &dyn Fn(&Node) -> String, out: &mut String) {
    match v {
        JsValue::Undef => out.push_str("{\"$undef\":1}"),
        JsValue::Null => out.push_str("null"),
        JsValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        JsValue::Num(n) => {
            if n.is_finite() && !(*n == 0.0 && n.is_sign_negative()) {
                out.push_str(&number_to_string(*n));
            } else {
                out.push_str(&format!(
                    "{{\"$num\":\"{}\"}}",
                    if *n == 0.0 {
                        "-0".into()
                    } else {
                        number_to_string(*n)
                    }
                ));
            }
        }
        JsValue::Str(s) => quote_json(s, out),
        JsValue::Arr(a) => {
            out.push('[');
            for (i, x) in a.borrow().iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                dump_into(x, node_src, out);
            }
            out.push(']');
        }
        JsValue::Obj(o) => {
            out.push('{');
            for (i, (k, x)) in o.borrow().entries().iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                quote_json(k, out);
                out.push(':');
                dump_into(x, node_src, out);
            }
            out.push('}');
        }
        JsValue::Map(m) => {
            out.push_str("{\"$map\":[");
            for (i, (k, x)) in m.borrow().iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('[');
                quote_json(k, out);
                out.push(',');
                dump_into(x, node_src, out);
                out.push(']');
            }
            out.push_str("]}");
        }
        JsValue::Regex(r) => {
            out.push_str("{\"$regex\":[");
            quote_json(&r.0, out);
            out.push(',');
            quote_json(&r.1, out);
            out.push_str("]}");
        }
        JsValue::Node(n) => {
            out.push_str("{\"$node\":");
            quote_json(&n.kind().name()[4..], out);
            out.push_str(",\"src\":");
            quote_json(&node_src(n), out);
            out.push('}');
        }
        JsValue::Opaque(name) => {
            out.push_str("{\"$opaque\":");
            quote_json(name, out);
            out.push('}');
        }
    }
}

/// `new Map()` helpers: `map_from_object` / `map_to_object` of `lib/utils/index.js`.
pub fn map_from_object(obj: &JsValue) -> JsValue {
    let mut items: Vec<(Rc<str>, JsValue)> = Vec::new();
    for k in obj.own_keys() {
        if k.starts_with('$') {
            let v = obj.get_prop(&k).unwrap_or(JsValue::Undef);
            let key: Rc<str> = Rc::from(js::slice(&k, 1, usize::MAX).as_str());
            if let Some(slot) = items.iter_mut().find(|(n, _)| *n == key) {
                slot.1 = v;
            } else {
                items.push((key, v));
            }
        }
    }
    JsValue::Map(Rc::new(RefCell::new(items)))
}

pub fn map_to_object(map: &JsValue) -> JsValue {
    let mut o = Obj::new();
    if let JsValue::Map(m) = map {
        for (k, v) in m.borrow().iter() {
            o.define(&format!("${k}"), v.clone());
        }
    }
    JsValue::obj(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_and_key_order() {
        let v = json_parse(r#"{"b":1,"2":[true,null,"xé"],"a":{"1":0},"1":2.5}"#).unwrap();
        assert_eq!(
            json_stringify(&v, 0).unwrap(),
            r#"{"1":2.5,"2":[true,null,"xé"],"b":1,"a":{"1":0}}"#
        );
    }

    #[test]
    fn json_errors_follow_v8() {
        for (src, msg) in [
            ("", "Unexpected end of JSON input"),
            (
                "{",
                "Expected property name or '}' in JSON at position 1 (line 1 column 2)",
            ),
            ("[1,]", "Unexpected token ']', \"[1,]\" is not valid JSON"),
            (
                "{\"a\":1}x",
                "Unexpected non-whitespace character after JSON at position 7 (line 1 column 8)",
            ),
        ] {
            assert_eq!(
                json_parse(src).err().map(|e| e.message),
                Some(msg.to_string()),
                "{src}"
            );
        }
    }

    #[test]
    fn numbers() {
        assert_eq!(string_to_number(" 0x10 "), 16.0);
        assert!(string_to_number("5x").is_nan());
        assert_eq!(string_to_number(""), 0.0);
        assert_eq!(string_to_number("1e3"), 1000.0);
        assert_eq!(to_int32(4294967297.0), 1);
        assert_eq!(to_int32(-1.5), -1);
        assert_eq!(number_to_string(0.1 + 0.2), "0.30000000000000004");
    }
}
