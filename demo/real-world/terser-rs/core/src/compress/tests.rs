//! Tests of the compressor constructor against Terser 5.51.4: `options_fixture.json` holds, for each
//! option set, what `new Compressor(options, init)` produced (`out/gen-options.mjs` writes it).
use super::*;
use crate::kinds::{Kind, Prop};
use crate::scope::SymbolDef;
use serde_json::{Value, json};

/// A JS value from the fixture's JSON (`{"$re": ..}` is a RegExp, other objects are plain objects).
fn dec(v: &Value) -> Val {
    match v {
        Value::Null => Val::Null,
        Value::Bool(b) => Val::Bool(*b),
        Value::Number(n) => Val::Num(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => Val::str(s),
        Value::Array(a) => Val::list(a.iter().map(dec).collect()),
        Value::Object(o) => {
            if let Some(src) = o.get("$re") {
                let flags = o.get("$flags").and_then(Value::as_str).unwrap_or("");
                return Val::Regex(Rc::new((
                    Rc::from(src.as_str().unwrap_or("")),
                    Rc::from(flags),
                )));
            }
            if o.contains_key("$obj") {
                return obj_val(&Rc::new(RefCell::new(dec_options(v))));
            }
            obj_val(&Rc::new(RefCell::new(dec_options(v))))
        }
    }
}

/// An options object: `{"$obj": [[key, value], ...]}` (the pairs keep the key order).
fn dec_options(v: &Value) -> Options {
    let mut m = Options::new();
    if let Some(pairs) = v.get("$obj").and_then(Value::as_array) {
        for p in pairs {
            m.set(p[0].as_str().unwrap_or(""), dec(&p[1]));
        }
    }
    m
}

/// The fixture's encoding of a value: what `gen-options.mjs`'s `enc` does.
fn enc(key: &str, v: &Val) -> Value {
    match v {
        Val::Undef => json!({"$undef": true}),
        Val::Null => Value::Null,
        Val::Bool(b) => json!(b),
        Val::Num(n) if n.is_finite() => {
            if n.fract() == 0.0 && n.abs() < 9e15 {
                json!(*n as i64)
            } else {
                json!(n)
            }
        }
        Val::Num(n) => json!({"$num": number_to_string(*n)}),
        Val::Str(s) => json!(&**s),
        Val::List(l) => {
            let items: Vec<Value> = l.borrow().iter().map(|x| enc("", x)).collect();
            if key == "reserved" {
                json!({"$set": items})
            } else {
                Value::Array(items)
            }
        }
        Val::Regex(r) => json!({"$re": &*r.0, "$flags": &*r.1}),
        Val::Any(_) => {
            if let Some(o) = val_obj(v) {
                let pairs: Vec<Value> = o
                    .borrow()
                    .iter()
                    .map(|(k, x)| json!([&**k, enc(k, x)]))
                    .collect();
                json!({"$obj": pairs})
            } else {
                json!({"$fn": true})
            }
        }
        _ => json!({"$other": true}),
    }
}

fn enc_options(o: &Options) -> Value {
    Value::Array(
        o.iter()
            .map(|(k, v)| json!([&**k, enc(k, v)]))
            .collect::<Vec<_>>(),
    )
}

fn truthy_json(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::Null => false,
        _ => true,
    }
}

fn def(global: bool, export: u32, kinds: &[Kind]) -> Def {
    let scope = Node::new(Kind::Toplevel, &[]);
    let mk = |k: Kind| Node::new(k, &[(Prop::name, Val::str("x"))]);
    let d = SymbolDef::new(scope, &mk(kinds[0]), Val::Null);
    for k in &kinds[1..] {
        d.borrow_mut().orig.push(mk(*k));
    }
    d.borrow_mut().global = global;
    d.borrow_mut().export = export;
    d
}

fn named_def(name: &str) -> Def {
    let scope = Node::new(Kind::Toplevel, &[]);
    SymbolDef::new(
        scope,
        &Node::new(Kind::SymbolVar, &[(Prop::name, Val::str(name))]),
        Val::Null,
    )
}

