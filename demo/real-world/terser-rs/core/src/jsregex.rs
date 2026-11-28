//! A small backtracking matcher for JavaScript regular expressions, enough for the `comments`
//! option of the code generator (`comments: /@license/i`): `RegExp.prototype.test` on a string.
//!
//! Supported: alternation, groups (capturing, `(?:)`, named, lookahead, lookbehind), greedy and lazy
//! quantifiers, classes, `\d \w \s \b \B`, `\xHH \uHHHH \u{...}`, back-references, the flags
//! `d g i m s u v y` (`g` and `y` keep `lastIndex` between calls as JavaScript does). Not supported:
//! `\p{..}` property escapes (an error), set operations of the `v` flag.
use std::cell::Cell;

#[derive(Debug, Clone)]
enum Re {
    Empty,
    Char(u32),
    Any,
    Class {
        items: Vec<ClassItem>,
        negated: bool,
    },
    Start,
    End,
    WordBoundary(bool),
    Group(Box<Re>, Option<usize>),
    Seq(Vec<Re>),
    Alt(Vec<Re>),
    Repeat {
        node: Box<Re>,
        min: usize,
        max: usize,
        greedy: bool,
    },
    Backref(usize),
    NamedBackref(String),
    Look {
        node: Box<Re>,
        ahead: bool,
        negated: bool,
    },
}

#[derive(Debug, Clone)]
enum ClassItem {
    Range(u32, u32),
    Digit(bool),
    Word(bool),
    Space(bool),
}

pub struct JsRegex {
    root: Re,
    ignore_case: bool,
    multiline: bool,
    dot_all: bool,
    unicode: bool,
    global: bool,
    sticky: bool,
    groups: usize,
    names: Vec<(String, usize)>,
    last_index: Cell<usize>,
}

struct Parser<'a> {
    src: &'a [u32],
    pos: usize,
    unicode: bool,
    groups: usize,
    names: Vec<(String, usize)>,
}

