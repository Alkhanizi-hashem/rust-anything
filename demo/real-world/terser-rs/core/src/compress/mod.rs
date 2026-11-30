//! `lib/compress/index.js`, the `Compressor` class and the module layout of the compressor.
//!
//! # Layout
//!
//! One module per JS file (`compress/<file>.rs`, `-` becomes `_`): `common`, `drop_side_effect_free`,
//! `drop_unused`, `evaluate`, `global_defs`, `inference`, `inline`, `reduce_vars`, `tighten_body`;
//! `index.js` is in two halves, [`index_a`] (up to `AST_Unary.lift_sequences`, line 2099) and
//! `index_b` (from `def_optimize(AST_UnaryPostfix ...)`, line 2101, to the end). `utils` is what the
//! compressor calls in the parser, printer and mangler (`parse`, `print_to_string`,
//! `compute_char_frequency`). `compressor_flags`, `equivalent_to` and `native_objects` are the
//! crate-level modules, re-exported here under the names the JavaScript's `import`s give them.
//!
//! One name, one place: a helper exists in exactly one module (`common::make_void_0`,
//! `common::size`, `common::equivalent_to`, `common::make_sequence(orig, Vec<Node>) -> Node`,
//! `inference::negate(node, compressor, Option<bool>)`, `drop_side_effect_free(node, compressor,
//! bool)`); the printer, parser, scope and `utils.rs` functions are called, never copied.
//!
//! # Options
//!
//! `new Compressor(options, ...)` takes a JS object; here it is an [`Options`] (`OMap<Val>`: ordered,
//! like an object). Values are [`Val`]s: a JS array is `Val::List`, a RegExp is `Val::Regex`, a JS
//! object (`global_defs`) is a [`JsObject`] inside `Val::Any` (see [`obj_val`] / [`val_obj`]), and the
//! two functions an option can be (`pure_funcs`, `top_retain`) are [`PureFuncsFn`] / [`TopRetainFn`]
//! inside `Val::Any`. After construction `compressor.options` holds exactly what the JS
//! `this.options` holds (same keys, same order, defaults filled in).
//!
//! # Dispatch of `optimize`
//!
//! `node.optimize(compressor)` is [`optimize`]: the `def_optimize` wrapper (OPTIMIZED flag, `use asm`)
//! then the optimizer of the nearest class with one. The optimizers of the first half are in
//! [`index_a`] (`index_a::OPTIMIZE_KINDS`, `index_a::optimize_class`), those of the second half in
//! `index_b` (`index_b::OPTIMIZE_KINDS`, `index_b::optimize_class(kind, node, compressor) -> Node`:
//! the body of `def_optimize(AST_<kind>, fn)` without the wrapper). [`optimize_owner`] walks the
//! class chain and picks the first class listed in either.
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::scope::{Def, DefOps, JsError, OMap, ScopeOptions};
use crate::transform::{Out, Transformer, descend};
use crate::val::Val;
use crate::walk::{Ret, Visitor, WalkState, walk};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

pub use crate::compressor_flags;
pub use crate::equivalent_to;
pub use crate::native_objects;
pub mod drop_side_effect_free;
pub mod drop_unused;
pub mod index_a;
pub mod index_b;
pub mod reduce_vars;

pub use index_a::optimize;
pub mod common;
pub mod evaluate;
pub mod global_defs;
pub mod inference;
pub mod inline;
pub mod tighten_body;
pub mod utils;

use compressor_flags::{SQUEEZED, has_flag, set_flag};

/// The options object: `new Compressor(options)` / `compressor.options`.
pub type Options = OMap<Val>;
/// A plain JS object stored as a value (`global_defs`).
pub type JsObject = Rc<RefCell<OMap<Val>>>;

/// A [`JsObject`] as a `Val`.
pub fn obj_val(o: &JsObject) -> Val {
    Val::Any(o.clone())
}

/// The [`JsObject`] a `Val` holds.
pub fn val_obj(v: &Val) -> Option<JsObject> {
    match v {
        Val::Any(a) => a.clone().downcast::<RefCell<OMap<Val>>>().ok(),
        _ => None,
    }
}

/// `pure_funcs` given as a JS function `(node) => boolean`; store it in `Val::Any`.
pub struct PureFuncsFn(pub Rc<dyn Fn(&Node) -> bool>);
/// `top_retain` given as a JS function `(def) => boolean`; store it in `Val::Any`.
pub struct TopRetainFn(pub Rc<dyn Fn(&Def) -> bool>);

