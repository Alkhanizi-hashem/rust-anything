// Replays fixtures/node-api.jsonl (recorded from Terser's Node API by scripts/check-node-api-fixtures.mjs) against
// `require("terser-rs")`: the code, the map, the result's keys, the errors thrown (class, name, message, and for syntax
// errors filename, line, col, pos), the warnings and the `nameCache`, each in minify_sync or minify. No Terser needed.
// Usage: node package/test.mjs                    (package/index.js; the addon from $TERSER_RS_ADDON)
//        node package/test.mjs --addon <file.node>
//        node package/test.mjs --installed         (`require("terser-rs")` as resolved from the current directory)
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const here = dirname(fileURLToPath(import.meta.url));
const argv = process.argv.slice(2);
const addon = argv.indexOf("--addon");
if (addon >= 0) process.env.TERSER_RS_ADDON = resolve(argv[addon + 1]);
const installed = argv.includes("--installed");
const lib = installed ? createRequire(join(process.cwd(), "x.js"))("terser-rs") : createRequire(import.meta.url)("./index.js");
const { minify, minify_sync } = lib;
assert.equal(typeof minify, "function");
assert.equal(typeof minify_sync, "function");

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

const fixtures = readFileSync(join(here, "fixtures/node-api.jsonl"), "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l));
let failed = 0;
const fail = (name, what, want, got) => {
    failed++;
    if (failed <= 10) console.error(`FAIL ${name}: ${what}\n  want ${JSON.stringify(want)?.slice(0, 300)}\n  got  ${JSON.stringify(got)?.slice(0, 300)}`);
};

const warnings = [];
const realWarn = console.warn;
for (const f of fixtures) {
    const files = revive(f.files);
    const options = revive(f.options);
    warnings.length = 0;
    console.warn = (...a) => warnings.push(a.join(" "));
    let result, error;
    try {
        result = f.sync ? minify_sync(files, options) : await minify(files, options);
    } catch (e) {
        error = e;
    } finally {
        console.warn = realWarn;
    }
    if (f.expect.error) {
        const want = f.expect.error;
        if (!(error instanceof Error)) {
            fail(f.name, "no error", want, result);
            continue;
        }
        const got = { ctor: error.constructor.name, name: error.name, message: error.message, filename: error.filename, line: error.line, col: error.col, pos: error.pos };
        if (JSON.stringify(got) !== JSON.stringify(want)) fail(f.name, "error", want, got);
    } else {
        if (error) {
            fail(f.name, "threw", f.expect.ok, String(error.stack));
            continue;
        }
        const want = f.expect.ok;
        const got = { keys: Object.keys(result).sort(), code: result.code, map: result.map, mapType: typeof result.map };
        if (want.ast) got.ast = JSON.parse(JSON.stringify(result.ast));
        if (want.nameCache) got.nameCache = JSON.parse(JSON.stringify(options.nameCache));
        const expected = { keys: want.keys, code: want.code, map: want.map, mapType: want.mapType, ast: want.ast, nameCache: want.nameCache };
        if (JSON.stringify(got) !== JSON.stringify(expected)) fail(f.name, "result", expected, got);
    }
    if (JSON.stringify(warnings) !== JSON.stringify(f.warnings)) fail(f.name, "warnings", f.warnings, warnings.slice());
}

// what the fixtures cannot hold: functions and BigInt are refused with a message that names the option
const refused = [
    [{ format: { comments: () => true } }, /^terser-rs: option format\.comments cannot be passed as a function$/],
    [{ mangle: { nth_identifier: { get() {} } } }, /option mangle\.nth_identifier\.get cannot be passed as a function/],
    [{ compress: { pure_funcs: ["a", () => 1] } }, /option compress\.pure_funcs\[1\] cannot be passed as a function/],
    [{ compress: { passes: 1n } }, /option compress\.passes cannot be passed as a bigint/],
    [{ format: { ast: true } }, /format\.ast is not supported/],
];
for (const [options, pattern] of refused) {
    assert.throws(() => minify_sync("var a = 1;", options), (e) => e instanceof Error && pattern.test(e.message), JSON.stringify(Object.keys(options)));
    await assert.rejects(minify("var a = 1;", options), (e) => e instanceof Error && pattern.test(e.message));
}
// minify() always rejects, never throws
const promise = minify("var = ;", {});
assert.ok(promise instanceof Promise);
await assert.rejects(promise, (e) => e.name === "SyntaxError" && e.line === 1 && e.col === 4 && e.pos === 4 && e.filename === "0");
// several at once on the thread pool
const many = await Promise.all(Array.from({ length: 8 }, (_, i) => minify(`var value${i} = ${i} + 1; console.log(value${i});`, { compress: true, mangle: true, toplevel: true })));
many.forEach((r, i) => assert.equal(r.code, `console.log(${i + 1});`));

if (failed) {
    console.error(`${failed} of ${fixtures.length} fixtures failed`);
    process.exit(1);
}
console.log(`terser-rs: ${fixtures.length} fixtures match Terser's Node API, ${refused.length * 2} refusals and the async checks pass`);
