import fs from "node:fs";
const D = await import(new URL("../scope/dump-ast.mjs", import.meta.url).href);
const { A, P } = await D.load("/tmp/work2/terser");
const N = await import(new URL("./native-objects.copy.mjs", import.meta.url).href);
const I = await import("/tmp/work2/terser/lib/compress/inference.js");
await import("/tmp/work2/terser/lib/scope.js");
const dump = D.dumper(A);

const ES = [undefined, 5, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023, 2024, 2025, 2026, 2030];
const configs = [];
for (const u of [false, true]) for (const es of ES) configs.push({ unsafe: u, es });
const mk = (cfg) => {
  const c = {
    option: (k) => (k === "unsafe" ? cfg.unsafe : k === "builtins_ecma" ? cfg.es : undefined),
  };
  c.is_pure_native_fn = N.is_pure_native_fn(c);
  c.is_pure_native_static_fn = N.is_pure_native_static_fn(c);
  return c;
};
const out = { configs, tables: [], pure_prop_access_globals: Array.from(N.pure_prop_access_globals) };
for (const cfg of configs) {
  const c = mk(cfg);
  out.tables.push({
    pure_access_globals: N.pure_access_globals(c).dump(),
    is_pure_native_fn: c.is_pure_native_fn.dump(),
    is_pure_native_method: N.is_pure_native_method(c).dump(),
    is_pure_native_static_fn: c.is_pure_native_static_fn.dump(),
    is_pure_native_static_property: N.is_pure_native_static_property(c).dump(),
  });
}
// calls
const all = new Set(["Foo", "foo", "Object", "Reflect", "Intl"]);
for (const t of out.tables) {
  for (const w of t.pure_access_globals) all.add(w);
  for (const w of t.is_pure_native_fn) all.add(w);
  for (const [k] of t.is_pure_native_static_fn) all.add(k);
}
const argShapes = ["", "0", "5", "-1", "4294967295", "4294967296", "1.5", "[]", "[1,2]", "{}", "n7", "nneg", "arr", "unk", "1, 2", "[], 1", "x => 1", "'s'"];
const stmts = [];
for (const g of all) for (const a of argShapes) {
  stmts.push(`${g}(${a});`, `new ${g}(${a});`, `globalThis.${g}(${a});`, `new globalThis.${g}(${a});`);
}
const statics = ["isArray", "of", "abs", "now", "isView", "keys", "create", "is", "isNaN", "fromCharCode", "asIntN", "revocable", "has", "withResolvers", "isError", "escape", "fromCodePoint", "foo", "hasOwn", "getPrototypeOf", "trunc", "f16round", "E", "PI"];
for (const g of all) for (const m of statics) {
  stmts.push(`${g}.${m}(1);`, `globalThis.${g}.${m}(1);`, `globalThis.${m}(1);`, `${g}.x.${m}(1);`);
}
stmts.push("(f())(1);", "a.b.c(1);", "(1,Array)(3);", "var Map; new Map([]);", "function ff(Array, Math){ Array(3); Math.abs(1); new Set([]); }", "(void 0)(1);", "a['b'](1);", "Math['abs'](1);", "globalThis.globalThis.Array(1);", "globalThis.Array.of(1);", "globalThis.globalThis(1);", "new Array(...x);", "Array(n7, 2);");
const ast = P.parse(stmts.join("\n"));
const astJson = dump.node(ast);
ast.figure_out_scope({});
// paths of calls
const calls = [];
(function walk(n, p) {
  if (n instanceof A.AST_Call) calls.push([p, n]);
  for (const prop of n.CTOR.PROPS) {
    if (["scope", "parent_scope", "thedef", "variables", "globals", "enclosed", "references", "block_scope", "exported_definition", "uses_arguments", "uses_eval", "uses_with", "cname", "screwy_argnames_scope", "start", "end", "_annotations"].includes(prop)) continue;
    const v = n[prop];
    if (v instanceof A.AST_Node) walk(v, p + "." + prop);
    else if (Array.isArray(v)) v.forEach((e, i) => e instanceof A.AST_Node && walk(e, p + "." + prop + "[" + i + "]"));
  }
})(ast, "$");
// fixed_value stub
A.AST_SymbolRef.prototype.fixed_value = function () {
  if (this.name === "n7") return new A.AST_Number({ value: 7 });
  if (this.name === "nneg") return new A.AST_Number({ value: -3 });
  if (this.name === "arr") return new A.AST_Array({ elements: [] });
  return undefined;
};
const undeclared = {};
(function walk(n, p) {
  if (n instanceof A.AST_SymbolRef) undeclared[p] = !!I.is_undeclared_ref(n);
  for (const prop of n.CTOR.PROPS) {
    if (["scope", "parent_scope", "thedef", "variables", "globals", "enclosed", "references", "block_scope", "exported_definition", "uses_arguments", "uses_eval", "uses_with", "cname", "screwy_argnames_scope", "start", "end", "_annotations"].includes(prop)) continue;
    const v = n[prop];
    if (v instanceof A.AST_Node) walk(v, p + "." + prop);
    else if (Array.isArray(v)) v.forEach((e, i) => e instanceof A.AST_Node && walk(e, p + "." + prop + "[" + i + "]"));
  }
})(ast, "$");
out.ast = astJson;
out.undeclared = undeclared;
out.calls = calls.map(([p]) => p);
out.results = configs.map((cfg) => {
  const c = mk(cfg);
  return calls.map(([, n]) => N.is_pure_builtin_call(c, n));
});
fs.writeFileSync("native.json", JSON.stringify(out));
console.log("configs", configs.length, "calls", calls.length, "true results", out.results.flat().filter(Boolean).length);
