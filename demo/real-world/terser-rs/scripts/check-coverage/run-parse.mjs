// node run-parse.mjs <cases.mjs>...: each case is a string (run with {} and {module:true}) or [src, opts] or [src, [opts...]];
// compares Terser's parse (tree or error message/line/col/pos) with the port's dump_ast (DUMP_AST env).
import { pathToFileURL } from "node:url";
import path from "node:path";
import os from "node:os";
import { compareOne, closeJs } from "../check-parse/compare-lib.mjs";

const jobs = [];
for (const f of process.argv.slice(2)) {
  const cases = (await import(pathToFileURL(path.resolve(f)).href)).default;
  for (const c of cases) {
    if (typeof c === "string") { jobs.push({ src: c, o: {} }, { src: c, o: { module: true } }); continue; }
    const [src, o] = c;
    for (const oo of Array.isArray(o) ? o : [o]) jobs.push({ src, o: oo });
  }
}
// CHUNK=i CHUNKS=n: only the jobs j with j % n == i (a fresh process, a fresh Terser worker, for every chunk)
if (process.env.CHUNKS) { const n = +process.env.CHUNKS, i = +process.env.CHUNK; const keep = jobs.filter((_, j) => j % n === i); jobs.length = 0; jobs.push(...keep); }
let ok = 0; const kinds = {}; const bad = []; let next = 0;
async function worker() {
  while (next < jobs.length) {
    const j = jobs[next++];
    let r;
    try { r = await compareOne(j.src, j.o); } catch (e) { r = { ok: false, kind: "harness", detail: String(e) }; }
    kinds[r.kind] = (kinds[r.kind] || 0) + 1;
    if (r.ok) ok++; else bad.push({ ...j, ...r });
  }
}
await Promise.all(Array.from({ length: 4 }, worker));
console.log(`${jobs.length} (input, options) pairs: ${ok} identical, ${bad.length} different`, JSON.stringify(kinds));
for (const b of bad.slice(0, 60)) console.log("MISMATCH", JSON.stringify(b.src.slice(0, 160)), JSON.stringify(b.o), b.kind, b.detail, "\n   js:", b.js, "\n   rs:", b.rs);
await closeJs();
process.exit(bad.length ? 1 : 0);
