//! Like `dump_ast`, with `--toplevel-from FILE`: FILE is parsed first (filename `FILE`) and its tree is the
//! `toplevel` option of the parse of stdin (parse.js merges the bodies), and the error carries `filename`.
//! `cargo run --release --example dump_ast_ext -- [--module] [--expression] [--strict] [--bare-returns]
//! [--no-html5-comments] [--no-shebang] [--filename NAME] < file.js`
//!
//! Prints the tree of `terser_core::parse::parse` as the JSON of `astjson::node_to_json` (without the scope-analysis links, plus the
//! `_annotations` the shared writer cannot see), or `{"error": {"message","line","col","pos"}}`.
#![allow(clippy::collapsible_if)]
use serde_json::{Map, Value, json};
use std::io::Read;
use terser_core::astjson::{token_to_json, val_to_json};
use terser_core::kinds::Prop;
use terser_core::node::Node;
use terser_core::parse::{ParseOptions, parse};
use terser_core::val::Val;

/// Properties the JavaScript dump leaves out (`SKIP` in scripts/dump-ast.mjs): scope-analysis
/// fields and the links (`thedef`, `references`) that make a label's tree cyclic.
fn skipped(p: Prop) -> bool {
    matches!(
        p,
        Prop::scope
            | Prop::parent_scope
            | Prop::thedef
            | Prop::variables
            | Prop::globals
            | Prop::enclosed
            | Prop::references
            | Prop::block_scope
            | Prop::uses_arguments
            | Prop::uses_eval
            | Prop::uses_with
            | Prop::cname
            | Prop::screwy_argnames_scope
    )
}

/// `astjson::node_to_json` with the dump's skipped properties, and `_annotations` for the classes
/// that do not declare it (Terser sets it on the fly on strings, property accesses, methods...).
fn nj(n: &Node) -> Value {
    let mut o = Map::new();
    o.insert("_".into(), json!(&n.kind().name()[4..]));
    for p in n.kind().props() {
        if skipped(*p) {
            continue;
        }
        let v = n.get(*p);
        match p {
            Prop::start | Prop::end => {
                o.insert(
                    p.name().into(),
                    match v {
                        Val::Token(t) => token_to_json(&t),
                        _ => Value::Null,
                    },
                );
            }
            Prop::u_annotations => {
                if let Val::Num(a) = v {
                    if a != 0.0 {
                        o.insert("_annotations".into(), json!(a as u64));
                    }
                }
            }
            _ if v.is_undef() => {}
            _ => {
                o.insert(p.name().into(), vj(&v));
            }
        }
    }
    if !n.has(Prop::u_annotations) {
        if let Val::Num(a) = n.x("_annotations") {
            if a != 0.0 {
                o.insert("_annotations".into(), json!(a as u64));
            }
        }
    }
    Value::Object(o)
}

fn vj(v: &Val) -> Value {
    match v {
        Val::Node(n) => nj(n),
        Val::List(l) => Value::Array(l.borrow().iter().map(vj).collect()),
        other => val_to_json(other),
    }
}

/// Decodes UTF-8 where a lone surrogate may be written as its 3-byte form (WTF-8), the way a
/// JavaScript string with a lone surrogate is passed in; the result keeps lone surrogates as
/// `js::from_units` does.
fn wtf8_to_string(b: &[u8]) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let (cp, n) = if c < 0x80 {
            (c as u32, 1)
        } else if c >= 0xf0 && i + 3 < b.len() {
            (
                (((c & 7) as u32) << 18)
                    | (((b[i + 1] & 63) as u32) << 12)
                    | (((b[i + 2] & 63) as u32) << 6)
                    | (b[i + 3] & 63) as u32,
                4,
            )
        } else if c >= 0xe0 && i + 2 < b.len() {
            (
                (((c & 15) as u32) << 12)
                    | (((b[i + 1] & 63) as u32) << 6)
                    | (b[i + 2] & 63) as u32,
                3,
            )
        } else if c >= 0xc0 && i + 1 < b.len() {
            ((((c & 31) as u32) << 6) | (b[i + 1] & 63) as u32, 2)
        } else {
            (0xfffd, 1)
        };
        i += n;
        if cp >= 0x10000 {
            let c = cp - 0x10000;
            units.push((0xd800 + (c >> 10)) as u16);
            units.push((0xdc00 + (c & 0x3ff)) as u16);
        } else {
            units.push(cp as u16);
        }
    }
    terser_core::js::from_units(&units)
}

fn run() {
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes).ok();
    let text = wtf8_to_string(&bytes);
    let mut opts = ParseOptions::default();
    let mut args = std::env::args().skip(1);
    let mut from: Option<String> = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--module" => opts.module = true,
            "--expression" => opts.expression = true,
            "--strict" => opts.strict = true,
            "--bare-returns" => opts.bare_returns = true,
            "--no-html5-comments" => opts.html5_comments = false,
            "--no-shebang" => opts.shebang = false,
            "--filename" => opts.filename = args.next(),
            "--toplevel-from" => from = args.next(),
            _ => {}
        }
    }
    if let Some(f) = from {
        let src = std::fs::read(&f).unwrap_or_default();
        let first = ParseOptions {
            filename: Some(f.clone()),
            toplevel: None,
            ..opts.clone()
        };
        match parse(&wtf8_to_string(&src), &first) {
            Ok(t) => opts.toplevel = Some(t),
            Err(e) => {
                println!("{}", json!({ "error": { "first": e.message } }));
                return;
            }
        }
    }
    match parse(&text, &opts) {
        Ok(ast) => {
            println!("{}", nj(&ast));
        }
        Err(e) => {
            let mut m = Map::new();
            if e.message.starts_with("TypeError: ")
                || e.message.starts_with("RangeError: ")
                || e.message.starts_with("InternalError: ")
            {
                m.insert("message".into(), val_to_json(&Val::from(e.message.clone())));
                m.insert("internal".into(), json!(true));
            } else {
                m.insert("message".into(), val_to_json(&Val::from(e.message.clone())));
                m.insert("line".into(), json!(e.line));
                m.insert("col".into(), json!(e.col));
                m.insert("pos".into(), json!(e.pos));
                m.insert("filename".into(), json!(e.filename));
            }
            println!("{}", json!({ "error": Value::Object(m) }));
        }
    }
}

fn main() {
    // deep inputs need more stack than a default thread has
    let h = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(run)
        .expect("thread");
    let _ = h.join();
}
