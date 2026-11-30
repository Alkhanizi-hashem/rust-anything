//! A port of acorn 8.15.0 (MIT, `acorn/dist/acorn.js`): the JavaScript parser that `terser -p acorn`
//! feeds to Terser's `from_mozilla_ast`.
//!
//! The port follows the original function by function (the names are acorn's, in snake case), keeps
//! its token and context state machine, and raises the same errors at the same offsets with the
//! same messages. A node is a dynamic object ([`node::N`]) because acorn edits nodes in place; the
//! tree is returned as [`JsValue`] objects with the fields acorn sets (`type`, `start`, `end`,
//! `loc`, `value`, `raw`, `regex`, `bigint`, `sourceType`, `directive`, ...).
//!
//! Strings are UTF-16 code units, as in JavaScript: the input is read as `Vec<u16>`, offsets and
//! columns count units, and lone surrogates in values use `js.rs`'s stand-ins.
//!
//! Not ported: `onToken`, `onComment`, `onInsertedSemicolon`, `onTrailingComma`, `directSourceFile`,
//! `parseExpressionAt`, the tokenizer iterator and `Parser.extend` plugins.
use crate::js;
use crate::jsvalue::JsValue;
use std::rc::Rc;

mod expression;
mod lval;
pub mod node;
mod regexp;
mod statement;
mod tables;
mod tokenizer;
mod tokens;
mod unicode_props;

use node::{Loc, N, Pos, ToJs};
use tokens::{Ctx, Tt};

/// How `allowReserved` is set.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AllowReserved {
    True,
    False,
    /// `"never"`: reserved words and keywords are not property names either.
    Never,
}

/// The options acorn reads (`acorn.parse(input, options)`).
#[derive(Clone, Debug)]
pub struct Options {
    /// `ecmaVersion` as given: 3, 5, 6 to 17, or a year from 2015 (`2024`); 1e8 stands for `"latest"`.
    pub ecma_version: u32,
    /// `sourceType: "module"`.
    pub module: bool,
    pub allow_reserved: Option<AllowReserved>,
    pub allow_return_outside_function: bool,
    pub allow_import_export_everywhere: bool,
    pub allow_await_outside_function: bool,
    pub allow_super_outside_method: bool,
    /// `None`: on from ecmaVersion 14 (2023).
    pub allow_hash_bang: Option<bool>,
    pub check_private_fields: bool,
    pub locations: bool,
    pub ranges: bool,
    /// `sourceFile`: put in every `loc.source`, and at the end of error messages (` in name`).
    pub source_file: Option<String>,
    pub preserve_parens: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            ecma_version: 2024,
            module: false,
            allow_reserved: None,
            allow_return_outside_function: false,
            allow_import_export_everywhere: false,
            allow_await_outside_function: false,
            allow_super_outside_method: false,
            allow_hash_bang: None,
            check_private_fields: true,
            locations: false,
            ranges: false,
            source_file: None,
            preserve_parens: false,
        }
    }
}

/// The `SyntaxError` acorn throws.
#[derive(Clone, Debug)]
pub struct AcornError {
    /// The message with ` (line:column)` and ` in <sourceFile>` appended, as `error.message`.
    pub message: String,
    pub pos: usize,
    pub line: usize,
    pub column: usize,
    pub raised_at: usize,
}

impl std::fmt::Display for AcornError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SyntaxError: {}", self.message)
    }
}

/// A thrown error inside the parser: a syntax error, or acorn's internal signal for a bad escape in a
/// template (`INVALID_TEMPLATE_ESCAPE_ERROR`), which `tryReadTemplateToken` catches.
pub(crate) enum Fail {
    Syntax(Box<AcornError>),
    InvalidTemplate,
}

pub(crate) type R<T> = Result<T, Fail>;

/// The value of a token.
#[derive(Clone, Debug)]
pub(crate) enum TokVal {
    None,
    Str(Rc<str>),
    Num(f64),
    /// A BigInt literal, as the decimal digits `BigInt#toString` gives.
    BigInt(Rc<str>),
    Regex(Rc<RegexTok>),
}

