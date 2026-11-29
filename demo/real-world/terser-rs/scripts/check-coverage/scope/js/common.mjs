import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

export const T = "/tmp/work2/terser";
const imp = (p) => import(pathToFileURL(path.join(T, p)).href);
export const A = await imp("lib/ast.js");
export const P = await imp("lib/parse.js");
export const S = await imp("lib/scope.js");
await imp("lib/output.js");
export const PM = await imp("lib/propmangle.js");
export const TR = await imp("lib/transform.js");
export const EQ = await imp("lib/equivalent-to.js");
const D = await import(pathToFileURL(new URL("../dump-ast.mjs", import.meta.url).pathname).href);
export const dumper = D.dumper(A);

export const CORPUS = "/tmp/work/corpus";
export function corpusFiles() {
  const out = [];
  for (const g of ["real", "snip", "lib", "big", "extra"]) {
    const dir = g === "extra" ? (process.env.COV_EXTRA || new URL("../inputs/extra", import.meta.url).pathname) : path.join(CORPUS, g);
    for (const f of fs.readdirSync(dir).sort()) {
      if (f.endsWith(".js")) out.push({ id: g + "__" + f.replace(/\.js$/, ""), group: g, file: path.join(dir, f) });
    }
  }
  return out;
}

// A first line `//@mutate <js>` (the rest of that line is a function body over `A`, `P`, `tree` and `nodes`, the
// nodes of the tree before the change) changes the
// parsed tree before anything else sees it, to build trees the parser never makes (a label used twice, an
// `export` inside a function...). Both sides dump the tree after the change.
export function tryParse(text, module) {
  try {
    const tree = P.parse(text, { module });
    const m = /^\/\/@mutate (.*)\n/.exec(text);
    if (m) new Function("A", "P", "tree", "nodes", m[1])(A, P, tree, walkNodes(tree));
    return tree;
  } catch (e) { return null; }
}

// parse like the task says: module:false, fall back to module:true
export function parseBoth(text) {
  let main = tryParse(text, false), mainModule = false;
  if (!main) { main = tryParse(text, true); mainModule = true; }
  let mod = mainModule ? main : tryParse(text, true);
  return { main, mainModule, modText: text, hasModule: !!mod };
}

export function walkNodes(toplevel) {
  const nodes = [];
  const tw = new A.TreeWalker(node => { nodes.push(node); });
  toplevel.walk(tw);
  return nodes;
}

// ---- canonical dump of scope data
export function canon(toplevel) {
  const nodes = walkNodes(toplevel);
  const idx = new Map();
  nodes.forEach((n, i) => idx.set(n, i));
  const scopeLabel = new Map();
  nodes.forEach((n, i) => {
    if (n instanceof A.AST_Scope) scopeLabel.set(n, "s" + i);
    if (n.block_scope instanceof A.AST_Scope && !scopeLabel.has(n.block_scope)) scopeLabel.set(n.block_scope, "b" + i);
  });
  const U = "__u__";
  const lab = (s) => s === undefined ? U : s === null ? null : (scopeLabel.get(s) ?? "?");
  const ref = (n) => n === undefined ? U : n === null ? null : (typeof n !== "object" ? String(n) : idx.has(n) ? idx.get(n) : "x:" + n.TYPE + ":" + (n.name ?? ""));
  const fix = (v) => v === undefined ? U : (typeof v === "function" ? "fn" : v instanceof A.AST_Node ? ref(v) : v);
  const dd = (d) => ({
    id: d.id, name: d.name, orig: d.orig.map(ref), refs: d.references.map(ref), global: d.global, undeclared: d.undeclared,
    export: d.export, scope: lab(d.scope), mangled: d.mangled_name === undefined ? U : d.mangled_name, init: fix(d.init),
    fixed: fix(d.fixed), eliminated: d.eliminated, assignments: d.assignments, replaced: d.replaced, escaped: d.escaped,
    recursive_refs: d.recursive_refs, single_use: fix(d.single_use), chained: d.chained, direct_access: d.direct_access,
    should_replace: fix(d.should_replace),
  });
  const ds = (s) => ({
    parent: lab(s.parent_scope),
    vars: s.variables ? Array.from(s.variables.entries()).map(([k, d]) => [k, dd(d)]) : U,
    enclosed: s.enclosed ? s.enclosed.map(d => d.id) : U,
    uses_with: fix(s.uses_with), uses_eval: fix(s.uses_eval), uses_arguments: fix(s.uses_arguments),
    screwy: fix(s.screwy_argnames_scope), cname: fix(s.cname), bs: !!s._block_scope,
    ...(s instanceof A.AST_Toplevel ? { globals: s.globals ? Array.from(s.globals.entries()).map(([k, d]) => [k, dd(d)]) : U } : {}),
  });
  const recs = [];
  nodes.forEach((n, i) => {
    const r = {};
    if (n instanceof A.AST_Scope) r.s = ds(n);
    if (n.block_scope instanceof A.AST_Scope) r.b = ds(n.block_scope);
    if (n instanceof A.AST_Symbol) {
      const y = { name: n.name, scope: lab(n.scope) };
      if (n.thedef instanceof S.SymbolDef) y.def = n.thedef.id; else y.def = ref(n.thedef);
      if (n instanceof A.AST_Label) { y.refs = n.references.map(ref); y.mangled = fix(n.mangled_name); }
      r.y = y;
    }
    if (Object.keys(r).length) recs.push([i, n.TYPE, r]);
  });
  return recs;
}

