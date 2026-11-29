//! A backtracking matcher for ECMAScript regular expressions, enough for what `Terser`'s `unsafe`
//! evaluation of `RegExp.prototype.test` and `String.prototype.{match,replace,search,split}` needs,
//! and for the regular expressions given in options (`comments`, `keep_fnames`, `mangle.properties.regex`).
//! Terser only builds a `RegExp` for a literal whose source has no quantifiers, escapes of letters
//! other than `\w \s \d \b`..., or groups with `?` (`regexp_is_safe`), but a string argument to
//! `match` or `search` becomes a `RegExp` with any syntax, so the whole syntax is supported:
//! alternation, groups (capturing, non-capturing, named), lookahead and lookbehind, back-references
//! (numbered and named), classes, `\d \w \s \b`, greedy and lazy quantifiers, flags `g i m s u y d`
//! (Annex B's legacy escapes too). Not supported (`Err(Unsupported)`: the caller then leaves the
//! expression alone): the scripts and the binary properties of `\p{..}` (the General_Category values are
//! implemented, from a table that `scripts/check-coverage/regex/gen-gc.mjs` writes from Node) and `\q{..}` class
//! strings of the `v` flag.
//!
//! Syntax errors carry V8's message (`Failure::message`), as `new RegExp` throws it.
use crate::js;

/// Why a pattern did not compile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegexError {
    /// A `SyntaxError` in the engine.
    Invalid,
    /// Valid ECMAScript that this matcher does not implement.
    Unsupported,
}

/// A pattern that did not compile: the kind and the text `new RegExp(source, flags)` throws with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub kind: RegexError,
    pub message: String,
}

/// The flags in the order `RegExp.prototype.flags` reports them (`dgimsuvy`); unknown flags are
/// kept at the end so that validation can reject them.
pub fn canonical_flags(flags: &str) -> String {
    let mut out = String::new();
    for f in "dgimsuvy".chars() {
        if flags.contains(f) {
            out.push(f);
        }
    }
    for c in flags.chars() {
        if !"dgimsuvy".contains(c) {
            out.push(c);
        }
    }
    out
}

fn flags_valid(flags: &str) -> bool {
    let mut seen = String::new();
    for c in flags.chars() {
        if !"dgimsuvy".contains(c) || seen.contains(c) {
            return false;
        }
        seen.push(c);
    }
    !(flags.contains('u') && flags.contains('v'))
}

#[derive(Debug, Clone)]
enum ClassItem {
    Range(u32, u32),
    Digit(bool),
    Word(bool),
    Space(bool),
    /// `\p{..}` (`false`) or `\P{..}` (`true`).
    Prop(Prop, bool),
    /// A class inside a class (`v` flag): its members and whether it is negated.
    Nested(Vec<ClassItem>, bool),
    /// `a&&b`: what every operand matches.
    Both(Vec<ClassItem>),
    /// `a--b`: what the first operand matches and no other does.
    Without(Vec<ClassItem>),
}

#[derive(Debug, Clone)]
enum Re {
    Empty,
    Char(u32),
    Any,
    Class(Vec<ClassItem>, bool),
    Seq(Vec<Re>),
    Alt(Vec<Re>),
    Group(Box<Re>, Option<usize>),
    BackRef(usize),
    /// `\k<name>` until the parser has seen every group name.
    NamedRef(String),
    Start,
    End,
    WordB(bool),
    /// `(?=..)`, `(?!..)` (`ahead`), `(?<=..)`, `(?<!..)`; the last flag is "negated".
    Look(Box<Re>, bool, bool),
    Repeat(Box<Re>, usize, Option<usize>, bool, usize, usize),
}

/// A compiled pattern.
pub struct Regex {
    re: Re,
    pub groups: usize,
    ignore_case: bool,
    multiline: bool,
    dot_all: bool,
    unicode: bool,
    vmode: bool,
    step_limit: usize,
    depth_limit: usize,
    /// Whether the last operation hit a limit (steps or recursion depth): the answer is then unknown
    /// and the caller must not use it.
    limit_hit: std::cell::Cell<bool>,
}

/// A syntax error under construction: its kind and V8's message.
struct Perr(RegexError, &'static str);

type PResult<T> = Result<T, Perr>;

fn invalid<T>(message: &'static str) -> PResult<T> {
    Err(Perr(RegexError::Invalid, message))
}

struct Parser<'a> {
    s: &'a [u32],
    i: usize,
    groups: usize,
    unicode: bool,
    /// The `v` flag: `unicode` too, with the class syntax of set operations.
    vmode: bool,
    total_groups: usize,
    /// Whether the pattern has a `(?<name>..)` group anywhere (`\k` is then a named reference).
    has_named: bool,
    names: Vec<(String, usize)>,
}

fn is_word(c: u32) -> bool {
    c < 128 && ((c as u8).is_ascii_alphanumeric() || c == b'_' as u32)
}

fn is_space(c: u32) -> bool {
    char::from_u32(c).is_some_and(crate::js_ops::is_js_whitespace)
}

fn is_line_term(c: u32) -> bool {
    matches!(c, 0x0a | 0x0d | 0x2028 | 0x2029)
}

fn is_lead(u: u32) -> bool {
    (0xD800..0xDC00).contains(&u)
}

fn is_trail(u: u32) -> bool {
    (0xDC00..0xE000).contains(&u)
}

fn combine(hi: u32, lo: u32) -> u32 {
    0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
}

