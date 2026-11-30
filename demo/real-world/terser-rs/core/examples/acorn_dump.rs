//! `cargo run --release --example acorn_dump < cases.jsonl > out.jsonl`
//!
//! Batch dump of `terser_core::acorn::parse`: each input line is
//! `{"src": "...", "module": false, "ecma": 2024, "file": "a.js", "locations": true}` and each output line
//! is the tree as JSON (what `JSON.stringify(acorn.parse(...), bigint -> null)` prints; a `RegExp`
//! value prints as `{}`), or `{"error": {"message", "pos", "loc": {"line","column"}, "raisedAt"}}`.
//! Strings are written with `\uXXXX` escapes for non-ASCII characters and lone surrogates.
use std::fmt::Write as _;
use std::io::{BufRead, Write};
use terser_core::acorn::{AllowReserved, Options, parse};
use terser_core::js;
use terser_core::jsvalue::JsValue;

fn write_str(out: &mut String, s: &str) {
    out.push('"');
    for u in js::units(s) {
        match u {
            0x22 => out.push_str("\\\""),
            0x5c => out.push_str("\\\\"),
            0x0a => out.push_str("\\n"),
            0x0d => out.push_str("\\r"),
            0x09 => out.push_str("\\t"),
            0x08 => out.push_str("\\b"),
            0x0c => out.push_str("\\f"),
            0x20..=0x7e => out.push(u as u8 as char),
            _ => {
                let _ = write!(out, "\\u{u:04x}");
            }
        }
    }
    out.push('"');
}

fn write_value(out: &mut String, v: &JsValue) {
    match v {
        JsValue::Undef | JsValue::Null => out.push_str("null"),
        JsValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        JsValue::Num(n) => {
            if n.is_finite() {
                out.push_str(&terser_core::jsnum::number_to_string(*n));
            } else {
                out.push_str("null");
            }
        }
        JsValue::Str(s) => write_str(out, s),
        JsValue::Arr(a) => {
            out.push('[');
            for (i, x) in a.borrow().iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(out, x);
            }
            out.push(']');
        }
        JsValue::Obj(o) => {
            out.push('{');
            for (i, (k, x)) in o.borrow().entries().iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_str(out, k);
                out.push(':');
                write_value(out, x);
            }
            out.push('}');
        }
        JsValue::Regex(_) => out.push_str("{}"),
        _ => out.push_str("null"),
    }
}

fn main() {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut w = std::io::BufWriter::new(stdout.lock());
    let mut line = String::new();
    let mut input = stdin.lock();
    loop {
        line.clear();
        if input.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let case = match terser_core::jsvalue::json_parse(&line) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("bad case line: {e}");
                continue;
            }
        };
        let get = |k: &str| case.get_prop(k).unwrap_or(JsValue::Undef);
        let src = match get("src") {
            JsValue::Str(s) => s.to_string(),
            _ => String::new(),
        };
        let mut opts = Options {
            module: get("module").truthy(),
            ecma_version: match get("ecma") {
                JsValue::Num(n) => n as u32,
                _ => 2024,
            },
            locations: !matches!(get("locations"), JsValue::Bool(false)),
            ranges: get("ranges").truthy(),
            preserve_parens: get("preserveParens").truthy(),
            allow_return_outside_function: get("allowReturnOutsideFunction").truthy(),
            allow_import_export_everywhere: get("allowImportExportEverywhere").truthy(),
            allow_await_outside_function: get("allowAwaitOutsideFunction").truthy(),
            allow_super_outside_method: get("allowSuperOutsideMethod").truthy(),
            allow_reserved: match get("allowReserved") {
                JsValue::Bool(true) => Some(AllowReserved::True),
                JsValue::Bool(false) => Some(AllowReserved::False),
                JsValue::Str(s) if &*s == "never" => Some(AllowReserved::Never),
                _ => None,
            },
            allow_hash_bang: match get("allowHashBang") {
                JsValue::Bool(b) => Some(b),
                _ => None,
            },
            check_private_fields: !matches!(get("checkPrivateFields"), JsValue::Bool(false)),
            ..Options::default()
        };
        if let JsValue::Str(f) = get("file") {
            opts.source_file = Some(f.to_string());
        }
        let mut out = String::new();
        // run on a big stack: deeply nested inputs recurse
        let result = std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn(move || {
                let r = parse(&src, &opts);
                match r {
                    Ok(v) => {
                        let mut out = String::new();
                        write_value(&mut out, &v);
                        out
                    }
                    Err(e) => {
                        let mut out = String::from("{\"error\":{\"message\":");
                        write_str(&mut out, &e.message);
                        let _ = write!(
                            out,
                            ",\"pos\":{},\"loc\":{{\"line\":{},\"column\":{}}},\"raisedAt\":{}}}}}",
                            e.pos, e.line, e.column, e.raised_at
                        );
                        out
                    }
                }
            })
            .and_then(|h| h.join().map_err(|_| std::io::Error::other("panic")));
        match result {
            Ok(s) => out.push_str(&s),
            Err(_) => out.push_str("{\"panic\":true}"),
        }
        let _ = writeln!(w, "{out}");
    }
}
