// Writes core/tests/fixtures/spidermonkey_cli.jsonl: for each snippet, what Terser's CLI printed for
// `-o spidermonkey` (the ESTree JSON of its own tree) and what it wrote for `-p spidermonkey` fed
// with acorn's tree of the same snippet, under a few option sets. `null` is a run that failed.
// Usage: node scripts/check-spidermonkey-fixtures.mjs <terser checkout> > core/tests/fixtures/spidermonkey_cli.jsonl
import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";

const root = process.argv[2];
const acorn = createRequire(join(root, "package.json"))("acorn");
const terser = join(root, "bin/terser");
const snippets = [
    "function add(first, second) {\n  // comment\n  var total = first + second;\n  if (total > 10) { console.log('big', total); }\n  return { a: total, b: [1,2,3].map(function (x) { return x * 2; }), get g() { return 1; } };\n}\nadd(1, 2);\n",
    "'use strict';\nvar a = 1, b = 'x', c = /re+/gi, d = 10n, e = 0x1F, f = 1e3, g = null, h = true, i = false, j = undefined, k = NaN, l = Infinity;\n",
    "class K extends Object { #p = 1; static s = 2; static { K.t = 3; } m() { return this.#p; } get v() { return `x${this.#p}y`; } set v(x) {} static async *gen() { yield* [1]; } constructor() { super(); } #priv() { return #p in this; } static #sp = 1; ['comp' + 1]() {} 'quoted'() {} 42() {} }\n",
    "label: for (var i = 0; i < 3; i++) { for (;;) { if (i) continue label; else break label; } }\nfor (var k in o) {} for (const v of [1]) {} async function f() { for await (const x of y) {} }\n",
    "var {a, b: {c = 2}, ...rest} = o; var [x, , y = 3, ...z] = arr; function f({p, q = 1}, [r], ...s) {} (({u}, [v] = []) => u);\n",
    "x = a?.b?.[c]?.(d) ?? e; y ||= 1; z &&= 2; w ??= 3; v **= 2; u = a ** b; function nt() { return new.target; } s = typeof void delete a.b; r = -x + +y - -z; q = !a, ++b, c--;\n",
    "var o = { 'quoted': 1, [computed]: 2, m() {}, async *n() {}, get a() { return 1; }, set a(v) {}, shorthand, 3: 'num', ...spread, 'a-b': 1 };\n",
    "tag`a${1}b${2}c`; `plain`; `nested ${`inner ${x}`}`; String.raw`\\n${y}`;\n",
    "switch (x) { case 1: a(); break; case 2: { let b = 2; b++; } default: c(); }\ndo { k++; } while (k < 5);\nwhile (1) { break; }\ntry { t(); } catch { u(); } finally { v(); }\ntry { t(); } catch ({ message }) { throw message; }\nif (a) b(); else if (c) d(); else e();\ndebugger;\n;\n",
    "var fn = function named() {}, arrow = async (a, b) => a + b, arrow2 = x => { return x; }, gen = function* () { yield 1; yield* g(); }, af = async function () { await 1; };\nfunction* decl() { const x = yield; }\n(function iife() {})(); (() => {})(); new Foo; new Foo(1)(2); new (a.b)(); new a.b.c();\n",
    "with (obj) { f(); }\nvar s = 'it\\'s', t = \"say \\\"hi\\\"\", u = 'multi\\nline', v = '\\u00e9\\x41';\nvar re = /[/]\\/(?<n>a)\\k<n>/u;\n",
    "a = (1, 2, 3); b = (c, d); for (var i = 0, j = 10; i < j; i++, j--) {}\nvar v = (a, b) ? (c, d) : (e, f); if ((a, b)) {}\n(function () { 'use strict'; return this; })();\n",
];
const moduleSnippets = [
    "import a, { b, c as d } from 'm'; import * as ns from 'n'; import 'side'; import e, * as f from 'o'; import { 'quoted' as g } from 'p';\nexport { a, d as e2 }; export * from 'q'; export * as r from 's'; export { t as 'u' } from 'v'; export default function () {};\nexport const k = 1;\nexport function fn() {}\nexport class C {}\nvar x; export { x as y };\nconst m = import.meta.url; import('dyn').then(y => y);\n",
    "export default class {}\n",
    "export default async function* g() { await 1; }\n",
    "export default (a, b) => a + b;\n",
    "import json from './a.json' with { type: 'json' };\nexport { default } from 'z';\n",
];
function run(args, cwd) {
    try {
        return { out: execFileSync("node", [terser, ...args], { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"], maxBuffer: 1 << 28 }), ok: true };
    } catch (e) { return { out: "", ok: false }; }
}
const bigintAsNull = (k, v) => typeof v === "bigint" ? null : v;
const d = mkdtempSync(join(tmpdir(), "smfix-"));
try {
    const cases = [];
    const add = (source, type, variants) => {
        writeFileSync(join(d, "a.js"), source);
        let ast;
        try { ast = acorn.parse(source, { ecmaVersion: 2024, locations: true, sourceType: type, sourceFile: "a.js" }); } catch { ast = null; }
        if (ast) writeFileSync(join(d, "ast.json"), JSON.stringify(ast, bigintAsNull));
        const runs = variants.map(args => {
            const o = run(["a.js", "-o", "spidermonkey", ...args], d);
            const r = ast ? run(["ast.json", "-p", "spidermonkey", ...args], d) : null;
            return { args, spidermonkey: o.ok ? o.out : null, code: r && r.ok ? r.out : null };
        });
        cases.push({ source, type, ast: ast && JSON.stringify(ast, bigintAsNull), runs });
    };
    for (const s of snippets) add(s, "script", [[], ["-c", "-m"], ["-b"]]);
    for (const s of moduleSnippets) add(s, "module", [["--module"], ["-c", "-m", "--module"], ["-b", "--module"]]);
    for (const c of cases) process.stdout.write(JSON.stringify(c) + "\n");
} finally {
    rmSync(d, { recursive: true });
}