/// What may follow an atom.
enum Quant {
    /// `^ $ \b \B`: a quantifier after them is an atom of its own, and so an error.
    Assertion,
    /// A lookaround (`true`: a lookahead): its quantifier is read, then refused for a lookbehind
    /// and, with the `u` flag, for a lookahead.
    Look(bool),
    Yes,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u32> {
        self.s.get(self.i).copied()
    }
    fn peek_is(&self, c: char) -> bool {
        self.peek() == Some(c as u32)
    }
    fn eat(&mut self, c: char) -> bool {
        if self.peek_is(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn digit(&self, radix: u32) -> Option<u32> {
        self.peek()
            .and_then(char::from_u32)
            .and_then(|c| c.to_digit(radix))
    }

    fn disjunction(&mut self) -> PResult<Re> {
        let mut alts = vec![self.alternative()?];
        while self.eat('|') {
            alts.push(self.alternative()?);
        }
        Ok(if alts.len() == 1 {
            alts.remove(0)
        } else {
            Re::Alt(alts)
        })
    }

    fn alternative(&mut self) -> PResult<Re> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' as u32 || c == ')' as u32 {
                break;
            }
            items.push(self.term(c)?);
        }
        Ok(match items.len() {
            0 => Re::Empty,
            1 => items.remove(0),
            _ => Re::Seq(items),
        })
    }

    /// An atom starting with the character `c` (at the cursor) and its quantifier.
    fn term(&mut self, c: u32) -> PResult<Re> {
        let groups_before = self.groups;
        let (atom, quant) = self.atom(c)?;
        let quantifiable = !matches!(quant, Quant::Assertion);
        let (min, max) = match self.peek().and_then(char::from_u32) {
            Some('*') if quantifiable => {
                self.i += 1;
                (0, None)
            }
            Some('+') if quantifiable => {
                self.i += 1;
                (1, None)
            }
            Some('?') if quantifiable => {
                self.i += 1;
                (0, Some(1))
            }
            Some('*' | '+' | '?') => return invalid("Nothing to repeat"),
            // `braces` consumes its quantifier
            Some('{') => match self.braces() {
                Some(r) if quantifiable => r,
                Some(_) => return invalid("Nothing to repeat"),
                None if quantifiable && self.unicode => return invalid("Incomplete quantifier"),
                // a `{` that starts no quantifier is a literal, read as the next atom
                None => return Ok(atom),
            },
            _ => return Ok(atom),
        };
        if let Some(m) = max
            && m < min
        {
            return invalid("numbers out of order in {} quantifier");
        }
        if let Quant::Look(ahead) = quant
            && (!ahead || self.unicode)
        {
            return invalid("Invalid quantifier");
        }
        let greedy = !self.eat('?');
        Ok(Re::Repeat(
            Box::new(atom),
            min,
            max,
            greedy,
            groups_before + 1,
            self.groups,
        ))
    }

    /// `{n}`, `{n,}`, `{n,m}` at the cursor, consumed; `None` (cursor unchanged) when it is not one.
    fn braces(&mut self) -> Option<(usize, Option<usize>)> {
        let save = self.i;
        self.i += 1;
        let num = |p: &mut Self| -> Option<usize> {
            let start = p.i;
            let mut v: usize = 0;
            while let Some(d) = p.digit(10) {
                v = v.saturating_mul(10).saturating_add(d as usize);
                p.i += 1;
            }
            if p.i == start { None } else { Some(v) }
        };
        let r = (|| {
            let min = num(self)?;
            let max = if self.eat(',') {
                if self.peek_is('}') {
                    None
                } else {
                    Some(num(self)?)
                }
            } else {
                Some(min)
            };
            if self.eat('}') {
                Some((min, max))
            } else {
                None
            }
        })();
        if r.is_none() {
            self.i = save;
        }
        r
    }

    fn atom(&mut self, c: u32) -> PResult<(Re, Quant)> {
        self.i += 1;
        Ok(match char::from_u32(c) {
            Some('^') => (Re::Start, Quant::Assertion),
            Some('$') => (Re::End, Quant::Assertion),
            Some('.') => (Re::Any, Quant::Yes),
            Some('(') => return self.group(),
            Some('[') => (self.class()?, Quant::Yes),
            Some('\\') if self.eat('b') => (Re::WordB(true), Quant::Assertion),
            Some('\\') if self.eat('B') => (Re::WordB(false), Quant::Assertion),
            Some('\\') => (self.atom_escape()?, Quant::Yes),
            Some('*') | Some('+') | Some('?') => return invalid("Nothing to repeat"),
            Some('{') => {
                // a `{` that does not start a quantifier is a literal; one that does is an error
                self.i -= 1;
                if self.braces().is_some() {
                    return invalid("Nothing to repeat");
                }
                self.i += 1;
                if self.unicode {
                    return invalid("Lone quantifier brackets");
                }
                (Re::Char(c), Quant::Yes)
            }
            Some('}') | Some(']') if self.unicode => return invalid("Lone quantifier brackets"),
            _ => (Re::Char(c), Quant::Yes),
        })
    }

    /// After `(`.
    fn group(&mut self) -> PResult<(Re, Quant)> {
        let mut capture = None;
        let mut look = None;
        if self.eat('?') {
            if self.eat(':') {
            } else if self.eat('=') {
                look = Some((true, false));
            } else if self.eat('!') {
                look = Some((true, true));
            } else if self.eat('<') {
                if self.eat('=') {
                    look = Some((false, false));
                } else if self.eat('!') {
                    look = Some((false, true));
                } else {
                    let name = self.group_name()?;
                    if self.names.iter().any(|(n, _)| *n == name) {
                        return invalid("Duplicate capture group name");
                    }
                    self.groups += 1;
                    self.names.push((name, self.groups));
                    capture = Some(self.groups);
                }
            } else {
                return invalid("Invalid group");
            }
        } else {
            self.groups += 1;
            capture = Some(self.groups);
        }
        let inner = self.disjunction()?;
        if !self.eat(')') {
            return invalid("Unterminated group");
        }
        Ok(match look {
            Some((ahead, negated)) => (
                Re::Look(Box::new(inner), ahead, negated),
                Quant::Look(ahead),
            ),
            None => (Re::Group(Box::new(inner), capture), Quant::Yes),
        })
    }

    /// A group name after `(?<` or `\k<`, up to and including the `>`.
    fn group_name(&mut self) -> PResult<String> {
        let bad = || invalid("Invalid capture group name");
        let mut name = String::new();
        loop {
            let Some(c) = self.peek() else {
                return bad();
            };
            self.i += 1;
            if c == '>' as u32 {
                break;
            }
            let mut cp = c;
            if c == '\\' as u32 {
                if !self.eat('u') {
                    return bad();
                }
                match self.unicode_escape_in_name() {
                    Some(v) => cp = v,
                    None => return invalid("Invalid Unicode escape"),
                }
            } else if is_lead(c)
                && let Some(lo) = self.peek()
                && is_trail(lo)
            {
                self.i += 1;
                cp = combine(c, lo);
            }
            let Some(ch) = char::from_u32(cp) else {
                return bad();
            };
            let ok = if name.is_empty() {
                ch == '$' || ch == '_' || crate::unicode_out::is_unicode_id_start(ch)
            } else {
                ch == '$'
                    || ch == '_'
                    || ch == '\u{200c}'
                    || ch == '\u{200d}'
                    || crate::unicode_out::is_unicode_id_continue(ch)
            };
            if !ok {
                return bad();
            }
            name.push(ch);
        }
        if name.is_empty() {
            return bad();
        }
        Ok(name)
    }

    /// `\u` in a group name: `XXXX`, `{X..}` or a pair of `XXXX` escapes.
    fn unicode_escape_in_name(&mut self) -> Option<u32> {
        if self.eat('{') {
            let mut v: u32 = 0;
            let mut n = 0;
            while let Some(d) = self.digit(16) {
                v = v.saturating_mul(16).saturating_add(d);
                self.i += 1;
                n += 1;
            }
            return (n > 0 && self.eat('}') && v <= 0x10ffff).then_some(v);
        }
        let hi = self.hex(4)?;
        if is_lead(hi) && self.peek_is('\\') && self.s.get(self.i + 1) == Some(&('u' as u32)) {
            let save = self.i;
            self.i += 2;
            if let Some(lo) = self.hex(4)
                && is_trail(lo)
            {
                return Some(combine(hi, lo));
            }
            self.i = save;
        }
        Some(hi)
    }

    fn hex(&mut self, n: usize) -> Option<u32> {
        let mut v = 0;
        for k in 0..n {
            let d = char::from_u32(*self.s.get(self.i + k)?)?.to_digit(16)?;
            v = v * 16 + d;
        }
        self.i += n;
        Some(v)
    }

    /// After a backslash outside a class (not `\b` or `\B`).
    fn atom_escape(&mut self) -> PResult<Re> {
        if self.peek_is('k') && (self.unicode || self.has_named) {
            self.i += 1;
            if !self.eat('<') {
                return invalid("Invalid named reference");
            }
            return Ok(Re::NamedRef(self.group_name()?));
        }
        if self.digit(10).is_some_and(|d| d != 0) {
            // a back-reference when there are that many groups in the whole pattern
            let start = self.i;
            let mut n = 0usize;
            while let Some(d) = self.digit(10) {
                n = n.saturating_mul(10).saturating_add(d as usize);
                self.i += 1;
            }
            if n <= self.total_groups {
                return Ok(Re::BackRef(n));
            }
            if self.unicode {
                return invalid("Invalid escape");
            }
            // legacy octal escape or an identity escape
            self.i = start;
            return Ok(Re::Char(self.legacy_octal()));
        }
        Ok(match self.escape(false)? {
            Esc::Char(c) => Re::Char(c),
            Esc::Class(item) => Re::Class(vec![item], false),
        })
    }

    /// After a backslash (the `\k`, `\b` and `\B` of an atom are handled by the callers).
    fn escape(&mut self, in_class: bool) -> PResult<Esc> {
        let Some(c) = self.peek() else {
            return invalid("\\ at end of pattern");
        };
        self.i += 1;
        let ch = char::from_u32(c).unwrap_or('\u{fffd}');
        Ok(match ch {
            'd' => Esc::Class(ClassItem::Digit(true)),
            'D' => Esc::Class(ClassItem::Digit(false)),
            'w' => Esc::Class(ClassItem::Word(true)),
            'W' => Esc::Class(ClassItem::Word(false)),
            's' => Esc::Class(ClassItem::Space(true)),
            'S' => Esc::Class(ClassItem::Space(false)),
            'b' => Esc::Char(8),
            'n' => Esc::Char(0x0a),
            'r' => Esc::Char(0x0d),
            't' => Esc::Char(0x09),
            'f' => Esc::Char(0x0c),
            'v' => Esc::Char(0x0b),
            '0' if self.digit(10).is_none() => Esc::Char(0),
            '0' if self.unicode => {
                return invalid(if in_class {
                    "Invalid class escape"
                } else {
                    "Invalid decimal escape"
                });
            }
            'c' => match self.peek().and_then(char::from_u32) {
                // Annex B: inside a class `\c` also takes a digit or `_`
                Some(l)
                    if l.is_ascii_alphabetic()
                        || (in_class && !self.unicode && (l.is_ascii_digit() || l == '_')) =>
                {
                    self.i += 1;
                    Esc::Char(l as u32 % 32)
                }
                _ if self.unicode => return invalid("Invalid Unicode escape"),
                _ => {
                    self.i -= 1;
                    Esc::Char('\\' as u32)
                }
            },
            'x' => match self.hex(2) {
                Some(v) => Esc::Char(v),
                None if self.unicode => return invalid("Invalid escape"),
                None => Esc::Char('x' as u32),
            },
            'u' => self.unicode_escape()?,
            'p' | 'P' if self.unicode => {
                Esc::Class(ClassItem::Prop(self.property(in_class)?, ch == 'P'))
            }
            '1'..='7' if self.unicode => return invalid("Invalid class escape"),
            '0'..='7' => {
                self.i -= 1;
                Esc::Char(self.legacy_octal())
            }
            _ if !self.unicode => Esc::Char(c),
            _ if "^$\\.*+?()[]{}|/".contains(ch) || (ch == '-' && in_class) => Esc::Char(c),
            _ => return invalid("Invalid escape"),
        })
    }

    /// After `\u`.
    fn unicode_escape(&mut self) -> PResult<Esc> {
        if self.unicode && self.peek_is('{') {
            self.i += 1;
            let mut v: u32 = 0;
            let mut n = 0;
            while let Some(d) = self.digit(16) {
                v = v.saturating_mul(16).saturating_add(d);
                self.i += 1;
                n += 1;
            }
            if n == 0 || !self.eat('}') || v > 0x10ffff {
                return invalid("Invalid Unicode escape");
            }
            return Ok(Esc::Char(v));
        }
        match self.hex(4) {
            Some(hi) => {
                // with the `u` flag a surrogate pair written as two escapes is one character
                if self.unicode
                    && is_lead(hi)
                    && self.peek_is('\\')
                    && self.s.get(self.i + 1) == Some(&('u' as u32))
                {
                    let save = self.i;
                    self.i += 2;
                    if let Some(lo) = self.hex(4)
                        && is_trail(lo)
                    {
                        return Ok(Esc::Char(combine(hi, lo)));
                    }
                    self.i = save;
                }
                Ok(Esc::Char(hi))
            }
            None if self.unicode => invalid("Invalid Unicode escape"),
            None => Ok(Esc::Char('u' as u32)),
        }
    }

    /// After `\p` or `\P`: `{Name}` or `{Name=Value}` (the `u` flag).
    fn property(&mut self, in_class: bool) -> PResult<Prop> {
        let bad = || {
            invalid(if in_class {
                "Invalid property name in character class"
            } else {
                "Invalid property name"
            })
        };
        if !self.eat('{') {
            return bad();
        }
        let mut text = String::new();
        loop {
            let Some(c) = self.peek().and_then(char::from_u32) else {
                return bad();
            };
            self.i += 1;
            match c {
                '}' => break,
                '=' | '_' => text.push(c),
                _ if c.is_ascii_alphanumeric() => text.push(c),
                _ => return bad(),
            }
        }
        match prop_by_name(&text) {
            Some(p) => Ok(p),
            // a script or a binary property: valid, or `Invalid property name`, in V8
            None if text.split('=').next().is_some_and(|n| {
                !text.contains('=') || matches!(n, "Script" | "sc" | "Script_Extensions" | "scx")
            }) =>
            {
                Err(Perr(
                    RegexError::Unsupported,
                    "this property is not supported by \\p{..}",
                ))
            }
            // `General_Category=` with no such value, or a name that takes no value
            None => bad(),
        }
    }

    /// A legacy octal escape at the cursor, or (`\8`, `\9`) an identity escape.
    fn legacy_octal(&mut self) -> u32 {
        let Some(first) = self.digit(8) else {
            let c = self.peek().unwrap_or(0);
            self.i += 1;
            return c;
        };
        self.i += 1;
        let mut v = first;
        for _ in 0..2 {
            match self.digit(8) {
                Some(d) if v * 8 + d <= 255 => {
                    v = v * 8 + d;
                    self.i += 1;
                }
                _ => break,
            }
        }
        v
    }

    /// After `[`.
    fn class(&mut self) -> PResult<Re> {
        let negate = self.eat('^');
        if self.vmode {
            return Ok(Re::Class(self.class_set()?, negate));
        }
        let mut items = Vec::new();
        loop {
            let Some(c) = self.peek() else {
                return invalid("Unterminated character class");
            };
            if c == ']' as u32 {
                self.i += 1;
                break;
            }
            let lo = self.class_atom(c)?;
            if self.peek_is('-') && self.s.get(self.i + 1).is_some_and(|c| *c != ']' as u32) {
                self.i += 1;
                let c = self.peek().unwrap_or(0);
                let hi = self.class_atom(c)?;
                match (lo, hi) {
                    (ClassAtom::Char(a), ClassAtom::Char(b)) => {
                        if a > b {
                            return invalid("Range out of order in character class");
                        }
                        items.push(ClassItem::Range(a, b));
                    }
                    (a, b) => {
                        if self.unicode {
                            return invalid("Invalid character class");
                        }
                        // `[\d-x]`: the dash is a literal
                        for atom in [a, ClassAtom::Char('-' as u32), b] {
                            items.push(atom.item());
                        }
                    }
                }
            } else {
                items.push(lo.item());
            }
        }
        Ok(Re::Class(items, negate))
    }

    /// The members of a `v`-mode class, up to and including its `]`: a union of ranges and
    /// operands, or `operand&&operand&&..`, or `operand--operand--..`.
    fn class_set(&mut self) -> PResult<Vec<ClassItem>> {
        let mut operands: Vec<ClassItem> = Vec::new();
        // the operator in use, once there is one
        let mut op: Option<char> = None;
        // whether the last member is a lone operand (not a range, not an operator's result)
        let mut after_operand = false;
        loop {
            let Some(c) = self.peek() else {
                return invalid("Unterminated character class");
            };
            if c == ']' as u32 {
                self.i += 1;
                break;
            }
            let operator = if self.double("&&") {
                Some('&')
            } else if self.double("--") {
                Some('-')
            } else {
                None
            };
            if let Some(o) = operator {
                if operands.is_empty() && o == '-' {
                    return invalid("Invalid character in character class");
                }
                let single = operands.len() == 1 && after_operand;
                if !(single && op.is_none() || op == Some(o)) {
                    return invalid("Invalid set operation in character class");
                }
                if o == '&' && self.s.get(self.i + 2) == Some(&('&' as u32)) {
                    return invalid("Invalid character in character class");
                }
                op = Some(o);
                self.i += 2;
                let (item, _) = self.class_set_operand()?;
                operands.push(item);
                continue;
            }
            if op.is_some() {
                return invalid("Invalid set operation in character class");
            }
            let (item, ch) = self.class_set_operand()?;
            let range = self.peek_is('-') && self.s.get(self.i + 1) != Some(&('-' as u32));
            if range && ch.is_none() {
                return invalid("Invalid character class");
            }
            // `a-b`
            if let Some(a) = ch
                && range
            {
                self.i += 1;
                let Some(next) = self.peek() else {
                    return invalid("Unterminated character class");
                };
                let (_, hi_ch) = self.class_set_operand_from(next)?;
                let Some(b) = hi_ch else {
                    return invalid("Invalid character class");
                };
                if a > b {
                    return invalid("Range out of order in character class");
                }
                operands.push(ClassItem::Range(a, b));
                after_operand = false;
                if self.peek_is('-') && self.s.get(self.i + 1) != Some(&('-' as u32)) {
                    return invalid("Invalid character class");
                }
            } else {
                operands.push(item);
                after_operand = true;
            }
        }
        Ok(match op {
            Some('&') => vec![ClassItem::Both(operands)],
            Some(_) => vec![ClassItem::Without(operands)],
            None => operands,
        })
    }

    /// Whether the two characters at the cursor are `d`.
    fn double(&self, d: &str) -> bool {
        d.chars()
            .enumerate()
            .all(|(k, x)| self.s.get(self.i + k) == Some(&(x as u32)))
    }

    /// One operand of a `v`-mode class and, when it is a single character, its value.
    fn class_set_operand(&mut self) -> PResult<(ClassItem, Option<u32>)> {
        let c = self.peek().unwrap_or(0);
        self.class_set_operand_from(c)
    }

    fn class_set_operand_from(&mut self, c: u32) -> PResult<(ClassItem, Option<u32>)> {
        self.i += 1;
        let ch = char::from_u32(c).unwrap_or('\u{fffd}');
        if ch == '[' {
            let negate = self.eat('^');
            return Ok((ClassItem::Nested(self.class_set()?, negate), None));
        }
        if ch == '\\' {
            if self.peek_is('q') {
                return Err(Perr(
                    RegexError::Unsupported,
                    "\\q{..} class strings are not supported",
                ));
            }
            if let Some(p) = self.peek().and_then(char::from_u32)
                && "&-!#%,:;<=>@`~".contains(p)
            {
                self.i += 1;
                return Ok((ClassItem::Range(p as u32, p as u32), Some(p as u32)));
            }
            return Ok(match self.escape(true)? {
                Esc::Char(c) => (ClassItem::Range(c, c), Some(c)),
                Esc::Class(it) => (it, None),
            });
        }
        if "(){}/-|]".contains(ch) {
            return invalid("Invalid character in character class");
        }
        if "&!#$%*+,.:;<=>?@^`~".contains(ch) && self.peek() == Some(c) {
            return invalid("Invalid set operation in character class");
        }
        Ok((ClassItem::Range(c, c), Some(c)))
    }

    /// A class member starting with the character `c` (at the cursor).
    fn class_atom(&mut self, c: u32) -> PResult<ClassAtom> {
        self.i += 1;
        if c == '\\' as u32 {
            return Ok(match self.escape(true)? {
                Esc::Char(c) => ClassAtom::Char(c),
                Esc::Class(it) => ClassAtom::Item(it),
            });
        }
        Ok(ClassAtom::Char(c))
    }
}

