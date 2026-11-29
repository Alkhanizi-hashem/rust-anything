// node run-misc2.mjs [only]: the helpers of ast.js / utils / transform.js that run-misc.mjs does not reach:
// `_children_backwards` of every node, `computed_key`, `all_symbols`, `tail_node`, TreeWalker queries
// (`in_boolean_context` of the compressor, `find_parent`, `has_directive`, ...), `walk_parent` with an initial
// stack and every kind of callback result, `first_in_statement`, `left_is_object`, annotations, transforms
// with `before`/`after` that replace, drop, splice and descend by hand, `clone`, and `equivalent_to` over
// pairs of nodes (kinds that differ, children that differ, shared and separate subtrees).
// Writes <W>/<id>.<flavor>.jsmisc2.json; examples/misc2_check.rs writes .rsmisc2.json.
import fs from "node:fs";
import { corpusFiles, parseBoth, tryParse, A, S, EQ, walkNodes } from "./common.mjs";
import { make_node, MAP } from "/tmp/work2/terser/lib/utils/index.js";
import * as U from "/tmp/work2/terser/lib/utils/index.js";
import { first_in_statement, left_is_object } from "/tmp/work2/terser/lib/utils/first_in_statement.js";
import { Compressor } from "/tmp/work2/terser/lib/compress/index.js";

const W = process.env.COV_W || "/tmp/check-coverage-scope-work";
const only = process.argv[2];
const man = JSON.parse(fs.readFileSync(`${W}/manifest.json`));
const T = (n) => (n ? n.TYPE : null);
const MAXN = +(process.env.MISC2_NODES || 400);   // nodes sampled per file for the per-node checks
const MAXEQ = +(process.env.MISC2_EQ || 45);       // nodes sampled for the all-pairs equivalent_to check

// `max` indices spread over a list (or over `0..list` when a length is given)
function sample(list, max) {
  const len = typeof list === "number" ? list : list.length;
  if (len <= max) return Array.from({ length: len }, (_, i) => i);
  const out = [];
  for (let k = 0; k < max; k++) out.push(Math.floor((k * len) / max));
  return out;
}

