//! The Rust port of `com.google.devtools.build.lib.util.ShellEscaper.escapeString`: a string
//! quoted for a POSIX shell only when it has to be. `escapeAll` (a lazy view of an `Iterable`) and
//! `escapeJoinAll` (overloaded, `Appendable` and `Joiner` parameters) stay in Java.

#![forbid(unsafe_code)]

/// `SAFECHAR_MATCHER`: ASCII letters and digits and `@%-_+:,./`.
fn safe(c: char) -> bool {
    c.is_ascii_alphanumeric() || "@%-_+:,./".contains(c)
}

/// Port of `escapeString` (`ShellEscaper.java:113`, `escape` at line 100): `''` for an empty
/// string, the string itself when every character is safe (a `~` too, but not first), else
/// single quotes with each `'` written as `'\''`.
pub fn escape_string(unescaped: String) -> Result<String, String> {
    let s = unescaped;
    if s.is_empty() {
        return Ok("''".into());
    }
    if s.chars().all(safe) || (s.chars().all(|c| safe(c) || c == '~') && !s.starts_with('~')) {
        return Ok(s);
    }
    Ok(format!("'{}'", s.replace('\'', "'\\''")))
}
