//! Validation of regular expression literals (`pp$1` and `RegExpValidationState` in acorn.js).
//!
//! Acorn checks the pattern and the flags with its own grammar and raises the same messages V8
//! does; the position of every such error is the start of the pattern.
use super::unicode_props as props;
use super::{Parser, R, code_point_string, is_identifier_char, is_identifier_start, units_str};
use std::collections::HashMap;
use std::rc::Rc;

const CHARSET_NONE: u8 = 0; // Nothing parsed
const CHARSET_OK: u8 = 1; // Construct parsed, cannot contain strings
const CHARSET_STRING: u8 = 2; // Construct parsed, can contain strings

/// `BranchID`: tracks the disjunction structure to decide whether a duplicate capture group name is
/// allowed because it is in a separate branch.
#[derive(Debug)]
pub(crate) struct BranchId {
    id: usize,
    parent: Option<Rc<BranchId>>,
    /// The `id` of the first branch of the set of sibling branches.
    base: usize,
}

impl BranchId {
    fn separated_from(&self, alt: &Option<Rc<BranchId>>) -> bool {
        // A branch is separate from another branch if they or any of their parents are siblings in
        // a given disjunction
        let mut me: Option<&BranchId> = Some(self);
        while let Some(s) = me {
            let mut other = alt.as_deref();
            while let Some(o) = other {
                if s.base == o.base && s.id != o.id {
                    return true;
                }
                other = o.parent.as_deref();
            }
            me = s.parent.as_deref();
        }
        false
    }
}

pub(crate) struct RegExpState {
    valid_flags: String,
    ecma_version: u32,
    source: Vec<u16>,
    flags: String,
    pub start: usize,
    switch_u: bool,
    switch_v: bool,
    switch_n: bool,
    pos: usize,
    last_int_value: f64,
    last_string_value: String,
    last_assertion_is_quantifiable: bool,
    num_capturing_parens: f64,
    max_back_reference: f64,
    group_names: HashMap<String, Vec<Option<Rc<BranchId>>>>,
    back_reference_names: Vec<String>,
    branch_id: Option<Rc<BranchId>>,
    next_branch_id: usize,
    /// Set when the pattern names a script that acorn accepts and V8 (Node 22's ICU) does not
    /// (`\p{Script=Hrkt}`): `new RegExp` then throws and the literal's `value` is `null`.
    pub v8_rejects: bool,
}

impl RegExpState {
    pub fn new(parser: &Parser) -> RegExpState {
        let ev = parser.ev;
        RegExpState {
            valid_flags: format!(
                "gim{}{}{}{}",
                if ev >= 6 { "uy" } else { "" },
                if ev >= 9 { "s" } else { "" },
                if ev >= 13 { "d" } else { "" },
                if ev >= 15 { "v" } else { "" }
            ),
            ecma_version: ev,
            source: Vec::new(),
            flags: String::new(),
            start: 0,
            switch_u: false,
            switch_v: false,
            switch_n: false,
            pos: 0,
            last_int_value: 0.0,
            last_string_value: String::new(),
            last_assertion_is_quantifiable: false,
            num_capturing_parens: 0.0,
            max_back_reference: 0.0,
            group_names: HashMap::new(),
            back_reference_names: Vec::new(),
            branch_id: None,
            next_branch_id: 0,
            v8_rejects: false,
        }
    }

    pub fn reset(&mut self, parser: &Parser, start: usize, pattern: &str, flags: &str) {
        let unicode_sets = flags.contains('v');
        let unicode = flags.contains('u');
        self.start = start;
        self.source = crate::js::units(pattern);
        self.flags = flags.to_string();
        self.v8_rejects = false;
        if unicode_sets && parser.ev >= 15 {
            self.switch_u = true;
            self.switch_v = true;
            self.switch_n = true;
        } else {
            self.switch_u = unicode && parser.ev >= 6;
            self.switch_v = false;
            self.switch_n = unicode && parser.ev >= 9;
        }
    }

    /// If the u flag is given, the code point at the index (a surrogate pair is combined);
    /// otherwise the code unit. -1 at the end.
    fn at(&self, i: usize, force_u: bool) -> i32 {
        let l = self.source.len();
        if i >= l {
            return -1;
        }
        let c = self.source[i] as i32;
        if !(force_u || self.switch_u) || c <= 0xD7FF || c >= 0xE000 || i + 1 >= l {
            return c;
        }
        let next = self.source[i + 1] as i32;
        if (0xDC00..=0xDFFF).contains(&next) {
            (c << 10) + next - 0x35FDC00
        } else {
            c
        }
    }

    fn next_index(&self, i: usize, force_u: bool) -> usize {
        let l = self.source.len();
        if i >= l {
            return l;
        }
        let c = self.source[i] as i32;
        if !(force_u || self.switch_u) || c <= 0xD7FF || c >= 0xE000 || i + 1 >= l {
            return i + 1;
        }
        let next = self.source[i + 1] as i32;
        if !(0xDC00..=0xDFFF).contains(&next) {
            return i + 1;
        }
        i + 2
    }

    fn current(&self, force_u: bool) -> i32 {
        self.at(self.pos, force_u)
    }

    fn lookahead(&self, force_u: bool) -> i32 {
        self.at(self.next_index(self.pos, force_u), force_u)
    }

    fn advance(&mut self, force_u: bool) {
        self.pos = self.next_index(self.pos, force_u);
    }

    fn eat(&mut self, ch: i32, force_u: bool) -> bool {
        if self.current(force_u) == ch {
            self.advance(force_u);
            return true;
        }
        false
    }

