// Compares `require("terser-rs")` (package/index.js with the addon) against Terser's own `minify`/`minify_sync`
// (dist/bundle.min.js of a checkout) on a list of files under several option sets, on mutated copies of them
// (for the syntax errors), and on hand-written cases. Compared exactly: `code`, `map` (text or object, key order
// included), the keys of the result, the Error's class name, `name`, `message`, and for syntax errors
// `filename`, `line`, `col`, `pos`; the `nameCache` after the call; the warnings printed.
// Usage: node scripts/check-node-api.mjs <terser checkout> <list of files> <addon .node> [--limit N] [--stride K]
//        [--mutants N] [--seed S] [--sync-every K] [--sets name,name] [--log file]
// Exit code 1 when anything differs. The only difference that is known and left out of the comparison:
// Terser's `decoded_map` (not returned by terser-rs).
import { readFileSync, writeFileSync, appendFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const flag = (name, dflt) => {
    const i = args.indexOf("--" + name);
    return i < 0 ? dflt : args[i + 1];
};
const positional = args.filter((a, i) => !a.startsWith("--") && !(i > 0 && args[i - 1].startsWith("--")));
const [checkout, listFile, addonPath] = positional;
if (!checkout || !listFile || !addonPath) {
    console.error("usage: node check-node-api.mjs <terser checkout> <list> <addon.node> [--limit N] [--stride K] [--mutants N] [--seed S] [--sync-every K] [--sets a,b] [--log file]");
    process.exit(2);
}
process.env.TERSER_RS_ADDON = resolve(addonPath);
const require = createRequire(import.meta.url);
const original = require(join(resolve(checkout), "dist/bundle.min.js"));
const port = require(join(here, "../package/index.js"));
const log = flag("log", "/dev/null");
writeFileSync(log, "");

const warnings = [];
const realWarn = console.warn;
console.warn = (...a) => warnings.push(a.join(" "));

const sets = {
    default: {},
    cm: { compress: true, mangle: true },
    passes: { compress: { passes: 2 }, mangle: { toplevel: true }, toplevel: true },
    beautify: { format: { beautify: true } },
    inline: { sourceMap: { url: "inline" } },
    object: { sourceMap: { filename: "o.js", includeSources: true, asObject: true } },
    module: { ecma: 2015, module: true },
    // regular expressions, and values JSON cannot hold
    regexp: { compress: { passes: 2, pure_getters: "strict" }, mangle: { keep_fnames: /^[a-m]/, reserved: ["exports", "require"] }, keep_classnames: /^[A-Z]/, format: { comments: /@license|^!/ } },
    props: { mangle: { properties: { regex: /^_/ } }, compress: { unsafe_comps: true, unsafe_arrows: true, global_defs: { DEBUG: false, VERSION: "1.2.3" } }, format: { comments: "all", ascii_only: true, quote_style: 3 } },
    undef: { compress: undefined, mangle: { toplevel: undefined }, sourceMap: { content: undefined, url: "m.js.map" }, format: { beautify: true, indent_level: 2, max_line_len: 40 } },
};
const chosen = (flag("sets", "") || Object.keys(sets).join(",")).split(",");

const sameKeys = (r) => Object.keys(r).filter((k) => k !== "decoded_map").sort().join(",");
function fingerprint(r) {
    return JSON.stringify({ keys: sameKeys(r), code: r.code, map: r.map, mapType: typeof r.map, ast: r.ast && r.ast.type });
}
function errorPrint(e) {
    if (!(e instanceof Error)) return JSON.stringify({ thrown: String(e) });
    return JSON.stringify({ ctor: e.constructor.name, name: e.name, message: e.message, filename: e.filename, line: e.line, col: e.col, pos: e.pos });
}
async function run(fn, files, options, sync) {
    warnings.length = 0;
    let out;
    try {
        out = { ok: fingerprint(sync ? fn(files, options) : await fn(files, options)) };
    } catch (e) {
        out = { error: errorPrint(e) };
    }
    out.warnings = warnings.slice();
    return out;
}
const counts = { runs: 0, same: 0, bothFail: 0, differ: 0, asyncRuns: 0, syncRuns: 0, warnings: 0 };
const bySet = {};
async function compare(label, files, makeOptions, sync) {
    // each side gets its own options object: Terser fills a `nameCache` in place (and its own tree, for a function)
    const a = makeOptions(), b = makeOptions();
    const input = () => (typeof files === "function" ? files() : files);
    const want = await run(sync ? original.minify_sync : original.minify, input(), a, sync);
    const got = await run(sync ? port.minify_sync : port.minify, input(), b, sync);
    const cacheDiffers = JSON.stringify(a?.nameCache ?? null) !== JSON.stringify(b?.nameCache ?? null);
    counts.runs++;
    counts[sync ? "syncRuns" : "asyncRuns"]++;
    const set = (bySet[label.split(" ")[0]] ??= { runs: 0, differ: 0, errors: 0 });
    set.runs++;
    if (want.error) {
        counts.bothFail += got.error ? 1 : 0;
        set.errors++;
    }
    if (want.warnings.length) counts.warnings++;
    if (JSON.stringify(want) === JSON.stringify(got) && !cacheDiffers) {
        counts.same++;
        return;
    }
    counts.differ++;
    set.differ++;
    appendFileSync(log, JSON.stringify({ label, sync, want: want.ok ? want.ok.slice(0, 600) : want.error, got: got.ok ? got.ok.slice(0, 600) : got.error, warnings: [want.warnings, got.warnings], cacheDiffers, input: typeof files === "string" ? files : undefined }) + "\n");
    if (counts.differ <= 15) realWarn("DIFF", label, want.error ?? "(result)", "|", got.error ?? "(result)");
}

// ---- the corpus
let list = readFileSync(listFile, "utf8").split("\n").filter(Boolean);
const stride = +flag("stride", 1);
if (stride > 1) list = list.filter((_, i) => i % stride === 0);
// `--from i` starts at the i-th file with the same mutants as a run from the start (to look at one difference again)
const from = +flag("from", 0);
const limit = +flag("limit", list.length);
list = list.slice(from, from + limit);
const syncEvery = +flag("sync-every", 8);

function prng(seed) {
    let s = seed >>> 0;
    return () => {
        s = (s + 0x6d2b79f5) >>> 0;
        let t = s;
        t = Math.imul(t ^ (t >>> 15), t | 1);
        t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}
const seed = +flag("seed", 1);
const mutantsPer = +flag("mutants", 2);
const junk = ["(", ")", "{", "}", "[", "]", ";", ",", ".", "=", "+", "-", "*", "/", "`", "'", '"', "<", ">", "!", "?", ":", "%", "&", "|", "^", "~", "@", "#", "\\", "=>", "...", "?.", "**", "/*", "${", " ", "\ud800"];
function mutate(text, rnd) {
    const at = Math.floor(rnd() * (text.length + 1));
    const kind = Math.floor(rnd() * 5);
    const len = 1 + Math.floor(rnd() * 12);
    switch (kind) {
        case 0: return text.slice(0, at) + text.slice(at + len);
        case 1: return text.slice(0, at + len) + text.slice(at, at + len) + text.slice(at + len);
        case 2: return text.slice(0, at);
        case 3: return text.slice(0, at) + junk[Math.floor(rnd() * junk.length)] + text.slice(at);
        default: return text.slice(0, at) + junk[Math.floor(rnd() * junk.length)] + text.slice(at + 1);
    }
}

let n = from * (chosen.length + mutantsPer);
for (const file of list) {
    const text = readFileSync(file, "utf8");
    const short = file.replace(/^.*\/(node_modules|test)\//, "$1/");
    for (const name of chosen) {
        // the options object is made again for each side: `sets` holds the templates (RegExp objects are shared, which is
        // what a `g` regexp in Terser's own tests would see; none here has `g`)
        const make = () => ({ ...sets[name] });
        const sync = n % syncEvery === 0;
        await compare(`${name} ${short}`, text, make, sync);
        n++;
    }
    const rnd = prng(seed * 1000003 + n);
    for (let m = 0; m < mutantsPer; m++) {
        const mutant = mutate(text, rnd);
        const name = m % 2 ? "cm" : "default";
        await compare(`mutant-${name} ${short}#${m}`, mutant, () => ({ ...sets[name] }), m === 0 && n % 2 === 0);
        n++;
    }
    if (counts.runs % 500 < chosen.length + mutantsPer) realWarn("progress", counts.runs, "differ", counts.differ);
}

// ---- hand-written cases: input shapes, option shapes, errors, strings JSON cannot carry
const acorn = require(join(resolve(checkout), "node_modules/acorn"));
const tree = (code, sourceType = "script") => () => acorn.parse(code, { ecmaVersion: 2024, sourceType, locations: true, sourceFile: "in.js" });
const cases = [
    ["deep nesting", "var a=" + "[".repeat(5000) + "]".repeat(5000) + ";", () => ({})],
    ["spidermonkey input", tree("var a = 1 + 2; function f(x) { return x * 2 } console.log(f(a))"), () => ({ parse: { spidermonkey: true }, compress: true, mangle: true })],
    ["spidermonkey input map", tree("var a = 1 + 2;\nconsole.log(a)"), () => ({ parse: { spidermonkey: true }, sourceMap: { asObject: true } })],
    ["spidermonkey inputs", () => [tree("var a = 1;")(), tree("console.log(a + 1)")()], () => ({ parse: { spidermonkey: true }, compress: true })],
    ["spidermonkey module input", tree("export const a = 1; import x from 'y'; x(a)", "module"), () => ({ parse: { spidermonkey: true }, module: true })],
    ["a string", "var a = 1 + 2; console.log(a)", () => ({})],
    ["an array of files", ["var a = 1;", "var b = a + 1; console.log(b)"], () => ({ compress: { passes: 2 }, mangle: true, toplevel: true })],
    ["an object of files", { "x.js": "var a = 1;", "y.js": "console.log(a)" }, () => ({ sourceMap: { includeSources: true } })],
    ["an object of files, object map", { "x.js": "var a = 1;", "y.js": "console.log(a)" }, () => ({ sourceMap: { includeSources: true, asObject: true, root: "http://r/", filename: "out.js", url: "out.js.map" } })],
    ["no options", "var a = 1;", () => undefined],
    ["null options", "var a = 1;", () => null],
    ["true options", "var a = 1;", () => true],
    ["string options", "var a = 1;", () => "compress"],
    ["empty object", {}, () => ({})],
    ["empty array", [], () => ({})],
    ["null files", null, () => ({})],
    ["undefined files", undefined, () => ({})],
    ["number files", 42, () => ({})],
    ["empty string", "", () => ({ sourceMap: true })],
    ["lone surrogate", 'var s = "\\ud800", t = "\ud800", u = "\udc00\ud800";console.log(s, t, u)', () => ({ compress: true, mangle: true })],
    ["lone surrogate map", 'var s = "\ud800 x";', () => ({ sourceMap: { includeSources: true, asObject: true }, format: { ascii_only: true } })],
    ["lone surrogate map text", 'var s = "\ud800 x";', () => ({ sourceMap: { includeSources: true } })],
    ["lone surrogate error", 'var \ud800 = 1;', () => ({})],
    ["non-BMP", 'var s = "😀𝒳", \\u{1F600} = 1;', () => ({ sourceMap: { includeSources: true, url: "inline" }, format: { ascii_only: true } })],
    ["unsupported option", "x", () => ({ compress: { nope: 1 } })],
    ["unsupported option 2", "x", () => ({ nope: 1 })],
    ["unsupported mangle option", "x", () => ({ mangle: { nope: 1 } })],
    ["output and format", "x", () => ({ output: {}, format: {} })],
    ["compress number", "x", () => ({ compress: 1 })],
    ["parse error in second file", { "a.js": "var a;", "b.js": "var = ;" }, () => ({})],
    ["bare_returns", "return 1", () => ({ parse: { bare_returns: true } })],
    ["no bare_returns", "return 1", () => ({})],
    ["html5 comments", "<!-- c\nvar a = 1; --> d", () => ({ module: false })],
    ["await in module", "await 1", () => ({ module: true })],
    ["invalid regexp", "var a = /(/;", () => ({})],
    ["format code false", "var a = 1", () => ({ format: { code: false } })],
    ["format preamble", "var a = 1", () => ({ format: { preamble: "/* hi */", wrap_iife: true } })],
    ["output option", "var a = 1; function f(){}", () => ({ output: { beautify: true } })],
    ["timings off", "var a = 1", () => ({ timings: false })],
    ["wrap", "var a = 1; exports.a = a", () => ({ wrap: "lib", enclose: "window,undefined:window" })],
    ["ie8 safari10", "try{}catch(e){var a = function f(){}}", () => ({ ie8: true, safari10: true, mangle: true })],
    ["keep names regexp", "function foo(){} function bar(){} class Baz{} class Qux{} console.log(foo.name, bar.name, Baz.name)", () => ({ mangle: { toplevel: true, keep_fnames: /^foo$/ }, keep_classnames: /^Baz/, compress: false })],
    ["keep_fnames regexp top", "function foo(){} function bar(){} console.log(foo.name, bar.name)", () => ({ toplevel: true, keep_fnames: /^foo$/ })],
    ["reserved", "function foo(a){return a} console.log(foo(1))", () => ({ mangle: { toplevel: true, reserved: ["foo", "a"] } })],
    ["comments regexp", "/*! keep */ /* drop */ var a = 1; // @license x\n", () => ({ format: { comments: /^!|@license/ } })],
    ["comments some", "/*! keep */ /* drop */ var a = 1;", () => ({ format: { comments: "some" } })],
    ["pure_funcs", "pure(1); impure(2); var x = pure(3);", () => ({ compress: { pure_funcs: ["pure"], toplevel: true, unused: true }, mangle: false })],
    ["global_defs", "if (DEBUG) console.log(1); console.log(VERSION, OBJ)", () => ({ compress: { global_defs: { DEBUG: false, VERSION: "1.2", OBJ: { a: 1 } } } })],
    ["special numbers", "var a = 1;", () => ({ compress: { passes: NaN } })],
    ["negative zero", "var a = 1;", () => ({ format: { indent_start: -0 } })],
    ["infinity", "var a = 1;", () => ({ format: { max_line_len: Infinity } })],
    ["dollar keys", "var a = 1;", () => ({ compress: { global_defs: { $$re: 1, $$u: 2 } } })],
    ["dollar key alone", "var a = b;", () => ({ compress: { global_defs: { $$u: 2 } } })],
    ["ecma 5", "var f = () => 1; let x = `a${1}`", () => ({ ecma: 5 })],
    ["ecma 5 output", "var a = {b: 1}; var c = {...a}", () => ({ ecma: 2018, format: { ecma: 5 } })],
    ["sourcemap content string", "var a = 1;", () => ({ sourceMap: { content: '{"version":3,"sources":["orig.js"],"names":[],"mappings":"AAAA"}', includeSources: true } })],
    ["sourcemap content object", "var a = 1;", () => ({ sourceMap: { content: { version: 3, sources: ["orig.js"], names: [], mappings: "AAAA", sourcesContent: ["var a  = 1"] }, includeSources: true, asObject: true } })],
    ["sourcemap content inline", "var a = 1;\n//# sourceMappingURL=data:application/json;base64,eyJ2ZXJzaW9uIjozLCJzb3VyY2VzIjpbIm8uanMiXSwibmFtZXMiOltdLCJtYXBwaW5ncyI6IkFBQUEifQ==\n", () => ({ sourceMap: { content: "inline", url: "inline" } })],
    ["sourcemap content inline missing", "var a = 1;\n", () => ({ sourceMap: { content: "inline" } })],
    ["sourcemap content inline two files", { a: "a", b: "b" }, () => ({ sourceMap: { content: "inline" } })],
    ["sourcemap bad content", "var a = 1;", () => ({ sourceMap: { content: "{" } })],
    ["sourcemap includeSources spidermonkey input", "var a = 1;", () => ({ sourceMap: { includeSources: true, asObject: true, filename: 5, root: 7 } })],
    ["nameCache", "var longName = 1; var o = {_prop: longName}; console.log(o._prop, longName)", () => ({ nameCache: {}, mangle: { toplevel: true, properties: { regex: /^_/ } } })],
    ["nameCache given", "var longName = 1; var other = 2; console.log(longName, other)", () => ({ nameCache: { vars: { props: { $longName: "zz" } } }, mangle: { toplevel: true } })],
    ["nameCache props given", "var o = {_a: 1, _b: 2}; console.log(o._a, o._b)", () => ({ nameCache: { props: { props: { $_a: "keep" } } }, mangle: { properties: { regex: /^_/ } } })],
    ["nameCache with a Map", "var longName = 1; var other = 2; console.log(longName, other)", () => ({ nameCache: { vars: { props: new Map([["$longName", "zz"]]) } }, mangle: { toplevel: true } })],
    ["nameCache props with a Map", "var o = {_a: 1, _b: 2}; console.log(o._a, o._b)", () => ({ nameCache: { props: { props: new Map([["$_a", "keep"]]) } }, mangle: { properties: { regex: /^_/ } } })],
    ["nameCache null", "var o = {_a: 1};", () => ({ nameCache: null, mangle: { properties: true } })],
    ["mangle properties", "var o = {_a: 1, b: 2, 'q': 3}; console.log(o._a, o.b, o.q)", () => ({ mangle: { properties: { keep_quoted: true, builtins: false, debug: "X", reserved: ["b"] } }, compress: false })],
    ["mangle properties keep_quoted strict", "var o = {_a: 1, 'q': 3}; console.log(o._a, o.q)", () => ({ mangle: { properties: { keep_quoted: "strict" } } })],
    ["spidermonkey format", "var a = 1 + 2;", () => ({ format: { spidermonkey: true } })],
    ["spidermonkey format code false", "var a = 1 + 2;", () => ({ format: { spidermonkey: true, code: false }, compress: false })],
    ["compress false mangle false", "var  a  =  1 ;", () => ({ compress: false, mangle: false })],
    ["toplevel", "var a = 1; function f(){ return a } console.log(f())", () => ({ toplevel: true, compress: { passes: 3 }, mangle: true })],
    ["inline script", "<!--\nvar x=1 //-->", () => ({ compress: false })],
    ["hashbang", "#!/usr/bin/env node\nvar a = 1;", () => ({ format: { shebang: true } })],
    ["regexp g flag", "function aa(){} function ab(){} function ac(){} console.log(aa.name, ab.name, ac.name)", () => ({ keep_fnames: /a/g, toplevel: true })],
];
// what terser-rs refuses on purpose (Terser accepts these): an Error that says why
const refused = [
    ["format.ast", "var a = 1;", () => ({ format: { ast: true } }), /format\.ast is not supported/],
    ["output.ast", "var a = 1;", () => ({ output: { ast: true } }), /format\.ast is not supported/],
    ["function option", "var a = 1;", () => ({ format: { comments: () => true } }), /option format\.comments cannot be passed as a function/],
    ["function option nested", "var a = 1;", () => ({ mangle: { nth_identifier: { get() {} } } }), /option mangle\.nth_identifier\.get cannot be passed as a function/],
    ["function in array", "var a = 1;", () => ({ compress: { pure_funcs: ["a", () => 1] } }), /option compress\.pure_funcs\[1\] cannot be passed as a function/],
    ["bigint option", "var a = 1;", () => ({ compress: { passes: 1n } }), /option compress\.passes cannot be passed as a bigint/],
    ["sourcemap sections", "var a = 1;", () => ({ sourceMap: { content: { version: 3, sections: [] } } }), /^source maps are not supported by terser-rs$/],
    ["circular option", "var a = 1;", () => { const o = {}; o.o = o; return { compress: { global_defs: o } }; }, /circular/],
];
counts.refusedOk = 0;
for (const [name, files, make, pattern] of refused) {
    for (const sync of [true, false]) {
        let err;
        try {
            if (sync) port.minify_sync(files, make());
            else await port.minify(files, make());
        } catch (e) {
            err = e;
        }
        if (err instanceof Error && pattern.test(err.message)) counts.refusedOk++;
        else {
            counts.differ++;
            realWarn("REFUSED CASE FAILED", name, sync, err && err.message);
        }
    }
}
for (const [name, files, make] of cases) {
    for (const sync of [true, false]) await compare(`case ${name}`, files, make, sync);
}
// the same input with the async function, several at once (the libuv pool runs them in parallel)
{
    const text = readFileSync(list[0], "utf8");
    const want = await Promise.all([1, 2, 3, 4, 5, 6].map(() => original.minify(text, { compress: true, mangle: true })));
    const got = await Promise.all([1, 2, 3, 4, 5, 6].map(() => port.minify(text, { compress: true, mangle: true })));
    counts.runs++;
    if (want.every((w, i) => w.code === got[i].code)) counts.same++;
    else counts.differ++;
}

console.warn = realWarn;
console.log(JSON.stringify({ files: list.length, refused: refused.length * 2, sets: chosen, mutantsPerFile: mutantsPer, seed, ...counts, bySet }, null, 1));
process.exit(counts.differ ? 1 : 0);
