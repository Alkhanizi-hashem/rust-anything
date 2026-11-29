//! The native methods `Terser`'s `unsafe` evaluation may call (`native-objects.js` lists them):
//! `String.prototype.*`, `Array.prototype.*`, `Number.prototype.*`, `RegExp.prototype.test`,
//! `Math.*`, `Number.*`, `Object.*`, `Array.*`, `String.fromCharCode`. `Err(Thrown)` is a JavaScript
//! exception (Terser catches it and leaves the call alone) *or* a method this port does not
//! implement exactly (`localeCompare`, `normalize` of non-ASCII text, `matchAll`); both make the
//! evaluator return the call unevaluated.
use crate::js;
use crate::js_bigint::BigInt;
use crate::js_math;
use crate::js_ops::*;
use crate::js_regex::Regex;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

type R = Result<Ev, Thrown>;

/// Whether the JavaScript engine Terser runs on has `Math.f16round` (V8 13+; the reference Node 22
/// does not).
pub const HOST_HAS_F16ROUND: bool = false;

/// `Intl.getCanonicalLocales`' structural test of a language tag (`unicode_locale_id` of UTS 35 with
/// BCP 47 separators): `language[-script][-region](-variant)*(-singleton(-ext)+)*[-x(-private)+]`.
pub fn is_structurally_valid_language_tag(tag: &str) -> bool {
    let parts: Vec<&str> = tag.split('-').collect();
    if parts
        .iter()
        .any(|p| p.is_empty() || p.len() > 8 || !p.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return false;
    }
    let alpha = |p: &str| p.bytes().all(|b| b.is_ascii_alphabetic());
    let digit = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
    let lang = parts[0];
    if !alpha(lang) || !matches!(lang.len(), 2 | 3 | 5..=8) {
        return false;
    }
    let mut i = 1;
    if i < parts.len() && parts[i].len() == 4 && alpha(parts[i]) {
        i += 1;
    }
    if i < parts.len()
        && ((parts[i].len() == 2 && alpha(parts[i])) || (parts[i].len() == 3 && digit(parts[i])))
    {
        i += 1;
    }
    let mut variants: Vec<String> = Vec::new();
    while i < parts.len() {
        let p = parts[i];
        let is_variant =
            (5..=8).contains(&p.len()) || (p.len() == 4 && p.as_bytes()[0].is_ascii_digit());
        if !is_variant {
            break;
        }
        let low = p.to_ascii_lowercase();
        if variants.contains(&low) {
            return false;
        }
        variants.push(low);
        i += 1;
    }
    let mut singletons: Vec<u8> = Vec::new();
    while i < parts.len() {
        let p = parts[i];
        if p.len() != 1 {
            return false;
        }
        let s = p.as_bytes()[0].to_ascii_lowercase();
        if singletons.contains(&s) {
            return false;
        }
        singletons.push(s);
        i += 1;
        let start = i;
        if s == b'x' {
            i = parts.len();
        } else {
            while i < parts.len() && parts[i].len() >= 2 {
                i += 1;
            }
        }
        if i == start {
            return false;
        }
        let ext = &parts[start..i];
        let ok = match s {
            b'u' => valid_unicode_extension(ext),
            b't' => valid_transformed_extension(ext),
            _ => true,
        };
        if !ok {
            return false;
        }
    }
    true
}

/// The subtags after `-u-`: attributes (3 to 8 characters), then keywords (a two-character key whose
/// second character is a letter, and its 3 to 8 character types); at least one of either.
fn valid_unicode_extension(subs: &[&str]) -> bool {
    let mut i = 0;
    while i < subs.len() && subs[i].len() >= 3 {
        i += 1;
    }
    let mut count = i;
    while i < subs.len() {
        let key = subs[i].as_bytes();
        if key.len() != 2 || !key[1].is_ascii_alphabetic() {
            return false;
        }
        i += 1;
        while i < subs.len() && subs[i].len() >= 3 {
            i += 1;
        }
        count += 1;
    }
    count > 0
}

/// The subtags after `-t-`: an optional language id (`en-Latn-US-variant`), then fields (a key of a
/// letter and a digit, and one or more 3 to 8 character values); at least one of either.
fn valid_transformed_extension(subs: &[&str]) -> bool {
    let alpha = |p: &str| p.bytes().all(|b| b.is_ascii_alphabetic());
    let mut i = 0;
    let mut count = 0;
    if i < subs.len() && alpha(subs[i]) && matches!(subs[i].len(), 2 | 3 | 5..=8) {
        i += 1;
        count += 1;
        if i < subs.len() && subs[i].len() == 4 && alpha(subs[i]) {
            i += 1;
        }
        if i < subs.len()
            && ((subs[i].len() == 2 && alpha(subs[i]))
                || (subs[i].len() == 3 && subs[i].bytes().all(|b| b.is_ascii_digit())))
        {
            i += 1;
        }
        while i < subs.len()
            && ((5..=8).contains(&subs[i].len())
                || (subs[i].len() == 4 && subs[i].as_bytes()[0].is_ascii_digit()))
        {
            i += 1;
        }
    }
    while i < subs.len() {
        let key = subs[i].as_bytes();
        if key.len() != 2 || !key[0].is_ascii_alphabetic() || !key[1].is_ascii_digit() {
            return false;
        }
        i += 1;
        let values = i;
        while i < subs.len() && subs[i].len() >= 3 {
            i += 1;
        }
        if i == values {
            return false;
        }
        count += 1;
    }
    count > 0
}

/// The language tags of a `locales` argument as `CanonicalizeLocaleList` reads them: a `RangeError` for
/// a malformed tag and a `TypeError` for `null` or an element that is neither a string nor an object are
/// `Err` (Terser catches them and leaves the call alone). V8 stops after the first element when only
/// one locale is needed (`toLocaleLowerCase`/`UpperCase`: `only_first`), so a later bad tag is not seen.
fn canonical_locale_list(locales: &Ev, only_first: bool) -> Result<Vec<String>, Thrown> {
    let tags: Vec<String> = match locales {
        Ev::Undef => return Ok(Vec::new()),
        Ev::Str(s) => vec![s.to_string()],
        Ev::Null => return Err(Thrown),
        Ev::Array(a) => {
            let mut out = Vec::new();
            for e in a.borrow().iter() {
                match e {
                    Ev::Str(s) => out.push(s.to_string()),
                    Ev::Array(_) | Ev::Object(_) | Ev::Regex(_) | Ev::Func(_) => {
                        out.push(to_js_string(e))
                    }
                    // a hole is not visited
                    Ev::Hole => continue,
                    _ => return Err(Thrown),
                }
                if only_first {
                    break;
                }
            }
            out
        }
        _ => Vec::new(),
    };
    for t in &tags {
        if !is_structurally_valid_language_tag(t) {
            return Err(Thrown);
        }
    }
    Ok(tags)
}

/// What `String.prototype.toLocaleLowerCase/UpperCase(locales)` does with its argument, as far as it
/// decides whether the call throws: `CanonicalizeLocaleList` and the languages whose case mapping
/// differs from the root mapping (`tr`, `az`, `lt`, `el`) for the characters that differ, which the Rust
/// case mapping does not know: those calls are left to the engine (`Err`). `upper` tells the direction.
fn locale_case_check(this: &str, locales: &Ev, upper: bool) -> Result<bool, Thrown> {
    let tags = canonical_locale_list(locales, true)?;
    if let Some(first) = tags.first() {
        let lang = first.split('-').next().unwrap_or("").to_ascii_lowercase();
        let unknown = match lang.as_str() {
            // a dot above after `I` is removed, an `I` before one stays `i`: only a neighbouring pair is
            // modelled, so any dot above is left to the engine
            "tr" | "az" => !upper && !turkic_dot_context_is_simple(this),
            // `i`, `j` and `\u{12f}` gain a dot above before an accent when lowercased; the dot above is
            // removed after a soft-dotted letter when uppercased; ASCII text has neither
            "lt" => {
                if upper {
                    this.chars().skip(1).any(|c| c == '\u{307}')
                } else {
                    this.chars()
                        .any(|c| matches!(c, '\u{cc}' | '\u{cd}' | '\u{128}'))
                        || (!this.is_ascii()
                            && this.chars().any(|c| matches!(c, 'I' | 'J' | '\u{12e}')))
                }
            }
            // accents are dropped by `toLocaleUpperCase`
            "el" => {
                upper
                    && this.chars().any(|c| {
                        ('\u{370}'..='\u{3ff}').contains(&c)
                            || ('\u{1f00}'..='\u{1fff}').contains(&c)
                    })
            }
            _ => false,
        };
        if unknown {
            return Err(Thrown);
        }
        return Ok(matches!(lang.as_str(), "tr" | "az"));
    }
    Ok(false)
}

/// Whether every `I` and `U+0307` of `s` is either an adjacent `I` + dot above pair or has no partner
/// further away: `Before_Dot`/`After_I` of SpecialCasing.txt also look past other accents (class neither
/// 0 nor 230), which `turkic_lowercase` does not.
fn turkic_dot_context_is_simple(s: &str) -> bool {
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '\u{307}' && !(i > 0 && chars[i - 1] == 'I') && chars[..i].contains(&'I') {
            return false;
        }
        if c == 'I' && chars.get(i + 1) != Some(&'\u{307}') && chars[i + 1..].contains(&'\u{307}') {
            return false;
        }
    }
    true
}

/// `toLocaleLowerCase("tr")`: `I` is dotless (unless a dot above follows it), `\u{130}` is `i`; the
/// other letters (and the final sigma rule) are those of the root mapping.
fn turkic_lowercase(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut prepared = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            'I' if chars.get(i + 1) == Some(&'\u{307}') => {
                prepared.push('i');
                i += 1;
            }
            'I' => prepared.push('\u{131}'),
            '\u{130}' => prepared.push('i'),
            c => prepared.push(c),
        }
        i += 1;
    }
    prepared.to_lowercase()
}