#[derive(Debug)]
pub(crate) struct RegexTok {
    pub pattern: Rc<str>,
    pub flags: Rc<str>,
    /// `new RegExp(pattern, flags)` would throw in V8 though acorn accepted the literal.
    pub v8_rejects: bool,
}

// scope flags
pub(crate) const SCOPE_TOP: u32 = 1;
pub(crate) const SCOPE_FUNCTION: u32 = 2;
pub(crate) const SCOPE_ASYNC: u32 = 4;
pub(crate) const SCOPE_GENERATOR: u32 = 8;
pub(crate) const SCOPE_ARROW: u32 = 16;
pub(crate) const SCOPE_SIMPLE_CATCH: u32 = 32;
pub(crate) const SCOPE_SUPER: u32 = 64;
pub(crate) const SCOPE_DIRECT_SUPER: u32 = 128;
pub(crate) const SCOPE_CLASS_STATIC_BLOCK: u32 = 256;
pub(crate) const SCOPE_CLASS_FIELD_INIT: u32 = 512;
pub(crate) const SCOPE_VAR: u32 = SCOPE_TOP | SCOPE_FUNCTION | SCOPE_CLASS_STATIC_BLOCK;

pub(crate) fn function_flags(is_async: bool, generator: bool) -> u32 {
    SCOPE_FUNCTION
        | if is_async { SCOPE_ASYNC } else { 0 }
        | if generator { SCOPE_GENERATOR } else { 0 }
}

// binding types
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Bind {
    None,
    Var,
    Lexical,
    Function,
    SimpleCatch,
    Outside,
}

pub(crate) struct Scope {
    pub flags: u32,
    pub var: Vec<Rc<str>>,
    pub lexical: Vec<Rc<str>>,
    pub functions: Vec<Rc<str>>,
}

/// A label in scope: `{kind, name?, statementStart?}`.
#[derive(Clone, Debug)]
pub(crate) struct Label {
    pub kind: Option<&'static str>,
    pub name: Option<Rc<str>>,
    pub statement_start: Option<usize>,
}

/// `DestructuringErrors`: positions of errors that only matter if an expression turns out to be a
/// pattern (or not), -1 when unset.
#[derive(Clone, Debug)]
pub(crate) struct DestructuringErrors {
    pub shorthand_assign: i64,
    pub trailing_comma: i64,
    pub parenthesized_assign: i64,
    pub parenthesized_bind: i64,
    pub double_proto: i64,
}

impl DestructuringErrors {
    pub fn new() -> DestructuringErrors {
        DestructuringErrors {
            shorthand_assign: -1,
            trailing_comma: -1,
            parenthesized_assign: -1,
            parenthesized_bind: -1,
            double_proto: -1,
        }
    }
}

/// `forInit`: `false`, `true`, or `"await"`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ForInit {
    No,
    Yes,
    Await,
}

impl ForInit {
    pub fn on(self) -> bool {
        self != ForInit::No
    }
}

pub(crate) struct PrivateNames {
    /// name -> "true" | "iget" | "iset" | "sget" | "sset"
    pub declared: Vec<(Rc<str>, &'static str)>,
    pub used: Vec<N>,
}

pub(crate) struct Parser {
    pub input: Vec<u16>,
    pub opts: Options,
    /// `options.ecmaVersion` after `getOptions` (2015 is 6, `"latest"` is 1e8).
    pub ev: u32,
    pub allow_reserved: AllowReserved,
    pub allow_hash_bang: bool,
    pub source_file: Option<Rc<str>>,
    /// `this.keywords`: which keyword table applies.
    pub keyword_ver: u8,
    pub reserved: Vec<&'static str>,
    pub reserved_strict: Vec<&'static str>,
    pub reserved_strict_bind: Vec<&'static str>,

