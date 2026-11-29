//! The Rust port of Starlark's lexer (`net.starlark.java.syntax.Lexer`), compared through
//! `LexerDump.tokens`, a text dump of its tokens, comments and errors.
//!
//! The Java lexer works on `char[]`, UTF-16 code units, and every offset it reports counts them;
//! this port does too (`Vec<u16>`), so a character outside the Basic Multilingual Plane is two
//! units wide, and an error about it can name one half of the pair.

#![forbid(unsafe_code)]

use std::fmt::Write;

type Units = Vec<u16>;

fn u(s: &str) -> Units {
    s.encode_utf16().collect()
}

/// What a token carries besides its kind.
enum Value {
    Str(Units),
    Int(i32),
    Long(i64),
    Big(String),
    Float(f64),
    /// A doc comment block: `(offset, text)` of each line.
    Doc(Vec<(usize, Units)>),
}

struct Comment {
    start: usize,
    text: Units,
}

struct Lexer {
    linestart: Vec<usize>,
    size: usize,
    buf: Units,
    pos: usize,
    // the current token
    kind: Option<&'static str>,
    start: usize,
    end: usize,
    value: Option<Value>,
    /// `(token, line, column, message)`: the `nextToken` call that reported it.
    errors: Vec<(usize, usize, i64, Units)>,
    calls: usize,
    /// The first position `getLocation` would throw for.
    failure: Option<String>,
    ascii_only: bool,
    type_syntax: bool,
    indent_stack: Vec<usize>,
    comments: Vec<Comment>,
    open_parens: usize,
    check_indentation: bool,
    dents: i64,
    line_only_whitespace_or_comments: bool,
}

fn is_digit(c: i32) -> bool {
    (b'0' as i32..=b'9' as i32).contains(&c)
}

fn is_xdigit(c: i32) -> bool {
    is_digit(c)
        || (b'A' as i32..=b'F' as i32).contains(&c)
        || (b'a' as i32..=b'f' as i32).contains(&c)
}

fn is_bdigit(c: i32) -> bool {
    c == b'0' as i32 || c == b'1' as i32
}

fn keyword(id: &str, type_syntax: bool) -> Option<&'static str> {
    Some(match id {
        "and" => "AND",
        "as" => "AS",
        "assert" => "ASSERT",
        "break" => "BREAK",
        "class" => "CLASS",
        "continue" => "CONTINUE",
        "def" => "DEF",
        "del" => "DEL",
        "elif" => "ELIF",
        "else" => "ELSE",
        "except" => "EXCEPT",
        "finally" => "FINALLY",
        "for" => "FOR",
        "from" => "FROM",
        "global" => "GLOBAL",
        "if" => "IF",
        "import" => "IMPORT",
        "in" => "IN",
        "is" => "IS",
        "lambda" => "LAMBDA",
        "load" => "LOAD",
        "nonlocal" => "NONLOCAL",
        "not" => "NOT",
        "or" => "OR",
        "pass" => "PASS",
        "raise" => "RAISE",
        "return" => "RETURN",
        "try" => "TRY",
        "while" => "WHILE",
        "with" => "WITH",
        "yield" => "YIELD",
        "cast" if type_syntax => "CAST",
        "isinstance" if type_syntax => "ISINSTANCE",
        _ => return None,
    })
}

/// `EQUAL_TOKENS`: the token for `c` followed by `=`.
fn equal_token(c: u16) -> Option<&'static str> {
    Some(match char::from_u32(c as u32)? {
        '=' => "EQUALS_EQUALS",
        '!' => "NOT_EQUALS",
        '>' => "GREATER_EQUALS",
        '<' => "LESS_EQUALS",
        '+' => "PLUS_EQUALS",
        '-' => "MINUS_EQUALS",
        '*' => "STAR_EQUALS",
        '/' => "SLASH_EQUALS",
        '%' => "PERCENT_EQUALS",
        '^' => "CARET_EQUALS",
        '&' => "AMPERSAND_EQUALS",
        '|' => "PIPE_EQUALS",
        _ => return None,
    })
}

