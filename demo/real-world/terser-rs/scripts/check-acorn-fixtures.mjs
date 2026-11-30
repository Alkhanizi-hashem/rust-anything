// Writes the fixtures of core/tests/acorn.rs:
//   core/tests/fixtures/acorn_trees.jsonl: a snippet, the options, and what acorn 8.15 (Node) returns for it
//     (the tree as JSON, or the SyntaxError's message, pos, loc and raisedAt);
//   core/tests/fixtures/acorn_cli.jsonl: a program, and for each option set the code and the source map
//     `terser -p acorn` writes in Node (null where it fails, with the first line of stderr).
//   core/tests/fixtures/acorn_broad.jsonl: `[snippet, sourceType, ecmaVersion, digest]` for a few thousand more
//     snippets (`scripts/acorn-digest.mjs`: a hash of the tree or of the error), sourceType 2 meaning that
//     script and module give the same digest. The snippets are the ones already in the file, plus the
//     lists in the files named after `--add` (JSON arrays of snippets, or of [snippet, [ecmaVersion, ...]]).
// The snippets of the first file are in scripts/acorn-fixture-snippets.json: for every error message acorn can
// raise and every node shape it can build, the shortest snippet found among ~3,300 hand-written ones.
// Usage: node scripts/check-acorn-fixtures.mjs <terser checkout> <output dir> [--add list.json ...]
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { digest, errorDigest } from "./acorn-digest.mjs";

const root = process.argv[2];
const outDir = process.argv[3] && !process.argv[3].startsWith("--") ? process.argv[3] : "core/tests/fixtures";
const adds = process.argv.flatMap((a, i) => (a === "--add" ? [process.argv[i + 1]] : []));
const here = dirname(fileURLToPath(import.meta.url));
const acorn = createRequire(join(root, "package.json"))("acorn");
const terser = join(root, "bin/terser");
const bigintAsNull = (k, v) => (typeof v === "bigint" ? null : v);

const snippets = JSON.parse(readFileSync(join(here, "acorn-fixture-snippets.json"), "utf8")).map(([src, module]) => [src, !!module, 2024]);

