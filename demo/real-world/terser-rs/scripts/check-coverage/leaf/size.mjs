// node size.mjs <out dir> <files...>: for each file writes <out>/<kind>__<name>.json with the AST dump and
// the sizes Terser's own size.js gives for every node, in several calling modes.
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
const root = "/tmp/work2/terser";
const D = await import(new URL("../scope/dump-ast.mjs", import.meta.url).href);
const { tryParse } = await import(new URL("../scope/js/common.mjs", import.meta.url).href);
const { A, P } = await D.load(root);
const S = await import(pathToFileURL(path.join(root, "lib/scope.js")).href);
await import(pathToFileURL(path.join(root, "lib/output.js")).href);
await import(pathToFileURL(path.join(root, "lib/size.js")).href);
const dump = D.dumper(A);
const SKIP = new Set(["scope", "parent_scope", "thedef", "variables", "globals", "enclosed", "references", "block_scope", "uses_arguments", "uses_eval", "uses_with", "cname", "screwy_argnames_scope", "start", "end", "_annotations"]);
const out = process.argv[2];
const OPTS = [{}, { toplevel: true, keep_fnames: true, eval: true }];

function* nodes(n, p, anc) {
  yield [p, n, anc];
  const a2 = anc.concat([n]);
  for (const prop of n.CTOR.PROPS) {
    if (SKIP.has(prop)) continue;
    const v = n[prop];
    if (v instanceof A.AST_Node) yield* nodes(v, p + "." + prop, a2);
    else if (Array.isArray(v)) v.forEach((e, i) => { if (e instanceof A.AST_Node) yield_(e, p + "." + prop + "[" + i + "]"); });
  }
  function yield_() {}
}
function all(n, p, anc, acc) {
  acc.push([p, n, anc]);
  const a2 = anc.concat([n]);
  for (const prop of n.CTOR.PROPS) {
    if (SKIP.has(prop)) continue;
    const v = n[prop];
    if (v instanceof A.AST_Node) all(v, p + "." + prop, a2, acc);
    else if (Array.isArray(v)) v.forEach((e, i) => { if (e instanceof A.AST_Node) all(e, p + "." + prop + "[" + i + "]", a2, acc); });
  }
  return acc;
}
const num = (x) => (Number.isFinite(x) ? x : String(x));
const run = (f) => { try { return num(f()); } catch (e) { return "ERR:" + e.message; } };

for (const file of process.argv.slice(3)) {
  const text = fs.readFileSync(file, "utf8");
  let ast, module = false;
  // `tryParse` applies the `//@mutate` line of an input, to size trees the parser never builds
  ast = tryParse(text, false);
  if (!ast) { ast = tryParse(text, true); module = true; }
  if (!ast) { console.error("skip", file); continue; }
  const astJson = dump.node(ast);
  const list = all(ast, "$", [], []);
  const res = { module, ast: astJson, cpp_static: {}, sizes: { A: {}, C: {}, D: {}, A2: {}, B1: {}, B2: {} }, unm: {} };
  for (const [p, n, anc] of list) {
    if (n instanceof A.AST_ClassPrivateProperty) res.cpp_static[p] = n.static;
    res.sizes.A[p] = run(() => n.size());
    res.sizes.C[p] = run(() => n.size(undefined, anc));
    res.sizes.D[p] = run(() => n.size(undefined, anc.concat([n])));
  }
  let scoped = true;
  try { ast.figure_out_scope({}); } catch (e) { scoped = false; res.scope_error = e.message; }
  if (scoped) {
    for (const [p, n, anc] of list) {
      res.sizes.A2[p] = run(() => n.size());
      if (n instanceof A.AST_Symbol && n.thedef) res.unm[p] = OPTS.map((o) => !!n.thedef.unmangleable(o));
      OPTS.forEach((o, i) => { res.sizes["B" + (i + 1)][p] = run(() => n.size({ _mangle_options: o, stack: anc })); });
    }
  } else { delete res.sizes.A2; delete res.sizes.B1; delete res.sizes.B2; }
  const name = path.basename(path.dirname(file)) + "__" + path.basename(file) + ".json";
  fs.writeFileSync(path.join(out, name), JSON.stringify(res));
}