    fn eat_chars(&mut self, chs: &[i32], force_u: bool) -> bool {
        let mut pos = self.pos;
        for &ch in chs {
            let current = self.at(pos, force_u);
            if current == -1 || current != ch {
                return false;
            }
            pos = self.next_index(pos, force_u);
        }
        self.pos = pos;
        true
    }

    fn e(&mut self, ch: i32) -> bool {
        self.eat(ch, false)
    }

    fn new_branch(&mut self, parent: Option<Rc<BranchId>>, base: Option<usize>) -> Rc<BranchId> {
        let id = self.next_branch_id;
        self.next_branch_id += 1;
        Rc::new(BranchId {
            id,
            parent,
            base: base.unwrap_or(id),
        })
    }
}

fn is_syntax_character(ch: i32) -> bool {
    ch == 0x24
        || (0x28..=0x2B).contains(&ch)
        || ch == 0x2E
        || ch == 0x3F
        || (0x5B..=0x5E).contains(&ch)
        || (0x7B..=0x7D).contains(&ch)
}

fn is_control_letter(ch: i32) -> bool {
    (0x41..=0x5A).contains(&ch) || (0x61..=0x7A).contains(&ch)
}

fn is_decimal_digit(ch: i32) -> bool {
    (0x30..=0x39).contains(&ch)
}

fn is_hex_digit(ch: i32) -> bool {
    is_decimal_digit(ch) || (0x41..=0x46).contains(&ch) || (0x61..=0x66).contains(&ch)
}

fn hex_to_int(ch: i32) -> i32 {
    if (0x41..=0x46).contains(&ch) {
        return 10 + (ch - 0x41);
    }
    if (0x61..=0x66).contains(&ch) {
        return 10 + (ch - 0x61);
    }
    ch - 0x30
}

fn is_octal_digit(ch: i32) -> bool {
    (0x30..=0x37).contains(&ch)
}

fn is_regexp_identifier_start(ch: i32) -> bool {
    is_identifier_start(ch, true) || ch == 0x24 || ch == 0x5F
}

fn is_regexp_identifier_part(ch: i32) -> bool {
    is_identifier_char(ch, true) || ch == 0x24 || ch == 0x5F || ch == 0x200C || ch == 0x200D
}

fn is_regexp_modifier(ch: i32) -> bool {
    ch == 0x69 || ch == 0x6d || ch == 0x73
}

fn is_character_class_escape(ch: i32) -> bool {
    matches!(ch, 0x64 | 0x44 | 0x73 | 0x53 | 0x77 | 0x57)
}

fn is_class_set_reserved_double_punctuator_character(ch: i32) -> bool {
    ch == 0x21
        || (0x23..=0x26).contains(&ch)
        || (0x2A..=0x2C).contains(&ch)
        || ch == 0x2E
        || (0x3A..=0x40).contains(&ch)
        || ch == 0x5E
        || ch == 0x60
        || ch == 0x7E
}

fn is_class_set_syntax_character(ch: i32) -> bool {
    ch == 0x28
        || ch == 0x29
        || ch == 0x2D
        || ch == 0x2F
        || (0x5B..=0x5D).contains(&ch)
        || (0x7B..=0x7D).contains(&ch)
}

fn is_class_set_reserved_punctuator(ch: i32) -> bool {
    ch == 0x21
        || ch == 0x23
        || ch == 0x25
        || ch == 0x26
        || ch == 0x2C
        || ch == 0x2D
        || (0x3A..=0x3E).contains(&ch)
        || ch == 0x40
        || ch == 0x60
        || ch == 0x7E
}

fn words_contain(words: &str, value: &str) -> bool {
    if words.is_empty() {
        return value.is_empty();
    }
    words.split(' ').any(|w| w == value)
}

type St<'a> = &'a mut RegExpState;

impl Parser {
    fn re_raise<T>(&self, state: &RegExpState, message: &str) -> R<T> {
        self.raise_recoverable(
            state.start,
            &format!(
                "Invalid regular expression: /{}/: {}",
                units_str(&state.source),
                message
            ),
        )
    }

    /// Validate the flags part of a given RegExpLiteral.
    pub fn validate_regexp_flags(&self, state: &RegExpState) -> R<()> {
        let valid_flags = &state.valid_flags;
        let flags: Vec<char> = state.flags.chars().collect();

        let mut u = false;
        let mut v = false;

        for (i, &flag) in flags.iter().enumerate() {
            if !valid_flags.contains(flag) {
                return self.raise(state.start, "Invalid regular expression flag");
            }
            if flags[i + 1..].contains(&flag) {
                return self.raise(state.start, "Duplicate regular expression flag");
            }
            if flag == 'u' {
                u = true;
            }
            if flag == 'v' {
                v = true;
            }
        }
        if self.ev >= 15 && u && v {
            return self.raise(state.start, "Invalid regular expression flag");
        }
        Ok(())
    }

    /// Validate the pattern part of a given RegExpLiteral.
    pub fn validate_regexp_pattern(&self, state: St) -> R<()> {
        self.regexp_pattern(state)?;

        // The goal symbol for the parse is |Pattern[~U, ~N]|. If the result of parsing contains a
        // |GroupName|, reparse with the goal symbol |Pattern[~U, +N]| and use this result instead.
        if !state.switch_n && self.ev >= 9 && !state.group_names.is_empty() {
            state.switch_n = true;
            self.regexp_pattern(state)?;
        }
        Ok(())
    }