impl Lexer {
    fn new(source: &str, ascii_only: bool, type_syntax: bool) -> Lexer {
        let buf = u(source);
        let mut linestart = vec![0, 0];
        for (i, c) in buf.iter().enumerate() {
            if *c == b'\n' as u16 {
                linestart.push(i + 1);
            }
        }
        Lexer {
            linestart,
            size: buf.len(),
            buf,
            pos: 0,
            kind: None,
            start: 0,
            end: 0,
            value: None,
            errors: Vec::new(),
            calls: 0,
            failure: None,
            ascii_only,
            type_syntax,
            indent_stack: vec![0],
            comments: Vec::new(),
            open_parens: 0,
            check_indentation: true,
            dents: 0,
            line_only_whitespace_or_comments: true,
        }
    }

    // ---- locations (FileLocations) ---------------------------------------------------------

    /// `getLineAt`: the 1-based line of an offset, by the same binary search.
    fn line_at(&mut self, offset: i64) -> usize {
        if offset < 0 || offset > self.size as i64 {
            if self.failure.is_none() {
                self.failure = Some(format!("IllegalStateException: Illegal position: {offset}"));
            }
            return 1;
        }
        let offset = offset as usize;
        let mut low = 1;
        let mut high = self.linestart.len() - 1;
        loop {
            if high - low <= 1 {
                return if self.linestart[high] > offset {
                    low
                } else {
                    high
                };
            }
            let medium = low + ((high - low) >> 1);
            if self.linestart[medium] > offset {
                high = medium;
            } else {
                low = medium;
            }
        }
    }

    fn error(&mut self, message: &str, pos: i64) {
        self.error_units(u(message), pos);
    }

    fn error_units(&mut self, message: Units, pos: i64) {
        let line = self.line_at(pos);
        let column = pos - self.linestart[line] as i64 + 1;
        self.errors.push((self.calls, line, column, message));
    }

    // ---- token plumbing ----------------------------------------------------------------------

    fn set_token(&mut self, kind: &'static str, start: usize, end: usize) {
        self.kind = Some(kind);
        self.start = start;
        self.end = end;
        self.value = None;
    }

    fn peek(&self, i: usize) -> i32 {
        self.buf.get(self.pos + i).map_or(-1, |c| *c as i32)
    }

    fn next(&mut self) -> i32 {
        self.pos += 1;
        self.peek(0)
    }

    fn slice(&self, start: usize, end: usize) -> Units {
        self.buf[start..end].to_vec()
    }

    fn add_comment(&mut self, start: usize, end: usize) -> usize {
        let text = self.slice(start, end);
        self.comments.push(Comment { start, text });
        self.comments.len() - 1
    }

    fn next_token(&mut self) {
        let after_newline = matches!(self.kind, Some("NEWLINE") | Some("DOC_COMMENT_BLOCK"));
        self.tokenize();
        // Always end with a NEWLINE (or DOC_COMMENT_BLOCK) token, even if no '\n' in the input.
        if self.kind == Some("EOF") && !after_newline {
            self.kind = Some("NEWLINE");
        }
        if !matches!(
            self.kind,
            Some("NEWLINE" | "INDENT" | "OUTDENT" | "DOC_COMMENT_BLOCK" | "DOC_COMMENT_TRAILING")
        ) {
            self.line_only_whitespace_or_comments = false;
        }
        self.calls += 1;
    }

    fn pop_paren(&mut self) {
        if self.open_parens == 0 {
            self.error("indentation error", self.pos as i64 - 1);
        } else {
            self.open_parens -= 1;
        }
    }

    fn newline(&mut self) {
        self.line_only_whitespace_or_comments = true;
        if self.open_parens > 0 {
            // in an expression: ignore space
            while self.pos < self.buf.len() {
                match self.buf[self.pos] {
                    0x20 | 0x09 | 0x0d => self.pos += 1,
                    _ => return,
                }
            }
        } else {
            self.check_indentation = true;
            self.set_token("NEWLINE", self.pos - 1, self.pos);
        }
    }

