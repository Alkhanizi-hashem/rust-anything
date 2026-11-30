// Writes package/fixtures/node-api.jsonl: inputs and options for `minify()` / `minify_sync()`, each with what Terser's own
// Node API (dist/bundle.min.js) returns or throws. `package/test.mjs` replays them against `require("terser-rs")`, so a
// machine without a Terser checkout can check the addon.
// One line: { name, files, options, expect } where `files` and `options` are JSON with four tags for what JSON cannot
// hold ({"$re":[source, flags]}, {"$undefined":1}, {"$num":"NaN"|"-0"|"Infinity"|"-Infinity"}, {"$map":[[k, v]]}), and `expect` is
//   { ok: { keys, code, map, mapType, ast?, nameCache? } } or { error: { ctor, name, message, filename, line, col, pos } },
//   plus `warnings` (what console.warn printed) .
// Usage: node scripts/check-node-api-fixtures.mjs <terser checkout> > package/fixtures/node-api.jsonl
// (the inputs: hand-written programs, the small files of test/input, and mutants of them for the syntax errors; the file
// stays under 500 KB, the script stops otherwise.)
import { readdirSync, readFileSync, statSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";

const checkout = resolve(process.argv[2] || "");
if (!process.argv[2]) {
    console.error("usage: node check-node-api-fixtures.mjs <terser checkout> > package/fixtures/node-api.jsonl");
    process.exit(2);
}
const terser = createRequire(import.meta.url)(join(checkout, "dist/bundle.min.js"));

const revive = (v) => {
    if (Array.isArray(v)) return v.map(revive);
    if (v && typeof v === "object") {
        const keys = Object.keys(v);
        if (keys.length === 1 && keys[0] === "$re") return new RegExp(v.$re[0], v.$re[1]);
        if (keys.length === 1 && keys[0] === "$undefined") return undefined;
        if (keys.length === 1 && keys[0] === "$num") return v.$num === "-0" ? -0 : Number(v.$num);
        if (keys.length === 1 && keys[0] === "$map") return new Map(v.$map.map(([k, x]) => [k, revive(x)]));
        return Object.fromEntries(keys.map((k) => [k, revive(v[k])]));
    }
    return v;
};
const re = (source, flags = "") => ({ $re: [source, flags] });
const undef = { $undefined: 1 };

const sets = {
    default: {},
    cm: { compress: true, mangle: true },
    passes: { compress: { passes: 2 }, mangle: { toplevel: true }, toplevel: true },
    beautify: { format: { beautify: true } },
    inline: { sourceMap: { url: "inline" } },
    object: { sourceMap: { filename: "o.js", includeSources: true, asObject: true } },
    module: { ecma: 2015, module: true },
    regexp: { compress: { passes: 2 }, mangle: { keep_fnames: re("^[a-m]"), reserved: ["exports", "require"] }, keep_classnames: re("^[A-Z]"), format: { comments: re("@license|^!") } },
    props: { mangle: { properties: { regex: re("^_") } }, compress: { unsafe_comps: true, global_defs: { DEBUG: false } }, format: { comments: "all", ascii_only: true, quote_style: 3 } },
    undef: { compress: undef, mangle: { toplevel: undef }, sourceMap: { content: undef, url: "m.js.map" }, format: { beautify: true, indent_level: 2, max_line_len: 40 } },
};

const programs = {
    add: "function add(first, second) {\n  // comment\n  var total = first + second;\n  if (total > 10) { console.log('big', total); }\n  return { a: total, b: [1,2,3].map(function (x) { return x * 2; }), get g() { return 1; } };\n}\nadd(1, 2);\n",
    classes: "/*! kept */\nclass K extends Object { #p = 1; static s = 2; static { K.t = 3; } m() { return this.#p; } get v() { return `x${this.#p}y`; } }\nlabel: for (var i = 0; i < 3; i++) { continue label; }\nnew K().m(); a.b.c[d](e);\n",
    es: "export const f = async ({ a, ...rest }, [b, c = 2] = []) => { for await (const x of y) { try { await x?.z ?? a; } catch { throw rest; } finally { b ||= c; } } };\nexport default function* g() { yield* [1, 2]; }\n",
    switches: "switch (x) { case 1: a(); break; case 2: { let b = 2; b++; } default: c(); }\ndo { k++; } while (k < 5);\nvar o = { 'quoted': 1, [computed]: 2, m() {}, async *n() {} };\n",
    props: "var o = {_a: 1, b: 2, 'q': 3}; function _helper(x) { return o._a + x } console.log(o._a, o.b, o.q, _helper(2));\n",
    strings: "var s = 'it\\'s', t = \"say \\\"hi\\\"\", u = `tpl ${s}`, n = 0xFF + 1e3 + .5 + 10n, r = /a[/]b/gi; console.log(s, t, u, n, r);\n",
    surrogates: "var a = \"\\ud800\", b = \"\ud800\", c = \"\udc00\ud800\", d = '😀𝒳'; console.log(a, b, c, d);\n",
    licenses: "/**\n * @license MIT\n */\n// plain comment\n/* block */ var a = 1; /*! bang */ var b = 2;\n",
    unused: "var unused = 1; function f(a, b) { return a } var x = f(1, 2); if (false) { dead() } console.log(x);\n",
    hashbang: "#!/usr/bin/env node\n'use strict';\nvar a = 1;\n",
    iife: "(function(){ var a = 1; var b = 2; console.log(a + b); })();\n!function(){ return 1 }();\n",
    jsx_like: "var a = 1 < 2 > 3; var b = a ? b : c ? d : e; var f = (1, 2, 3);\n",
    empty: "",
    comment_only: "// nothing\n",
};

const extras = [
    ["array of files", ["var a = 1;", "var b = a + 1; console.log(b)"], { compress: { passes: 2 }, mangle: true, toplevel: true }],
    ["object of files", { "x.js": "var a = 1;", "y.js": "console.log(a)" }, { sourceMap: { includeSources: true } }],
    ["object of files, map object", { "x.js": "var a = 1;", "y.js": "console.log(a)" }, { sourceMap: { includeSources: true, asObject: true, root: "http://r/", filename: "out.js", url: "out.js.map" } }],
    ["no options", "var a = 1 + 2;", undef],
    ["null options", "var a = 1 + 2;", null],
    ["true options", "var a = 1 + 2;", true],
    ["empty object of files", {}, {}],
    ["empty array of files", [], {}],
    ["null files", null, {}],
    ["number files", 42, {}],
    ["unsupported compress option", "x", { compress: { nope: 1 } }],
    ["unsupported option", "x", { nope: 1 }],
    ["output and format", "x", { output: {}, format: {} }],
    ["compress number", "x", { compress: 1 }],
    ["parse error in second file", { "a.js": "var a;", "b.js": "var = ;" }, {}],
    ["bare returns", "return 1", { parse: { bare_returns: true } }],
    ["return at top level", "return 1", {}],
    ["await at top level of a module", "await 1", { module: true }],
    ["invalid regexp", "var a = /(/;", {}],
    ["format code false", "var a = 1", { format: { code: false } }],
    ["format preamble", "var a = 1", { format: { preamble: "/* hi */", wrap_iife: true } }],
    ["wrap and enclose", "var a = 1; exports.a = a", { wrap: "lib", enclose: "window,undefined:window" }],
    ["keep_fnames regexp", "function foo(){} function bar(){} console.log(foo.name, bar.name)", { toplevel: true, keep_fnames: re("^foo$") }],
    ["keep_fnames regexp with g", "function aa(){} function ab(){} function ac(){} console.log(aa.name, ab.name, ac.name)", { keep_fnames: re("a", "g"), toplevel: true }],
    ["mangle reserved", "function foo(a){return a} console.log(foo(1))", { mangle: { toplevel: true, reserved: ["foo", "a"] } }],
    ["pure_funcs", "pure(1); impure(2); var x = pure(3);", { compress: { pure_funcs: ["pure"], toplevel: true, unused: true }, mangle: false }],
    ["special numbers", "var a = 1;", { compress: { passes: { $num: "NaN" } } }],
    ["infinity", "var a = 1;", { format: { max_line_len: { $num: "Infinity" } } }],
    ["dollar keys", "var a = b;", { compress: { global_defs: { $$re: 1, $$u: 2 } } }],
    ["spidermonkey format", "var a = 1 + 2;", { format: { spidermonkey: true } }],
    ["input map object", "var a = 1;", { sourceMap: { content: { version: 3, sources: ["orig.js"], names: [], mappings: "AAAA", sourcesContent: ["var a  = 1"] }, includeSources: true, asObject: true } }],
    ["input map text", "var a = 1;", { sourceMap: { content: '{"version":3,"sources":["orig.js"],"names":[],"mappings":"AAAA"}', includeSources: true } }],
    ["input map inline", "var a = 1;\n//# sourceMappingURL=data:application/json;base64,eyJ2ZXJzaW9uIjozLCJzb3VyY2VzIjpbIm8uanMiXSwibmFtZXMiOltdLCJtYXBwaW5ncyI6IkFBQUEifQ==\n", { sourceMap: { content: "inline", url: "inline" } }],
    ["input map inline missing", "var a = 1;\n", { sourceMap: { content: "inline" } }],
    ["input map inline, two files", { a: "a", b: "b" }, { sourceMap: { content: "inline" } }],
    ["bad input map", "var a = 1;", { sourceMap: { content: "{" } }],
    ["name cache", "var longName = 1; var o = {_prop: longName}; console.log(o._prop, longName)", { nameCache: {}, mangle: { toplevel: true, properties: { regex: re("^_") } } }],
    ["name cache given", "var longName = 1; var other = 2; console.log(longName, other)", { nameCache: { vars: { props: { $longName: "zz" } } }, mangle: { toplevel: true } }],
    ["name cache props given", "var o = {_a: 1, _b: 2}; console.log(o._a, o._b)", { nameCache: { props: { props: { $_a: "keep" } } }, mangle: { properties: { regex: re("^_") } } }],
    ["timings off", "var a = 1", { timings: false }],
    ["ecma 5", "var f = () => 1; let x = `a${1}`", { ecma: 5 }],
];

const lines = [];
const seen = new Set();
async function record(name, files, options, sync) {
    const useOptions = revive(options);
    const useFiles = revive(files);
    const warnings = [];
    const warn = console.warn;
    console.warn = (...a) => warnings.push(a.join(" "));
    let expect;
    try {
        const r = sync ? terser.minify_sync(useFiles, useOptions) : await terser.minify(useFiles, useOptions);
        expect = { ok: { keys: Object.keys(r).filter((k) => k !== "decoded_map").sort(), code: r.code, map: r.map, mapType: typeof r.map } };
        if (r.ast) expect.ok.ast = JSON.parse(JSON.stringify(r.ast));
        if (useOptions && typeof useOptions === "object" && useOptions.nameCache) expect.ok.nameCache = JSON.parse(JSON.stringify(useOptions.nameCache));
    } catch (e) {
        expect = { error: { ctor: e.constructor.name, name: e.name, message: e.message, filename: e.filename, line: e.line, col: e.col, pos: e.pos } };
    } finally {
        console.warn = warn;
    }
    const key = JSON.stringify([files, options]);
    if (seen.has(key)) return;
    seen.add(key);
    lines.push(JSON.stringify({ name, sync, files, options, expect, warnings }));
}

let k = 0;
for (const [pname, text] of Object.entries(programs)) {
    for (const [sname, options] of Object.entries(sets)) await record(`${pname} ${sname}`, text, options, k++ % 2 === 0);
}
for (const [name, files, options] of extras) {
    await record(name, files, options, true);
    await record(name + " (async)", files, options, false);
}
// the small files of Terser's own test inputs, and one mutant of each for the syntax errors
let s = 12345;
const rnd = () => ((s = (Math.imul(s, 1103515245) + 12345) >>> 0) / 4294967296);
const junk = ["(", ")", "{", "}", "[", ";", ",", "=", "+", "`", "'", '"', "<", "!", "?", ":", "\\", "=>", "...", "/*", "${", "\ud800"];
const dir = join(checkout, "test/input");
const small = [];
const walk = (d) => {
    for (const f of readdirSync(d).sort()) {
        const p = join(d, f);
        if (statSync(p).isDirectory()) walk(p);
        else if (f.endsWith(".js") && statSync(p).size < 2500) small.push(p);
    }
};
walk(dir);
for (const p of small.slice(0, 60)) {
    const text = readFileSync(p, "utf8");
    const short = p.slice(dir.length + 1);
    await record(`test/input/${short} cm`, text, sets.cm, true);
    await record(`test/input/${short} object`, text, sets.object, false);
    const at = Math.floor(rnd() * text.length);
    const kind = Math.floor(rnd() * 3);
    const mutant = kind === 0 ? text.slice(0, at) + text.slice(at + 1 + Math.floor(rnd() * 6)) : kind === 1 ? text.slice(0, at) : text.slice(0, at) + junk[Math.floor(rnd() * junk.length)] + text.slice(at);
    await record(`mutant of test/input/${short}`, mutant, kind === 1 ? sets.default : sets.cm, true);
}

const out = lines.join("\n") + "\n";
if (out.length > 500 * 1024) {
    console.error("fixtures are " + out.length + " bytes: over the 500 KB limit");
    process.exit(1);
}
process.stdout.write(out);
console.error(lines.length + " cases, " + out.length + " bytes");
