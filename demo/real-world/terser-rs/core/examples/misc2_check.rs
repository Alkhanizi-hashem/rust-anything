//! `cargo run --release --example misc2_check <workdir> [only]`: the Rust side of `js/run-misc2.mjs`
//! (`_children_backwards` of every class in the three places the port keeps it, `computed_key`,
//! TreeWalker queries, `walk_parent` with an initial stack, `first_in_statement`, annotations,
//! transforms that replace/drop/splice, clone, scope methods, `equivalent_to` over pairs).
//! Writes `<id>.<flavor>.rsmisc2.json` for `js/compare.mjs "" jsmisc2 rsmisc2`.
#![allow(clippy::mutable_key_type)]
use serde_json::{Value, json};
use std::collections::HashMap;
use terser_core::astjson::node_to_json;
use terser_core::astload::node_from_json_annotated as node_from_json;
use terser_core::equivalent_to::equivalent_to;
use terser_core::scope::*;
use terser_core::transform::{Out, TreeTransformer, ast_clone, descend, make_node};
use terser_core::utils::{ParentStack, first_in_statement, left_is_object};
use terser_core::walk::*;
use terser_core::{Kind, Node, Prop, Val};

fn ty(n: &Node) -> Value {
    json!(&n.kind().name()[4..])
}
fn ty_opt(n: Option<Node>) -> Value {
    n.map_or(Value::Null, |n| ty(&n))
}

fn walk_nodes(top: &Node) -> Vec<Node> {
    let mut tw = TreeWalker::new(Vec::<Node>::new(), |tw, n, _d| {
        tw.user.push(n.clone());
        Ret::Continue
    });
    top.walk(&mut tw);
    tw.user
}

fn sample(len: usize, max: usize) -> Vec<usize> {
    if len <= max {
        return (0..len).collect();
    }
    (0..max).map(|k| k * len / max).collect()
}

struct Ctx {
    idx: HashMap<Node, usize>,
}
impl Ctx {
    fn r(&self, n: &Node) -> Value {
        match self.idx.get(n) {
            Some(i) => json!(i),
            None => json!(format!("x:{}", &n.kind().name()[4..])),
        }
    }
    fn ro(&self, n: Option<Node>) -> Value {
        n.map_or(json!("u"), |n| self.r(&n))
    }
    fn rv(&self, v: &Val) -> Value {
        match v {
            Val::Node(n) => self.r(n),
            Val::Undef => json!("u"),
            _ => json!("?"),
        }
    }
}

fn clear_scope_props(top: &Node) {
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
}
fn dump(top: &Node) -> Value {
    clear_scope_props(top);
    node_to_json(top)
}

fn root(out: Out, fallback: &Node) -> Node {
    match out {
        Out::Node(n) => n,
        _ => fallback.clone(),
    }
}

fn b01(r: Result<bool, String>) -> Value {
    match r {
        Ok(true) => json!(1),
        Ok(false) => json!(0),
        Err(e) => json!(format!("err:{e}")),
    }
}

