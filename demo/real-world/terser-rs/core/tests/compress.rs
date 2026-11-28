//! The compressor against Terser 5.51.4: `tests/fixtures/compress_cases.jsonl` holds the cases of
//! `test/compress/*.js` (the `input:` with its `options`, `mangle`, `parse` and output options) and
//! the regression cases found by differential testing (`harness/regress`), each with the code Terser's
//! own `Compressor` printed for it, as `test/compress.js` runs it (`harness/extract.mjs` writes the
//! file). The cases run the way the examples `fixture_run` does.
#![allow(dead_code, clippy::all)]
use serde_json::Value;

#[path = "../examples/fixture_run.rs"]
mod fixture_run;

#[test]
fn compress_cases_print_what_terser_prints() {
    let path = format!(
        "{}/tests/fixtures/compress_cases.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    // the walkers are recursive: run on a thread with a large stack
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
                        case["file"].as_str().unwrap_or(""),
                        case["name"].as_str().unwrap_or("")
                    ));
                }
            }
            assert!(total > 2000, "only {total} cases");
            failures
        })
        .map(|h| h.join())
        .unwrap_or_else(|_| Ok(vec!["thread".to_string()]))
        .unwrap_or_else(|_| vec!["panic".to_string()]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
