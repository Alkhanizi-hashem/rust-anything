//! `lib/compress/native-objects.js`: which native functions, methods and properties the `unsafe`
//! option may assume to be pure, per `builtins_ecma` level.
//!
//! The JavaScript module exports *factories*: `make_lookup(cb)(compressor)` builds the list from the
//! compressor's `unsafe` and `builtins_ecma` options, runs it through `makePredicate` (which
//! **sorts** the words and puts them in a `Set`) and returns a `does_have` closure. Here a factory
//! is a function of `&dyn NativeOptions` returning [`Lookup`] / [`NestedLookup`], whose `does_have`
//! is the closure. The tables themselves are available in the Set's iteration order (sorted, no
//! duplicates) through [`Lookup::words`] and [`NestedLookup::entries`], which is what the tests
//! compare against the JavaScript.
//!
//! Names of the JavaScript exports are kept: `pure_access_globals`, `pure_prop_access_globals`,
//! `is_pure_native_fn`, `is_pure_native_method`, `is_pure_native_static_fn`,
//! `is_pure_native_static_property`, `is_pure_builtin_call`.
use crate::fxhash::HashMap;
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use std::sync::OnceLock;

/// What `feature_variables(compressor)` reads: `compressor.option("unsafe")` and
/// `compressor.option("builtins_ecma")` (a number; `NaN` when it is not set, so that every
/// `es >= 2015` is false as it is for `undefined`).
pub trait NativeOptions {
    fn option_unsafe(&self) -> bool;
    fn option_builtins_ecma(&self) -> f64;
}

/// What `is_pure_builtin_call` needs from the compressor and from other Terser modules.
pub trait BuiltinCompressor: NativeOptions {
    /// `compressor.is_pure_native_fn(name)`: the `does_have` of [`is_pure_native_fn`].
    fn is_pure_native_fn(&self, name: &str) -> bool;
    /// `compressor.is_pure_native_static_fn(global, name)`.
    fn is_pure_native_static_fn(&self, global: &str, name: &str) -> bool;
    /// `is_undeclared_ref(node)` from `compress/inference.js`
    /// (`node instanceof AST_SymbolRef && node.definition().undeclared`).
    fn is_undeclared_ref(&self, node: &Node) -> bool;
    /// `symbol_ref.fixed_value()` from `compress/reduce-vars.js`; `None` for anything that is not
    /// a node (`undefined`, `false`).
    fn fixed_value(&self, symbol_ref: &Node) -> Option<Node>;
}

/// `makePredicate(words)`: `new Set(words.sort())`. Iteration order is the sorted order.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Predicate {
    words: Vec<&'static str>,
}

impl Predicate {
    /// `makePredicate(remove_false(words))`; `None` stands for the `false` that `remove_false`
    /// drops (`es >= 2020 && "BigInt"` when the test fails).
    pub fn new(words: Vec<Option<&'static str>>) -> Predicate {
        let mut words: Vec<&'static str> = words.into_iter().flatten().collect();
        // Array.prototype.sort() compares UTF-16 code units; every word here is ASCII.
        words.sort_unstable();
        words.dedup();
        Predicate { words }
    }
    /// `set.has(word)`.
    pub fn has(&self, word: &str) -> bool {
        self.words.binary_search(&word).is_ok()
    }
    /// The Set in iteration order.
    pub fn words(&self) -> &[&'static str] {
        &self.words
    }
}

/// What `make_lookup(cb)(compressor)` returns: `does_have(global_name)`.
#[derive(Clone, Debug)]
pub struct Lookup {
    predicate: Predicate,
}

impl Lookup {
    pub fn does_have(&self, global_name: &str) -> bool {
        self.predicate.has(global_name)
    }
    /// The words in the Set, in iteration order.
    pub fn words(&self) -> &[&'static str] {
        self.predicate.words()
    }
}

