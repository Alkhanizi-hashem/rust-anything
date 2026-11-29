//! `cargo run --release --example helpers_check <cases.jsonl>`: the small pure helpers that have a
//! JavaScript counterpart, against the answers `scripts/check-coverage/scope/js/helpers.mjs` got from
//! Node and Terser (number printing, UTF-16 strings, `Map`, `mergeSort`, `regexp_source_fix`,
//! the surrogate helpers of unicode.js, truthiness).
//! `cargo run --release --example helpers_check -- --unicode-out` prints, per code point, the answers of
//! `unicode_out.rs` for `scripts/check-coverage/scope/js/unicode-out.mjs` to compare.
use serde_json::Value;
use std::collections::BTreeMap;
use std::rc::Rc;
use terser_core::js;
use terser_core::jsnum::{integer_to_hex_string, number_to_string};
use terser_core::scope::{OMap, merge_sort};
use terser_core::unicode;
use terser_core::unicode_out as uo;
use terser_core::utils::{regexp_source_fix, sort_regexp_flags};
use terser_core::{Kind, Node, Val};

fn units_of(v: &Value) -> Vec<u16> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_u64())
                .map(|x| x as u16)
                .collect()
        })
        .unwrap_or_default()
}
fn bits(v: &Value) -> f64 {
    f64::from_bits(u64::from_str_radix(v.as_str().unwrap_or("0"), 16).unwrap_or(0))
}
fn opt_u(v: Option<u16>) -> Value {
    v.map_or(Value::Null, |u| Value::from(u as u64))
}

fn unicode_out() {
    let mut out = String::new();
    for cp in 0u32..=0x10FFFF {
        let Some(ch) = char::from_u32(cp) else {
            continue;
        };
        let mut d = 0u32;
        for (i, b) in [
            uo::is_identifier_start(ch),
            uo::is_identifier_char(ch),
            uo::is_identifier_start_broad(ch),
            uo::is_identifier_char_broad(ch),
            uo::is_unicode_id_start(ch),
            uo::is_unicode_id_continue(ch),
        ]
        .into_iter()
        .enumerate()
        {
            if b {
                d |= 1 << i;
            }
        }
        out.push(char::from_digit(d & 15, 16).unwrap_or('0'));
        out.push(char::from_digit(d >> 4, 16).unwrap_or('0'));
        let s = ch.to_string();
        let w = format!("a{ch}a");
        let mut e = 0u32;
        for (i, b) in [
            uo::is_identifier_string(&s, false),
            uo::is_identifier_string(&s, true),
            uo::is_identifier_string(&w, false),
            uo::is_identifier_string(&w, true),
            uo::is_basic_identifier_string(&s),
            uo::is_surrogate_pair_head(cp),
            uo::is_surrogate_pair_tail(cp),
        ]
        .into_iter()
        .enumerate()
        {
            if b {
                e |= 1 << i;
            }
        }
        out.push(char::from_digit(e & 15, 16).unwrap_or('0'));
        out.push(char::from_digit(e >> 4, 16).unwrap_or('0'));
    }
    println!("{out}");
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--unicode-out") {
        unicode_out();
        return;
    }
    let path = std::env::args().nth(1).unwrap_or_default();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let (counts, mismatches) = check(&text);
    for m in &mismatches {
        eprintln!("{m}");
    }
    let mut bad = 0;
    for (k, (n, b)) in &counts {
        println!("{k}: {n} compared, {b} different");
        bad += b;
    }
    println!("total different: {bad}");
    if bad > 0 {
        std::process::exit(1);
    }
}