fn val_any<T: Any>(v: &Val) -> Option<Rc<T>> {
    match v {
        Val::Any(a) => a.clone().downcast::<T>().ok(),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// JS conversions the option table needs

/// `+value` (ToNumber) for the values an option can hold.
pub fn to_number(v: &Val) -> f64 {
    match v {
        Val::Undef => f64::NAN,
        Val::Null => 0.0,
        Val::Bool(b) => f64::from(u8::from(*b)),
        Val::Num(n) => *n,
        Val::Str(s) => string_to_number(s),
        // ToPrimitive of an array is its `join(",")`: `[true]` is "true", which is NaN
        Val::List(_) => string_to_number(&to_js_string(v)),
        _ => f64::NAN,
    }
}

pub(crate) fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}' | '\u{a}' | '\u{b}' | '\u{c}' | '\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// `Number(string)`.
pub fn string_to_number(s: &str) -> f64 {
    let t = s.trim_matches(is_js_space);
    if t.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0b", 2),
        ("0B", 2),
        ("0o", 8),
        ("0O", 8),
    ] {
        if let Some(rest) = t.strip_prefix(prefix) {
            if rest.is_empty() || !rest.chars().all(|c| c.is_digit(radix)) {
                return f64::NAN;
            }
            let mut n = 0f64;
            for c in rest.chars() {
                n = n * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0));
            }
            return n;
        }
    }
    let (sign, body) = match t.as_bytes().first() {
        Some(b'-') => (-1.0, &t[1..]),
        Some(b'+') => (1.0, &t[1..]),
        _ => (1.0, t),
    };
    if body == "Infinity" {
        return sign * f64::INFINITY;
    }
    // StrDecimalLiteral: digits [. digits] [e[+-]digits] | . digits [e..]
    let b = body.as_bytes();
    let mut i = 0;
    let mut int_digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        int_digits += 1;
    }
    let mut frac_digits = 0;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            frac_digits += 1;
        }
    }
    if int_digits + frac_digits == 0 {
        return f64::NAN;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return f64::NAN;
        }
    }
    if i != b.len() {
        return f64::NAN;
    }
    body.parse::<f64>().map_or(f64::NAN, |n| sign * n)
}

/// `value | 0` (ToInt32).
pub fn to_int32(v: &Val) -> i32 {
    let n = to_number(v);
    if !n.is_finite() {
        return 0;
    }
    let t = n.trunc();
    let m = t.rem_euclid(4_294_967_296.0);
    (m as u32) as i32
}

/// `value == 1` (loose equality with the number 1) for the values an option can hold.
pub(crate) fn loose_eq_one(v: &Val) -> bool {
    match v {
        Val::Bool(b) => *b,
        Val::Num(n) => *n == 1.0,
        Val::Str(_) | Val::List(_) => to_number(v) == 1.0,
        _ => false,
    }
}

/// `Number.prototype.toString()` of a finite or infinite number. The digits are `jsnum`'s, which
/// break ties as V8 does (`{:e}` rounds `987515062553582.25` up to `...582.3`, V8 gives `...582.2`).
pub fn number_to_string(x: f64) -> String {
    crate::jsnum::number_to_string(x)
}

/// `String(value)` for the values a `Val` can hold.
pub fn to_js_string(v: &Val) -> String {
    match v {
        Val::Undef => "undefined".to_string(),
        Val::Null => "null".to_string(),
        Val::Bool(b) => b.to_string(),
        Val::Num(n) => number_to_string(*n),
        Val::Str(s) => s.to_string(),
        Val::List(l) => l
            .borrow()
            .iter()
            .map(|x| {
                if x.is_nullish() {
                    String::new()
                } else {
                    to_js_string(x)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Val::Regex(r) => {
            let src: &str = if r.0.is_empty() { "(?:)" } else { &r.0 };
            format!("/{}/{}", src, r.1)
        }
        other => match common::val_bigint(other) {
            Some(b) => b.to_decimal(),
            None => "[object Object]".to_string(),
        },
    }
}

/// `a === b` for the values `evaluate` can return that are not nodes (a regexp is compared by identity).
pub fn strict_eq(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Undef, Val::Undef) | (Val::Null, Val::Null) => true,
        (Val::Bool(x), Val::Bool(y)) => x == y,
        (Val::Num(x), Val::Num(y)) => x == y,
        (Val::Str(x), Val::Str(y)) => x == y,
        (Val::Regex(x), Val::Regex(y)) => Rc::ptr_eq(x, y),
        (Val::Any(_), Val::Any(_)) => matches!(
            (common::val_bigint(a), common::val_bigint(b)),
            (Some(x), Some(y)) if x.compare(&y) == std::cmp::Ordering::Equal
        ),
        _ => false,
    }
}

// ---------------------------------------------------------------------------------------------
// defaults()

/// `DefaultsError` of `lib/utils`: `name` is `"DefaultsError"`, and `defs` (the supported options) is
/// what the CLI prints after the message.
#[derive(Clone)]
pub struct DefaultsError {
    pub message: String,
    pub defs: Vec<(Rc<str>, Val)>,
}

/// What the compressor can fail with.
#[derive(Clone)]
pub enum CompressError {
    Defaults(DefaultsError),
    Js(JsError),
}

impl std::fmt::Display for CompressError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CompressError::Defaults(e) => write!(f, "{}", e.message),
            CompressError::Js(e) => write!(f, "{e}"),
        }
    }
}