    fn scan_to_newline(&mut self) {
        while self.pos < self.buf.len() {
            if self.buf[self.pos] == b'\n' as u16 {
                break;
            }
            self.pos += 1;
        }
    }

    fn compute_indentation(&mut self) {
        let mut indent_len = 0usize;
        while self.pos < self.buf.len() {
            let c = self.buf[self.pos];
            if c == b' ' as u16 {
                indent_len += 1;
                self.pos += 1;
            } else if c == b'\r' as u16 {
                self.pos += 1;
            } else if c == b'\t' as u16 {
                indent_len += 1;
                self.pos += 1;
                self.error(
                    "Tab characters are not allowed for indentation. Use spaces instead.",
                    self.pos as i64,
                );
            } else if c == b'\n' as u16 {
                // entirely blank line: discard
                indent_len = 0;
                self.pos += 1;
            } else if c == b'#' as u16 {
                // line containing only indented comment
                if self.peek(1) == b':' as i32 && self.open_parens == 0 {
                    // Doc comment: the caller emits the token for it.
                    return;
                }
                let old = self.pos;
                self.scan_to_newline();
                self.add_comment(old, self.pos);
                indent_len = 0;
            } else {
                break;
            }
        }
        if self.pos == self.buf.len() {
            indent_len = 0;
        }
        let mut peeked = *self.indent_stack.last().expect("never empty");
        if peeked < indent_len {
            self.indent_stack.push(indent_len);
            self.dents += 1;
        } else if peeked > indent_len {
            while peeked > indent_len {
                self.indent_stack.pop();
                self.dents -= 1;
                peeked = *self.indent_stack.last().expect("never empty");
            }
            if peeked < indent_len {
                self.error("indentation error", self.pos as i64 - 1);
            }
        }
    }

    fn skip_triple_quote(&mut self, quot: u16) -> bool {
        if self.peek(0) == quot as i32 && self.peek(1) == quot as i32 {
            self.pos += 2;
            true
        } else {
            false
        }
    }

    fn unclosed(&mut self, literal_start: usize, literal: &Units) {
        self.error("unclosed string literal", literal_start as i64);
        self.set_token("STRING", literal_start, self.pos);
        self.value = Some(Value::Str(literal.clone()));
    }