/// Runs the cases (one JSON array per line, see `helpers.mjs`): the number of checks and differences per
/// kind of check, and the first mismatches.
pub fn check(text: &str) -> (BTreeMap<String, (usize, usize)>, Vec<String>) {
    let mut counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut shown = Vec::new();
    for line in text.lines() {
        let Ok(Value::Array(c)) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let op = c[0].as_str().unwrap_or("").to_string();
        // each case gives a list of (what, got, want)
        let mut checks: Vec<(String, String, String)> = Vec::new();
        let mut add =
            |what: &str, got: String, want: String| checks.push((what.to_string(), got, want));
        match op.as_str() {
            "num" => add(
                "number_to_string",
                number_to_string(bits(&c[1])),
                c[2].as_str().unwrap_or("").to_string(),
            ),
            "hex" => add(
                "integer_to_hex_string",
                integer_to_hex_string(bits(&c[1])),
                c[2].as_str().unwrap_or("").to_string(),
            ),
            "str" => {
                let us = units_of(&c[1]);
                let s = js::from_units(&us);
                add("units", format!("{:?}", js::units(&s)), format!("{us:?}"));
                add(
                    "length",
                    js::length(&s).to_string(),
                    c[2].as_u64().unwrap_or(0).to_string(),
                );
                if let Some(codes) = c[3].as_array() {
                    for (i, w) in codes.iter().enumerate() {
                        add(
                            "char_code_at",
                            format!("{:?}", js::char_code_at(&s, i)),
                            format!("{:?}", w.as_u64().map(|x| x as u16)),
                        );
                    }
                    add(
                        "char_code_at past the end",
                        format!("{:?}", js::char_code_at(&s, codes.len())),
                        "None".into(),
                    );
                }
                let enc = js::encode(&s);
                let enc_units: Vec<u16> = enc.encode_utf16().collect();
                add(
                    "encode",
                    format!("{enc_units:?}"),
                    format!("{:?}", units_of(&c[4])),
                );
                let _ = opt_u(None);
            }
            "slice" => {
                let s = js::from_units(&units_of(&c[1]));
                let (a, b) = (
                    c[2].as_u64().unwrap_or(0) as usize,
                    c[3].as_u64().unwrap_or(0) as usize,
                );
                let got = js::slice(&s, a, b);
                add(
                    "slice",
                    format!("{:?}", js::units(&got)),
                    format!("{:?}", units_of(&c[4])),
                );
            }
            "fullchar" => {
                let s = js::from_units(&units_of(&c[1]));
                let p = c[2].as_u64().unwrap_or(0) as usize;
                add(
                    "get_full_char",
                    format!("{:?}", js::units(&unicode::get_full_char(&s, p))),
                    format!("{:?}", units_of(&c[3])),
                );
                if !c[4].is_null() {
                    add(
                        "get_full_char_code",
                        format!("{:?}", unicode::get_full_char_code(&s, p)),
                        format!("{:?}", c[4].as_u64().map(|x| x as u32)),
                    );
                }
            }
            "fullen" => {
                let s = js::from_units(&units_of(&c[1]));
                add(
                    "get_full_char_length",
                    unicode::get_full_char_length(&s).to_string(),
                    c[2].as_u64().unwrap_or(0).to_string(),
                );
                add(
                    "is_basic_identifier_string",
                    unicode::is_basic_identifier_string(&s).to_string(),
                    c[3].as_bool().unwrap_or(false).to_string(),
                );
                add(
                    "unicode_out::is_basic_identifier_string",
                    uo::is_basic_identifier_string(&s).to_string(),
                    c[3].as_bool().unwrap_or(false).to_string(),
                );
            }
            "regexfix" => {
                let s = js::from_units(&units_of(&c[1]));
                add(
                    "regexp_source_fix",
                    format!("{:?}", js::units(&regexp_source_fix(&s))),
                    format!("{:?}", units_of(&c[2])),
                );
            }
            "flags" => add(
                "sort_regexp_flags",
                sort_regexp_flags(c[1].as_str().unwrap_or("")),
                c[2].as_str().unwrap_or("").to_string(),
            ),
            "fromcode" => {
                let code = c[1].as_u64().unwrap_or(0) as u32;
                add(
                    "from_char_code",
                    format!("{:?}", js::units(&unicode::from_char_code(code))),
                    format!("{:?}", units_of(&c[2])),
                );
                add(
                    "from_char_code_units",
                    format!("{:?}", unicode::from_char_code_units(code)),
                    format!("{:?}", units_of(&c[2])),
                );
                add(
                    "char_units",
                    format!("{:?}", unicode::char_units(code)),
                    format!("{:?}", units_of(&c[2])),
                );
            }
            "surr" => {
                let code = c[1].as_u64().unwrap_or(0) as u32;
                add(
                    "is_surrogate_pair_head",
                    unicode::is_surrogate_pair_head(code).to_string(),
                    c[2].as_bool().unwrap_or(false).to_string(),
                );
                add(
                    "is_surrogate_pair_tail",
                    unicode::is_surrogate_pair_tail(code).to_string(),
                    c[3].as_bool().unwrap_or(false).to_string(),
                );
            }
            "omap" => {
                let mut m: OMap<i64> = OMap::new();
                let mut got = Vec::new();
                for op in c[1].as_array().into_iter().flatten() {
                    let key = op[1].as_str().unwrap_or("");
                    let v = op[2].as_i64().unwrap_or(0);
                    got.push(match op[0].as_str().unwrap_or("") {
                        "set" => {
                            m.set(key, v);
                            Value::Null
                        }
                        "get" => m.get(key).map_or(Value::Null, |x| Value::from(*x)),
                        "has" => Value::Bool(m.has(key)),
                        "delete" => Value::Bool(m.delete(key)),
                        "clear" => {
                            m.clear();
                            Value::Null
                        }
                        "empty" => Value::Bool(m.is_empty()),
                        "bump" => {
                            if let Some(x) = m.get_mut(key) {
                                *x += 100;
                            }
                            Value::Null
                        }
                        _ => Value::from(m.len() as u64),
                    });
                }
                add(
                    "omap results",
                    Value::Array(got).to_string(),
                    c[2].to_string(),
                );
                let entries: Vec<Value> = m
                    .iter()
                    .map(|(k, v)| Value::Array(vec![Value::from(&**k), Value::from(*v)]))
                    .collect();
                add(
                    "omap entries",
                    Value::Array(entries).to_string(),
                    c[3].to_string(),
                );
                let keys: Vec<String> = m.keys().map(|k| k.to_string()).collect();
                let want_keys: Vec<String> = c[3]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|e| e[0].as_str().unwrap_or("").to_string())
                    .collect();
                add("omap keys", format!("{keys:?}"), format!("{want_keys:?}"));
                let vals: Vec<i64> = m.values().copied().collect();
                let want_vals: Vec<i64> = c[3]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|e| e[1].as_i64().unwrap_or(0))
                    .collect();
                add("omap values", format!("{vals:?}"), format!("{want_vals:?}"));
            }
            "ms" | "msd" => {
                let arr: Vec<(i64, i64)> = c[1]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|e| (e[0].as_i64().unwrap_or(0), e[1].as_i64().unwrap_or(0)))
                    .collect();
                let desc = op == "msd";
                let sorted = merge_sort(&arr, &|a, b| {
                    if desc {
                        (b.0 - a.0) as f64
                    } else {
                        (a.0 - b.0) as f64
                    }
                });
                let ids: Vec<i64> = sorted.iter().map(|x| x.1).collect();
                let want: Vec<i64> = c[2]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_i64)
                    .collect();
                add("merge_sort", format!("{ids:?}"), format!("{want:?}"));
            }
            "truthy" => {
                let name = c[1].as_str().unwrap_or("");
                let want = c[2].as_bool().unwrap_or(false);
                let v = match name {
                    "undef" => Val::Undef,
                    "null" => Val::Null,
                    "true" => Val::from(true),
                    "false" => Val::from(false),
                    "list" => Val::list(vec![]),
                    "node" => Val::Node(Node::new(Kind::This, &[])),
                    "regex" => Val::Regex(Rc::new((Rc::from("a"), Rc::from("g")))),
                    other => match other.split_once(':') {
                        Some(("num", n)) => Val::from(match n {
                            "NaN" => f64::NAN,
                            "-0" => -0.0,
                            x => x.parse::<f64>().unwrap_or(0.0),
                        }),
                        Some(("str", s)) => Val::from(s),
                        _ => Val::Undef,
                    },
                };
                add("truthy", v.truthy().to_string(), want.to_string());
                add("as_bool", v.as_bool().to_string(), want.to_string());
            }
            _ => {}
        }
        for (what, got, want) in checks {
            let e = counts.entry(format!("{op}/{what}")).or_default();
            e.0 += 1;
            if got != want {
                e.1 += 1;
                if shown.len() < 25 {
                    shown.push(format!(
                        "MISMATCH {op}/{what}: rust {got} js {want} (case {})",
                        &line[..line.len().min(160)]
                    ));
                }
            }
        }
    }
    (counts, shown)
}