enum Esc {
    Char(u32),
    Class(ClassItem),
}

enum ClassAtom {
    Char(u32),
    Item(ClassItem),
}

impl ClassAtom {
    fn item(self) -> ClassItem {
        match self {
            ClassAtom::Char(c) => ClassItem::Range(c, c),
            ClassAtom::Item(it) => it,
        }
    }
}

/// A property of `\p{..}`: the General_Category values (as a mask over [`GC_NAMES`]) and the three
/// binary properties that need no table.
#[derive(Debug, Clone, Copy)]
enum Prop {
    Gc(u32),
    Any,
    Ascii,
    Assigned,
}

/// The General_Category values: abbreviation and long name, in the order of the category indexes of
/// `js_regex_gc.txt` (the last, `Cn`, is also what lies beyond its last line).
const GC_NAMES: [(&str, &str); 30] = [
    ("Lu", "Uppercase_Letter"),
    ("Ll", "Lowercase_Letter"),
    ("Lt", "Titlecase_Letter"),
    ("Lm", "Modifier_Letter"),
    ("Lo", "Other_Letter"),
    ("Mn", "Nonspacing_Mark"),
    ("Mc", "Spacing_Mark"),
    ("Me", "Enclosing_Mark"),
    ("Nd", "Decimal_Number"),
    ("Nl", "Letter_Number"),
    ("No", "Other_Number"),
    ("Pc", "Connector_Punctuation"),
    ("Pd", "Dash_Punctuation"),
    ("Ps", "Open_Punctuation"),
    ("Pe", "Close_Punctuation"),
    ("Pi", "Initial_Punctuation"),
    ("Pf", "Final_Punctuation"),
    ("Po", "Other_Punctuation"),
    ("Sm", "Math_Symbol"),
    ("Sc", "Currency_Symbol"),
    ("Sk", "Modifier_Symbol"),
    ("So", "Other_Symbol"),
    ("Zs", "Space_Separator"),
    ("Zl", "Line_Separator"),
    ("Zp", "Paragraph_Separator"),
    ("Cc", "Control"),
    ("Cf", "Format"),
    ("Cs", "Surrogate"),
    ("Co", "Private_Use"),
    ("Cn", "Unassigned"),
];