/// The languages (and `sr` in Latin script) whose collation tailoring changes the order of ASCII
/// letters or letter pairs (probed from Node's `Intl.Collator`, see `scripts/check-coverage/covbi`).
const ASCII_TAILORED_LANGUAGES: &[&str] = &[
    "az", "br", "bs", "cs", "cy", "da", "ee", "et", "fo", "fy", "ha", "hr", "hu", "ig", "lt", "lv",
    "mt", "nb", "nn", "no", "om", "sk", "sq", "th", "to", "tr", "uz", "yo", "fil", "blo", "ceb",
    "dsb", "haw", "hsb",
];

/// Whether `localeCompare`'s `locales` argument selects a collation that orders ASCII text as the
/// root collation does: `undefined` (the default locale of the reference Node is `en-US`) or a plain
/// `language[-Script][-REGION]` tag of a language without ASCII tailoring (an unsupported language falls
/// back to the default). Extensions (`-u-co-phonebk`) and variants (`-posix`) are not known. `Err` is
/// the `RangeError`/`TypeError` of a malformed list.
fn collator_is_root_for_ascii(locales: &Ev) -> Result<bool, Thrown> {
    let tags = canonical_locale_list(locales, false)?;
    Ok(tags.first().is_none_or(|t| {
        let parts: Vec<&str> = t.split('-').collect();
        let mut i = 1;
        let script = parts.get(i).filter(|p| p.len() == 4).copied();
        if script.is_some() {
            i += 1;
        }
        if i < parts.len() && (parts[i].len() == 2 || parts[i].len() == 3) {
            i += 1;
        }
        let lang = parts[0].to_ascii_lowercase();
        let latin_serbian = lang == "sr" && script.is_some_and(|s| s.eq_ignore_ascii_case("Latn"));
        i == parts.len() && !latin_serbian && !ASCII_TAILORED_LANGUAGES.contains(&lang.as_str())
    }))
}

/// The primary order of the ASCII characters in the root collation of ICU (probed from Node's
/// `Intl.Collator`, see `scripts/check-coverage/covbi/README.txt`); the other control characters are
/// completely ignorable. Letters sort case-insensitively first, and a lower case letter before its
/// upper case form where nothing else differs.
const ASCII_COLLATION_ORDER: &str =
    "\t\n\u{b}\u{c}\r _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789abcdefghijklmnopqrstuvwxyz";

/// `a.localeCompare(b)` for two ASCII strings under the root collation; `None` for other text.
fn ascii_collation_compare(a: &str, b: &str) -> Option<Ordering> {
    if !a.is_ascii() || !b.is_ascii() {
        return None;
    }
    let key = |s: &str| -> (Vec<usize>, Vec<bool>) {
        let mut primary = Vec::new();
        let mut upper = Vec::new();
        for c in s.chars() {
            if let Some(p) = ASCII_COLLATION_ORDER.find(c.to_ascii_lowercase()) {
                primary.push(p);
                upper.push(c.is_ascii_uppercase());
            }
        }
        (primary, upper)
    };
    let (pa, ta) = key(a);
    let (pb, tb) = key(b);
    Some(pa.cmp(&pb).then(ta.cmp(&tb)))
}

fn arg(args: &[Ev], i: usize) -> Ev {
    args.get(i).cloned().unwrap_or(Ev::Undef)
}

fn num_arg(args: &[Ev], i: usize) -> Result<f64, Thrown> {
    to_number(&arg(args, i))
}

fn int_arg(args: &[Ev], i: usize) -> Result<f64, Thrown> {
    Ok(to_integer_or_infinity(num_arg(args, i)?))
}

fn is_regexp(v: &Ev) -> bool {
    matches!(v, Ev::Regex(_))
}

/// `constructor.name` of a value, when it has one the lookups know.
pub fn constructor_name(v: &Ev) -> &'static str {
    match v {
        Ev::Str(_) => "String",
        Ev::Num(_) => "Number",
        Ev::Bool(_) => "Boolean",
        Ev::Big(_) => "BigInt",
        Ev::Array(_) => "Array",
        Ev::Object(_) => "Object",
        Ev::Regex(_) => "RegExp",
        Ev::Func(_) => "Function",
        _ => "",
    }
}

/// Object.prototype's function-valued properties (`typeof Object.prototype[key] === "function"`).
pub fn is_object_prototype_function(key: &str) -> bool {
    matches!(
        key,
        "constructor"
            | "__defineGetter__"
            | "__defineSetter__"
            | "hasOwnProperty"
            | "__lookupGetter__"
            | "__lookupSetter__"
            | "isPrototypeOf"
            | "propertyIsEnumerable"
            | "toString"
            | "valueOf"
            | "toLocaleString"
    )
}

/// A canonical array index (`"0"`, `"17"`), if `key` is one.
pub fn array_index(key: &str) -> Option<usize> {
    if key.is_empty() || (key.len() > 1 && key.starts_with('0')) || key.len() > 10 {
        return None;
    }
    if !key.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let v: u64 = key.parse().ok()?;
    if v >= 4294967295 {
        None
    } else {
        Some(v as usize)
    }
}

/// `HOP(obj, key) ? obj[key]`: an own property of a value, `None` when it has none.
pub fn own_property(obj: &Ev, key: &str) -> Option<Ev> {
    match obj {
        Ev::Str(s) => {
            if key == "length" {
                return Some(Ev::Num(js::length(s) as f64));
            }
            let i = array_index(key)?;
            let u = js::units(s);
            u.get(i).map(|c| Ev::string(js::from_units(&[*c])))
        }
        Ev::Array(a) => {
            if key == "length" {
                return Some(Ev::Num(a.borrow().len() as f64));
            }
            if let Some(v) = match_property(a, key) {
                return Some(v);
            }
            let i = array_index(key)?;
            a.borrow()
                .get(i)
                .filter(|e| !matches!(e, Ev::Hole))
                .cloned()
        }
        Ev::Object(o) => o.borrow().get(key),
        Ev::Regex(r) if key == "lastIndex" => Some(Ev::Num(r.last_index.get())),
        _ => None,
    }
}

/// `Math.PI`, `Number.MAX_VALUE`, ...: `global_objs[name][key]` for the namespaces Terser has.
pub fn static_property(global: &str, key: &str) -> Option<Ev> {
    let n = |v: f64| Some(Ev::Num(v));
    match (global, key) {
        ("Math", "E") => n(std::f64::consts::E),
        ("Math", "LN10") => n(std::f64::consts::LN_10),
        ("Math", "LN2") => n(std::f64::consts::LN_2),
        ("Math", "LOG2E") => n(std::f64::consts::LOG2_E),
        ("Math", "LOG10E") => n(std::f64::consts::LOG10_E),
        ("Math", "PI") => n(std::f64::consts::PI),
        ("Math", "SQRT1_2") => n(std::f64::consts::FRAC_1_SQRT_2),
        ("Math", "SQRT2") => n(std::f64::consts::SQRT_2),
        ("Number", "EPSILON") => n(f64::EPSILON),
        ("Number", "MAX_VALUE") => n(f64::MAX),
        ("Number", "MIN_VALUE") => n(5e-324),
        ("Number", "NaN") => n(f64::NAN),
        ("Number", "NEGATIVE_INFINITY") => n(f64::NEG_INFINITY),
        ("Number", "POSITIVE_INFINITY") => n(f64::INFINITY),
        // `MAX_SAFE_VALUE` and `MIN_SAFE_VALUE` are in Terser's list but are not properties of `Number`
        ("Number", "MAX_SAFE_VALUE") | ("Number", "MIN_SAFE_VALUE") => Some(Ev::Undef),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Strings

fn units_of(s: &str) -> Vec<u16> {
    js::units(s)
}

fn str_of(u: &[u16]) -> Ev {
    Ev::string(js::from_units(u))
}

fn index_of(hay: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return if from <= hay.len() { Some(from) } else { None };
    }
    if needle.len() > hay.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).find(|&i| hay[i..i + needle.len()] == *needle)
}

fn clamp_index(v: f64, len: usize) -> usize {
    if v <= 0.0 {
        0
    } else if v >= len as f64 {
        len
    } else {
        v as usize
    }
}

fn relative_index(v: f64, len: usize) -> usize {
    if v < 0.0 {
        let k = len as f64 + v;
        if k < 0.0 { 0 } else { k as usize }
    } else {
        clamp_index(v, len)
    }
}

const MAX_STRING_LEN: f64 = 536870888.0;
/// Results above this many units are not built (the evaluator would discard them as larger than the
/// expression anyway).
const BAIL_LEN: f64 = 16_777_216.0;

fn regexp_of(v: &Ev) -> Result<Rc<JsRegExp>, Thrown> {
    match v {
        Ev::Regex(r) => Ok(r.clone()),
        other => {
            let src = if other.is_undef() {
                String::new()
            } else {
                to_js_string(other)
            };
            Regex::new(&src, "").map_err(|_| Thrown)?;
            Ok(Rc::new(JsRegExp::new(&src, "")))
        }
    }
}

fn compile(r: &JsRegExp) -> Result<Regex, Thrown> {
    Regex::new(&r.source, &r.flags).map_err(|_| Thrown)
}

/// `RegExpBuiltinExec`: honours `lastIndex` for global and sticky expressions.
fn regexp_exec(
    r: &JsRegExp,
    re: &Regex,
    input: &[u16],
) -> Result<Option<crate::js_regex::Match>, Thrown> {
    let global_or_sticky = r.has_flag('g') || r.has_flag('y');
    let mut last_index = 0usize;
    if global_or_sticky {
        let li = to_integer_or_infinity(r.last_index.get());
        if li > input.len() as f64 {
            r.last_index.set(0.0);
            return Ok(None);
        }
        last_index = if li < 0.0 { 0 } else { li as usize };
    }
    let m = if r.has_flag('y') {
        re.match_at(input, last_index)
    } else {
        re.find(input, last_index)
    };
    if re.limit_hit() {
        return Err(Thrown);
    }
    Ok(match m {
        None => {
            if global_or_sticky {
                r.last_index.set(0.0);
            }
            None
        }
        Some(m) => {
            if global_or_sticky {
                r.last_index.set(m.caps[0].map_or(0, |c| c.1) as f64);
            }
            Some(m)
        }
    })
}