#[test]
fn constructor_matches_terser() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/options_fixture.json")).unwrap();
    let cases = fixture.as_array().unwrap();
    assert!(cases.len() > 50);
    let mut checked = 0;
    for case in cases {
        let input = &case["input"];
        let init = &case["init"];
        let label = format!("{input} {init}");
        let mangle_options = init
            .get("$obj")
            .and_then(Value::as_array)
            .and_then(|p| p.iter().find(|p| p[0] == "mangle_options"))
            .map(|p| dec_options(&p[1]));
        let c = Compressor::new(
            &dec_options(input),
            CompressorInit {
                false_by_default: init
                    .get("$obj")
                    .and_then(Value::as_array)
                    .and_then(|p| p.iter().find(|p| p[0] == "false_by_default"))
                    .is_some_and(|p| p[1] == true),
                mangle_options,
            },
        );
        if let Some(err) = case.get("error") {
            match c {
                Err(CompressError::Defaults(e)) => {
                    assert_eq!(e.message, err["message"].as_str().unwrap(), "{label}");
                    assert!(!e.defs.is_empty());
                    assert_eq!(
                        CompressError::Defaults(e).to_string(),
                        err["message"].as_str().unwrap(),
                        "{label}"
                    );
                }
                other => panic!(
                    "{label}: expected a DefaultsError, got {:?}",
                    other.err().map(|e| e.to_string())
                ),
            }
            checked += 1;
            continue;
        }
        let c = c.unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_eq!(
            enc_options(&c.options),
            case["options"],
            "options of {label}"
        );
        assert_eq!(
            c.toplevel.funcs,
            truthy_json(&case["toplevel"]["funcs"]),
            "toplevel.funcs of {label}"
        );
        assert_eq!(
            c.toplevel.vars,
            truthy_json(&case["toplevel"]["vars"]),
            "toplevel.vars of {label}"
        );
        assert_eq!(
            json!(c.sequences_limit),
            case["sequences_limit"],
            "sequences_limit of {label}"
        );
        assert_eq!(
            c.directive("use strict").truthy(),
            case["use_strict"].as_bool().unwrap(),
            "use strict of {label}"
        );
        match case["top_retain"].as_array() {
            None => assert!(c.top_retain.is_none(), "top_retain of {label}"),
            Some(expected) => {
                let names = ["foo", "bar", "baz", "a", "b", "other"];
                let got: Vec<Value> = names
                    .iter()
                    .map(|n| json!(c.top_retain_def(&named_def(n))))
                    .collect();
                assert_eq!(&got, expected, "top_retain of {label}");
            }
        }
        let defs = [
            def(true, 0, &[Kind::SymbolDefun]),
            def(true, 0, &[Kind::SymbolVar]),
            def(false, 0, &[Kind::SymbolVar]),
            def(false, 1, &[Kind::SymbolVar]),
            def(true, 0, &[Kind::SymbolDefun, Kind::SymbolVar]),
        ];
        let exposed: Vec<Value> = defs.iter().map(|d| json!(c.exposed(d))).collect();
        assert_eq!(
            Value::Array(exposed),
            case["exposed"],
            "exposed() of {label}"
        );
        // `_mangle_options`: compared without `nth_identifier` (an object of functions in JS).
        match (&case["mangle_options"], &c.mangle_options_raw) {
            (Value::Null | Value::Bool(false), None) => {}
            (Value::Object(o), Some(raw)) => {
                let want: Vec<Value> = o["$obj"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|p| p[0] != "nth_identifier")
                    .cloned()
                    .collect();
                let got: Vec<Value> = enc_options(raw)
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|p| p[0] != "nth_identifier")
                    .cloned()
                    .collect();
                assert_eq!(got, want, "_mangle_options of {label}");
            }
            (want, got) => panic!("{label}: _mangle_options {want} vs {:?}", got.is_some()),
        }
        let mo = c.mangle_options();
        assert_eq!(
            json!(mo.module),
            case["mangle_call"]["module"],
            "mangle_options().module of {label}"
        );
        assert_eq!(
            json!(mo.ie8),
            case["mangle_call"]["ie8"],
            "mangle_options().ie8 of {label}"
        );
        checked += 1;
    }
    assert_eq!(checked, cases.len());
}