/// The groups of values (`L`, `LC`, `M`, ...) and the other names of single values.
const GC_GROUPS: [(&[&str], &str); 10] = [
    (&["L", "Letter"], "Lu Ll Lt Lm Lo"),
    (&["LC", "Cased_Letter"], "Lu Ll Lt"),
    (&["M", "Mark", "Combining_Mark"], "Mn Mc Me"),
    (&["N", "Number"], "Nd Nl No"),
    (&["P", "Punctuation", "punct"], "Pc Pd Ps Pe Pi Pf Po"),
    (&["S", "Symbol"], "Sm Sc Sk So"),
    (&["Z", "Separator"], "Zs Zl Zp"),
    (&["C", "Other"], "Cc Cf Cs Co Cn"),
    (&["digit"], "Nd"),
    (&["cntrl"], "Cc"),
];

/// `\p{Name}` or `\p{General_Category=Name}` (`gc=Name`); `None` for the scripts and the other
/// binary properties.
fn prop_by_name(text: &str) -> Option<Prop> {
    let name = match text.split_once('=') {
        Some(("General_Category" | "gc", value)) => value,
        Some(_) => return None,
        None => match text {
            "Any" => return Some(Prop::Any),
            "ASCII" => return Some(Prop::Ascii),
            "Assigned" => return Some(Prop::Assigned),
            _ => text,
        },
    };
    if let Some(i) = GC_NAMES.iter().position(|(a, l)| *a == name || *l == name) {
        return Some(Prop::Gc(1 << i));
    }
    let (_, cats) = GC_GROUPS.iter().find(|(names, _)| names.contains(&name))?;
    let mask = cats
        .split(' ')
        .filter_map(|c| GC_NAMES.iter().position(|(a, _)| *a == c))
        .fold(0u32, |m, i| m | 1 << i);
    Some(Prop::Gc(mask))
}

