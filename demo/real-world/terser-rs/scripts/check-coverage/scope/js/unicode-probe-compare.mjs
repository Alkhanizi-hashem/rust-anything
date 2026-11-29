// node unicode-probe-compare.mjs <unicode_probe output>: unicode.rs against lib/unicode.js for every code point
// (the same check as scripts/check-parse/compare-unicode.mjs, on a binary of the caller's choice).
import fs from "node:fs";
import { T } from "./common.mjs";
import { pathToFileURL } from "node:url";
const U = await import(pathToFileURL(T + "/lib/unicode.js").href);
const rust = fs.readFileSync(process.argv[2], "utf8").trim();
let bad = 0, n = 0;
for (let cp = 0; cp <= 0x10ffff; cp++) {
  const s = cp >= 0xd800 && cp < 0xe000 ? String.fromCharCode(cp) : String.fromCodePoint(cp);
  const d = (U.is_identifier_start(s) ? 1 : 0) | (U.is_identifier_char(s) ? 2 : 0) | (U.is_identifier_start_broad(s) ? 4 : 0) | (U.is_identifier_char_broad(s) ? 8 : 0);
  const w = "a" + s + "a";
  const e = (U.is_identifier_string(s, false) ? 1 : 0) | (U.is_identifier_string(s, true) ? 2 : 0) | (U.is_identifier_string(w, false) ? 4 : 0) | (U.is_identifier_string(w, true) ? 8 : 0);
  n++;
  if (rust[2 * cp] !== d.toString(16) || rust[2 * cp + 1] !== e.toString(16)) { if (bad++ < 10) console.log("DIFF U+" + cp.toString(16), "js", d.toString(16), e.toString(16), "rust", rust[2 * cp], rust[2 * cp + 1]); }
}
console.log(`unicode: ${n} code points, ${bad} different`);
process.exit(bad ? 1 : 0);
