//! The tokenizer: `pp.next`, `nextToken`, the token readers and the context tracking that decides
//! whether a `/` starts a regular expression.
use super::tokens::{Ctx, Tt};
use super::{
    Parser, R, RegexTok, TokVal, code_point_string, code_point_units, has_line_break,
    is_identifier_char, is_identifier_start, is_new_line, units_str,
};
use std::rc::Rc;

/// `nonASCIIwhitespace`: `[  -   　﻿]`.
fn non_ascii_whitespace(c: i32) -> bool {
    matches!(
        c,
        0x1680 | 0x2000..=0x200a | 0x202f | 0x205f | 0x3000 | 0xfeff
    )
}

/// `parseInt(digits, 8)` of a string of octal digits, rounded to the nearest double.
fn parse_octal(digits: &[u16]) -> f64 {
    // exact up to 2^64, then the leading bits and a sticky bit give the round-to-nearest-even result
    let mut bits: Vec<bool> = Vec::new();
    for &d in digits {
        let v = d - 48;
        bits.push(v & 4 != 0);
        bits.push(v & 2 != 0);
        bits.push(v & 1 != 0);
    }
    let first = bits.iter().position(|&b| b);
    let Some(first) = first else { return 0.0 };
    let bits = &bits[first..];
    if bits.len() <= 53 {
        return bits
            .iter()
            .fold(0.0, |a, &b| a * 2.0 + if b { 1.0 } else { 0.0 });
    }
    let mut mant: u64 = 0;
    for &b in &bits[..53] {
        mant = mant * 2 + b as u64;
    }
    let round_bit = bits[53];
    let sticky = bits[54..].iter().any(|&b| b);
    if round_bit && (sticky || mant & 1 == 1) {
        mant += 1;
    }
    (mant as f64) * 2f64.powi((bits.len() - 53) as i32)
}

/// `BigInt(text)` for a literal without separators and `n`: `0x..`, `0o..`, `0b..` or decimal digits,
/// as the decimal string `toString()` gives.
fn bigint_to_decimal(text: &str) -> String {
    let (radix, digits) = match text.get(..2) {
        Some("0x") | Some("0X") => (16u32, &text[2..]),
        Some("0o") | Some("0O") => (8, &text[2..]),
        Some("0b") | Some("0B") => (2, &text[2..]),
        _ => (10, text),
    };
    // little-endian base 1e9 limbs
    let mut limbs: Vec<u32> = vec![0];
    for c in digits.chars() {
        let d = c.to_digit(radix).unwrap_or(0);
        let mut carry = d as u64;
        for l in limbs.iter_mut() {
            let v = *l as u64 * radix as u64 + carry;
            *l = (v % 1_000_000_000) as u32;
            carry = v / 1_000_000_000;
        }
        while carry > 0 {
            limbs.push((carry % 1_000_000_000) as u32);
            carry /= 1_000_000_000;
        }
    }
    let mut out = String::new();
    for (i, l) in limbs.iter().rev().enumerate() {
        if i == 0 {
            out.push_str(&l.to_string());
        } else {
            out.push_str(&format!("{l:09}"));
        }
    }
    out
}

impl Parser {
    pub fn next(&mut self, ignore_escape_sequence_in_keyword: bool) -> R<()> {
        if !ignore_escape_sequence_in_keyword
            && let Some(k) = self.ty.keyword()
            && self.contains_esc
        {
            return self.raise_recoverable(self.start, &format!("Escape sequence in keyword {k}"));
        }
        self.last_tok_end = self.end;
        self.last_tok_start = self.start;
        self.last_tok_end_loc = self.end_loc;
        self.last_tok_start_loc = self.start_loc;
        self.next_token()
    }

    pub fn cur_context(&self) -> Ctx {
        self.context.last().copied().unwrap_or(Ctx::BStat)
    }

    pub fn next_token(&mut self) -> R<()> {
        let cur_context = self.cur_context();
        if !cur_context.preserve_space() {
            self.skip_space()?;
        }
        self.start = self.pos;
        self.start_loc = self.cur_position();
        if self.pos >= self.input.len() {
            return self.finish_token(Tt::Eof, TokVal::None);
        }
        if cur_context == Ctx::QTmpl {
            return self.try_read_template_token();
        }
        let code = self.full_char_code_at_pos();
        self.read_token(code)
    }

    fn read_token(&mut self, code: i32) -> R<()> {
        // Identifier or keyword. '\uXXXX' sequences are allowed in identifiers, so '\' also dispatches.
        if is_identifier_start(code, self.ev >= 6) || code == 92 {
            return self.read_word();
        }
        self.get_token_from_code(code)
    }