thread_local! {
    /// `index`, `input` and `groups` of the arrays `String.prototype.match` returned, by the address of
    /// the array (which the entry keeps alive until [`forget_match_properties`]).
    static MATCH_PROPERTIES: RefCell<std::collections::HashMap<usize, (ArrayRef, f64, Ev)>> =
        RefCell::new(std::collections::HashMap::new());
}

/// Forgets the properties of the match arrays made so far.
pub fn forget_match_properties() {
    MATCH_PROPERTIES.with(|m| m.borrow_mut().clear());
}

fn match_to_array(m: &crate::js_regex::Match, input: &[u16]) -> Ev {
    let array = Ev::array(
        m.caps
            .iter()
            .map(|c| match c {
                Some((s, e)) => str_of(&input[*s..*e]),
                None => Ev::Undef,
            })
            .collect(),
    );
    if let Ev::Array(a) = &array {
        let index = m.caps[0].map_or(0.0, |(s, _)| s as f64);
        MATCH_PROPERTIES.with(|p| {
            p.borrow_mut().insert(
                Rc::as_ptr(a) as usize,
                (a.clone(), index, str_of(input)),
            )
        });
    }
    array
}

/// `index`, `input` and `groups` of a match array (no named groups here: `groups` is `undefined`).
fn match_property(a: &ArrayRef, key: &str) -> Option<Ev> {
    MATCH_PROPERTIES.with(|p| {
        let p = p.borrow();
        let (_, index, input) = p.get(&(Rc::as_ptr(a) as usize))?;
        match key {
            "index" => Some(Ev::Num(*index)),
            "input" => Some(input.clone()),
            "groups" => Some(Ev::Undef),
            _ => None,
        }
    })
}

fn advance(input: &[u16], i: usize, unicode: bool) -> usize {
    if unicode
        && i + 1 < input.len()
        && (0xD800..0xDC00).contains(&(input[i] as u32))
        && (0xDC00..0xE000).contains(&(input[i + 1] as u32))
    {
        i + 2
    } else {
        i + 1
    }
}