    fn escaped_string_literal(&mut self, quot: u16, is_raw: bool) {
        let literal_start = if is_raw { self.pos - 2 } else { self.pos - 1 };
        let in_triple = self.skip_triple_quote(quot);
        let mut literal: Units = Vec::new();
        while self.pos < self.buf.len() {
            let c = self.buf[self.pos];
            self.pos += 1;
            match c {
                0x0a => {
                    if in_triple {
                        literal.push(c);
                    } else {
                        self.unclosed(literal_start, &literal);
                        return;
                    }
                }
                0x5c => {
                    // backslash
                    if self.pos == self.buf.len() {
                        self.unclosed(literal_start, &literal);
                        return;
                    }
                    if is_raw {
                        // Insert \ and the following character (a raw string cannot end with a
                        // single \).
                        literal.push(0x5c);
                        if self.peek(0) == 0x0d && self.peek(1) == 0x0a {
                            literal.push(0x0a);
                            self.pos += 2;
                        } else if self.buf[self.pos] == 0x0d || self.buf[self.pos] == 0x0a {
                            literal.push(0x0a);
                            self.pos += 1;
                        } else {
                            literal.push(self.buf[self.pos]);
                            self.pos += 1;
                        }
                        continue;
                    }
                    let c = self.buf[self.pos];
                    self.pos += 1;
                    match c {
                        0x0d => {
                            if self.peek(0) == 0x0a {
                                self.pos += 1;
                            }
                        }
                        0x0a => {} // ignore end of line character
                        0x61 => literal.push(0x07),
                        0x62 => literal.push(0x08),
                        0x66 => literal.push(0x0c),
                        0x6e => literal.push(0x0a),
                        0x72 => literal.push(0x0d),
                        0x74 => literal.push(0x09),
                        0x76 => literal.push(0x0b),
                        0x5c => literal.push(0x5c),
                        0x27 => literal.push(0x27),
                        0x22 => literal.push(0x22),
                        0x30..=0x37 => {
                            // octal escape
                            let mut octal = (c - 0x30) as u32;
                            if self.pos < self.buf.len() {
                                let d = self.buf[self.pos];
                                if (0x30..=0x37).contains(&d) {
                                    self.pos += 1;
                                    octal = (octal << 3) | (d - 0x30) as u32;
                                    if self.pos < self.buf.len() {
                                        let e = self.buf[self.pos];
                                        if (0x30..=0x37).contains(&e) {
                                            self.pos += 1;
                                            octal = (octal << 3) | (e - 0x30) as u32;
                                        }
                                    }
                                }
                            }
                            if octal > 0xff {
                                self.error(
                                    "octal escape sequence out of range (maximum is \\377)",
                                    self.pos as i64 - 1,
                                );
                            } else if self.ascii_only && octal >= 0x80 {
                                self.error(
                                    "octal escape sequence denotes non-ASCII character",
                                    self.pos as i64 - 1,
                                );
                            }
                            literal.push((octal & 0xff) as u16);
                        }
                        _ => {
                            // unknown escape => "\literal"
                            let mut message = u("invalid escape sequence: \\");
                            message.push(c);
                            message.extend(u(". Use '\\\\' to insert '\\'."));
                            self.error_units(message, self.pos as i64 - 1);
                            literal.push(0x5c);
                            literal.push(c);
                        }
                    }
                }
                0x27 | 0x22 => {
                    if c != quot || (in_triple && !self.skip_triple_quote(quot)) {
                        // Non-matching quote, treat it like a regular char.
                        literal.push(c);
                    } else {
                        // Matching close-delimiter, all done.
                        self.set_token("STRING", literal_start, self.pos);
                        self.value = Some(Value::Str(literal));
                        return;
                    }
                }
                _ => {
                    literal.push(c);
                    if self.ascii_only && c >= 0x80 {
                        self.error(
                            "string literal contains non-ASCII character",
                            self.pos as i64 - 1,
                        );
                    }
                }
            }
        }
        self.unclosed(literal_start, &literal);
    }

    fn string_literal(&mut self, quot: u16, is_raw: bool) {
        let literal_start = if is_raw { self.pos - 2 } else { self.pos - 1 };
        let content_start = self.pos;

        // Don't even attempt to parse triple-quotes here.
        if self.skip_triple_quote(quot) {
            self.pos -= 2;
            self.escaped_string_literal(quot, is_raw);
            return;
        }

        // first quick optimistic scan for a simple non-escaped string
        while self.pos < self.buf.len() {
            let c = self.buf[self.pos];
            self.pos += 1;
            match c {
                0x0a => {
                    self.error("unclosed string literal", literal_start as i64);
                    self.set_token("STRING", literal_start, self.pos);
                    self.value = Some(Value::Str(self.slice(content_start, self.pos - 1)));
                    return;
                }
                0x5c => {
                    if is_raw {
                        if self.peek(0) == 0x0d && self.peek(1) == 0x0a {
                            // a CRLF needs to be transformed into a single LF: no shortcut
                            self.pos = content_start;
                            self.escaped_string_literal(quot, true);
                            return;
                        }
                        self.pos += 1;
                        continue;
                    }
                    // hit an escape: start over and build a new string
                    self.pos = content_start;
                    self.escaped_string_literal(quot, false);
                    return;
                }
                0x27 | 0x22 if c == quot => {
                    // close-quote, all done
                    self.set_token("STRING", literal_start, self.pos);
                    self.value = Some(Value::Str(self.slice(content_start, self.pos - 1)));
                    if self.ascii_only {
                        for i in content_start..self.pos - 1 {
                            if self.buf[i] >= 0x80 {
                                self.error("string literal contains non-ASCII character", i as i64);
                            }
                        }
                    }
                    return;
                }
                _ => {}
            }
        }

        // Possible if the file ends with `r"\`: move the position back.
        if self.pos > self.buf.len() {
            self.pos = self.buf.len();
        }
        self.error("unclosed string literal", literal_start as i64);
        self.set_token("STRING", literal_start, self.pos);
        self.value = Some(Value::Str(self.slice(content_start, self.pos)));
    }

