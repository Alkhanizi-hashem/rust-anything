//! `stream_api < script.json`: runs a script of `OutputStream` calls (the stream API of `lib/output.js` that the
//! compressor and the code generator use, without nodes) and prints the result of each query as JSON.
//! `{"options": {...} | null, "ops": [["print", "x"], ["with_block", [["print", "y"]]], ["get"], ...]}`.
//! `scripts/check-coverage/stream-api.mjs` runs the same script on Terser's `OutputStream` and compares.
use serde_json::{Value, json};
use std::io::Read;
use terser_core::output::{OutputOptions, OutputStream};

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn exec(out: &mut OutputStream, ops: &[Value], res: &mut Vec<Value>) {
    for op in ops {
        let a = op.as_array().cloned().unwrap_or_default();
        let name = a.first().and_then(Value::as_str).unwrap_or("");
        let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
        let inner = |i: usize| {
            a.get(i)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        match name {
            "print" => out.print(&s(&arg(1))),
            "space" => out.space(),
            "newline" => out.newline(),
            "indent" => out.indent(arg(1).as_bool().unwrap_or(false)),
            "comma" => out.comma(),
            "colon" => out.colon(),
            "star" => out.star(),
            "semicolon" => out.semicolon(),
            "force_semicolon" => out.force_semicolon(),
            "print_name" => out.print_name(&s(&arg(1))),
            "print_string" => {
                out.print_string(&s(&arg(1)), &s(&arg(2)), arg(3).as_bool().unwrap_or(false))
            }
            "print_template_string_chars" => out.print_template_string_chars(&s(&arg(1))),
            "with_indent" => {
                let col = if arg(1) == json!(true) {
                    out.next_indent()
                } else {
                    arg(1).as_f64().unwrap_or(0.0)
                };
                let body = inner(2);
                out.with_indent(col, |o| exec(o, &body, res));
            }
            "with_block" => {
                let body = inner(1);
                out.with_block(|o| exec(o, &body, res));
            }
            "with_parens" => {
                let body = inner(1);
                out.with_parens(|o| exec(o, &body, res));
            }
            "with_square" => {
                let body = inner(1);
                out.with_square(|o| exec(o, &body, res));
            }
            "get" => res.push(json!(out.get())),
            "indentation" => res.push(json!(out.indentation())),
            "current_width" => res.push(json!(out.current_width())),
            "should_break" => res.push(json!(out.should_break())),
            "has_parens" => res.push(json!(out.has_parens())),
            "last" => res.push(json!(out.last())),
            "line" => res.push(json!(out.line())),
            "col" => res.push(json!(out.col())),
            "pos" => res.push(json!(out.pos())),
            "next_indent" => res.push(json!(out.next_indent())),
            "to_utf8" => res.push(json!(out.to_utf8(
                &s(&arg(1)),
                arg(2).as_bool().unwrap_or(false),
                arg(3).as_bool().unwrap_or(false)
            ))),
            "encode_string" => res.push(json!(out.encode_string(&s(&arg(1)), &s(&arg(2))))),
            "option" => res.push(json!(out.option_bool(&s(&arg(1))))),
            _ => {}
        }
    }
}

fn main() {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).ok();
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let options = match v.get("options") {
        Some(Value::Null) | None => None,
        Some(o) => match OutputOptions::from_json(o) {
            Ok(o) => Some(o),
            Err(e) => {
                println!("{}", json!({ "error": e }));
                return;
            }
        },
    };
    // JSON has no NaN or Infinity: `"nums": {"indent_level": "NaN"}` sets such a number
    let mut options = options;
    if let (Some(o), Some(nums)) = (options.as_mut(), v.get("nums").and_then(Value::as_object)) {
        for (k, n) in nums {
            let x = match n.as_str() {
                Some("NaN") => f64::NAN,
                Some("Infinity") => f64::INFINITY,
                Some("-Infinity") => f64::NEG_INFINITY,
                _ => continue,
            };
            match k.as_str() {
                "indent_level" => o.indent_level = x,
                "indent_start" => o.indent_start = x,
                "width" => o.width = x,
                "max_line_len" => o.max_line_len = x,
                _ => {}
            }
        }
    }
    let mut out = match OutputStream::new(options.as_ref()) {
        Ok(o) => o,
        Err(e) => {
            println!("{}", json!({ "error": e }));
            return;
        }
    };
    let ops = v
        .get("ops")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut res = Vec::new();
    exec(&mut out, &ops, &mut res);
    res.push(json!(out.get()));
    println!("{}", json!({ "ok": res, "error_state": out.error() }));
}