/// What `make_nested_lookup(cb)(compressor)` returns: `does_have(global_name, fname)`.
#[derive(Clone, Debug)]
pub struct NestedLookup {
    /// The Map `out`, in insertion order.
    entries: Vec<(&'static str, Predicate)>,
    index: HashMap<&'static str, usize>,
}

impl NestedLookup {
    pub fn does_have(&self, global_name: &str, fname: &str) -> bool {
        match self.index.get(global_name) {
            Some(i) => self.entries[*i].1.has(fname),
            None => false,
        }
    }
    /// The Map in insertion order: keys whose value was `false` are not in it.
    pub fn entries(&self) -> &[(&'static str, Predicate)] {
        &self.entries
    }
}

/// The result of one entry of the object passed to `make_nested_lookup`: `false` or a list.
type Group = Option<Vec<Option<&'static str>>>;

/// `cond && [ ...words ]`.
fn group(cond: bool, words: Vec<Option<&'static str>>) -> Group {
    if cond { Some(words) } else { None }
}

/// `cond && "word"`.
fn w(cond: bool, word: &'static str) -> Option<&'static str> {
    if cond { Some(word) } else { None }
}

/// `"word"`.
fn s(word: &'static str) -> Option<&'static str> {
    Some(word)
}

/// `{ sloppy, es } = feature_variables(compressor)`.
fn feature_variables(compressor: &dyn NativeOptions) -> (bool, f64) {
    (
        compressor.option_unsafe(),
        compressor.option_builtins_ecma(),
    )
}

fn make_nested_lookup(
    feature_callback: fn(bool, f64) -> Vec<(&'static str, Group)>,
    compressor: &dyn NativeOptions,
) -> NestedLookup {
    let (sloppy, es) = feature_variables(compressor);
    let obj = feature_callback(sloppy, es);

    let mut entries: Vec<(&'static str, Predicate)> = Vec::new();
    let mut index = HashMap::default();
    for (key, value) in obj {
        if let Some(words) = value {
            index.insert(key, entries.len());
            entries.push((key, Predicate::new(words)));
        }
    }
    NestedLookup { entries, index }
}

fn make_lookup(
    feature_callback: fn(bool, f64) -> Vec<Option<&'static str>>,
    compressor: &dyn NativeOptions,
) -> Lookup {
    let (sloppy, es) = feature_variables(compressor);
    Lookup {
        predicate: Predicate::new(feature_callback(sloppy, es)),
    }
}

/// `pure_access_globals(compressor)`.
pub fn pure_access_globals(compressor: &dyn NativeOptions) -> Lookup {
    make_lookup(pure_access_globals_words, compressor)
}

fn pure_access_globals_words(_sloppy: bool, es: f64) -> Vec<Option<&'static str>> {
    vec![
        s("Array"),
        s("Boolean"),
        s("clearInterval"),
        s("clearTimeout"),
        s("console"),
        s("Date"),
        s("decodeURI"),
        s("decodeURIComponent"),
        s("encodeURI"),
        s("encodeURIComponent"),
        s("Error"),
        s("escape"),
        s("eval"),
        s("EvalError"),
        s("Function"),
        w(es >= 2020.0, "globalThis"),
        s("isFinite"),
        s("isNaN"),
        s("JSON"),
        s("Math"),
        s("Number"),
        s("parseFloat"),
        s("parseInt"),
        s("RangeError"),
        s("ReferenceError"),
        s("RegExp"),
        s("Object"),
        s("setInterval"),
        s("setTimeout"),
        s("String"),
        s("SyntaxError"),
        s("TypeError"),
        s("unescape"),
        s("URIError"),
    ]
}

/// `pure_prop_access_globals`: objects which are safe to access without throwing or causing a
/// side effect. A plain `Set`, in insertion order (it is not run through `makePredicate`).
pub const PURE_PROP_ACCESS_GLOBALS: [&str; 6] =
    ["Number", "String", "Array", "Object", "Function", "Promise"];

/// `pure_prop_access_globals.has(name)`.
pub fn pure_prop_access_globals_has(name: &str) -> bool {
    PURE_PROP_ACCESS_GLOBALS.contains(&name)
}

/// `is_pure_native_fn(compressor)`.
pub fn is_pure_native_fn(compressor: &dyn NativeOptions) -> Lookup {
    make_lookup(is_pure_native_fn_words, compressor)
}

fn is_pure_native_fn_words(sloppy: bool, es: f64) -> Vec<Option<&'static str>> {
    vec![
        w(sloppy && es >= 2021.0, "AggregateError"),
        s("Array"),
        s("ArrayBuffer"),
        w(es >= 2020.0, "BigInt"),
        w(es >= 2020.0, "BigInt64Array"),
        w(es >= 2020.0, "BigUint64Array"),
        s("Boolean"),
        s("Date"),
        w(sloppy, "decodeURI"),
        w(sloppy, "decodeURIComponent"),
        w(sloppy, "encodeURI"),
        w(sloppy, "encodeURIComponent"),
        s("Error"),
        s("escape"),
        s("EvalError"),
        w(es >= 2021.0, "FinalizationRegistry"),
        w(es >= 2026.0, "Float16Array"),
        s("Float32Array"),
        s("Float64Array"),
        s("Int16Array"),
        s("Int32Array"),
        s("Int8Array"),
        s("isFinite"),
        s("isNaN"),
        w(es >= 2026.0, "Iterator"),
        w(es >= 2015.0, "Map"),
        s("Number"),
        s("parseFloat"),
        s("parseInt"),
        w(es >= 2015.0, "Promise"),
        w(es >= 2015.0, "Proxy"),
        s("RangeError"),
        s("ReferenceError"),
        w(sloppy, "RegExp"),
        w(es >= 2015.0, "Set"),
        s("String"),
        w(es >= 2015.0, "Symbol"),
        s("SyntaxError"),
        s("TypeError"),
        s("Uint16Array"),
        s("Uint32Array"),
        s("Uint8Array"),
        s("Uint8ClampedArray"),
        w(sloppy, "unescape"),
        s("URIError"),
        w(sloppy && es >= 2015.0, "WeakMap"),
        w(sloppy && es >= 2021.0, "WeakRef"),
        w(sloppy && es >= 2015.0, "WeakSet"),
    ]
}

const ARG1_IS_ITERABLE: [&str; 4] = ["Map", "Set", "WeakMap", "WeakSet"];
const ARG1_IS_RANGE_OR_ITERABLE: [&str; 10] = [
    "ArrayBuffer",
    "Float32Array",
    "Float64Array",
    "Int16Array",
    "Int32Array",
    "Int8Array",
    "Uint16Array",
    "Uint32Array",
    "Uint8Array",
    "Uint8ClampedArray",
];
const LONE_ARG_IS_RANGE: [&str; 1] = ["Array"];

fn object_methods() -> Vec<Option<&'static str>> {
    vec![s("constructor"), s("toString"), s("valueOf")]
}

/// `is_pure_native_method(compressor)`.
pub fn is_pure_native_method(compressor: &dyn NativeOptions) -> NestedLookup {
    make_nested_lookup(is_pure_native_method_groups, compressor)
}

/// `[ ...words, ...object_methods ]`.
fn with_object_methods(mut words: Vec<Option<&'static str>>) -> Vec<Option<&'static str>> {
    words.extend(object_methods());
    words
}

fn is_pure_native_method_groups(sloppy: bool, es: f64) -> Vec<(&'static str, Group)> {
    vec![
        (
            "Array",
            Some(with_object_methods(vec![
                w(es >= 2022.0, "at"),
                w(es >= 2019.0, "flat"),
                w(es >= 2016.0, "includes"),
                s("indexOf"),
                s("join"),
                s("lastIndexOf"),
                s("slice"),
            ])),
        ),
        ("Boolean", Some(object_methods())),
        ("Function", Some(object_methods())),
        (
            "Number",
            Some(with_object_methods(vec![
                s("toExponential"),
                s("toFixed"),
                s("toPrecision"),
            ])),
        ),
        ("Object", Some(object_methods())),
        ("RegExp", Some(with_object_methods(vec![s("test")]))),
        (
            "String",
            Some(with_object_methods(vec![
                w(es >= 2022.0, "at"),
                s("charAt"),
                s("charCodeAt"),
                w(es >= 2015.0, "codePointAt"),
                s("concat"),
                w(es >= 2025.0, "endsWith"),
                w(es >= 2015.0, "includes"),
                s("indexOf"),
                s("italics"),
                s("lastIndexOf"),
                w(es >= 2020.0, "localeCompare"),
                s("match"),
                w(es >= 2020.0, "matchAll"),
                w(es >= 2015.0, "normalize"),
                w(es >= 2017.0, "padStart"),
                w(es >= 2017.0, "padEnd"),
                w(es >= 2015.0 && sloppy, "repeat"),
                s("replace"),
                w(es >= 2021.0, "replaceAll"),
                s("search"),
                s("slice"),
                s("split"),
                w(es >= 2015.0, "startsWith"),
                s("substr"),
                s("substring"),
                w(es >= 2015.0, "repeat"),
                s("toLocaleLowerCase"),
                s("toLocaleUpperCase"),
                s("toLowerCase"),
                s("toUpperCase"),
                s("trim"),
                w(es >= 2019.0, "trimEnd"),
                w(es >= 2019.0, "trimStart"),
                w(es >= 2019.0, "trimLeft"),
                w(es >= 2019.0, "trimRight"),
            ])),
        ),
    ]
}

/// `is_pure_native_static_fn(compressor)`.
pub fn is_pure_native_static_fn(compressor: &dyn NativeOptions) -> NestedLookup {
    make_nested_lookup(is_pure_native_static_fn_groups, compressor)
}

fn is_pure_native_static_fn_groups(sloppy: bool, es: f64) -> Vec<(&'static str, Group)> {
    vec![
        ("Array", Some(vec![s("isArray"), w(es >= 2015.0, "of")])),
        ("ArrayBuffer", Some(vec![s("isView")])),
        (
            "BigInt",
            group(
                es >= 2020.0,
                vec![w(sloppy, "asIntN"), w(sloppy, "asUintN")],
            ),
        ),
        (
            "BigInt64Array",
            group(sloppy && es >= 2020.0, vec![s("of")]),
        ),
        (
            "BigUint64Array",
            group(sloppy && es >= 2020.0, vec![s("of")]),
        ),
        ("Date", Some(vec![s("now"), s("parse"), s("UTC")])),
        ("Error", Some(vec![w(es >= 2026.0, "isError")])),
        ("Float16Array", group(sloppy && es >= 2026.0, vec![s("of")])),
        ("Float32Array", group(sloppy, vec![s("of")])),
        ("Float64Array", group(sloppy, vec![s("of")])),
        ("Int16Array", group(sloppy, vec![s("of")])),
        ("Int32Array", group(sloppy, vec![s("of")])),
        ("Int8Array", group(sloppy, vec![s("of")])),
        (
            "Math",
            Some(vec![
                s("abs"),
                s("acos"),
                w(es >= 2015.0, "acosh"),
                s("asin"),
                w(es >= 2015.0, "asinh"),
                s("atan"),
                s("atan2"),
                w(es >= 2015.0, "atanh"),
                w(es >= 2015.0, "cbrt"),
                s("ceil"),
                w(es >= 2015.0, "clz32"),
                s("cos"),
                w(es >= 2015.0, "cosh"),
                s("exp"),
                w(es >= 2015.0, "expm1"),
                s("floor"),
                w(es >= 2026.0, "f16round"),
                w(es >= 2015.0, "fround"),
                w(es >= 2015.0, "hypot"),
                w(es >= 2015.0, "imul"),
                s("log"),
                w(es >= 2015.0, "log10"),
                w(es >= 2015.0, "log1p"),
                w(es >= 2015.0, "log2"),
                s("max"),
                s("min"),
                s("pow"),
                s("round"),
                w(es >= 2015.0, "sign"),
                s("sin"),
                w(es >= 2015.0, "sinh"),
                s("sqrt"),
                s("tan"),
                w(es >= 2015.0, "tanh"),
                w(es >= 2015.0, "trunc"),
            ]),
        ),
        (
            "Number",
            Some(vec![
                w(es >= 2015.0, "isFinite"),
                w(es >= 2015.0, "isInteger"),
                w(es >= 2015.0, "isSafeInteger"),
                w(es >= 2015.0, "isNaN"),
                w(es >= 2015.0, "parseFloat"),
                w(es >= 2015.0, "parseInt"),
            ]),
        ),
        (
            "Object",
            Some(vec![
                w(sloppy, "create"),
                w(sloppy, "getOwnPropertyDescriptor"),
                w(es >= 2017.0 && sloppy, "getOwnPropertyDescriptors"),
                w(sloppy, "getOwnPropertyNames"),
                w(es >= 2015.0 && sloppy, "getOwnPropertySymbols"),
                w(sloppy, "getPrototypeOf"),
                w(es >= 2022.0 && sloppy, "hasOwn"),
                w(es >= 2015.0, "is"),
                s("isExtensible"),
                s("isFrozen"),
                s("isSealed"),
                w(es >= 2015.0 && sloppy, "keys"),
            ]),
        ),
        (
            "Promise",
            group(es >= 2015.0, vec![w(es >= 2024.0, "withResolvers")]),
        ),
        ("Proxy", group(es >= 2015.0, vec![w(sloppy, "revocable")])),
        (
            "Reflect",
            group(
                es >= 2015.0,
                vec![
                    w(sloppy, "has"),
                    w(sloppy, "isExtensible"),
                    w(sloppy, "ownKeys"),
                ],
            ),
        ),
        ("RegExp", Some(vec![w(es >= 2026.0 && sloppy, "escape")])),
        (
            "String",
            Some(vec![
                s("fromCharCode"),
                w(sloppy && es >= 2025.0, "fromCodePoint"),
            ]),
        ),
        ("Uint16Array", Some(vec![s("of")])),
        ("Uint32Array", Some(vec![s("of")])),
        ("Uint8Array", Some(vec![s("of")])),
        ("Uint8ClampedArray", Some(vec![s("of")])),
    ]
}

/// `is_pure_native_static_property(compressor)`: known numeric values which come with JS
/// environments.
pub fn is_pure_native_static_property(compressor: &dyn NativeOptions) -> NestedLookup {
    make_nested_lookup(is_pure_native_static_property_groups, compressor)
}

fn is_pure_native_static_property_groups(_sloppy: bool, es: f64) -> Vec<(&'static str, Group)> {
    vec![
        (
            "Math",
            Some(vec![
                s("E"),
                s("LN10"),
                s("LN2"),
                s("LOG2E"),
                s("LOG10E"),
                s("PI"),
                s("SQRT1_2"),
                s("SQRT2"),
            ]),
        ),
        (
            "Number",
            Some(vec![
                w(es >= 2015.0, "EPSILON"),
                w(es >= 2015.0, "MAX_SAFE_VALUE"),
                s("MAX_VALUE"),
                w(es >= 2015.0, "MIN_SAFE_VALUE"),
                s("MIN_VALUE"),
                s("NaN"),
                s("NEGATIVE_INFINITY"),
                s("POSITIVE_INFINITY"),
            ]),
        ),
        (
            "RegExp",
            Some(vec![
                s("$_"),
                s("$0"),
                s("$1"),
                s("$2"),
                s("$3"),
                s("$4"),
                s("$5"),
                s("$6"),
                s("$7"),
                s("$8"),
                s("$9"),
                s("input"),
                s("lastMatch"),
                s("lastParen"),
                s("leftContext"),
                s("rightContext"),
            ]),
        ),
    ]
}

/// `/^[A-Z]/.test(s)`.
fn re_uppercase_first_letter(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

fn str_prop(n: &Node, p: Prop) -> String {
    n.str(p).map(|s| s.to_string()).unwrap_or_default()
}

/// `is_pure_builtin_call(compressor, call)`.
pub fn is_pure_builtin_call<C: BuiltinCompressor + ?Sized>(compressor: &C, call: &Node) -> bool {
    let builtin: String;
    let mut method = String::new();

    let Some(mut exp) = call.node(Prop::expression) else {
        return false;
    };
    if compressor.is_undeclared_ref(&exp) {
        builtin = str_prop(&exp, Prop::name);
    } else if exp.is(Kind::Dot) {
        method = str_prop(&exp, Prop::property);

        let Some(inner) = exp.node(Prop::expression) else {
            return false;
        };
        exp = inner;
        if compressor.is_undeclared_ref(&exp) {
            if
            // globalThis.pureFunc()
            exp.str(Prop::name).as_deref() == Some("globalThis")
                && compressor.option_builtins_ecma() >= 2020.0
            {
                builtin = std::mem::take(&mut method);
            } else {
                // SomeBuiltin.pureFunc()
                builtin = str_prop(&exp, Prop::name);
            }
        } else if exp.is(Kind::Dot) {
            let inner = exp.node(Prop::expression);
            match inner {
                Some(inner)
                    if compressor.is_undeclared_ref(&inner)
                        && inner.str(Prop::name).as_deref() == Some("globalThis")
                        && compressor.option_builtins_ecma() >= 2020.0 =>
                {
                    // globalThis.SomeBuiltin.pureFunc()
                    builtin = str_prop(&exp, Prop::property);
                }
                _ => return false,
            }
        } else {
            return false;
        }
    } else {
        return false;
    }

    if method.is_empty() {
        if compressor.is_pure_native_fn(&builtin) {
            // some require `new`, others throw if you use it
            let is_new = call.is(Kind::New);
            let should_be_new = re_uppercase_first_letter(&builtin); // true of all `is_pure_native_fn`
            if is_new != should_be_new {
                return false;
            }

            if !is_builtin_pure_with_these_args(compressor, &builtin, &call.nodes(Prop::args)) {
                return false;
            }

            return true;
        }

        false
    } else {
        compressor.is_pure_native_static_fn(&builtin, &method)
    }
}

/// `arg1 instanceof AST_Number && arg1.value >= 0 && arg1.value <= 0xffffffff`.
fn is_valid_length_number(arg1: &Option<Node>) -> bool {
    match arg1 {
        Some(n) if n.is(Kind::Number) => match n.get(Prop::value).as_num() {
            Some(v) => (0.0..=4294967295.0).contains(&v),
            None => false,
        },
        _ => false,
    }
}

/// Some builtins are listed above but their purity is subject to some conditions.
fn is_builtin_pure_with_these_args<C: BuiltinCompressor + ?Sized>(
    compressor: &C,
    builtin: &str,
    args: &[Node],
) -> bool {
    // all the builtins we deal with here are ok with getting 0 args
    if args.is_empty() {
        return true;
    }

    let mut arg1: Option<Node> = Some(args[0].clone());
    if let Some(a) = &arg1
        && a.is(Kind::SymbolRef)
    {
        arg1 = compressor.fixed_value(a);
    }

    if LONE_ARG_IS_RANGE.contains(&builtin) {
        // new Array(number)
        let arg_valid = args.len() > 1 || is_valid_length_number(&arg1);
        // TODO: or, we are asked to ignore TypeError
        if !arg_valid {
            return false;
        }
    }

    if ARG1_IS_RANGE_OR_ITERABLE.contains(&builtin) {
        // new Float32Array(number | Array)
        let arg_valid = args.is_empty()
            || arg1.as_ref().is_some_and(|a| a.is(Kind::Array))
            || is_valid_length_number(&arg1);
        if !arg_valid {
            return false;
        }
    }

    if ARG1_IS_ITERABLE.contains(&builtin) {
        // new Set(iterable)
        let arg_valid = args.is_empty() || arg1.as_ref().is_some_and(|a| a.is(Kind::Array));
        if !arg_valid {
            return false;
        }
    }

    true
}

/// A process-wide `pure_prop_access_globals` as a [`Predicate`], for callers that want the Set.
pub fn pure_prop_access_globals() -> &'static Predicate {
    static P: OnceLock<Predicate> = OnceLock::new();
    P.get_or_init(|| Predicate::new(PURE_PROP_ACCESS_GLOBALS.iter().map(|w| Some(*w)).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Opts(bool, f64);
    impl NativeOptions for Opts {
        fn option_unsafe(&self) -> bool {
            self.0
        }
        fn option_builtins_ecma(&self) -> f64 {
            self.1
        }
    }

    #[test]
    fn the_set_is_sorted_and_without_duplicates() {
        let l = is_pure_native_method(&Opts(true, 2020.0));
        let string = &l.entries().iter().find(|e| e.0 == "String").unwrap().1;
        assert_eq!(string.words().iter().filter(|w| **w == "repeat").count(), 1);
        let mut sorted = string.words().to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, string.words());
        assert!(l.does_have("String", "trimLeft"));
        assert!(!l.does_have("Array", "at"));
        assert!(!l.does_have("Nope", "at"));
    }

    #[test]
    fn false_groups_are_not_in_the_map() {
        let l = is_pure_native_static_fn(&Opts(false, 5.0));
        let keys: Vec<_> = l.entries().iter().map(|e| e.0).collect();
        assert!(!keys.contains(&"BigInt"));
        assert!(!keys.contains(&"Float32Array"));
        assert!(keys.contains(&"Math"));
        // `Promise: es >= 2015 && [...]` is `false` at es 5, present but empty at 2015.
        let l = is_pure_native_static_fn(&Opts(false, 2015.0));
        assert!(
            l.entries()
                .iter()
                .any(|e| e.0 == "Promise" && e.1.words().is_empty())
        );
    }

    #[test]
    fn unset_es_level_is_false_everywhere() {
        let l = pure_access_globals(&Opts(false, f64::NAN));
        assert!(l.does_have("Math") && !l.does_have("globalThis"));
        assert!(pure_prop_access_globals_has("Promise"));
        assert!(pure_prop_access_globals().has("Promise"));
    }
}
