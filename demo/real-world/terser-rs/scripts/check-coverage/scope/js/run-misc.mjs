import fs from "node:fs";
import { corpusFiles, parseBoth, tryParse, dumper, A, S, EQ, TR, walkNodes } from "./common.mjs";
import { make_node, MAP as TR_MAP } from "/tmp/work2/terser/lib/utils/index.js";
const W = (process.env.COV_W || "/tmp/check-coverage-scope-work");
const man = JSON.parse(fs.readFileSync(`${W}/manifest.json`));
const T = (n) => (n ? n.TYPE : null);
for (const e of man) {
  if (!e.flavors || e.id.includes("__mq-")) continue;   // `mq-*` inputs are for run-misc2.mjs only
  const f = corpusFiles().find(x => x.id === e.id);
  const text = fs.readFileSync(f.file, "utf8");
  for (const fl of e.flavors) {
    const mod = fl === "m" || parseBoth(text).mainModule;
    const res = {};
    const tree = tryParse(text, mod);
    const nodes = walkNodes(tree);
    const idx = new Map(nodes.map((n, i) => [n, i]));
    res.walk = nodes.map(T);
    // iterative walk and walk_parent
    const w2 = []; A.walk(tree, n => { w2.push(n.TYPE); });
    res.walk_it = w2;
    const w3 = []; A.walk(tree, n => { w3.push(n.TYPE); if (n instanceof A.AST_Lambda) return true; });
    res.walk_skip = w3;
    const wp = []; A.walk_parent(tree, (n, { parent }) => { wp.push([n.TYPE, T(parent(0)), T(parent(1)), parent(-1) === n]); });
    res.walk_parent = wp;
    const wp2 = []; A.walk_parent(tree, (n, { parent }) => { wp2.push(T(parent(2))); if (wp2.length > 500) return A.walk_abort; });
    res.walk_parent_abort = wp2;
    // TreeWalker helpers (needs scope data for find_scope)
    S.SymbolDef.next_id = 1;
    let scoped = true;
    try { tree.figure_out_scope({}); } catch (_) { scoped = false; }
    const info = [];
    const tw = new A.TreeWalker((node, descend) => {
      const fp = tw.find_parent(A.AST_Scope);
      const fs_ = scoped ? tw.find_scope() : undefined;
      const lt = node instanceof A.AST_LoopControl ? tw.loopcontrol_target(node) : undefined;
      info.push([T(tw.parent()), T(tw.parent(1)), fp ? idx.get(fp) : -1, fs_ ? (idx.get(fs_) ?? "bs:" + nodes.findIndex(n => n.block_scope === fs_)) : -1,
        tw.is_within_loop(), tw.has_directive("use strict") ? 1 : 0, lt ? idx.get(lt) : -1, tw.self() === node, tw.stack.length]);
    });
    tree.walk(tw);
    res.tw = info;
    // symbols
    const syms = [];
    for (const n of nodes) {
      if (n instanceof A.AST_Lambda) syms.push(["args", ...n.args_as_names().map(s => idx.get(s) ?? "x"), "len", n.length_property(), "braceless", !!n.is_braceless()]);
      if (n instanceof A.AST_Destructuring) syms.push(["all", ...n.all_symbols().map(s => idx.get(s) ?? "x")]);
      if (n instanceof A.AST_VarDefLike) syms.push(["decl", ...n.declarations_as_names().map(s => idx.get(s) ?? "x")]);
      if (n instanceof A.AST_Class) syms.push(["selfref", n.is_self_referential(), ...(() => { const o = []; const t = new A.TreeWalker(x => { o.push(x.TYPE); }); n.visit_nondeferred_class_parts(t); n.visit_deferred_class_parts(t); return o; })()]);
    }
    res.syms = syms;
    // transforms on fresh trees
    const dump = (t) => dumper.node(t);
    res.identity = dump(tryParse(text, mod).transform(new A.TreeTransformer(() => undefined)));
    res.numbers = dump(tryParse(text, mod).transform(new A.TreeTransformer(node => {
      if (node instanceof A.AST_Number) return make_node(A.AST_Number, node, { value: node.value + 1 });
    })));
    const twS = new A.TreeTransformer(node => {
      const inList = twS.parent() instanceof A.AST_Block;
      if (inList && node instanceof A.AST_EmptyStatement) return TR_MAP.skip;
      if (inList && node instanceof A.AST_Debugger) return TR_MAP.splice([node, node]);
    }, node => {
      if (node instanceof A.AST_Number && node.value === 0) return make_node(A.AST_UnaryPrefix, node, { operator: "void", expression: node });
    });
    res.skipsplice = dump(tryParse(text, mod).transform(twS));
    // clone
    const t2 = tryParse(text, mod);
    const c1 = t2.clone(true);
    res.clone_deep = dump(c1);
    res.clone_shallow = dump(t2.clone(false));
    res.clone_shares = c1 !== t2 && c1.body !== t2.body && (t2.body.length === 0 || c1.body[0] !== t2.body[0]);
    // equivalent_to
    const eq = (a, b) => { try { return EQ.equivalent_to(a, b); } catch (er) { return "err:" + er.message; } };
    const t3 = tryParse(text, mod), t4 = tryParse(text, mod);
    res.eq = [eq(t3, t3), eq(t3, t4), eq(t3, t3.clone(true)), eq(t3, tryParse("1", false))];
    // clone with scope: deep clone of lambdas
    const t5 = tryParse(text, mod); S.SymbolDef.next_id = 1;
    const cl = [];
    try {
      t5.figure_out_scope({});
      let n = 0;
      for (const node of walkNodes(t5)) {
        if (node instanceof A.AST_Lambda && node !== t5 && n++ < 3) {
          const c = node.clone(true, t5);
          cl.push({ ast: dump(c), vars: Array.from(c.variables.keys()), enclosed: c.enclosed.map(d => d.name), parent: T(c.parent_scope) });
          const c0 = node.clone(false);
          cl.push({ vars: Array.from(c0.variables.keys()), same_vars: c0.variables !== node.variables && c0.variables.size === node.variables.size, enclosed: c0.enclosed.length });
        }
      }
    } catch (er) { cl.push("err:" + er.message); }
    res.clone_scope = cl;
    fs.writeFileSync(`${W}/${e.id}.${fl}.jsmisc.json`, JSON.stringify(res));
  }
}
console.log("done");