    fn doc_comments(&mut self, first: usize, first_start: usize, is_block: bool) {
        let mut last_end = self.pos;
        let mut docs = vec![first];
        if is_block {
            let first_offset = self.comments[first].start;
            let mut prev_line = self.line_at(first_offset as i64);
            while self.peek(0) == 0x0a {
                self.check_indentation = false;
                self.compute_indentation();
                if self.peek(0) != b'#' as i32 || self.peek(1) != b':' as i32 {
                    break; // not a doc comment: end of the block
                }
                let line = self.line_at(self.pos as i64);
                if line != prev_line + 1 {
                    break; // computeIndentation skipped lines of whitespace and plain comments
                }
                prev_line = line;
                let start = self.pos;
                self.scan_to_newline();
                let comment = self.add_comment(start, self.pos);
                last_end = self.pos;
                docs.push(comment);
            }
            self.set_token("DOC_COMMENT_BLOCK", first_start, last_end);
        } else {
            self.set_token("DOC_COMMENT_TRAILING", first_start, last_end);
        }
        let lines = docs
            .into_iter()
            .map(|i| (self.comments[i].start, self.comments[i].text.clone()))
            .collect();
        self.value = Some(Value::Doc(lines));
    }

    fn identifier_or_keyword(&mut self) {
        let old = self.pos - 1;
        while self.pos < self.buf.len() {
            let c = self.buf[self.pos];
            let ok = c == b'_' as u16
                || (b'a' as u16..=b'z' as u16).contains(&c)
                || (b'A' as u16..=b'Z' as u16).contains(&c)
                || (b'0' as u16..=b'9' as u16).contains(&c);
            if !ok {
                break;
            }
            self.pos += 1;
        }
        let id = self.slice(old, self.pos);
        let text = String::from_utf16(&id).expect("ASCII");
        match keyword(&text, self.type_syntax) {
            None => {
                self.set_token("IDENTIFIER", old, self.pos);
                self.value = Some(Value::Str(id));
            }
            Some(kind) => self.set_token(kind, old, self.pos),
        }
    }

    fn tokenize_two_chars(&mut self) -> bool {
        if self.pos + 2 >= self.buf.len() {
            return false;
        }
        let (c1, c2) = (self.buf[self.pos], self.buf[self.pos + 1]);
        let tok = if c2 == b'=' as u16 {
            equal_token(c1)
        } else if c2 == b'*' as u16 && c1 == b'*' as u16 {
            Some("STAR_STAR")
        } else {
            None
        };
        match tok {
            None => false,
            Some(tok) => {
                self.set_token(tok, self.pos, self.pos + 2);
                true
            }
        }
    }