    fn regexp_pattern(&self, state: St) -> R<()> {
        state.pos = 0;
        state.last_int_value = 0.0;
        state.last_string_value.clear();
        state.last_assertion_is_quantifiable = false;
        state.num_capturing_parens = 0.0;
        state.max_back_reference = 0.0;
        state.group_names.clear();
        state.back_reference_names.clear();
        state.branch_id = None;

        self.regexp_disjunction(state)?;

        if state.pos != state.source.len() {
            // Make the same messages as V8.
            if state.e(0x29) {
                return self.re_raise(state, "Unmatched ')'");
            }
            if state.e(0x5D) || state.e(0x7D) {
                return self.re_raise(state, "Lone quantifier brackets");
            }
        }
        if state.max_back_reference > state.num_capturing_parens {
            return self.re_raise(state, "Invalid escape");
        }
        for name in &state.back_reference_names {
            if !state.group_names.contains_key(name) {
                return self.re_raise(state, "Invalid named capture referenced");
            }
        }
        Ok(())
    }

    fn regexp_disjunction(&self, state: St) -> R<()> {
        let track_disjunction = self.ev >= 16;
        if track_disjunction {
            let parent = state.branch_id.clone();
            state.branch_id = Some(state.new_branch(parent, None));
        }
        self.regexp_alternative(state)?;
        while state.e(0x7C) {
            if track_disjunction {
                // sibling()
                let cur = state.branch_id.clone();
                let (parent, base) = match &cur {
                    Some(b) => (b.parent.clone(), Some(b.base)),
                    None => (None, None),
                };
                state.branch_id = Some(state.new_branch(parent, base));
            }
            self.regexp_alternative(state)?;
        }
        if track_disjunction {
            state.branch_id = state.branch_id.as_ref().and_then(|b| b.parent.clone());
        }

        // Make the same message as V8.
        if self.regexp_eat_quantifier(state, true)? {
            return self.re_raise(state, "Nothing to repeat");
        }
        if state.e(0x7B) {
            return self.re_raise(state, "Lone quantifier brackets");
        }
        Ok(())
    }

    fn regexp_alternative(&self, state: St) -> R<()> {
        while state.pos < state.source.len() && self.regexp_eat_term(state)? {}
        Ok(())
    }

    fn regexp_eat_term(&self, state: St) -> R<bool> {
        if self.regexp_eat_assertion(state)? {
            // Handle `QuantifiableAssertion Quantifier` alternative. `state.lastAssertionIsQuantifiable`
            // is true if the last eaten Assertion is a QuantifiableAssertion.
            if state.last_assertion_is_quantifiable && self.regexp_eat_quantifier(state, false)? {
                // Make the same message as V8.
                if state.switch_u {
                    return self.re_raise(state, "Invalid quantifier");
                }
            }
            return Ok(true);
        }

        let atom = if state.switch_u {
            self.regexp_eat_atom(state)?
        } else {
            self.regexp_eat_extended_atom(state)?
        };
        if atom {
            self.regexp_eat_quantifier(state, false)?;
            return Ok(true);
        }

        Ok(false)
    }

    fn regexp_eat_assertion(&self, state: St) -> R<bool> {
        let start = state.pos;
        state.last_assertion_is_quantifiable = false;

        // ^, $
        if state.e(0x5E) || state.e(0x24) {
            return Ok(true);
        }

        // \b \B
        if state.e(0x5C) {
            if state.e(0x42) || state.e(0x62) {
                return Ok(true);
            }
            state.pos = start;
        }

        // Lookahead / Lookbehind
        if state.e(0x28) && state.e(0x3F) {
            let mut lookbehind = false;
            if self.ev >= 9 {
                lookbehind = state.e(0x3C);
            }
            if state.e(0x3D) || state.e(0x21) {
                self.regexp_disjunction(state)?;
                if !state.e(0x29) {
                    return self.re_raise(state, "Unterminated group");
                }
                state.last_assertion_is_quantifiable = !lookbehind;
                return Ok(true);
            }
        }

        state.pos = start;
        Ok(false)
    }

    fn regexp_eat_quantifier(&self, state: St, no_error: bool) -> R<bool> {
        if self.regexp_eat_quantifier_prefix(state, no_error)? {
            state.e(0x3F);
            return Ok(true);
        }
        Ok(false)
    }

    fn regexp_eat_quantifier_prefix(&self, state: St, no_error: bool) -> R<bool> {
        Ok(state.e(0x2A)
            || state.e(0x2B)
            || state.e(0x3F)
            || self.regexp_eat_braced_quantifier(state, no_error)?)
    }

    fn regexp_eat_braced_quantifier(&self, state: St, no_error: bool) -> R<bool> {
        let start = state.pos;
        if state.e(0x7B) {
            let mut max = -1.0;
            if self.regexp_eat_decimal_digits(state) {
                let min = state.last_int_value;
                if state.e(0x2C) && self.regexp_eat_decimal_digits(state) {
                    max = state.last_int_value;
                }
                if state.e(0x7D) {
                    // SyntaxError in https://www.ecma-international.org/ecma-262/8.0/#sec-term
                    if max != -1.0 && max < min && !no_error {
                        return self.re_raise(state, "numbers out of order in {} quantifier");
                    }
                    return Ok(true);
                }
            }
            if state.switch_u && !no_error {
                return self.re_raise(state, "Incomplete quantifier");
            }
            state.pos = start;
        }
        Ok(false)
    }

    fn regexp_eat_atom(&self, state: St) -> R<bool> {
        Ok(self.regexp_eat_pattern_characters(state)
            || state.e(0x2E)
            || self.regexp_eat_reverse_solidus_atom_escape(state)?
            || self.regexp_eat_character_class(state)?
            || self.regexp_eat_uncapturing_group(state)?
            || self.regexp_eat_capturing_group(state)?)
    }

    fn regexp_eat_reverse_solidus_atom_escape(&self, state: St) -> R<bool> {
        let start = state.pos;
        if state.e(0x5C) {
            if self.regexp_eat_atom_escape(state)? {
                return Ok(true);
            }
            state.pos = start;
        }
        Ok(false)
    }