    pub contains_esc: bool,
    pub pos: usize,
    pub line_start: usize,
    pub cur_line: usize,
    pub ty: Tt,
    pub value: TokVal,
    pub start: usize,
    pub end: usize,
    pub start_loc: Pos,
    pub end_loc: Pos,
    pub last_tok_end_loc: Pos,
    pub last_tok_start_loc: Pos,
    pub last_tok_start: usize,
    pub last_tok_end: usize,
    pub context: Vec<Ctx>,
    pub expr_allowed: bool,
    pub in_module: bool,
    pub strict: bool,
    pub potential_arrow_at: i64,
    pub potential_arrow_in_for_await: bool,
    pub yield_pos: usize,
    pub await_pos: usize,
    pub await_ident_pos: usize,
    pub labels: Vec<Label>,
    pub undefined_exports: Vec<(Rc<str>, N)>,
    pub scope_stack: Vec<Scope>,
    pub regexp_state: Option<Box<regexp::RegExpState>>,
    pub private_name_stack: Vec<PrivateNames>,
    pub in_template_element: bool,
    pub program: Option<N>,
}

/// `parse(input, options)`: the tree as objects.
pub fn parse(input: &str, opts: &Options) -> Result<JsValue, AcornError> {
    let program = parse_program(input, opts, None)?;
    Ok(program.to_js(&ToJs {
        ranges: opts.ranges,
    }))
}

/// `parse(input, {...options, program})`: with `program`, the statements are appended to that
/// `Program` node, which is returned (acorn's way to join several files into one tree).
pub fn parse_program(input: &str, opts: &Options, program: Option<N>) -> Result<N, AcornError> {
    let mut p = Parser::new(opts, js::units(input), program);
    match p.parse() {
        Ok(n) => Ok(n),
        Err(Fail::Syntax(e)) => Err(*e),
        // `INVALID_TEMPLATE_ESCAPE_ERROR` is caught where it is thrown
        Err(Fail::InvalidTemplate) => Err(AcornError {
            message: "Invalid template".into(),
            pos: 0,
            line: 1,
            column: 0,
            raised_at: 0,
        }),
    }
}

/// The tree of a `Program` node as objects.
pub fn program_to_js(program: &N, opts: &Options) -> JsValue {
    program.to_js(&ToJs {
        ranges: opts.ranges,
    })
}

/// `getLineInfo(input, offset)`.
fn get_line_info(input: &[u16], offset: usize) -> Pos {
    let mut line = 1;
    let mut cur = 0;
    loop {
        match next_line_break(input, cur, offset) {
            None => {
                return Pos {
                    line,
                    column: offset.saturating_sub(cur),
                };
            }
            Some(nb) => {
                line += 1;
                cur = nb;
            }
        }
    }
}

/// `nextLineBreak(code, from, end)`: the offset after the first line break in `[from, end)`.
pub(crate) fn next_line_break(code: &[u16], from: usize, end: usize) -> Option<usize> {
    let end = end.min(code.len());
    let mut i = from;
    while i < end {
        let next = code[i];
        if is_new_line(next as i32) {
            return Some(if i + 1 < end && next == 13 && code[i + 1] == 10 {
                i + 2
            } else {
                i + 1
            });
        }
        i += 1;
    }
    None
}

pub(crate) fn is_new_line(code: i32) -> bool {
    code == 10 || code == 13 || code == 0x2028 || code == 0x2029
}

/// `lineBreak.test(text)`.
pub(crate) fn has_line_break(text: &[u16]) -> bool {
    text.iter().any(|&c| is_new_line(c as i32))
}

fn binary_search(table: &[(u32, u32)], cp: u32) -> bool {
    let (mut lo, mut hi) = (0usize, table.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        let (a, b) = table[mid];
        if cp < a {
            hi = mid;
        } else if cp > b {
            lo = mid + 1;
        } else {
            return true;
        }
    }
    false
}

/// `isIdentifierStart(code, astral)`.
pub(crate) fn is_identifier_start(code: i32, astral: bool) -> bool {
    if code < 65 {
        return code == 36;
    }
    if code < 91 {
        return true;
    }
    if code < 97 {
        return code == 95;
    }
    if code < 123 {
        return true;
    }
    if code <= 0xffff {
        return code >= 0xaa && binary_search(tables::ID_START, code as u32);
    }
    if !astral {
        return false;
    }
    binary_search(tables::ID_START, code as u32)
}

/// `isIdentifierChar(code, astral)`.
pub(crate) fn is_identifier_char(code: i32, astral: bool) -> bool {
    if code < 48 {
        return code == 36;
    }
    if code < 58 {
        return true;
    }
    if code < 65 {
        return false;
    }
    if code < 91 {
        return true;
    }
    if code < 97 {
        return code == 95;
    }
    if code < 123 {
        return true;
    }
    if code <= 0xffff {
        return code >= 0xaa && binary_search(tables::ID_CHAR, code as u32);
    }
    if !astral {
        return false;
    }
    binary_search(tables::ID_CHAR, code as u32)
}

/// `codePointToString(code)` as UTF-16 units. A negative `code` stands for NaN (`fullCharCodeAtPos` of a high
/// surrogate that ends the input, `#` at the end): `NaN >> 10` and `NaN & 1023` are 0, so acorn gets U+10000.
pub(crate) fn code_point_units(code: i32) -> Vec<u16> {
    if code < 0 {
        return vec![0xD800, 0xDC00];
    }
    if code <= 0xffff {
        return vec![code as u16];
    }
    let c = code - 0x10000;
    vec![((c >> 10) + 0xD800) as u16, ((c & 1023) + 0xDC00) as u16]
}

pub(crate) fn code_point_string(code: i32) -> String {
    js::from_units(&code_point_units(code))
}

/// `str` of the units `[a, b)`.
pub(crate) fn units_str(units: &[u16]) -> String {
    js::from_units(units)
}

const RESERVED_3: &str = "abstract boolean byte char class double enum export extends final float goto implements import int interface long native package private protected public short static super synchronized throws transient volatile";
const RESERVED_5: &str = "class enum extends super const export import";
const RESERVED_6: &str = "enum";
const RESERVED_STRICT: &str =
    "implements interface let package private protected public static yield";
const RESERVED_STRICT_BIND: &str = "eval arguments";

impl Parser {
    fn new(options: &Options, input: Vec<u16>, program: Option<N>) -> Parser {
        let mut ev = options.ecma_version;
        if ev >= 100_000_000 {
            ev = 100_000_000;
        } else if ev >= 2015 {
            ev -= 2009;
        }
        let allow_reserved = options.allow_reserved.unwrap_or(if ev < 5 {
            AllowReserved::True
        } else {
            AllowReserved::False
        });
        let allow_hash_bang = options.allow_hash_bang.unwrap_or(ev >= 14);
        let keyword_ver = if ev >= 6 {
            6
        } else if options.module {
            2 // "5module"
        } else {
            1 // 5
        };
        let mut reserved: Vec<&'static str> = Vec::new();
        if allow_reserved != AllowReserved::True {
            let list = if ev >= 6 {
                RESERVED_6
            } else if ev == 5 {
                RESERVED_5
            } else {
                RESERVED_3
            };
            reserved.extend(list.split(' '));
            if options.module {
                reserved.push("await");
            }
        }
        let mut reserved_strict = reserved.clone();
        reserved_strict.extend(RESERVED_STRICT.split(' '));
        let mut reserved_strict_bind = reserved_strict.clone();
        reserved_strict_bind.extend(RESERVED_STRICT_BIND.split(' '));
        let mut p = Parser {
            input,
            opts: options.clone(),
            ev,
            allow_reserved,
            allow_hash_bang,
            source_file: options.source_file.as_deref().map(Rc::from),
            keyword_ver,
            reserved,
            reserved_strict,
            reserved_strict_bind,
            contains_esc: false,
            pos: 0,
            line_start: 0,
            cur_line: 1,
            ty: Tt::Eof,
            value: TokVal::None,
            start: 0,
            end: 0,
            start_loc: Pos { line: 1, column: 0 },
            end_loc: Pos { line: 1, column: 0 },
            last_tok_end_loc: Pos { line: 1, column: 0 },
            last_tok_start_loc: Pos { line: 1, column: 0 },
            last_tok_start: 0,
            last_tok_end: 0,
            context: vec![Ctx::BStat],
            expr_allowed: true,
            in_module: options.module,
            strict: false,
            potential_arrow_at: -1,
            potential_arrow_in_for_await: false,
            yield_pos: 0,
            await_pos: 0,
            await_ident_pos: 0,
            labels: Vec::new(),
            undefined_exports: Vec::new(),
            scope_stack: Vec::new(),
            regexp_state: None,
            private_name_stack: Vec::new(),
            in_template_element: false,
            program,
        };
        p.strict = p.in_module || p.strict_directive(p.pos);
        if p.pos == 0
            && p.allow_hash_bang
            && p.input.len() >= 2
            && p.input[0] == 35
            && p.input[1] == 33
        {
            p.skip_line_comment(2);
        }
        p.enter_scope(SCOPE_TOP);
        p
    }

