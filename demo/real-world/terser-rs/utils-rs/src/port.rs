//! The Rust port of `lib/utils/`.
//!
//! Replace each `unimplemented!` with the port of the source function. Return `Err` where
//! the source throws or raises: the caller gets an error there too. After changing a
//! signature, run `rust-anything refresh` to regenerate the bindings. `rust-anything diff` checks
//! behavior against what the source recorded.

#![forbid(unsafe_code)]

use crate::js;
use serde_json::Value;

/// JS `String(value)` for a value that came over the bridge, as UTF-16 units.
fn to_units(value: &Value) -> Vec<u16> {
    if js::is_undefined(value) {
        return "undefined".encode_utf16().collect();
    }
    if let Some(units) = js::string_units(value) {
        return units;
    }
    if let Some(n) = js::as_number(value).filter(|_| value.is_object()) {
        return js::number_to_string(n).encode_utf16().collect();
    }
    match value {
        Value::Null => "null".encode_utf16().collect(),
        Value::Bool(b) => b.to_string().encode_utf16().collect(),
        Value::Number(n) => js::number_to_string(n.as_f64().unwrap_or(f64::NAN))
            .encode_utf16()
            .collect(),
        Value::Array(items) => {
            let mut out = Vec::new();
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(u16::from(b','));
                }
                if !(item.is_null() || js::is_undefined(item)) {
                    out.extend(to_units(item));
                }
            }
            out
        }
        // recorded-literal: the tag Object.prototype.toString gives every plain object
        _ => "[object Object]".encode_utf16().collect(),
    }
}

/// The message V8 gives for `value.method(...)` when `value` has no such method.
fn no_method(value: &Value, name: &str, method: &str) -> String {
    if value.is_null() {
        format!("Cannot read properties of null (reading '{method}')")
    } else if js::is_undefined(value) {
        format!("Cannot read properties of undefined (reading '{method}')")
    } else {
        format!("{name}.{method} is not a function")
    }
}

fn units_of(value: &Value, name: &str, method: &str) -> Result<Vec<u16>, String> {
    js::string_units(value).ok_or_else(|| no_method(value, name, method))
}

/// JS `/\s/`: the ECMAScript WhiteSpace and LineTerminator code points.
fn is_js_space(u: u16) -> bool {
    matches!(u, 0x09..=0x0d | 0x20 | 0xa0 | 0x1680 | 0x2000..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff)
}

/// Port of `regexp_is_safe` (`lib/utils/index.js:247`): `/^[\\/|\0\s\w^$.[\]()]*$/.test(source)`.
pub fn regexp_is_safe(source: Value) -> Result<Value, String> {
    let safe = to_units(&source).into_iter().all(|u| {
        is_js_space(u)
            || u == 0
            || (u < 0x80 && {
                let c = u as u8 as char;
                c.is_ascii_alphanumeric() || "_\\/|^$.[]()".contains(c)
            })
    });
    Ok(Value::Bool(safe))
}

/// Port of `characters` (`lib/utils/index.js:48`): `str.split("")`, one string per UTF-16 unit.
pub fn characters(str: Value) -> Result<Value, String> {
    let units = units_of(&str, "str", "split")?;
    Ok(Value::Array(
        units.iter().map(|u| js::utf16_string(&[*u])).collect(),
    ))
}

/// SameValueZero on two values that came over the bridge. Objects and arrays are never the
/// same object as another one that arrived separately.
fn same_value_zero(a: &Value, b: &Value) -> bool {
    if js::is_undefined(a) || js::is_undefined(b) {
        return js::is_undefined(a) && js::is_undefined(b);
    }
    if let (Some(x), Some(y)) = (js::string_units(a), js::string_units(b)) {
        return x == y;
    }
    match (js::as_number(a), js::as_number(b)) {
        (Some(x), Some(y)) if a.is_number() || a.is_object() => {
            return x == y || (x.is_nan() && y.is_nan());
        }
        _ => {}
    }
    matches!((a, b), (Value::Null, Value::Null))
        || matches!((a, b), (Value::Bool(x), Value::Bool(y)) if x == y)
}

/// Port of `member` (`lib/utils/index.js:52`): `array.includes(name)`, for arrays and strings.
pub fn member(name: Value, array: Value) -> Result<Value, String> {
    match &array {
        Value::Array(items) => Ok(Value::Bool(items.iter().any(|x| same_value_zero(x, &name)))),
        _ => {
            let haystack = units_of(&array, "array", "includes")?;
            let needle = to_units(&name);
            Ok(Value::Bool(
                needle.is_empty()
                    || haystack
                        .windows(needle.len())
                        .any(|w| w == needle.as_slice()),
            ))
        }
    }
}

/// Port of `regexp_source_fix` (`lib/utils/index.js:231`): escapes the line terminators and
/// `\0` that V8 leaves raw in a regexp's source, unless a backslash already escapes them.
pub fn regexp_source_fix(source: Value) -> Result<Value, String> {
    let units = units_of(&source, "source", "replace")?;
    let mut out: Vec<u16> = Vec::with_capacity(units.len());
    for (offset, &u) in units.iter().enumerate() {
        let name: &str = match u {
            0 => "0",
            0x0a => "n",
            0x0d => "r",
            0x2028 => "u2028",
            0x2029 => "u2029",
            _ => {
                out.push(u);
                continue;
            }
        };
        let back = u16::from(b'\\');
        let escaped = offset >= 1
            && units[offset - 1] == back
            && (offset < 2 || units[offset - 2] != back || {
                // `/(?:^|[^\\])(?:\\{2})*$/` on the text before the backslash: an even run.
                let run = units[..offset - 1]
                    .iter()
                    .rev()
                    .take_while(|&&c| c == back)
                    .count();
                run % 2 == 0
            });
        if !escaped {
            out.push(back);
        }
        out.extend(name.encode_utf16());
    }
    Ok(js::utf16_string(&out))
}