    fn regexp_eat_uncapturing_group(&self, state: St) -> R<bool> {
        let start = state.pos;
        if state.e(0x28) {
            if state.e(0x3F) {
                if self.ev >= 16 {
                    let add_modifiers = self.regexp_eat_modifiers(state);
                    let has_hyphen = state.e(0x2D);
                    if !add_modifiers.is_empty() || has_hyphen {
                        let add: Vec<char> = add_modifiers.chars().collect();
                        for (i, m) in add.iter().enumerate() {
                            if add[i + 1..].contains(m) {
                                return self
                                    .re_raise(state, "Duplicate regular expression modifiers");
                            }
                        }
                        if has_hyphen {
                            let remove_modifiers = self.regexp_eat_modifiers(state);
                            if add_modifiers.is_empty()
                                && remove_modifiers.is_empty()
                                && state.current(false) == 0x3A
                            {
                                return self
                                    .re_raise(state, "Invalid regular expression modifiers");
                            }
                            let rem: Vec<char> = remove_modifiers.chars().collect();
                            for (i, m) in rem.iter().enumerate() {
                                if rem[i + 1..].contains(m) || add.contains(m) {
                                    return self
                                        .re_raise(state, "Duplicate regular expression modifiers");
                                }
                            }
                        }
                    }
                }
                if state.e(0x3A) {
                    self.regexp_disjunction(state)?;
                    if state.e(0x29) {
                        return Ok(true);
                    }
                    return self.re_raise(state, "Unterminated group");
                }
            }
            state.pos = start;
        }
        Ok(false)
    }

    fn regexp_eat_capturing_group(&self, state: St) -> R<bool> {
        if state.e(0x28) {
            if self.ev >= 9 {
                self.regexp_group_specifier(state)?;
            } else if state.current(false) == 0x3F {
                return self.re_raise(state, "Invalid group");
            }
            self.regexp_disjunction(state)?;
            if state.e(0x29) {
                state.num_capturing_parens += 1.0;
                return Ok(true);
            }
            return self.re_raise(state, "Unterminated group");
        }
        Ok(false)
    }

    // RegularExpressionModifiers :: [empty] | RegularExpressionModifiers RegularExpressionModifier
    fn regexp_eat_modifiers(&self, state: St) -> String {
        let mut modifiers = String::new();
        loop {
            let ch = state.current(false);
            if ch == -1 || !is_regexp_modifier(ch) {
                break;
            }
            modifiers.push_str(&code_point_string(ch));
            state.advance(false);
        }
        modifiers
    }

    fn regexp_eat_extended_atom(&self, state: St) -> R<bool> {
        Ok(state.e(0x2E)
            || self.regexp_eat_reverse_solidus_atom_escape(state)?
            || self.regexp_eat_character_class(state)?
            || self.regexp_eat_uncapturing_group(state)?
            || self.regexp_eat_capturing_group(state)?
            || self.regexp_eat_invalid_braced_quantifier(state)?
            || self.regexp_eat_extended_pattern_character(state))
    }

    fn regexp_eat_invalid_braced_quantifier(&self, state: St) -> R<bool> {
        if self.regexp_eat_braced_quantifier(state, true)? {
            return self.re_raise(state, "Nothing to repeat");
        }
        Ok(false)
    }

    fn regexp_eat_syntax_character(&self, state: St) -> bool {
        let ch = state.current(false);
        if is_syntax_character(ch) {
            state.last_int_value = ch as f64;
            state.advance(false);
            return true;
        }
        false
    }

    // But eat eager.
    fn regexp_eat_pattern_characters(&self, state: St) -> bool {
        let start = state.pos;
        loop {
            let ch = state.current(false);
            if ch == -1 || is_syntax_character(ch) {
                break;
            }
            state.advance(false);
        }
        state.pos != start
    }

    fn regexp_eat_extended_pattern_character(&self, state: St) -> bool {
        let ch = state.current(false);
        if ch != -1
            && ch != 0x24
            && !(0x28..=0x2B).contains(&ch)
            && ch != 0x2E
            && ch != 0x3F
            && ch != 0x5B
            && ch != 0x5E
            && ch != 0x7C
        {
            state.advance(false);
            return true;
        }
        false
    }

    // GroupSpecifier :: [empty] | `?` GroupName
    fn regexp_group_specifier(&self, state: St) -> R<()> {
        if state.e(0x3F) {
            if !self.regexp_eat_group_name(state)? {
                return self.re_raise(state, "Invalid group");
            }
            let track_disjunction = self.ev >= 16;
            let name = state.last_string_value.clone();
            let known = state.group_names.get(&name).cloned();
            if let Some(known) = &known {
                if track_disjunction {
                    for alt_id in known {
                        let sep = alt_id
                            .as_ref()
                            .is_some_and(|a| a.separated_from(&state.branch_id));
                        if !sep {
                            return self.re_raise(state, "Duplicate capture group name");
                        }
                    }
                } else {
                    return self.re_raise(state, "Duplicate capture group name");
                }
            }
            let branch = state.branch_id.clone();
            let entry = state.group_names.entry(name).or_default();
            if track_disjunction {
                entry.push(branch);
            }
        }
        Ok(())
    }

    // GroupName :: `<` RegExpIdentifierName `>`
    // Note: this updates `state.lastStringValue` property with the eaten name.
    fn regexp_eat_group_name(&self, state: St) -> R<bool> {
        state.last_string_value.clear();
        if state.e(0x3C) {
            if self.regexp_eat_regexp_identifier_name(state)? && state.e(0x3E) {
                return Ok(true);
            }
            return self.re_raise(state, "Invalid capture group name");
        }
        Ok(false)
    }

