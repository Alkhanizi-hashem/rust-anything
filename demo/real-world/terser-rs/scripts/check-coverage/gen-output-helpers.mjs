// node gen-output-helpers.mjs <terser clone> <seed> > fixtures/output_helpers.json
// What V8 (and Terser's own source for `comments` strings) gives for the small helpers of core/src/output.rs:
// Number(string), `x | 0`, and `/^\/.*\/[a-zA-Z]*$/.test(string)`; replayed by the unit tests of output.rs.
import fs from "node:fs";
import path from "node:path";
const [root, seedArg] = process.argv.slice(2);
const { pathToFileURL } = await import("node:url");
const A = await import(pathToFileURL(path.join(path.resolve(root), "lib/ast.js")).href);
await import(pathToFileURL(path.join(path.resolve(root), "lib/output.js")).href);
const src = fs.readFileSync(path.join(root, "lib/output.js"), "utf8");
if (!src.includes("/^\\/.*\\/[a-zA-Z]*$/.test(options.comments)")) throw new Error("comments regexp not found in output.js");
const isRegexString = (s) => /^\/.*\/[a-zA-Z]*$/.test(s); // the regexp of output.js, checked above
let seed = (+seedArg || 1) >>> 0;
const rnd = () => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed / 4294967296; };
const ri = (n) => Math.floor(rnd() * n);
const hand = ["", " ", "\t\n", "0", "-0", "+0", "1", " 12 ", " 12﻿", "0x10", "0X1f", "0xg", "0x", "0b101", "0B2", "0o17", "0O8", "0o", "-0x10", "+0x10", "1e3", "1E-3", "1e", "1e+", ".5", "5.", ".", "+.5", "-.5e1", "Infinity", "-Infinity", "+Infinity", "infinity", "INFINITY", "NaN", "abc", "1_0", "1 2", "12px", "1,5", "0.1", "1e1000", "-1e1000", "1e-1000", "00012", "0.0000001", "9007199254740993", "123456789012345678901234567890", "  5  ", "᠎5", "5​"];
const strs = [...hand];
const ALPHA = "0123456789abcdefxXoObBeE.+-_ nIg\t";
for (let k = 0; k < 1200; k++) { let s = ""; const n = 1 + ri(7); for (let i = 0; i < n; i++) s += ALPHA[ri(ALPHA.length)]; strs.push(s); }
const num = (x) => (Number.isNaN(x) ? "nan" : Object.is(x, -0) ? "-0" : x === Infinity ? "inf" : x === -Infinity ? "-inf" : x);
const numbers = [...new Set(strs)].map((s) => ({ s, n: num(Number(s)) }));
const f64 = new Float64Array(1), u32 = new Uint32Array(f64.buffer);
const ds = [NaN, Infinity, -Infinity, 0, -0, 1, -1, 1.9, -1.9, 2147483647, 2147483648, 4294967295, 4294967296, 4294967297, -2147483648, -2147483649, 1e10, 1e21, 1e300, 2015, 2015.7, 5, 6, 2009, 2014, 2.5e9, -2.5e9, 9007199254740993, 18446744073709551616, 1.8446744073709552e19 + 4096];
for (let k = 0; k < 300; k++) { u32[0] = (rnd() * 4294967296) >>> 0; u32[1] = (rnd() * 4294967296) >>> 0; ds.push(f64[0]); }
for (let k = 0; k < 200; k++) ds.push((rnd() - 0.5) * 10 ** ri(25));
const int32 = ds.map((x) => { f64[0] = x; return { hi: u32[1], lo: u32[0], v: x | 0 }; });
const rs = ["/a/", "/a/g", "//", "/", "/a", "a/", "/a/1", "/a/ g", "/a\n/", "/a\r/g", "/a /", "/a /g", "/é/i", "/a/é", "/a/G", "/ /", "/a/b/c", "/*/", "//a", "/a//", "///", "/\\//g", "/[/]/", "/a/gi\n", "x/a/", "some", "all", "", "/ /g ", "/\v/", "/\f/", "/\u0085/", "/ /"];
const regex_strings = rs.map((s) => ({ s, r: isRegexString(s) }));
// `make_num` of output.js, which Terser applies to the text of a Number whose value is a string (and to every number)
const mn = ["1.5e", "1.e5", "1.5ex", "1.5e-", "1.5e-x", "1.5e5x", "0.5", "1e21", "1.5e5", "1.25e-10", "5e-7", "1e+3", "0.000001", ".5", "5.", " 5 ", "Infinity", "NaN", "1e1000", "0x10", "-1", "", "x", "0", "00", "1.0", "100", "1e5", "1.5e+5", "1.5E5", "0.0", "0.00", "0.0001", "100000", "1000000", "1.2e-5", "9.99e-7", "2e-1", "1.5e05", "1.5e-05", "1.5e999", "1.5e-999", "5e-324", "123456789", "1.0e5", ".0005", "0.05", "1.e", "e5", "e", "1e", "1.5.5e5", "1.55e5.5", "-1.5e5", "+1.5e5", "1.5e+", "1.5e+x", "3.14e0", "3.14e-0", "0b11", "0o17", "017", "1_000", "١٢٣"];
for (let k = 0; k < 400; k++) { let t = ""; const n = 1 + ri(9); const AL = "0123456789....ee-+x "; for (let i = 0; i < n; i++) t += AL[ri(AL.length)]; mn.push(t); }
const make_num_strings = [...new Set(mn)].map((t) => { let out; try { out = { ok: new A.AST_Toplevel({ body: [new A.AST_SimpleStatement({ body: new A.AST_Number({ value: t }) })] }).print_to_string() }; } catch (e) { out = { err: String(e.message) }; } return { s: t, out }; });
process.stdout.write(JSON.stringify({ numbers, int32, regex_strings, make_num_strings }) + "\n");