/// The General_Category of every code point: `first last category` lines, read on first use.
fn gc_table() -> &'static [(u32, u32, usize)] {
    use std::sync::OnceLock;
    static TABLE: OnceLock<Vec<(u32, u32, usize)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        include_str!("js_regex_gc.txt")
            .lines()
            .map(|l| {
                // three fields, written by `gen-gc.mjs`: `first last category`
                let field = |k: usize| l.split(' ').nth(k).unwrap_or("0");
                let hex = |k: usize| u32::from_str_radix(field(k), 16).unwrap_or(0);
                let cat = GC_NAMES.iter().position(|(a, _)| *a == field(2));
                (hex(0), hex(1), cat.unwrap_or(GC_NAMES.len() - 1))
            })
            .collect()
    })
}

/// The index in [`GC_NAMES`] of the category of `c`.
fn gc_of(c: u32) -> usize {
    let t = gc_table();
    let i = t.partition_point(|(_, last, _)| *last < c);
    t.get(i).map_or(29, |e| e.2)
}

fn prop_has(p: Prop, c: u32) -> bool {
    match p {
        Prop::Gc(mask) => mask >> gc_of(c) & 1 == 1,
        Prop::Any => true,
        Prop::Ascii => c < 128,
        Prop::Assigned => gc_of(c) != 29,
    }
}

/// The number of capture groups in the whole pattern and whether one is named (a pre-scan, for
/// back-reference validity).
fn scan_groups(s: &[u32], vmode: bool) -> (usize, bool) {
    let mut n = 0;
    let mut named = false;
    let mut i = 0;
    // how many classes are open (they nest with the `v` flag)
    let mut in_class = 0;
    while i < s.len() {
        let c = s[i];
        if c == '\\' as u32 {
            i += 2;
            continue;
        }
        if in_class > 0 {
            if c == ']' as u32 {
                in_class -= 1;
            } else if c == '[' as u32 && vmode {
                in_class += 1;
            }
        } else if c == '[' as u32 {
            in_class = 1;
        } else if c == '(' as u32 {
            // a capturing group: `(` not followed by `?`, or a named group `(?<name>`
            let is_named = s.get(i + 1) == Some(&('?' as u32))
                && s.get(i + 2) == Some(&('<' as u32))
                && s.get(i + 3) != Some(&('=' as u32))
                && s.get(i + 3) != Some(&('!' as u32));
            if s.get(i + 1) != Some(&('?' as u32)) || is_named {
                n += 1;
            }
            named |= is_named;
        }
        i += 1;
    }
    (n, named)
}

/// Replace each `\k<name>` by the number of its group; `false` when a name has no group.
fn resolve(re: &mut Re, names: &[(String, usize)]) -> bool {
    match re {
        Re::NamedRef(name) => match names.iter().find(|(n, _)| n == name) {
            Some((_, idx)) => {
                *re = Re::BackRef(*idx);
                true
            }
            None => false,
        },
        Re::Seq(v) | Re::Alt(v) => v.iter_mut().all(|r| resolve(r, names)),
        Re::Group(r, _) | Re::Look(r, ..) | Re::Repeat(r, ..) => resolve(r, names),
        _ => true,
    }
}

impl Regex {
    /// `new RegExp(source, flags)`.
    pub fn new(source: &str, flags: &str) -> Result<Regex, RegexError> {
        Regex::compile(source, flags).map_err(|f| f.kind)
    }

