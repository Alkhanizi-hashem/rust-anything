//! Like `print_ast` (batch mode only), and `comments` may be `{"$fn": name}`: a function, one of a fixed set the
//! JavaScript side (`scripts/check-coverage/out-fuzz.mjs`, `comments-fn.mjs`) defines the same way.
//! `print_ast <ast.json> <options.json>`: prints the tree of an AST dump (`out/scripts/dump-ids.mjs`) with
//! `print_to_string`. `print_ast --batch <ast.json> <optsets.json> <result.json>` prints it once per option
//! set (the dump is loaded again each time, printing mutates the tree) and writes
//! `[{"ok": text} | {"err": message}, ...]` (text with a lone surrogate is `{"$u16": [...]}`).
//!
//! The dump keeps the identity of tokens and comment arrays (`$id`/`$ref`, `$arr`/`$aref`), which the
//! code generator relies on (`printed_comments`); `astjson::node_from_json` copies them.
use serde_json::{Value, json};
use std::collections::HashMap;
use std::rc::Rc;
use terser_core::astjson;
use terser_core::js;
use terser_core::kinds::{ALL_KINDS, Kind, Prop};
use terser_core::node::Node;
use terser_core::output::{Comments, OutputOptions, print_to_string};
use terser_core::val::{List, Token, Val};

/// Without serde_json's `preserve_order` an object's keys come back sorted (`end` before `start`), so a
/// `$ref` can be read before its definition: the definitions are collected first.
#[derive(Default)]
struct Loader<'v> {
    toks: HashMap<u64, Rc<Token>>,
    arrs: HashMap<u64, List>,
    tok_defs: HashMap<u64, &'v Value>,
    arr_defs: HashMap<u64, &'v Value>,
}

impl<'v> Loader<'v> {
    fn collect(&mut self, v: &'v Value) {
        match v {
            Value::Array(a) => a.iter().for_each(|x| self.collect(x)),
            Value::Object(o) => {
                if let Some(id) = o.get("$id").and_then(Value::as_u64) {
                    self.tok_defs.insert(id, v);
                }
                if let Some(id) = o.get("$arr").and_then(Value::as_u64) {
                    self.arr_defs.insert(id, v);
                }
                o.values().for_each(|x| self.collect(x));
            }
            _ => {}
        }
    }

    fn val(&mut self, v: &'v Value) -> Val {
        match v {
            Value::Array(a) => Val::list(a.iter().map(|x| self.val(x)).collect()),
            Value::Object(o) if o.contains_key("_") => Val::Node(self.node(v)),
            Value::Object(o) if o.contains_key("$tok") || o.contains_key("$ref") => {
                Val::Token(self.tok(v))
            }
            other => astjson::val_from_json(other),
        }
    }

    fn tok(&mut self, v: &'v Value) -> Rc<Token> {
        let mut v = v;
        if let Some(id) = v.get("$ref").and_then(Value::as_u64) {
            if let Some(t) = self.toks.get(&id) {
                return t.clone();
            }
            v = self.tok_defs.get(&id).copied().unwrap_or(v);
        }
        let Some(o) = v.as_object() else {
            return Rc::new(Token::new("", Val::Undef, 0, 0, 0, false));
        };
        // the definition of a token that a `$ref` met first (object keys come back sorted): the same token
        if let Some(t) = o
            .get("$id")
            .and_then(Value::as_u64)
            .and_then(|id| self.toks.get(&id))
        {
            return t.clone();
        }
        let mut t = Token::new(
            o.get("$tok").and_then(Value::as_str).unwrap_or(""),
            o.get("value").map_or(Val::Undef, |x| self.val(x)),
            o.get("line").and_then(Value::as_u64).unwrap_or(0) as usize,
            o.get("col").and_then(Value::as_u64).unwrap_or(0) as usize,
            o.get("pos").and_then(Value::as_u64).unwrap_or(0) as usize,
            o.get("nlb").and_then(Value::as_bool).unwrap_or(false),
        );
        t.file = o.get("file").and_then(Value::as_str).map(Rc::from);
        *t.quote.borrow_mut() = Rc::from(o.get("quote").and_then(Value::as_str).unwrap_or(""));
        t.template_end.set(
            o.get("template_end")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        );
        if let Some(Value::Bool(b)) = o.get("end") {
            t.end_of_line.set(*b);
        }
        let t = Rc::new(t);
        if let Some(id) = o.get("$id").and_then(Value::as_u64) {
            self.toks.insert(id, t.clone());
        }
        let before = o.get("comments_before").and_then(|a| self.arr(a));
        let after = o.get("comments_after").and_then(|a| self.arr(a));
        *t.comments_before.borrow_mut() = before;
        *t.comments_after.borrow_mut() = after;
        t
    }

