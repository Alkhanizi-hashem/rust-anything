// node helpers.mjs <out.jsonl> [seed]: cases for the small pure helpers of the port that have a JavaScript
// counterpart (Map, Number.prototype.toString, string functions, Terser's mergeSort, regexp_source_fix, unicode.js):
// examples/helpers_check.rs reads the file and compares. The seed is printed so a run can be repeated.
import fs from "node:fs";
import { T } from "./common.mjs";
import { pathToFileURL } from "node:url";
const imp = (p) => import(pathToFileURL(T + "/" + p).href);
const U = await imp("lib/utils/index.js");
const UC = await imp("lib/unicode.js");
const out = process.argv[2];
let seed = +(process.argv[3] || Date.now() % 2147483647);
console.log("seed", seed);
function rnd() { seed = (seed * 1103515245 + 12345) & 0x7fffffff; return seed / 0x7fffffff; }
const ri = (n) => Math.floor(rnd() * n);
const lines = [];
const L = (...a) => lines.push(JSON.stringify(a));

// ---- numbers: random bit patterns, short decimals, powers and neighbours, ties
const f64 = new Float64Array(1), u64 = new BigUint64Array(f64.buffer);
const bitsHex = (x) => { f64[0] = x; return u64[0].toString(16); };
const nums = [0, -0, NaN, Infinity, -Infinity, 5e-324, 1.7976931348623157e308, 2 ** 53, 2 ** 53 + 2, 2 ** 64, 1e21, 1e21 - 1, 9.999999999999999e20, 123456789012345680000, 1e-6, 1e-7, 0.000001, 1.5e-7, 4.35, 0.1 + 0.2, 100, 1e100, 255, 256, 65535, -255, 4294967295, 4294967296, 2 ** 31, 2 ** 32 * 5 + 7];
for (let e = -330; e <= 310; e++) { const p = Number("1e" + e); nums.push(p, p * 9.999999999999999, p * 0.9999999999999999, p * 1.0000000000000002, p * 3, p * 7.5); }
for (let i = 0; i < 400000; i++) {
  const k = ri(6);
  if (k === 0) { u64[0] = (BigInt(ri(2 ** 30)) << 34n) ^ (BigInt(ri(2 ** 30)) << 4n) ^ BigInt(ri(16)); nums.push(f64[0]); }
  else if (k === 1) nums.push(Math.round(rnd() * 10 ** ri(25)) / 10 ** ri(12));
  else if (k === 2) nums.push(rnd() * 10 ** (ri(60) - 30));
  else if (k === 3) nums.push(Math.floor(rnd() * 2 ** ri(80)));
  else if (k === 4) nums.push(2 ** ri(1000) * (ri(3) - 1) + ri(5));
  else nums.push(Number((rnd() * 1000).toFixed(ri(10))));
}
for (const x of nums) {
  L("num", bitsHex(x), String(x));
  if (!Number.isFinite(x) || Number.isInteger(x)) L("hex", bitsHex(x), x.toString(16));
}