export const SCOPE_COMBOS = [
  { name: "scope", scope: {} },
  { name: "scope-ie8", scope: { ie8: true } },
  { name: "scope-safari10", scope: { safari10: true } },
  { name: "scope-module", scope: { module: true }, ast: "m" },
];
const M = (name, mangle, extra = {}) => ({ name, mangle, ...extra });
const CACHE_LETTERS = "etaoinsrhlcdumfpgwybvkxjqzEA$_".split("").map((c, i) => ["k" + i, c]).concat([["x", "q"], ["f", "r"], ["a", "x"], ["foo", "foo"]]);
export const COMBOS = [
  ...SCOPE_COMBOS,
  M("m", {}), M("m-toplevel", { toplevel: true }), M("m-keep_fnames", { keep_fnames: true }),
  M("m-reserved", { reserved: ["a", "b"] }), M("m-eval", { eval: true }), M("m-module", { module: true }, { ast: "m" }),
  M("m-ie8", { ie8: true }), M("m-safari10", { safari10: true }),
  M("m-keep_all", { toplevel: true, keep_fnames: true, keep_classnames: true }),
  M("m-keep_re", { toplevel: true, keep_fnames: "re:^f", keep_classnames: "re:^C" }),
  M("m-cache", { toplevel: true, cache: { props: [["x", "zz"], ["y", "yy"]] } }),
  M("cf", {}, { cf: true }), M("cf-toplevel", { toplevel: true }, { cf: true }),
  M("cf-keep_fnames", { keep_fnames: true, toplevel: true }, { cf: true }),
  M("cf-ie8", { ie8: true, toplevel: true }, { cf: true }), M("cf-props", { toplevel: true, properties: true }, { cf: true }),
  M("cf-module", { module: true }, { cf: true, ast: "m" }),
  M("expand", { toplevel: true }, { expand: true }), M("expand-keep", { keep_fnames: true }, { expand: true }),
  // the cache holds single letters, so the mangler meets names it already handed out
  M("m-cache-letters", { toplevel: true, cache: { props: CACHE_LETTERS } }),
  M("m-cache-letters-nt", { cache: { props: CACHE_LETTERS } }),
  M("m-cache-none", { toplevel: true, cache: {} }),
  M("m-keep-cache", { toplevel: true, keep_fnames: true, keep_classnames: true, cache: { props: CACHE_LETTERS } }),
  M("m-nth", { toplevel: true, nth: "custom" }), M("m-nth-keep", { toplevel: true, nth: "custom", keep_fnames: true }),
  M("cf-nth", { toplevel: true, nth: "custom" }, { cf: true }),
  M("cf-nth-props", { toplevel: true, nth: "custom", properties: true }, { cf: true }),
  M("expand-cache", { toplevel: true, cache: { props: CACHE_LETTERS } }, { expand: true }),
  M("expand-cache-names", { toplevel: true, cache: { props: [["x", "x"], ["f", "f"], ["a", "a"], ["b", "b"], ["foo", "foo"]] } }, { expand: true }),
  M("expand-nth", { toplevel: true, nth: "custom" }, { expand: true }),
  M("expand-reserved", { toplevel: true, reserved: ["e", "t", "a", "n", "o"] }, { expand: true }),
  M("expand-ie8", { toplevel: true, ie8: true }, { expand: true }),
  M("expand-eval", { toplevel: true, eval: true, keep_classnames: true }, { expand: true }),
  M("expand-module", { module: true }, { expand: true, ast: "m" }),
  M("m-reserved-str", { reserved: "a", toplevel: true }),
  M("m-reserved-set", { reserved: ["a", "e", "t"], reserved_set: true, toplevel: true }),
  { name: "sub-ok", sub: "ok" }, { name: "sub-bad", sub: "bad" }, { name: "sub-ie8", sub: "ok", scope: { ie8: true } },
];