    fn arr(&mut self, v: &'v Value) -> Option<List> {
        let mut v = v;
        if let Some(id) = v.get("$aref").and_then(Value::as_u64) {
            if let Some(l) = self.arrs.get(&id) {
                return Some(l.clone());
            }
            v = self.arr_defs.get(&id).copied()?;
        }
        let o = v.as_object()?;
        let id = o.get("$arr").and_then(Value::as_u64)?;
        if let Some(l) = self.arrs.get(&id) {
            return Some(l.clone());
        }
        let list: List = Rc::new(std::cell::RefCell::new(Vec::new()));
        self.arrs.insert(id, list.clone());
        let items: Vec<Val> = o
            .get("items")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|t| Val::Token(self.tok(t))).collect())
            .unwrap_or_default();
        *list.borrow_mut() = items;
        Some(list)
    }

    fn node(&mut self, v: &'v Value) -> Node {
        let Some(o) = v.as_object() else {
            return Node::new(Kind::Node, &[]);
        };
        let name = o.get("_").and_then(Value::as_str).unwrap_or("");
        let kind: Kind = ALL_KINDS
            .iter()
            .copied()
            .find(|k| &k.name()[4..] == name)
            .unwrap_or(Kind::Node);
        let n = Node::new(kind, &[]);
        for (k, v) in o {
            if k == "_" {
                continue;
            }
            if k == "_annotations" {
                if n.has(Prop::u_annotations) {
                    n.set(Prop::u_annotations, Val::Num(v.as_f64().unwrap_or(0.0)));
                }
            } else if let Some(p) = kind.props().iter().copied().find(|p| p.name() == k) {
                let val = match p {
                    Prop::start | Prop::end if v.is_null() => Val::Null,
                    _ => self.val(v),
                };
                n.set(p, val);
            }
        }
        n
    }
}

/// `comments: {"$fn": name}` -> the function of that name.
fn take_fn(mut o: Value) -> (Value, Option<Comments>) {
    let name = o
        .get("comments")
        .and_then(|c| c.get("$fn"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let Some(name) = name else { return (o, None) };
    if let Some(m) = o.as_object_mut() {
        m.remove("comments");
    }
    let f: terser_core::output::CommentsFn = match name.as_str() {
        "never" => Rc::new(|_, _| false),
        "always" => Rc::new(|_, _| true),
        "value_x" => Rc::new(|_, c| c.value.as_str().unwrap_or("").contains('x')),
        "block" => Rc::new(|_, c| &*c.ty == "comment2"),
        "line" => Rc::new(|_, c| &*c.ty == "comment1"),
        "nlb" => Rc::new(|_, c| c.nlb.get()),
        "stmt" => Rc::new(|n, _| n.is(Kind::Statement)),
        "call" => Rc::new(|n, _| n.is(Kind::Call) || n.is(Kind::Symbol)),
        _ => Rc::new(|_, _| false),
    };
    (o, Some(Comments::Function(f)))
}

fn load(path: &str) -> Result<Node, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    // The tree is deep: no recursion limit (feature `unbounded_depth`), a big thread stack.
    let mut de = serde_json::Deserializer::from_str(&text);
    de.disable_recursion_limit();
    let v: Value = de
        .into_iter::<Value>()
        .next()
        .ok_or_else(|| "empty dump".to_string())?
        .map_err(|e| e.to_string())?;
    let mut loader = Loader::default();
    loader.collect(&v);
    Ok(loader.node(&v))
}

fn result_json(r: Result<String, String>) -> Value {
    match r {
        Ok(s) => {
            let units = js::units(&s);
            if String::from_utf16(&units).is_ok() {
                json!({"ok": s})
            } else {
                json!({"ok": {"$u16": units}})
            }
        }
        Err(e) => json!({"err": e}),
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--batch") {
        let [_, ast, sets, out] = args.as_slice() else {
            return Err("usage: print_ast --batch ast.json optsets.json result.json".into());
        };
        let sets: Value =
            serde_json::from_str(&std::fs::read_to_string(sets).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        let mut results = Vec::new();
        for o in sets.as_array().cloned().unwrap_or_default() {
            let (o, f) = take_fn(o);
            let r = OutputOptions::from_json(&o).and_then(|mut opts| {
                if let Some(f) = f {
                    opts.comments = f;
                }
                print_to_string(&load(ast)?, &opts)
            });
            results.push(result_json(r));
        }
        std::fs::write(
            out,
            serde_json::to_string(&results).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }
    let [ast, opts] = args.as_slice() else {
        return Err("usage: print_ast ast.json options.json".into());
    };
    let o: Value = serde_json::from_str(&std::fs::read_to_string(opts).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let s = print_to_string(&load(ast)?, &OutputOptions::from_json(&o)?)?;
    use std::io::Write;
    std::io::stdout()
        .write_all(js::encode(&s).as_bytes())
        .map_err(|e| e.to_string())
}

fn main() {
    let child = std::thread::Builder::new().stack_size(1 << 30).spawn(run);
    match child.map(|h| h.join()) {
        Ok(Ok(Ok(()))) => {}
        Ok(Ok(Err(e))) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
        _ => {
            eprintln!("print_ast: the printing thread failed");
            std::process::exit(2)
        }
    }
}