    fn tokenize(&mut self) {
        if self.check_indentation {
            self.check_indentation = false;
            self.compute_indentation();
        }

        // Return saved indentation tokens.
        if self.dents != 0 {
            if self.dents < 0 {
                self.dents += 1;
                self.set_token("OUTDENT", self.pos.wrapping_sub(1), self.pos);
            } else {
                self.dents -= 1;
                self.set_token("INDENT", self.pos.wrapping_sub(1), self.pos);
            }
            return;
        }

        self.kind = None;
        while self.pos < self.buf.len() {
            if self.tokenize_two_chars() {
                self.pos += 2;
                return;
            }
            let c = self.buf[self.pos];
            self.pos += 1;
            let p = self.pos;
            match char::from_u32(c as u32).unwrap_or('\u{fffd}') {
                '{' => {
                    self.set_token("LBRACE", p - 1, p);
                    self.open_parens += 1;
                }
                '}' => {
                    self.set_token("RBRACE", p - 1, p);
                    self.pop_paren();
                }
                '(' => {
                    self.set_token("LPAREN", p - 1, p);
                    self.open_parens += 1;
                }
                ')' => {
                    self.set_token("RPAREN", p - 1, p);
                    self.pop_paren();
                }
                '[' => {
                    self.set_token("LBRACKET", p - 1, p);
                    self.open_parens += 1;
                }
                ']' => {
                    self.set_token("RBRACKET", p - 1, p);
                    self.pop_paren();
                }
                '>' => {
                    if self.peek(0) == b'>' as i32 && self.peek(1) == b'=' as i32 {
                        self.set_token("GREATER_GREATER_EQUALS", p - 1, p + 2);
                        self.pos += 2;
                    } else if self.peek(0) == b'>' as i32 {
                        self.set_token("GREATER_GREATER", p - 1, p + 1);
                        self.pos += 1;
                    } else {
                        self.set_token("GREATER", p - 1, p);
                    }
                }
                '<' => {
                    if self.peek(0) == b'<' as i32 && self.peek(1) == b'=' as i32 {
                        self.set_token("LESS_LESS_EQUALS", p - 1, p + 2);
                        self.pos += 2;
                    } else if self.peek(0) == b'<' as i32 {
                        self.set_token("LESS_LESS", p - 1, p + 1);
                        self.pos += 1;
                    } else {
                        self.set_token("LESS", p - 1, p);
                    }
                }
                ':' => self.set_token("COLON", p - 1, p),
                ',' => self.set_token("COMMA", p - 1, p),
                '+' => self.set_token("PLUS", p - 1, p),
                '-' => {
                    if self.peek(0) == b'>' as i32 {
                        self.set_token("RARROW", p - 1, p + 1);
                        self.pos += 1;
                    } else {
                        self.set_token("MINUS", p - 1, p);
                    }
                }
                '|' => self.set_token("PIPE", p - 1, p),
                '=' => self.set_token("EQUALS", p - 1, p),
                '%' => self.set_token("PERCENT", p - 1, p),
                '~' => self.set_token("TILDE", p - 1, p),
                '&' => self.set_token("AMPERSAND", p - 1, p),
                '^' => self.set_token("CARET", p - 1, p),
                '/' => {
                    if self.peek(0) == b'/' as i32 && self.peek(1) == b'=' as i32 {
                        self.set_token("SLASH_SLASH_EQUALS", p - 1, p + 2);
                        self.pos += 2;
                    } else if self.peek(0) == b'/' as i32 {
                        self.set_token("SLASH_SLASH", p - 1, p + 1);
                        self.pos += 1;
                    } else {
                        self.set_token("SLASH", p - 1, p);
                    }
                }
                ';' => self.set_token("SEMI", p - 1, p),
                '*' => self.set_token("STAR", p - 1, p),
                ' ' | '\t' | '\r' => {}
                '\\' => {
                    // Valid only at the end of a line (or in a string).
                    if self.peek(0) == 0x0a {
                        self.pos += 1;
                    } else if self.peek(0) == 0x0d && self.peek(1) == 0x0a {
                        self.pos += 2;
                    } else {
                        self.set_token("ILLEGAL", p - 1, p);
                        self.value = Some(Value::Str(vec![c]));
                    }
                }
                '\n' => self.newline(),
                '#' => {
                    let old = p - 1;
                    self.scan_to_newline();
                    let comment = self.add_comment(old, self.pos);
                    let has_prefix = self.comments[comment].text.starts_with(&u("#:"));
                    if has_prefix && self.open_parens == 0 {
                        let is_block = self.line_only_whitespace_or_comments;
                        self.doc_comments(comment, old, is_block);
                    }
                }
                '\'' | '"' => self.string_literal(c, false),
                _ => {
                    // raw strings, e.g. r"str"
                    let mut raw = false;
                    if c == b'r' as u16 {
                        let c0 = self.peek(0);
                        if c0 == b'\'' as i32 || c0 == b'"' as i32 {
                            self.pos += 1;
                            self.string_literal(c0 as u16, true);
                            raw = true;
                        }
                    }
                    if !raw {
                        // int or float literal, or dot, or ellipsis
                        if c == b'.' as u16 || is_digit(c as i32) {
                            self.pos -= 1; // unconsume
                            self.scan_number_or_dot_or_ellipsis(c as i32);
                        } else if (b'a' as u16..=b'z' as u16).contains(&c)
                            || (b'A' as u16..=b'Z' as u16).contains(&c)
                            || c == b'_' as u16
                        {
                            self.identifier_or_keyword();
                        } else {
                            let mut message = u("invalid character: '");
                            message.push(c);
                            message.push(b'\'' as u16);
                            self.error_units(message, self.pos as i64 - 1);
                        }
                    }
                }
            }
            if self.kind.is_some() {
                return;
            }
        }

        if self.indent_stack.len() > 1 {
            // top of stack is always zero
            self.set_token("NEWLINE", self.pos.wrapping_sub(1), self.pos);
            while self.indent_stack.len() > 1 {
                self.indent_stack.pop();
                self.dents -= 1;
            }
            return;
        }

        self.set_token("EOF", self.pos, self.pos);
    }

