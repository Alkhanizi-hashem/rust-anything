// node gen-parse-helpers.mjs <terser clone> <seed> > fixtures/parse_helpers.json
// Records what Terser's own number helpers (lib/parse.js: the RE_* regexps and parse_js_number, taken from the source
// text because parse.js does not export them) and V8's Number#toString give on many strings and doubles. The unit
// tests of core/src/parse.rs replay the table against the Rust helpers.
import fs from "node:fs";
import path from "node:path";
const [root, seedArg] = process.argv.slice(2);
const src = fs.readFileSync(path.join(root, "lib/parse.js"), "utf8");
const re = {};
for (const name of ["RE_HEX_NUMBER", "RE_OCT_NUMBER", "RE_ES6_OCT_NUMBER", "RE_BIN_NUMBER", "RE_DEC_NUMBER", "RE_BIG_INT"]) {
  const m = src.match(new RegExp(`var ${name} = (/.*/[a-z]*);`));
  re[name] = eval(m[1]);
}
const fnText = src.slice(src.indexOf("function parse_js_number"), src.indexOf("class JS_Parse_Error"));
const parse_js_number = new Function("RE_HEX_NUMBER", "RE_OCT_NUMBER", "RE_ES6_OCT_NUMBER", "RE_BIN_NUMBER", "RE_DEC_NUMBER", `${fnText}; return parse_js_number;`)(re.RE_HEX_NUMBER, re.RE_OCT_NUMBER, re.RE_ES6_OCT_NUMBER, re.RE_BIN_NUMBER, re.RE_DEC_NUMBER);
let seed = (+seedArg || 1) >>> 0;
const rnd = () => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed / 4294967296; };
const ri = (n) => Math.floor(rnd() * n);
const hand = ["", "0", "1", "Infinity", "-Infinity", "+Infinity", "+5", "-5", " 5", "5 ", "\t5\n", "﻿5", "5 ", "0x", "0xFF", "0XFF", "0xfg", "0b101", "0B1", "0b2", "0o17", "0O7", "0o8", "017", "018", "08", "09.5", "1e5", "1E5", "1e+5", "1e-5", "1e", "1e+", ".5", "5.", ".", "1.5.5", "1n", "0xan", "0xAn", "0b1n", "1N", "0xAN", "0b1N", "0o7n", "nn", "n", "1e5n", "-0", "+0", "0.0", "00", "0_1", "1_0", "5e", "5e-", ".e5", "1.e5", "-.5", "+.5e1", "Infinityx", "infinity", "NaN", "0x1.5", "0b1.1", "1e1000", "1e-1000", "123456789012345678901234567890", "0.1e1", "0e0", "0xFFFFFFFFFFFFFFFFFFFF", "0b" + "1".repeat(70), "0o" + "7".repeat(30), "00000000000000000000000000000001", "1" + "0".repeat(400), "12e3456", "5E-324", "4.9e-324", "2.5e-324", "1.7976931348623157e308", "1.7976931348623159e308"];
const ALPHA = "0123456789abcdefABCDEFxXoObBnNeE.+-_ Ig";
const strs = [...hand];
for (let k = 0; k < 1500; k++) { let s = ""; const n = 1 + ri(7); for (let i = 0; i < n; i++) s += ALPHA[ri(ALPHA.length)]; strs.push(s); }
for (let k = 0; k < 400; k++) { // plausible numbers
  const pre = ["", "0x", "0b", "0o", "0X", "0B", "0O", "0"][ri(8)];
  const digs = "0123456789abcdef"; let s = pre; const n = 1 + ri(8); for (let i = 0; i < n; i++) s += digs[ri(pre === "0b" || pre === "0B" ? 2 : pre === "0o" || pre === "0O" || pre === "0" ? 8 : 16)];
  if (rnd() < 0.3) s += "n"; if (rnd() < 0.2) s += ["e5", "e-5", ".5", "e+1"][ri(4)];
  strs.push(s);
}
const num = (x) => (x === undefined || Number.isNaN(x) ? "nan" : Object.is(x, -0) ? "-0" : x === Infinity ? "inf" : x === -Infinity ? "-inf" : x);
const numbers = [...new Set(strs)].map((s) => ({
  s,
  hex: re.RE_HEX_NUMBER.test(s), oct: re.RE_OCT_NUMBER.test(s), es6oct: re.RE_ES6_OCT_NUMBER.test(s), bin: re.RE_BIN_NUMBER.test(s), dec: re.RE_DEC_NUMBER.test(s), big: re.RE_BIG_INT.test(s),
  e: num(parse_js_number(s, true)), noe: num(parse_js_number(s, false)),
}));
// doubles: bit patterns -> String(x)
const f64 = new Float64Array(1), u32 = new Uint32Array(f64.buffer);
const doubles = [NaN, Infinity, -Infinity, 0, -0, 1, -1, 0.5, -0.5, 1e21, 1e-7, 1e-6, 123456789012345680000, 2 ** 53, 2 ** 53 + 2, -(2 ** 53), 5e-324, 1.7976931348623157e308, 0.1, 100, 1e300, -1e-300, 4294967296, 1.5e-10, 123456.789, 1e20, 1e21 - 1, 0.000001, 0.0000001, 255, 1 / 3, 2 / 3, 1e23, 8.41e21];
for (let k = 0; k < 400; k++) { u32[0] = (rnd() * 4294967296) >>> 0; u32[1] = (rnd() * 4294967296) >>> 0; doubles.push(f64[0]); }
for (let k = 0; k < 200; k++) doubles.push((rnd() - 0.5) * 10 ** (ri(40) - 20));
for (let k = 0; k < 100; k++) doubles.push(Math.round(rnd() * 10 ** ri(25)));
const dbl = doubles.map((x) => { f64[0] = x; return { hi: u32[1], lo: u32[0], s: String(x) }; });
// regexp literals: tok.value.match(/^\/(.*)\/(\w*)$/) of parse.js (checked below to be the text in the source)
if (!src.includes("tok.value.match(/^\\/(.*)\\/(\\w*)$/)")) throw new Error("regexp literal match not found in parse.js");
const RLA = ["/", "/", "a", "\n", "\r", "\u00e9", "g", "_", "\u2028", "\u2029", "\\", "[", "]", " ", "1", "$", "\u{1F600}", "u"];
const rl = ["/a/", "/a/g", "//", "///", "/", "", "a", "/a", "a/", "/a/é", "/a\n/", "/a/\n", "/a\n/g", "/a/b/c", "/a//g", "/\\//g", "/[/]/gi", "/a/ g", "/a/1_$", "/a/$"];
for (let k = 0; k < 600; k++) { let t = ""; const n = ri(9); for (let i = 0; i < n; i++) t += RLA[ri(RLA.length)]; rl.push(t); }
for (let k = 0; k < 300; k++) { let b = "", f = ""; for (let i = ri(6); i > 0; i--) b += RLA[ri(RLA.length)]; for (let i = ri(4); i > 0; i--) f += RLA[ri(RLA.length)]; rl.push("/" + b + "/" + f); }
const regexps = [...new Set(rl)].map((t) => { const m = t.match(/^\/(.*)\/(\w*)$/); return { s: t, m: m ? [m[1], m[2]] : null }; });
process.stdout.write(JSON.stringify({ numbers, doubles: dbl, regexps }) + "\n");
