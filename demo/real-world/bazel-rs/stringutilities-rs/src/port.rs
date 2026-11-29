//! The Rust port of `com.google.devtools.build.lib.util.StringUtilities`: small string helpers of
//! Bazel's own code (replace a literal, byte counts for display, control characters, capitalize).
//!
//! `joinLines` is overloaded and stays in Java. Java strings are UTF-16, but every function here
//! only looks at whole characters, so a Rust `str` gives the same answer for well-formed text.

#![forbid(unsafe_code)]

/// Port of `replaceAllLiteral` (`StringUtilities.java:70`): every occurrence of `literal` in
/// `input` replaced, `input` itself when `literal` is empty.
pub fn replace_all_literal(
    input: String,
    literal: String,
    replacement: String,
) -> Result<String, String> {
    if literal.is_empty() {
        return Ok(input);
    }
    Ok(input.replace(&literal, &replacement))
}

/// Port of `prettyPrintBytes` (`StringUtilities.java:96`): `"21MB"`, decimal units, cut (not
/// rounded) to a whole number; a count above `i32::MAX` GB saturates as Java's `(int)` cast does.
pub fn pretty_print_bytes(bytes: i64) -> Result<String, String> {
    let b = bytes as f64;
    Ok(if b < 1e4 {
        format!("{bytes}B")
    } else if b < 1e7 {
        format!("{}KB", (b / 1e3) as i32)
    } else if b < 1e11 {
        format!("{}MB", (b / 1e6) as i32)
    } else {
        format!("{}GB", (b / 1e9) as i32)
    })
}

/// Port of `bytesCountToDisplayString` (`StringUtilities.java:118`): `"1.5 KiB"`, binary units
/// with one decimal (half to even on the exact value, as `DecimalFormat("0.0")` does).
pub fn bytes_count_to_display_string(bytes: i64) -> Result<String, String> {
    if bytes < 0 {
        return Err("IllegalArgumentException: null".into());
    }
    if bytes < 1024 {
        return Ok(format!("{bytes} B"));
    }
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    let mut unit = 0;
    let mut value = bytes;
    while unit + 1 < UNITS.len() && value >= (1 << 20) {
        value >>= 10;
        unit += 1;
    }
    Ok(format!("{:.1} {}", value as f64 / 1024.0, UNITS[unit]))
}

/// Port of `sanitizeControlChars` (`StringUtilities.java:139`): `\r` becomes `\\r`, the other
/// control characters (0-31, 127; `\n` and `\t` among them) become `<?>`.
pub fn sanitize_control_chars(message: String) -> Result<String, String> {
    let mut out = String::with_capacity(message.len());
    for c in message.chars() {
        match c {
            '\r' => out.push_str("\\r"),
            '\u{0}'..='\u{1f}' | '\u{7f}' => out.push_str("<?>"),
            c => out.push(c),
        }
    }
    Ok(out)
}

/// Port of `capitalize` (`StringUtilities.java:144`): the first character upper-cased when it is
/// an ASCII letter (`Ascii.toUpperCase`); an empty string throws in Java (the message is JDK 21's `substring` one).
pub fn capitalize(s: String) -> Result<String, String> {
    let mut chars = s.chars();
    match chars.next() {
        None => {
            Err("StringIndexOutOfBoundsException: Range [0, 1) out of bounds for length 0".into())
        }
        Some(first) => Ok(format!("{}{}", first.to_ascii_uppercase(), chars.as_str())),
    }
}