/// `eq_only`: an `mq-*` input, which only `equivalent_to` and the walkers may see (no scope analysis).
pub fn run(ast: &Value, eq_only: bool) -> Value {
    let mut res = serde_json::Map::new();
    let tree = node_from_json(ast);
    let nodes = walk_nodes(&tree);
    let ctx = Ctx {
        idx: nodes
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, n)| (n, i))
            .collect(),
    };
    let maxn: usize = std::env::var("MISC2_NODES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(400);
    let maxeq: usize = std::env::var("MISC2_EQ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(45);
    let pick = sample(nodes.len(), maxn);

    // `_children_backwards`: the three copies must agree with each other and with the JavaScript
    let mut cb = Vec::new();
    for &i in &pick {
        let n = &nodes[i];
        let a: Vec<Value> = terser_core::walk::children_backwards(n)
            .iter()
            .map(|x| ctx.r(x))
            .collect();
        let b: Vec<Value> = terser_core::size::children_backwards(n)
            .iter()
            .map(|x| ctx.r(x))
            .collect();
        let mut push = Vec::new();
        terser_core::utils::children_backwards(n, &mut push);
        let c: Vec<Value> = push.iter().map(|x| ctx.r(x)).collect();
        if a != b || a != c {
            // make the difference visible in the comparison
            cb.push(json!([i, a, b, c]));
        } else {
            cb.push(json!([i, a]));
        }
    }
    res.insert("cb".into(), Value::Array(cb));

    // helpers
    let mut helpers = Vec::new();
    for &i in &pick {
        let n = &nodes[i];
        let mut o = vec![json!(i)];
        let ids = |l: Vec<Node>| Value::Array(l.iter().map(|s| ctx.r(s)).collect());
        if n.is(Kind::ObjectProperty) || n.is(Kind::ClassStaticBlock) {
            o.push(json!("ck"));
            o.push(json!(computed_key(n)));
        }
        if n.is(Kind::Destructuring) || n.is(Kind::DefaultAssign) || n.is(Kind::SymbolDeclaration) {
            o.push(json!("as"));
            match all_symbols_opt(n) {
                Some(v) => o.push(ids(v)),
                None => o.push(json!("err")),
            }
        }
        o.push(json!("tail"));
        o.push(ctx.r(&n.tail_node()));
        if n.is(Kind::Lambda) {
            o.push(json!("abn"));
            o.push(ids(args_as_names(n)));
            o.push(json!("len"));
            o.push(json!(length_property(n)));
            o.push(json!("brace"));
            o.push(json!(is_braceless(n)));
        }
        if n.is(Kind::VarDefLike) {
            o.push(json!("dan"));
            o.push(ids(declarations_as_names(n)));
        }
        o.push(json!("lio"));
        o.push(json!(left_is_object(n)));
        helpers.push(Value::Array(o));
    }
    res.insert("helpers".into(), Value::Array(helpers));

    // TreeWalker queries
    struct St<'a> {
        ctx: &'a Ctx,
        rows: Vec<Value>,
        visit: usize,
    }
    // big files: every stride-th node only, and the whole-tree transforms only for files of at most `BIG` nodes
    const BIG: usize = 3000;
    let stride = nodes.len().div_ceil(BIG);
    let mut tw = TreeWalker::new(
        St {
            ctx: &ctx,
            rows: Vec::new(),
            visit: 0,
        },
        move |tw, node, _d| {
            tw.user.visit += 1;
            if (tw.user.visit - 1) % stride != 0 {
                return Ret::Continue;
            }
            let c = tw.user.ctx;
            let mut row = vec![json!(tw.in_boolean_context())];
            for k in 0..4 {
                row.push(ty_opt(tw.parent(k)));
            }
            row.push(ty_opt(ParentStack::parent(&tw.state, -1)));
            row.push(ty_opt(tw.parent(99)));
            for k in [
                Kind::Lambda,
                Kind::Class,
                Kind::Block,
                Kind::Toplevel,
                Kind::Call,
                Kind::Statement,
                Kind::Scope,
            ] {
                row.push(c.ro(tw.find_parent(k)));
            }
            for d in ["use strict", "use asm", "other"] {
                row.push(c.rv(&tw.has_directive(d)));
            }
            row.push(json!(tw.is_within_loop()));
            row.push(json!(first_in_statement(&tw.state)));
            if node.is(Kind::LoopControl) {
                row.push(c.ro(tw.loopcontrol_target(node)));
            }
            tw.user.rows.push(Value::Array(row));
            Ret::Continue
        },
    );
    tree.walk(&mut tw);
    res.insert("tw2".into(), Value::Array(tw.user.rows));

    // walk_parent with an initial stack
    let mut parents: HashMap<Node, Vec<Node>> = HashMap::new();
    {
        let mut tw0 = TreeWalker::new(HashMap::<Node, Vec<Node>>::new(), |tw, node, _d| {
            let mut st = tw.state.stack.clone();
            st.pop();
            tw.user.insert(node.clone(), st);
            Ret::Continue
        });
        tree.walk(&mut tw0);
        parents.extend(tw0.user);
    }
    let mut wpi = Vec::new();
    for i in sample(nodes.len(), 14) {
        let root_n = &nodes[i];
        let init = parents.get(root_n).cloned().unwrap_or_default();
        for mode in ["go", "skip", "abort", "none"] {
            let mut rows = Vec::new();
            let mut calls = 0;
            let r = walk_parent(
                root_n,
                |n, info| {
                    rows.push(json!([
                        ty(n),
                        ty_opt(info.parent(0)),
                        ty_opt(info.parent(1)),
                        ty_opt(info.parent(2)),
                        ty_opt(info.parent(7)),
                        info.parent(-1).is_some_and(|c| c.same(n))
                    ]));
                    calls += 1;
                    if mode == "skip" && (n.is(Kind::Lambda) || n.is(Kind::Block)) {
                        return Ret::Skip;
                    }
                    if mode == "abort" && calls >= 17 {
                        return Ret::Abort;
                    }
                    Ret::Continue
                },
                if mode == "none" { None } else { Some(&init) },
            );
            rows.truncate(120);
            wpi.push(json!([i, mode, r, rows]));
        }
        // the copy in size.rs must give the same rows
        for mode in ["go", "skip"] {
            let mut rows = Vec::new();
            let mut rows_size = Vec::new();
            walk_parent(
                root_n,
                |n, info| {
                    rows.push(vec![
                        ty(n),
                        ty_opt(info.parent(0)),
                        ty_opt(info.parent(1)),
                        ty_opt(info.parent(7)),
                    ]);
                    Ret::from(mode == "skip" && (n.is(Kind::Lambda) || n.is(Kind::Block)))
                },
                Some(&init),
            );
            let _ = terser_core::size::walk_parent(
                root_n,
                &mut |n, info| {
                    rows_size.push(vec![
                        ty(n),
                        ty_opt(info.parent(0)),
                        ty_opt(info.parent(1)),
                        ty_opt(info.parent(7)),
                    ]);
                    Ok(mode == "skip" && (n.is(Kind::Lambda) || n.is(Kind::Block)))
                },
                Some(&init),
            );
            if rows != rows_size {
                wpi.push(json!(["size::walk_parent differs", i, mode]));
            }
        }
    }
    res.insert("wpi".into(), Value::Array(wpi));

    // walk
    let mut wk = Vec::new();
    for mode in ["go", "skip", "abort"] {
        let mut rows = Vec::new();
        let mut calls = 0;
        let r = terser_core::walk::walk(&tree, |n, _| {
            rows.push(ty(n));
            calls += 1;
            if mode == "skip" && n.is(Kind::Call) {
                return Ret::Skip;
            }
            if mode == "abort" && calls >= 23 {
                return Ret::Abort;
            }
            Ret::Continue
        });
        wk.push(json!([mode, r, &rows[..rows.len().min(500)]]));
        // utils::walk is the copy `deps.rs` uses
        let mut rows2 = Vec::new();
        let mut calls2 = 0;
        let r2 = terser_core::utils::walk(&tree, |n| {
            rows2.push(ty(n));
            calls2 += 1;
            if mode == "skip" && n.is(Kind::Call) {
                return terser_core::utils::WalkAction::SkipChildren;
            }
            if mode == "abort" && calls2 >= 23 {
                return terser_core::utils::WalkAction::Abort;
            }
            terser_core::utils::WalkAction::Continue
        });
        if r2 != r || rows2 != rows {
            wk.push(json!(["utils::walk differs", mode]));
        }
    }
    res.insert("walk3".into(), Value::Array(wk));

    // annotations
    let t2 = node_from_json(ast);
    let n2 = walk_nodes(&t2);
    res.insert(
        "ann0".into(),
        Value::Array(
            pick.iter()
                .map(|&i| {
                    let flags: Vec<bool> = [1u32, 2, 4, 8, 16]
                        .iter()
                        .map(|f| has_annotation(&n2[i], *f))
                        .collect();
                    json!([i, flags])
                })
                .collect(),
        ),
    );
    for (k, &i) in pick.iter().enumerate() {
        set_annotation(&n2[i], 1 << (k % 5));
        if k % 3 == 0 {
            clear_annotation(&n2[i], 1 << ((k + 1) % 5));
        }
    }
    res.insert(
        "ann1".into(),
        Value::Array(
            pick.iter()
                .map(|&i| {
                    let a = annotations_opt(&n2[i]);
                    json!([i, a.map_or(json!("u"), |a| json!(a))])
                })
                .collect(),
        ),
    );

    // transforms
    let fresh = || node_from_json(ast);
    let run_tr =
        |name: &str, f: &dyn Fn(&Node) -> Node, res: &mut serde_json::Map<String, Value>| {
            let t = fresh();
            let out = f(&t);
            res.insert(format!("tr_{name}"), dump(&out));
        };
    run_tr(
        "skip_in_list",
        &|t| {
            let mut tr = TreeTransformer::with_before((), |_tw, node, in_list| {
                (in_list && node.is(Kind::Number)).then_some(Out::Skip)
            });
            root(t.transform(&mut tr), t)
        },
        &mut res,
    );
    run_tr(
        "splice_dup",
        &|t| {
            let mut tr = TreeTransformer::with_before((), |_tw, node, in_list| {
                (in_list && node.is(Kind::SimpleStatement)).then(|| {
                    Out::Splice(vec![
                        node.clone(),
                        make_node(Kind::EmptyStatement, Some(node), &[]),
                    ])
                })
            });
            root(t.transform(&mut tr), t)
        },
        &mut res,
    );
    run_tr(
        "by_hand",
        &|t| {
            let mut tr = TreeTransformer::with_before_after(
                (),
                |tw, node, _in_list| {
                    if node.is(Kind::Call) {
                        descend(node, tw);
                        return Some(Out::Node(node.clone()));
                    }
                    None
                },
                |_tw, node, _in_list| {
                    if node.is(Kind::String) {
                        let v = node.str(Prop::value).unwrap_or_else(|| "".into());
                        return Some(Out::Node(make_node(
                            Kind::String,
                            Some(node),
                            &[(Prop::value, Val::from(format!("{v}!")))],
                        )));
                    }
                    None
                },
            );
            root(t.transform(&mut tr), t)
        },
        &mut res,
    );
    run_tr(
        "after_only",
        &|t| {
            let mut tr = TreeTransformer::new(
                (),
                None::<fn(&mut TreeTransformer<'_, ()>, &Node, bool) -> Option<Out>>,
                Some(
                    |_tw: &mut TreeTransformer<'_, ()>, node: &Node, in_list: bool| {
                        if node.is(Kind::SymbolRef) && !in_list {
                            let n = node.str(Prop::name).unwrap_or_else(|| "".into());
                            return Some(Out::Node(make_node(
                                Kind::SymbolRef,
                                Some(node),
                                &[(Prop::name, Val::from(format!("{n}_")))],
                            )));
                        }
                        None
                    },
                ),
            );
            root(t.transform(&mut tr), t)
        },
        &mut res,
    );
    run_tr(
        "empty_seq",
        &|t| {
            let mut tr = TreeTransformer::with_before((), |_tw, node, in_list| {
                if in_list
                    && node.is(Kind::Number)
                    && node.get(Prop::value).as_num().is_some_and(|v| v > 0.0)
                {
                    return Some(Out::Skip);
                }
                if in_list && node.is(Kind::SymbolRef) {
                    return Some(Out::Skip);
                }
                None
            });
            root(t.transform(&mut tr), t)
        },
        &mut res,
    );
    run_tr(
        "replace_all_exprs",
        &|t| {
            let mut tr = TreeTransformer::with_before((), |_tw, node, _l| {
                if node.is(Kind::Binary) && node.str(Prop::operator).as_deref() == Some("+") {
                    return Some(Out::Node(make_node(
                        Kind::Binary,
                        Some(node),
                        &[
                            (Prop::operator, Val::str("-")),
                            (Prop::left, node.get(Prop::left)),
                            (Prop::right, node.get(Prop::right)),
                        ],
                    )));
                }
                None
            });
            root(t.transform(&mut tr), t)
        },
        &mut res,
    );

    // clone every sampled node, deep and shallow
    let mut cl = Vec::new();
    for i in sample(nodes.len(), 30) {
        let t = fresh();
        let ns = walk_nodes(&t);
        let n = &ns[i];
        if walk_nodes(n).len() > 2000 {
            cl.push(json!([i, "big"]));
            continue;
        }
        let d = ast_clone(n, true);
        let s = ast_clone(n, false);
        cl.push(json!([i, dump(&d), dump(&s)]));
    }
    res.insert("clone_nodes".into(), Value::Array(cl));

    if !eq_only {
        // scope methods
        SymbolDef::reset_ids();
        let t3 = fresh();
        let n3 = walk_nodes(&t3);
        let mut sc = Vec::new();
        match t3.figure_out_scope(&ScopeOptions::default(), None, None) {
            Err(e) => {
                let m = match e {
                    JsError::Error(m) | JsError::TypeError(m) => m,
                    JsError::Parse { message, .. } => message,
                };
                sc.push(json!(format!("err:{m}")))
            }
            Ok(()) => {
                for i in sample(n3.len(), 120) {
                    let n = &n3[i];
                    let mut row = vec![json!(i)];
                    if n.is(Kind::Scope) {
                        let pos = n3
                            .iter()
                            .position(|x| x.same(&n.get_defun_scope()))
                            .map_or(-1, |p| p as i64);
                        row.extend([
                            json!("bs"),
                            json!(n.is_block_scope()),
                            json!("pin"),
                            json!(n.pinned()),
                            json!("dfs"),
                            json!(pos),
                            json!("vars"),
                            n.variables().map_or(json!("u"), |v| {
                                json!(v.borrow().keys().map(|k| k.to_string()).collect::<Vec<_>>())
                            }),
                        ]);
                        for nm in ["a", "x", "arguments", "e", "f"] {
                            let d = n.find_variable(nm);
                            row.extend([
                                json!(nm),
                                d.map_or(Value::Null, |d| json!(d.borrow().id)),
                                json!(n.conflicting_def(nm)),
                                json!(n.conflicting_def_shallow(nm)),
                            ]);
                        }
                    }
                    if n.is(Kind::Class) {
                        row.extend([json!("selfref"), json!(is_self_referential(n))]);
                    }
                    if n.is(Kind::Symbol)
                        && !n.is(Kind::Label)
                        && !n.is(Kind::LabelRef)
                        && let Some(d) = n.definition()
                    {
                        row.extend([
                            json!("g"),
                            json!(n.global()),
                            json!("u"),
                            json!(n.unreferenced()),
                            json!("ur"),
                            json!(d.borrow().references.len()),
                        ]);
                    }
                    if n.is_block_scope() {
                        row.extend([json!("bs2"), json!(true)]);
                    }
                    sc.push(Value::Array(row));
                }
            }
        }
        res.insert("scope_methods".into(), Value::Array(sc));

        // create_symbol, add_child_scope, def_variable / def_function / def_global
        SymbolDef::reset_ids();
        let t6 = fresh();
        let n6 = walk_nodes(&t6);
        let mut ex: Vec<Value> = Vec::new();
        match t6.figure_out_scope(&ScopeOptions::default(), None, None) {
            Err(e) => {
                let m = match e {
                    JsError::Error(m) | JsError::TypeError(m) => m,
                    JsError::Parse { message, .. } => message,
                };
                ex.push(json!(format!("err:{m}")))
            }
            Ok(()) => {
                let scopes: Vec<Node> = n6.iter().filter(|n| n.is(Kind::Scope)).cloned().collect();
                let sc_of = |s: Option<Node>| -> Value {
                    s.map_or(Value::Null, |s| {
                        json!(
                            scopes
                                .iter()
                                .position(|x| x.same(&s))
                                .map_or(-1, |p| p as i64)
                        )
                    })
                };
                let dump_scopes = || -> Value {
                    Value::Array(
                        scopes
                            .iter()
                            .map(|s| {
                                json!([
                                    s.get(Prop::uses_with).truthy(),
                                    s.get(Prop::uses_eval).truthy(),
                                    match s.get(Prop::uses_arguments) {
                                        Val::Undef => json!("u"),
                                        v => json!(v.truthy()),
                                    },
                                    sc_of(s.parent_scope()),
                                    s.enclosed()
                                        .map(|e| e
                                            .borrow()
                                            .iter()
                                            .map(|d| d.borrow().id)
                                            .collect::<Vec<_>>())
                                        .unwrap_or_default()
                                ])
                            })
                            .collect(),
                    )
                };
                let names = [
                    "foo", "1abc", "a b", "é", "😀x", "", "x$0", "a", "e", "if", "-", "\u{17f}",
                    "a-b-c", "$", "_1", "a\u{301}",
                ];
                for si in sample(scopes.len(), 5) {
                    for nm in names {
                        let s = &scopes[si];
                        let r = s.create_symbol(
                            Kind::SymbolVar,
                            CreateSymbol {
                                source: n6.get(si).cloned(),
                                tentative_name: Some(nm.to_string()),
                                scope: s.clone(),
                                conflict_scopes: (nm == "foo")
                                    .then(|| vec![s.clone(), scopes[0].clone()]),
                                init: Val::Undef,
                            },
                        );
                        match r {
                            Ok(r) => {
                                let name = r.str(Prop::name).unwrap_or_else(|| "".into());
                                let d = r.definition();
                                ex.push(json!([
                                    "cs",
                                    si,
                                    nm,
                                    &*name,
                                    s.variables().is_some_and(|v| v.borrow().has(&name)),
                                    s.enclosed().map_or(0, |e| e.borrow().len()),
                                    d.as_ref().map_or(0, |d| d.borrow().id),
                                    d.as_ref().is_some_and(|d| d.borrow().global)
                                ]));
                            }
                            Err(e) => {
                                let m = match e {
                                    JsError::Error(m) | JsError::TypeError(m) => m,
                                    JsError::Parse { message, .. } => message,
                                };
                                ex.push(json!(["cs", si, nm, format!("err:{m}")]));
                            }
                        }
                    }
                }
                for si in sample(scopes.len(), 3) {
                    if let Ok(r) = scopes[si].create_symbol(
                        Kind::SymbolVar,
                        CreateSymbol {
                            source: n6.get(si).cloned(),
                            tentative_name: Some("initvar".to_string()),
                            scope: scopes[si].clone(),
                            conflict_scopes: Some(vec![scopes[si].clone(), scopes[0].clone()]),
                            init: Val::Node(scopes[si].clone()),
                        },
                    ) {
                        let d = r.definition();
                        let init = d.as_ref().map(|d| d.borrow().init.clone());
                        ex.push(json!([
                            "cs-init",
                            si,
                            &*r.str(Prop::name).unwrap_or_else(|| "".into()),
                            init.as_ref().is_some_and(|v| v.truthy()),
                            init.and_then(|v| v.as_node())
                                .is_some_and(|n| n.same(&scopes[si]))
                        ]));
                    }
                }
                if let Err(e) = scopes[0].create_symbol(
                    Kind::SymbolVar,
                    CreateSymbol {
                        source: n6.first().cloned(),
                        tentative_name: None,
                        scope: scopes[0].clone(),
                        conflict_scopes: None,
                        init: Val::Undef,
                    },
                ) {
                    let m = match e {
                        JsError::Error(m) | JsError::TypeError(m) => m,
                        JsError::Parse { message, .. } => message,
                    };
                    ex.push(json!(["cs-notentative", format!("err:{m}")]));
                }
                if scopes.len() <= 60 {
                    let k = sample(scopes.len(), 9);
                    for &a in &k {
                        for &b in &k {
                            if a == b {
                                continue;
                            }
                            let mut anc = Some(scopes[a].clone());
                            let mut bad = false;
                            while let Some(x) = anc {
                                if x.same(&scopes[b]) {
                                    bad = true;
                                }
                                anc = x.parent_scope();
                            }
                            if bad {
                                continue;
                            }
                            scopes[a].add_child_scope(&scopes[b]);
                            ex.push(json!(["acs", a, b, dump_scopes()]));
                        }
                    }
                }
                let mk_sym = |kind: Kind, name: &str| {
                    make_node(kind, n6.first(), &[(Prop::name, Val::str(name))])
                };
                for si in sample(scopes.len(), 4) {
                    let sco = &scopes[si];
                    let d1 = sco.def_variable(&mk_sym(Kind::SymbolVar, "dv_new"), Val::Undef);
                    let d2 = sco.def_variable(
                        &mk_sym(Kind::SymbolVar, "dv_new"),
                        Val::Node(make_node(
                            Kind::Number,
                            None,
                            &[(Prop::value, Val::Num(1.0))],
                        )),
                    );
                    let d3 = sco
                        .def_function(&mk_sym(Kind::SymbolDefun, "df_new"), Val::Node(sco.clone()));
                    let d4 = sco.def_function(&mk_sym(Kind::SymbolDefun, "df_new"), Val::Undef);
                    let (i1, i2, i3, i4) = (
                        d1.borrow().id,
                        d2.borrow().id,
                        d3.borrow().id,
                        d4.borrow().id,
                    );
                    ex.push(json!([
                        "def",
                        si,
                        i1,
                        i2,
                        i3,
                        i4,
                        same_def(&d1, &d2),
                        same_def(&d3, &d4),
                        d1.borrow().orig.len(),
                        d3.borrow().orig.len(),
                        d1.borrow().init.truthy(),
                        d3.borrow().init.truthy(),
                        d1.borrow().global
                    ]));
                }
                let g1 = t6.def_global(&mk_sym(Kind::SymbolRef, "gl_new"));
                let g2 = t6.def_global(&mk_sym(Kind::SymbolRef, "gl_new"));
                ex.push(json!([
                    "glob",
                    g1.borrow().id,
                    g2.borrow().id,
                    same_def(&g1, &g2),
                    g1.borrow().undeclared,
                    g1.borrow().global
                ]));
            }
        }
        res.insert("scope_ops".into(), Value::Array(ex));
    }

    // equivalent_to
    let t4 = fresh();
    let n4 = walk_nodes(&t4);
    let pe = sample(n4.len(), maxeq);
    let mut pairs = Vec::new();
    for &i in &pe {
        for &j in &pe {
            pairs.push(b01(equivalent_to(&n4[i], &n4[j])));
        }
    }
    res.insert("eq_pairs".into(), json!([pe, pairs]));
    let n5 = walk_nodes(&fresh());
    res.insert(
        "eq_clone".into(),
        Value::Array(
            pe.iter()
                .map(|&i| {
                    json!([
                        b01(equivalent_to(&n4[i], &ast_clone(&n4[i], false))),
                        b01(equivalent_to(&n4[i], &ast_clone(&n4[i], true))),
                        b01(equivalent_to(&n4[i], &n5[i]))
                    ])
                })
                .collect(),
        ),
    );
    res.insert("n".into(), json!(nodes.len()));
    Value::Object(res)
}