    fn regexp_eat_regexp_identifier_name(&self, state: St) -> R<bool> {
        state.last_string_value.clear();
        if self.regexp_eat_regexp_identifier_start(state)? {
            let s = code_point_string(state.last_int_value as i32);
            state.last_string_value.push_str(&s);
            while self.regexp_eat_regexp_identifier_part(state)? {
                let s = code_point_string(state.last_int_value as i32);
                state.last_string_value.push_str(&s);
            }
            return Ok(true);
        }
        Ok(false)
    }

    fn regexp_eat_regexp_identifier_start(&self, state: St) -> R<bool> {
        let start = state.pos;
        let force_u = self.ev >= 11;
        let mut ch = state.current(force_u);
        state.advance(force_u);

        if ch == 0x5C && self.regexp_eat_regexp_unicode_escape_sequence(state, force_u)? {
            ch = state.last_int_value as i32;
        }
        if is_regexp_identifier_start(ch) {
            state.last_int_value = ch as f64;
            return Ok(true);
        }

        state.pos = start;
        Ok(false)
    }

    fn regexp_eat_regexp_identifier_part(&self, state: St) -> R<bool> {
        let start = state.pos;
        let force_u = self.ev >= 11;
        let mut ch = state.current(force_u);
        state.advance(force_u);

        if ch == 0x5C && self.regexp_eat_regexp_unicode_escape_sequence(state, force_u)? {
            ch = state.last_int_value as i32;
        }
        if is_regexp_identifier_part(ch) {
            state.last_int_value = ch as f64;
            return Ok(true);
        }

        state.pos = start;
        Ok(false)
    }

    fn regexp_eat_atom_escape(&self, state: St) -> R<bool> {
        if self.regexp_eat_back_reference(state)
            || self.regexp_eat_character_class_escape(state)? != CHARSET_NONE
            || self.regexp_eat_character_escape(state)?
            || (state.switch_n && self.regexp_eat_k_group_name(state)?)
        {
            return Ok(true);
        }
        if state.switch_u {
            // Make the same message as V8.
            if state.current(false) == 0x63 {
                return self.re_raise(state, "Invalid unicode escape");
            }
            return self.re_raise(state, "Invalid escape");
        }
        Ok(false)
    }

    fn regexp_eat_back_reference(&self, state: St) -> bool {
        let start = state.pos;
        if self.regexp_eat_decimal_escape(state) {
            let n = state.last_int_value;
            if state.switch_u {
                // For SyntaxError in https://www.ecma-international.org/ecma-262/8.0/#sec-atomescape
                if n > state.max_back_reference {
                    state.max_back_reference = n;
                }
                return true;
            }
            if n <= state.num_capturing_parens {
                return true;
            }
            state.pos = start;
        }
        false
    }

    fn regexp_eat_k_group_name(&self, state: St) -> R<bool> {
        if state.e(0x6B) {
            if self.regexp_eat_group_name(state)? {
                state
                    .back_reference_names
                    .push(state.last_string_value.clone());
                return Ok(true);
            }
            return self.re_raise(state, "Invalid named reference");
        }
        Ok(false)
    }

    fn regexp_eat_character_escape(&self, state: St) -> R<bool> {
        Ok(self.regexp_eat_control_escape(state)
            || self.regexp_eat_c_control_letter(state)
            || self.regexp_eat_zero(state)
            || self.regexp_eat_hex_escape_sequence(state)?
            || self.regexp_eat_regexp_unicode_escape_sequence(state, false)?
            || (!state.switch_u && self.regexp_eat_legacy_octal_escape_sequence(state))
            || self.regexp_eat_identity_escape(state))
    }

    fn regexp_eat_c_control_letter(&self, state: St) -> bool {
        let start = state.pos;
        if state.e(0x63) {
            if self.regexp_eat_control_letter(state) {
                return true;
            }
            state.pos = start;
        }
        false
    }

    fn regexp_eat_zero(&self, state: St) -> bool {
        if state.current(false) == 0x30 && !is_decimal_digit(state.lookahead(false)) {
            state.last_int_value = 0.0;
            state.advance(false);
            return true;
        }
        false
    }

    fn regexp_eat_control_escape(&self, state: St) -> bool {
        let ch = state.current(false);
        let v = match ch {
            0x74 => 0x09,
            0x6E => 0x0A,
            0x76 => 0x0B,
            0x66 => 0x0C,
            0x72 => 0x0D,
            _ => return false,
        };
        state.last_int_value = v as f64;
        state.advance(false);
        true
    }

    fn regexp_eat_control_letter(&self, state: St) -> bool {
        let ch = state.current(false);
        if is_control_letter(ch) {
            state.last_int_value = (ch % 0x20) as f64;
            state.advance(false);
            return true;
        }
        false
    }

    fn regexp_eat_regexp_unicode_escape_sequence(&self, state: St, force_u: bool) -> R<bool> {
        let start = state.pos;
        let switch_u = force_u || state.switch_u;

        if state.e(0x75) {
            if self.regexp_eat_fixed_hex_digits(state, 4) {
                let lead = state.last_int_value;
                if switch_u && (0xD800 as f64..=0xDBFF as f64).contains(&lead) {
                    let lead_surrogate_end = state.pos;
                    if state.e(0x5C) && state.e(0x75) && self.regexp_eat_fixed_hex_digits(state, 4)
                    {
                        let trail = state.last_int_value;
                        if (0xDC00 as f64..=0xDFFF as f64).contains(&trail) {
                            state.last_int_value = (lead - 0xD800 as f64) * 0x400 as f64
                                + (trail - 0xDC00 as f64)
                                + 0x10000 as f64;
                            return Ok(true);
                        }
                    }
                    state.pos = lead_surrogate_end;
                    state.last_int_value = lead;
                }
                return Ok(true);
            }
            if switch_u
                && state.e(0x7B)
                && self.regexp_eat_hex_digits(state)
                && state.e(0x7D)
                && (0.0..=0x10FFFF as f64).contains(&state.last_int_value)
            {
                return Ok(true);
            }
            if switch_u {
                return self.re_raise(state, "Invalid unicode escape");
            }
            state.pos = start;
        }

        Ok(false)
    }

