//! Checks against what Terser 5.51.4 itself computed: the fixtures are the AST dump of a snippet and
//! the results of the JavaScript original (`js/run-js.mjs`, `run-misc.mjs`, `run-pm.mjs` in the
//! scratch tree) for scope analysis, mangling, character frequency, walking, transforming, cloning,
//! `equivalent_to` and property mangling. The same code runs on the whole corpus as the examples
//! `scope_check`, `misc_check` and `pm_check`.
#![allow(dead_code, clippy::all)]
use serde_json::Value;

#[path = "../examples/helpers_check.rs"]
mod helpers_check;
#[path = "../examples/misc2_check.rs"]
mod misc2_check;
#[path = "../examples/misc_check.rs"]
mod misc_check;
#[path = "../examples/pm_check.rs"]
mod pm_check;
#[path = "../examples/scope_check.rs"]
mod scope_check;

const FIXTURES: &[&str] = &[
    "extra__x-catch.s",
    "extra__x-props.s",
    "snip__snip-labels.s",
    "extra__x-eval.s",
    "extra__x-err-redeclare.s",
    "snip__snip-trycatch.s",
    // inputs of scripts/check-coverage/scope/inputs/extra: a class with a static block before an annotation (the
    // loader counted `body` twice), the errors scope analysis throws, every scope feature, the property mangler's
    // special cases, equivalent_to over pairs of nodes, the JSON loaders on every kind of value
    "extra__s-staticblock-ann.s",
    "extra__m-label-twice.s",
    "extra__m-label-nostart.s",
    "extra__m-export-in-fn.s",
    "extra__m-redecl-nostart.s",
    "extra__s-catch-err.s",
    "extra__s-addchild-small.s",
    "extra__s-fnexpr-names.s",
    "extra__p-dp2.s",
    "extra__p-dp-noscope.s",
    "extra__p-dp3b.s",
    "extra__p-collide.s",
    "extra__eq-ops-0.s",
    "extra__eq-trys-0.s",
];

/// Inputs only the walkers and `equivalent_to` may see (`mq-*`: a class property whose key is a string, as old
/// Terser versions made them): the misc2 check alone.
const EQ_ONLY_FIXTURES: &[&str] = &["extra__mq-eq-classprop.s"];

fn read(name: &str) -> Value {
    let p = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}")))
        .unwrap_or(Value::Null)
}

/// JSON equality with numbers compared as numbers (`1` and `1.0` are the same JS number).
fn json_eq(a: &Value, b: &Value, path: &str) -> Result<(), String> {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) if x.as_f64() == y.as_f64() => Ok(()),
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                return Err(format!("{path}: length {} vs {}", x.len(), y.len()));
            }
            x.iter()
                .zip(y)
                .enumerate()
                .try_for_each(|(i, (p, q))| json_eq(p, q, &format!("{path}[{i}]")))
        }
        (Value::Object(x), Value::Object(y)) => {
            let kx: Vec<_> = x.keys().collect();
            let ky: Vec<_> = y.keys().collect();
            if kx != ky {
                return Err(format!("{path}: keys {kx:?} vs {ky:?}"));
            }
            x.iter()
                .try_for_each(|(k, v)| json_eq(v, &y[k], &format!("{path}.{k}")))
        }
        _ if a == b => Ok(()),
        _ => Err(format!("{path}: expected {a} got {b}")),
    }
}

fn big_stack<F: FnOnce() + Send + 'static>(f: F) {
    let h = std::thread::Builder::new().stack_size(256 << 20).spawn(f);
    assert!(h.is_ok_and(|h| h.join().is_ok()), "the check panicked");
}

#[test]
fn scope_and_mangler_match_terser() {
    big_stack(|| {
        let combos = read("combos.json");
        let mut n = 0;
        for id in FIXTURES {
            let ast = read(&format!("{id}.ast.json"));
            let events = read(&format!("{id}.events.json"));
            let js = read(&format!("{id}.js.json"));
            for c in combos.as_array().unwrap_or(&vec![]) {
                let name = c["name"].as_str().unwrap_or("");
                let Some(expected) = js.get(name) else {
                    continue;
                };
                let got = scope_check::run_combo(&ast, &events, c);
                if let Err(e) = json_eq(expected, &got, "") {
                    panic!("{id} {name}: {e}");
                }
                n += 1;
            }
        }
        assert!(n >= 100, "only {n} combinations ran");
    });
}

#[test]
fn walk_transform_clone_and_equivalent_to_match_terser() {
    big_stack(|| {
        for id in FIXTURES {
            let ast = read(&format!("{id}.ast.json"));
            let expected = read(&format!("{id}.jsmisc.json"));

            let got = misc_check::run(&ast);
            if let Err(e) = json_eq(&expected, &got, "") {
                panic!("{id}: {e}");
            }
        }
    });
}

#[test]
fn property_mangling_matches_terser() {
    big_stack(|| {
        let combos = read("pm-combos.json");
        for id in FIXTURES {
            let ast = read(&format!("{id}.ast.json"));
            let js = read(&format!("{id}.jspm.json"));
            for c in combos.as_array().unwrap_or(&vec![]) {
                let name = c["name"].as_str().unwrap_or("");
                let got = pm_check::run(&ast, c);
                if let Err(e) = json_eq(&js[name], &got, "") {
                    panic!("{id} {name}: {e}");
                }
            }
        }
    });
}

#[test]
fn walkers_helpers_and_equivalent_to_over_pairs_match_terser() {
    big_stack(|| {
        for id in FIXTURES.iter().chain(EQ_ONLY_FIXTURES) {
            let ast = read(&format!("{id}.ast.json"));
            let expected = read(&format!("{id}.jsmisc2.json"));
            let got = misc2_check::run(&ast, id.contains("__mq-"));
            if let Err(e) = json_eq(&expected, &got, "") {
                panic!("{id}: {e}");
            }
        }
    });
}

/// Number printing, UTF-16 strings, `Map`, `mergeSort`, regexp source and flags, the surrogate helpers of unicode.js
/// and truthiness, against what Node answered (`scripts/check-coverage/scope/js/helpers.mjs`).
#[test]
fn small_helpers_match_node() {
    let p = format!(
        "{}/tests/fixtures/helpers.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}"));
    let (counts, mismatches) = helpers_check::check(&text);
    assert!(mismatches.is_empty(), "{mismatches:#?}");
    assert!(counts.values().map(|c| c.0).sum::<usize>() > 5000);
}

/// `astjson.rs` reads what `scripts/dump-ast.mjs` writes (`dumper.val` of values of every kind, tokens with their
/// comments, a small tree) and writes it back the same: `undefined`, `-0`, `NaN`, the infinities, strings with lone
/// surrogates, regular expressions. A bigint comes back as its digits (the loader keeps no bigint).
#[test]
fn json_loaders_round_trip_the_dumpers_values() {
    use terser_core::Val;
    use terser_core::astjson::{val_from_json, val_to_json};
    let entries = read("astjson-values.json");
    let mut n = 0;
    for e in entries.as_array().unwrap_or(&vec![]) {
        let what = e["what"].as_str().unwrap_or("");
        let json = &e["json"];
        let v = val_from_json(json);
        if what == "bigint" {
            assert!(matches!(v, Val::Str(_)), "{json}");
            continue;
        }
        let back = val_to_json(&v);
        if let Err(m) = json_eq(json, &back, "") {
            panic!("{what}: {m}\n{json}\n{back}");
        }
        n += 1;
    }
    assert!(n >= 50, "only {n} values");
}
