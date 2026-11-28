//! A backtracking matcher for ECMAScript regular expressions, enough for what `Terser`'s `unsafe`
//! evaluation of `RegExp.prototype.test` and `String.prototype.{match,replace,search,split}` needs.
//! Terser only builds a `RegExp` for a literal whose source has no quantifiers, escapes of letters
//! other than `\w \s \d \b`..., or groups with `?` (`regexp_is_safe`), but a string argument to
//! `match` or `search` becomes a `RegExp` with any syntax, so the usual syntax is supported:
//! alternation, groups (capturing and not), lookahead, back-references, classes, `\d \w \s \b`,
//! greedy and lazy quantifiers, flags `g i m s u y d`. Named groups, lookbehind and `\p{..}` are not
//! supported (`Err(Unsupported)`: the evaluator then leaves the expression alone).
use crate::js;

/// Why a pattern did not compile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegexError {
    /// A `SyntaxError` in the engine.
    Invalid,
    /// Valid ECMAScript that this matcher does not implement.
    Unsupported,
}

/// The flags in the order `RegExp.prototype.flags` reports them (`dgimsuvy`); `None` for an unknown
/// or repeated flag (the constructor throws).
pub fn canonical_flags(flags: &str) -> String {
    let mut out = String::new();
    for f in "dgimsuvy".chars() {
        if flags.contains(f) {
            out.push(f);
        }
    }
    // unknown flags are kept so that validation can reject them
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
    Start,
    End,
    WordB(bool),
    Look(Box<Re>, bool),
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
    /// Matching steps used by the current operation, and whether a limit (steps or recursion
    /// depth) was hit: the answer is then unknown and the caller must not use it.
    steps: std::cell::Cell<usize>,
    limit_hit: std::cell::Cell<bool>,
}

struct Parser<'a> {
    s: &'a [u32],
    i: usize,
    groups: usize,
    unicode: bool,
    total_groups: usize,
    /// Capture groups seen so far, for back-reference validation and repeat resets.
    group_stack: Vec<usize>,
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