    fn parse(&mut self) -> R<N> {
        let node = match self.program.take() {
            Some(n) => n,
            None => self.start_node(),
        };
        self.next_token()?;
        self.parse_top_level(node)
    }

    /// `this.input.charCodeAt(i)`, `-1` for NaN.
    #[inline]
    pub fn ch(&self, i: usize) -> i32 {
        match self.input.get(i) {
            Some(&c) => c as i32,
            None => -1,
        }
    }

    pub fn slice(&self, a: usize, b: usize) -> &[u16] {
        let len = self.input.len();
        &self.input[a.min(len)..b.min(len).max(a.min(len))]
    }

    // ---- accessors (prototypeAccessors) ----

    pub fn current_var_scope_flags(&self) -> u32 {
        let mut i = self.scope_stack.len();
        while i > 0 {
            i -= 1;
            let f = self.scope_stack[i].flags;
            if f & (SCOPE_VAR | SCOPE_CLASS_FIELD_INIT | SCOPE_CLASS_STATIC_BLOCK) != 0 {
                return f;
            }
        }
        0
    }

    pub fn in_function(&self) -> bool {
        self.current_var_scope_flags() & SCOPE_FUNCTION != 0
    }

    pub fn in_generator(&self) -> bool {
        self.current_var_scope_flags() & SCOPE_GENERATOR != 0
    }

