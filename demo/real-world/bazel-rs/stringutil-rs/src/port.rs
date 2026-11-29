//! The Rust port of `com.google.devtools.build.lib.util.StringUtil`: error-message helpers of
//! Bazel (nested messages, thousands separators, ordinals).
//!
//! `joinEnglishList` (overloaded), `joinEnglishListSingleQuoted` (any `Object`) and
//! `listItemsWithLimit` (a `StringBuilder`) stay in Java.
//!
//! Java's `String.strip`, `isBlank` and `indent` decide what white space is with
//! `Character.isWhitespace`, which is not Rust's `char::is_whitespace`: it leaves out the
//! no-break spaces (U+00A0, U+2007, U+202F) and U+0085, and takes U+001C to U+001F.

#![forbid(unsafe_code)]

/// `Character.isWhitespace(c)`.
fn is_java_whitespace(c: char) -> bool {
    matches!(c,
        '\u{9}'..='\u{d}' | '\u{1c}'..='\u{1f}' | ' ' | '\u{1680}' | '\u{2000}'..='\u{2006}'
        | '\u{2008}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{205f}' | '\u{3000}')
}

/// Port of `formatNested` (`StringUtil.java:37`): `prefix:` and the child message under it,
/// every line indented by two spaces; `prefix` alone for a missing or blank message.
pub fn format_nested(prefix: String, child_message: Option<String>) -> Result<String, String> {
    let Some(child) = child_message.filter(|c| !c.chars().all(is_java_whitespace)) else {
        return Ok(prefix);
    };
    let normalized = prefix.trim_end_matches(is_java_whitespace);
    let normalized = normalized.strip_suffix(':').unwrap_or(normalized);
    let child = child.trim_matches(is_java_whitespace);
    // `String.indent(2)`: lines split at \n, \r or \r\n, each gets two spaces and a final \n.
    let mut indented = String::with_capacity(child.len() + 8);
    let mut rest = child;
    while !rest.is_empty() {
        let end = rest.find(['\n', '\r']).unwrap_or(rest.len());
        indented.push_str("  ");
        indented.push_str(&rest[..end]);
        indented.push('\n');
        let after = &rest[end..];
        rest = if let Some(r) = after.strip_prefix("\r\n") {
            r
        } else {
            after.get(1..).unwrap_or("")
        };
    }
    Ok(format!(
        "{normalized}:\n{}",
        indented.trim_end_matches(is_java_whitespace)
    ))
}

/// Port of `formatCount` (`StringUtil.java:67`): `10000` is `10,000`; smaller numbers (and all
/// negative ones) stay plain.
pub fn format_count(count: i64) -> Result<String, String> {
    if count < 10_000 {
        return Ok(count.to_string());
    }
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    Ok(out)
}

/// Port of `ordinal` (`StringUtil.java:158`): only 1, 2 and 3 get a suffix of their own, so 11 is
/// `11th` and 21 is `21th`, as in Bazel.
pub fn ordinal(number: i64) -> Result<String, String> {
    Ok(match number {
        1 => "1st".into(),
        2 => "2nd".into(),
        3 => "3rd".into(),
        n => format!("{n}th"),
    })
}
