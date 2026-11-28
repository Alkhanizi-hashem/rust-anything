// node gen-synth.mjs <terser clone> <cases dir> : trees built by hand (no tokens, as the compressor builds
// them): values the parser never produces (negative numbers, NaN, Infinity, odd regexp flags, ...).
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL, fileURLToPath } from "node:url";
process.env.RUST_ANYTHING_UNIT_UTILS = "original";
const here = path.dirname(fileURLToPath(import.meta.url));
const [root, outdir] = process.argv.slice(2);
const A = await import(pathToFileURL(path.join(path.resolve(root), "lib/ast.js")).href);
await import(pathToFileURL(path.join(path.resolve(root), "lib/output.js")).href);
await import(pathToFileURL(path.join(path.resolve(root), "lib/scope.js")).href);
const { dumper } = await import(pathToFileURL(path.join(here, "dump-ids.mjs")).href);
const optsets = JSON.parse(fs.readFileSync(path.join(here, "optsets.json"), "utf8"));
const jsOpts = (o) => { const r = { ...o }; if (r.comments && typeof r.comments === "object") r.comments = new RegExp(...r.comments.$regex); return r; };
const N = (c, p) => new A["AST_" + c](p || {});
const num = (v) => N("Number", { value: v });
const sym = (n) => N("SymbolRef", { name: n });
const st = (e) => N("SimpleStatement", { body: e });
const top = (...b) => N("Toplevel", { body: b });
const dot = (e, p) => N("Dot", { expression: e, property: p });
const mkcases = () => {
const cases = [];
for (const v of [-1, -1.5, -0, 0, 0.5, NaN, Infinity, -Infinity, 1e21, 1e-7, 123456789012345680000, 2 ** 60, 2 ** 53 + 2, 5e-324, 1.7976931348623157e308, -1e21, 0.1, 100, 1e3, 4294967296]) {
  cases.push(top(st(dot(num(v), "a"))), top(st(N("Binary", { operator: "+", left: num(v), right: num(v) }))), top(st(N("Sub", { expression: num(v), property: num(v) }))), top(st(N("UnaryPrefix", { operator: "-", expression: num(v) }))));
}
for (const v of ["1", "-1", "0x10", "123456789012345678901234567890"]) cases.push(top(st(dot(N("BigInt", { value: v }), "a"))), top(st(N("BigInt", { value: v, raw: v + "n" }))));
for (const a of [N("Null"), N("True"), N("False"), N("NaN"), N("Infinity"), N("Undefined"), N("This"), N("Super"), N("Hole"), N("NewTarget"), N("ImportMeta")]) cases.push(top(st(dot(a, "a"))), top(st(N("Array", { elements: [a, a] }))));
for (const [s, f] of [["a", ""], ["a", "gi"], ["a", "yvgdsimu"], ["a/b", "g"], ["a\nb", ""], ["a\\\nb", ""], ["\0", ""], ["</script>", ""], ["< /script", ""], ["a", "zg"], [" ", "u"]]) cases.push(top(st(N("RegExp", { value: { source: s, flags: f } }))), top(st(N("Binary", { operator: "in", left: N("RegExp", { value: { source: s, flags: f } }), right: sym("a") }))), top(st(N("Binary", { operator: "+", left: N("RegExp", { value: { source: s, flags: f } }), right: sym("a") }))));
for (const s of ["a", "a'b", 'a"b', "\n", "é", "😀", "\ud800", "\udc00x", " ", "</script>", "\0", "a\0" + "1"]) {
  for (const q of ["", "'", '"']) cases.push(top(st(N("String", { value: s, quote: q })), st(N("Directive", { value: s, quote: q }))), top(N("Directive", { value: s, quote: q }), st(N("String", { value: s, quote: q }))));
}
cases.push(top(st(N("Object", { properties: [N("ObjectKeyVal", { key: "a b", value: num(1), quote: '"' }), N("ObjectKeyVal", { key: "if", value: num(1), quote: "" }), N("ObjectKeyVal", { key: "0.0001", value: num(1) }), N("ObjectKeyVal", { key: "1e+21", value: num(1) }), N("ObjectKeyVal", { key: "Infinity", value: num(1) }), N("ObjectKeyVal", { key: sym("k"), value: num(1) }), N("ObjectKeyVal", { key: "é", value: num(1) }), N("ObjectKeyVal", { key: "\u{1d49c}", value: num(1) }), N("ObjectKeyVal", { key: "x‌y", value: num(1) }), N("ObjectKeyVal", { key: "า", value: num(1) })] }))));
for (const nm of ["é", "\u{1d49c}", "a‌b", "าa", "\u{1e030}", "℘", "℮", "$", "_·", "·a", "a·", "\ud800"]) cases.push(top(st(sym(nm))), top(st(dot(sym("a"), nm))), top(N("Var", { definitions: [N("VarDef", { name: N("SymbolVar", { name: nm }), value: null })] })));
cases.push(top(st(N("Call", { expression: dot(sym("a"), "b"), args: [] }))), top(st(N("New", { expression: sym("a"), args: [] }))), top(st(N("Sequence", { expressions: [sym("a"), sym("b")] }))), top(st(N("Conditional", { condition: sym("a"), consequent: sym("b"), alternative: sym("c") }))));
// a Number as `value` of a Return, an Arrow with an object body, a function that is the first thing of a statement
cases.push(top(st(N("Function", { argnames: [], body: [] }))), top(st(N("Arrow", { argnames: [sym("a")], body: [N("Return", { value: N("Object", { properties: [] }) })] }))), top(N("Defun", { name: N("SymbolDefun", { name: "f" }), argnames: [], body: [N("Return", { value: null })] })));
return cases;
};
const cases = mkcases();
let n = 0;
for (let ci = 0; ci < cases.length; ci++) {
  const t = cases[ci];
  const dir = path.join(outdir, "synth__" + String(n++).padStart(4, "0"));
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, "ast.json"), JSON.stringify(dumper(A).node(t)));
  const expected = optsets.map((o) => { try { return { ok: mkcases()[ci].print_to_string(jsOpts(o)) }; } catch (e) { return { err: String(e && e.message || e) }; } });
  fs.writeFileSync(path.join(dir, "expected.json"), JSON.stringify(expected));
}
console.error(`generated ${n} synthetic inputs`);
