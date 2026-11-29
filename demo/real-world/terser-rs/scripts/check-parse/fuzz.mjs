// node fuzz.mjs [iterations] [seed]: truncates and mutates corpus files (and the hand-written cases)
// at random byte offsets and compares the result (tree or error message/line/col/pos) with Terser's.
import fs from "node:fs";
import path from "node:path";
import os from "node:os";
import { pathToFileURL } from "node:url";
import { compareOne, closeJs } from "./compare-lib.mjs";

const N = +(process.argv[2] || 2000);
let seed = +(process.argv[3] || 12345) >>> 0;
const rnd = () => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed / 4294967296; };
const ri = (n) => Math.floor(rnd() * n);

const files = [];
for (const d of ["real", "snip", "lib", "big"]) for (const f of fs.readdirSync("/tmp/work/corpus/" + d)) if (f.endsWith(".js")) files.push(path.join("/tmp/work/corpus", d, f));
const here = path.dirname(new URL(import.meta.url).pathname);
const cases = (await import(pathToFileURL(path.join(here, "cases.mjs")).href)).default;
const WHOLE = !!process.env.FUZZ_WHOLE; // whole corpus files only, no windows
const sources = WHOLE ? files.map((f) => fs.readFileSync(f)) : [...files.map((f) => fs.readFileSync(f)), ...cases.map((c) => Buffer.from(c, "utf8"))];
const BITS = ["(", ")", "{", "}", "[", "]", ";", ",", ".", "`", "'", "\"", "/", "\\", "*", "=>", "=", "?", ":", "${", "/*", "*/", "//", "<!--", "-->", "#", "@", "\n", "0x", "1e", "..", "?.", "await ", "yield ", "async ", "class ", "function ", "static ", "get ", "'use strict';", " ", "\ud83d", "é", "\\u{", "\\u00", "1_", "0b2", "/[", "type "];
function mutate(buf) {
  let b = Buffer.from(buf);
  const kind = ri(8);
  // large files: work on a window so that most inputs are small
  let off = 0;
  if (!WHOLE && b.length > 3000 && kind >= 2) { off = ri(b.length - 2000); b = b.subarray(off, off + 200 + ri(1800)); }
  const p = ri(b.length + 1);
  switch (kind) {
    case 0: case 1: return b.subarray(0, p); // truncate
    case 2: return Buffer.concat([b.subarray(0, p), b.subarray(p + 1 + ri(8))]); // delete
    case 3: return Buffer.concat([b.subarray(0, p), Buffer.from(BITS[ri(BITS.length)]), b.subarray(p)]); // insert token
    case 4: { const c = Buffer.from(b); if (c.length) c[ri(c.length)] = ri(256); return c; } // random byte
    case 5: return Buffer.concat([b.subarray(0, p), Buffer.from(BITS[ri(BITS.length)]), b.subarray(p + 1)]); // replace
    case 6: { const q = ri(b.length + 1); return Buffer.concat([b.subarray(0, p), b.subarray(Math.min(p, q), Math.max(p, q)), b.subarray(p)]); } // duplicate chunk
    default: return Buffer.concat([b.subarray(0, p), b.subarray(p).subarray(0, 40), Buffer.from(BITS[ri(BITS.length)]), b.subarray(p)]);
  }
}
const jobs = [];
for (let i = 0; i < N; i++) {
  let b = sources[ri(sources.length)];
  b = mutate(b);
  if (rnd() < 0.3) b = mutate(b);
  jobs.push(b.toString("utf8"));
}
let next = 0, ok = 0; const kinds = {}; const bad = [];
async function worker() {
  while (next < jobs.length) {
    const src = jobs[next++];
    const o = rnd() < 0.5 ? {} : { module: true };
    let r;
    try { r = await compareOne(src, o); } catch (e) { r = { ok: false, kind: "harness", detail: String(e) }; }
    kinds[r.kind] = (kinds[r.kind] || 0) + 1;
    if (r.ok) ok++; else bad.push({ src, o, ...r });
  }
}
await Promise.all(Array.from({ length: 8 }, worker));
console.log(`fuzz: ${jobs.length} inputs: ${ok} identical, ${bad.length} different`, JSON.stringify(kinds));
const FAILDIR = process.env.FUZZ_FAILURES || "/tmp/agents/parse/fuzz-failures";
fs.mkdirSync(FAILDIR, { recursive: true });
bad.slice(0, 40).forEach((b, i) => {
  fs.writeFileSync(`${FAILDIR}/${i}.js`, b.src);
  console.log("MISMATCH", i, b.src.length, "bytes", JSON.stringify(b.o), b.kind, b.detail, "\n   js:", b.js, "\n   rs:", b.rs);
});
await closeJs();
process.exit(bad.length ? 1 : 0);