    fn scan_number_or_dot_or_ellipsis(&mut self, mut c: i32) {
        let start = self.pos;
        let mut fraction = false;
        let mut exponent = false;

        if c == b'.' as i32 {
            // dot or ellipsis or start of fraction
            if !is_digit(self.peek(1)) {
                if self.peek(1) == b'.' as i32 && self.peek(2) == b'.' as i32 {
                    self.pos += 3;
                    self.set_token("ELLIPSIS", start, self.pos);
                } else {
                    self.pos += 1;
                    self.set_token("DOT", start, self.pos);
                }
                return;
            }
            fraction = true;
        } else if c == b'0' as i32 {
            // hex, octal, binary or float
            c = self.next();
            if c == b'.' as i32 {
                fraction = true;
            } else if c == b'x' as i32 || c == b'X' as i32 {
                c = self.next();
                if !is_xdigit(c) {
                    self.error("invalid hex literal", start as i64);
                }
                while is_xdigit(c) {
                    c = self.next();
                }
            } else if c == b'o' as i32 || c == b'O' as i32 {
                c = self.next();
                while is_digit(c) {
                    c = self.next();
                }
            } else if c == b'b' as i32 || c == b'B' as i32 {
                c = self.next();
                if !is_bdigit(c) {
                    self.error("invalid binary literal", start as i64);
                }
                while is_bdigit(c) {
                    c = self.next();
                }
            } else {
                // "0" or float or obsolete octal "0755"
                while is_digit(c) {
                    c = self.next();
                }
                if c == b'.' as i32 {
                    fraction = true;
                } else if c == b'e' as i32 || c == b'E' as i32 {
                    exponent = true;
                }
            }
        } else {
            // decimal
            while is_digit(c) {
                c = self.next();
            }
            if c == b'.' as i32 {
                fraction = true;
            } else if c == b'e' as i32 || c == b'E' as i32 {
                exponent = true;
            }
        }

        if fraction {
            c = self.next(); // consume '.'
            while is_digit(c) {
                c = self.next();
            }
            if c == b'e' as i32 || c == b'E' as i32 {
                exponent = true;
            }
        }

        if exponent {
            c = self.next(); // consume [eE]
            if c == b'+' as i32 || c == b'-' as i32 {
                c = self.next();
            }
            while is_digit(c) {
                c = self.next();
            }
        }
        let _ = c;

        // float?
        if fraction || exponent {
            self.set_token("FLOAT", start, self.pos);
            let text = String::from_utf16(&self.slice(start, self.pos)).expect("ASCII");
            let value = match text.parse::<f64>() {
                Ok(v) => {
                    if !v.is_finite() {
                        self.error("floating-point literal too large", start as i64);
                    }
                    v
                }
                Err(_) => {
                    self.error("invalid float literal", start as i64);
                    0.0
                }
            };
            self.value = Some(Value::Float(value));
            return;
        }

        // int
        self.set_token("INT", start, self.pos);
        let text = String::from_utf16(&self.slice(start, self.pos)).expect("ASCII");
        match scan_int(&text) {
            Ok(v) => self.value = Some(v),
            Err(message) => {
                self.error(&message, start as i64);
                self.value = Some(Value::Int(0));
            }
        }
    }
}