/// `unwrap()` in the unit tests needs it.
impl std::fmt::Debug for CompressError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CompressError({self})")
    }
}

impl From<JsError> for CompressError {
    fn from(e: JsError) -> CompressError {
        CompressError::Js(e)
    }
}

impl From<DefaultsError> for CompressError {
    fn from(e: DefaultsError) -> CompressError {
        CompressError::Defaults(e)
    }
}

/// `defaults(args, defs, croak)` of `lib/utils/index.js`. `args` is `None` for `undefined`/`null`
/// and for `true` (all give `{}`); the result lists the caller's keys first (in their order), then
/// the defaults that were missing, as the JS object does.
pub fn defaults(
    args: Option<&Options>,
    defs: &[(&str, Val)],
    croak: bool,
) -> Result<Options, DefaultsError> {
    let mut ret: Options = args.cloned().unwrap_or_default();
    if croak {
        for k in ret.keys() {
            if !defs.iter().any(|(d, _)| *d == &**k) {
                return Err(DefaultsError {
                    message: format!("`{k}` is not a supported option"),
                    defs: defs
                        .iter()
                        .map(|(k, v)| (Rc::from(*k), v.clone()))
                        .collect(),
                });
            }
        }
    }
    for (i, def) in defs {
        match args.and_then(|a| a.get(i)) {
            None => ret.set(*i, def.clone()),
            Some(v) if *i == "ecma" || *i == "builtins_ecma" => {
                let mut ecma = to_int32(v);
                if ecma > 5 && ecma < 2015 {
                    ecma += 2009;
                }
                ret.set(*i, Val::Num(f64::from(ecma)));
            }
            Some(v) => ret.set(*i, v.clone()),
        }
    }
    Ok(ret)
}

// ---------------------------------------------------------------------------------------------
// The Compressor

/// `{ false_by_default, mangle_options }`, the second argument of `new Compressor`.
#[derive(Clone, Default)]
pub struct CompressorInit {
    pub false_by_default: bool,
    /// `mangle_options` (`false` is `None`): the mangler's options as `minify` passes them.
    pub mangle_options: Option<Options>,
}

/// `compressor.toplevel`: `{ funcs, vars }`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToplevelOpts {
    pub funcs: bool,
    pub vars: bool,
}

/// `this.pure_funcs`: the callback of the `pure_funcs` option.
#[derive(Clone)]
pub enum PureFuncs {
    /// No `pure_funcs` (`return_true`).
    All,
    /// An array of names: `!pure_funcs.includes(node.expression.print_to_string())`.
    List(Vec<Val>),
    /// A string (`String.prototype.includes`, a substring test).
    Str(Rc<str>),
    /// A JS function.
    Func(Rc<dyn Fn(&Node) -> bool>),
    /// Any other truthy value (`true`, a number, a plain object): the JS call throws a
    /// `TypeError`; here it is left in the compressor's `deferred_error` and the call answers `true`.
    Invalid(Rc<RefCell<Option<JsError>>>),
}

/// `this.top_retain`: `(def) => boolean`.
pub type TopRetain = Rc<dyn Fn(&Def) -> bool>;

/// `top_retain` given as names (a list, or a string split at commas): `names.includes(def.name)`.
fn names_top_retain(names: Vec<Val>) -> TopRetain {
    Rc::new(move |def: &Def| {
        let name = def.borrow().name.clone();
        names.iter().any(|n| n.as_str() == Some(&*name))
    })
}

/// `compressor.mangle_options()`.
#[derive(Clone)]
pub struct MangleOptions {
    pub ie8: bool,
    /// `nth_identifier`; `Val::Undef` stands for the default `base54`.
    pub nth_identifier: Val,
    pub module: bool,
}

/// The five lookups the constructor builds from `unsafe` and `builtins_ecma`
/// (`this.pure_access_globals = pure_access_globals(this)` ...).
pub struct NativeLookups {
    pure_access_globals: native_objects::Lookup,
    is_pure_native_fn: native_objects::Lookup,
    is_pure_native_method: native_objects::NestedLookup,
    is_pure_native_static_fn: native_objects::NestedLookup,
    is_pure_native_static_property: native_objects::NestedLookup,
}

struct NativeOpts {
    sloppy: bool,
    es: f64,
}

impl native_objects::NativeOptions for NativeOpts {
    fn option_unsafe(&self) -> bool {
        self.sloppy
    }
    fn option_builtins_ecma(&self) -> f64 {
        self.es
    }
}

impl NativeLookups {
    /// `sloppy` is `option("unsafe")`, `es` is `option("builtins_ecma")`.
    pub fn new(sloppy: bool, es: f64) -> NativeLookups {
        let o = NativeOpts { sloppy, es };
        NativeLookups {
            pure_access_globals: native_objects::pure_access_globals(&o),
            is_pure_native_fn: native_objects::is_pure_native_fn(&o),
            is_pure_native_method: native_objects::is_pure_native_method(&o),
            is_pure_native_static_fn: native_objects::is_pure_native_static_fn(&o),
            is_pure_native_static_property: native_objects::is_pure_native_static_property(&o),
        }
    }
}

