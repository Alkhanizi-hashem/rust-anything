// node compare-corpus.mjs [dirs...]: every .js file under the corpus dirs, module:false and module:true.
import fs from "node:fs";
import path from "node:path";
import { compareOne, closeJs } from "./compare-lib.mjs";

const dirs = process.argv.slice(2);
if (!dirs.length) dirs.push(...["real", "snip", "lib", "big"].map((d) => "/tmp/work/corpus/" + d));
let total = 0, ok = 0; const kinds = {}; const bad = [];
for (const d of dirs) {
  let n = 0, nok = 0;
  for (const f of fs.readdirSync(d).filter((f) => f.endsWith(".js")).sort()) {
    const text = fs.readFileSync(path.join(d, f), "utf8");
    for (const module of [false, true]) {
      const r = await compareOne(text, { module });
      total++; n++;
      kinds[r.kind + (module ? "/module" : "/script")] = (kinds[r.kind + (module ? "/module" : "/script")] || 0) + 1;
      if (r.ok) { ok++; nok++; } else bad.push({ file: path.join(d, f), module, ...r });
    }
  }
  console.log(`${d}: ${nok}/${n} identical`);
}
console.log(`TOTAL ${ok}/${total} identical`, JSON.stringify(kinds));
for (const b of bad.slice(0, 30)) console.log("MISMATCH", b.file, b.module ? "module" : "script", b.kind, b.detail);
await closeJs();
process.exit(bad.length ? 1 : 0);
