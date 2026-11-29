//! `cargo run --release --example misc_check <workdir>`: walk order, `walk`/`walk_parent`, the
//! TreeWalker helpers, transforms, clone and `equivalent_to`, on the AST dumps of `<workdir>`;
//! writes `<id>.<flavor>.rsmisc.json` for `js/compare.mjs` to compare with `.jsmisc.json`.
#![allow(clippy::mutable_key_type)]
use serde_json::{Value, json};
use std::collections::HashMap;
use std::rc::Rc;
use terser_core::astjson::node_to_json;
use terser_core::astload::node_from_json_annotated as node_from_json;
use terser_core::equivalent_to::equivalent_to;
use terser_core::scope::*;
use terser_core::transform::{Out, TreeTransformer, ast_clone, ast_clone_in, make_node};
use terser_core::walk::*;
use terser_core::{Kind, Node, Prop, Val};

fn ty(n: &Node) -> &'static str {
    &n.kind().name()[4..]
}
fn ty_opt(n: Option<Node>) -> Value {
    n.map_or(Value::Null, |n| json!(ty(&n)))
}

fn walk_nodes(top: &Node) -> Vec<Node> {
    let mut tw = TreeWalker::new(Vec::<Node>::new(), |tw, n, _d| {
        tw.user.push(n.clone());
        Ret::Continue
    });
    top.walk(&mut tw);
    tw.user
}

fn idx_of(idx: &HashMap<Node, usize>, n: &Node) -> Value {
    idx.get(n).map_or(json!("x"), |i| json!(i))
}

/// The dump of a tree that has scope data: `dump-ast.mjs` skips these properties, and they make cycles.
fn dump_without_scope(top: &Node) -> Value {
    use Prop::*;
    for n in walk_nodes(top) {
        for p in [
            scope,
            parent_scope,
            thedef,
            variables,
            globals,
            enclosed,
            references,
            block_scope,
            uses_arguments,
            uses_eval,
            uses_with,
            cname,
            screwy_argnames_scope,
        ] {
            if n.has(p) {
                n.set(p, Val::Undef);
            }
        }
    }
    node_to_json(top)
}