    /// `new RegExp(source, flags)`, with the message V8 throws when it is a syntax error.
    pub fn compile(source: &str, flags: &str) -> Result<Regex, Failure> {
        if !flags_valid(flags) {
            return Err(Failure {
                kind: RegexError::Invalid,
                message: format!("Invalid flags supplied to RegExp constructor '{flags}'"),
            });
        }
        let fail = |Perr(kind, msg): Perr| Failure {
            kind,
            message: format!(
                "Invalid regular expression: /{source}/{}: {msg}",
                canonical_flags(flags)
            ),
        };
        let vmode = flags.contains('v');
        let unicode = flags.contains('u') || vmode;
        let units = js::units(source);
        let chars: Vec<u32> = if unicode {
            decode_units(&units)
        } else {
            units.iter().map(|u| *u as u32).collect()
        };
        let (total_groups, has_named) = scan_groups(&chars, vmode);
        let mut p = Parser {
            s: &chars,
            i: 0,
            groups: 0,
            unicode,
            vmode,
            total_groups,
            has_named,
            names: Vec::new(),
        };
        let mut re = p.disjunction().map_err(fail)?;
        if p.i != chars.len() {
            // `disjunction` stops only at the end or at a `)` that closes nothing
            return Err(fail(Perr(RegexError::Invalid, "Unmatched ')'")));
        }
        if !resolve(&mut re, &p.names) {
            return Err(fail(Perr(
                RegexError::Invalid,
                "Invalid named capture referenced",
            )));
        }
        Ok(Regex {
            re,
            groups: p.groups,
            ignore_case: flags.contains('i'),
            multiline: flags.contains('m'),
            dot_all: flags.contains('s'),
            unicode,
            vmode,
            step_limit: STEP_LIMIT,
            depth_limit: DEPTH_LIMIT,
            limit_hit: std::cell::Cell::new(false),
        })
    }

    /// Change the matching steps and the nesting depth allowed before an operation gives up.
    pub fn set_limits(&mut self, steps: usize, depth: usize) {
        self.step_limit = steps;
        self.depth_limit = depth;
    }
}

fn decode_units(units: &[u16]) -> Vec<u32> {
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        let u = units[i] as u32;
        if is_lead(u) && i + 1 < units.len() && is_trail(units[i + 1] as u32) {
            out.push(combine(u, units[i + 1] as u32));
            i += 2;
        } else {
            out.push(u);
            i += 1;
        }
    }
    out
}

/// A successful match: `caps[0]` is the whole match; offsets are UTF-16 units.
#[derive(Debug, Clone)]
pub struct Match {
    pub caps: Vec<Option<(usize, usize)>>,
}

type Caps = Vec<Option<(usize, usize)>>;

struct Ctx<'a> {
    re: &'a Regex,
    input: &'a [u16],
    depth: usize,
    steps: usize,
    limit_hit: bool,
}

const STEP_LIMIT: usize = 5_000_000;
/// Nested matcher calls allowed (each is a few hundred bytes of stack).
const DEPTH_LIMIT: usize = 3000;

/// The one character `it` yields, if it yields exactly one.
fn single(mut it: impl Iterator<Item = char>) -> Option<u32> {
    match (it.next(), it.next()) {
        (Some(x), None) => Some(x as u32),
        _ => None,
    }
}

/// `Canonicalize(rer, ch)`: with the `u` flag simple case folding, otherwise `toUpperCase` when it
/// gives one character (and does not turn a non-ASCII character into an ASCII one).
fn canon(c: u32, unicode: bool) -> u32 {
    let Some(ch) = char::from_u32(c) else {
        return c;
    };
    if unicode {
        // Simple case folding is `lower(upper(c))` over single-character mappings, except for the
        // few characters whose folding the Unicode data gives separately.
        return match c {
            0x131 => c,
            0x1fd3 => 0x390,
            0x1fe3 => 0x3b0,
            0xfb05 => 0xfb06,
            _ => {
                let u = single(ch.to_uppercase()).unwrap_or(c);
                char::from_u32(u)
                    .and_then(|u| single(u.to_lowercase()))
                    .unwrap_or(u)
            }
        };
    }
    match single(ch.to_uppercase()) {
        Some(x) if c >= 128 && x < 128 => c,
        Some(x) => x,
        None => c,
    }
}

/// The characters that `canon` maps together with `c` (none when `c` has no case partner), for a
/// range check under `i`.
fn case_equivalents(c: u32, unicode: bool) -> &'static [u32] {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    type Table = HashMap<u32, Vec<u32>>;
    fn build(unicode: bool) -> Table {
        let mut t: Table = HashMap::new();
        // every character with a case mapping lies below U+20000
        for x in (0..0x20000u32).filter(|x| !(0xD800..0xE000).contains(x)) {
            let k = canon(x, unicode);
            if k != x {
                t.entry(k).or_insert_with(|| vec![k]).push(x);
            }
        }
        t
    }
    static NON_UNICODE: OnceLock<Table> = OnceLock::new();
    static UNICODE: OnceLock<Table> = OnceLock::new();
    let table = if unicode {
        UNICODE.get_or_init(|| build(true))
    } else {
        NON_UNICODE.get_or_init(|| build(false))
    };
    table.get(&canon(c, unicode)).map_or(&[][..], |v| &v[..])
}