for (const e of man) {
  if (!e.flavors) continue;
  if (only && !e.id.includes(only)) continue;
  const f = corpusFiles().find((x) => x.id === e.id);
  const text = fs.readFileSync(f.file, "utf8");
  for (const fl of e.flavors) {
    const mod = fl === "m" || parseBoth(text).mainModule;
    const res = {};
    // `mq-*` inputs hold shapes only equivalent_to and the walkers may see: no scope analysis on them
    const eqOnly = e.id.includes("__mq-");
    const tree = tryParse(text, mod);
    const nodes = walkNodes(tree);
    const idx = new Map(nodes.map((n, i) => [n, i]));
    const ref = (x) => (x === undefined ? "u" : x === null ? "n" : idx.has(x) ? idx.get(x) : "x:" + (x.TYPE || typeof x));
    const ids = nodes.map((n, i) => i);
    const pick = sample(nodes, MAXN);

    // _children_backwards
    res.cb = pick.map((i) => { const o = []; nodes[i]._children_backwards((x) => o.push(ref(x))); return [i, o]; });

    // node helpers (some need scope data: figure_out_scope runs first on a copy below)
    res.helpers = pick.map((i) => {
      const n = nodes[i], o = [i];
      if (typeof n.computed_key === "function") o.push("ck", n.computed_key());
      if (typeof n.all_symbols === "function") { try { o.push("as", n.all_symbols().map(ref)); } catch (er) { o.push("as", "err"); } }
      o.push("tail", ref(n.tail_node()));
      if (n instanceof A.AST_Lambda) o.push("abn", n.args_as_names().map(ref), "len", n.length_property(), "brace", !!n.is_braceless());
      if (n instanceof A.AST_VarDefLike) o.push("dan", n.declarations_as_names().map(ref));
      o.push("lio", left_is_object(n));
      return o;
    });

    // TreeWalker queries
    // big files: every stride-th node only (the same on the Rust side), and the whole-tree transforms below only
    // for files of at most BIG nodes, to keep the files small
    const BIG = 3000, stride = Math.ceil(nodes.length / BIG);
    let visit = 0;
    const info = [];
    const tw = new A.TreeWalker((node) => {
      if (visit++ % stride) return;
      tw.option = () => true;
      const row = [];
      row.push(!!Compressor.prototype.in_boolean_context.call(tw));
      for (let k = 0; k < 4; k++) row.push(T(tw.parent(k)));
      row.push(T(tw.parent(-1)), T(tw.parent(99)));
      for (const K of [A.AST_Lambda, A.AST_Class, A.AST_Block, A.AST_Toplevel, A.AST_Call, A.AST_Statement, A.AST_Scope])
        row.push(ref(tw.find_parent(K)));
      for (const d of ["use strict", "use asm", "other"]) row.push(ref(tw.has_directive(d)));
      row.push(tw.is_within_loop(), !!first_in_statement(tw));
      if (node instanceof A.AST_LoopControl) row.push(ref(tw.loopcontrol_target(node)));
      info.push(row);
    });
    tree.walk(tw);
    res.tw2 = info;

    // walk_parent with an initial stack and every kind of result
    const parents = new Map();
    const tw0 = new A.TreeWalker((node) => { parents.set(node, tw0.stack.slice(0, -1)); });
    tree.walk(tw0);
    const wpi = [];
    for (const i of sample(nodes, 14)) {
      const root = nodes[i], init = parents.get(root);
      for (const mode of ["go", "skip", "abort", "none"]) {
        const rows = [];
        let calls = 0;
        const r = A.walk_parent(root, (n, { parent }) => {
          rows.push([T(n), T(parent(0)), T(parent(1)), T(parent(2)), T(parent(7)), parent(-1) === n]);
          calls++;
          if (mode === "skip" && (n instanceof A.AST_Lambda || n instanceof A.AST_Block)) return true;
          if (mode === "abort" && calls >= 17) return A.walk_abort;
        }, mode === "none" ? undefined : init);
        wpi.push([i, mode, !!r, rows.slice(0, 120)]);
      }
    }
    res.wpi = wpi;

    // walk (callback results)
    const wk = [];
    for (const mode of ["go", "skip", "abort"]) {
      const rows = []; let calls = 0;
      const r = A.walk(tree, (n) => {
        rows.push(T(n)); calls++;
        if (mode === "skip" && n instanceof A.AST_Call) return true;
        if (mode === "abort" && calls >= 23) return A.walk_abort;
      });
      wk.push([mode, !!r, rows.slice(0, 500)]);
    }
    res.walk3 = wk;

    // annotations
    const t2 = tryParse(text, mod), n2 = walkNodes(t2);
    res.ann0 = pick.map((i) => [i, [1, 2, 4, 8, 16].map((f) => !!U.has_annotation(n2[i], f))]);
    pick.forEach((i, k) => { U.set_annotation(n2[i], 1 << (k % 5)); if (k % 3 == 0) U.clear_annotation(n2[i], 1 << ((k + 1) % 5)); });
    res.ann1 = pick.map((i) => [i, n2[i]._annotations === undefined ? "u" : n2[i]._annotations]);

    // transforms
    const dump = (t) => (t === undefined ? "undefined" : t === null ? null : JSON.stringify(dumperNode(t)));
    const mk = (kind, orig, props) => make_node(kind, orig, props);
    const T1 = (fn) => { const t = tryParse(text, mod); const r = fn(t); return r; };
    const variants = {};
    // drop numbers wherever they are (single-child properties become null... only in lists: skip)
    variants.skip_in_list = (t) => { const tr = new A.TreeTransformer((node, d, in_list) => { if (in_list && node instanceof A.AST_Number) return MAP.skip; }); return t.transform(tr); };
    variants.splice_dup = (t) => { const tr = new A.TreeTransformer((node, d, in_list) => { if (in_list && node instanceof A.AST_SimpleStatement) return MAP.splice([node, mk(A.AST_EmptyStatement, node, {})]); }); return t.transform(tr); };
    variants.by_hand = (t) => { const tr = new A.TreeTransformer((node, descend) => { if (node instanceof A.AST_Call) { descend(node, tr); return node; } }, (node) => { if (node instanceof A.AST_String) return mk(A.AST_String, node, { value: node.value + "!" }); }); return t.transform(tr); };
    variants.after_only = (t) => { const tr = new A.TreeTransformer(undefined, (node, in_list) => { if (node instanceof A.AST_SymbolRef && !in_list) return mk(A.AST_SymbolRef, node, { name: node.name + "_" }); }); return t.transform(tr); };
    variants.empty_seq = (t) => { const tr = new A.TreeTransformer((node, d, in_list) => { if (in_list && node instanceof A.AST_Number && node.value > 0) return MAP.skip; if (in_list && node instanceof A.AST_SymbolRef) return MAP.skip; }); return t.transform(tr); };
    variants.replace_all_exprs = (t) => { const tr = new A.TreeTransformer((node) => { if (node instanceof A.AST_Binary && node.operator == "+") return mk(A.AST_Binary, node, { operator: "-", left: node.left, right: node.right }); }); return t.transform(tr); };
    for (const [name, fn] of nodes.length > BIG ? [] : Object.entries(variants)) {
      try { res["tr_" + name] = dumperNode(fn(tryParse(text, mod))); } catch (er) { res["tr_" + name] = "err:" + er.message; }
    }

    // clone every sampled node, deep and shallow, with and without scope data
    const cl = [];
    for (const i of sample(nodes, 30)) {
      const t = tryParse(text, mod), ns = walkNodes(t), n = ns[i];
      if (walkNodes(n).length > 2000) { cl.push([i, "big"]); continue; }
      cl.push([i, dumperNode(n.clone(true)), dumperNode(n.clone(false))]);
    }
    res.clone_nodes = cl;

    // scope methods after figure_out_scope
    if (!eqOnly) {
    S.SymbolDef.next_id = 1;
    const t3 = tryParse(text, mod), n3 = walkNodes(t3), sc = [];
    try {
      t3.figure_out_scope({});
      for (const i of sample(n3, 120)) {
        const n = n3[i], row = [i];
        if (n instanceof A.AST_Scope) {
          row.push("bs", n.is_block_scope(), "pin", !!n.pinned(), "dfs", n3.indexOf(n.get_defun_scope()));
          row.push("vars", n.variables ? Array.from(n.variables.keys()) : "u");
          for (const nm of ["a", "x", "arguments", "e", "f"]) {
            const d = n.find_variable(nm);
            row.push(nm, d ? d.id : null, !!n.conflicting_def(nm), !!n.conflicting_def_shallow(nm));
          }
        }
        if (n instanceof A.AST_Class) row.push("selfref", n.is_self_referential());
        if (n instanceof A.AST_Symbol && !(n instanceof A.AST_Label) && !(n instanceof A.AST_LabelRef) && n.thedef) row.push("g", !!n.global(), "u", !!n.unreferenced(), "ur", n.thedef.references.length);
        if (n.is_block_scope && n.is_block_scope()) row.push("bs2", true);
        sc.push(row);
      }
    } catch (er) { sc.push("err:" + er.message); }
    res.scope_methods = sc;

    // create_symbol, add_child_scope, def_variable / def_function / def_global after figure_out_scope
    S.SymbolDef.next_id = 1;
    const t6 = tryParse(text, mod), n6 = walkNodes(t6), ex = [];
    try {
      t6.figure_out_scope({});
      const scopes = n6.filter((n) => n instanceof A.AST_Scope);
      const sc_of = (s) => (s ? scopes.indexOf(s) : null);
      const dumpScopes = () => scopes.map((s) => [!!s.uses_with, !!s.uses_eval, s.uses_arguments === undefined ? "u" : !!s.uses_arguments, sc_of(s.parent_scope), (s.enclosed || []).map((d) => d.id)]);
      const names = ["foo", "1abc", "a b", "é", "😀x", "", "x$0", "a", "e", "if", "-", "\u017f", "a-b-c", "$", "_1", "a\u0301"];
      for (const si of sample(scopes.length, 5)) for (const nm of names) {
        const s = scopes[si];
        try {
          const r = s.create_symbol(A.AST_SymbolVar, { source: n6[si], tentative_name: nm, scope: s, conflict_scopes: nm === "foo" ? [s, scopes[0]] : undefined });
          ex.push(["cs", si, nm, r.name, s.variables.has(r.name), s.enclosed.length, r.thedef.id, r.thedef.global]);
        } catch (er) { ex.push(["cs", si, nm, "err:" + er.message]); }
      }
      for (const si of sample(scopes.length, 3)) {
        const r = scopes[si].create_symbol(A.AST_SymbolVar, { source: n6[si], tentative_name: "initvar", scope: scopes[si], init: scopes[si], conflict_scopes: [scopes[si], scopes[0]] });
        ex.push(["cs-init", si, r.name, !!r.thedef.init, r.thedef.init === scopes[si]]);
      }
      try { scopes[0].create_symbol(A.AST_SymbolVar, { source: n6[0], scope: scopes[0] }); } catch (er) { ex.push(["cs-notentative", "err:" + er.message]); }
      if (scopes.length <= 60) {
        const k = sample(scopes.length, 9);
        for (const a of k) for (const b of k) {
          if (a === b) continue;
          let anc = scopes[a], bad = false;
          while (anc) { if (anc === scopes[b]) bad = true; anc = anc.parent_scope; }
          if (bad) continue;
          scopes[a].add_child_scope(scopes[b]);
          ex.push(["acs", a, b, dumpScopes()]);
        }
      }
      const mkSym = (C, name) => new C({ name, start: n6[0].start, end: n6[0].end });
      for (const si of sample(scopes.length, 4)) {
        const sco = scopes[si];
        const d1 = sco.def_variable(mkSym(A.AST_SymbolVar, "dv_new"), undefined);
        const d2 = sco.def_variable(mkSym(A.AST_SymbolVar, "dv_new"), new A.AST_Number({ value: 1 }));
        const d3 = sco.def_function(mkSym(A.AST_SymbolDefun, "df_new"), sco);
        const d4 = sco.def_function(mkSym(A.AST_SymbolDefun, "df_new"), undefined);
        ex.push(["def", si, d1.id, d2.id, d3.id, d4.id, d1 === d2, d3 === d4, d1.orig.length, d3.orig.length, !!d1.init, !!d3.init, d1.global]);
      }
      const g1 = t6.def_global(mkSym(A.AST_SymbolRef, "gl_new")), g2 = t6.def_global(mkSym(A.AST_SymbolRef, "gl_new"));
      ex.push(["glob", g1.id, g2.id, g1 === g2, g1.undeclared, g1.global]);
    } catch (er) { ex.push("err:" + er.message); }
    res.scope_ops = ex;
    }

    // equivalent_to over pairs, and node vs shallow/deep clone
    const t4 = tryParse(text, mod), n4 = walkNodes(t4);
    const pe = sample(n4, MAXEQ);
    const eq = (a, b) => { try { return !!EQ.equivalent_to(a, b); } catch (er) { return "err:" + er.message; } };
    const pairs = [];
    for (const i of pe) for (const j of pe) pairs.push(eq(n4[i], n4[j]));
    res.eq_pairs = [pe, pairs.map((b) => (b === true ? 1 : b === false ? 0 : b))];
    const n5 = walkNodes(tryParse(text, mod));
    res.eq_clone = pe.map((i) => [eq(n4[i], n4[i].clone(false)), eq(n4[i], n4[i].clone(true)), eq(n4[i], n5[i])].map((b) => (b === true ? 1 : b === false ? 0 : b)));
    res.n = nodes.length;
    for (const k of Object.keys(res)) { try { JSON.stringify(res[k]); } catch (er) { console.error("circular key", k, e.id); } }
    fs.writeFileSync(`${W}/${e.id}.${fl}.jsmisc2.json`, JSON.stringify(res));
  }
}
console.log("done");

function dumperNode(t) {
  return _dumper.node(t);
}
import { dumper as _dumper } from "./common.mjs";