/// `node.all_symbols()` for the classes that have it. JavaScript throws (`left.all_symbols is not a function`)
/// when the left side of a `DefaultAssign` is not a declaration or a pattern; the port gives `[]` there, which
/// the compressor never meets (it asks declarations only).
fn all_symbols_opt(n: &Node) -> Option<Vec<Node>> {
    if n.is(Kind::DefaultAssign) {
        let l = n.node(Prop::left)?;
        if !(l.is(Kind::Destructuring)
            || l.is(Kind::SymbolDeclaration)
            || l.is(Kind::DefaultAssign))
        {
            return None;
        }
        if l.is(Kind::DefaultAssign) {
            all_symbols_opt(&l)?;
        }
    }
    Some(all_symbols(n))
}

fn annotations_opt(n: &Node) -> Option<u32> {
    if n.has(Prop::u_annotations) {
        match n.get(Prop::u_annotations) {
            Val::Num(a) => Some(a as u32),
            _ => None,
        }
    } else {
        match n.x("_annotations") {
            Val::Num(a) => Some(a as u32),
            _ => None,
        }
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
            let out = run(&ast, id.contains("__mq-"));
            std::fs::write(format!("{w}/{id}.{fl}.rsmisc2.json"), out.to_string()).ok();
        }
    }
}
