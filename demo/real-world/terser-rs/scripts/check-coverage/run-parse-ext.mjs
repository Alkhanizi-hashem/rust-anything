// node run-parse-ext.mjs: parse options the table-driven harness cannot carry: `toplevel` (the bodies of several
// files merged into one AST_Toplevel, as minify() does) and `filename` (in the tokens' `file` and in the error).
// Terser's parse() runs in this process; the port is dump_ast_ext (DUMP_AST_EXT env).
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { load, dumper } from "../check-parse/dump-ast.mjs";
const ROOT = process.env.TERSER_ROOT || "/tmp/work2/terser";
const BIN = process.env.DUMP_AST_EXT;
const { A, P } = await load(ROOT);
const D = dumper(A);
const norm = (v) => JSON.stringify(v, (k, x) => (x && typeof x === "object" && !Array.isArray(x) ? Object.fromEntries(Object.keys(x).sort().map((k) => [k, x[k]])) : x));
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "pe-"));
const cases = [
  // [first file, second file, options]
  ["var a = 1;", "var b = 2;", {}],
  ["", "x", {}],
  ["x", "", {}],
  ["'use strict'; a", "b", {}],
  ["a", "'use strict'; b", {}],
  ["function f() {}", "f()", { module: true }],
  ["import a from 'a'", "export {a}", { module: true }],
  ["a ++", "b }", {}],
  ["a }", "b", {}],
  ["a", "b ++ ++", {}],
  ["// c1\nx", "/* c2 */ y // c3", {}],
  ["#!/usr/bin/env node\nx", "#!/other\ny", {}],
  ["return 1", "return 2", { bare_returns: true }],
  ["a", "b", { strict: true }],
  ["a", "b c", { filename: "second.js" }],
  ["a", "b", { filename: "second.js" }],
  ["a b", "c", { filename: "second.js" }],
  ["a", "var 'x'", { filename: "dir/second.js" }],
  ["a", "`unterminated", { filename: "t.js" }],
  ["a", "/unterminated", { filename: "r.js" }],
  ["a", "1__0", { filename: "n.js" }],
  ["a", "'\\u{110000}'", { filename: "n.js" }],
  ["x = 1", "y = 2; z = 3", { expression: true }],
  ["a", "b, c", { expression: true, filename: "e.js" }],
  ["a", "b; c", { expression: true, filename: "e.js" }],
];
let ok = 0, bad = 0;
for (const [first, second, o] of cases) {
  const jsOpts = { ...o };
  let js;
  try {
    const firstFile = "first.js";
    const t = P.parse(first, { ...o, filename: firstFile, toplevel: undefined });
    js = { tree: D.node(P.parse(second, { ...jsOpts, toplevel: t })) };
  } catch (e) {
    js = e && e.name === "SyntaxError" && typeof e.line === "number" ? { error: { message: e.message, line: e.line, col: e.col, pos: e.pos, filename: e.filename ?? null } } : { error: { message: String(e && e.name) + ": " + String(e && e.message), internal: true } };
  }
  fs.writeFileSync(path.join(tmp, "first.js"), first);
  const args = ["--toplevel-from", path.join(tmp, "first.js")];
  if (o.module) args.push("--module"); if (o.expression) args.push("--expression"); if (o.strict) args.push("--strict"); if (o.bare_returns) args.push("--bare-returns");
  if (o.filename) args.push("--filename", o.filename);
  const r = spawnSync(BIN, args, { input: second });
  const rs = JSON.parse(r.stdout.toString() || "{}");
  // the first file's name is a temp path here, and "first.js" in the JS run: compare modulo that name
  const fix = (x) => JSON.parse(JSON.stringify(x).split(JSON.stringify(path.join(tmp, "first.js")).slice(1, -1)).join("first.js"));
  const a = norm(js.tree ? js : { error: js.error }), b = norm(fix(rs.error ? { error: rs.error } : { tree: rs }));
  const want = js.tree ? norm({ tree: js.tree }) : js.error.filename === "first.js" ? norm({ error: { first: js.error.message } }) : a;
  const got = rs.error ? norm({ error: rs.error }) : norm({ tree: fix(rs) });
  if (want === got) ok++; else { bad++; console.log("MISMATCH", JSON.stringify([first, second, o]), "\n  js:", want.slice(0, 300), "\n  rs:", got.slice(0, 300)); }
}
console.log(`parse-ext: ${cases.length} cases, ${ok} identical, ${bad} different`);
process.exit(bad ? 1 : 0);