#[test]
fn defaults_keeps_the_callers_keys_first() {
    let mut a = Options::new();
    a.set("z", Val::Num(1.0));
    a.set("a", Val::Num(2.0));
    let defs = [
        ("a", Val::Num(0.0)),
        ("m", Val::Num(3.0)),
        ("z", Val::Num(0.0)),
    ];
    let Ok(r) = defaults(Some(&a), &defs, true) else {
        panic!("defaults failed")
    };
    let keys: Vec<&str> = r.keys().map(|k| &**k).collect();
    assert_eq!(keys, ["z", "a", "m"]);
    assert_eq!(r.get("z").and_then(Val::as_num), Some(1.0));
    // `croak`: an unknown key fails with the message Terser gives
    a.set("q", Val::Null);
    let Err(e) = defaults(Some(&a), &defs, true) else {
        panic!("expected an error")
    };
    assert_eq!(e.message, "`q` is not a supported option");
    assert_eq!(e.defs.len(), 3);
    // not croaking: an unknown key is kept
    assert!(defaults(Some(&a), &defs, false).is_ok_and(|r| r.has("q")));
}

#[test]
fn global_defs_values_are_plain_objects() {
    let c = Compressor::new(
        &dec_options(&json!({"$obj": [["global_defs", {"$obj": [["DEBUG", false], ["N", 3]]}]]})),
        CompressorInit::default(),
    )
    .unwrap();
    let gd = val_obj(&c.option("global_defs")).unwrap();
    assert_eq!(gd.borrow().len(), 2);
    assert!(c.option("global_defs").truthy());
}

#[test]
fn an_at_key_in_global_defs_is_parsed_as_an_expression() {
    // `"@KEY": "code"` is parsed with `parse(code, { expression: true })` and defines `KEY`.
    let c = Compressor::new(
        &dec_options(&json!({"$obj": [["global_defs", {"$obj": [["@KEY", "1+2"]]}]]})),
        CompressorInit::default(),
    )
    .unwrap();
    let gd = val_obj(&c.option("global_defs")).unwrap();
    assert!(
        gd.borrow()
            .get("KEY")
            .is_some_and(|v| v.as_node().is_some())
    );
    let bad = Compressor::new(
        &dec_options(&json!({"$obj": [["global_defs", {"$obj": [["@KEY", "1+"]]}]]})),
        CompressorInit::default(),
    );
    // Terser: `SyntaxError: Unexpected token: eof (undefined)` at line 1, col 2 (`toString` adds the position)
    let bad = bad.err().map(|e| e.to_string());
    assert_eq!(
        bad.as_deref(),
        Some("Unexpected token: eof (undefined) (line: 1, col: 2)")
    );
    // Terser: `TypeError: S.input is not a function` (the value is handed to `parse` as its input)
    let not_a_string = Compressor::new(
        &dec_options(&json!({"$obj": [["global_defs", {"$obj": [["@KEY", 5]]}]]})),
        CompressorInit::default(),
    );
    assert_eq!(
        not_a_string.err().map(|e| e.to_string()).as_deref(),
        Some("S.input is not a function")
    );
}

#[test]
fn js_number_conversions() {
    assert_eq!(to_number(&Val::str("  12  ")), 12.0);
    assert_eq!(to_number(&Val::str("0x10")), 16.0);
    assert_eq!(to_number(&Val::str("1e3")), 1000.0);
    assert_eq!(to_number(&Val::str("")), 0.0);
    assert!(to_number(&Val::str("1_0")).is_nan());
    assert!(to_number(&Val::str("inf")).is_nan());
    assert!(to_number(&Val::str("0x")).is_nan());
    assert_eq!(to_number(&Val::str("-Infinity")), f64::NEG_INFINITY);
    assert_eq!(to_int32(&Val::Num(4294967297.0)), 1);
    assert_eq!(to_int32(&Val::Num(2147483648.0)), -2147483648);
    assert_eq!(to_int32(&Val::Num(-3.9)), -3);
    assert_eq!(to_int32(&Val::Num(f64::NAN)), 0);
}