impl Ctx<'_> {
    /// The character at `pos` and the position after it.
    fn char_at(&self, pos: usize) -> Option<(u32, usize)> {
        let u = *self.input.get(pos)? as u32;
        if self.re.unicode
            && is_lead(u)
            && let Some(&lo) = self.input.get(pos + 1)
            && is_trail(lo as u32)
        {
            return Some((combine(u, lo as u32), pos + 2));
        }
        Some((u, pos + 1))
    }

    /// The character that ends at `pos` and the position where it starts.
    fn char_before(&self, pos: usize) -> Option<(u32, usize)> {
        if pos == 0 {
            return None;
        }
        let u = self.input[pos - 1] as u32;
        if self.re.unicode && is_trail(u) && pos >= 2 && is_lead(self.input[pos - 2] as u32) {
            return Some((combine(self.input[pos - 2] as u32, u), pos - 2));
        }
        Some((u, pos - 1))
    }

    /// The characters of `len` units from `start`.
    fn decode(&self, start: usize, len: usize) -> Vec<u32> {
        let units = &self.input[start..start + len];
        if self.re.unicode {
            decode_units(units)
        } else {
            units.iter().map(|u| *u as u32).collect()
        }
    }

    /// The next character in the direction of the match (`back`: to the left).
    fn step(&self, pos: usize, back: bool) -> Option<(u32, usize)> {
        if back {
            self.char_before(pos)
        } else {
            self.char_at(pos)
        }
    }

    /// `WordCharacters`: with `i` and `u`, also the two characters that fold to ASCII letters.
    fn is_word_char(&self, c: u32) -> bool {
        is_word(c) || (self.re.ignore_case && self.re.unicode && (c == 0x17f || c == 0x212a))
    }

    fn word_at(&self, pos: usize, before: bool) -> bool {
        let c = if before {
            self.char_before(pos)
        } else {
            self.char_at(pos)
        };
        c.is_some_and(|c| self.is_word_char(c.0))
    }

    fn class_matches(&self, items: &[ClassItem], negate: bool, c: u32) -> bool {
        items.iter().any(|it| self.item_matches(it, c)) != negate
    }

    fn item_matches(&self, it: &ClassItem, c: u32) -> bool {
        match it {
            ClassItem::Range(a, b) => {
                (c >= *a && c <= *b)
                    || (self.re.ignore_case
                        && case_equivalents(c, self.re.unicode)
                            .iter()
                            .any(|x| *x >= *a && *x <= *b))
            }
            ClassItem::Digit(pos) => (c < 128 && (c as u8).is_ascii_digit()) == *pos,
            ClassItem::Word(pos) => self.is_word_char(c) == *pos,
            ClassItem::Space(pos) => is_space(c) == *pos,
            ClassItem::Prop(p, negated) => {
                let ic = self.re.ignore_case;
                let has = |x: u32| prop_has(*p, x) != *negated;
                if *negated && self.re.vmode {
                    // `\P{..}` of the `v` flag is the complement of the case-closed set
                    !(prop_has(*p, c)
                        || (ic && case_equivalents(c, true).iter().any(|x| prop_has(*p, *x))))
                } else {
                    has(c) || (ic && case_equivalents(c, true).iter().any(|x| has(*x)))
                }
            }
            ClassItem::Nested(items, negate) => self.class_matches(items, *negate, c),
            ClassItem::Both(operands) => operands.iter().all(|o| self.item_matches(o, c)),
            ClassItem::Without(operands) => {
                self.item_matches(&operands[0], c)
                    && !operands[1..].iter().any(|o| self.item_matches(o, c))
            }
        }
    }

    fn same_char(&self, a: u32, b: u32) -> bool {
        a == b || (self.re.ignore_case && canon(a, self.re.unicode) == canon(b, self.re.unicode))
    }

    /// Match `node` at `pos`, then call `k` with the new position. `back` is the direction of a
    /// lookbehind: the pattern is then read from its end and the input from `pos` to the left.
    fn m(
        &mut self,
        node: &Re,
        pos: usize,
        caps: &mut Caps,
        back: bool,
        k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool,
    ) -> bool {
        self.steps += 1;
        if self.steps > self.re.step_limit || self.depth >= self.re.depth_limit {
            self.limit_hit = true;
            return false;
        }
        self.depth += 1;
        let r = self.m_inner(node, pos, caps, back, k);
        self.depth -= 1;
        r
    }

    fn m_inner(
        &mut self,
        node: &Re,
        pos: usize,
        caps: &mut Caps,
        back: bool,
        k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool,
    ) -> bool {
        match node {
            // `NamedRef` is replaced by `BackRef` once the parser has every group name
            Re::Empty | Re::NamedRef(_) => k(self, pos, caps),
            Re::Char(c) => match self.step(pos, back) {
                Some((x, next)) if self.same_char(x, *c) => k(self, next, caps),
                _ => false,
            },
            Re::Any => match self.step(pos, back) {
                Some((x, next)) if self.re.dot_all || !is_line_term(x) => k(self, next, caps),
                _ => false,
            },
            Re::Class(items, negate) => match self.step(pos, back) {
                Some((x, next)) if self.class_matches(items, *negate, x) => k(self, next, caps),
                _ => false,
            },
            Re::Seq(items) => self.seq(items, 0, pos, caps, back, k),
            Re::Alt(alts) => {
                for a in alts {
                    let mut c2 = caps.clone();
                    if self.m(a, pos, &mut c2, back, k) {
                        *caps = c2;
                        return true;
                    }
                }
                false
            }
            Re::Group(inner, idx) => {
                let idx = *idx;
                let start = pos;
                self.m(inner, pos, caps, back, &mut |me, p, c| {
                    if let Some(i) = idx {
                        let old = c[i];
                        c[i] = Some(if back { (p, start) } else { (start, p) });
                        if k(me, p, c) {
                            return true;
                        }
                        c[i] = old;
                        false
                    } else {
                        k(me, p, c)
                    }
                })
            }
            Re::BackRef(n) => {
                let Some((s, e)) = caps.get(*n).copied().flatten() else {
                    return k(self, pos, caps);
                };
                let len = e - s;
                let from = if back {
                    pos.checked_sub(len)
                } else {
                    Some(pos)
                };
                let Some(from) = from.filter(|f| f + len <= self.input.len()) else {
                    return false;
                };
                let (a, b) = (self.decode(s, len), self.decode(from, len));
                if a.len() != b.len() || !a.iter().zip(&b).all(|(x, y)| self.same_char(*x, *y)) {
                    return false;
                }
                k(self, if back { from } else { from + len }, caps)
            }
            Re::Start => {
                let ok = pos == 0
                    || (self.re.multiline
                        && self.char_before(pos).is_some_and(|x| is_line_term(x.0)));
                ok && k(self, pos, caps)
            }
            Re::End => {
                let ok = pos == self.input.len()
                    || (self.re.multiline && self.char_at(pos).is_some_and(|x| is_line_term(x.0)));
                ok && k(self, pos, caps)
            }
            Re::WordB(want) => {
                let b = self.word_at(pos, true) != self.word_at(pos, false);
                b == *want && k(self, pos, caps)
            }
            Re::Look(inner, ahead, neg) => {
                let mut c2 = caps.clone();
                let matched = self.m(inner, pos, &mut c2, !*ahead, &mut |_, _, _| true);
                if *neg {
                    !matched && k(self, pos, caps)
                } else if matched {
                    let r = k(self, pos, &mut c2);
                    if r {
                        *caps = c2;
                    }
                    r
                } else {
                    false
                }
            }
            Re::Repeat(inner, min, max, greedy, g_lo, g_hi) => self.repeat(
                inner,
                (*min, *max, *greedy),
                (*g_lo, *g_hi),
                (0, usize::MAX),
                pos,
                caps,
                back,
                k,
            ),
        }
    }

    fn seq(
        &mut self,
        items: &[Re],
        i: usize,
        pos: usize,
        caps: &mut Caps,
        back: bool,
        k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool,
    ) -> bool {
        if i == items.len() {
            return k(self, pos, caps);
        }
        let head = if back {
            &items[items.len() - 1 - i]
        } else {
            &items[i]
        };
        self.m(head, pos, caps, back, &mut |me, p, c| {
            me.seq(items, i + 1, p, c, back, k)
        })
    }

    /// `RepeatMatcher`: `(min, max, greedy)` of the quantifier, `groups` the captures inside it,
    /// `(count, last_pos)` the iterations done and where the last one started.
    #[allow(clippy::too_many_arguments)]
    fn repeat(
        &mut self,
        inner: &Re,
        (min, max, greedy): (usize, Option<usize>, bool),
        groups: (usize, usize),
        (count, last_pos): (usize, usize),
        pos: usize,
        caps: &mut Caps,
        back: bool,
        k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool,
    ) -> bool {
        if self.limit_hit {
            return false;
        }
        let can_more = max.is_none_or(|m| count < m);
        // an empty iteration beyond the minimum ends the loop
        if count > min && last_pos == pos {
            return false;
        }
        let try_more = |me: &mut Self,
                        caps: &mut Caps,
                        k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool|
         -> bool {
            if !can_more {
                return false;
            }
            // the groups inside the loop are empty again at each iteration
            let saved = caps[groups.0..=groups.1].to_vec();
            caps[groups.0..=groups.1].fill(None);
            let ok = me.m(inner, pos, caps, back, &mut |me2, p, c| {
                me2.repeat(
                    inner,
                    (min, max, greedy),
                    groups,
                    (count + 1, pos),
                    p,
                    c,
                    back,
                    k,
                )
            });
            if !ok {
                caps[groups.0..=groups.1].copy_from_slice(&saved);
            }
            ok
        };
        if count < min {
            return try_more(self, caps, k);
        }
        if greedy {
            if try_more(self, caps, k) {
                return true;
            }
            k(self, pos, caps)
        } else {
            if k(self, pos, caps) {
                return true;
            }
            try_more(self, caps, k)
        }
    }

    /// The match that starts exactly at `start`.
    fn exec_at(&mut self, start: usize) -> Option<Match> {
        let mut caps: Caps = vec![None; self.re.groups + 1];
        let mut end = None;
        let regex: &Regex = self.re;
        let ok = self.m(&regex.re, start, &mut caps, false, &mut |_, p, _| {
            end = Some(p);
            true
        });
        if ok {
            caps[0] = Some((start, end.unwrap_or(start)));
            Some(Match { caps })
        } else {
            None
        }
    }
}

