//! The two regular expression engines against V8. `tests/fixtures/regex_engine.jsonl` holds patterns,
//! flags, inputs and start offsets with what `RegExp.prototype.exec` answers in Node (the capture
//! offsets, no match, or the `SyntaxError` message); `regex_test.jsonl` holds what a series of `test`
//! calls on one RegExp object answers (`lastIndex` of `g` and `y` included). Both files are written by
//! `scripts/check-coverage/regex/make-fixtures.mjs`, whose generator is the one `run.sh` uses against
//! a live Node on fresh seeds.
#![allow(dead_code)]
use serde_json::Value;
use terser_core::js;
use terser_core::js_regex::{Regex, RegexError};
use terser_core::jsregex::JsRegex;

#[path = "../examples/fixture_run.rs"]
mod fixture_run;

fn units(v: &Value) -> Vec<u16> {
    v.as_array()
        .map(|a| a.iter().map(|x| x.as_u64().unwrap_or(0) as u16).collect())
        .unwrap_or_default()
}

fn lines(name: &str) -> Vec<Value> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let cases: Vec<Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    assert!(cases.len() > 1000, "{name}: only {} cases", cases.len());
    cases
}

#[test]
fn the_engine_answers_like_v8() {
    let mut bad = Vec::new();
    let (mut unsupported, mut limit) = (0, 0);
    for c in lines("regex_engine.jsonl") {
        let src = js::from_units(&units(&c["s"]));
        let flags = c["f"].as_str().unwrap_or("");
        let input = units(&c["i"]);
        let start = c["st"].as_u64().unwrap_or(0) as usize;
        let want = &c["e"];
        let name = format!("/{src}/{flags} on {input:?} from {start}");
        let re = match Regex::compile(&src, flags) {
            Err(f) if f.kind == RegexError::Unsupported => {
                // `\p{..}` and `\q{..}` are not implemented: the caller leaves the call alone
                unsupported += 1;
                continue;
            }
            Err(f) => {
                // the message holds the source, lone surrogates stored as `js::from_units` does
                match want.get("invalid") {
                    Some(msg) if js::from_units(&units(msg)) == f.message => {}
                    _ => bad.push(format!("{name}: V8 {want}, Rust invalid {:?}", f.message)),
                }
                continue;
            }
            Ok(re) => re,
        };
        let m = if flags.contains('y') {
            re.match_at(&input, start)
        } else {
            re.find(&input, start)
        };
        if re.limit_hit() {
            limit += 1;
            continue;
        }
        let got: Value = match m {
            None => "none".into(),
            Some(m) => m
                .caps
                .iter()
                .map(|c| c.map_or(Value::Null, |(a, b)| serde_json::json!([a, b])))
                .collect(),
        };
        if &got != want {
            bad.push(format!("{name}: V8 {want}, Rust {got}"));
        }
    }
    assert!(unsupported < 200 && limit < 50, "{unsupported} {limit}");
    assert!(
        bad.is_empty(),
        "{} differences:\n{}",
        bad.len(),
        bad[..bad.len().min(20)].join("\n")
    );
}

#[test]
fn test_with_last_index_answers_like_v8() {
    let mut bad = Vec::new();
    for c in lines("regex_test.jsonl") {
        let src = js::from_units(&units(&c["s"]));
        let flags = c["f"].as_str().unwrap_or("");
        let inputs: Vec<String> = c["inputs"]
            .as_array()
            .map(|a| a.iter().map(|i| js::from_units(&units(i))).collect())
            .unwrap_or_default();
        let name = format!("/{src}/{flags} on {inputs:?}");
        let re = match JsRegex::new(&src, flags) {
            Err(msg) if msg.contains("not supported") => continue,
            Err(msg) => {
                match c["e"].get("err") {
                    Some(want) if js::from_units(&units(want)) == msg => {}
                    _ => bad.push(format!("{name}: V8 {}, Rust error {msg:?}", c["e"])),
                }
                continue;
            }
            Ok(re) => re,
        };
        let got: Vec<bool> = inputs.iter().map(|i| re.test(i)).collect();
        let want: Vec<bool> = c["e"]["t"]
            .as_array()
            .map(|a| a.iter().map(|x| x.as_bool().unwrap_or(false)).collect())
            .unwrap_or_default();
        if got != want {
            bad.push(format!("{name}: V8 {want:?}, Rust {got:?}"));
        }
    }
    assert!(
        bad.is_empty(),
        "{} differences:\n{}",
        bad.len(),
        bad[..bad.len().min(20)].join("\n")
    );
}

/// Programs that give the `unsafe` evaluator a RegExp to run (`regex_cases.jsonl`, written by
/// `make-e2e-fixtures.mjs` with the code Terser's own `Compressor` prints for each): a call that the
/// engine cannot answer must stay as it is, one it can answer must be folded as Terser folds it.
#[test]
fn regex_calls_fold_as_terser_folds_them() {
    let text = std::fs::read_to_string(format!(
        "{}/tests/fixtures/regex_cases.jsonl",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap_or_default();
    let failures = std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let mut failures = Vec::new();
            let mut total = 0;
            for line in text.lines() {
                let Ok(case) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                total += 1;
                let want = case["expect"].as_str().unwrap_or("");
                let got = fixture_run::run_case(&case);
                if got.as_deref() != Ok(want) {
                    failures.push(format!(
                        "{}: {}\n  want {want}\n  got  {got:?}",
                        case["name"].as_str().unwrap_or(""),
                        case["input"].as_str().unwrap_or("")
                    ));
                }
            }
            assert!(total > 200, "only {total} cases");
            failures
        })
        .map(|h| h.join())
        .unwrap_or_else(|_| Ok(vec!["thread".to_string()]))
        .unwrap_or_else(|_| vec!["panic".to_string()]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