pub fn run(ast: &Value) -> Value {
    let mut res = serde_json::Map::new();
    let tree = node_from_json(ast);
    let nodes = walk_nodes(&tree);
    let idx: HashMap<Node, usize> = nodes
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, n)| (n, i))
        .collect();
    res.insert(
        "walk".into(),
        json!(nodes.iter().map(|n| ty(n)).collect::<Vec<_>>()),
    );
    let mut w2 = Vec::new();
    walk(&tree, |n, _| {
        w2.push(ty(n));
        Ret::Continue
    });
    res.insert("walk_it".into(), json!(w2));
    let mut w3 = Vec::new();
    walk(&tree, |n, _| {
        w3.push(ty(n));
        Ret::from(n.is(Kind::Lambda))
    });
    res.insert("walk_skip".into(), json!(w3));
    let mut wp = Vec::new();
    walk_parent(
        &tree,
        |n, info| {
            wp.push(json!([
                ty(n),
                ty_opt(info.parent(0)),
                ty_opt(info.parent(1)),
                info.parent(-1).is_some_and(|c| c.same(n))
            ]));
            Ret::Continue
        },
        None,
    );
    res.insert("walk_parent".into(), Value::Array(wp));
    let mut wp2 = Vec::new();
    walk_parent(
        &tree,
        |_n, info| {
            wp2.push(ty_opt(info.parent(2)));
            Ret::from(false).max_abort(wp2.len() > 500)
        },
        None,
    );
    res.insert("walk_parent_abort".into(), Value::Array(wp2));

    // TreeWalker helpers
    SymbolDef::reset_ids();
    let scoped = tree
        .figure_out_scope(&ScopeOptions::default(), None, None)
        .is_ok();
    struct St<'a> {
        info: Vec<Value>,
        idx: &'a HashMap<Node, usize>,
        nodes: &'a [Node],
        scoped: bool,
    }
    let mut tw = TreeWalker::new(
        St {
            info: Vec::new(),
            idx: &idx,
            nodes: &nodes,
            scoped,
        },
        |tw, node, _d| {
            let fp = tw.find_parent(Kind::Scope);
            let fs = if tw.user.scoped {
                tw.find_scope()
            } else {
                None
            };
            let lt = if node.is(Kind::LoopControl) {
                tw.loopcontrol_target(node)
            } else {
                None
            };
            let fs_v = match fs {
                Some(s) => match tw.user.idx.get(&s) {
                    Some(i) => json!(i),
                    None => {
                        let pos =
                            tw.user.nodes.iter().position(|n| {
                                n.node(Prop::block_scope).is_some_and(|b| b.same(&s))
                            });
                        json!(format!("bs:{}", pos.map_or(-1, |p| p as i64)))
                    }
                },
                None => json!(-1),
            };
            let v = json!([
                ty_opt(tw.parent(0)),
                ty_opt(tw.parent(1)),
                fp.map_or(json!(-1), |n| idx_of(tw.user.idx, &n)),
                fs_v,
                tw.is_within_loop(),
                i32::from(tw.has_directive("use strict").truthy()),
                lt.map_or(json!(-1), |n| idx_of(tw.user.idx, &n)),
                tw.self_node().is_some_and(|s| s.same(node)),
                tw.ws().stack.len()
            ]);
            tw.user.info.push(v);
            Ret::Continue
        },
    );
    tree.walk(&mut tw);
    res.insert("tw".into(), Value::Array(tw.user.info));

    let mut syms = Vec::new();
    for n in &nodes {
        let ids = |l: Vec<Node>| l.iter().map(|s| idx_of(&idx, s)).collect::<Vec<_>>();
        if n.is(Kind::Lambda) {
            let mut e = vec![json!("args")];
            e.extend(ids(args_as_names(n)));
            e.extend([
                json!("len"),
                json!(length_property(n)),
                json!("braceless"),
                json!(is_braceless(n)),
            ]);
            syms.push(Value::Array(e));
        }
        if n.is(Kind::Destructuring) {
            let mut e = vec![json!("all")];
            e.extend(ids(all_symbols(n)));
            syms.push(Value::Array(e));
        }
        if n.is(Kind::VarDefLike) {
            let mut e = vec![json!("decl")];
            e.extend(ids(declarations_as_names(n)));
            syms.push(Value::Array(e));
        }
        if n.is(Kind::Class) {
            let mut e = vec![json!("selfref"), json!(is_self_referential(n))];
            let mut t = TreeWalker::new(Vec::<&'static str>::new(), |tw, x, _d| {
                tw.user.push(ty(x));
                Ret::Continue
            });
            visit_nondeferred_class_parts(n, &mut t);
            visit_deferred_class_parts(n, &mut t);
            e.extend(t.user.into_iter().map(|s| json!(s)));
            syms.push(Value::Array(e));
        }
    }
    res.insert("syms".into(), Value::Array(syms));

    // transforms
    let mut id_tw = TreeTransformer::plain(());
    res.insert(
        "identity".into(),
        node_to_json(&transform_root(&node_from_json(ast), &mut id_tw)),
    );
    let mut num_tw = TreeTransformer::with_before((), |_tw, node, _l| {
        if node.is(Kind::Number) {
            let v = node.get(Prop::value).as_num().unwrap_or(f64::NAN);
            return Some(Out::Node(make_node(
                Kind::Number,
                Some(node),
                &[(Prop::value, Val::Num(v + 1.0))],
            )));
        }
        None
    });
    res.insert(
        "numbers".into(),
        node_to_json(&transform_root(&node_from_json(ast), &mut num_tw)),
    );
    let mut ss_tw = TreeTransformer::with_before_after(
        (),
        |tw, node, _l| {
            let in_list = tw.parent(0).is_some_and(|p| p.is(Kind::Block));
            if in_list && node.is(Kind::EmptyStatement) {
                return Some(Out::Skip);
            }
            if in_list && node.is(Kind::Debugger) {
                return Some(Out::Splice(vec![node.clone(), node.clone()]));
            }
            None
        },
        |_tw, node, _l| {
            if node.is(Kind::Number) && node.get(Prop::value).as_num() == Some(0.0) {
                return Some(Out::Node(make_node(
                    Kind::UnaryPrefix,
                    Some(node),
                    &[
                        (Prop::operator, Val::str("void")),
                        (Prop::expression, Val::Node(node.clone())),
                    ],
                )));
            }
            None
        },
    );
    res.insert(
        "skipsplice".into(),
        node_to_json(&transform_root(&node_from_json(ast), &mut ss_tw)),
    );

    // clone
    let t2 = node_from_json(ast);
    let c1 = ast_clone(&t2, true);
    res.insert("clone_deep".into(), dump_without_scope(&c1));
    res.insert(
        "clone_shallow".into(),
        dump_without_scope(&ast_clone(&t2, false)),
    );
    let body_ptr_eq = |a: &Node, b: &Node| match (a.get(Prop::body), b.get(Prop::body)) {
        (Val::List(x), Val::List(y)) => Rc::ptr_eq(&x, &y),
        _ => false,
    };
    let first_same = match (t2.nodes(Prop::body).first(), c1.nodes(Prop::body).first()) {
        (Some(a), Some(b)) => a.same(b),
        _ => false,
    };
    res.insert(
        "clone_shares".into(),
        json!(!c1.same(&t2) && !body_ptr_eq(&c1, &t2) && !first_same),
    );

    // equivalent_to
    let eq = |a: &Node, b: &Node| match equivalent_to(a, b) {
        Ok(b) => json!(b),
        Err(e) => json!(format!("err:{e}")),
    };
    let t3 = node_from_json(ast);
    let t4 = node_from_json(ast);
    let one = Node::new(
        Kind::Toplevel,
        &[(
            Prop::body,
            Val::nodes([Node::new(
                Kind::SimpleStatement,
                &[(
                    Prop::body,
                    Val::Node(Node::new(Kind::Number, &[(Prop::value, Val::Num(1.0))])),
                )],
            )]),
        )],
    );
    res.insert(
        "eq".into(),
        json!([
            eq(&t3, &t3),
            eq(&t3, &t4),
            eq(&t3, &ast_clone(&t3, true)),
            eq(&t3, &one)
        ]),
    );

    // clone with scope
    let t5 = node_from_json(ast);
    SymbolDef::reset_ids();
    let mut cl = Vec::new();
    match t5.figure_out_scope(&ScopeOptions::default(), None, None) {
        Err(e) => {
            let m = match e {
                JsError::Error(m) | JsError::TypeError(m) => m,
                JsError::Parse { message, .. } => message,
            };
            cl.push(json!(format!("err:{m}")));
        }
        Ok(()) => {
            let mut n = 0;
            for node in walk_nodes(&t5) {
                if node.is(Kind::Lambda) && !node.same(&t5) && n < 3 {
                    n += 1;
                    let c = ast_clone_in(&node, true, Some(&t5));
                    let keys = |x: &Node| {
                        x.variables()
                            .map_or(vec![], |v| v.borrow().keys().map(|k| json!(&**k)).collect())
                    };
                    let vars = keys(&c);
                    let enclosed = c.enclosed().map_or(vec![], |e| {
                        e.borrow()
                            .iter()
                            .map(|d| json!(&*d.borrow().name))
                            .collect::<Vec<_>>()
                    });
                    let parent = ty_opt(c.parent_scope());
                    cl.push(json!({
                        "ast": dump_without_scope(&c),
                        "vars": vars,
                        "enclosed": enclosed,
                        "parent": parent,
                    }));
                    let c0 = ast_clone(&node, false);
                    let same_vars = match (c0.variables(), node.variables()) {
                        (Some(a), Some(b)) => {
                            !Rc::ptr_eq(&a, &b) && a.borrow().len() == b.borrow().len()
                        }
                        _ => false,
                    };
                    cl.push(json!({
                        "vars": keys(&c0), "same_vars": same_vars,
                        "enclosed": c0.enclosed().map_or(0, |e| e.borrow().len()),
                    }));
                }
            }
        }
    }
    res.insert("clone_scope".into(), Value::Array(cl));
    Value::Object(res)
}

