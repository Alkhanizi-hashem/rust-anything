import fs from "node:fs";
const W = "/tmp/agents/scope/work", F = "/tmp/agents/scope/core/tests/fixtures";
const ids = ["extra__x-catch.s", "extra__x-props.s", "snip__snip-labels.s", "extra__x-eval.s", "extra__x-err-redeclare.s", "snip__snip-trycatch.s"];
fs.mkdirSync(F, { recursive: true });
let total = 0;
for (const id of ids) {
  for (const [from, to] of [["ast", "ast"], ["events", "events"], ["js", "js"], ["jsmisc", "jsmisc"], ["jspm", "jspm"]]) {
    const src = `${W}/${id}.${from}.json`;
    if (!fs.existsSync(src)) { console.log("missing", src); continue; }
    fs.copyFileSync(src, `${F}/${id}.${to}.json`); total += fs.statSync(src).size;
  }
}
fs.copyFileSync(`${W}/combos.json`, `${F}/combos.json`);
fs.copyFileSync(`${W}/pm-combos.json`, `${F}/pm-combos.json`);
console.log("bytes", total);