type PResult<T> = Result<T, String>;

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u32> {
        self.src.get(self.pos).copied()
    }
    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c as u32) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn starts_with(&self, s: &str) -> bool {
        s.chars()
            .enumerate()
            .all(|(i, c)| self.src.get(self.pos + i) == Some(&(c as u32)))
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
            items.push(self.term()?);
        }
        Ok(match items.len() {
            0 => Re::Empty,
            1 => items.remove(0),
            _ => Re::Seq(items),
        })
    }

    fn term(&mut self) -> PResult<Re> {
        let c = self.peek().ok_or("unexpected end")?;
        let atom = match char::from_u32(c).unwrap_or('\u{fffd}') {
            '^' => {
                self.pos += 1;
                return Ok(Re::Start);
            }
            '$' => {
                self.pos += 1;
                return Ok(Re::End);
            }
            '(' => {
                self.pos += 1;
                self.group()?
            }
            '.' => {
                self.pos += 1;
                Re::Any
            }
            '[' => {
                self.pos += 1;
                self.class()?
            }
            '\\' => {
                self.pos += 1;
                match self.peek() {
                    Some(0x62) => {
                        self.pos += 1;
                        return Ok(Re::WordBoundary(true));
                    }
                    Some(0x42) => {
                        self.pos += 1;
                        return Ok(Re::WordBoundary(false));
                    }
                    _ => self.atom_escape()?,
                }
            }
            '*' | '+' | '?' => return Err("Nothing to repeat".into()),
            _ => {
                self.pos += 1;
                Re::Char(c)
            }
        };
        self.quantifier(atom)
    }

    fn quantifier(&mut self, atom: Re) -> PResult<Re> {
        let (min, max) = match self.peek().and_then(char::from_u32) {
            Some('*') => {
                self.pos += 1;
                (0, usize::MAX)
            }
            Some('+') => {
                self.pos += 1;
                (1, usize::MAX)
            }
            Some('?') => {
                self.pos += 1;
                (0, 1)
            }
            Some('{') => match self.braces() {
                Some(r) => r,
                None => return Ok(atom),
            },
            _ => return Ok(atom),
        };
        let greedy = !self.eat('?');
        if min > max {
            return Err("numbers out of order in {} quantifier".into());
        }
        Ok(Re::Repeat {
            node: Box::new(atom),
            min,
            max,
            greedy,
        })
    }

    /// `{n}`, `{n,}`, `{n,m}`; `None` (nothing consumed) when it is not a quantifier.
    fn braces(&mut self) -> Option<(usize, usize)> {
        let save = self.pos;
        self.pos += 1;
        let num = |p: &mut Self| -> Option<usize> {
            let start = p.pos;
            let mut v: usize = 0;
            while let Some(d) = p
                .peek()
                .and_then(char::from_u32)
                .and_then(|c| c.to_digit(10))
            {
                v = v.saturating_mul(10).saturating_add(d as usize);
                p.pos += 1;
            }
            if p.pos == start { None } else { Some(v) }
        };
        let r = (|| {
            let min = num(self)?;
            let max = if self.eat(',') {
                if self.peek() == Some('}' as u32) {
                    usize::MAX
                } else {
                    num(self)?
                }
            } else {
                min
            };
            if self.eat('}') {
                Some((min, max))
            } else {
                None
            }
        })();
        if r.is_none() {
            self.pos = save;
            if self.unicode {
                return None;
            }
            // Annex B: a `{` that is no quantifier is a literal; the caller then sees the atom.
        }
        r
    }

    fn group(&mut self) -> PResult<Re> {
        let mut capture = None;
        let mut look: Option<(bool, bool)> = None;
        if self.eat('?') {
            if self.eat(':') {
            } else if self.eat('=') {
                look = Some((true, false));
            } else if self.eat('!') {
                look = Some((true, true));
            } else if self.starts_with("<=") {
                self.pos += 2;
                look = Some((false, false));
            } else if self.starts_with("<!") {
                self.pos += 2;
                look = Some((false, true));
            } else if self.eat('<') {
                let mut name = String::new();
                while let Some(c) = self.peek() {
                    self.pos += 1;
                    if c == '>' as u32 {
                        break;
                    }
                    name.push(char::from_u32(c).unwrap_or('\u{fffd}'));
                }
                self.groups += 1;
                self.names.push((name, self.groups));
                capture = Some(self.groups);
            } else {
                return Err("Invalid group".into());
            }
        } else {
            self.groups += 1;
            capture = Some(self.groups);
        }
        let inner = self.disjunction()?;
        if !self.eat(')') {
            return Err("Unterminated group".into());
        }
        Ok(match look {
            Some((ahead, negated)) => Re::Look {
                node: Box::new(inner),
                ahead,
                negated,
            },
            None => Re::Group(Box::new(inner), capture),
        })
    }

    fn hex(&mut self, n: usize) -> Option<u32> {
        let mut v = 0;
        for i in 0..n {
            let d = self
                .src
                .get(self.pos + i)
                .and_then(|c| char::from_u32(*c))
                .and_then(|c| c.to_digit(16))?;
            v = v * 16 + d;
        }
        self.pos += n;
        Some(v)
    }

    /// After a backslash, outside a class.
    fn atom_escape(&mut self) -> PResult<Re> {
        let c = self.peek().ok_or("\\ at end of pattern")?;
        let ch = char::from_u32(c).unwrap_or('\u{fffd}');
        if ('1'..='9').contains(&ch) {
            let mut n = 0usize;
            while let Some(d) = self
                .peek()
                .and_then(char::from_u32)
                .and_then(|c| c.to_digit(10))
            {
                n = n * 10 + d as usize;
                self.pos += 1;
            }
            return Ok(Re::Backref(n));
        }
        if ch == 'k' && !self.names.is_empty() || (ch == 'k' && self.src.contains(&('<' as u32))) {
            self.pos += 1;
            if self.eat('<') {
                let mut name = String::new();
                while let Some(c) = self.peek() {
                    self.pos += 1;
                    if c == '>' as u32 {
                        break;
                    }
                    name.push(char::from_u32(c).unwrap_or('\u{fffd}'));
                }
                return Ok(Re::NamedBackref(name));
            }
            return Ok(Re::Char('k' as u32));
        }
        match self.class_escape()? {
            Esc::Char(c) => Ok(Re::Char(c)),
            Esc::Item(item) => Ok(Re::Class {
                items: vec![item],
                negated: false,
            }),
        }
    }

    fn class_escape(&mut self) -> PResult<Esc> {
        let c = self.peek().ok_or("\\ at end of pattern")?;
        self.pos += 1;
        let ch = char::from_u32(c).unwrap_or('\u{fffd}');
        Ok(match ch {
            'd' => Esc::Item(ClassItem::Digit(true)),
            'D' => Esc::Item(ClassItem::Digit(false)),
            'w' => Esc::Item(ClassItem::Word(true)),
            'W' => Esc::Item(ClassItem::Word(false)),
            's' => Esc::Item(ClassItem::Space(true)),
            'S' => Esc::Item(ClassItem::Space(false)),
            't' => Esc::Char(9),
            'n' => Esc::Char(10),
            'v' => Esc::Char(11),
            'f' => Esc::Char(12),
            'r' => Esc::Char(13),
            '0' if !self
                .peek()
                .and_then(char::from_u32)
                .is_some_and(|c| c.is_ascii_digit()) =>
            {
                Esc::Char(0)
            }
            'c' => match self.peek().and_then(char::from_u32) {
                Some(l) if l.is_ascii_alphabetic() => {
                    self.pos += 1;
                    Esc::Char(l as u32 % 32)
                }
                _ => {
                    self.pos -= 1;
                    Esc::Char('\\' as u32)
                }
            },
            'x' => match self.hex(2) {
                Some(v) => Esc::Char(v),
                None => Esc::Char('x' as u32),
            },
            'u' => {
                if self.unicode && self.peek() == Some('{' as u32) {
                    let save = self.pos;
                    self.pos += 1;
                    let mut v = 0u32;
                    let mut n = 0;
                    while let Some(d) = self
                        .peek()
                        .and_then(char::from_u32)
                        .and_then(|c| c.to_digit(16))
                    {
                        v = v.saturating_mul(16).saturating_add(d);
                        self.pos += 1;
                        n += 1;
                    }
                    if n > 0 && self.eat('}') {
                        return Ok(Esc::Char(v));
                    }
                    self.pos = save;
                    return Err("Invalid Unicode escape".into());
                }
                match self.hex(4) {
                    Some(v) => {
                        // a surrogate pair written as two escapes is one code point in unicode mode
                        if self.unicode && (0xd800..=0xdbff).contains(&v) && self.starts_with("\\u")
                        {
                            let save = self.pos;
                            self.pos += 2;
                            if let Some(lo) = self.hex(4)
                                && (0xdc00..=0xdfff).contains(&lo)
                            {
                                return Ok(Esc::Char(
                                    0x10000 + ((v - 0xd800) << 10) + (lo - 0xdc00),
                                ));
                            }
                            self.pos = save;
                        }
                        Esc::Char(v)
                    }
                    None => Esc::Char('u' as u32),
                }
            }
            'p' | 'P' if self.unicode => {
                return Err("Invalid property name (\\p is not supported)".into());
            }
            _ => Esc::Char(c),
        })
    }

    fn class(&mut self) -> PResult<Re> {
        let negated = self.eat('^');
        let mut items = Vec::new();
        loop {
            let Some(c) = self.peek() else {
                return Err("Unterminated character class".into());
            };
            if c == ']' as u32 {
                self.pos += 1;
                break;
            }
            let lo = self.class_atom()?;
            if self.peek() == Some('-' as u32)
                && self.src.get(self.pos + 1).is_some_and(|c| *c != ']' as u32)
            {
                self.pos += 1;
                let hi = self.class_atom()?;
                match (lo, hi) {
                    (Esc::Char(a), Esc::Char(b)) => {
                        if a > b {
                            return Err("Range out of order in character class".into());
                        }
                        items.push(ClassItem::Range(a, b));
                    }
                    (a, b) => {
                        // Annex B: a class escape next to `-` is literal
                        for e in [a, Esc::Char('-' as u32), b] {
                            match e {
                                Esc::Char(c) => items.push(ClassItem::Range(c, c)),
                                Esc::Item(i) => items.push(i),
                            }
                        }
                    }
                }
            } else {
                match lo {
                    Esc::Char(c) => items.push(ClassItem::Range(c, c)),
                    Esc::Item(i) => items.push(i),
                }
            }
        }
        Ok(Re::Class { items, negated })
    }

    fn class_atom(&mut self) -> PResult<Esc> {
        let c = self.peek().ok_or("Unterminated character class")?;
        self.pos += 1;
        if c == '\\' as u32 {
            if self.peek() == Some('b' as u32) {
                self.pos += 1;
                return Ok(Esc::Char(8));
            }
            if self.peek() == Some('-' as u32) {
                self.pos += 1;
                return Ok(Esc::Char('-' as u32));
            }
            return self.class_escape();
        }
        Ok(Esc::Char(c))
    }
}