/// `GetSubstitution`.
fn get_substitution(
    matched: &[u16],
    s: &[u16],
    position: usize,
    captures: &[Option<Vec<u16>>],
    replacement: &[u16],
) -> Vec<u16> {
    let mut out = Vec::new();
    let m = captures.len();
    let mut i = 0;
    let dollar = '$' as u16;
    while i < replacement.len() {
        let c = replacement[i];
        if c == dollar && i + 1 < replacement.len() {
            let n = replacement[i + 1];
            if n == dollar {
                out.push(dollar);
                i += 2;
                continue;
            }
            if n == '&' as u16 {
                out.extend_from_slice(matched);
                i += 2;
                continue;
            }
            if n == '`' as u16 {
                out.extend_from_slice(&s[..position.min(s.len())]);
                i += 2;
                continue;
            }
            if n == '\'' as u16 {
                let tail = (position + matched.len()).min(s.len());
                out.extend_from_slice(&s[tail..]);
                i += 2;
                continue;
            }
            if (b'0' as u16..=b'9' as u16).contains(&n) {
                let d1 = (n - b'0' as u16) as usize;
                let two = replacement
                    .get(i + 2)
                    .filter(|x| (b'0' as u16..=b'9' as u16).contains(x))
                    .map(|x| d1 * 10 + (*x - b'0' as u16) as usize);
                let (idx, consumed) = match two {
                    Some(k) if k >= 1 && k <= m => (k, 3),
                    _ if d1 >= 1 && d1 <= m => (d1, 2),
                    _ => (0, 0),
                };
                if idx > 0 {
                    if let Some(cap) = &captures[idx - 1] {
                        out.extend_from_slice(cap);
                    }
                    i += consumed;
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

fn replacement_text(
    replace: &Ev,
    matched: &[u16],
    s: &[u16],
    position: usize,
    captures: &[Option<Vec<u16>>],
) -> Vec<u16> {
    match replace {
        // a function replacement: Terser's evaluated functions return `undefined`
        Ev::Func(_) => units_of("undefined"),
        other => {
            let template = units_of(&to_js_string(other));
            get_substitution(matched, s, position, captures, &template)
        }
    }
}

fn string_method(this: &str, key: &str, args: &[Ev]) -> R {
    let u = units_of(this);
    let len = u.len();
    match key {
        "toString" | "valueOf" => Ok(Ev::str(this)),
        "at" => {
            let rel = int_arg(args, 0)?;
            let k = if rel >= 0.0 { rel } else { len as f64 + rel };
            if k < 0.0 || k >= len as f64 {
                Ok(Ev::Undef)
            } else {
                Ok(str_of(&u[k as usize..k as usize + 1]))
            }
        }
        "charAt" => {
            let p = int_arg(args, 0)?;
            if p < 0.0 || p >= len as f64 {
                Ok(Ev::str(""))
            } else {
                Ok(str_of(&u[p as usize..p as usize + 1]))
            }
        }
        "charCodeAt" => {
            let p = int_arg(args, 0)?;
            if p < 0.0 || p >= len as f64 {
                Ok(Ev::Num(f64::NAN))
            } else {
                Ok(Ev::Num(u[p as usize] as f64))
            }
        }
        "codePointAt" => {
            let p = int_arg(args, 0)?;
            if p < 0.0 || p >= len as f64 {
                return Ok(Ev::Undef);
            }
            let p = p as usize;
            let c = u[p] as u32;
            if (0xD800..0xDC00).contains(&c)
                && p + 1 < len
                && (0xDC00..0xE000).contains(&(u[p + 1] as u32))
            {
                return Ok(Ev::Num(
                    (0x10000 + ((c - 0xD800) << 10) + (u[p + 1] as u32 - 0xDC00)) as f64,
                ));
            }
            Ok(Ev::Num(c as f64))
        }
        "concat" => {
            let mut s = this.to_string();
            for a in args {
                s.push_str(&to_js_string(a));
            }
            Ok(Ev::string(s))
        }
        "endsWith" | "startsWith" | "includes" => {
            if is_regexp(&arg(args, 0)) {
                return Err(Thrown);
            }
            let search = units_of(&to_js_string(&arg(args, 0)));
            let pos_arg = arg(args, 1);
            match key {
                "endsWith" => {
                    let end = if pos_arg.is_undef() {
                        len
                    } else {
                        clamp_index(int_arg(args, 1)?, len)
                    };
                    if search.len() > end {
                        return Ok(Ev::Bool(false));
                    }
                    let start = end - search.len();
                    Ok(Ev::Bool(u[start..end] == *search))
                }
                "startsWith" => {
                    let start = clamp_index(int_arg(args, 1)?, len);
                    if start + search.len() > len {
                        return Ok(Ev::Bool(false));
                    }
                    Ok(Ev::Bool(u[start..start + search.len()] == *search))
                }
                _ => {
                    let start = clamp_index(int_arg(args, 1)?, len);
                    Ok(Ev::Bool(index_of(&u, &search, start).is_some()))
                }
            }
        }
        "indexOf" => {
            let search = units_of(&to_js_string(&arg(args, 0)));
            let start = clamp_index(int_arg(args, 1)?, len);
            Ok(Ev::Num(
                index_of(&u, &search, start).map_or(-1.0, |i| i as f64),
            ))
        }
        "italics" => Ok(Ev::string(format!("<i>{this}</i>"))),
        "lastIndexOf" => {
            let search = units_of(&to_js_string(&arg(args, 0)));
            let num_pos = num_arg(args, 1)?;
            let pos = if num_pos.is_nan() {
                f64::INFINITY
            } else {
                to_integer_or_infinity(num_pos)
            };
            let start = clamp_index(pos, len);
            if search.len() > len {
                return Ok(Ev::Num(-1.0));
            }
            let max_start = start.min(len - search.len());
            for i in (0..=max_start).rev() {
                if u[i..i + search.len()] == *search {
                    return Ok(Ev::Num(i as f64));
                }
            }
            Ok(Ev::Num(-1.0))
        }
        "localeCompare" => {
            let that = to_js_string(&arg(args, 0));
            // only the root collation of ASCII text is known (no ICU here); the `options` argument
            // (`numeric`, `sensitivity`...) changes the result, so such calls are left alone
            if !arg(args, 2).is_undef() || !collator_is_root_for_ascii(&arg(args, 1))? {
                return Err(Thrown);
            }
            match ascii_collation_compare(this, &that) {
                Some(o) => Ok(Ev::Num(match o {
                    Ordering::Less => -1.0,
                    Ordering::Equal => 0.0,
                    Ordering::Greater => 1.0,
                })),
                None => Err(Thrown),
            }
        }
        "match" => {
            let r = regexp_of(&arg(args, 0))?;
            let re = compile(&r)?;
            if !r.has_flag('g') {
                return Ok(match regexp_exec(&r, &re, &u)? {
                    Some(m) => match_to_array(&m, &u),
                    None => Ev::Null,
                });
            }
            r.last_index.set(0.0);
            let mut out = Vec::new();
            while let Some(m) = regexp_exec(&r, &re, &u)? {
                let (s, e) = m.caps[0].unwrap_or((0, 0));
                out.push(str_of(&u[s..e]));
                if s == e {
                    r.last_index
                        .set(advance(&u, e, r.has_flag('u') || r.has_flag('v')) as f64);
                }
            }
            Ok(if out.is_empty() {
                Ev::Null
            } else {
                Ev::array(out)
            })
        }
        "matchAll" => Err(Thrown),
        "normalize" => {
            let form = arg(args, 0);
            let form = if form.is_undef() {
                "NFC".to_string()
            } else {
                to_js_string(&form)
            };
            if !matches!(form.as_str(), "NFC" | "NFD" | "NFKC" | "NFKD") {
                return Err(Thrown);
            }
            if this.is_ascii() {
                Ok(Ev::str(this))
            } else {
                Err(Thrown)
            }
        }
        "padStart" | "padEnd" => {
            let max = int_arg(args, 0)?.max(0.0);
            if max <= len as f64 {
                return Ok(Ev::str(this));
            }
            let fill = if arg(args, 1).is_undef() {
                " ".to_string()
            } else {
                to_js_string(&arg(args, 1))
            };
            if fill.is_empty() {
                return Ok(Ev::str(this));
            }
            if max > BAIL_LEN {
                return Err(Thrown);
            }
            let fu = units_of(&fill);
            let fill_len = max as usize - len;
            let pad: Vec<u16> = fu.iter().cycle().take(fill_len).copied().collect();
            let mut out = Vec::with_capacity(max as usize);
            if key == "padStart" {
                out.extend_from_slice(&pad);
                out.extend_from_slice(&u);
            } else {
                out.extend_from_slice(&u);
                out.extend_from_slice(&pad);
            }
            Ok(str_of(&out))
        }
        "repeat" => {
            let n = int_arg(args, 0)?;
            if n < 0.0 || n.is_infinite() {
                return Err(Thrown);
            }
            if len as f64 * n > MAX_STRING_LEN {
                return Err(Thrown);
            }
            if len as f64 * n > BAIL_LEN {
                return Err(Thrown);
            }
            Ok(Ev::string(this.repeat(n as usize)))
        }
        "replace" | "replaceAll" => {
            let search = arg(args, 0);
            let replace = arg(args, 1);
            if let Ev::Regex(r) = &search {
                if key == "replaceAll" && !r.has_flag('g') {
                    return Err(Thrown);
                }
                let re = compile(r)?;
                let global = r.has_flag('g');
                let mut results = Vec::new();
                if global {
                    r.last_index.set(0.0);
                }
                while let Some(m) = regexp_exec(r, &re, &u)? {
                    let (s, e) = m.caps[0].unwrap_or((0, 0));
                    results.push(m);
                    if !global {
                        break;
                    }
                    if s == e {
                        r.last_index
                            .set(advance(&u, e, r.has_flag('u') || r.has_flag('v')) as f64);
                    }
                }
                let mut out: Vec<u16> = Vec::new();
                let mut next = 0usize;
                for m in &results {
                    let (s, e) = m.caps[0].unwrap_or((0, 0));
                    let captures: Vec<Option<Vec<u16>>> = m.caps[1..]
                        .iter()
                        .map(|c| c.map(|(a, b)| u[a..b].to_vec()))
                        .collect();
                    if s >= next {
                        out.extend_from_slice(&u[next..s]);
                        out.extend(replacement_text(&replace, &u[s..e], &u, s, &captures));
                        next = e;
                    }
                }
                if next < len {
                    out.extend_from_slice(&u[next..]);
                }
                return Ok(str_of(&out));
            }
            let needle = units_of(&to_js_string(&search));
            let mut out: Vec<u16> = Vec::new();
            let mut next = 0usize;
            let mut from = 0usize;
            let all = key == "replaceAll";
            let advance_by = needle.len().max(1);
            while let Some(p) = index_of(&u, &needle, from) {
                out.extend_from_slice(&u[next..p]);
                out.extend(replacement_text(&replace, &needle, &u, p, &[]));
                next = p + needle.len();
                if !all {
                    break;
                }
                from = p + advance_by;
                if from > len {
                    break;
                }
            }
            if next < len {
                out.extend_from_slice(&u[next..]);
            }
            Ok(str_of(&out))
        }
        "search" => {
            let r = regexp_of(&arg(args, 0))?;
            let re = compile(&r)?;
            let m = if r.has_flag('y') {
                re.match_at(&u, 0)
            } else {
                re.find(&u, 0)
            };
            if re.limit_hit() {
                return Err(Thrown);
            }
            Ok(Ev::Num(
                m.map_or(-1.0, |m| m.caps[0].map_or(-1.0, |c| c.0 as f64)),
            ))
        }
        "slice" => {
            let from = relative_index(int_arg(args, 0)?, len);
            let to = if arg(args, 1).is_undef() {
                len
            } else {
                relative_index(int_arg(args, 1)?, len)
            };
            Ok(if from >= to {
                Ev::str("")
            } else {
                str_of(&u[from..to])
            })
        }
        "split" => {
            let sep = arg(args, 0);
            let lim_arg = arg(args, 1);
            let lim: u32 = if lim_arg.is_undef() {
                u32::MAX
            } else {
                to_uint32(to_number(&lim_arg)?)
            };
            if let Ev::Regex(r) = &sep {
                let re = compile(r)?;
                if lim == 0 {
                    return Ok(Ev::array(vec![]));
                }
                let mut out: Vec<Ev> = Vec::new();
                if len == 0 {
                    let found = re.match_at(&u, 0).is_some();
                    if re.limit_hit() {
                        return Err(Thrown);
                    }
                    return Ok(if found {
                        Ev::array(vec![])
                    } else {
                        Ev::array(vec![Ev::str(this)])
                    });
                }
                let mut p = 0usize;
                let mut q = 0usize;
                while q < len {
                    let found = re.match_at(&u, q);
                    if re.limit_hit() {
                        return Err(Thrown);
                    }
                    match found {
                        None => q = advance(&u, q, r.has_flag('u') || r.has_flag('v')),
                        Some(m) => {
                            let e = m.caps[0].map_or(q, |c| c.1).min(len);
                            if e == p {
                                q = advance(&u, q, r.has_flag('u') || r.has_flag('v'));
                            } else {
                                out.push(str_of(&u[p..q]));
                                if out.len() as u32 == lim {
                                    return Ok(Ev::array(out));
                                }
                                p = e;
                                for c in &m.caps[1..] {
                                    out.push(match c {
                                        Some((a, b)) => str_of(&u[*a..*b]),
                                        None => Ev::Undef,
                                    });
                                    if out.len() as u32 == lim {
                                        return Ok(Ev::array(out));
                                    }
                                }
                                q = p;
                            }
                        }
                    }
                }
                out.push(str_of(&u[p..]));
                return Ok(Ev::array(out));
            }
            if sep.is_undef() {
                return Ok(if lim == 0 {
                    Ev::array(vec![])
                } else {
                    Ev::array(vec![Ev::str(this)])
                });
            }
            let sep_u = units_of(&to_js_string(&sep));
            if lim == 0 {
                return Ok(Ev::array(vec![]));
            }
            if sep_u.is_empty() {
                let items: Vec<Ev> = u.iter().take(lim as usize).map(|c| str_of(&[*c])).collect();
                return Ok(Ev::array(items));
            }
            if len == 0 {
                return Ok(Ev::array(vec![Ev::str("")]));
            }
            let mut out: Vec<Ev> = Vec::new();
            let mut p = 0usize;
            while let Some(q) = index_of(&u, &sep_u, p) {
                out.push(str_of(&u[p..q]));
                if out.len() as u32 == lim {
                    return Ok(Ev::array(out));
                }
                p = q + sep_u.len();
            }
            out.push(str_of(&u[p..]));
            Ok(Ev::array(out))
        }
        "substr" => {
            let start = relative_index(int_arg(args, 0)?, len);
            let l = if arg(args, 1).is_undef() {
                f64::INFINITY
            } else {
                int_arg(args, 1)?
            };
            let end = (start as f64 + l.max(0.0)).min(len as f64) as usize;
            Ok(if start >= end {
                Ev::str("")
            } else {
                str_of(&u[start..end])
            })
        }
        "substring" => {
            let a = clamp_index(int_arg(args, 0)?, len);
            let b = if arg(args, 1).is_undef() {
                len
            } else {
                clamp_index(int_arg(args, 1)?, len)
            };
            let (from, to) = if a <= b { (a, b) } else { (b, a) };
            Ok(str_of(&u[from..to]))
        }
        "toLowerCase" => Ok(Ev::string(this.to_lowercase())),
        "toUpperCase" => Ok(Ev::string(this.to_uppercase())),
        "toLocaleLowerCase" => {
            let turkic = locale_case_check(this, &arg(args, 0), false)?;
            Ok(Ev::string(if turkic {
                turkic_lowercase(this)
            } else {
                this.to_lowercase()
            }))
        }
        "toLocaleUpperCase" => {
            let turkic = locale_case_check(this, &arg(args, 0), true)?;
            Ok(Ev::string(if turkic {
                this.replace('i', "\u{130}").to_uppercase()
            } else {
                this.to_uppercase()
            }))
        }
        "trim" => Ok(Ev::str(this.trim_matches(is_js_whitespace))),
        "trimStart" | "trimLeft" => Ok(Ev::str(this.trim_start_matches(is_js_whitespace))),
        "trimEnd" | "trimRight" => Ok(Ev::str(this.trim_end_matches(is_js_whitespace))),
        "constructor" => Ok(match args.first() {
            None => Ev::str(""),
            Some(a) => Ev::string(to_js_string(a)),
        }),
        _ => Err(Thrown),
    }
}

// ---------------------------------------------------------------------------------------------
// Arrays

fn flatten(items: &[Ev], depth: f64, out: &mut Vec<Ev>) {
    for it in items {
        match it {
            Ev::Array(a) if depth >= 1.0 => flatten(&a.borrow(), depth - 1.0, out),
            // `flat` skips the holes
            Ev::Hole => {}
            other => out.push(other.clone()),
        }
    }
}

fn array_method(arr: &ArrayRef, key: &str, args: &[Ev]) -> R {
    let items: Vec<Ev> = arr.borrow().clone();
    let len = items.len();
    match key {
        "at" => {
            let rel = int_arg(args, 0)?;
            let k = if rel >= 0.0 { rel } else { len as f64 + rel };
            if k < 0.0 || k >= len as f64 {
                Ok(Ev::Undef)
            } else {
                Ok(element_value(&items[k as usize]))
            }
        }
        "flat" => {
            let depth = if arg(args, 0).is_undef() {
                1.0
            } else {
                int_arg(args, 0)?
            };
            let mut out = Vec::new();
            flatten(&items, depth, &mut out);
            Ok(Ev::array(out))
        }
        "includes" => {
            // The spec returns before it converts `fromIndex` when the array is empty.
            if len == 0 {
                return Ok(Ev::Bool(false));
            }
            let n = int_arg(args, 1)?;
            let start = if n >= 0.0 {
                clamp_index(n, len)
            } else {
                relative_index(n, len)
            };
            let target = arg(args, 0);
            Ok(Ev::Bool(
                items
                    .iter()
                    .skip(start)
                    .any(|x| same_value_zero(&element_value(x), &target)),
            ))
        }
        "indexOf" => {
            // The spec returns before it converts `fromIndex` when the array is empty.
            if len == 0 {
                return Ok(Ev::Num(-1.0));
            }
            let n = int_arg(args, 1)?;
            let start = if n >= 0.0 {
                clamp_index(n, len)
            } else {
                relative_index(n, len)
            };
            let target = arg(args, 0);
            Ok(Ev::Num(
                items
                    .iter()
                    .enumerate()
                    .skip(start)
                    .find(|(_, x)| !matches!(x, Ev::Hole) && strict_equals(x, &target))
                    .map_or(-1.0, |(i, _)| i as f64),
            ))
        }
        "lastIndexOf" => {
            if len == 0 {
                return Ok(Ev::Num(-1.0));
            }
            let n = if args.len() > 1 {
                int_arg(args, 1)?
            } else {
                len as f64 - 1.0
            };
            let k = if n >= 0.0 {
                n.min(len as f64 - 1.0)
            } else {
                len as f64 + n
            };
            if k < 0.0 {
                return Ok(Ev::Num(-1.0));
            }
            let target = arg(args, 0);
            for i in (0..=(k as usize)).rev() {
                if !matches!(items[i], Ev::Hole) && strict_equals(&items[i], &target) {
                    return Ok(Ev::Num(i as f64));
                }
            }
            Ok(Ev::Num(-1.0))
        }
        "join" => {
            let sep = if arg(args, 0).is_undef() {
                ",".to_string()
            } else {
                to_js_string(&arg(args, 0))
            };
            Ok(Ev::string(array_join(&items, &sep)))
        }
        "slice" => {
            let from = relative_index(int_arg(args, 0)?, len);
            let to = if arg(args, 1).is_undef() {
                len
            } else {
                relative_index(int_arg(args, 1)?, len)
            };
            Ok(Ev::array(if from >= to {
                vec![]
            } else {
                items[from..to].to_vec()
            }))
        }
        "toString" => Ok(Ev::string(array_join(&items, ","))),
        "valueOf" => Ok(Ev::Array(arr.clone())),
        "constructor" => array_ctor(args),
        _ => Err(Thrown),
    }
}

fn array_ctor(args: &[Ev]) -> R {
    if args.len() == 1
        && let Ev::Num(n) = &args[0]
    {
        if *n >= 0.0 && n.fract() == 0.0 && *n <= 4294967295.0 {
            if *n > BAIL_LEN {
                return Err(Thrown);
            }
            return Ok(Ev::array(vec![Ev::Hole; *n as usize]));
        }
        return Err(Thrown);
    }
    Ok(Ev::array(args.to_vec()))
}

// ---------------------------------------------------------------------------------------------
// Numbers

/// The exact decimal digits of a positive finite double: `(digits, e)` with
/// `value = 0.d1d2d3... * 10^e`.
fn exact_digits(x: f64) -> (Vec<u8>, i32) {
    let bits = x.to_bits();
    let exp_bits = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    let (m, e) = if exp_bits == 0 {
        (frac, -1074)
    } else {
        (frac | (1u64 << 52), exp_bits - 1075)
    };
    let mut n = BigInt::from_i64(m as i64);
    let mut dec_shift: i32 = 0; // value = n * 10^dec_shift
    if e >= 0 {
        n = n.shl(&BigInt::from_i64(e as i64)).unwrap_or(n);
    } else {
        let five = BigInt::from_i64(5);
        for _ in 0..(-e) {
            n = n.mul(&five);
        }
        dec_shift = e;
    }
    let s = n.to_decimal();
    let digits: Vec<u8> = s.bytes().map(|b| b - b'0').collect();
    let e10 = digits.len() as i32 + dec_shift;
    (digits, e10)
}

/// Round the digit string to `n` significant digits, half up. Returns the digits (length `n`) and
/// the exponent adjusted for a carry out of the top.
fn round_digits(digits: &[u8], e10: i32, n: usize) -> (Vec<u8>, i32) {
    let mut d: Vec<u8> = digits.iter().take(n).copied().collect();
    while d.len() < n {
        d.push(0);
    }
    let mut e = e10;
    if digits.get(n).is_some_and(|&x| x >= 5) {
        let mut i = n;
        loop {
            if i == 0 {
                d.insert(0, 1);
                d.truncate(n);
                e += 1;
                break;
            }
            i -= 1;
            if d[i] == 9 {
                d[i] = 0;
            } else {
                d[i] += 1;
                break;
            }
        }
    }
    (d, e)
}

fn to_fixed(x: f64, f: usize) -> String {
    if x == 0.0 {
        let mut s = "0".to_string();
        if f > 0 {
            s.push('.');
            s.push_str(&"0".repeat(f));
        }
        return s;
    }
    let neg = x < 0.0;
    let (digits, e10) = exact_digits(x.abs());
    // keep digits up to `f` places after the decimal point: that is e10 + f significant digits
    let keep = e10 + f as i32;
    let (d, e) = if keep < 0 {
        (vec![], e10)
    } else if keep == 0 {
        // only the rounding digit matters
        if digits.first().is_some_and(|&x| x >= 5) {
            (vec![1], e10 + 1)
        } else {
            (vec![], e10)
        }
    } else {
        let (d, e) = round_digits(&digits, e10, keep as usize);
        (d, e)
    };
    // d holds `keep` (or keep+1 on carry) digits representing 0.d * 10^e
    let mut int_part = String::new();
    let mut frac_part = String::new();
    // position the digits: value = sum d[i] * 10^(e-1-i)
    let total_int = e.max(0) as usize;
    for i in 0..total_int {
        int_part.push((b'0' + d.get(i).copied().unwrap_or(0)) as char);
    }
    if int_part.is_empty() {
        int_part.push('0');
    }
    for k in 0..f {
        // fractional digit k+1 sits at exponent -(k+1): index = e + k (digit i has exponent e-1-i)
        let idx = e + k as i32;
        let digit = if idx >= 0 {
            d.get(idx as usize).copied().unwrap_or(0)
        } else {
            0
        };
        frac_part.push((b'0' + digit) as char);
    }
    let mut s = String::new();
    if neg && (int_part.bytes().any(|b| b != b'0') || frac_part.bytes().any(|b| b != b'0') || true)
    {
        s.push('-');
    }
    s.push_str(&int_part);
    if f > 0 {
        s.push('.');
        s.push_str(&frac_part);
    }
    s
}

fn exp_string(neg: bool, d: &[u8], e: i32) -> String {
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    s.push((b'0' + d[0]) as char);
    if d.len() > 1 {
        s.push('.');
        for x in &d[1..] {
            s.push((b'0' + x) as char);
        }
    }
    let ex = e - 1;
    s.push('e');
    s.push(if ex < 0 { '-' } else { '+' });
    s.push_str(&ex.abs().to_string());
    s
}

fn number_method(x: f64, key: &str, args: &[Ev]) -> R {
    match key {
        "toString" => {
            let radix = if arg(args, 0).is_undef() {
                10.0
            } else {
                int_arg(args, 0)?
            };
            if !(2.0..=36.0).contains(&radix) {
                return Err(Thrown);
            }
            Ok(Ev::string(number_to_string_radix(x, radix as u32)))
        }
        "valueOf" => Ok(Ev::Num(x)),
        "toFixed" => {
            let f = int_arg(args, 0)?;
            if !(0.0..=100.0).contains(&f) {
                return Err(Thrown);
            }
            if !x.is_finite() || x.abs() >= 1e21 {
                return Ok(Ev::string(number_to_string(x)));
            }
            Ok(Ev::string(to_fixed(x, f as usize)))
        }
        "toExponential" => {
            let fd = arg(args, 0);
            let f = int_arg(args, 0)?;
            if !x.is_finite() {
                return Ok(Ev::string(number_to_string(x)));
            }
            if !(0.0..=100.0).contains(&f) {
                return Err(Thrown);
            }
            if x == 0.0 {
                let mut d = vec![0u8];
                if !fd.is_undef() {
                    d = vec![0u8; f as usize + 1];
                }
                return Ok(Ev::string(exp_string(false, &d, 1)));
            }
            let neg = x < 0.0;
            if fd.is_undef() {
                // as many digits as necessary: the shortest round-trip digits
                let (digits, e) = shortest_digits(x.abs());
                let d: Vec<u8> = digits.bytes().map(|b| b - b'0').collect();
                return Ok(Ev::string(exp_string(neg, &d, e as i32 + 1)));
            }
            let (digits, e10) = exact_digits(x.abs());
            let (d, e) = round_digits(&digits, e10, f as usize + 1);
            Ok(Ev::string(exp_string(neg, &d, e)))
        }
        "toPrecision" => {
            if arg(args, 0).is_undef() {
                return Ok(Ev::string(number_to_string(x)));
            }
            let p = int_arg(args, 0)?;
            if !x.is_finite() {
                return Ok(Ev::string(number_to_string(x)));
            }
            if !(1.0..=100.0).contains(&p) {
                return Err(Thrown);
            }
            let p = p as usize;
            if x == 0.0 {
                let mut s = "0".to_string();
                if p > 1 {
                    s.push('.');
                    s.push_str(&"0".repeat(p - 1));
                }
                return Ok(Ev::string(s));
            }
            let neg = x < 0.0;
            let (digits, e10) = exact_digits(x.abs());
            let (d, e) = round_digits(&digits, e10, p);
            let ex = e - 1;
            if ex < -6 || ex >= p as i32 {
                return Ok(Ev::string(exp_string(neg, &d, e)));
            }
            let mut s = String::new();
            if neg {
                s.push('-');
            }
            if ex >= 0 {
                let int_len = (ex + 1) as usize;
                for x in &d[..int_len] {
                    s.push((b'0' + x) as char);
                }
                if p > int_len {
                    s.push('.');
                    for x in &d[int_len..] {
                        s.push((b'0' + x) as char);
                    }
                }
            } else {
                s.push_str("0.");
                s.push_str(&"0".repeat((-ex - 1) as usize));
                for x in &d {
                    s.push((b'0' + x) as char);
                }
            }
            Ok(Ev::string(s))
        }
        "constructor" => Ok(Ev::Num(match args.first() {
            None => 0.0,
            Some(Ev::Big(b)) => b.to_f64(),
            Some(a) => to_number(a)?,
        })),
        _ => Err(Thrown),
    }
}

// ---------------------------------------------------------------------------------------------
// Entry points

/// `val[key].apply(val, args)` for a value whose class is in `native-objects.js`'s method lists.
pub fn call_method(recv: &Ev, key: &str, args: &[Ev]) -> R {
    match recv {
        Ev::Str(s) => string_method(s, key, args),
        Ev::Array(a) => array_method(a, key, args),
        Ev::Num(n) => number_method(*n, key, args),
        Ev::Bool(b) => match key {
            "toString" => Ok(Ev::str(if *b { "true" } else { "false" })),
            "valueOf" => Ok(Ev::Bool(*b)),
            "constructor" => Ok(Ev::Bool(args.first().is_some_and(Ev::truthy))),
            _ => Err(Thrown),
        },
        Ev::Func(f) => match key {
            "toString" => Ok(Ev::string(crate::compress::utils::print_to_string(&f.node))),
            "valueOf" => Ok(recv.clone()),
            _ => Err(Thrown),
        },
        // Terser throws on a method call of an object with another prototype: not folded
        Ev::Object(o) if o.borrow().exotic_proto => Err(Thrown),
        Ev::Object(_) => match key {
            "toString" => Ok(Ev::str("[object Object]")),
            "valueOf" => Ok(recv.clone()),
            // `Object(value)`: an object is returned as it is, `undefined` and `null` give `{}`; a
            // primitive would be wrapped (not modelled)
            "constructor" => match arg(args, 0) {
                Ev::Undef | Ev::Null => Ok(Ev::Object(Rc::new(RefCell::new(JsObject::default())))),
                v if v.is_object() => Ok(v),
                _ => Err(Thrown),
            },
            _ => Err(Thrown),
        },
        Ev::Regex(r) => match key {
            "test" => {
                let re = compile(r)?;
                let input = units_of(&to_js_string(&arg(args, 0)));
                Ok(Ev::Bool(regexp_exec(r, &re, &input)?.is_some()))
            }
            "toString" => Ok(Ev::string(to_js_string(recv))),
            "valueOf" => Ok(recv.clone()),
            "constructor" => regexp_constructor(args),
            _ => Err(Thrown),
        },
        _ => Err(Thrown),
    }
}

/// `RegExp(pattern, flags)` called as a function (`RegExp.apply(re, args)`): a regular expression
/// without new flags is returned as it is, anything else is compiled again.
fn regexp_constructor(args: &[Ev]) -> R {
    let pattern = arg(args, 0);
    let flags = arg(args, 1);
    if matches!(pattern, Ev::Regex(_)) && flags.is_undef() {
        return Ok(pattern);
    }
    let (source, default_flags) = match &pattern {
        Ev::Regex(r) => (regexp_source_for_display(&r.source), r.flags.to_string()),
        Ev::Undef => (String::new(), String::new()),
        other => (to_js_string(other), String::new()),
    };
    let flags = if flags.is_undef() {
        default_flags
    } else {
        to_js_string(&flags)
    };
    Regex::new(&source, &flags).map_err(|_| Thrown)?;
    Ok(Ev::Regex(Rc::new(JsRegExp::new(&source, &flags))))
}

fn math_unary(key: &str, x: f64) -> Result<f64, Thrown> {
    Ok(match key {
        "abs" => x.abs(),
        "acos" => js_math::acos(x),
        "acosh" => js_math::acosh(x),
        "asin" => js_math::asin(x),
        "asinh" => js_math::asinh(x),
        "atan" => js_math::atan(x),
        "atanh" => js_math::atanh(x),
        "cbrt" => js_math::cbrt(x),
        "ceil" => x.ceil(),
        "clz32" => js_math::clz32(x),
        "cos" => js_math::cos(x),
        "cosh" => js_math::cosh(x),
        "exp" => js_math::exp(x),
        "expm1" => js_math::expm1(x),
        "floor" => x.floor(),
        // Node 22 (V8 12.4) has no `Math.f16round`: the call throws and is left alone
        "f16round" if HOST_HAS_F16ROUND => js_math::f16round(x),
        "fround" => x as f32 as f64,
        "log" => js_math::log(x),
        "log10" => js_math::log10(x),
        "log1p" => js_math::log1p(x),
        "log2" => js_math::log2(x),
        "round" => js_math::round(x),
        "sign" => js_math::sign(x),
        "sin" => js_math::sin(x),
        "sinh" => js_math::sinh(x),
        "sqrt" => x.sqrt(),
        "tan" => js_math::tan(x),
        "tanh" => js_math::tanh(x),
        "trunc" => x.trunc(),
        _ => return Err(Thrown),
    })
}

fn object_keys(v: &Ev) -> Result<Vec<Rc<str>>, Thrown> {
    Ok(match v {
        Ev::Undef | Ev::Null => return Err(Thrown),
        Ev::Str(s) => (0..js::length(s))
            .map(|i| Rc::from(i.to_string()))
            .collect(),
        Ev::Array(a) => a
            .borrow()
            .iter()
            .enumerate()
            .filter(|(_, e)| !matches!(e, Ev::Hole))
            .map(|(i, _)| Rc::from(i.to_string()))
            .collect(),
        Ev::Object(o) => {
            let o = o.borrow();
            let mut ints: Vec<(usize, Rc<str>)> = Vec::new();
            let mut rest: Vec<Rc<str>> = Vec::new();
            for (k, _) in &o.props {
                match array_index(k) {
                    Some(i) => ints.push((i, k.clone())),
                    None => rest.push(k.clone()),
                }
            }
            ints.sort_by_key(|x| x.0);
            ints.into_iter().map(|x| x.1).chain(rest).collect()
        }
        Ev::Func(_) => vec![Rc::from("node"), Rc::from("toString")],
        Ev::Regex(_) | Ev::Num(_) | Ev::Bool(_) | Ev::Big(_) => vec![],
        _ => return Err(Thrown),
    })
}

/// `global_objs[global][key].apply(global_objs[global], args)`.
pub fn call_static(global: &str, key: &str, args: &[Ev]) -> R {
    match global {
        "Math" => match key {
            "max" | "min" => {
                let mut r = if key == "max" {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                };
                let mut nums = Vec::with_capacity(args.len());
                for a in args {
                    nums.push(to_number(a)?);
                }
                for n in nums {
                    r = if key == "max" {
                        js_math::max2(r, n)
                    } else {
                        js_math::min2(r, n)
                    };
                }
                Ok(Ev::Num(r))
            }
            "hypot" => {
                let mut nums = Vec::with_capacity(args.len());
                for a in args {
                    nums.push(to_number(a)?);
                }
                Ok(Ev::Num(js_math::hypot(&nums)))
            }
            "atan2" => Ok(Ev::Num(js_math::atan2(
                num_arg(args, 0)?,
                num_arg(args, 1)?,
            ))),
            "pow" => Ok(Ev::Num(js_pow(num_arg(args, 0)?, num_arg(args, 1)?))),
            "imul" => Ok(Ev::Num(js_math::imul(num_arg(args, 0)?, num_arg(args, 1)?))),
            _ => Ok(Ev::Num(math_unary(key, num_arg(args, 0)?)?)),
        },
        "Number" => {
            let a = arg(args, 0);
            let n = if let Ev::Num(n) = a { Some(n) } else { None };
            match key {
                "isFinite" => Ok(Ev::Bool(n.is_some_and(f64::is_finite))),
                "isInteger" => Ok(Ev::Bool(n.is_some_and(|n| n.is_finite() && n.trunc() == n))),
                "isSafeInteger" => Ok(Ev::Bool(n.is_some_and(|n| {
                    n.is_finite() && n.trunc() == n && n.abs() <= 9007199254740991.0
                }))),
                "isNaN" => Ok(Ev::Bool(n.is_some_and(f64::is_nan))),
                "parseFloat" => Ok(Ev::Num(parse_float(&to_js_string(&a)))),
                "parseInt" => {
                    let s = to_js_string(&a);
                    let radix = to_int32(num_arg(args, 1)?);
                    Ok(Ev::Num(parse_int(&s, radix)))
                }
                _ => Err(Thrown),
            }
        }
        "String" => match key {
            "fromCharCode" => {
                let mut units = Vec::with_capacity(args.len());
                for a in args {
                    units.push(to_uint32(to_number(a)?) as u16);
                }
                Ok(str_of(&units))
            }
            "fromCodePoint" => {
                let mut units: Vec<u16> = Vec::new();
                for a in args {
                    let n = to_number(a)?;
                    if n.fract() != 0.0 || !(0.0..=1114111.0).contains(&n) {
                        return Err(Thrown);
                    }
                    let cp = n as u32;
                    if cp >= 0x10000 {
                        units.push((0xD800 + ((cp - 0x10000) >> 10)) as u16);
                        units.push((0xDC00 + ((cp - 0x10000) & 0x3ff)) as u16);
                    } else {
                        units.push(cp as u16);
                    }
                }
                Ok(str_of(&units))
            }
            _ => Err(Thrown),
        },
        "Array" => match key {
            "isArray" => Ok(Ev::Bool(matches!(arg(args, 0), Ev::Array(_)))),
            "of" => Ok(Ev::array(args.to_vec())),
            _ => Err(Thrown),
        },
        "Object" => match key {
            "is" => Ok(Ev::Bool(same_value(&arg(args, 0), &arg(args, 1)))),
            "isExtensible" => Ok(Ev::Bool(arg(args, 0).is_object())),
            "isFrozen" | "isSealed" => Ok(Ev::Bool(!arg(args, 0).is_object())),
            "keys" => Ok(Ev::array(
                object_keys(&arg(args, 0))?
                    .into_iter()
                    .map(Ev::Str)
                    .collect(),
            )),
            "getOwnPropertyNames" => {
                let v = arg(args, 0);
                let mut keys = object_keys(&v)?;
                if matches!(v, Ev::Str(_) | Ev::Array(_)) {
                    keys.push(Rc::from("length"));
                }
                if matches!(v, Ev::Regex(_)) {
                    keys.push(Rc::from("lastIndex"));
                }
                if matches!(v, Ev::Func(_)) {
                    return Err(Thrown);
                }
                Ok(Ev::array(keys.into_iter().map(Ev::Str).collect()))
            }
            "getOwnPropertySymbols" => {
                if matches!(arg(args, 0), Ev::Undef | Ev::Null) {
                    return Err(Thrown);
                }
                Ok(Ev::array(vec![]))
            }
            "hasOwn" => {
                let v = arg(args, 0);
                if matches!(v, Ev::Undef | Ev::Null) {
                    return Err(Thrown);
                }
                let k = to_property_key(&arg(args, 1));
                Ok(Ev::Bool(own_property(&v, &k).is_some()))
            }
            // the new object's prototype is the argument: only a plain object keeps the object
            // behaviour (a method call on any other is left alone, see `exotic_proto`)
            "create" => {
                let exotic = match arg(args, 0) {
                    Ev::Object(o) => o.borrow().exotic_proto,
                    Ev::Null | Ev::Array(_) | Ev::Regex(_) | Ev::Func(_) => true,
                    _ => return Err(Thrown),
                };
                let obj = JsObject {
                    exotic_proto: exotic,
                    ..JsObject::default()
                };
                Ok(Ev::Object(Rc::new(RefCell::new(obj))))
            }
            // `Object.getPrototypeOf(x)` is a shared object (`Object.prototype`...): this evaluator has
            // no such objects, and a new one each time would compare unequal where Terser's are the same
            "getOwnPropertyDescriptors" => {
                let v = arg(args, 0);
                if matches!(v, Ev::Undef | Ev::Null | Ev::Func(_)) {
                    return Err(Thrown);
                }
                let mut all = JsObject::default();
                let mut keys = object_keys(&v)?;
                if matches!(v, Ev::Str(_) | Ev::Array(_)) {
                    keys.push(Rc::from("length"));
                }
                if matches!(v, Ev::Regex(_)) {
                    keys.push(Rc::from("lastIndex"));
                }
                for k in keys {
                    let d = call_static(
                        "Object",
                        "getOwnPropertyDescriptor",
                        &[v.clone(), Ev::Str(k.clone())],
                    )?;
                    all.set(k, d);
                }
                Ok(Ev::Object(Rc::new(RefCell::new(all))))
            }
            "getOwnPropertyDescriptor" => {
                let v = arg(args, 0);
                if matches!(v, Ev::Undef | Ev::Null | Ev::Func(_)) {
                    return Err(Thrown);
                }
                let k = to_property_key(&arg(args, 1));
                Ok(match own_property(&v, &k) {
                    None => Ev::Undef,
                    Some(value) => {
                        // `length` of a string or array and `lastIndex` of a regular expression are
                        // not enumerable; the characters of a string are read-only
                        let is_hidden = (&*k == "length" && matches!(v, Ev::Str(_) | Ev::Array(_)))
                            || matches!(v, Ev::Regex(_));
                        let is_str = matches!(v, Ev::Str(_));
                        let mut d = JsObject::default();
                        d.set(Rc::from("value"), value);
                        d.set(Rc::from("writable"), Ev::Bool(!is_str));
                        d.set(Rc::from("enumerable"), Ev::Bool(!is_hidden));
                        d.set(Rc::from("configurable"), Ev::Bool(!is_str && !is_hidden));
                        Ev::Object(Rc::new(RefCell::new(d)))
                    }
                })
            }
            _ => Err(Thrown),
        },
        _ => Err(Thrown),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_tags_are_checked_structurally() {
        for ok in [
            "en",
            "en-US",
            "EN-us",
            "zh-Hant-TW",
            "de-DE-1996",
            "nan",
            "Infinity",
            "en-u-ca-gregory",
            "en-x-a",
        ] {
            assert!(is_structurally_valid_language_tag(ok), "{ok}");
        }
        for bad in [
            "",
            "x",
            "0x1f",
            "true",
            "null",
            "a1b",
            "en_US",
            "en-",
            "-en",
            "en-US-US",
            "hello world",
            "en-u",
            "en-a-bc-a-de",
            "de-1996-1996",
            "abcdefghi",
            "x-private",
        ] {
            assert!(!is_structurally_valid_language_tag(bad), "{bad}");
        }
    }

    #[test]
    fn locale_case_mapping_leaves_what_it_cannot_know() {
        let s = |v: &str| Ev::str(v);
        assert!(locale_case_check("abc", &s("0x1f"), false).is_err());
        assert!(locale_case_check("abc", &Ev::Null, false).is_err());
        assert!(locale_case_check("abc", &Ev::array(vec![Ev::Num(1.0)]), true).is_err());
        assert_eq!(locale_case_check("abc", &s("en"), false), Ok(false));
        assert_eq!(locale_case_check("abc", &s("tr"), false), Ok(true));
        assert!(locale_case_check("\u{3b1}", &s("el"), true).is_err());
        assert_eq!(locale_case_check("\u{3b1}", &s("el"), false), Ok(false));
        assert_eq!(locale_case_check("ij", &s("lt"), true), Ok(false));
        assert!(locale_case_check("\u{cc}", &s("lt"), false).is_err());
        assert!(locale_case_check("I\u{300}", &s("lt"), false).is_err());
        assert!(locale_case_check("i\u{307}", &s("lt"), true).is_err());
        assert_eq!(locale_case_check("\u{307}", &s("lt"), true), Ok(false));
        assert_eq!(turkic_lowercase("I\u{130}\u{131}i"), "\u{131}i\u{131}i");
    }

    fn call(recv: Ev, key: &str, args: &[Ev]) -> R {
        call_method(&recv, key, args)
    }
    fn text(v: R) -> String {
        match v {
            Ok(v) => to_js_string(&v),
            Err(_) => "<left alone>".into(),
        }
    }

    #[test]
    fn locale_compare_knows_the_ascii_collation_of_icu() {
        let cmp = |a: &str, b: &str| text(call(Ev::str(a), "localeCompare", &[Ev::str(b)]));
        assert_eq!(cmp("a", "B"), "-1");
        assert_eq!(cmp("B", "a"), "1");
        assert_eq!(cmp("a", "A"), "-1");
        assert_eq!(cmp("A", "a"), "1");
        assert_eq!(cmp("-", "_"), "1");
        assert_eq!(cmp("a b", "ab"), "-1");
        assert_eq!(cmp("10", "9"), "-1");
        assert_eq!(cmp("a", "a\u{1}"), "0");
        assert_eq!(cmp("Z", "a"), "1");
        assert_eq!(cmp("", "a"), "-1");
        assert_eq!(cmp("a1", "a"), "1");
        // text beyond ASCII needs the collation tables of ICU
        assert_eq!(cmp("\u{e9}", "e"), "<left alone>");
        let with = |loc: Ev, opts: Option<Ev>| {
            let mut args = vec![Ev::str("a"), loc];
            args.extend(opts);
            text(call(Ev::str("b"), "localeCompare", &args))
        };
        assert_eq!(with(Ev::str("en-GB"), None), "1");
        assert_eq!(with(Ev::str("sv"), None), "1");
        assert_eq!(with(Ev::str("xx"), None), "1");
        assert_eq!(with(Ev::str("tr"), None), "<left alone>");
        assert_eq!(with(Ev::str("sr-Latn"), None), "<left alone>");
        assert_eq!(with(Ev::str("en-u-co-phonebk"), None), "<left alone>");
        assert_eq!(with(Ev::str("en_US"), None), "<left alone>");
        assert_eq!(
            with(Ev::Undef, Some(Ev::Object(Default::default()))),
            "<left alone>"
        );
        assert_eq!(
            with(Ev::array(vec![Ev::str("de"), Ev::str("tr")]), None),
            "1"
        );
    }

    #[test]
    fn regexp_and_object_called_as_functions() {
        let re = |src: &str, flags: &str| Ev::Regex(Rc::new(JsRegExp::new(src, flags)));
        // the same object comes back when there are no new flags
        let r = re("a", "g");
        let same = call(r.clone(), "constructor", std::slice::from_ref(&r)).unwrap();
        assert!(r.same_object(&same));
        assert_eq!(text(call(re("a", ""), "constructor", &[])), "/(?:)/");
        assert_eq!(
            text(call(re("a", ""), "constructor", &[Ev::Num(10.0)])),
            "/10/"
        );
        assert_eq!(
            text(call(
                re("a", ""),
                "constructor",
                &[re("b\\/c", "i"), Ev::str("g")]
            )),
            "/b\\/c/g"
        );
        assert_eq!(
            text(call(re("a", ""), "constructor", &[re("b", "iu")])),
            "/b/iu"
        );
        assert_eq!(
            text(call(
                re("a", ""),
                "constructor",
                &[Ev::str("a"), Ev::str("gg")]
            )),
            "<left alone>"
        );
        assert_eq!(
            text(call(re("a", ""), "constructor", &[Ev::str("("), Ev::Undef])),
            "<left alone>"
        );
        let o = Ev::Object(Default::default());
        let same = call(o.clone(), "constructor", std::slice::from_ref(&o)).unwrap();
        assert!(o.same_object(&same));
        assert!(matches!(
            call(o.clone(), "constructor", &[]),
            Ok(Ev::Object(_))
        ));
        assert!(matches!(
            call(o.clone(), "constructor", &[Ev::Null]),
            Ok(Ev::Object(_))
        ));
        assert!(call(o, "constructor", &[Ev::Num(1.0)]).is_err());
    }

    #[test]
    fn turkic_lowercase_keeps_the_final_sigma_and_the_dots() {
        let lower =
            |s: &str, loc: &str| text(call(Ev::str(s), "toLocaleLowerCase", &[Ev::str(loc)]));
        assert_eq!(lower("A\u{3a3}", "tr"), "a\u{3c2}");
        assert_eq!(lower("\u{3a3}A", "az"), "\u{3c3}a");
        assert_eq!(lower("I\u{130}", "tr"), "\u{131}i");
        assert_eq!(lower("I\u{307}", "tr"), "i");
        assert_eq!(lower("i\u{307}", "az"), "i\u{307}");
        // a dot above that may belong to an `I` further left is not modelled
        assert_eq!(lower("I\u{323}\u{307}", "tr"), "<left alone>");
        assert_eq!(lower("I\u{307}\u{307}I", "tr"), "<left alone>");
        assert_eq!(lower("\u{307}I", "tr"), "\u{307}\u{131}");
        assert_eq!(
            text(call(Ev::str("i"), "toLocaleUpperCase", &[Ev::str("tr")])),
            "\u{130}"
        );
        // only the first locale of a list is read
        assert_eq!(
            text(call(
                Ev::str("I"),
                "toLocaleLowerCase",
                &[Ev::array(vec![Ev::str("tr"), Ev::str("x")])]
            )),
            "\u{131}"
        );
        assert_eq!(
            text(call(
                Ev::str("I"),
                "toLocaleLowerCase",
                &[Ev::array(vec![Ev::str("x"), Ev::str("tr")])]
            )),
            "<left alone>"
        );
    }

    #[test]
    fn a_regexp_has_the_own_property_last_index() {
        let r = Ev::Regex(Rc::new(JsRegExp::new("a", "g")));
        assert_eq!(
            text(call_static(
                "Object",
                "getOwnPropertyNames",
                std::slice::from_ref(&r)
            )),
            "lastIndex"
        );
        assert_eq!(
            text(call_static("Object", "keys", std::slice::from_ref(&r))),
            ""
        );
        let d = call_static(
            "Object",
            "getOwnPropertyDescriptor",
            &[r.clone(), Ev::str("lastIndex")],
        )
        .unwrap();
        assert_eq!(
            text(call_static("Object", "keys", std::slice::from_ref(&d))),
            "value,writable,enumerable,configurable"
        );
        assert_eq!(
            text(call_static(
                "Object",
                "hasOwn",
                &[r.clone(), Ev::str("lastIndex")]
            )),
            "true"
        );
        assert!(matches!(
            call_static(
                "Object",
                "getOwnPropertyDescriptor",
                &[r.clone(), Ev::str("source")]
            ),
            Ok(Ev::Undef)
        ));
        assert!(call_static("Object", "getOwnPropertyDescriptors", &[r]).is_ok());
    }

    #[test]
    fn an_object_with_another_prototype_is_left_alone() {
        let plain = call_static("Object", "create", &[Ev::Object(Default::default())]).unwrap();
        assert_eq!(
            text(call(plain.clone(), "toString", &[])),
            "[object Object]"
        );
        for proto in [
            Ev::Null,
            Ev::array(vec![]),
            Ev::Regex(Rc::new(JsRegExp::new("a", ""))),
        ] {
            let o = call_static("Object", "create", &[proto]).unwrap();
            assert_eq!(text(call(o.clone(), "toString", &[])), "<left alone>");
            // and so is an object that inherits from it
            let child = call_static("Object", "create", &[o]).unwrap();
            assert_eq!(text(call(child, "valueOf", &[])), "<left alone>");
        }
        assert!(call_static("Object", "create", &[Ev::Num(1.0)]).is_err());
        assert!(call_static("Object", "getPrototypeOf", &[plain]).is_err());
    }

    #[test]
    fn a_hole_in_the_locale_list_is_not_visited() {
        // `"a".toLocaleUpperCase(Array(1))`: CanonicalizeLocaleList skips the hole
        let holey = Ev::array(vec![Ev::Hole]);
        assert_eq!(text(call(Ev::str("a"), "toLocaleUpperCase", &[holey])), "A");
    }

    #[test]
    fn big_strings_are_not_built() {
        // Terser would build them and drop them for being longer than the expression
        assert!(call(Ev::str("ab"), "repeat", &[Ev::Num(10_000_000.0)]).is_err());
        assert!(call(Ev::str("ab"), "repeat", &[Ev::Num(1e9)]).is_err());
        assert!(call(Ev::str("ab"), "repeat", &[Ev::Num(-1.0)]).is_err());
        assert!(call(Ev::str("ab"), "padEnd", &[Ev::Num(20_000_000.0)]).is_err());
        assert!(call(Ev::str(""), "repeat", &[Ev::Num(1e9)]).is_ok());
        assert!(call(Ev::array(vec![]), "constructor", &[Ev::Num(20_000_000.0)]).is_err());
        assert!(call(Ev::array(vec![]), "constructor", &[Ev::Num(1.5)]).is_err());
        assert!(call(Ev::array(vec![]), "constructor", &[Ev::Num(-1.0)]).is_err());
    }

    #[test]
    fn array_holes_are_skipped_where_the_language_skips_them() {
        let holes = || call(Ev::array(vec![]), "constructor", &[Ev::Num(3.0)]).unwrap();
        assert_eq!(text(call(holes(), "indexOf", &[Ev::Undef])), "-1");
        assert_eq!(text(call(holes(), "lastIndexOf", &[Ev::Undef])), "-1");
        assert_eq!(text(call(holes(), "includes", &[Ev::Undef])), "true");
        assert_eq!(text(call(holes(), "join", &[Ev::str("-")])), "--");
        assert_eq!(text(call(holes(), "flat", &[])), "");
        assert_eq!(text(call(holes(), "at", &[Ev::Num(1.0)])), "undefined");
        assert_eq!(text(call_static("Object", "keys", &[holes()])), "");
        assert_eq!(
            text(call_static("Object", "hasOwn", &[holes(), Ev::Num(0.0)])),
            "false"
        );
        assert_eq!(
            text(call_static("Object", "getOwnPropertyNames", &[holes()])),
            "length"
        );
        let sliced = call(holes(), "slice", &[Ev::Num(1.0)]).unwrap();
        assert_eq!(text(call(sliced, "indexOf", &[Ev::Undef])), "-1");
    }

    #[test]
    fn functions_are_replacement_values_that_return_undefined() {
        let f = Ev::Func(Rc::new(JsFunc {
            node: crate::node::Node::new(crate::kinds::Kind::Function, &[]),
        }));
        assert_eq!(
            text(call(Ev::str("abc"), "replace", &[Ev::str("b"), f.clone()])),
            "aundefinedc"
        );
        let re = Ev::Regex(Rc::new(JsRegExp::new("b", "g")));
        assert_eq!(
            text(call(Ev::str("abcb"), "replace", &[re, f])),
            "aundefinedcundefined"
        );
    }

    #[test]
    fn a_runaway_regexp_is_left_alone() {
        // catastrophic backtracking: V8 would run for minutes, the port gives up at its step limit
        let slow = || Ev::Regex(Rc::new(JsRegExp::new("^(a+)+$", "")));
        let subject = Ev::string(format!("{}b", "a".repeat(40)));
        assert!(call(slow(), "test", std::slice::from_ref(&subject)).is_err());
        assert!(call(subject.clone(), "search", &[slow()]).is_err());
        assert!(call(subject.clone(), "split", &[slow()]).is_err());
        assert!(call(subject.clone(), "match", &[slow()]).is_err());
        assert!(
            call(
                Ev::str(""),
                "split",
                &[Ev::Regex(Rc::new(JsRegExp::new("^(a*)*$", "")))]
            )
            .is_ok()
        );
    }

    #[test]
    fn strings_and_primitives_have_own_properties_too() {
        let own = |v: Ev, k: &str| text(call_static("Object", "hasOwn", &[v, Ev::str(k)]));
        assert_eq!(own(Ev::Num(1.0), "a"), "false");
        assert_eq!(own(Ev::Bool(true), "a"), "false");
        assert_eq!(own(Ev::str("ab"), "1"), "true");
        assert_eq!(own(Ev::str("ab"), "length"), "true");
        assert_eq!(own(Ev::str("ab"), "2"), "false");
        assert_eq!(text(call(Ev::str(""), "split", &[Ev::str(",")])), "");
        assert_eq!(
            text(
                call(Ev::str(""), "split", &[Ev::str(",")]).map(|a| Ev::Num(match a {
                    Ev::Array(a) => a.borrow().len() as f64,
                    _ => -1.0,
                }))
            ),
            "1"
        );
        assert!(matches!(
            call_static(
                "Object",
                "getOwnPropertyDescriptor",
                &[Ev::Num(1.0), Ev::str("a")]
            ),
            Ok(Ev::Undef)
        ));
        assert!(static_property("Math", "NOPE").is_none());
        assert!(matches!(
            static_property("Number", "MAX_SAFE_VALUE"),
            Some(Ev::Undef)
        ));
    }

    #[test]
    fn a_function_has_the_own_keys_terser_gives_it() {
        let f = Ev::Func(Rc::new(JsFunc {
            node: crate::node::Node::new(crate::kinds::Kind::Function, &[]),
        }));
        assert_eq!(
            text(call_static("Object", "keys", std::slice::from_ref(&f))),
            "node,toString"
        );
        assert!(call_static("Object", "getOwnPropertyNames", std::slice::from_ref(&f)).is_err());
        assert!(call_static("Object", "keys", &[Ev::Hole]).is_err());
    }
}