#[test]
fn number_to_string_breaks_ties_as_v8_does() {
    // Exact ties of the shortest digits, written as bits (clippy rounds a literal): V8 keeps the even last digit, `{:e}` rounds up.
    assert_eq!(
        number_to_string(f64::from_bits(0x430c111e241c5f72)),
        "987515062553582.2"
    );
    assert_eq!(
        number_to_string(f64::from_bits(0x43072a867fd03412)),
        "815085202835074.2"
    );
    assert_eq!(
        number_to_string(f64::from_bits(0x42a05ee9a7473ca0)),
        "8999916512158.312"
    );
}

#[test]
fn number_to_string_follows_ecmascript() {
    for (n, s) in [
        (0.0, "0"),
        (-0.0, "0"),
        (1.0, "1"),
        (1.5, "1.5"),
        (100.0, "100"),
        (1e21, "1e+21"),
        (1e-7, "1e-7"),
        (0.000001, "0.000001"),
        (123456789012345680000.0, "123456789012345680000"),
        (1.2345e-10, "1.2345e-10"),
        (-5e-324, "-5e-324"),
        (0.1 + 0.2, "0.30000000000000004"),
        (f64::INFINITY, "Infinity"),
    ] {
        assert_eq!(number_to_string(n), s);
    }
}

// ---------------------------------------------------------------------------------------------
// The node-level functions of index.js against Terser (`out/gen-nodeops.mjs`).

fn dump_val(v: &Val) -> Value {
    match v {
        Val::Node(n) => dump(n),
        Val::List(l) => Value::Array(l.borrow().iter().map(dump_val).collect()),
        other => crate::astjson::val_to_json(other),
    }
}

/// The tree in `astjson` format without the data `figure_out_scope` adds (as `dump-ast.mjs` does).
fn dump(n: &Node) -> Value {
    const SKIP: [&str; 13] = [
        "scope",
        "parent_scope",
        "thedef",
        "variables",
        "globals",
        "enclosed",
        "references",
        "block_scope",
        "uses_arguments",
        "uses_eval",
        "uses_with",
        "cname",
        "screwy_argnames_scope",
    ];
    let mut o = serde_json::Map::new();
    o.insert("_".into(), json!(&n.kind().name()[4..]));
    for p in n.kind().props() {
        let name = p.name();
        if SKIP.contains(&name) || *p == Prop::u_annotations {
            continue;
        }
        let v = n.get(*p);
        if matches!(p, Prop::start | Prop::end) {
            o.insert(
                name.into(),
                match v {
                    Val::Token(t) => crate::astjson::token_to_json(&t),
                    _ => Value::Null,
                },
            );
        } else if !v.is_undef() {
            o.insert(name.into(), dump_val(&v));
        }
    }
    if let Val::Num(a) = n.get(Prop::u_annotations)
        && a != 0.0
    {
        o.insert("_annotations".into(), json!(a as u64));
    }
    Value::Object(o)
}