/// `class Compressor extends TreeWalker`.
///
/// The `TreeWalker` part (`stack`, `parent(n)`, `self_node()`, `find_parent(kind)`, `find_scope()`,
/// `has_directive(..)`, `loopcontrol_target(..)`, `is_within_loop()`, `push`/`pop`) comes from the
/// [`Visitor`] impl.
pub struct Compressor {
    ws: WalkState,
    /// `this.options`.
    pub options: Options,
    pure_funcs: PureFuncs,
    /// `this.top_retain`: `None` when the option is not set.
    pub top_retain: Option<TopRetain>,
    /// `this.toplevel`.
    pub toplevel: ToplevelOpts,
    /// `this.sequences_limit`.
    pub sequences_limit: i64,
    /// `this._toplevel`.
    toplevel_node: Option<Node>,
    /// `this._mangle_options` (already through `format_mangler_options`; `None` is `false`).
    pub mangle_options_raw: Option<Options>,
    /// `mangle_options_raw` as the scope module reads it (for `def.unmangleable(options)`).
    mangle_typed: Option<crate::scope::MangleOptions>,
    natives: NativeLookups,
    /// The `TypeError` a JS call of `pure_funcs` / `top_retain` would throw (`true.includes is not
    /// a function`): their callbacks answer `bool`, so the error waits here until `compress`
    /// returns it after the pass that hit it.
    deferred_error: Rc<RefCell<Option<JsError>>>,
}

impl Visitor for Compressor {
    fn ws(&self) -> &WalkState {
        &self.ws
    }
    fn ws_mut(&mut self) -> &mut WalkState {
        &mut self.ws
    }
}

impl Transformer for Compressor {
    /// `Compressor.before(node, descend)`; never `undefined`.
    fn before(&mut self, node: &Node, _in_list: bool) -> Option<Out> {
        Some(Out::Node(before(self, node)))
    }
}

fn b(v: bool) -> Val {
    Val::Bool(v)
}

/// The option table of the constructor, in the order of the JS object literal.
fn option_table(false_by_default: bool, toplevel_default: bool) -> Vec<(&'static str, Val)> {
    let t = !false_by_default;
    vec![
        ("arguments", b(false)),
        ("arrows", b(t)),
        ("booleans", b(t)),
        ("booleans_as_integers", b(false)),
        ("collapse_vars", b(t)),
        ("comparisons", b(t)),
        ("computed_props", b(t)),
        ("conditionals", b(t)),
        ("dead_code", b(t)),
        ("defaults", b(true)),
        ("directives", b(t)),
        ("drop_console", b(false)),
        ("drop_debugger", b(t)),
        ("ecma", Val::Num(5.0)),
        ("builtins_ecma", Val::Num(5.0)),
        ("builtins_pure", b(false)),
        ("evaluate", b(t)),
        ("expression", b(false)),
        ("global_defs", b(false)),
        ("hoist_funs", b(false)),
        ("hoist_props", b(t)),
        ("hoist_vars", b(false)),
        ("ie8", b(false)),
        ("if_return", b(t)),
        ("inline", b(t)),
        ("join_vars", b(t)),
        ("keep_classnames", b(false)),
        ("keep_fargs", b(true)),
        ("keep_fnames", b(false)),
        ("keep_infinity", b(false)),
        ("lhs_constants", b(t)),
        ("loops", b(t)),
        ("module", b(false)),
        ("negate_iife", b(t)),
        ("passes", Val::Num(1.0)),
        ("properties", b(t)),
        // `!false_by_default && "strict"`
        (
            "pure_getters",
            if t { Val::str("strict") } else { b(false) },
        ),
        ("pure_funcs", Val::Null),
        ("pure_new", b(false)),
        ("reduce_funcs", b(t)),
        ("reduce_vars", b(t)),
        ("sequences", b(t)),
        ("side_effects", b(t)),
        ("switches", b(t)),
        ("top_retain", Val::Null),
        ("toplevel", b(toplevel_default)),
        ("typeofs", b(t)),
        ("unsafe", b(false)),
        ("unsafe_arrows", b(false)),
        ("unsafe_comps", b(false)),
        ("unsafe_Function", b(false)),
        ("unsafe_math", b(false)),
        ("unsafe_symbols", b(false)),
        ("unsafe_methods", b(false)),
        ("unsafe_proto", b(false)),
        ("unsafe_regexp", b(false)),
        ("unsafe_undefined", b(false)),
        ("unused", b(t)),
        ("warnings", b(false)), // legacy
    ]
}