// more code, other language levels, line terminators, astral characters
const program = [
    "// header comment",
    "'use strict';",
    "import fs, { readFile as rf } from 'node:fs';",
    "export const answer = 42, list = [1, 2, , 4];",
    "export default class Shape extends Base {",
    "  #id = 0; static count = 0;",
    "  static { Shape.count = 1; }",
    "  constructor(w, h = w) { super(); this.w = w; this.h = h; }",
    "  get area() { return this.w * this.h; }",
    "  async *items() { for await (const x of this.src) yield x?.v ?? 0; }",
    "  has(o) { return #id in o; }",
    "}",
    "const re = /(?<y>\\d{4})-(?<m>\\d\\d)/u, big = 10_000n, tag = String.raw`a${1 + 1}b\\n`;",
    "label: for (const [k, { v = 1, ...rest }] of Object.entries(o)) { if (!v) continue label; else break label; }",
    "const { a, b: [c, ...d], ...e } = await import('./x.js', { with: { type: 'json' } });",
    "x ||= y &&= z ??= w; console.log(import.meta.url, new.target ?? typeof void 0);",
].join("\n");
const trees = [
    ...snippets,
    [program, true, 2024],
    [program.replace(/\n/g, "\r\n"), true, 2024],
    [program.replace(/\n/g, " "), true, 2024],
    ["var s = '  ', t = `a b\r\nc\rd`, 𝒜 = '😀\\u{1F600}\\ud83d\\ude00';\n\t\tvar  x = 1;", false, 2024],
    ["#!/usr/bin/env node\nfoo(); /* a\n b */ bar()", false, 2024],
    ["<!-- html\nfoo()\n--> html\nbar()", false, 2024],
    ["var a = 1;", false, 3],
    ["var let = 1; var yield = 2; var enum_ = 3", false, 5],
    ["var enum = 1", false, 5],
    ["let a = 1", false, 5],
    ["a => 1", false, 5],
    ["(a, b) => a ** b", false, 6],
    ["async function f(){ await 1 }", false, 7],
    ["async function f(){ await 1 }", false, 8],
    ["a?.b", false, 10],
    ["a?.b ?? c", false, 11],
    ["a ||= b", false, 11],
    ["a ||= b", false, 12],
    ["class A { #a = 1 }", false, 12],
    ["class A { #a = 1 }", false, 13],
    ["class A { static { } }", false, 12],
    ["await 1", true, 12],
    ["await 1", true, 13],
    ["import a from 'b' with { type: 'json' }", true, 15],
    ["import a from 'b' with { type: 'json' }", true, 16],
    ["/(?<a>x)|(?<a>y)/", false, 15],
    ["/(?<a>x)|(?<a>y)/", false, 16],
    ["/[\\p{L}--[a-z]]/v", false, 14],
    ["/[\\p{L}--[a-z]]/v", false, 15],
    ["a?.b", false, 5],
    ["({ a, b })", false, 2020],
    ["'\\u{1F600}'", false, 5],
    // the end of the input where acorn reads NaN (`charCodeAt` past the end)
    ["a?.", false, 2024],
    ["a ?.5 : 1", false, 2024],
    ["a?.5:b", false, 2024],
    ["#", false, 2024],
    ["class A { # }", false, 2024],
    ["'\\", false, 2024],
    ["`\\", false, 2024],
    ["`${a}\\", false, 2024],
    ["0x", false, 2024],
    ["1e", false, 2024],
    ["1e+", false, 2024],
    ["/a", false, 2024],
    ["/a/g", false, 2024],
    ["var a\\u", false, 2024],
    ["var a\\u{", false, 2024],
    ["a /* ", false, 2024],
    ["a // ", false, 2024],
    ["a <!--", false, 2024],
    ["a\n-->", false, 2024],
    // a surrogate pair split by the end of a unit, U+D7FF next to a low surrogate, astral identifiers
    ["var \u{1d49c}\u{1d49d} = 1; \u{1d49c}\u{1d49d}", false, 2024],
    ["var a퟿ = 1", false, 2024],
    ["var \u{10ffff}", false, 2024],
    ["var \u{e0100}", false, 2024],
    ["var a\u{e0100}", false, 2024],
    ["'\u{10ffff}' + \"\u{1f600}\"", false, 2024],
    // positions after line terminators of every kind
    ["a\r\nb\rc\nd e f ?", false, 2024],
    ["/* \r\n \r \n     */ ?", false, 2024],
    ["`\r\n\r\n ` ?", false, 2024],
    ["'\\\r\n\\\n\\ \\ ' ?", false, 2024],
    ["//   ?", false, 2024],
    // directives and the strict-mode lookahead
    ["function f(){ 'use strict'\n(1) } with(a);", false, 2024],
    ["function f(){ 'use strict'\n+1; with(a); }", false, 2024],
    ["'use strict'\n++a; with(b)", false, 2024],
    ["'a'; 'b'; ('c'); 'd'; \"e\"", false, 2024],
    ["function f(){ 'use strict'; 'a'; 'b' }", false, 2024],
];
const lines = [];
const seen = new Set();
for (const [src, module, ecma] of trees) {
    const key = JSON.stringify([src, module, ecma]);
    if (seen.has(key)) continue;
    seen.add(key);
    let r;
    try {
        const t = acorn.parse(src, { ecmaVersion: ecma, locations: true, sourceType: module ? "module" : "script", sourceFile: "a.js" });
        r = { tree: JSON.parse(JSON.stringify(t, bigintAsNull)) };
    } catch (e) {
        if (!(e instanceof SyntaxError) || !("pos" in e)) throw e;
        r = { error: { message: e.message, pos: e.pos, line: e.loc.line, column: e.loc.column, raisedAt: e.raisedAt } };
    }
    lines.push(JSON.stringify({ src, module, ecma, ...r }));
}
writeFileSync(join(outDir, "acorn_trees.jsonl"), lines.join("\n") + "\n");

// the broad set: digests
const broadPath = join(outDir, "acorn_broad.jsonl");
const wanted = new Map(); // snippet -> Set of ecmaVersion
const want = (src, ecmas) => {
    if (!wanted.has(src)) wanted.set(src, new Set());
    for (const e of ecmas) wanted.get(src).add(e);
};
if (existsSync(broadPath)) {
    for (const l of readFileSync(broadPath, "utf8").split("\n").filter(Boolean)) {
        const [src, , ecma] = JSON.parse(l);
        want(src, [ecma]);
    }
}
for (const f of adds) {
    for (const item of JSON.parse(readFileSync(f, "utf8"))) {
        if (Array.isArray(item)) want(item[0], item[1]);
        else want(item, [2024]);
    }
}
const result = (src, module, ecma) => {
    try {
        const t = acorn.parse(src, { ecmaVersion: ecma, locations: true, sourceType: module ? "module" : "script", sourceFile: "a.js" });
        return digest(t);
    } catch (e) {
        if (!(e instanceof SyntaxError) || !("pos" in e)) throw e;
        return errorDigest(e);
    }
};
const broad = [];
for (const [src, ecmas] of wanted) {
    for (const ecma of [...ecmas].sort((a, b) => a - b)) {
        const s = result(src, false, ecma), m = result(src, true, ecma);
        if (s === m) broad.push(JSON.stringify([src, 2, ecma, s]));
        else broad.push(JSON.stringify([src, 0, ecma, s]), JSON.stringify([src, 1, ecma, m]));
    }
}
writeFileSync(broadPath, broad.join("\n") + "\n");