    pub fn full_char_code_at_pos(&self) -> i32 {
        let code = self.ch(self.pos);
        if code < 0 {
            return -1;
        }
        if code <= 0xd7ff || code >= 0xdc00 {
            return code;
        }
        let next = self.ch(self.pos + 1);
        if next < 0 {
            return -1; // NaN: `(code << 10) + NaN`
        }
        if next <= 0xdbff || next >= 0xe000 {
            code
        } else {
            (code << 10) + next - 0x35fdc00
        }
    }

    fn skip_block_comment(&mut self) -> R<()> {
        let start = self.pos;
        self.pos += 2;
        let mut end = None;
        let mut i = self.pos;
        while i + 1 < self.input.len() {
            if self.input[i] == 42 && self.input[i + 1] == 47 {
                end = Some(i);
                break;
            }
            i += 1;
        }
        let Some(end) = end else {
            return self.raise(self.pos - 2, "Unterminated comment");
        };
        self.pos = end + 2;
        let mut pos = start;
        while let Some(nb) = super::next_line_break(&self.input, pos, self.pos) {
            self.cur_line += 1;
            self.line_start = nb;
            pos = nb;
        }
        Ok(())
    }

    pub fn skip_line_comment(&mut self, start_skip: usize) {
        self.pos += start_skip;
        let mut ch = self.ch(self.pos);
        while self.pos < self.input.len() && !is_new_line(ch) {
            self.pos += 1;
            ch = self.ch(self.pos);
        }
    }