/// Port of `sort_regexp_flags` (`lib/utils/index.js:250`): known flags in `dgimsuyv` order, then
/// any others in the order they first appear.
pub fn sort_regexp_flags(flags: Value) -> Result<Value, String> {
    let units = units_of(&flags, "flags", "split")?;
    let mut seen: Vec<u16> = Vec::new();
    for u in units {
        if !seen.contains(&u) {
            seen.push(u);
        }
    }
    let mut out: Vec<u16> = Vec::new();
    for known in "dgimsuyv".bytes().map(u16::from) {
        if seen.contains(&known) {
            out.push(known);
        }
    }
    out.extend(
        seen.iter()
            .filter(|u| !"dgimsuyv".bytes().any(|k| u16::from(k) == **u)),
    );
    Ok(js::utf16_string(&out))
}

/// `props[key]` as `String(...)` would print it, for the `props` values a template gets.
fn lookup(props: &Value, key: &[u16]) -> Vec<u16> {
    let key_text = String::from_utf16_lossy(key);
    let proto = |ctor: &str| -> Option<Vec<u16>> {
        let text = match key_text.as_str() {
            "toString"
            | "toLocaleString"
            | "valueOf"
            | "hasOwnProperty"
            | "isPrototypeOf"
            | "propertyIsEnumerable"
            | "__defineGetter__"
            | "__defineSetter__"
            | "__lookupGetter__"
            | "__lookupSetter__" => {
                format!("function {key_text}() {{ [native code] }}")
            }
            "constructor" => format!("function {ctor}() {{ [native code] }}"),
            "__proto__" => "[object Object]".to_string(),
            _ => return None,
        };
        Some(text.encode_utf16().collect())
    };
    let undefined = || "undefined".encode_utf16().collect::<Vec<u16>>();
    let index = key_text
        .parse::<usize>()
        .ok()
        .filter(|i| i.to_string() == key_text);
    match props {
        Value::Object(map)
            if !js::is_undefined(props)
                && js::as_number(props).is_none()
                && js::string_units(props).is_none() =>
        {
            match map.get(&key_text) {
                Some(v) => to_units(v),
                None => proto("Object").unwrap_or_else(undefined),
            }
        }
        Value::Array(items) => match (index, key_text.as_str()) {
            (Some(i), _) => {
                items
                    .get(i)
                    .filter(|v| !v.is_null() || true)
                    .map_or_else(undefined, |v| {
                        if js::is_undefined(v) {
                            undefined()
                        } else {
                            to_units(v)
                        }
                    })
            }
            (_, "length") => items.len().to_string().encode_utf16().collect(),
            _ => proto("Array").unwrap_or_else(undefined),
        },
        _ if js::string_units(props).is_some() => {
            let units = js::string_units(props).unwrap_or_default();
            match (index, key_text.as_str()) {
                (Some(i), _) => units.get(i).map_or_else(undefined, |u| vec![*u]),
                (_, "length") => units.len().to_string().encode_utf16().collect(),
                _ => proto("String").unwrap_or_else(undefined),
            }
        }
        Value::Bool(_) => proto("Boolean").unwrap_or_else(undefined),
        _ => proto("Number").unwrap_or_else(undefined),
    }
}

/// JS truthiness of a value that came over the bridge.
fn truthy(value: &Value) -> bool {
    if js::is_undefined(value) {
        return false;
    }
    if let Some(units) = js::string_units(value) {
        return !units.is_empty();
    }
    if let Some(n) = js::as_number(value) {
        return !(n == 0.0 || n.is_nan());
    }
    !matches!(value, Value::Null | Value::Bool(false))
}

/// Port of `string_template` (`lib/utils/index.js:147`):
/// `text.replace(/{(.+?)}/g, (str, p) => props && props[p])`.
pub fn string_template(text: Value, props: Value) -> Result<Value, String> {
    let units = units_of(&text, "text", "replace")?;
    let is_terminator = |u: u16| matches!(u, 0x0a | 0x0d | 0x2028 | 0x2029);
    let (open, close) = (u16::from(b'{'), u16::from(b'}'));
    let mut out: Vec<u16> = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        if units[i] == open {
            // `.+?` takes one unit (any but a line terminator, `}` included), then more until `}`.
            let mut end = None;
            let mut k = i + 1;
            if k < units.len() && !is_terminator(units[k]) {
                k += 1;
                while k < units.len() && !is_terminator(units[k]) {
                    if units[k] == close {
                        end = Some(k);
                        break;
                    }
                    k += 1;
                }
            }
            if let Some(end) = end {
                let key = &units[i + 1..end];
                if truthy(&props) {
                    out.extend(lookup(&props, key));
                } else {
                    out.extend(to_units(&props));
                }
                i = end + 1;
                continue;
            }
        }
        out.push(units[i]);
        i += 1;
    }
    Ok(js::utf16_string(&out))
}
