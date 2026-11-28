// node compare-cases.mjs [cases.mjs]: every hand-written input under several option sets.
import { pathToFileURL } from "node:url";
import path from "node:path";
import { compareOne, closeJs } from "./compare-lib.mjs";
import os from "node:os";

const file = process.argv[2] || path.join(path.dirname(new URL(import.meta.url).pathname), "cases.mjs");
const cases = (await import(pathToFileURL(path.resolve(file)).href)).default;
const sets = [
  [{}, () => true],
  [{ module: true }, () => true],
  [{ strict: true }, (i) => i % 3 === 0],
  [{ bare_returns: true }, (i) => i % 3 === 1],
  [{ html5_comments: false }, (i) => i % 4 === 0],
  [{ shebang: false }, (i) => i % 7 === 0],
  [{ expression: true }, (i) => i % 2 === 0],
  [{ module: true, strict: true, bare_returns: true }, (i) => i % 5 === 0],
];
const jobs = [];
cases.forEach((src, i) => { for (const [o, sel] of sets) if (sel(i)) jobs.push({ src, o }); });
let ok = 0; const kinds = {}; const bad = [];
let next = 0;
async function worker() {
  while (next < jobs.length) {
    const j = jobs[next++];
    let r;
    try { r = await compareOne(j.src, j.o); } catch (e) { r = { ok: false, kind: "harness", detail: String(e) }; }
    const k = r.kind; kinds[k] = (kinds[k] || 0) + 1;
    if (r.ok) ok++; else bad.push({ ...j, ...r });
  }
}
// the JS side is one worker (serialized); the Rust spawns overlap
await Promise.all(Array.from({ length: Math.min(8, os.cpus().length * 2) }, worker));
console.log(`${cases.length} inputs, ${jobs.length} (input, options) pairs: ${ok} identical, ${bad.length} different`, JSON.stringify(kinds));
for (const b of bad.slice(0, 60)) console.log("MISMATCH", JSON.stringify(b.src.slice(0, 120)), JSON.stringify(b.o), b.kind, b.detail, "\n   js:", b.js, "\n   rs:", b.rs);
await closeJs();
process.exit(bad.length ? 1 : 0);
