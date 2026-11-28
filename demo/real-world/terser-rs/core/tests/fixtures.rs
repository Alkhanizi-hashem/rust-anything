//! Checks against what Terser 5.51.4 itself computed: the fixtures are the AST dump of a snippet and
//! the results of the JavaScript original (`js/run-js.mjs`, `run-misc.mjs`, `run-pm.mjs` in the
//! scratch tree) for scope analysis, mangling, character frequency, walking, transforming, cloning,
//! `equivalent_to` and property mangling. The same code runs on the whole corpus as the examples
//! `scope_check`, `misc_check` and `pm_check`.
#![allow(dead_code, clippy::all)]
use serde_json::Value;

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
];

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