impl Compressor {
    /// `new Compressor(options, { false_by_default, mangle_options })`.
    ///
    /// `options` is the JS object (`true` is an empty [`Options`]). Fails with a `DefaultsError` for
    /// an option the table does not have, or with the parse error of a `global_defs` `"@key"` value.
    pub fn new(options: &Options, init: CompressorInit) -> Result<Compressor, CompressError> {
        REGEX_OBJECTS.with(|m| m.borrow_mut().clear());
        let mut false_by_default = init.false_by_default;
        if let Some(d) = options.get("defaults")
            && !d.is_undef()
            && !d.truthy()
        {
            false_by_default = true;
        }
        let toplevel_default = options.get("top_retain").is_some_and(Val::truthy);
        let table = option_table(false_by_default, toplevel_default);
        let mut opts = defaults(Some(options), &table, true)?;

        // global_defs: `"@key": "code"` also defines `key` as the parsed expression.
        if let Some(gd) = opts.get("global_defs").and_then(val_obj) {
            let keys: Vec<Rc<str>> = gd.borrow().keys().cloned().collect();
            for key in keys {
                if let Some(rest) = key.strip_prefix('@') {
                    let code = gd.borrow().get(&key).cloned().unwrap_or_default();
                    let Val::Str(code) = code else {
                        // `parse(value)` of a value that is not a string calls it as the input
                        return Err(CompressError::Js(JsError::TypeError(
                            "S.input is not a function".to_string(),
                        )));
                    };
                    let parsed = utils::parse_expression(&code)?;
                    gd.borrow_mut().set(rest, Val::Node(parsed));
                }
            }
        }
        if matches!(opts.get("inline"), Some(Val::Bool(true))) {
            opts.set("inline", Val::Num(3.0));
        }

        let deferred_error: Rc<RefCell<Option<JsError>>> = Rc::default();
        let pure_funcs_val = opts.get("pure_funcs").cloned().unwrap_or_default();
        let pure_funcs = if let Some(f) = val_any::<PureFuncsFn>(&pure_funcs_val) {
            PureFuncs::Func(f.0.clone())
        } else {
            match pure_funcs_val {
                v if !v.truthy() => PureFuncs::All,
                Val::List(l) => PureFuncs::List(l.borrow().clone()),
                Val::Str(s) => PureFuncs::Str(s),
                _ => PureFuncs::Invalid(deferred_error.clone()),
            }
        };

        let top_retain_val = opts.get("top_retain").cloned().unwrap_or_default();
        let top_retain: Option<TopRetain> = match &top_retain_val {
            Val::Regex(r) => {
                let (src, flags) = (r.0.clone(), r.1.clone());
                let test = keep_name_fn(&src, &flags);
                Some(Rc::new(move |def: &Def| test(&def.borrow().name)))
            }
            v if val_any::<TopRetainFn>(v).is_some() => {
                val_any::<TopRetainFn>(v).map(|f| f.0.clone())
            }
            Val::Str(s) if !s.is_empty() => {
                let names: Vec<Val> = s.split(',').map(Val::str).collect();
                Some(names_top_retain(names))
            }
            Val::List(l) => Some(names_top_retain(l.borrow().clone())),
            v if v.truthy() => {
                // `top_retain.includes` is not a function: thrown by the first call
                let error = deferred_error.clone();
                Some(Rc::new(move |_: &Def| {
                    error.borrow_mut().get_or_insert_with(|| {
                        JsError::TypeError("top_retain.includes is not a function".to_string())
                    });
                    false
                }))
            }
            _ => None,
        };

        let mut ws = WalkState::new();
        if opts.get("module").is_some_and(Val::truthy) {
            ws.set_directive("use strict", Val::Bool(true));
            opts.set("toplevel", Val::Bool(true));
        }
        let toplevel_opt = opts.get("toplevel").cloned().unwrap_or_default();
        let toplevel = match &toplevel_opt {
            Val::Str(s) => ToplevelOpts {
                funcs: s.contains("funcs"),
                vars: s.contains("vars"),
            },
            v => ToplevelOpts {
                funcs: v.truthy(),
                vars: v.truthy(),
            },
        };
        let sequences = opts.get("sequences").cloned().unwrap_or_default();
        let sequences_limit = if loose_eq_one(&sequences) {
            800
        } else {
            i64::from(to_int32(&sequences))
        };

        let mangle_options_raw = init
            .mangle_options
            .as_ref()
            .map(utils::format_mangler_options);
        let natives = NativeLookups::new(
            opts.get("unsafe").is_some_and(Val::truthy),
            to_number(&opts.get("builtins_ecma").cloned().unwrap_or_default()),
        );
        Ok(Compressor {
            ws,
            options: opts,
            pure_funcs,
            top_retain,
            toplevel,
            sequences_limit,
            toplevel_node: None,
            mangle_typed: mangle_options_raw.as_ref().map(utils::mangle_options_of),
            mangle_options_raw,
            natives,
            deferred_error,
        })
    }