    pub fn in_async(&self) -> bool {
        self.current_var_scope_flags() & SCOPE_ASYNC != 0
    }

    pub fn can_await(&self) -> bool {
        for s in self.scope_stack.iter().rev() {
            let flags = s.flags;
            if flags & (SCOPE_CLASS_STATIC_BLOCK | SCOPE_CLASS_FIELD_INIT) != 0 {
                return false;
            }
            if flags & SCOPE_FUNCTION != 0 {
                return flags & SCOPE_ASYNC != 0;
            }
        }
        (self.in_module && self.ev >= 13) || self.opts.allow_await_outside_function
    }

    pub fn current_this_scope_flags(&self) -> u32 {
        let mut i = self.scope_stack.len();
        while i > 0 {
            i -= 1;
            let f = self.scope_stack[i].flags;
            if f & (SCOPE_VAR | SCOPE_CLASS_FIELD_INIT | SCOPE_CLASS_STATIC_BLOCK) != 0
                && f & SCOPE_ARROW == 0
            {
                return f;
            }
        }
        0
    }

    pub fn allow_super(&self) -> bool {
        self.current_this_scope_flags() & SCOPE_SUPER != 0 || self.opts.allow_super_outside_method
    }

    pub fn allow_direct_super(&self) -> bool {
        self.current_this_scope_flags() & SCOPE_DIRECT_SUPER != 0
    }

    pub fn treat_functions_as_var(&self) -> bool {
        let flags = self.scope_stack.last().map_or(0, |s| s.flags);
        self.treat_functions_as_var_in_scope(flags)
    }

    pub fn allow_new_dot_target(&self) -> bool {
        for s in self.scope_stack.iter().rev() {
            let flags = s.flags;
            if flags & (SCOPE_CLASS_STATIC_BLOCK | SCOPE_CLASS_FIELD_INIT) != 0
                || (flags & SCOPE_FUNCTION != 0 && flags & SCOPE_ARROW == 0)
            {
                return true;
            }
        }
        false
    }

    pub fn in_class_static_block(&self) -> bool {
        self.current_var_scope_flags() & SCOPE_CLASS_STATIC_BLOCK != 0
    }

    // ---- parser utilities ----

