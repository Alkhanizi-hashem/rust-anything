// node unicode-out.mjs <helpers_check binary>: unicode_out.rs against lib/unicode.js (and \p{ID_Start} /
// \p{ID_Continue}, which output.js uses) for every code point that is not a surrogate.
import { execFileSync } from "node:child_process";
import { T } from "./common.mjs";
import { pathToFileURL } from "node:url";
const UC = await import(pathToFileURL(T + "/lib/unicode.js").href);
const rust = execFileSync(process.argv[2], ["--unicode-out"], { maxBuffer: 1 << 30 }).toString().trim();
const IDS = /^\p{ID_Start}$/u, IDC = /^\p{ID_Continue}$/u;
let bad = 0, n = 0, pos = 0;
for (let cp = 0; cp <= 0x10ffff; cp++) {
  if (cp >= 0xd800 && cp < 0xe000) continue;
  const s = String.fromCodePoint(cp), w = "a" + s + "a";
  const d = [UC.is_identifier_start(s), UC.is_identifier_char(s), UC.is_identifier_start_broad(s), UC.is_identifier_char_broad(s), IDS.test(s), IDC.test(s)].reduce((a, b, i) => a | (b ? 1 << i : 0), 0);
  const e = [UC.is_identifier_string(s, false), UC.is_identifier_string(s, true), UC.is_identifier_string(w, false), UC.is_identifier_string(w, true), UC.is_basic_identifier_string(s), UC.is_surrogate_pair_head(cp), UC.is_surrogate_pair_tail(cp)].reduce((a, b, i) => a | (b ? 1 << i : 0), 0);
  const want = (d & 15).toString(16) + (d >> 4).toString(16) + (e & 15).toString(16) + (e >> 4).toString(16);
  const got = rust.slice(pos, pos + 4); pos += 4;
  n++;
  if (got !== want && bad++ < 10) console.log("DIFF U+" + cp.toString(16), "js", want, "rust", got);
}
console.log(`unicode_out: ${n} code points, ${bad} different`);
process.exit(bad ? 1 : 0);