    /// `compressor.mangle_options()`.
    pub fn mangle_options(&self) -> MangleOptions {
        let raw = self.mangle_options_raw.as_ref();
        let nth_identifier = raw
            .and_then(|o| o.get("nth_identifier"))
            .filter(|v| v.truthy())
            .cloned()
            .unwrap_or_default();
        let module = raw.and_then(|o| o.get("module")).is_some_and(Val::truthy)
            || self.option_bool("module");
        MangleOptions {
            ie8: self.option_bool("ie8"),
            nth_identifier,
            module,
        }
    }

    /// `compressor.option(key)`: `undefined` for a key the table does not have.
    pub fn option(&self, key: &str) -> Val {
        self.options.get(key).cloned().unwrap_or_default()
    }

    /// `compressor.option(key)` as a JS truthiness test.
    pub fn option_bool(&self, key: &str) -> bool {
        self.options.get(key).is_some_and(Val::truthy)
    }

    /// `compressor.option(key)` for an option that holds a number (`ecma`, `passes`, `inline`...);
    /// `NaN` when it holds anything else.
    pub fn option_num(&self, key: &str) -> f64 {
        to_number(&self.option(key))
    }

    /// `compressor.pure_funcs(node)`: `true` when the call is NOT listed as pure.
    pub fn pure_funcs(&self, node: &Node) -> bool {
        match &self.pure_funcs {
            PureFuncs::All => true,
            PureFuncs::Invalid(error) => {
                error.borrow_mut().get_or_insert_with(|| {
                    JsError::TypeError("pure_funcs.includes is not a function".to_string())
                });
                true
            }
            PureFuncs::Func(f) => f(node),
            PureFuncs::List(l) => {
                let printed = node
                    .node(Prop::expression)
                    .map(|e| utils::print_to_string(&e))
                    .unwrap_or_default();
                !l.iter().any(|v| v.as_str() == Some(printed.as_str()))
            }
            PureFuncs::Str(s) => {
                let printed = node
                    .node(Prop::expression)
                    .map(|e| utils::print_to_string(&e))
                    .unwrap_or_default();
                !s.contains(printed.as_str())
            }
        }
    }

    /// `compressor.top_retain(def)`; `false` when there is no `top_retain`.
    pub fn top_retain_def(&self, def: &Def) -> bool {
        self.top_retain.as_ref().is_some_and(|f| f(def))
    }

    /// `compressor.exposed(def)`.
    pub fn exposed(&self, def: &Def) -> bool {
        let d = def.borrow();
        if d.export != 0 {
            return true;
        }
        if d.global {
            for o in &d.orig {
                let allowed = if o.is(Kind::SymbolDefun) {
                    self.toplevel.funcs
                } else {
                    self.toplevel.vars
                };
                if !allowed {
                    return true;
                }
            }
        }
        false
    }

    /// `compressor.in_boolean_context()`.
    pub fn in_boolean_context(&self) -> bool {
        if !self.option_bool("booleans") {
            return false;
        }
        self.ws.in_boolean_context()
    }

    /// `compressor.in_32_bit_context(other_operand_must_be_number)`: true if `self()`'s result will
    /// be turned into a 32-bit integer (`~expr`, `(1, 2, expr) | 0`).
    pub fn in_32_bit_context(&mut self, other_operand_must_be_number: bool) -> bool {
        if !self.option_bool("evaluate") {
            return false;
        }
        let Some(mut this) = self.ws.self_node() else {
            return false;
        };
        let mut i = 0;
        while let Some(p) = self.ws.parent(i) {
            let op = p.str(Prop::operator);
            let op = op.as_deref().unwrap_or("");
            if p.is(Kind::Binary) && is_bitwise_binop(op) {
                if other_operand_must_be_number {
                    let left_is_this = p.node(Prop::left).is_some_and(|l| l.same(&this));
                    let other = if left_is_this {
                        p.node(Prop::right)
                    } else {
                        p.node(Prop::left)
                    };
                    return match other {
                        Some(o) => inference::is_number(&o, self),
                        None => false,
                    };
                }
                return true;
            }
            if p.is(Kind::UnaryPrefix) {
                return op == "~";
            }
            let right_is_this = p.node(Prop::right).is_some_and(|r| r.same(&this));
            let cond_is_not_this = p.node(Prop::condition).is_none_or(|c| !c.same(&this));
            if (p.is(Kind::Binary) && matches!(op, "&&" | "||" | "??") && right_is_this)
                || (p.is(Kind::Conditional) && cond_is_not_this)
                || p.tail_node().same(&this)
            {
                this = p;
            } else {
                return false;
            }
            i += 1;
        }
        false
    }

    /// `compressor.in_computed_key()`.
    pub fn in_computed_key(&self) -> bool {
        if !self.option_bool("evaluate") {
            return false;
        }
        let Some(this) = self.ws.self_node() else {
            return false;
        };
        let mut i = 0;
        while let Some(p) = self.ws.parent(i) {
            if p.is(Kind::ObjectProperty) && p.node(Prop::key).is_some_and(|k| k.same(&this)) {
                return true;
            }
            i += 1;
        }
        false
    }

