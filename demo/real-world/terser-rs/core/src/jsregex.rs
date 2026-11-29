//! `new RegExp(source, flags)` and `RegExp.prototype.test` for the regular expressions that options
//! carry (`comments: /@license/i`, `keep_fnames`, `mangle.properties.regex`): the matcher of
//! [`crate::js_regex`] plus the `lastIndex` that `g` and `y` expressions keep between calls.
//!
//! Not supported: `\p{..}` property escapes and `\q{..}` class strings (an error, with a message that says so);
//! and a match that needs more than [`DEPTH`] nested steps, which counts as no match.
use crate::js;
use crate::js_regex::Regex;
use std::cell::Cell;

/// Nested matcher calls allowed: a few thousand characters of a comment through `.*`. A level takes
/// some hundred bytes of stack: the limit keeps the nesting within the 8 MB of a main thread.
const DEPTH: usize = 10_000;

pub struct JsRegex {
    re: Regex,
    global: bool,
    sticky: bool,
    /// The `u` or `v` flag: a `lastIndex` inside a surrogate pair starts at the pair.
    unicode: bool,
    last_index: Cell<usize>,
}

impl JsRegex {
    /// `new RegExp(source, flags)`; the error is the message V8 throws with.
    pub fn new(source: &str, flags: &str) -> Result<JsRegex, String> {
        let mut re = Regex::compile(source, flags).map_err(|f| f.message)?;
        // no limit on steps: a catastrophic pattern runs as long as it does in JavaScript
        re.set_limits(usize::MAX, DEPTH);
        Ok(JsRegex {
            re,
            global: flags.contains('g'),
            sticky: flags.contains('y'),
            unicode: flags.contains('u') || flags.contains('v'),
            last_index: Cell::new(0),
        })
    }

    /// `re.test(str)`, including the `lastIndex` of a global or sticky regular expression.
    pub fn test(&self, s: &str) -> bool {
        let input = js::units(s);
        let uses_last_index = self.global || self.sticky;
        let start = if uses_last_index {
            self.last_index.get()
        } else {
            0
        };
        if start > input.len() {
            self.last_index.set(0);
            return false;
        }
        let in_pair = self.unicode
            && start > 0
            && start < input.len()
            && (0xDC00..0xE000).contains(&input[start])
            && (0xD800..0xDC00).contains(&input[start - 1]);
        let start = if in_pair { start - 1 } else { start };
        let found = if self.sticky {
            self.re.match_at(&input, start)
        } else {
            self.re.find(&input, start)
        };
        if uses_last_index {
            self.last_index
                .set(found.as_ref().map_or(0, |m| m.caps[0].map_or(0, |c| c.1)));
        }
        found.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(re: &str, flags: &str, s: &str) -> bool {
        JsRegex::new(re, flags).map(|r| r.test(s)).unwrap_or(false)
    }

    #[test]
    fn matches_like_javascript() {
        assert!(t("@license", "i", "x @LICENSE y"));
        assert!(!t("@license", "", "x @LICENSE y"));
        assert!(t("^\\**!", "", "**! hi"));
        assert!(!t("^\\**!", "", " **! hi"));
        assert!(t("a(b|c)+d", "", "xabcbd"));
        assert!(t("(?<![a-z])foo\\b", "", "x foo"));
        assert!(!t("(?<![a-z])foo\\b", "", "xfoo"));
        assert!(t("^(?:a|ab)$", "", "ab"));
        assert!(t("\\d{2,3}", "", "a12"));
        assert!(t("a{", "", "a{"));
        assert!(t("(a)\\1", "", "aa"));
        assert!(t("^\\s*$", "m", "a\n  \nb"));
    }

    #[test]
    fn a_global_regexp_keeps_its_last_index() {
        let r = JsRegex::new("a", "g").unwrap();
        assert!(r.test("a"));
        assert!(!r.test("a"));
        assert!(r.test("a"));
    }
}