    pub fn eat(&mut self, ty: Tt) -> R<bool> {
        if self.ty == ty {
            self.next(false)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn value_is(&self, s: &str) -> bool {
        matches!(&self.value, TokVal::Str(v) if &**v == s)
    }

    pub fn is_contextual(&self, name: &str) -> bool {
        self.ty == Tt::Name && self.value_is(name) && !self.contains_esc
    }

    pub fn eat_contextual(&mut self, name: &str) -> R<bool> {
        if !self.is_contextual(name) {
            return Ok(false);
        }
        self.next(false)?;
        Ok(true)
    }

    pub fn expect_contextual(&mut self, name: &str) -> R<()> {
        if !self.eat_contextual(name)? {
            return self.unexpected(None);
        }
        Ok(())
    }

    pub fn can_insert_semicolon(&self) -> bool {
        self.ty == Tt::Eof
            || self.ty == Tt::BraceR
            || has_line_break(self.slice(self.last_tok_end, self.start))
    }

    pub fn insert_semicolon(&self) -> bool {
        self.can_insert_semicolon()
    }

    pub fn semicolon(&mut self) -> R<()> {
        if !self.eat(Tt::Semi)? && !self.insert_semicolon() {
            return self.unexpected(None);
        }
        Ok(())
    }

    pub fn after_trailing_comma(&mut self, tok_type: Tt, not_next: bool) -> R<bool> {
        if self.ty == tok_type {
            if !not_next {
                self.next(false)?;
            }
            return Ok(true);
        }
        Ok(false)
    }

    pub fn expect(&mut self, ty: Tt) -> R<()> {
        if !self.eat(ty)? {
            return self.unexpected(None);
        }
        Ok(())
    }

    pub fn unexpected<T>(&self, pos: Option<usize>) -> R<T> {
        self.raise(pos.unwrap_or(self.start), "Unexpected token")
    }

    pub fn check_pattern_errors(&self, re: Option<&DestructuringErrors>, is_assign: bool) -> R<()> {
        let Some(re) = re else { return Ok(()) };
        if re.trailing_comma > -1 {
            self.raise_recoverable(
                re.trailing_comma as usize,
                "Comma is not permitted after the rest element",
            )?;
        }
        let parens = if is_assign {
            re.parenthesized_assign
        } else {
            re.parenthesized_bind
        };
        if parens > -1 {
            self.raise_recoverable(
                parens as usize,
                if is_assign {
                    "Assigning to rvalue"
                } else {
                    "Parenthesized pattern"
                },
            )?;
        }
        Ok(())
    }

    pub fn check_expression_errors(
        &self,
        re: Option<&DestructuringErrors>,
        and_throw: bool,
    ) -> R<bool> {
        let Some(re) = re else { return Ok(false) };
        let shorthand_assign = re.shorthand_assign;
        let double_proto = re.double_proto;
        if !and_throw {
            return Ok(shorthand_assign >= 0 || double_proto >= 0);
        }
        if shorthand_assign >= 0 {
            self.raise(
                shorthand_assign as usize,
                "Shorthand property assignments are valid only in destructuring patterns",
            )?;
        }
        if double_proto >= 0 {
            self.raise_recoverable(double_proto as usize, "Redefinition of __proto__ property")?;
        }
        Ok(false)
    }

    pub fn check_yield_await_in_default_params(&self) -> R<()> {
        if self.yield_pos != 0 && (self.await_pos == 0 || self.yield_pos < self.await_pos) {
            self.raise(self.yield_pos, "Yield expression cannot be a default value")?;
        }
        if self.await_pos != 0 {
            self.raise(self.await_pos, "Await expression cannot be a default value")?;
        }
        Ok(())
    }

    pub fn is_simple_assign_target(&self, expr: &N) -> bool {
        if expr.is("ParenthesizedExpression") {
            return match expr.node("expression") {
                Some(e) => self.is_simple_assign_target(&e),
                None => false,
            };
        }
        expr.is("Identifier") || expr.is("MemberExpression")
    }

    /// `this.raise(pos, message)`.
    pub fn raise<T>(&self, pos: usize, message: &str) -> R<T> {
        let loc = get_line_info(&self.input, pos);
        let mut msg = format!("{message} ({}:{})", loc.line, loc.column);
        if let Some(f) = &self.source_file
            && !f.is_empty()
        {
            msg.push_str(" in ");
            msg.push_str(f);
        }
        Err(Fail::Syntax(Box::new(AcornError {
            message: msg,
            pos,
            line: loc.line,
            column: loc.column,
            raised_at: self.pos,
        })))
    }

    pub fn raise_recoverable<T>(&self, pos: usize, message: &str) -> R<T> {
        self.raise(pos, message)
    }

    pub fn cur_position(&self) -> Pos {
        Pos {
            line: self.cur_line,
            column: self.pos - self.line_start,
        }
    }

    // ---- nodes ----

    pub fn start_node(&self) -> N {
        self.start_node_at(self.start, self.start_loc)
    }

    pub fn start_node_at(&self, pos: usize, loc: Pos) -> N {
        N::new(
            pos,
            if self.opts.locations {
                Some(Loc {
                    start: loc,
                    end: loc,
                    source: self.source_file.clone(),
                })
            } else {
                None
            },
        )
    }

    pub fn finish_node(&self, node: &N, ty: &'static str) -> N {
        self.finish_node_at(node, ty, self.last_tok_end, self.last_tok_end_loc)
    }

    pub fn finish_node_at(&self, node: &N, ty: &'static str, pos: usize, loc: Pos) -> N {
        let mut n = node.0.borrow_mut();
        n.ty = ty;
        n.end = pos;
        if self.opts.locations
            && let Some(l) = n.loc.as_mut()
        {
            l.end = loc;
        }
        drop(n);
        node.clone()
    }

    pub fn copy_node(&self, node: &N) -> N {
        node.copy()
    }

    // ---- scopes ----

    pub fn enter_scope(&mut self, flags: u32) {
        self.scope_stack.push(Scope {
            flags,
            var: Vec::new(),
            lexical: Vec::new(),
            functions: Vec::new(),
        });
    }

    pub fn exit_scope(&mut self) {
        self.scope_stack.pop();
    }

    pub fn treat_functions_as_var_in_scope(&self, flags: u32) -> bool {
        flags & SCOPE_FUNCTION != 0 || (!self.in_module && flags & SCOPE_TOP != 0)
    }

    pub fn declare_name(&mut self, name: &Rc<str>, binding_type: Bind, pos: usize) -> R<()> {
        let mut redeclared = false;
        match binding_type {
            Bind::Lexical => {
                let in_module = self.in_module;
                let Some(scope) = self.scope_stack.last_mut() else {
                    return Ok(());
                };
                redeclared = scope.lexical.contains(name)
                    || scope.functions.contains(name)
                    || scope.var.contains(name);
                scope.lexical.push(name.clone());
                if in_module && scope.flags & SCOPE_TOP != 0 {
                    self.undefined_exports.retain(|(n, _)| n != name);
                }
            }
            Bind::SimpleCatch => {
                if let Some(scope) = self.scope_stack.last_mut() {
                    scope.lexical.push(name.clone());
                }
            }
            Bind::Function => {
                let treat = self.treat_functions_as_var();
                if let Some(scope) = self.scope_stack.last_mut() {
                    if treat {
                        redeclared = scope.lexical.contains(name);
                    } else {
                        redeclared = scope.lexical.contains(name) || scope.var.contains(name);
                    }
                    scope.functions.push(name.clone());
                }
            }
            _ => {
                let mut i = self.scope_stack.len();
                while i > 0 {
                    i -= 1;
                    let flags = self.scope_stack[i].flags;
                    let treat = self.treat_functions_as_var_in_scope(flags);
                    let scope = &self.scope_stack[i];
                    if (scope.lexical.contains(name)
                        && !(flags & SCOPE_SIMPLE_CATCH != 0
                            && scope.lexical.first().is_some_and(|f| f == name)))
                        || (!treat && scope.functions.contains(name))
                    {
                        redeclared = true;
                        break;
                    }
                    self.scope_stack[i].var.push(name.clone());
                    if self.in_module && flags & SCOPE_TOP != 0 {
                        self.undefined_exports.retain(|(n, _)| n != name);
                    }
                    if flags & SCOPE_VAR != 0 {
                        break;
                    }
                }
            }
        }
        if redeclared {
            self.raise_recoverable(
                pos,
                &format!("Identifier '{name}' has already been declared"),
            )?;
        }
        Ok(())
    }

    pub fn check_local_export(&mut self, id: &N) {
        let name: Rc<str> = id.name().unwrap_or_else(|| Rc::from("undefined"));
        let scope0 = &self.scope_stack[0];
        if !scope0.lexical.contains(&name) && !scope0.var.contains(&name) {
            if let Some(slot) = self.undefined_exports.iter_mut().find(|(n, _)| *n == name) {
                slot.1 = id.clone();
            } else {
                self.undefined_exports.push((name, id.clone()));
            }
        }
    }

    // ---- strict directive ----

    /// `strictDirective(start)`: whether a "use strict" directive prologue starts at `start`.
    pub fn strict_directive(&self, mut start: usize) -> bool {
        if self.ev < 5 {
            return false;
        }
        loop {
            // find a string literal
            start = self.skip_white_space(start);
            let Some((content_a, content_b, after)) = self.match_string_literal(start) else {
                return false;
            };
            if content_b > content_a && self.units_eq(content_a, content_b, "use strict") {
                let end = self.skip_white_space(after);
                let spaced = &self.input[after..end];
                let next = self.ch(end);
                let next_c = if next < 0 { None } else { Some(next as u32) };
                return next == b';' as i32
                    || next == b'}' as i32
                    || (has_line_break(spaced)
                        && !(matches!(next_c, Some(c) if is_continuation_char(c))
                            || (next == b'!' as i32 && self.ch(end + 1) == b'=' as i32)));
            }
            start = after;
            // skip a semicolon, if any
            start = self.skip_white_space(start);
            if self.ch(start) == b';' as i32 {
                start += 1;
            }
        }
    }

    fn units_eq(&self, a: usize, b: usize, s: &str) -> bool {
        let units = &self.input[a..b];
        units.len() == s.len() && units.iter().zip(s.bytes()).all(|(&u, c)| u == c as u16)
    }

    /// The `literal` regexp `^(?:'((?:\\[^]|[^'\\])*?)'|"((?:\\[^]|[^"\\])*?)")` at `start`: the
    /// content's range and the offset after the closing quote.
    fn match_string_literal(&self, start: usize) -> Option<(usize, usize, usize)> {
        let quote = self.ch(start);
        if quote != b'\'' as i32 && quote != b'"' as i32 {
            return None;
        }
        let mut i = start + 1;
        loop {
            let c = self.ch(i);
            if c < 0 {
                return None;
            }
            if c == quote {
                return Some((start + 1, i, i + 1));
            }
            if c == b'\\' as i32 {
                if self.ch(i + 1) < 0 {
                    return None;
                }
                i += 2;
            } else {
                i += 1;
            }
        }
    }

    /// `skipWhiteSpace.lastIndex = from; skipWhiteSpace.exec(input)`: the offset after the white
    /// space and comments at `from`.
    pub fn skip_white_space(&self, from: usize) -> usize {
        let mut i = from;
        let len = self.input.len();
        while i < len {
            let c = self.input[i];
            if is_js_space(c) {
                i += 1;
            } else if c == 47 && self.ch(i + 1) == 47 {
                i += 2;
                while i < len && !is_new_line(self.input[i] as i32) {
                    i += 1;
                }
            } else if c == 47 && self.ch(i + 1) == 42 {
                let mut j = i + 2;
                let mut found = None;
                while j + 1 < len {
                    if self.input[j] == 42 && self.input[j + 1] == 47 {
                        found = Some(j + 2);
                        break;
                    }
                    j += 1;
                }
                match found {
                    Some(e) => i = e,
                    None => break,
                }
            } else {
                break;
            }
        }
        i
    }
}

/// `/[(`.[+\-/*%<>=,?^&]/`: characters after a "use strict" string that continue the expression.
fn is_continuation_char(c: u32) -> bool {
    matches!(
        char::from_u32(c),
        Some(
            '(' | '`'
                | '.'
                | '['
                | '+'
                | '-'
                | '/'
                | '*'
                | '%'
                | '<'
                | '>'
                | '='
                | ','
                | '?'
                | '^'
                | '&'
        )
    )
}

/// A character `\s` matches in a JavaScript regular expression.
pub(crate) fn is_js_space(c: u16) -> bool {
    matches!(
        c,
        9 | 10 | 11 | 12 | 13 | 32 | 0xa0 | 0x1680 | 0x2000
            ..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff
    )
}