function mkOptions(o) {
  if (!o) return o;
  const r = { ...o };
  for (const k of ["keep_fnames", "keep_classnames"]) if (typeof r[k] === "string") r[k] = new RegExp(r[k].slice(3));
  if (r.cache) r.cache = r.cache.props ? { props: new Map(r.cache.props) } : {};
  if (r.reserved_set) { r.reserved = new Set(r.reserved); delete r.reserved_set; }
  if (r.nth === "custom") { r.nth_identifier = { get: (n) => "q" + n }; delete r.nth; }
  return r;
}

// Run one combo on a fresh tree. `events` (for cf): { text, hooks: [walk indices] } is produced here.
export function runCombo(toplevel, combo) {
  S.SymbolDef.next_id = 1;
  S.base54.reset(); S.base54.sort();
  const out = {};
  try {
    if (combo.scope) { toplevel.figure_out_scope(mkOptions(combo.scope)); }
    if (combo.sub) {
      if (!combo.scope) toplevel.figure_out_scope({});
      const lam = walkNodes(toplevel).find((n) => n instanceof A.AST_Lambda);
      if (lam) {
        if (combo.sub === "ok") lam.figure_out_scope({}, { parent_scope: lam.parent_scope, toplevel });
        else lam.figure_out_scope({});
      }
    }
    if (combo.mangle) {
      const o = mkOptions(combo.mangle);
      toplevel.figure_out_scope(o);
      if (combo.expand) {
        toplevel.expand_names(o);
        out.chars = Array.from({ length: 200 }, (_, i) => S.base54.get(i));
      } else {
        if (combo.cf) {
          const log = [];
          const nth = { get: S.base54.get, reset: S.base54.reset, sort: S.base54.sort, consider(s, d) { log.push([d === 1 ? "<TEXT>" : s, d]); S.base54.consider(s, d); } };
          if (!o.nth_identifier) o.nth_identifier = nth;   // a custom one (only `get`) stays
          toplevel.compute_char_frequency(o);
          out.consider = log;
        }
        toplevel.mangle_names(o);
        out.chars = Array.from({ length: 200 }, (_, i) => S.base54.get(i));
      }
      if (o.cache && o.cache.props) out.cache = Array.from(o.cache.props.entries());
    }
    out.dump = canon(toplevel);
  } catch (e) {
    out.error = { kind: e.name, message: e.message, str: e.line !== undefined ? `${e.message} (line: ${e.line}, col: ${e.col})` : e.message };
  }
  return out;
}

// events for char frequency: the printed text and the nodes whose print() ran
export function events(toplevel) {
  S.SymbolDef.next_id = 1;
  try { toplevel.figure_out_scope({}); } catch (e) { return { text: "", hooks: [] }; }
  const nodes = walkNodes(toplevel);
  const idx = new Map(); nodes.forEach((n, i) => idx.set(n, i));
  const proto = A.AST_Node.prototype;
  const hooks = [];
  proto.print = function (stream, force_parens) { this._print(stream, force_parens); hooks.push(idx.has(this) ? idx.get(this) : -1); };
  let text;
  try { text = toplevel.print_to_string(); } finally { proto.print = proto._print; }
  return { text, hooks };
}

export function writeCombos(file) { fs.writeFileSync(file, JSON.stringify(COMBOS)); }
