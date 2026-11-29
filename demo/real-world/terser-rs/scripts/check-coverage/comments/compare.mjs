// node compare.mjs <print_ast binary> <cases dir> [name-filter]
// Runs `print_ast --batch` on every case (ast.json + optsets.json) and compares byte for byte with expected.json.
// Prints totals per group and every mismatch (case, option set index and options, first differing offset).
import fs from "node:fs";
import path from "node:path";
import os from "node:os";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
const here = path.dirname(fileURLToPath(import.meta.url));
const [bin, casesDir, filter] = process.argv.slice(2);
const optsets = JSON.parse(fs.readFileSync((process.env.OPTSETS || path.join(here, "optsets.json")), "utf8"));
const optsPath = process.env.OPTSETS || path.join(here, "optsets.json");
const dirs = fs.readdirSync(casesDir).filter((d) => !filter || d.includes(filter)).sort();
const groups = {};
const mismatches = [];
const decode = (x) => (x && typeof x === "object" && x.$u16 ? String.fromCharCode(...x.$u16) : x);
function runOne(dir) {
  return new Promise((resolve) => {
    const out = path.join(casesDir, dir, "actual.json");
    try { fs.unlinkSync(out); } catch {}
    const p = spawn(bin, ["--batch", path.join(casesDir, dir, "ast.json"), optsPath, out], { stdio: ["ignore", "ignore", "pipe"] });
    let err = "";
    p.stderr.on("data", (d) => (err += d));
    p.on("close", (code) => resolve({ dir, code, err }));
  });
}
const queue = [...dirs];
const results = [];
await Promise.all(Array.from({ length: Math.max(2, os.cpus().length) }, async () => {
  while (queue.length) results.push(await runOne(queue.shift()));
}));
let total = 0, same = 0;
for (const { dir, code, err } of results.sort((a, b) => a.dir.localeCompare(b.dir))) {
  const g = dir.split("__")[0];
  groups[g] ||= { pairs: 0, same: 0, files: 0 };
  groups[g].files++;
  const expected = JSON.parse(fs.readFileSync(path.join(casesDir, dir, "expected.json"), "utf8"));
  let actual;
  try { actual = JSON.parse(fs.readFileSync(path.join(casesDir, dir, "actual.json"), "utf8")); } catch { actual = null; }
  for (let i = 0; i < optsets.length; i++) {
    total++; groups[g].pairs++;
    const e = expected[i];
    const a = actual && actual[i];
    let ok = false, detail = "";
    if (!a) detail = `no result (exit ${code}) ${err.slice(0, 300)}`;
    else if ("ok" in e && "ok" in a) {
      const x = e.ok, y = decode(a.ok);
      ok = x === y;
      if (!ok) { let k = 0; while (k < x.length && k < y.length && x[k] === y[k]) k++; detail = `differs at ${k}: expected ${JSON.stringify(x.slice(Math.max(0, k - 30), k + 40))} actual ${JSON.stringify(y.slice(Math.max(0, k - 30), k + 40))}`; }
    } else if ("err" in e && "err" in a) { ok = e.err === a.err; if (!ok) detail = `error expected ${JSON.stringify(e.err)} actual ${JSON.stringify(a.err)}`; }
    else detail = `expected ${JSON.stringify(e).slice(0, 120)} actual ${JSON.stringify(a).slice(0, 120)}`;
    if (ok) { same++; groups[g].same++; } else mismatches.push({ dir, i, opts: optsets[i], detail });
  }
}
for (const [g, s] of Object.entries(groups)) console.log(`${g}: ${s.files} inputs, ${s.same}/${s.pairs} identical`);
console.log(`TOTAL: ${same}/${total} identical, ${mismatches.length} mismatches`);
fs.writeFileSync(path.join(casesDir, "..", "mismatches.json"), JSON.stringify(mismatches, null, 1));
for (const m of mismatches.slice(0, Number(process.env.SHOW || 30))) console.log(`MISMATCH ${m.dir} #${m.i} ${JSON.stringify(m.opts)}: ${m.detail}`);
