//! The port of acorn 8.15 against what acorn returned in Node.
//! `fixtures/acorn_trees.jsonl` (`scripts/check-acorn-fixtures.mjs`) holds snippets with the tree acorn
//! returned for them (`locations: true`, `sourceFile: "a.js"`) or the `SyntaxError` it threw, for ecmaVersion
//! 2024 and a few other levels; `fixtures/acorn_cli.jsonl` holds programs with the code and the source map
//! `terser -p acorn` wrote in Node, which the `terser` binary must write byte for byte.
use serde_json::{Map, Number, Value};
use std::path::PathBuf;
use std::process::Command;
use terser_core::acorn::{Options, parse, parse_program, program_to_js};
use terser_core::jsvalue::JsValue;

/// A tree as `JSON.stringify(tree, bigint -> null)` makes it: a `RegExp` is `{}`.
fn to_json(v: &JsValue) -> Value {
    match v {
        JsValue::Undef | JsValue::Null => Value::Null,
        JsValue::Bool(b) => Value::Bool(*b),
        JsValue::Num(n) => {
            if n.is_finite() && n.fract() == 0.0 && n.abs() < 9e15 {
                Value::from(*n as i64)
            } else {
                Number::from_f64(*n).map_or(Value::Null, Value::Number)
            }
        }
        JsValue::Str(s) => Value::String(s.to_string()),
        JsValue::Arr(a) => Value::Array(a.borrow().iter().map(to_json).collect()),
        JsValue::Obj(o) => {
            let mut m = Map::new();
            for (k, x) in o.borrow().entries() {
                m.insert(k.to_string(), to_json(&x));
            }
            Value::Object(m)
        }
        JsValue::Regex(_) => Value::Object(Map::new()),
        _ => Value::Null,
    }
}

fn fixture(name: &str) -> Vec<Value> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path)
        .expect("fixture")
        .lines()
        .map(|l| serde_json::from_str(l).expect("line"))
        .collect()
}

fn options(module: bool, ecma: u32) -> Options {
    Options {
        ecma_version: ecma,
        module,
        locations: true,
        source_file: Some("a.js".into()),
        ..Options::default()
    }
}

/// The first place two trees differ, for the failure message.
fn first_difference(a: &Value, b: &Value, path: &str) -> String {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for (k, v) in x {
                match y.get(k) {
                    None => return format!("{path}.{k} missing in the port"),
                    Some(w) => {
                        if v != w {
                            return first_difference(v, w, &format!("{path}.{k}"));
                        }
                    }
                }
            }
            for k in y.keys() {
                if !x.contains_key(k) {
                    return format!("{path}.{k} only in the port");
                }
            }
            path.to_string()
        }
        (Value::Array(x), Value::Array(y)) => {
            for (i, (v, w)) in x.iter().zip(y).enumerate() {
                if v != w {
                    return first_difference(v, w, &format!("{path}[{i}]"));
                }
            }
            format!("{path} length {} vs {}", x.len(), y.len())
        }
        _ => format!("{path}: acorn {a} port {b}"),
    }
}

