//! `jsregex_diff < cases.jsonl`: runs the `comments: /re/` matcher (`jsregex::JsRegex`) on
//! `{"s": [pattern units], "f": flags, "inputs": [[units], ...]}` lines (strings as arrays of UTF-16
//! code units) and prints `{"err": message}` when the constructor fails, else `{"t": [bool, ...]}`:
//! `test` called once per input in order on one RegExp object, so `g` and `y` keep `lastIndex` as in
//! JavaScript. The JavaScript side is `scripts/check-coverage/jsregex/expected.mjs`.
use std::io::{Read, Write};
use terser_core::js;
use terser_core::jsregex::JsRegex;

fn units(v: &serde_json::Value) -> Vec<u16> {
    v.as_array()
        .map(|a| a.iter().map(|x| x.as_u64().unwrap_or(0) as u16).collect())
        .unwrap_or_default()
}

fn main() {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let out = std::io::stdout();
    let mut out = out.lock();
    for line in input.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let src = js::from_units(&units(&v["s"]));
        let flags = v["f"].as_str().unwrap_or("");
        let j = match JsRegex::new(&src, flags) {
            Err(e) => serde_json::json!({ "err": e }),
            Ok(re) => {
                let t: Vec<bool> = v["inputs"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|i| re.test(&js::from_units(&units(i))))
                            .collect()
                    })
                    .unwrap_or_default();
                serde_json::json!({ "t": t })
            }
        };
        let _ = writeln!(out, "{j}");
    }
}
