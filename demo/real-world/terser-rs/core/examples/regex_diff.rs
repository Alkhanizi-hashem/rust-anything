//! `regex_diff < cases.jsonl`: runs the `js_regex` engine on `{"s": [pattern units], "f": flags,
//! "i": [input units], "st": start}` lines (strings as arrays of UTF-16 code units, so that lone
//! surrogates survive JSON) and prints one line per case: `{"r": "invalid" | "unsupported" | "limit" |
//! "none" | "match", "msg": V8-style syntax error text, "caps": [[start, end] | null, ...]}`. A `y` flag matches only at `st`, any other
//! flags search from `st`, as `RegExp.prototype.exec` does with `lastIndex = st`. The JavaScript side
//! is `scripts/check-coverage/regex/expected.mjs`.
use std::io::{Read, Write};
use terser_core::js;
use terser_core::js_regex::{Regex, RegexError};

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
        let inp = units(&v["i"]);
        let st = v["st"].as_u64().unwrap_or(0) as usize;
        let j = match Regex::compile(&src, flags) {
            Err(f) if f.kind == RegexError::Invalid => {
                serde_json::json!({ "r": "invalid", "msg": f.message })
            }
            Err(_) => serde_json::json!({ "r": "unsupported" }),
            Ok(mut re) => {
                // REGEX_DEPTH=n: the nesting depth allowed (to measure the stack a level takes)
                if let Some(d) = std::env::var("REGEX_DEPTH")
                    .ok()
                    .and_then(|d| d.parse().ok())
                {
                    re.set_limits(usize::MAX, d);
                }
                let m = if flags.contains('y') {
                    re.match_at(&inp, st)
                } else {
                    re.find(&inp, st)
                };
                if re.limit_hit() {
                    serde_json::json!({ "r": "limit" })
                } else if let Some(m) = m {
                    let caps: Vec<_> = m
                        .caps
                        .iter()
                        .map(|c| match c {
                            Some((a, b)) => serde_json::json!([a, b]),
                            None => serde_json::Value::Null,
                        })
                        .collect();
                    serde_json::json!({ "r": "match", "caps": caps })
                } else {
                    serde_json::json!({ "r": "none" })
                }
            }
        };
        let _ = writeln!(out, "{j}");
    }
}