    fn regexp_eat_identity_escape(&self, state: St) -> bool {
        if state.switch_u {
            if self.regexp_eat_syntax_character(state) {
                return true;
            }
            if state.e(0x2F) {
                state.last_int_value = 0x2F as f64;
                return true;
            }
            return false;
        }

        let ch = state.current(false);
        if ch != 0x63 && (!state.switch_n || ch != 0x6B) {
            state.last_int_value = ch as f64;
            state.advance(false);
            return true;
        }

        false
    }

    fn regexp_eat_decimal_escape(&self, state: St) -> bool {
        state.last_int_value = 0.0;
        let mut ch = state.current(false);
        if (0x31..=0x39).contains(&ch) {
            loop {
                state.last_int_value = 10.0 * state.last_int_value + (ch - 0x30) as f64;
                state.advance(false);
                ch = state.current(false);
                if !(0x30..=0x39).contains(&ch) {
                    break;
                }
            }
            return true;
        }
        false
    }

    fn regexp_eat_character_class_escape(&self, state: St) -> R<u8> {
        let ch = state.current(false);

        if is_character_class_escape(ch) {
            state.last_int_value = -1.0;
            state.advance(false);
            return Ok(CHARSET_OK);
        }

        let negate = ch == 0x50;
        if state.switch_u && self.ev >= 9 && (negate || ch == 0x70) {
            state.last_int_value = -1.0;
            state.advance(false);
            if state.e(0x7B) {
                let result = self.regexp_eat_unicode_property_value_expression(state)?;
                if result != CHARSET_NONE && state.e(0x7D) {
                    if negate && result == CHARSET_STRING {
                        return self.re_raise(state, "Invalid property name");
                    }
                    return Ok(result);
                }
            }
            return self.re_raise(state, "Invalid property name");
        }

        Ok(CHARSET_NONE)
    }

    // UnicodePropertyValueExpression ::
    //   UnicodePropertyName `=` UnicodePropertyValue
    //   LoneUnicodePropertyNameOrValue
    fn regexp_eat_unicode_property_value_expression(&self, state: St) -> R<u8> {
        let start = state.pos;

        // UnicodePropertyName `=` UnicodePropertyValue
        if self.regexp_eat_unicode_property_name(state) && state.e(0x3D) {
            let name = state.last_string_value.clone();
            if self.regexp_eat_unicode_property_value(state) {
                let value = state.last_string_value.clone();
                self.regexp_validate_unicode_property_name_and_value(state, &name, &value)?;
                return Ok(CHARSET_OK);
            }
        }
        state.pos = start;

        // LoneUnicodePropertyNameOrValue
        if self.regexp_eat_unicode_property_value(state) {
            let name_or_value = state.last_string_value.clone();
            return self.regexp_validate_unicode_property_name_or_value(state, &name_or_value);
        }
        Ok(CHARSET_NONE)
    }

    fn regexp_validate_unicode_property_name_and_value(
        &self,
        state: St,
        name: &str,
        value: &str,
    ) -> R<()> {
        let ev = state.ecma_version;
        let (list, is_script) = match name {
            "General_Category" | "gc" => (props::GENERAL_CATEGORY_VALUES, false),
            "Script" | "Script_Extensions" | "sc" | "scx" => (props::script_values(ev), true),
            _ => return self.re_raise(state, "Invalid property name"),
        };
        if !words_contain(list, value) {
            return self.re_raise(state, "Invalid property value");
        }
        if is_script && matches!(value, "Hrkt" | "Katakana_Or_Hiragana") {
            state.v8_rejects = true;
        }
        Ok(())
    }

    fn regexp_validate_unicode_property_name_or_value(
        &self,
        state: St,
        name_or_value: &str,
    ) -> R<u8> {
        let ev = state.ecma_version;
        if words_contain(props::binary_properties(ev), name_or_value)
            || words_contain(props::GENERAL_CATEGORY_VALUES, name_or_value)
        {
            return Ok(CHARSET_OK);
        }
        if state.switch_v && words_contain(props::binary_properties_of_strings(ev), name_or_value) {
            return Ok(CHARSET_STRING);
        }
        self.re_raise(state, "Invalid property name")
    }

    // UnicodePropertyName :: UnicodePropertyNameCharacters
    fn regexp_eat_unicode_property_name(&self, state: St) -> bool {
        state.last_string_value.clear();
        loop {
            let ch = state.current(false);
            if !(is_control_letter(ch) || ch == 0x5F) {
                break;
            }
            let s = code_point_string(ch);
            state.last_string_value.push_str(&s);
            state.advance(false);
        }
        !state.last_string_value.is_empty()
    }

    // UnicodePropertyValue :: UnicodePropertyValueCharacters
    fn regexp_eat_unicode_property_value(&self, state: St) -> bool {
        state.last_string_value.clear();
        loop {
            let ch = state.current(false);
            if !(is_control_letter(ch) || ch == 0x5F || is_decimal_digit(ch)) {
                break;
            }
            let s = code_point_string(ch);
            state.last_string_value.push_str(&s);
            state.advance(false);
        }
        !state.last_string_value.is_empty()
    }