fn transform_root<S>(ast: &Node, tw: &mut TreeTransformer<'_, S>) -> Node {
    match ast.transform(tw) {
        Out::Node(n) => n,
        _ => ast.clone(),
    }
}

trait MaxAbort {
    fn max_abort(self, abort: bool) -> Ret;
}
impl MaxAbort for Ret {
    fn max_abort(self, abort: bool) -> Ret {
        if abort { Ret::Abort } else { self }
    }
}

fn main() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(real_main)
        .map(|h| h.join())
        .ok();
}

fn real_main() {
    let w = std::env::args().nth(1).unwrap_or_default();
    let only = std::env::args().nth(2);
    let read = |p: &str| -> Value {
        // the dumps nest deeper than serde_json's default limit of 128
        let text = std::fs::read_to_string(p).unwrap_or_default();
        let mut de = serde_json::Deserializer::from_str(&text);
        de.disable_recursion_limit();
        de.into_iter::<Value>()
            .next()
            .and_then(Result::ok)
            .unwrap_or(Value::Null)
    };
    let manifest = read(&format!("{w}/manifest.json"));
    for e in manifest.as_array().into_iter().flatten() {
        let id = e["id"].as_str().unwrap_or("");
        if only.as_ref().is_some_and(|o| !id.contains(o.as_str())) {
            continue;
        }
        for fl in e["flavors"].as_array().into_iter().flatten() {
            let fl = fl.as_str().unwrap_or("s");
            let ast = read(&format!("{w}/{id}.{fl}.ast.json"));
            let out = run(&ast);
            std::fs::write(format!("{w}/{id}.{fl}.rsmisc.json"), out.to_string()).ok();
        }
    }
}