// ---- JS strings from units
const units = (s) => Array.from({ length: s.length }, (_, i) => s.charCodeAt(i));
const alpha = [0x61, 0x5f, 0x24, 0x30, 0x20, 0x5c, 0xa, 0xd, 0, 0x2028, 0x2029, 0x2f, 0xd800, 0xdbff, 0xdc00, 0xdfff, 0x3042, 0xe9, 0xd83d, 0xde00, 0x130, 0x131, 0x17f];
for (let i = 0; i < 6000; i++) {
  const n = ri(9);
  const us = Array.from({ length: n }, () => (ri(4) ? alpha[ri(alpha.length)] : ri(0x10000)));
  const s = String.fromCharCode(...us);
  L("str", us, s.length, us.map((_, k) => (k < s.length ? s.charCodeAt(k) : null)), units(Buffer.from(s, "utf8").toString("utf8")));
  for (let k = 0; k < 3; k++) {
    const a = ri(n + 2), b = ri(n + 3);
    L("slice", us, a, b, units(s.slice(a, b)));
  }
  for (let p = 0; p <= n + 1; p++) {
    L("fullchar", us, p, units(UC.get_full_char(s, p)), p < n ? UC.get_full_char_code(s, p) : null);
  }
  L("fullen", us, UC.get_full_char_length(s), UC.is_basic_identifier_string(s));
  L("regexfix", us, units(U.regexp_source_fix(s)));
  const flags = Array.from({ length: ri(8) }, () => "dgimsuyvxz"[ri(10)]).join("");
  L("flags", flags, U.sort_regexp_flags(flags));
}
for (const code of [0, 0x41, 0xd7ff, 0xe000, 0xffff, 0x10000, 0x10001, 0x1f600, 0x10ffff, 0xd800, 0xdfff]) L("fromcode", code, units(UC.from_char_code(code)));
for (const c of [0xd7ff, 0xd800, 0xdbff, 0xdc00, 0xdfff, 0xe000, 0, 0x10ffff]) L("surr", c, UC.is_surrogate_pair_head(c), UC.is_surrogate_pair_tail(c));

// ---- Map semantics (OMap)
for (let i = 0; i < 400; i++) {
  const m = new Map(), ops = [], want = [];
  const keys = ["a", "b", "c", "d", "e", "", "toString", "x y", "é"];
  for (let k = 0; k < 40; k++) {
    const key = keys[ri(keys.length)], op = ["set", "set", "set", "get", "has", "delete", "clear", "size", "empty", "bump"][ri(10)];
    ops.push([op, key, k]);
    if (op === "set") { m.set(key, k); want.push(null); }
    else if (op === "get") want.push(m.has(key) ? m.get(key) : null);
    else if (op === "has") want.push(m.has(key));
    else if (op === "delete") want.push(m.delete(key));
    else if (op === "clear") { if (ri(6) === 0) { m.clear(); } want.push(null); if (m.size === 0) {} }
    else want.push(m.size);
  }
  // `clear` may or may not have run above: replay exactly
  const m2 = new Map(), want2 = [];
  for (const [op, key, v] of ops) {
    if (op === "set") { m2.set(key, v); want2.push(null); }
    else if (op === "get") want2.push(m2.has(key) ? m2.get(key) : null);
    else if (op === "has") want2.push(m2.has(key));
    else if (op === "delete") want2.push(m2.delete(key));
    else if (op === "clear") { m2.clear(); want2.push(null); }
    else if (op === "empty") want2.push(m2.size === 0);
    else if (op === "bump") { if (m2.has(key)) m2.set(key, m2.get(key) + 100); want2.push(null); }
    else want2.push(m2.size);
  }
  L("omap", ops, want2, Array.from(m2.entries()));
}

// ---- mergeSort: stability and the comparator's sign
for (let i = 0; i < 500; i++) {
  const n = ri(24), arr = Array.from({ length: n }, (_, k) => [ri(6), k]);
  const sorted = U.mergeSort(arr, (a, b) => a[0] - b[0]);
  L("ms", arr, sorted.map((x) => x[1]));
  const desc = U.mergeSort(arr, (a, b) => b[0] - a[0]);
  L("msd", arr, desc.map((x) => x[1]));
}

// ---- truthiness of values
L("truthy", "undef", false); L("truthy", "null", false); L("truthy", "true", true); L("truthy", "false", false);
for (const [k, v] of [["num", 0], ["num", 1], ["num", NaN], ["num", -0], ["num", 0.5], ["str", ""], ["str", "a"], ["str", "0"]]) L("truthy", k + ":" + (Object.is(v, -0) ? "-0" : String(v)), Boolean(v));
L("truthy", "list", true); L("truthy", "node", true); L("truthy", "regex", true);
fs.writeFileSync(out, lines.join("\n") + "\n");
console.log(lines.length, "cases");