    fn regexp_eat_character_class(&self, state: St) -> R<bool> {
        if state.e(0x5B) {
            let negate = state.e(0x5E);
            let result = self.regexp_class_contents(state)?;
            if !state.e(0x5D) {
                return self.re_raise(state, "Unterminated character class");
            }
            if negate && result == CHARSET_STRING {
                return self.re_raise(state, "Negated character class may contain strings");
            }
            return Ok(true);
        }
        Ok(false)
    }

    fn regexp_class_contents(&self, state: St) -> R<u8> {
        if state.current(false) == 0x5D {
            return Ok(CHARSET_OK);
        }
        if state.switch_v {
            return self.regexp_class_set_expression(state);
        }
        self.regexp_non_empty_class_ranges(state)?;
        Ok(CHARSET_OK)
    }

    fn regexp_non_empty_class_ranges(&self, state: St) -> R<()> {
        while self.regexp_eat_class_atom(state)? {
            let left = state.last_int_value;
            if state.e(0x2D) && self.regexp_eat_class_atom(state)? {
                let right = state.last_int_value;
                if state.switch_u && (left == -1.0 || right == -1.0) {
                    return self.re_raise(state, "Invalid character class");
                }
                if left != -1.0 && right != -1.0 && left > right {
                    return self.re_raise(state, "Range out of order in character class");
                }
            }
        }
        Ok(())
    }

    fn regexp_eat_class_atom(&self, state: St) -> R<bool> {
        let start = state.pos;

        if state.e(0x5C) {
            if self.regexp_eat_class_escape(state)? {
                return Ok(true);
            }
            if state.switch_u {
                // Make the same message as V8.
                let ch = state.current(false);
                if ch == 0x63 || is_octal_digit(ch) {
                    return self.re_raise(state, "Invalid class escape");
                }
                return self.re_raise(state, "Invalid escape");
            }
            state.pos = start;
        }

        let ch = state.current(false);
        if ch != 0x5D {
            state.last_int_value = ch as f64;
            state.advance(false);
            return Ok(true);
        }

        Ok(false)
    }

    fn regexp_eat_class_escape(&self, state: St) -> R<bool> {
        let start = state.pos;

        if state.e(0x62) {
            state.last_int_value = 0x08 as f64;
            return Ok(true);
        }

        if state.switch_u && state.e(0x2D) {
            state.last_int_value = 0x2D as f64;
            return Ok(true);
        }

        if !state.switch_u && state.e(0x63) {
            if self.regexp_eat_class_control_letter(state) {
                return Ok(true);
            }
            state.pos = start;
        }

        Ok(
            self.regexp_eat_character_class_escape(state)? != CHARSET_NONE
                || self.regexp_eat_character_escape(state)?,
        )
    }

    fn regexp_class_set_expression(&self, state: St) -> R<u8> {
        let mut result = CHARSET_OK;
        if self.regexp_eat_class_set_range(state)? {
            // fall to the union loop
        } else {
            let mut sub_result = self.regexp_eat_class_set_operand(state)?;
            if sub_result != CHARSET_NONE {
                if sub_result == CHARSET_STRING {
                    result = CHARSET_STRING;
                }
                // https://tc39.es/ecma262/#prod-ClassIntersection
                let start = state.pos;
                while state.eat_chars(&[0x26, 0x26], false) {
                    if state.current(false) != 0x26 && {
                        sub_result = self.regexp_eat_class_set_operand(state)?;
                        sub_result != CHARSET_NONE
                    } {
                        if sub_result != CHARSET_STRING {
                            result = CHARSET_OK;
                        }
                        continue;
                    }
                    return self.re_raise(state, "Invalid character in character class");
                }
                if start != state.pos {
                    return Ok(result);
                }
                // https://tc39.es/ecma262/#prod-ClassSubtraction
                while state.eat_chars(&[0x2D, 0x2D], false) {
                    if self.regexp_eat_class_set_operand(state)? != CHARSET_NONE {
                        continue;
                    }
                    return self.re_raise(state, "Invalid character in character class");
                }
                if start != state.pos {
                    return Ok(result);
                }
            } else {
                return self.re_raise(state, "Invalid character in character class");
            }
        }
        // https://tc39.es/ecma262/#prod-ClassUnion
        loop {
            if self.regexp_eat_class_set_range(state)? {
                continue;
            }
            let sub_result = self.regexp_eat_class_set_operand(state)?;
            if sub_result == CHARSET_NONE {
                return Ok(result);
            }
            if sub_result == CHARSET_STRING {
                result = CHARSET_STRING;
            }
        }
    }

    fn regexp_eat_class_set_range(&self, state: St) -> R<bool> {
        let start = state.pos;
        if self.regexp_eat_class_set_character(state)? {
            let left = state.last_int_value;
            if state.e(0x2D) && self.regexp_eat_class_set_character(state)? {
                let right = state.last_int_value;
                if left != -1.0 && right != -1.0 && left > right {
                    return self.re_raise(state, "Range out of order in character class");
                }
                return Ok(true);
            }
            state.pos = start;
        }
        Ok(false)
    }

    fn regexp_eat_class_set_operand(&self, state: St) -> R<u8> {
        if self.regexp_eat_class_set_character(state)? {
            return Ok(CHARSET_OK);
        }
        let r = self.regexp_eat_class_string_disjunction(state)?;
        if r != CHARSET_NONE {
            return Ok(r);
        }
        self.regexp_eat_nested_class(state)
    }