    pub fn skip_space(&mut self) -> R<()> {
        while self.pos < self.input.len() {
            let ch = self.input[self.pos] as i32;
            match ch {
                32 | 160 => self.pos += 1,
                13 | 10 | 8232 | 8233 => {
                    if ch == 13 && self.ch(self.pos + 1) == 10 {
                        self.pos += 1;
                    }
                    self.pos += 1;
                    self.cur_line += 1;
                    self.line_start = self.pos;
                }
                47 => match self.ch(self.pos + 1) {
                    42 => self.skip_block_comment()?,
                    47 => self.skip_line_comment(2),
                    _ => break,
                },
                _ => {
                    if (ch > 8 && ch < 14) || (ch >= 5760 && non_ascii_whitespace(ch)) {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn finish_token(&mut self, ty: Tt, val: TokVal) -> R<()> {
        self.end = self.pos;
        self.end_loc = self.cur_position();
        let prev_type = self.ty;
        self.ty = ty;
        self.value = val;
        self.update_context(prev_type);
        Ok(())
    }

    // ---- contexts ----

    fn brace_is_block(&self, prev_type: Tt) -> bool {
        let parent = self.cur_context();
        if parent == Ctx::FExpr || parent == Ctx::FStat {
            return true;
        }
        if prev_type == Tt::Colon && (parent == Ctx::BStat || parent == Ctx::BExpr) {
            return !parent.is_expr();
        }
        // The check for `tt.name && exprAllowed` detects whether we are after a `yield` or `of`.
        if prev_type == Tt::Return || (prev_type == Tt::Name && self.expr_allowed) {
            return has_line_break(self.slice(self.last_tok_end, self.start));
        }
        if matches!(
            prev_type,
            Tt::Else | Tt::Semi | Tt::Eof | Tt::ParenR | Tt::Arrow
        ) {
            return true;
        }
        if prev_type == Tt::BraceL {
            return parent == Ctx::BStat;
        }
        if matches!(prev_type, Tt::Var | Tt::Const | Tt::Name) {
            return false;
        }
        !self.expr_allowed
    }

    fn in_generator_context(&self) -> bool {
        let mut i = self.context.len();
        while i > 1 {
            i -= 1;
            let c = self.context[i];
            if c.is_function() {
                return c.generator();
            }
        }
        false
    }

    fn update_context(&mut self, prev_type: Tt) {
        let ty = self.ty;
        if ty.is_keyword() && prev_type == Tt::Dot {
            self.expr_allowed = false;
            return;
        }
        match ty {
            Tt::ParenR | Tt::BraceR => {
                if self.context.len() == 1 {
                    self.expr_allowed = true;
                    return;
                }
                let mut out = self.context.pop().unwrap_or(Ctx::BStat);
                if out == Ctx::BStat && self.cur_context().is_function() {
                    out = self.context.pop().unwrap_or(Ctx::BStat);
                }
                self.expr_allowed = !out.is_expr();
            }
            Tt::BraceL => {
                let c = if self.brace_is_block(prev_type) {
                    Ctx::BStat
                } else {
                    Ctx::BExpr
                };
                self.context.push(c);
                self.expr_allowed = true;
            }
            Tt::DollarBraceL => {
                self.context.push(Ctx::BTmpl);
                self.expr_allowed = true;
            }
            Tt::ParenL => {
                let statement_parens = matches!(prev_type, Tt::If | Tt::For | Tt::With | Tt::While);
                self.context.push(if statement_parens {
                    Ctx::PStat
                } else {
                    Ctx::PExpr
                });
                self.expr_allowed = true;
            }
            Tt::IncDec => {
                // tokExprAllowed stays unchanged
            }
            Tt::Function | Tt::Class => {
                if prev_type.before_expr()
                    && prev_type != Tt::Else
                    && !(prev_type == Tt::Semi && self.cur_context() != Ctx::PStat)
                    && !(prev_type == Tt::Return
                        && has_line_break(self.slice(self.last_tok_end, self.start)))
                    && !((prev_type == Tt::Colon || prev_type == Tt::BraceL)
                        && self.cur_context() == Ctx::BStat)
                {
                    self.context.push(Ctx::FExpr);
                } else {
                    self.context.push(Ctx::FStat);
                }
                self.expr_allowed = false;
            }
            Tt::Colon => {
                if self.cur_context().is_function() {
                    self.context.pop();
                }
                self.expr_allowed = true;
            }
            Tt::BackQuote => {
                if self.cur_context() == Ctx::QTmpl {
                    self.context.pop();
                } else {
                    self.context.push(Ctx::QTmpl);
                }
                self.expr_allowed = false;
            }
            Tt::Star => {
                if prev_type == Tt::Function
                    && let Some(last) = self.context.last_mut()
                {
                    *last = if *last == Ctx::FExpr {
                        Ctx::FExprGen
                    } else {
                        Ctx::FGen
                    };
                }
                self.expr_allowed = true;
            }
            Tt::Name => {
                let mut allowed = false;
                if self.ev >= 6
                    && prev_type != Tt::Dot
                    && ((self.value_is("of") && !self.expr_allowed)
                        || (self.value_is("yield") && self.in_generator_context()))
                {
                    allowed = true;
                }
                self.expr_allowed = allowed;
            }
            _ => self.expr_allowed = ty.before_expr(),
        }
    }

    pub fn override_context(&mut self, tok_ctx: Ctx) {
        if self.cur_context() != tok_ctx
            && let Some(last) = self.context.last_mut()
        {
            *last = tok_ctx;
        }
    }

    // ---- token reading ----

    fn read_token_dot(&mut self) -> R<()> {
        let next = self.ch(self.pos + 1);
        if (48..=57).contains(&next) {
            return self.read_number(true);
        }
        let next2 = self.ch(self.pos + 2);
        if self.ev >= 6 && next == 46 && next2 == 46 {
            self.pos += 3;
            self.finish_token(Tt::Ellipsis, TokVal::None)
        } else {
            self.pos += 1;
            self.finish_token(Tt::Dot, TokVal::None)
        }
    }

    fn read_token_slash(&mut self) -> R<()> {
        let next = self.ch(self.pos + 1);
        if self.expr_allowed {
            self.pos += 1;
            return self.read_regexp();
        }
        if next == 61 {
            return self.finish_op(Tt::Assign, 2);
        }
        self.finish_op(Tt::Slash, 1)
    }

    fn read_token_mult_modulo_exp(&mut self, code: i32) -> R<()> {
        let mut next = self.ch(self.pos + 1);
        let mut size = 1;
        let mut tokentype = if code == 42 { Tt::Star } else { Tt::Modulo };
        if self.ev >= 7 && code == 42 && next == 42 {
            size += 1;
            tokentype = Tt::StarStar;
            next = self.ch(self.pos + 2);
        }
        if next == 61 {
            return self.finish_op(Tt::Assign, size + 1);
        }
        self.finish_op(tokentype, size)
    }

    fn read_token_pipe_amp(&mut self, code: i32) -> R<()> {
        let next = self.ch(self.pos + 1);
        if next == code {
            if self.ev >= 12 {
                let next2 = self.ch(self.pos + 2);
                if next2 == 61 {
                    return self.finish_op(Tt::Assign, 3);
                }
            }
            return self.finish_op(
                if code == 124 {
                    Tt::LogicalOR
                } else {
                    Tt::LogicalAND
                },
                2,
            );
        }
        if next == 61 {
            return self.finish_op(Tt::Assign, 2);
        }
        self.finish_op(
            if code == 124 {
                Tt::BitwiseOR
            } else {
                Tt::BitwiseAND
            },
            1,
        )
    }

    fn read_token_caret(&mut self) -> R<()> {
        let next = self.ch(self.pos + 1);
        if next == 61 {
            return self.finish_op(Tt::Assign, 2);
        }
        self.finish_op(Tt::BitwiseXOR, 1)
    }

    fn read_token_plus_min(&mut self, code: i32) -> R<()> {
        let next = self.ch(self.pos + 1);
        if next == code {
            if next == 45
                && !self.in_module
                && self.ch(self.pos + 2) == 62
                && (self.last_tok_end == 0
                    || has_line_break(self.slice(self.last_tok_end, self.pos)))
            {
                // A `-->` line comment
                self.skip_line_comment(3);
                self.skip_space()?;
                return self.next_token();
            }
            return self.finish_op(Tt::IncDec, 2);
        }
        if next == 61 {
            return self.finish_op(Tt::Assign, 2);
        }
        self.finish_op(Tt::PlusMin, 1)
    }

    fn read_token_lt_gt(&mut self, code: i32) -> R<()> {
        let next = self.ch(self.pos + 1);
        let mut size = 1;
        if next == code {
            size = if code == 62 && self.ch(self.pos + 2) == 62 {
                3
            } else {
                2
            };
            if self.ch(self.pos + size) == 61 {
                return self.finish_op(Tt::Assign, size + 1);
            }
            return self.finish_op(Tt::BitShift, size);
        }
        if next == 33
            && code == 60
            && !self.in_module
            && self.ch(self.pos + 2) == 45
            && self.ch(self.pos + 3) == 45
        {
            // `<!--`, an XML-style comment that should be interpreted as a line comment
            self.skip_line_comment(4);
            self.skip_space()?;
            return self.next_token();
        }
        if next == 61 {
            size = 2;
        }
        self.finish_op(Tt::Relational, size)
    }

    fn read_token_eq_excl(&mut self, code: i32) -> R<()> {
        let next = self.ch(self.pos + 1);
        if next == 61 {
            let size = if self.ch(self.pos + 2) == 61 { 3 } else { 2 };
            return self.finish_op(Tt::Equality, size);
        }
        if code == 61 && next == 62 && self.ev >= 6 {
            self.pos += 2;
            return self.finish_token(Tt::Arrow, TokVal::None);
        }
        self.finish_op(if code == 61 { Tt::Eq } else { Tt::Prefix }, 1)
    }

    fn read_token_question(&mut self) -> R<()> {
        let ecma = self.ev;
        if ecma >= 11 {
            let next = self.ch(self.pos + 1);
            if next == 46 {
                let next2 = self.ch(self.pos + 2);
                // `next2 < 48 || next2 > 57` is false for NaN (end of input)
                if next2 >= 0 && !(48..=57).contains(&next2) {
                    return self.finish_op(Tt::QuestionDot, 2);
                }
            }
            if next == 63 {
                if ecma >= 12 {
                    let next2 = self.ch(self.pos + 2);
                    if next2 == 61 {
                        return self.finish_op(Tt::Assign, 3);
                    }
                }
                return self.finish_op(Tt::Coalesce, 2);
            }
        }
        self.finish_op(Tt::Question, 1)
    }

    fn read_token_number_sign(&mut self) -> R<()> {
        let ecma = self.ev;
        let mut code = 35;
        if ecma >= 13 {
            self.pos += 1;
            code = self.full_char_code_at_pos();
            if is_identifier_start(code, true) || code == 92 {
                let w = self.read_word1()?;
                return self.finish_token(Tt::PrivateId, TokVal::Str(Rc::from(w.as_str())));
            }
        }
        self.raise(
            self.pos,
            &format!("Unexpected character '{}'", code_point_string(code)),
        )
    }

    fn get_token_from_code(&mut self, code: i32) -> R<()> {
        match code {
            46 => self.read_token_dot(),
            40 => {
                self.pos += 1;
                self.finish_token(Tt::ParenL, TokVal::None)
            }
            41 => {
                self.pos += 1;
                self.finish_token(Tt::ParenR, TokVal::None)
            }
            59 => {
                self.pos += 1;
                self.finish_token(Tt::Semi, TokVal::None)
            }
            44 => {
                self.pos += 1;
                self.finish_token(Tt::Comma, TokVal::None)
            }
            91 => {
                self.pos += 1;
                self.finish_token(Tt::BracketL, TokVal::None)
            }
            93 => {
                self.pos += 1;
                self.finish_token(Tt::BracketR, TokVal::None)
            }
            123 => {
                self.pos += 1;
                self.finish_token(Tt::BraceL, TokVal::None)
            }
            125 => {
                self.pos += 1;
                self.finish_token(Tt::BraceR, TokVal::None)
            }
            58 => {
                self.pos += 1;
                self.finish_token(Tt::Colon, TokVal::None)
            }
            96 if self.ev >= 6 => {
                self.pos += 1;
                self.finish_token(Tt::BackQuote, TokVal::None)
            }
            48..=57 => {
                if code == 48 {
                    let next = self.ch(self.pos + 1);
                    if next == 120 || next == 88 {
                        return self.read_radix_number(16);
                    }
                    if self.ev >= 6 {
                        if next == 111 || next == 79 {
                            return self.read_radix_number(8);
                        }
                        if next == 98 || next == 66 {
                            return self.read_radix_number(2);
                        }
                    }
                }
                self.read_number(false)
            }
            34 | 39 => self.read_string(code),
            47 => self.read_token_slash(),
            37 | 42 => self.read_token_mult_modulo_exp(code),
            124 | 38 => self.read_token_pipe_amp(code),
            94 => self.read_token_caret(),
            43 | 45 => self.read_token_plus_min(code),
            60 | 62 => self.read_token_lt_gt(code),
            61 | 33 => self.read_token_eq_excl(code),
            63 => self.read_token_question(),
            126 => self.finish_op(Tt::Prefix, 1),
            35 => self.read_token_number_sign(),
            _ => self.raise(
                self.pos,
                &format!("Unexpected character '{}'", code_point_string(code)),
            ),
        }
    }

    fn finish_op(&mut self, ty: Tt, size: usize) -> R<()> {
        let s = units_str(self.slice(self.pos, self.pos + size));
        self.pos += size;
        self.finish_token(ty, TokVal::Str(Rc::from(s.as_str())))
    }

    pub fn read_regexp(&mut self) -> R<()> {
        let mut escaped = false;
        let mut in_class = false;
        let start = self.pos;
        loop {
            if self.pos >= self.input.len() {
                return self.raise(start, "Unterminated regular expression");
            }
            let ch = self.input[self.pos];
            if is_new_line(ch as i32) {
                return self.raise(start, "Unterminated regular expression");
            }
            if !escaped {
                if ch == b'[' as u16 {
                    in_class = true;
                } else if ch == b']' as u16 && in_class {
                    in_class = false;
                } else if ch == b'/' as u16 && !in_class {
                    break;
                }
                escaped = ch == b'\\' as u16;
            } else {
                escaped = false;
            }
            self.pos += 1;
        }
        let pattern = units_str(self.slice(start, self.pos));
        self.pos += 1;
        let flags_start = self.pos;
        let flags = self.read_word1()?;
        if self.contains_esc {
            return self.unexpected(Some(flags_start));
        }

        // Validate pattern
        let mut state = match self.regexp_state.take() {
            Some(s) => s,
            None => Box::new(super::regexp::RegExpState::new(self)),
        };
        state.reset(self, start, &pattern, &flags);
        let r = self
            .validate_regexp_flags(&state)
            .and_then(|_| self.validate_regexp_pattern(&mut state));
        let v8_rejects = state.v8_rejects;
        self.regexp_state = Some(state);
        r?;
        self.finish_token(
            Tt::Regexp,
            TokVal::Regex(Rc::new(RegexTok {
                pattern: Rc::from(pattern.as_str()),
                flags: Rc::from(flags.as_str()),
                v8_rejects,
            })),
        )
    }

    /// `readInt(radix, len, maybeLegacyOctalNumericLiteral)`: `None` is `null`.
    pub fn read_int(
        &mut self,
        radix: u32,
        len: Option<i64>,
        maybe_legacy_octal: bool,
    ) -> R<Option<f64>> {
        // `len` is used for character escape sequences. In that case, disallow separators.
        let allow_separators = self.ev >= 12 && len.is_none();
        let is_legacy_octal = maybe_legacy_octal && self.ch(self.pos) == 48;
        let start = self.pos;
        let mut total = 0f64;
        let mut last_code = 0;
        let mut i: i64 = 0;
        let e = len.unwrap_or(i64::MAX);
        while i < e {
            let code = self.ch(self.pos);
            if allow_separators && code == 95 {
                if is_legacy_octal {
                    return self.raise_recoverable(
                        self.pos,
                        "Numeric separator is not allowed in legacy octal numeric literals",
                    );
                }
                if last_code == 95 {
                    return self.raise_recoverable(
                        self.pos,
                        "Numeric separator must be exactly one underscore",
                    );
                }
                if i == 0 {
                    return self.raise_recoverable(
                        self.pos,
                        "Numeric separator is not allowed at the first of digits",
                    );
                }
                last_code = code;
                i += 1;
                self.pos += 1;
                continue;
            }
            let val = if code >= 97 {
                code - 97 + 10
            } else if code >= 65 {
                code - 65 + 10
            } else if (48..=57).contains(&code) {
                code - 48
            } else {
                i32::MAX
            };
            if val >= radix as i32 {
                break;
            }
            last_code = code;
            total = total * radix as f64 + val as f64;
            i += 1;
            self.pos += 1;
        }
        if allow_separators && last_code == 95 {
            return self.raise_recoverable(
                self.pos - 1,
                "Numeric separator is not allowed at the last of digits",
            );
        }
        if self.pos == start || len.is_some_and(|l| (self.pos - start) as i64 != l) {
            return Ok(None);
        }
        Ok(Some(total))
    }

    fn string_to_bigint(&self, a: usize, b: usize) -> TokVal {
        let text: String = self
            .slice(a, b)
            .iter()
            .filter(|&&c| c != 95)
            .map(|&c| c as u8 as char)
            .collect();
        TokVal::BigInt(Rc::from(bigint_to_decimal(&text).as_str()))
    }

    fn string_to_number(&self, a: usize, b: usize, legacy_octal: bool) -> f64 {
        if legacy_octal {
            return parse_octal(self.slice(a, b));
        }
        // `parseFloat(str.replace(/_/g, ""))`
        let text: String = self
            .slice(a, b)
            .iter()
            .filter(|&&c| c != 95)
            .map(|&c| c as u8 as char)
            .collect();
        text.parse::<f64>().unwrap_or(f64::NAN)
    }

    fn read_radix_number(&mut self, radix: u32) -> R<()> {
        let start = self.pos;
        self.pos += 2; // 0x
        let val = self.read_int(radix, None, false)?;
        let Some(v) = val else {
            return self.raise(self.start + 2, &format!("Expected number in radix {radix}"));
        };
        if self.ev >= 11 && self.ch(self.pos) == 110 {
            let tv = self.string_to_bigint(start, self.pos);
            self.pos += 1;
            return self.finish_token(Tt::Num, tv);
        } else if is_identifier_start(self.full_char_code_at_pos(), true) {
            return self.raise(self.pos, "Identifier directly after number");
        }
        self.finish_token(Tt::Num, TokVal::Num(v))
    }

    fn read_number(&mut self, starts_with_dot: bool) -> R<()> {
        let start = self.pos;
        if !starts_with_dot && self.read_int(10, None, true)?.is_none() {
            return self.raise(start, "Invalid number");
        }
        let mut octal = self.pos - start >= 2 && self.ch(start) == 48;
        if octal && self.strict {
            return self.raise(start, "Invalid number");
        }
        let mut next = self.ch(self.pos);
        if !octal && !starts_with_dot && self.ev >= 11 && next == 110 {
            let val = self.string_to_bigint(start, self.pos);
            self.pos += 1;
            if is_identifier_start(self.full_char_code_at_pos(), true) {
                return self.raise(self.pos, "Identifier directly after number");
            }
            return self.finish_token(Tt::Num, val);
        }
        if octal
            && self
                .slice(start, self.pos)
                .iter()
                .any(|&c| c == 56 || c == 57)
        {
            octal = false;
        }
        if next == 46 && !octal {
            self.pos += 1;
            self.read_int(10, None, false)?;
            next = self.ch(self.pos);
        }
        if (next == 69 || next == 101) && !octal {
            self.pos += 1;
            next = self.ch(self.pos);
            if next == 43 || next == 45 {
                self.pos += 1;
            }
            if self.read_int(10, None, false)?.is_none() {
                return self.raise(start, "Invalid number");
            }
        }
        if is_identifier_start(self.full_char_code_at_pos(), true) {
            return self.raise(self.pos, "Identifier directly after number");
        }
        let val = self.string_to_number(start, self.pos, octal);
        self.finish_token(Tt::Num, TokVal::Num(val))
    }

    /// `readCodePoint`: the code point of `\u....` / `\u{...}` (the `u` is already read).
    fn read_code_point(&mut self) -> R<f64> {
        let ch = self.ch(self.pos);
        if ch == 123 {
            if self.ev < 6 {
                return self.unexpected(None);
            }
            self.pos += 1;
            let code_pos = self.pos;
            let close = self.input[self.pos.min(self.input.len())..]
                .iter()
                .position(|&c| c == 125)
                .map(|i| (i + self.pos) as i64)
                .unwrap_or(-1);
            let code = self.read_hex_char(close - self.pos as i64)?;
            self.pos += 1;
            if code > 1114111.0 {
                return self.invalid_string_token(code_pos, "Code point out of bounds");
            }
            Ok(code)
        } else {
            self.read_hex_char(4)
        }
    }

    fn read_string(&mut self, quote: i32) -> R<()> {
        let mut out: Vec<u16> = Vec::new();
        self.pos += 1;
        let mut chunk_start = self.pos;
        loop {
            if self.pos >= self.input.len() {
                return self.raise(self.start, "Unterminated string constant");
            }
            let ch = self.ch(self.pos);
            if ch == quote {
                break;
            }
            if ch == 92 {
                out.extend_from_slice(self.slice(chunk_start, self.pos));
                let esc = self.read_escaped_char(false)?;
                out.extend_from_slice(&esc);
                chunk_start = self.pos;
            } else if ch == 0x2028 || ch == 0x2029 {
                if self.ev < 10 {
                    return self.raise(self.start, "Unterminated string constant");
                }
                self.pos += 1;
                self.cur_line += 1;
                self.line_start = self.pos;
            } else {
                if is_new_line(ch) {
                    return self.raise(self.start, "Unterminated string constant");
                }
                self.pos += 1;
            }
        }
        out.extend_from_slice(self.slice(chunk_start, self.pos));
        self.pos += 1;
        let s = units_str(&out);
        self.finish_token(Tt::String, TokVal::Str(Rc::from(s.as_str())))
    }

    // ---- templates ----

    pub fn try_read_template_token(&mut self) -> R<()> {
        self.in_template_element = true;
        match self.read_tmpl_token() {
            Ok(()) => {}
            Err(super::Fail::InvalidTemplate) => self.read_invalid_template_token()?,
            Err(e) => return Err(e),
        }
        self.in_template_element = false;
        Ok(())
    }

    pub fn invalid_string_token<T>(&self, position: usize, message: &str) -> R<T> {
        if self.in_template_element && self.ev >= 9 {
            Err(super::Fail::InvalidTemplate)
        } else {
            self.raise(position, message)
        }
    }

    fn read_tmpl_token(&mut self) -> R<()> {
        let mut out: Vec<u16> = Vec::new();
        let mut chunk_start = self.pos;
        loop {
            if self.pos >= self.input.len() {
                return self.raise(self.start, "Unterminated template");
            }
            let ch = self.ch(self.pos);
            if ch == 96 || (ch == 36 && self.ch(self.pos + 1) == 123) {
                if self.pos == self.start
                    && (self.ty == Tt::Template || self.ty == Tt::InvalidTemplate)
                {
                    if ch == 36 {
                        self.pos += 2;
                        return self.finish_token(Tt::DollarBraceL, TokVal::None);
                    } else {
                        self.pos += 1;
                        return self.finish_token(Tt::BackQuote, TokVal::None);
                    }
                }
                out.extend_from_slice(self.slice(chunk_start, self.pos));
                let s = units_str(&out);
                return self.finish_token(Tt::Template, TokVal::Str(Rc::from(s.as_str())));
            }
            if ch == 92 {
                out.extend_from_slice(self.slice(chunk_start, self.pos));
                let esc = self.read_escaped_char(true)?;
                out.extend_from_slice(&esc);
                chunk_start = self.pos;
            } else if is_new_line(ch) {
                out.extend_from_slice(self.slice(chunk_start, self.pos));
                self.pos += 1;
                match ch {
                    13 => {
                        if self.ch(self.pos) == 10 {
                            self.pos += 1;
                        }
                        out.push(10);
                    }
                    10 => out.push(10),
                    _ => out.push(ch as u16),
                }
                self.cur_line += 1;
                self.line_start = self.pos;
                chunk_start = self.pos;
            } else {
                self.pos += 1;
            }
        }
    }

    /// Reads a template token to search for the end, without validating any escape sequences.
    fn read_invalid_template_token(&mut self) -> R<()> {
        while self.pos < self.input.len() {
            match self.input[self.pos] {
                92 => self.pos += 1,
                c @ (36 | 96) => {
                    if c == 36 && self.ch(self.pos + 1) != 123 {
                        self.pos += 1;
                        continue;
                    }
                    let s = units_str(self.slice(self.start, self.pos));
                    return self
                        .finish_token(Tt::InvalidTemplate, TokVal::Str(Rc::from(s.as_str())));
                }
                c @ (13 | 10 | 0x2028 | 0x2029) => {
                    if c == 13 && self.ch(self.pos + 1) == 10 {
                        self.pos += 1;
                    }
                    self.cur_line += 1;
                    self.line_start = self.pos + 1;
                }
                _ => {}
            }
            self.pos += 1;
        }
        self.raise(self.start, "Unterminated template")
    }

    // ---- escapes ----

    /// `readEscapedChar(inTemplate)`: the units an escape sequence stands for.
    fn read_escaped_char(&mut self, in_template: bool) -> R<Vec<u16>> {
        self.pos += 1;
        let mut ch = self.ch(self.pos);
        self.pos += 1;
        match ch {
            110 => return Ok(vec![10]),
            114 => return Ok(vec![13]),
            120 => {
                let n = self.read_hex_char(2)?;
                return Ok(vec![n as u16]);
            }
            117 => {
                let cp = self.read_code_point()?;
                return Ok(code_point_units(cp as i32));
            }
            116 => return Ok(vec![9]),
            98 => return Ok(vec![8]),
            118 => return Ok(vec![11]),
            102 => return Ok(vec![12]),
            13 | 10 => {
                if ch == 13 && self.ch(self.pos) == 10 {
                    self.pos += 1;
                }
                self.line_start = self.pos;
                self.cur_line += 1;
                return Ok(Vec::new());
            }
            56 | 57 => {
                if self.strict {
                    return self.invalid_string_token(self.pos - 1, "Invalid escape sequence");
                }
                if in_template {
                    let code_pos = self.pos - 1;
                    return self.invalid_string_token(
                        code_pos,
                        "Invalid escape sequence in template string",
                    );
                }
            }
            _ => {}
        }
        // default:
        if (48..=55).contains(&ch) {
            let from = self.pos - 1;
            let mut oct_len = 0;
            while oct_len < 3 && (48..=55).contains(&self.ch(from + oct_len)) {
                oct_len += 1;
            }
            let mut digits = self.slice(from, from + oct_len).to_vec();
            let mut octal = parse_octal(&digits);
            if octal > 255.0 {
                digits.pop();
                octal = parse_octal(&digits);
            }
            self.pos += digits.len() - 1;
            ch = self.ch(self.pos);
            if (!(digits.len() == 1 && digits[0] == 48) || ch == 56 || ch == 57)
                && (self.strict || in_template)
            {
                return self.invalid_string_token(
                    self.pos - 1 - digits.len(),
                    if in_template {
                        "Octal literal in template string"
                    } else {
                        "Octal literal in strict mode"
                    },
                );
            }
            return Ok(vec![octal as u16]);
        }
        if is_new_line(ch) {
            // Unicode new line characters after \ get removed from output in both
            // template literals and strings
            self.line_start = self.pos;
            self.cur_line += 1;
            return Ok(Vec::new());
        }
        if ch < 0 {
            // `String.fromCharCode(NaN)` is "\0"
            return Ok(vec![0]);
        }
        Ok(vec![ch as u16])
    }

    /// `readHexChar(len)`: a number of exactly `len` hex digits.
    fn read_hex_char(&mut self, len: i64) -> R<f64> {
        let code_pos = self.pos;
        match self.read_int(16, Some(len), false)? {
            Some(n) => Ok(n),
            None => self.invalid_string_token(code_pos, "Bad character escape sequence"),
        }
    }

    // ---- words ----

    /// `readWord1`: an identifier, as a string; sets `containsEsc`.
    pub fn read_word1(&mut self) -> R<String> {
        self.contains_esc = false;
        let mut word: Vec<u16> = Vec::new();
        let mut first = true;
        let mut chunk_start = self.pos;
        let astral = self.ev >= 6;
        while self.pos < self.input.len() {
            let ch = self.full_char_code_at_pos();
            if is_identifier_char(ch, astral) {
                self.pos += if ch <= 0xffff { 1 } else { 2 };
            } else if ch == 92 {
                self.contains_esc = true;
                word.extend_from_slice(self.slice(chunk_start, self.pos));
                let esc_start = self.pos;
                self.pos += 1;
                if self.ch(self.pos) != 117 {
                    return self.invalid_string_token(
                        self.pos,
                        "Expecting Unicode escape sequence \\uXXXX",
                    );
                }
                self.pos += 1;
                let esc = self.read_code_point()? as i32;
                let ok = if first {
                    is_identifier_start(esc, astral)
                } else {
                    is_identifier_char(esc, astral)
                };
                if !ok {
                    return self.invalid_string_token(esc_start, "Invalid Unicode escape");
                }
                word.extend_from_slice(&code_point_units(esc));
                chunk_start = self.pos;
            } else {
                break;
            }
            first = false;
        }
        word.extend_from_slice(self.slice(chunk_start, self.pos));
        Ok(units_str(&word))
    }

    pub fn is_keyword_word(&self, word: &str) -> Option<Tt> {
        let t = Tt::from_keyword(word)?;
        let ok = match word {
            "const" | "class" | "extends" | "super" => self.keyword_ver >= 6,
            "export" | "import" => self.keyword_ver >= 2,
            _ => true,
        };
        if ok { Some(t) } else { None }
    }

    /// `readWord`: an identifier or keyword token.
    fn read_word(&mut self) -> R<()> {
        let word = self.read_word1()?;
        let ty = self.is_keyword_word(&word).unwrap_or(Tt::Name);
        self.finish_token(ty, TokVal::Str(Rc::from(word.as_str())))
    }
}