#[test]
fn node_level_functions_match_terser() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/nodeops_fixture.json")).unwrap();
    let cases = fixture.as_array().unwrap();
    assert!(cases.len() > 70);
    let (mut changed, mut checked) = (0, 0);
    for case in cases {
        let op = case["op"].as_str().unwrap();
        let code = case["code"].as_str().unwrap();
        let label = format!("{op} {code} {}", case["opts"]);
        let module = case["module"].as_bool().unwrap_or(false);
        let opts = {
            let mut m = Options::new();
            for (k, v) in case["opts"].as_object().unwrap() {
                m.set(k.as_str(), dec(v));
            }
            m
        };
        let mut comp = Compressor::new(&opts, CompressorInit::default()).unwrap();
        let ast = crate::astjson::node_from_json(&case["before"]);
        let scope_opts = crate::scope::ScopeOptions {
            ie8: false,
            safari10: false,
            module,
        };
        let result = match op {
            "hoist_declarations" => {
                ast.figure_out_scope(&scope_opts, None, None).unwrap();
                let mut scopes = Vec::new();
                crate::walk::walk(&ast, |n, _| {
                    if n.is(Kind::Scope) {
                        scopes.push(n.clone());
                    }
                    Ret::Continue
                });
                for s in &scopes {
                    index_a::hoist_declarations(s, &mut comp);
                }
                ast.clone()
            }
            "process_expression_insert" => {
                index_a::process_expression(&ast, true, None);
                ast.clone()
            }
            "process_expression_roundtrip" => {
                index_a::process_expression(&ast, true, None);
                index_a::process_expression(&ast, false, None);
                ast.clone()
            }
            "drop_console" => {
                ast.figure_out_scope(&scope_opts, None, None).unwrap();
                index_a::drop_console(&ast, &dec(&case["drop"]))
            }
            other => panic!("unknown op {other}"),
        };
        let got = dump(&result);
        if got != case["after"] {
            let (a, b) = (
                serde_json::to_string_pretty(&got).unwrap(),
                serde_json::to_string_pretty(&case["after"]).unwrap(),
            );
            let dir = std::env::temp_dir();
            std::fs::write(dir.join("mismatch_got.json"), a).unwrap();
            std::fs::write(dir.join("mismatch_want.json"), b).unwrap();
            panic!("{label}: tree differs (see mismatch_*.json in the temp dir)");
        }
        checked += 1;
        if case["before"] != case["after"] {
            changed += 1;
        }
    }
    assert_eq!(checked, cases.len());
    assert!(changed > 20, "only {changed} cases change the tree");
}

/// Compresses `code` with `options`, `false_by_default` as the compress test harness has it.
fn compress_code(code: &str, options: Options) -> String {
    let top = crate::parse::parse(code, &crate::parse::ParseOptions::default()).unwrap();
    top.figure_out_scope(&ScopeOptions::default(), None, None)
        .unwrap();
    let mut c = Compressor::new(
        &options,
        CompressorInit {
            false_by_default: true,
            mangle_options: None,
        },
    )
    .unwrap();
    let out = c.compress(&top).unwrap();
    utils::print_to_string(&out)
}

#[test]
fn pure_funcs_given_as_a_function() {
    // test/compress/pure_funcs.js `func`: `pure_funcs: function(node) { return !~node.args[0]
    // .print_to_string().indexOf("a"); }` (a call is kept when the predicate is true)
    let mut o = Options::new();
    let f: Rc<dyn Fn(&Node) -> bool> = Rc::new(|node: &Node| {
        let first = node.nodes(Prop::args).into_iter().next();
        !first.is_some_and(|a| utils::print_to_string(&a).contains('a'))
    });
    o.set("pure_funcs", Val::Any(Rc::new(PureFuncsFn(f))));
    o.set("side_effects", Val::Bool(true));
    assert_eq!(
        compress_code("function f(a,b){Math.floor(a/b);Math.floor(c/b)}", o),
        "function f(a,b){Math.floor(c/b)}"
    );
}

#[test]
fn top_retain_given_as_a_function() {
    let mut o = Options::new();
    let f: Rc<dyn Fn(&Def) -> bool> = Rc::new(|d: &Def| &*d.borrow().name == "keep");
    o.set("top_retain", Val::Any(Rc::new(TopRetainFn(f))));
    o.set("toplevel", Val::Bool(true));
    o.set("unused", Val::Bool(true));
    assert_eq!(
        compress_code("function keep(){}function drop(){}var other=1;", o),
        "function keep(){}"
    );
}

#[test]
fn a_global_keep_name_regexp_keeps_its_last_index() {
    // `/foo/g` tested on "foo" twice: true, then false (`lastIndex` is 3); a miss resets it
    let keep = keep_name_fn("foo", "g");
    assert!(
        [
            keep("foo"),
            keep("foo"),
            keep("foo"),
            keep("bar"),
            keep("foo")
        ] == [true, false, true, false, true]
    );
    // the same object seen through an option value
    let r = Rc::new((Rc::<str>::from("foo"), Rc::<str>::from("y")));
    assert!(regex_object_test(&r, "foo"));
    assert!(!regex_object_test(&r, "foo"));
    assert!(regex_object_test(&r, "foo"));
}
