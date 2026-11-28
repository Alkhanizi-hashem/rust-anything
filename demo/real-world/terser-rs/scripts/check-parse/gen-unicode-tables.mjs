// Generates the range tables of core/src/unicode.rs from Terser's own lib/unicode.js (same Node).
// usage: node gen-unicode-tables.mjs <terser root> > tables.rs.txt
import path from "node:path";
import { pathToFileURL } from "node:url";
const root = process.argv[2];
const U = await import(pathToFileURL(path.join(root, "lib/unicode.js")).href);
function ranges(pred) {
  const out = [];
  let start = -1;
  for (let cp = 0; cp <= 0x110000; cp++) {
    const inr = cp <= 0x10ffff && !(cp >= 0xd800 && cp < 0xe000) && pred(String.fromCodePoint(cp));
    if (inr && start < 0) start = cp;
    if (!inr && start >= 0) { out.push([start, cp - 1]); start = -1; }
  }
  return out;
}
// lone surrogates must be false everywhere
for (const f of [U.is_identifier_start, U.is_identifier_char, U.is_identifier_start_broad, U.is_identifier_char_broad])
  for (let u = 0xd800; u < 0xe000; u++) if (f(String.fromCharCode(u))) throw new Error("lone surrogate matches");
function emit(name, rs) {
  console.log(`static ${name}: &[(u32, u32)] = &[`);
  let line = "   ";
  for (const [a, b] of rs) {
    const s = ` (0x${a.toString(16).toUpperCase()}, 0x${b.toString(16).toUpperCase()}),`;
    if (line.length + s.length > 100) { console.log(line); line = "   "; }
    line += s;
  }
  console.log(line);
  console.log("];");
}
emit("ID_START_BROAD", ranges(U.is_identifier_start_broad));
emit("ID_CONTINUE_BROAD", ranges(U.is_identifier_char_broad));
emit("ID_START_NARROW", ranges(U.is_identifier_start));
emit("ID_CONTINUE_NARROW", ranges(U.is_identifier_char));