// the CLI: code and map
const programs = [
    ["function add(first, second) {\n  // comment\n  var total = first + second;\n  if (total > 10) { console.log('big', total); }\n  return { a: total, b: [1,2,3].map(function (x) { return x * 2; }), get g() { return 1; } };\n}\nadd(1, 2);\n", false],
    ["'use strict';\nvar a = 1, b = 'x', c = /re+/gi, d = 10n, e = 0x1F, f = 1e3, g = null, h = true;\nconsole.log(a, b, c, d, e, f, g, h);\n", false],
    ["class K extends Object { #p = 1; static s = 2; static { K.t = 3; } m() { return this.#p; } get v() { return `x${this.#p}y`; } static async *gen() { yield* [1]; } }\nconsole.log(new K().v);\n", false],
    ["label: for (var i = 0; i < 3; i++) { for (;;) { if (i) continue label; else break label; } }\nfor (var k in o) {} for (const v of [1]) {} (async function f() { for await (const x of y) {} })();\n", false],
    ["var {a, b: {c = 2}, ...rest} = o; var [x, , y = 3, ...z] = arr; function f({p, q = 1}, [r], ...s) { return p + q + r + s.length; } console.log(a, c, x, y, z, f);\n", false],
    ["x = a?.b?.[c]?.(d) ?? e; y ||= 1; z &&= 2; w ??= 3; v **= 2; u = a ** b; function nt() { return new.target; } s = typeof void delete a.b; r = -x + +y - -z; q = !a, ++b, c--;\n", false],
    ["var o = { 'quoted': 1, [computed]: 2, m() {}, async *n() {}, get a() { return 1; }, set a(v) {}, shorthand, 3: 'num', ...spread, 'a-b': 1 };\nconsole.log(o);\n", false],
    ["var t = tag`a${1}b${2}c`, p = `plain`, n = `nested ${`inner ${x}`}`;\nconsole.log(t, p, n);\n", false],
    ["switch (x) { case 1: a(); break; case 2: { let b = 2; b++; } default: c(); }\ndo { k++; } while (k < 5);\ntry { t(); } catch { u(); } finally { v(); }\nif (a) b(); else if (c) d(); else e();\n", false],
    ["var fn = function named() {}, arrow = async (a, b) => a + b, arrow2 = x => { return x; }, gen = function* () { yield 1; yield* g(); };\n(function iife() {})(); (() => {})(); new Foo; new Foo(1)(2); new (a.b)(); new a.b.c();\n", false],
    ["a = (1, 2, 3); b = (c, d); for (var i = 0, j = 10; i < j; i++, j--) {}\nvar v = (a, b) ? (c, d) : (e, f); if ((a, b)) {}\n(function () { 'use strict'; return this; })();\n", false],
    ["var first = 1;\r\nvar second = `multi\r\nline`;\r\n/* block\r\n   comment */\r\nconsole.log(first, second);\r\n", false],
    ["// ünïcödé\nvar naïve = 'café \u{1F600}', \u{1d49c} = 1;\nconsole.log(naïve, \u{1d49c});\n", false],
    ["import a, { b, c as d } from 'm';\nimport * as ns from 'n';\nexport { a, d as e2 };\nexport * from 'q';\nexport default function main() { return ns.x + b; }\nexport const k = 1;\nconst m = import.meta.url; import('dyn').then(y => y);\n", true],
    ["export default class Named { m() { return 1; } }\nexport const n = new Named().m();\n", true],
    ["import json from './a.json' with { type: 'json' };\nexport { default } from 'z';\nawait json;\n", true],
    ["function f() { return 1 +; }\n", false],
    ["let a = 1;\nlet a = 2;\n", false],
    ["var x = /(/;\n", false],
    ["import a from 'b';\n", false],
    ["await 1;\n", false],
];
const optionSets = [[], ["-c", "-m"], ["-b"], ["-c", "passes=2", "-m", "--toplevel"]];
// Terser throws on an anonymous `export default` under `-m` (README: known difference); modules skip `-m`
const moduleOptionSets = [[], ["-c"], ["-b"], ["-c", "passes=2", "--toplevel"]];
const d = mkdtempSync(join(tmpdir(), "acornfix-"));
const cli = [];
try {
    for (const [source, module] of programs) {
        writeFileSync(join(d, "a.js"), source);
        const runs = (module ? moduleOptionSets : optionSets).map((args) => {
            for (const f of ["out.js", "out.js.map"]) rmSync(join(d, f), { force: true });
            const full = ["a.js", "-p", "acorn", ...(module ? ["--module"] : []), "--source-map", "url=m.map", ...args, "-o", "out.js"];
            let stderr = "", ok = true;
            try {
                execFileSync("node", [terser, ...full], { cwd: d, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
            } catch (e) {
                ok = false;
                stderr = String(e.stderr).split("\n")[0];
            }
            return {
                args,
                code: ok && existsSync(join(d, "out.js")) ? readFileSync(join(d, "out.js"), "utf8") : null,
                map: ok && existsSync(join(d, "out.js.map")) ? readFileSync(join(d, "out.js.map"), "utf8") : null,
                stderr,
            };
        });
        cli.push({ source, module, runs });
    }
} finally {
    rmSync(d, { recursive: true });
}
writeFileSync(join(outDir, "acorn_cli.jsonl"), cli.map((c) => JSON.stringify(c)).join("\n") + "\n");