    /// `compressor.get_toplevel()`: the toplevel being compressed (`undefined` outside `compress`).
    pub fn get_toplevel(&self) -> Option<Node> {
        self.toplevel_node.clone()
    }

    /// `compressor.is_lhs()`: `is_lhs(self, parent)` read off the stack; unlike a plain `is_lhs()` it
    /// works inside `.optimize()`.
    pub fn is_lhs(&self) -> Option<Node> {
        let len = self.ws.stack.len();
        let this = len.checked_sub(1).and_then(|i| self.ws.stack.get(i));
        let parent = len.checked_sub(2).and_then(|i| self.ws.stack.get(i));
        inference::is_lhs(this?, parent)
    }

    /// `compressor.pure_access_globals(name)`.
    pub fn pure_access_globals(&self, name: &str) -> bool {
        self.natives.pure_access_globals.does_have(name)
    }
    /// `compressor.is_pure_native_fn(name)`.
    pub fn is_pure_native_fn(&self, name: &str) -> bool {
        self.natives.is_pure_native_fn.does_have(name)
    }
    /// `compressor.is_pure_native_method(global, method)`.
    pub fn is_pure_native_method(&self, global: &str, method: &str) -> bool {
        self.natives.is_pure_native_method.does_have(global, method)
    }
    /// `compressor.is_pure_native_static_fn(global, method)`.
    pub fn is_pure_native_static_fn(&self, global: &str, method: &str) -> bool {
        self.natives
            .is_pure_native_static_fn
            .does_have(global, method)
    }
    /// `compressor.is_pure_native_static_property(global, property)`.
    pub fn is_pure_native_static_property(&self, global: &str, property: &str) -> bool {
        self.natives
            .is_pure_native_static_property
            .does_have(global, property)
    }

    /// The `TypeError` a `pure_funcs` / `top_retain` callback met, if any.
    /// A `TypeError` the JavaScript throws in the middle of a pass, kept for the end of it (the first one).
    pub fn defer_error(&self, e: JsError) {
        self.deferred_error.borrow_mut().get_or_insert(e);
    }

    fn take_deferred_error(&self) -> Result<(), CompressError> {
        match self.deferred_error.borrow_mut().take() {
            Some(e) => Err(CompressError::Js(e)),
            None => Ok(()),
        }
    }

    /// `compressor.compress(toplevel)`: the multi-pass driver.
    pub fn compress(&mut self, toplevel: &Node) -> Result<Node, CompressError> {
        let mut t = global_defs::resolve_defines(toplevel, self)?;
        self.toplevel_node = Some(t.clone());
        if self.option_bool("expression") {
            index_a::process_expression(&t, true, None);
        }
        let passes = {
            let n = self.option_num("passes");
            if n == 0.0 || n.is_nan() { 1.0 } else { n }
        };
        let mut min_count = f64::INFINITY;
        let mut stopping = false;
        let mangle = self.mangle_options();
        let scope_options = ScopeOptions {
            ie8: mangle.ie8,
            safari10: false,
            module: mangle.module,
        };
        let mut pass = 0.0f64;
        while pass < passes {
            t.figure_out_scope(&scope_options, None, None)?;
            if pass == 0.0 && self.option_bool("drop_console") {
                // must be run before reduce_vars and compress pass
                t = index_a::drop_console(&t, &self.option("drop_console"));
                self.toplevel_node = Some(t.clone());
            }
            if pass > 0.0 || self.option_bool("reduce_vars") {
                index_a::reset_opt_flags(&t, self);
                self.take_deferred_error()?;
            }
            let out = t.transform(self);
            self.take_deferred_error()?;
            t = out.node().unwrap_or(t);
            self.toplevel_node = Some(t.clone());
            if passes > 1.0 {
                let mut count = 0.0f64;
                walk(&t, |_, _| {
                    count += 1.0;
                    Ret::Continue
                });
                if count < min_count {
                    min_count = count;
                    stopping = false;
                } else if stopping {
                    break;
                } else {
                    stopping = true;
                }
            }
            pass += 1.0;
        }
        if self.option_bool("expression") {
            index_a::process_expression(&t, false, None);
        }
        self.toplevel_node = None;
        Ok(t)
    }
}

/// `bitwise_binop` of `inference.js` (`"<<< >> << & | ^ ~"`, the exact list, `<<<` included).
fn is_bitwise_binop(op: &str) -> bool {
    matches!(op, "<<<" | ">>" | "<<" | "&" | "|" | "^" | "~")
}

// ---------------------------------------------------------------------------------------------
// What other modules read from the compressor

/// `keep_name(keep_setting, name)`: `true`, or a RegExp that matches.
pub(crate) fn keep_name(setting: Option<&Val>, name: &str) -> bool {
    match setting {
        Some(Val::Bool(true)) => true,
        Some(Val::Regex(r)) => regex_object_test(r, name),
        _ => false,
    }
}