enum Esc {
    Char(u32),
    Item(ClassItem),
}

fn is_word(c: u32) -> bool {
    char::from_u32(c).is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_space(c: u32) -> bool {
    char::from_u32(c).is_some_and(crate::output::is_js_space)
}

fn is_line_terminator(c: u32) -> bool {
    matches!(c, 10 | 13 | 0x2028 | 0x2029)
}

struct Matcher<'a> {
    input: &'a [u32],
    re: &'a JsRegex,
    caps: Vec<Option<(usize, usize)>>,
}

type K<'k, 'a> = &'k mut dyn FnMut(&mut Matcher<'a>, usize) -> bool;

impl<'a> Matcher<'a> {
    fn canon(&self, c: u32) -> u32 {
        if !self.re.ignore_case {
            return c;
        }
        let Some(ch) = char::from_u32(c) else {
            return c;
        };
        if self.re.unicode {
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

    fn class_has(&self, items: &[ClassItem], c: u32) -> bool {
        let one = |c: u32| {
            items.iter().any(|it| match it {
                ClassItem::Range(a, b) => *a <= c && c <= *b,
                ClassItem::Digit(pos) => (48..=57).contains(&c) == *pos,
                ClassItem::Word(pos) => is_word(c) == *pos,
                ClassItem::Space(pos) => is_space(c) == *pos,
            })
        };
        if one(c) {
            return true;
        }
        if self.re.ignore_case {
            let cc = self.canon(c);
            // try the other cases of the character
            if let Some(ch) = char::from_u32(c) {
                for alt in ch.to_lowercase().chain(ch.to_uppercase()) {
                    if self.canon(alt as u32) == cc && one(alt as u32) {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn at_word(&self, pos: usize) -> bool {
        pos < self.input.len() && is_word(self.input[pos])
    }

    fn m(&mut self, n: &Re, pos: usize, k: K<'_, 'a>) -> bool {
        match n {
            Re::Empty => k(self, pos),
            Re::Char(c) => {
                if pos < self.input.len() && self.canon(self.input[pos]) == self.canon(*c) {
                    k(self, pos + 1)
                } else {
                    false
                }
            }
            Re::Any => {
                if pos < self.input.len()
                    && (self.re.dot_all || !is_line_terminator(self.input[pos]))
                {
                    k(self, pos + 1)
                } else {
                    false
                }
            }
            Re::Class { items, negated } => {
                if pos < self.input.len() && self.class_has(items, self.input[pos]) != *negated {
                    k(self, pos + 1)
                } else {
                    false
                }
            }
            Re::Start => {
                if pos == 0 || (self.re.multiline && is_line_terminator(self.input[pos - 1])) {
                    k(self, pos)
                } else {
                    false
                }
            }
            Re::End => {
                if pos == self.input.len()
                    || (self.re.multiline && is_line_terminator(self.input[pos]))
                {
                    k(self, pos)
                } else {
                    false
                }
            }
            Re::WordBoundary(want) => {
                let a = pos > 0 && self.at_word(pos - 1);
                let b = self.at_word(pos);
                if (a != b) == *want {
                    k(self, pos)
                } else {
                    false
                }
            }
            Re::Group(inner, cap) => match cap {
                None => self.m(inner, pos, k),
                Some(idx) => {
                    let idx = *idx;
                    self.m(inner, pos, &mut |s, p| {
                        let old = s.caps[idx];
                        s.caps[idx] = Some((pos, p));
                        if k(s, p) {
                            true
                        } else {
                            s.caps[idx] = old;
                            false
                        }
                    })
                }
            },
            Re::Seq(items) => self.seq(items, pos, k),
            Re::Alt(alts) => {
                for a in alts {
                    if self.m(a, pos, k) {
                        return true;
                    }
                }
                false
            }
            Re::Repeat {
                node,
                min,
                max,
                greedy,
            } => self.rep(node, *min, *max, *greedy, 0, pos, k),
            Re::Backref(n) => self.backref(Some(*n), pos, k),
            Re::NamedBackref(name) => {
                let idx = self
                    .re
                    .names
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, i)| *i);
                self.backref(idx, pos, k)
            }
            Re::Look {
                node,
                ahead,
                negated,
            } => {
                let found = if *ahead {
                    self.m(node, pos, &mut |_, _| true)
                } else {
                    (0..=pos)
                        .rev()
                        .any(|start| self.m(node, start, &mut |_, p| p == pos))
                };
                if found != *negated {
                    k(self, pos)
                } else {
                    false
                }
            }
        }
    }

    fn backref(&mut self, idx: Option<usize>, pos: usize, k: K<'_, 'a>) -> bool {
        let Some(idx) = idx.filter(|i| *i < self.caps.len()) else {
            return k(self, pos);
        };
        match self.caps[idx] {
            None => k(self, pos),
            Some((a, b)) => {
                let len = b - a;
                if pos + len > self.input.len() {
                    return false;
                }
                for i in 0..len {
                    if self.canon(self.input[a + i]) != self.canon(self.input[pos + i]) {
                        return false;
                    }
                }
                k(self, pos + len)
            }
        }
    }

    fn seq(&mut self, items: &[Re], pos: usize, k: K<'_, 'a>) -> bool {
        match items.split_first() {
            None => k(self, pos),
            Some((first, rest)) => self.m(first, pos, &mut |s, p| s.seq(rest, p, k)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rep(
        &mut self,
        node: &Re,
        min: usize,
        max: usize,
        greedy: bool,
        count: usize,
        pos: usize,
        k: K<'_, 'a>,
    ) -> bool {
        let more = |s: &mut Self, k: K<'_, 'a>| -> bool {
            if count < max {
                s.m(node, pos, &mut |s2, p| {
                    if p == pos && count >= min {
                        return false;
                    }
                    s2.rep(node, min, max, greedy, count + 1, p, k)
                })
            } else {
                false
            }
        };
        if count < min {
            return more(self, k);
        }
        if greedy {
            return more(self, k) || k(self, pos);
        }
        k(self, pos) || more(self, k)
    }
}

impl JsRegex {
    /// `new RegExp(source, flags)`.
    pub fn new(source: &str, flags: &str) -> Result<JsRegex, String> {
        let mut seen = String::new();
        for f in flags.chars() {
            if !"dgimsuvy".contains(f) || seen.contains(f) {
                return Err(format!(
                    "Invalid flags supplied to RegExp constructor '{flags}'"
                ));
            }
            seen.push(f);
        }
        let unicode = flags.contains('u') || flags.contains('v');
        let src: Vec<u32> = if unicode {
            source.chars().map(|c| c as u32).collect()
        } else {
            crate::js::units(source)
                .into_iter()
                .map(u32::from)
                .collect()
        };
        let mut p = Parser {
            src: &src,
            pos: 0,
            unicode,
            groups: 0,
            names: Vec::new(),
        };
        let invalid = |msg: &str| format!("Invalid regular expression: /{source}/{flags}: {msg}");
        let root = p.disjunction().map_err(|e| invalid(&e))?;
        if p.pos < src.len() {
            return Err(invalid("Unmatched ')'"));
        }
        Ok(JsRegex {
            root,
            ignore_case: flags.contains('i'),
            multiline: flags.contains('m'),
            dot_all: flags.contains('s'),
            unicode,
            global: flags.contains('g'),
            sticky: flags.contains('y'),
            groups: p.groups,
            names: p.names,
            last_index: Cell::new(0),
        })
    }

    /// `re.test(str)`, including the `lastIndex` of a global or sticky regular expression.
    pub fn test(&self, s: &str) -> bool {
        let units = crate::js::units(s);
        // positions in `input` are code points in unicode mode, units otherwise
        let (input, offsets): (Vec<u32>, Vec<usize>) = if self.unicode {
            let mut v = Vec::new();
            let mut offs = Vec::new();
            let mut i = 0;
            while i < units.len() {
                let u = units[i] as u32;
                offs.push(i);
                if (0xd800..=0xdbff).contains(&u)
                    && i + 1 < units.len()
                    && (0xdc00..=0xdfff).contains(&(units[i + 1] as u32))
                {
                    v.push(0x10000 + ((u - 0xd800) << 10) + (units[i + 1] as u32 - 0xdc00));
                    i += 2;
                } else {
                    v.push(u);
                    i += 1;
                }
            }
            offs.push(units.len());
            (v, offs)
        } else {
            (
                units.iter().map(|u| *u as u32).collect(),
                (0..=units.len()).collect(),
            )
        };
        let uses_last_index = self.global || self.sticky;
        let start_unit = if uses_last_index {
            self.last_index.get()
        } else {
            0
        };
        if start_unit > units.len() {
            self.last_index.set(0);
            return false;
        }
        let start = offsets
            .iter()
            .position(|o| *o >= start_unit)
            .unwrap_or(input.len());
        let last_start = if self.sticky { start } else { input.len() };
        for i in start..=last_start.min(input.len()) {
            let mut m = Matcher {
                input: &input,
                re: self,
                caps: vec![None; self.groups + 1],
            };
            let mut end = None;
            if m.m(&self.root, i, &mut |_, p| {
                end = Some(p);
                true
            }) {
                if uses_last_index {
                    self.last_index.set(offsets[end.unwrap_or(i)]);
                }
                return true;
            }
        }
        if uses_last_index {
            self.last_index.set(0);
        }
        false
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
