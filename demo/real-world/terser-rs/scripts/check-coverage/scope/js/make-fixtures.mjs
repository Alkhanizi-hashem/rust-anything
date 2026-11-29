// node make-fixtures.mjs <core dir>: copies what the JavaScript side computed (in COV_W) for the ids listed in
// FIXTURES of <core>/tests/fixtures.rs into <core>/tests/fixtures, with the combination lists and a sample of
// the helper cases (`helpers.jsonl` of COV_HELPERS), so that `cargo test` repeats the comparison without Node.
import fs from "node:fs";
const W = process.env.COV_W || "/tmp/check-coverage-scope-work";
const core = process.argv[2];
const F = `${core}/tests/fixtures`;
const src = fs.readFileSync(`${core}/tests/fixtures.rs`, "utf8");
const list = /const FIXTURES: &\[&str\] = &\[([\s\S]*?)\];/.exec(src)[1];
const ids = [...list.matchAll(/"([^"]+)"/g)].map((m) => m[1]);
const eqOnly = [...(/const EQ_ONLY_FIXTURES: &\[&str\] = &\[([\s\S]*?)\];/.exec(src)?.[1] || "").matchAll(/"([^"]+)"/g)].map((m) => m[1]);
fs.mkdirSync(F, { recursive: true });
let total = 0;
for (const id of ids) {
  for (const kind of ["ast", "events", "js", "jsmisc", "jsmisc2", "jspm"]) {
    const from = `${W}/${id}.${kind}.json`;
    if (!fs.existsSync(from)) { console.log("missing", from); continue; }
    fs.copyFileSync(from, `${F}/${id}.${kind}.json`); total += fs.statSync(from).size;
  }
}
for (const id of eqOnly) for (const kind of ["ast", "jsmisc2"]) { fs.copyFileSync(`${W}/${id}.${kind}.json`, `${F}/${id}.${kind}.json`); total += fs.statSync(`${W}/${id}.${kind}.json`).size; }
for (const f of ["combos.json", "pm-combos.json"]) fs.copyFileSync(`${W}/${f}`, `${F}/${f}`);
if (process.env.COV_VALUES) fs.copyFileSync(process.env.COV_VALUES, `${F}/astjson-values.json`);
const hp = process.env.COV_HELPERS;
if (hp) {
  // every 150th case of each kind, so that each check keeps a few hundred cases
  const seen = new Map(), out = [];
  for (const line of fs.readFileSync(hp, "utf8").split("\n")) {
    if (!line) continue;
    const op = JSON.parse(line)[0], n = (seen.get(op) || 0) + 1;
    seen.set(op, n);
    if (n % 150 === 1 || ["fromcode", "surr", "truthy"].includes(op)) out.push(line);
  }
  fs.writeFileSync(`${F}/helpers.jsonl`, out.join("\n") + "\n");
  console.log("helpers cases", out.length);
}
console.log("fixtures", ids.length, "bytes", total);