/// `IntLiteral.scan`: the narrowest of Integer, Long and BigInteger holding the literal.
fn scan_int(orig: &str) -> Result<Value, String> {
    let mut radix = 10u32;
    let mut digits = orig;
    if orig.len() > 1 && orig.starts_with('0') {
        match orig.as_bytes()[1] {
            b'x' | b'X' => {
                radix = 16;
                digits = &orig[2..];
            }
            b'o' | b'O' => {
                radix = 8;
                digits = &orig[2..];
            }
            _ => {
                return Err(format!(
                    "invalid octal literal: {orig} (use '0o{}')",
                    &orig[1..]
                ));
            }
        }
    }
    // `Long.parseLong` and `new BigInteger` take digits of the radix only (the lexer gives no sign).
    let valid = !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix));
    if !valid {
        return Err(format!("invalid base-{radix} integer literal: {orig}"));
    }
    if let Ok(v) = i64::from_str_radix(digits, radix) {
        return Ok(if let Ok(i) = i32::try_from(v) {
            Value::Int(i)
        } else {
            Value::Long(v)
        });
    }
    Ok(Value::Big(big_to_decimal(digits, radix)))
}

/// Decimal text of an arbitrarily long number written in `radix`.
fn big_to_decimal(digits: &str, radix: u32) -> String {
    // little-endian base 1e9 limbs
    let mut limbs: Vec<u64> = vec![0];
    for c in digits.chars() {
        let mut carry = c.to_digit(radix).expect("checked") as u64;
        for limb in limbs.iter_mut() {
            let v = *limb * radix as u64 + carry;
            *limb = v % 1_000_000_000;
            carry = v / 1_000_000_000;
        }
        while carry > 0 {
            limbs.push(carry % 1_000_000_000);
            carry /= 1_000_000_000;
        }
    }
    let mut out = format!("{}", limbs.last().copied().unwrap_or(0));
    for limb in limbs.iter().rev().skip(1) {
        let _ = write!(out, "{limb:09}");
    }
    out
}

/// A string as `LexerDump` writes it: printable ASCII as it is, `\\` for a backslash, `\uXXXX` for
/// every other UTF-16 unit (and for the quote).
fn quote(units: &[u16]) -> String {
    let mut out = String::from("\"");
    for &c in units {
        if c == 0x5c {
            out.push_str("\\\\");
        } else if (0x20..=0x7e).contains(&c) && c != 0x22 {
            out.push(c as u8 as char);
        } else {
            let _ = write!(out, "\\u{c:04x}");
        }
    }
    out.push('"');
    out
}

/// Port of `tokens` (`LexerDump.java:18`): one line per token, then per comment, then per error.
pub fn tokens(source: String, ascii_only: bool, type_syntax: bool) -> Result<String, String> {
    let mut lexer = Lexer::new(&source, ascii_only, type_syntax);
    let mut out = String::new();
    loop {
        lexer.next_token();
        let kind = lexer.kind.expect("a token");
        let _ = write!(out, "T {kind} {} {}", lexer.start, lexer.end);
        match &lexer.value {
            None => {}
            Some(Value::Str(s)) => {
                let _ = write!(out, " s{}", quote(s));
            }
            Some(Value::Int(i)) => {
                let _ = write!(out, " i{i}");
            }
            Some(Value::Long(l)) => {
                let _ = write!(out, " l{l}");
            }
            Some(Value::Big(b)) => {
                let _ = write!(out, " b{b}");
            }
            Some(Value::Float(f)) => {
                let _ = write!(out, " d{:016x}", f.to_bits());
            }
            Some(Value::Doc(lines)) => {
                out.push_str(" D");
                for (i, (start, text)) in lines.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    let _ = write!(out, "{start}:{}", quote(text));
                }
            }
        }
        out.push('\n');
        if kind == "EOF" {
            break;
        }
    }
    if let Some(failure) = lexer.failure {
        return Err(failure);
    }
    for c in &lexer.comments {
        let _ = writeln!(out, "C {} {}", c.start, quote(&c.text));
    }
    for (token, line, column, message) in &lexer.errors {
        let _ = writeln!(out, "E {token} {line}:{column} {}", quote(message));
    }
    Ok(out)
}