    fn regexp_eat_nested_class(&self, state: St) -> R<u8> {
        let start = state.pos;
        if state.e(0x5B) {
            let negate = state.e(0x5E);
            let result = self.regexp_class_contents(state)?;
            if state.e(0x5D) {
                if negate && result == CHARSET_STRING {
                    return self.re_raise(state, "Negated character class may contain strings");
                }
                return Ok(result);
            }
            state.pos = start;
        }
        if state.e(0x5C) {
            let result = self.regexp_eat_character_class_escape(state)?;
            if result != CHARSET_NONE {
                return Ok(result);
            }
            state.pos = start;
        }
        Ok(CHARSET_NONE)
    }

    fn regexp_eat_class_string_disjunction(&self, state: St) -> R<u8> {
        let start = state.pos;
        if state.eat_chars(&[0x5C, 0x71], false) {
            if state.e(0x7B) {
                let result = self.regexp_class_string_disjunction_contents(state)?;
                if state.e(0x7D) {
                    return Ok(result);
                }
            } else {
                // Make the same message as V8.
                return self.re_raise(state, "Invalid escape");
            }
            state.pos = start;
        }
        Ok(CHARSET_NONE)
    }

    fn regexp_class_string_disjunction_contents(&self, state: St) -> R<u8> {
        let mut result = self.regexp_class_string(state)?;
        while state.e(0x7C) {
            if self.regexp_class_string(state)? == CHARSET_STRING {
                result = CHARSET_STRING;
            }
        }
        Ok(result)
    }

    fn regexp_class_string(&self, state: St) -> R<u8> {
        let mut count = 0;
        while self.regexp_eat_class_set_character(state)? {
            count += 1;
        }
        Ok(if count == 1 {
            CHARSET_OK
        } else {
            CHARSET_STRING
        })
    }

    fn regexp_eat_class_set_character(&self, state: St) -> R<bool> {
        let start = state.pos;
        if state.e(0x5C) {
            if self.regexp_eat_character_escape(state)?
                || self.regexp_eat_class_set_reserved_punctuator(state)
            {
                return Ok(true);
            }
            if state.e(0x62) {
                state.last_int_value = 0x08 as f64;
                return Ok(true);
            }
            state.pos = start;
            return Ok(false);
        }
        let ch = state.current(false);
        if ch < 0
            || (ch == state.lookahead(false)
                && is_class_set_reserved_double_punctuator_character(ch))
        {
            return Ok(false);
        }
        if is_class_set_syntax_character(ch) {
            return Ok(false);
        }
        state.advance(false);
        state.last_int_value = ch as f64;
        Ok(true)
    }

    fn regexp_eat_class_set_reserved_punctuator(&self, state: St) -> bool {
        let ch = state.current(false);
        if is_class_set_reserved_punctuator(ch) {
            state.last_int_value = ch as f64;
            state.advance(false);
            return true;
        }
        false
    }

    fn regexp_eat_class_control_letter(&self, state: St) -> bool {
        let ch = state.current(false);
        if is_decimal_digit(ch) || ch == 0x5F {
            state.last_int_value = (ch % 0x20) as f64;
            state.advance(false);
            return true;
        }
        false
    }

    fn regexp_eat_hex_escape_sequence(&self, state: St) -> R<bool> {
        let start = state.pos;
        if state.e(0x78) {
            if self.regexp_eat_fixed_hex_digits(state, 2) {
                return Ok(true);
            }
            if state.switch_u {
                return self.re_raise(state, "Invalid escape");
            }
            state.pos = start;
        }
        Ok(false)
    }

    fn regexp_eat_decimal_digits(&self, state: St) -> bool {
        let start = state.pos;
        state.last_int_value = 0.0;
        loop {
            let ch = state.current(false);
            if !is_decimal_digit(ch) {
                break;
            }
            state.last_int_value = 10.0 * state.last_int_value + (ch - 0x30) as f64;
            state.advance(false);
        }
        state.pos != start
    }

    fn regexp_eat_hex_digits(&self, state: St) -> bool {
        let start = state.pos;
        state.last_int_value = 0.0;
        loop {
            let ch = state.current(false);
            if !is_hex_digit(ch) {
                break;
            }
            state.last_int_value = 16.0 * state.last_int_value + hex_to_int(ch) as f64;
            state.advance(false);
        }
        state.pos != start
    }

    // Allows only 0-377(octal) i.e. 0-255(decimal).
    fn regexp_eat_legacy_octal_escape_sequence(&self, state: St) -> bool {
        if self.regexp_eat_octal_digit(state) {
            let n1 = state.last_int_value;
            if self.regexp_eat_octal_digit(state) {
                let n2 = state.last_int_value;
                if n1 <= 3.0 && self.regexp_eat_octal_digit(state) {
                    state.last_int_value += n1 * 64.0 + n2 * 8.0;
                } else {
                    state.last_int_value = n1 * 8.0 + n2;
                }
            } else {
                state.last_int_value = n1;
            }
            return true;
        }
        false
    }

    fn regexp_eat_octal_digit(&self, state: St) -> bool {
        let ch = state.current(false);
        if is_octal_digit(ch) {
            state.last_int_value = (ch - 0x30) as f64;
            state.advance(false);
            return true;
        }
        state.last_int_value = 0.0;
        false
    }

    // Hex4Digits / HexDigit HexDigit in HexEscapeSequence
    fn regexp_eat_fixed_hex_digits(&self, state: St, length: usize) -> bool {
        let start = state.pos;
        state.last_int_value = 0.0;
        for _ in 0..length {
            let ch = state.current(false);
            if !is_hex_digit(ch) {
                state.pos = start;
                return false;
            }
            state.last_int_value = 16.0 * state.last_int_value + hex_to_int(ch) as f64;
            state.advance(false);
        }
        true
    }
}