impl Regex {
    /// Try to match starting exactly at `start` (UTF-16 units). `None` also when a limit is hit (a
    /// pattern that would take a long time): see [`Regex::limit_hit`].
    pub fn match_at(&self, input: &[u16], start: usize) -> Option<Match> {
        self.search(input, start, true)
    }

    /// Whether the last operation gave up (too many steps or too deep): its answer is unknown.
    pub fn limit_hit(&self) -> bool {
        self.limit_hit.get()
    }

    /// The first match at or after `start`.
    pub fn find(&self, input: &[u16], start: usize) -> Option<Match> {
        self.search(input, start, false)
    }

    fn search(&self, input: &[u16], start: usize, sticky: bool) -> Option<Match> {
        let mut ctx = Ctx {
            re: self,
            input,
            depth: 0,
            steps: 0,
            limit_hit: false,
        };
        let mut i = start;
        // with the `u` or `v` flag a match never starts between the two halves of a surrogate pair:
        // the search goes on after the pair (the code that steps through a string by units, as the
        // callers do for `v`, then sees what stepping by code points shows)
        if self.unicode
            && start > 0
            && start < input.len()
            && is_trail(input[start] as u32)
            && is_lead(input[start - 1] as u32)
        {
            if sticky {
                self.limit_hit.set(false);
                return None;
            }
            i += 1;
        }
        let mut found = None;
        while i <= input.len() && !ctx.limit_hit {
            found = ctx.exec_at(i);
            if found.is_some() || sticky {
                break;
            }
            // advance by a code point in unicode mode
            i = ctx.char_at(i).map_or(i + 1, |(_, next)| next);
        }
        self.limit_hit.set(ctx.limit_hit);
        if ctx.limit_hit { None } else { found }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(re: &str, flags: &str, s: &str) -> Option<(usize, usize)> {
        let r = Regex::new(re, flags).unwrap();
        r.find(&js::units(s), 0).map(|m| m.caps[0].unwrap())
    }

    #[test]
    fn flags_come_in_the_order_of_the_flags_property() {
        // what `new RegExp("a", "yusmigd").flags` is in Node
        assert_eq!(canonical_flags("yusmigd"), "dgimsuy");
        assert_eq!(canonical_flags("vy"), "vy");
        assert_eq!(canonical_flags("xgq"), "gxq");
    }

    #[test]
    fn matches() {
        assert_eq!(find("b+", "", "abbbc"), Some((1, 4)));
        assert_eq!(find("b+?", "", "abbbc"), Some((1, 2)));
        assert_eq!(find("(a|ab)(c|bcd)(d*)", "", "abcd"), Some((0, 4)));
        assert_eq!(find("^b", "m", "a\nb"), Some((2, 3)));
        assert_eq!(find("\\bfoo\\b", "", "a foo b"), Some((2, 5)));
        assert_eq!(find("(a)\\1", "", "xaa"), Some((1, 3)));
        assert_eq!(find("A", "i", "xa"), Some((1, 2)));
        assert_eq!(find("a(?=b)", "", "acab"), Some((2, 3)));
        assert_eq!(find("[^a-c]", "", "abcd"), Some((3, 4)));
        assert!(Regex::new("(", "").is_err());
        assert!(Regex::new("a", "gg").is_err());
    }

    fn units_of(s: &str) -> Vec<u16> {
        js::units(s)
    }

    #[test]
    fn a_pattern_that_takes_too_long_gives_no_answer() {
        // `(a+)+b` takes time exponential in the length of the `a`s
        let r = Regex::new("(a+)+b", "").unwrap();
        assert!(r.find(&units_of(&"a".repeat(40)), 0).is_none());
        assert!(r.limit_hit());
        // a short input is answered
        assert!(r.find(&units_of("aaab"), 0).is_some());
        assert!(!r.limit_hit());
    }

    #[test]
    fn a_match_that_nests_too_deep_gives_no_answer() {
        // the nesting needs a stack of its own
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn(|| {
                let r = Regex::new("a*b", "").unwrap();
                let long = "a".repeat(DEPTH_LIMIT);
                assert!(r.find(&units_of(&long), 0).is_none());
                assert!(r.limit_hit());
                // the limits can be raised
                let mut r = Regex::new("a*b", "").unwrap();
                r.set_limits(usize::MAX, 1_000_000);
                assert!(r.find(&units_of(&long), 0).is_none());
                assert!(!r.limit_hit());
                assert!(r.find(&units_of(&format!("{long}b")), 0).is_some());
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn named_groups_and_lookbehind() {
        let found = |re: &str, s: &str| {
            Regex::new(re, "")
                .unwrap()
                .find(&units_of(s), 0)
                .map(|m| m.caps)
        };
        assert_eq!(
            found("(?<y>\\d+)-\\k<y>", "12-12"),
            Some(vec![Some((0, 5)), Some((0, 2))])
        );
        assert_eq!(found("(?<=\\$)\\d+", "a$12"), Some(vec![Some((2, 4))]));
        assert_eq!(found("(?<!\\$)\\b\\d+", "$12 34"), Some(vec![Some((4, 6))]));
        // captures inside a lookbehind are filled right to left
        assert_eq!(
            found("(?<=(\\d)(\\d))x", "12x"),
            Some(vec![Some((2, 3)), Some((0, 1)), Some((1, 2))])
        );
        assert!(Regex::new("(?<a>x)(?<a>y)", "").is_err());
    }
}