impl Parser<'_> {
    fn peek(&self) -> Option<u32> {
        self.s.get(self.i).copied()
    }
    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c as u32) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn disjunction(&mut self) -> Result<Re, RegexError> {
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

    fn alternative(&mut self) -> Result<Re, RegexError> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' as u32 || c == ')' as u32 {
                break;
            }
            items.push(self.term()?);
        }
        Ok(match items.len() {
            0 => Re::Empty,
            1 => items.remove(0),
            _ => Re::Seq(items),
        })
    }

    fn term(&mut self) -> Result<Re, RegexError> {
        let groups_before = self.groups;
        let atom = self.atom()?;
        let is_assertion = matches!(atom, Re::Start | Re::End | Re::WordB(_));
        let is_look = matches!(atom, Re::Look(..));
        // quantifier
        let (min, max) = match self.peek().and_then(char::from_u32) {
            Some('*') => {
                self.i += 1;
                (0, None)
            }
            Some('+') => {
                self.i += 1;
                (1, None)
            }
            Some('?') => {
                self.i += 1;
                (0, Some(1))
            }
            Some('{') => match self.braces() {
                Some(r) => r,
                None => {
                    if self.unicode {
                        return Err(RegexError::Invalid);
                    }
                    return Ok(atom);
                }
            },
            _ => return Ok(atom),
        };
        if is_assertion || (is_look && self.unicode) {
            return Err(RegexError::Invalid);
        }
        if let Some(m) = max
            && m < min
        {
            return Err(RegexError::Invalid);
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

    /// `{n}`, `{n,}`, `{n,m}` at the cursor; `None` (cursor unchanged) when it is not a quantifier.
    fn braces(&mut self) -> Option<(usize, Option<usize>)> {
        let save = self.i;
        self.i += 1;
        let num = |p: &mut Self| -> Option<usize> {
            let start = p.i;
            let mut v: usize = 0;
            while let Some(c) = p.peek() {
                if let Some(d) = char::from_u32(c).and_then(|c| c.to_digit(10)) {
                    v = v.saturating_mul(10).saturating_add(d as usize);
                    p.i += 1;
                } else {
                    break;
                }
            }
            if p.i == start { None } else { Some(v) }
        };
        let Some(min) = num(self) else {
            self.i = save;
            return None;
        };
        let max;
        if self.eat(',') {
            if self.peek() == Some('}' as u32) {
                max = None;
            } else if let Some(m) = num(self) {
                max = Some(m);
            } else {
                self.i = save;
                return None;
            }
        } else {
            max = Some(min);
        }
        if !self.eat('}') {
            self.i = save;
            return None;
        }
        Some((min, max))
    }

    fn atom(&mut self) -> Result<Re, RegexError> {
        let c = self.peek().ok_or(RegexError::Invalid)?;
        self.i += 1;
        match char::from_u32(c) {
            Some('^') => Ok(Re::Start),
            Some('$') => Ok(Re::End),
            Some('.') => Ok(Re::Any),
            Some('(') => {
                if self.eat('?') {
                    if self.eat(':') {
                        let d = self.disjunction()?;
                        if !self.eat(')') {
                            return Err(RegexError::Invalid);
                        }
                        return Ok(Re::Group(Box::new(d), None));
                    }
                    if self.eat('=') || self.peek() == Some('!' as u32) {
                        let neg = self.eat('!');
                        let d = self.disjunction()?;
                        if !self.eat(')') {
                            return Err(RegexError::Invalid);
                        }
                        return Ok(Re::Look(Box::new(d), neg));
                    }
                    // `(?<name>` and `(?<=` / `(?<!`
                    return Err(RegexError::Unsupported);
                }
                self.groups += 1;
                let idx = self.groups;
                let d = self.disjunction()?;
                if !self.eat(')') {
                    return Err(RegexError::Invalid);
                }
                Ok(Re::Group(Box::new(d), Some(idx)))
            }
            Some(')') => Err(RegexError::Invalid),
            Some('[') => self.class(),
            Some('\\') => self.escape(false).map(|e| match e {
                Esc::Char(c) => Re::Char(c),
                Esc::Class(item) => Re::Class(vec![item], false),
                Esc::Re(r) => r,
            }),
            Some('*') | Some('+') | Some('?') => Err(RegexError::Invalid),
            Some('{') => {
                if self.unicode {
                    Err(RegexError::Invalid)
                } else {
                    // a `{` that does not start a quantifier is a literal; one that does is an error
                    self.i -= 1;
                    if self.braces().is_some() {
                        return Err(RegexError::Invalid);
                    }
                    self.i += 1;
                    Ok(Re::Char(c))
                }
            }
            Some('}') | Some(']') if self.unicode => Err(RegexError::Invalid),
            _ => {
                if self.unicode
                    && (0xD800..0xDC00).contains(&c)
                    && let Some(lo) = self.peek()
                    && (0xDC00..0xE000).contains(&lo)
                {
                    self.i += 1;
                    return Ok(Re::Char(0x10000 + ((c - 0xD800) << 10) + (lo - 0xDC00)));
                }
                Ok(Re::Char(c))
            }
        }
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

    fn escape(&mut self, in_class: bool) -> Result<Esc, RegexError> {
        let c = self.peek().ok_or(RegexError::Invalid)?;
        self.i += 1;
        let ch = char::from_u32(c).unwrap_or('\u{fffd}');
        Ok(match ch {
            'd' => Esc::Class(ClassItem::Digit(true)),
            'D' => Esc::Class(ClassItem::Digit(false)),
            'w' => Esc::Class(ClassItem::Word(true)),
            'W' => Esc::Class(ClassItem::Word(false)),
            's' => Esc::Class(ClassItem::Space(true)),
            'S' => Esc::Class(ClassItem::Space(false)),
            'b' if in_class => Esc::Char(8),
            'b' => Esc::Re(Re::WordB(true)),
            'B' if !in_class => Esc::Re(Re::WordB(false)),
            'n' => Esc::Char(0x0a),
            'r' => Esc::Char(0x0d),
            't' => Esc::Char(0x09),
            'f' => Esc::Char(0x0c),
            'v' => Esc::Char(0x0b),
            '0' if !self
                .peek()
                .is_some_and(|d| (b'0' as u32..=b'9' as u32).contains(&d)) =>
            {
                Esc::Char(0)
            }
            'c' => match self.peek().and_then(char::from_u32) {
                Some(l) if l.is_ascii_alphabetic() => {
                    self.i += 1;
                    Esc::Char(l as u32 % 32)
                }
                _ => {
                    if self.unicode {
                        return Err(RegexError::Invalid);
                    }
                    self.i -= 1;
                    Esc::Char('\\' as u32)
                }
            },
            'x' => match self.hex(2) {
                Some(v) => Esc::Char(v),
                None if self.unicode => return Err(RegexError::Invalid),
                None => Esc::Char('x' as u32),
            },
            'u' => {
                if self.unicode && self.peek() == Some('{' as u32) {
                    let save = self.i;
                    self.i += 1;
                    let mut v: u32 = 0;
                    let mut n = 0;
                    while let Some(d) = self
                        .peek()
                        .and_then(char::from_u32)
                        .and_then(|c| c.to_digit(16))
                    {
                        v = v.saturating_mul(16).saturating_add(d);
                        self.i += 1;
                        n += 1;
                    }
                    if n == 0 || !self.eat('}') || v > 0x10ffff {
                        self.i = save;
                        return Err(RegexError::Invalid);
                    }
                    Esc::Char(v)
                } else {
                    match self.hex(4) {
                        Some(hi) => {
                            if self.unicode
                                && (0xD800..0xDC00).contains(&hi)
                                && self.peek() == Some('\\' as u32)
                                && self.s.get(self.i + 1) == Some(&('u' as u32))
                            {
                                let save = self.i;
                                self.i += 2;
                                if let Some(lo) = self.hex(4)
                                    && (0xDC00..0xE000).contains(&lo)
                                {
                                    return Ok(Esc::Char(
                                        0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00),
                                    ));
                                }
                                self.i = save;
                            }
                            Esc::Char(hi)
                        }
                        None if self.unicode => return Err(RegexError::Invalid),
                        None => Esc::Char('u' as u32),
                    }
                }
            }
            'p' | 'P' if self.unicode => return Err(RegexError::Unsupported),
            'k' => {
                if self.unicode || self.total_groups_named() {
                    return Err(RegexError::Unsupported);
                }
                Esc::Char('k' as u32)
            }
            '1'..='9' if !in_class => {
                // a back-reference when there are that many groups in the whole pattern
                let start = self.i - 1;
                let mut n = ch.to_digit(10).unwrap_or(0) as usize;
                while let Some(d) = self
                    .peek()
                    .and_then(char::from_u32)
                    .and_then(|c| c.to_digit(10))
                {
                    n = n.saturating_mul(10).saturating_add(d as usize);
                    self.i += 1;
                }
                if n <= self.total_groups {
                    Esc::Re(Re::BackRef(n))
                } else if self.unicode {
                    return Err(RegexError::Invalid);
                } else {
                    // legacy octal escape or an identity escape
                    self.i = start;
                    self.legacy_octal()
                }
            }
            '0'..='7' if !self.unicode => {
                self.i -= 1;
                self.legacy_octal()
            }
            _ => {
                if self.unicode {
                    if "^$\\.*+?()[]{}|/-".contains(ch) && (ch != '-' || in_class) {
                        Esc::Char(c)
                    } else {
                        return Err(RegexError::Invalid);
                    }
                } else {
                    Esc::Char(c)
                }
            }
        })
    }

    fn total_groups_named(&self) -> bool {
        false
    }

    fn legacy_octal(&mut self) -> Esc {
        let first = self
            .peek()
            .and_then(char::from_u32)
            .and_then(|c| c.to_digit(8));
        match first {
            Some(d) => {
                self.i += 1;
                let mut v = d;
                for _ in 0..2 {
                    match self
                        .peek()
                        .and_then(char::from_u32)
                        .and_then(|c| c.to_digit(8))
                    {
                        Some(d2) if v * 8 + d2 <= 255 => {
                            v = v * 8 + d2;
                            self.i += 1;
                        }
                        _ => break,
                    }
                }
                Esc::Char(v)
            }
            None => {
                // \8 or \9: identity escape
                let c = self.peek().unwrap_or(0);
                self.i += 1;
                Esc::Char(c)
            }
        }
    }

    fn class(&mut self) -> Result<Re, RegexError> {
        let negate = self.eat('^');
        let mut items = Vec::new();
        loop {
            let c = self.peek().ok_or(RegexError::Invalid)?;
            if c == ']' as u32 {
                self.i += 1;
                break;
            }
            let lo = self.class_atom()?;
            if self.peek() == Some('-' as u32)
                && self.s.get(self.i + 1) != Some(&(']' as u32))
                && self.i + 1 < self.s.len()
            {
                self.i += 1;
                let hi = self.class_atom()?;
                match (lo, hi) {
                    (ClassAtom::Char(a), ClassAtom::Char(b)) => {
                        if a > b {
                            return Err(RegexError::Invalid);
                        }
                        items.push(ClassItem::Range(a, b));
                    }
                    (a, b) => {
                        if self.unicode {
                            return Err(RegexError::Invalid);
                        }
                        // `[\d-x]`: the dash is a literal
                        for atom in [a, ClassAtom::Char('-' as u32), b] {
                            match atom {
                                ClassAtom::Char(c) => items.push(ClassItem::Range(c, c)),
                                ClassAtom::Item(it) => items.push(it),
                            }
                        }
                    }
                }
            } else {
                match lo {
                    ClassAtom::Char(c) => items.push(ClassItem::Range(c, c)),
                    ClassAtom::Item(it) => items.push(it),
                }
            }
        }
        Ok(Re::Class(items, negate))
    }

    fn class_atom(&mut self) -> Result<ClassAtom, RegexError> {
        let c = self.peek().ok_or(RegexError::Invalid)?;
        self.i += 1;
        if c == '\\' as u32 {
            return Ok(match self.escape(true)? {
                Esc::Char(c) => ClassAtom::Char(c),
                Esc::Class(it) => ClassAtom::Item(it),
                Esc::Re(_) => return Err(RegexError::Invalid),
            });
        }
        if self.unicode
            && (0xD800..0xDC00).contains(&c)
            && let Some(lo) = self.peek()
            && (0xDC00..0xE000).contains(&lo)
        {
            self.i += 1;
            return Ok(ClassAtom::Char(
                0x10000 + ((c - 0xD800) << 10) + (lo - 0xDC00),
            ));
        }
        Ok(ClassAtom::Char(c))
    }
}

enum Esc {
    Char(u32),
    Class(ClassItem),
    Re(Re),
}

enum ClassAtom {
    Char(u32),
    Item(ClassItem),
}

/// The number of capture groups in the whole pattern (a pre-scan, for back-reference validity).
fn count_groups(s: &[u32]) -> usize {
    let mut n = 0;
    let mut i = 0;
    let mut in_class = false;
    while i < s.len() {
        let c = s[i];
        if c == '\\' as u32 {
            i += 2;
            continue;
        }
        if in_class {
            if c == ']' as u32 {
                in_class = false;
            }
        } else if c == '[' as u32 {
            in_class = true;
        } else if c == '(' as u32 {
            // a capturing group: `(` not followed by `?`, or a named group `(?<name>`
            let named = s.get(i + 2) == Some(&('<' as u32))
                && s.get(i + 3) != Some(&('=' as u32))
                && s.get(i + 3) != Some(&('!' as u32));
            if s.get(i + 1) != Some(&('?' as u32)) || named {
                n += 1;
            }
        }
        i += 1;
    }
    n
}

impl Regex {
    /// `new RegExp(source, flags)`.
    pub fn new(source: &str, flags: &str) -> Result<Regex, RegexError> {
        if !flags_valid(flags) {
            return Err(RegexError::Invalid);
        }
        let unicode = flags.contains('u') || flags.contains('v');
        if flags.contains('v') {
            return Err(RegexError::Unsupported);
        }
        let units = js::units(source);
        let chars: Vec<u32> = if unicode {
            decode_units(&units)
        } else {
            units.iter().map(|u| *u as u32).collect()
        };
        let mut p = Parser {
            s: &chars,
            i: 0,
            groups: 0,
            unicode,
            total_groups: count_groups(&chars),
            group_stack: Vec::new(),
        };
        let re = p.disjunction()?;
        if p.i != chars.len() {
            return Err(RegexError::Invalid);
        }
        let _ = &p.group_stack;
        Ok(Regex {
            re,
            groups: p.groups,
            ignore_case: flags.contains('i'),
            multiline: flags.contains('m'),
            dot_all: flags.contains('s'),
            unicode,
            steps: std::cell::Cell::new(0),
            limit_hit: std::cell::Cell::new(false),
        })
    }
}

fn decode_units(units: &[u16]) -> Vec<u32> {
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        let u = units[i] as u32;
        if (0xD800..0xDC00).contains(&u)
            && i + 1 < units.len()
            && (0xDC00..0xE000).contains(&(units[i + 1] as u32))
        {
            out.push(0x10000 + ((u - 0xD800) << 10) + (units[i + 1] as u32 - 0xDC00));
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
}

const STEP_LIMIT: usize = 5_000_000;
/// Nested matcher calls allowed (each is a few hundred bytes of stack).
const DEPTH_LIMIT: usize = 3000;

fn canon(c: u32, unicode: bool) -> u32 {
    let Some(ch) = char::from_u32(c) else {
        return c;
    };
    if unicode {
        // simple case folding, approximated by lowercase of single-char mappings
        let mut l = ch.to_lowercase();
        return match (l.next(), l.next()) {
            (Some(x), None) => x as u32,
            _ => c,
        };
    }
    let mut u = ch.to_uppercase();
    match (u.next(), u.next()) {
        (Some(x), None) => {
            let x = x as u32;
            if c >= 128 && x < 128 { c } else { x }
        }
        _ => c,
    }
}

impl Ctx<'_> {
    /// The character at `pos` and the position after it.
    fn char_at(&self, pos: usize) -> Option<(u32, usize)> {
        let u = *self.input.get(pos)? as u32;
        if self.re.unicode
            && (0xD800..0xDC00).contains(&u)
            && let Some(&lo) = self.input.get(pos + 1)
            && (0xDC00..0xE000).contains(&(lo as u32))
        {
            return Some((
                0x10000 + ((u - 0xD800) << 10) + (lo as u32 - 0xDC00),
                pos + 2,
            ));
        }
        Some((u, pos + 1))
    }

    fn char_before(&self, pos: usize) -> Option<u32> {
        if pos == 0 {
            return None;
        }
        let u = self.input[pos - 1] as u32;
        if self.re.unicode
            && (0xDC00..0xE000).contains(&u)
            && pos >= 2
            && (0xD800..0xDC00).contains(&(self.input[pos - 2] as u32))
        {
            return Some(0x10000 + ((self.input[pos - 2] as u32 - 0xD800) << 10) + (u - 0xDC00));
        }
        Some(u)
    }

    fn word_at(&self, pos: usize, before: bool) -> bool {
        let c = if before {
            self.char_before(pos)
        } else {
            self.char_at(pos).map(|x| x.0)
        };
        match c {
            Some(c) => {
                is_word(c)
                    || (self.re.ignore_case && self.re.unicode && (c == 0x17f || c == 0x212a))
            }
            None => false,
        }
    }

    fn class_matches(&self, items: &[ClassItem], negate: bool, c: u32) -> bool {
        let ic = self.re.ignore_case;
        let uni = self.re.unicode;
        let mut hit = false;
        for it in items {
            let m = match it {
                ClassItem::Range(a, b) => {
                    if c >= *a && c <= *b {
                        true
                    } else if ic {
                        let cc = canon(c, uni);
                        // compare canonical forms over the range (small ranges), or the char's two cases
                        (*a..=(*b).min(*a + 0x2000)).any(|x| canon(x, uni) == cc)
                    } else {
                        false
                    }
                }
                ClassItem::Digit(pos) => (c < 128 && (c as u8).is_ascii_digit()) == *pos,
                ClassItem::Word(pos) => is_word(c) == *pos,
                ClassItem::Space(pos) => is_space(c) == *pos,
            };
            if m {
                hit = true;
                break;
            }
        }
        hit != negate
    }

    /// Match `node` at `pos`, then call `k` with the new position.
    fn m(
        &mut self,
        node: &Re,
        pos: usize,
        caps: &mut Caps,
        k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool,
    ) -> bool {
        let steps = self.re.steps.get() + 1;
        self.re.steps.set(steps);
        if steps > STEP_LIMIT || self.depth >= DEPTH_LIMIT {
            self.re.limit_hit.set(true);
            return false;
        }
        self.depth += 1;
        let r = self.m_inner(node, pos, caps, k);
        self.depth -= 1;
        r
    }

    fn m_inner(
        &mut self,
        node: &Re,
        pos: usize,
        caps: &mut Caps,
        k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool,
    ) -> bool {
        match node {
            Re::Empty => k(self, pos, caps),
            Re::Char(c) => match self.char_at(pos) {
                Some((x, next))
                    if x == *c
                        || (self.re.ignore_case
                            && canon(x, self.re.unicode) == canon(*c, self.re.unicode)) =>
                {
                    k(self, next, caps)
                }
                _ => false,
            },
            Re::Any => match self.char_at(pos) {
                Some((x, next)) if self.re.dot_all || !is_line_term(x) => k(self, next, caps),
                _ => false,
            },
            Re::Class(items, negate) => match self.char_at(pos) {
                Some((x, next)) if self.class_matches(items, *negate, x) => k(self, next, caps),
                _ => false,
            },
            Re::Seq(items) => self.seq(items, 0, pos, caps, k),
            Re::Alt(alts) => {
                for a in alts {
                    let mut c2 = caps.clone();
                    if self.m(a, pos, &mut c2, k) {
                        *caps = c2;
                        return true;
                    }
                }
                false
            }
            Re::Group(inner, idx) => {
                let idx = *idx;
                let start = pos;
                self.m(inner, pos, caps, &mut |me, p, c| {
                    if let Some(i) = idx {
                        let old = c[i];
                        c[i] = Some((start, p));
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
                if pos + len > self.input.len() {
                    return false;
                }
                for i in 0..len {
                    let a = self.input[s + i] as u32;
                    let b = self.input[pos + i] as u32;
                    if a != b
                        && !(self.re.ignore_case
                            && canon(a, self.re.unicode) == canon(b, self.re.unicode))
                    {
                        return false;
                    }
                }
                k(self, pos + len, caps)
            }
            Re::Start => {
                let ok = pos == 0
                    || (self.re.multiline && self.char_before(pos).is_some_and(is_line_term));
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
            Re::Look(inner, neg) => {
                let mut c2 = caps.clone();
                let matched = self.m(inner, pos, &mut c2, &mut |_, _, _| true);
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
                *min,
                *max,
                *greedy,
                (*g_lo, *g_hi),
                0,
                pos,
                caps,
                k,
                usize::MAX,
            ),
        }
    }

    fn seq(
        &mut self,
        items: &[Re],
        i: usize,
        pos: usize,
        caps: &mut Caps,
        k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool,
    ) -> bool {
        if i == items.len() {
            return k(self, pos, caps);
        }
        let (head, _) = (&items[i], ());
        self.m(head, pos, caps, &mut |me, p, c| {
            me.seq(items, i + 1, p, c, k)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn repeat(
        &mut self,
        inner: &Re,
        min: usize,
        max: Option<usize>,
        greedy: bool,
        groups: (usize, usize),
        count: usize,
        pos: usize,
        caps: &mut Caps,
        k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool,
        last_pos: usize,
    ) -> bool {
        if self.re.limit_hit.get() {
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
            let saved: Vec<Option<(usize, usize)>> = (groups.0..=groups.1)
                .map(|g| caps.get(g).copied().flatten())
                .collect();
            for g in groups.0..=groups.1 {
                if g < caps.len() {
                    caps[g] = None;
                }
            }
            let ok = me.m(inner, pos, caps, &mut |me2, p, c| {
                me2.repeat(inner, min, max, greedy, groups, count + 1, p, c, k, pos)
            });
            if !ok {
                for (j, g) in (groups.0..=groups.1).enumerate() {
                    if g < caps.len() {
                        caps[g] = saved[j];
                    }
                }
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

    fn exec_at(&mut self, start: usize) -> Option<Match> {
        let mut caps: Caps = vec![None; self.re.groups + 1];
        let mut end = None;
        let regex: &Regex = self.re;
        let ok = self.m(&regex.re, start, &mut caps, &mut |_, p, _| {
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
    /// Try to match starting exactly at `start` (UTF-16 units). `None` also when the step limit is
    /// hit (a pattern that would take a long time).
    pub fn match_at(&self, input: &[u16], start: usize) -> Option<Match> {
        self.steps.set(0);
        self.limit_hit.set(false);
        self.match_at_inner(input, start)
    }

    fn match_at_inner(&self, input: &[u16], start: usize) -> Option<Match> {
        let mut ctx = Ctx {
            re: self,
            input,
            depth: 0,
        };
        let m = ctx.exec_at(start);
        if self.limit_hit.get() { None } else { m }
    }

    /// Whether the last operation gave up (too many steps or too deep): its answer is unknown.
    pub fn limit_hit(&self) -> bool {
        self.limit_hit.get()
    }

    /// The first match at or after `start`.
    pub fn find(&self, input: &[u16], start: usize) -> Option<Match> {
        self.steps.set(0);
        self.limit_hit.set(false);
        let mut i = start;
        while i <= input.len() && !self.limit_hit.get() {
            if let Some(m) = self.match_at_inner(input, i) {
                return Some(m);
            }
            // advance by a code point in unicode mode
            if self.unicode
                && i + 1 < input.len()
                && (0xD800..0xDC00).contains(&(input[i] as u32))
                && (0xDC00..0xE000).contains(&(input[i + 1] as u32))
            {
                i += 2;
            } else {
                i += 1;
            }
        }
        None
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
}