thread_local! {
    /// The RegExp objects of the options of this run, by address: a `g` or `y` one keeps its
    /// `lastIndex` between `test` calls, as the object does in JavaScript.
    static REGEX_OBJECTS: std::cell::RefCell<std::collections::HashMap<usize, Option<crate::jsregex::JsRegex>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// `regexp.test(s)` on the RegExp object `r` (an option value): state of `lastIndex` included.
pub(crate) fn regex_object_test(r: &Rc<(Rc<str>, Rc<str>)>, s: &str) -> bool {
    let key = Rc::as_ptr(r) as usize;
    REGEX_OBJECTS.with(|m| {
        let mut m = m.borrow_mut();
        let re = m
            .entry(key)
            .or_insert_with(|| crate::jsregex::JsRegex::new(&r.0, &r.1).ok());
        re.as_ref().is_some_and(|re| re.test(s))
    })
}

/// `new RegExp(source, flags).test(s)` (a pattern the engine rejects never matches).
pub fn regex_test(source: &str, flags: &str, s: &str) -> bool {
    crate::js_regex::Regex::new(source, flags)
        .is_ok_and(|re| re.find(&crate::js::units(s), 0).is_some())
}

/// `(name) => regexp.test(name)` on one RegExp object: a `g` or `y` regexp keeps its `lastIndex`
/// between calls (`/foo/g` tested on `foo` twice gives true, then false).
pub fn keep_name_fn(source: &str, flags: &str) -> impl Fn(&str) -> bool + use<> {
    let re = crate::jsregex::JsRegex::new(source, flags).ok();
    move |name: &str| re.as_ref().is_some_and(|re| re.test(name))
}

impl crate::size::SizeCompressor for Compressor {
    fn has_mangle_options(&self) -> bool {
        self.mangle_options_raw.is_some()
    }
    fn stack(&self) -> Vec<Node> {
        self.ws.stack.clone()
    }
    fn unmangleable(&self, thedef: &Val) -> bool {
        match (crate::scope::val_def(thedef), &self.mangle_typed) {
            (Some(def), Some(opts)) => def.unmangleable(opts),
            _ => false,
        }
    }
}

/// `Compressor.before(node, descend)`: the `before` callback of the compressor, a transformer.
pub fn before(compressor: &mut Compressor, node: &Node) -> Node {
    if has_flag(node, SQUEEZED) {
        return node.clone();
    }
    let mut node = node.clone();
    let mut was_scope = false;
    if node.is(Kind::Scope) {
        node = index_a::hoist_properties(&node, compressor);
        node = index_a::hoist_declarations(&node, compressor);
        was_scope = true;
    }
    // Before https://github.com/mishoo/UglifyJS2/pull/1602 AST_Node.optimize()
    // would call AST_Node.transform() if a different instance of AST_Node is
    // produced after def_optimize().
    // This corrupts TreeWalker.stack, which cause AST look-ups to malfunction.
    // Migrate and defer all children's AST_Node.transform() to below, which
    // will now happen after this parent AST_Node has been properly substituted
    // thus gives a consistent AST snapshot.
    descend(&node, compressor);
    // Existing code relies on how AST_Node.optimize() worked, and omitting the
    // following replacement call would result in degraded efficiency of both
    // output and performance.
    descend(&node, compressor);
    let opt = optimize(&node, compressor);
    if was_scope && opt.is(Kind::Scope) {
        drop_unused::drop_unused(&opt, compressor);
        descend(&opt, compressor);
    }
    if opt.same(&node) {
        set_flag(&opt, SQUEEZED);
    }
    opt
}

/// The class whose `def_optimize` runs for `kind`: the nearest one up the chain, from either half.
pub fn optimize_owner(kind: Kind) -> Option<Kind> {
    kind.chain()
        .find(|k| index_a::OPTIMIZE_KINDS.contains(k) || index_b::OPTIMIZE_KINDS.contains(k))
}

/// `find_variable(compressor, name)` of `index.js`.
pub fn find_variable(compressor: &Compressor, name: &str) -> Option<Def> {
    let mut scope: Option<Node> = None;
    let mut i = 0;
    while let Some(s) = compressor.parent(i) {
        i += 1;
        if s.is(Kind::Scope) {
            scope = Some(s);
            break;
        }
        if s.is(Kind::Catch)
            && let Some(arg) = s.node(Prop::argname)
        {
            scope = arg.definition().map(|d| d.borrow().scope.clone());
            break;
        }
    }
    scope?.find_variable(name)
}

#[cfg(test)]
mod tests;

impl crate::utils::ParentStack for Compressor {
    fn parent(&self, n: i32) -> Option<Node> {
        crate::utils::ParentStack::parent(&self.ws, n)
    }
}

impl crate::utils::ParentStack for WalkState {
    /// `stack.parent(n)`: `-1` is the node being visited.
    fn parent(&self, n: i32) -> Option<Node> {
        if n < 0 {
            self.self_node()
        } else {
            WalkState::parent(self, n as usize)
        }
    }
}