#[test]
fn trees_and_errors_match_acorn() {
    let cases = fixture("acorn_trees.jsonl");
    assert!(cases.len() >= 500, "{} cases", cases.len());
    let (mut trees, mut errors) = (0, 0);
    let mut failures = Vec::new();
    for case in &cases {
        let src = case["src"].as_str().expect("src");
        let module = case["module"].as_bool().expect("module");
        let ecma = case["ecma"].as_u64().expect("ecma") as u32;
        let got = parse(src, &options(module, ecma));
        match (case.get("tree"), case.get("error"), got) {
            (Some(tree), _, Ok(v)) => {
                trees += 1;
                let mine = to_json(&v);
                if &mine != tree {
                    failures.push(format!(
                        "{src:?} (module {module}, ecma {ecma}): {}",
                        first_difference(tree, &mine, "$")
                    ));
                }
            }
            (_, Some(err), Err(e)) => {
                errors += 1;
                let same = err["message"].as_str() == Some(&e.message)
                    && err["pos"].as_u64() == Some(e.pos as u64)
                    && err["line"].as_u64() == Some(e.line as u64)
                    && err["column"].as_u64() == Some(e.column as u64)
                    && err["raisedAt"].as_u64() == Some(e.raised_at as u64);
                if !same {
                    failures.push(format!(
                        "{src:?} (module {module}, ecma {ecma}): acorn {err}, port {e:?}"
                    ));
                }
            }
            (Some(_), _, Err(e)) => failures.push(format!("{src:?}: acorn accepts, port: {e}")),
            (_, Some(err), Ok(_)) => {
                failures.push(format!("{src:?}: acorn throws {err}, port accepts"))
            }
            _ => failures.push(format!("{src:?}: bad fixture line")),
        }
    }
    assert!(
        trees >= 80 && errors >= 300,
        "{trees} trees, {errors} errors"
    );
    assert!(
        failures.is_empty(),
        "{} of {} differ:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

/// `canon` of `scripts/acorn-digest.mjs`.
fn canon(v: &JsValue, out: &mut String) {
    match v {
        JsValue::Undef | JsValue::Null => out.push('n'),
        JsValue::Bool(b) => out.push(if *b { 't' } else { 'f' }),
        JsValue::Num(n) => {
            out.push('#');
            out.push_str(&terser_core::jsnum::number_to_string(*n));
            out.push(';');
        }
        JsValue::Str(s) => {
            out.push('"');
            for u in terser_core::js::units(s) {
                if (0x20..=0x7e).contains(&u) && u != 0x22 && u != 0x5c {
                    out.push(u as u8 as char);
                } else {
                    out.push_str(&format!("\\u{u:04x}"));
                }
            }
            out.push('"');
        }
        JsValue::Regex(_) => out.push('r'),
        JsValue::Arr(a) => {
            out.push('[');
            for (i, x) in a.borrow().iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canon(x, out);
            }
            out.push(']');
        }
        JsValue::Obj(o) => {
            out.push('{');
            let mut entries: Vec<_> = o.borrow().entries();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let mut first = true;
            for (k, x) in entries {
                if &*k == "sourceType" {
                    continue;
                }
                if !first {
                    out.push(',');
                }
                first = false;
                out.push_str(&k);
                out.push(':');
                canon(&x, out);
            }
            out.push('}');
        }
        _ => out.push('n'),
    }
}

/// `digest` of `scripts/acorn-digest.mjs`: two FNV-1a 32-bit lanes over the canonical text.
fn digest(v: &JsValue) -> String {
    let mut text = String::new();
    canon(v, &mut text);
    let (mut h1, mut h2) = (0x811c9dc5u32, 0x01000193u32 ^ 0x9e3779b9);
    for c in text.bytes() {
        h1 = (h1 ^ c as u32).wrapping_mul(16777619);
        h2 = (h2 ^ c as u32).wrapping_mul(2246822519);
    }
    format!("{h1:08x}{h2:08x}")
}

fn result_digest(src: &str, module: bool, ecma: u32) -> String {
    match parse(src, &options(module, ecma)) {
        Ok(v) => digest(&v),
        Err(e) => digest(&JsValue::arr(vec![
            JsValue::str("E"),
            JsValue::str(&e.message),
            JsValue::Num(e.pos as f64),
            JsValue::Num(e.line as f64),
            JsValue::Num(e.column as f64),
            JsValue::Num(e.raised_at as f64),
        ])),
    }
}

/// A few thousand hand-written snippets (every error message acorn raises, ASI, regular expression or
/// division, patterns, classes, modules, `using`, identifier characters of every Unicode version, odd code
/// units) under several ecmaVersions: the digest of the tree or the error must be the one acorn's gave.
#[test]
fn broad_set_matches_acorn_digests() {
    let path = format!(
        "{}/tests/fixtures/acorn_broad.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).expect("fixture");
    let mut failures = Vec::new();
    let mut checked = 0;
    for line in text.lines() {
        let case = terser_core::jsvalue::json_parse(line).expect("line");
        let (JsValue::Str(src), JsValue::Num(kind), JsValue::Num(ecma), JsValue::Str(want)) = (
            case.get_prop("0").unwrap(),
            case.get_prop("1").unwrap(),
            case.get_prop("2").unwrap(),
            case.get_prop("3").unwrap(),
        ) else {
            panic!("bad fixture line {line}");
        };
        let modules: &[bool] = match kind as u8 {
            0 => &[false],
            1 => &[true],
            _ => &[false, true],
        };
        for &module in modules {
            checked += 1;
            let got = result_digest(&src, module, ecma as u32);
            if got != *want {
                let shown = match parse(&src, &options(module, ecma as u32)) {
                    Ok(_) => "a tree".to_string(),
                    Err(e) => e.message,
                };
                failures.push(format!(
                    "{src:?} (module {module}, ecma {ecma}): {got} != {want}; port gives {shown}"
                ));
            }
        }
    }
    assert!(checked >= 6000, "{checked} checks");
    assert!(
        failures.is_empty(),
        "{} of {checked} differ:\n{}",
        failures.len(),
        failures
            .iter()
            .take(30)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

fn run_terser(dir: &PathBuf, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_terser"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("run terser");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr)
            .lines()
            .next()
            .unwrap_or("")
            .to_string(),
    )
}

#[test]
fn cli_writes_the_code_and_map_node_writes() {
    let cases = fixture("acorn_cli.jsonl");
    assert!(cases.len() >= 20);
    let dir = std::env::temp_dir().join(format!("terser-rs-acorn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let (mut written, mut failed) = (0, 0);
    let mut failures = Vec::new();
    for (n, case) in cases.iter().enumerate() {
        std::fs::write(dir.join("a.js"), case["source"].as_str().unwrap()).unwrap();
        let module = case["module"].as_bool().unwrap();
        for r in case["runs"].as_array().unwrap() {
            let extra: Vec<&str> = r["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap())
                .collect();
            let _ = std::fs::remove_file(dir.join("out.js"));
            let _ = std::fs::remove_file(dir.join("out.js.map"));
            let mut args = vec!["a.js", "-p", "acorn"];
            if module {
                args.push("--module");
            }
            args.extend(["--source-map", "url=m.map"]);
            args.extend(&extra);
            args.extend(["-o", "out.js"]);
            let (ok, stderr) = run_terser(&dir, &args);
            match (r["code"].as_str(), r["map"].as_str()) {
                (Some(code), Some(map)) => {
                    written += 1;
                    let got_code = std::fs::read_to_string(dir.join("out.js")).unwrap_or_default();
                    let got_map =
                        std::fs::read_to_string(dir.join("out.js.map")).unwrap_or_default();
                    if !ok || got_code != code || got_map != map {
                        failures.push(format!(
                            "case {n} {extra:?}: code {} map {}",
                            got_code == code,
                            got_map == map
                        ));
                    }
                }
                _ => {
                    failed += 1;
                    if ok || Some(stderr.as_str()) != r["stderr"].as_str() {
                        failures.push(format!(
                            "case {n} {extra:?}: expected failure {:?}, got ok={ok} {stderr:?}",
                            r["stderr"]
                        ));
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        written >= 50 && failed >= 4,
        "{written} written, {failed} failed"
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn lone_surrogates_in_strings_use_the_stand_ins_of_js_rs() {
    let tree = parse(
        "'\\ud800' + '\\ud83d\\ude00' + `\\udc00`",
        &Options::default(),
    )
    .expect("parses");
    let json = to_json(&tree);
    let sum = &json["body"][0]["expression"];
    let lone = sum["left"]["left"]["value"].as_str().unwrap();
    assert_eq!(terser_core::js::length(lone), 1);
    assert_eq!(terser_core::js::units(lone), vec![0xd800]);
    assert_eq!(sum["left"]["right"]["value"], "\u{1F600}");
    let cooked = sum["right"]["quasis"][0]["value"]["cooked"]
        .as_str()
        .unwrap();
    assert_eq!(terser_core::js::units(cooked), vec![0xdc00]);
    // an export name must not hold one
    let err = parse("export {a as '\\ud800'} from 'x'", &options(true, 2024)).unwrap_err();
    assert_eq!(
        err.message,
        "An export name cannot include a lone surrogate. (1:13) in a.js"
    );
}

#[test]
fn offsets_count_utf16_units() {
    let tree = to_json(&parse("'😀'; x", &options(false, 2024)).expect("parses"));
    assert_eq!(tree["body"][0]["end"], 5);
    assert_eq!(tree["body"][1]["start"], 6);
    assert_eq!(tree["body"][1]["loc"]["start"]["column"], 6);
    let err = parse("'😀' ?", &options(false, 2024)).unwrap_err();
    assert_eq!((err.pos, err.line, err.column), (6, 1, 6));
}

#[test]
fn a_second_file_is_appended_to_the_program_of_the_first() {
    let mut first = options(false, 2024);
    first.source_file = Some("one.js".into());
    let mut second = options(false, 2024);
    second.source_file = Some("two.js".into());
    let program = parse_program("'use strict'; var a = 1;", &first, None).expect("first");
    let program = parse_program("var b = 2;\nb;", &second, Some(program)).expect("second");
    let json = to_json(&program_to_js(&program, &first));
    let body = json["body"].as_array().unwrap();
    assert_eq!(body.len(), 4);
    // the program keeps its start and the file of the first, and ends where the second one ends
    assert_eq!(json["loc"]["source"], "one.js");
    assert_eq!(json["start"], 0);
    assert_eq!(json["end"], 13);
    assert_eq!(json["loc"]["end"]["line"], 2);
    assert_eq!(body[0]["directive"], "use strict");
    assert_eq!(body[2]["loc"]["source"], "two.js");
    // an error in the second file names it
    let err = parse_program("var c = ;", &second, Some(program)).unwrap_err();
    assert_eq!(err.message, "Unexpected token (1:8) in two.js");
}

#[test]
fn errors_name_the_file_only_when_one_is_given() {
    let plain = Options::default();
    assert_eq!(
        parse("a b", &plain).unwrap_err().message,
        "Unexpected token (1:2)"
    );
    assert_eq!(
        parse("a b", &options(false, 2024)).unwrap_err().message,
        "Unexpected token (1:2) in a.js"
    );
    assert_eq!(
        parse("", &plain)
            .map(|v| to_json(&v)["body"].clone())
            .unwrap(),
        Value::Array(vec![])
    );
}

#[test]
fn deeply_nested_input_does_not_crash() {
    let depth = 2000;
    let src = format!("{}1{}", "[".repeat(depth), "]".repeat(depth));
    let handle = std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || parse(&src, &Options::default()).is_ok())
        .unwrap();
    assert!(handle.join().unwrap());
}
