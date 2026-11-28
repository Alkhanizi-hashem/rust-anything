import fs from "node:fs";
import path from "node:path";
const root = process.argv[2], out = process.argv[3];
const walk = (d, acc = []) => { for (const e of fs.readdirSync(d, { withFileTypes: true })) { const p = path.join(d, e.name); if (e.isDirectory()) { if (e.name !== "test" && e.name !== "tests") walk(p, acc); } else if (/\.(c|m)?js$/.test(e.name) && !/\.min\./.test(e.name)) acc.push(p); } return acc; };
let files = walk(path.join(root, "node_modules")).filter(f => { const s = fs.statSync(f).size; return s > 300 && s < 40000; }).sort();
// deterministic spread
const step = Math.max(1, Math.floor(files.length / 160)); files = files.filter((_, i) => i % step === 0).slice(0, 160);
const opts = [["-c", "-m"], ["-m"], ["-c"], ["-b"], ["-c", "passes=2", "-m"], ["-m", "--toplevel", "-c"], ["-c", "-m", "--ecma", "2020"], ["--module", "-c", "-m"]];
const lines = [];
let i = 0;
for (const f of files) {
  const src = fs.readFileSync(f, "utf8");
  const o = opts[i % opts.length]; i++;
  lines.push(JSON.stringify({ name: `real-${String(i).padStart(3, "0")}-${o.join("").replace(/[^a-z0-9]/gi, "")}`, args: o, stdin: src }));
}
const snippets = {
  arrow: "const f = (a, b) => a + b; console.log(f(1, 2));",
  classes: "class A { #p = 1; static s = 2; get x() { return this.#p } } console.log(new A().x);",
  template: "const n = 5; console.log(`n is ${n + 1} and ${`nested ${n}`}`);",
  deadcode: "function f(){ if (false) { a() } else { b() } return 1; c() } f();",
  consts: "var a = 1 + 2 * 3; var b = 'x' + 'y'; var c = !0; console.log(a, b, c);",
  loops: "for (var i = 0; i < 3; i++) { if (i == 1) continue; console.log(i) } while(false){}",
  unicode: "var s = 'héllo wörld 😀 \\u00e9'; console.log(s.length, /\\p{L}+/u.test(s));",
  asyncgen: "async function* g(){ yield 1; await 2 } (async()=>{ for await (const x of g()) console.log(x) })();",
  destruct: "const {a, b: [c, ...d], ...e} = obj; console.log(a, c, d, e);",
  optchain: "console.log(a?.b?.[c]?.(d) ?? 0, x ||= 1, y &&= 2, z ??= 3);",
  regex: "console.log(/a(?<n>b)\\k<n>/.test('abb'), 'x'.replace(/x/g, '$&$&'));",
  bigint: "console.log(10n ** 20n, 0x1fn, 1_000_000);",
  labels: "outer: for (;;) { inner: for (;;) { break outer } }",
  switch: "switch (x) { case 1: a(); break; case 2: case 3: b(); default: c() }",
  trycatch: "try { a() } catch { b() } finally { c() }",
  syntaxerr: "var = ;",
  syntaxerr2: "function (",
  empty: "",
  comments: "/*! keep */ // gone\nvar a = 1; /* @preserve */ var b = 2;",
  strict: "'use strict'; function f(){ 'use strict'; return this } f();",
  inline: "function sq(x){return x*x} console.log(sq(3), sq(4));",
  evalscope: "function f(a){ eval('a'); var longname = 1; return longname } f();",
  gen: "function* g(){ const x = yield 1; yield* [x, 2] } console.log([...g()]);",
  sequence: "a(), b(), c(); if (x) { y() } else { z() }",
  comma: "var a = (1, 2, 3); console.log(a);",
  getset: "var o = { get a(){ return 1 }, set a(v){}, ['c'+1]: 2, async m(){}, *g(){} };",
  importexp: "import {a as b} from 'm'; export default function(){ return b } export const z = 1;",
  dynimport: "import('x').then(m => m.default); console.log(import.meta.url);",
  toplevelawait: "await Promise.resolve(1); export {};",
  numbers: "console.log(0.1+0.2, 1e21, 1/3, 0b101, 0o17, 1.0, .5, 5., 0xFF);",
};
const sopts = [["-c", "-m"], ["-b"], ["-m", "--toplevel"], ["--module", "-c", "-m"], ["-c", "pure_getters,unsafe=true", "-m"]];
let j = 0;
for (const [k, v] of Object.entries(snippets)) for (let m = 0; m < sopts.length; m++) {
  const o = sopts[m];
  lines.push(JSON.stringify({ name: `snip-${k}-${m}`, args: o, stdin: v }));
}
// CLI behaviors
for (const a of [["--help"], ["--version"], ["--nope"], ["-c", "foo=bar"], ["-m", "reserved=[a,b]"], ["--format", "ascii_only"], ["-b", "indent_level=2"], ["--comments", "all", "-c"], ["--ecma", "5"], ["--keep-fnames", "-m"], ["--safari10", "-m"], ["-O", "quote_style=1", "-c"], ["--mangle-props", "-c"], ["--mangle-props", "regex=/^_/"], ["--source-map", "-c"]])
  lines.push(JSON.stringify({ name: `cli-${a.join("").replace(/[^a-z0-9]/gi, "")}`, args: a, stdin: "var _x = function(){ return 1 }; console.log(_x(), {_a:1, b:2}.foo);" }));
fs.writeFileSync(out, lines.join("\n") + "\n");
console.log(lines.length, "inputs");
