//! The Rust port of `com.google.devtools.build.lib.util.GccParamFileEscaper.escapeString`: a
//! string escaped for a gcc or clang param file. `escapeAll` (a lazy view) stays in Java.

#![forbid(unsafe_code)]

/// Port of `escapeString` (`GccParamFileEscaper.java:64`, `escape` at line 40): `''` for an empty
/// string, else a backslash before each of `'`, `"`, `\`, space, tab, CR, LF, form feed and
/// vertical tab.
pub fn escape_string(unescaped: String) -> Result<String, String> {
    if unescaped.is_empty() {
        return Ok("''".into());
    }
    let mut out = String::with_capacity(unescaped.len() + 4);
    for c in unescaped.chars() {
        if matches!(
            c,
            '\'' | '"' | '\\' | ' ' | '\t' | '\r' | '\n' | '\u{c}' | '\u{b}'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    Ok(out)
}
