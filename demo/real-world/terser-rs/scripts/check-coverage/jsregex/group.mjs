// node group.mjs ../regex/cases.jsonl jcases.jsonl : turns regex_diff cases into jsregex_diff cases by
// grouping consecutive cases with the same pattern and flags (one RegExp object, several tests).
import fs from "fs";
const out = [];
let cur = null;
for (const line of fs.readFileSync(process.argv[2], "utf8").split("\n")) {
    if (!line) continue;
    const c = JSON.parse(line);
    const key = JSON.stringify([c.s, c.f]);
    if (cur && cur.key === key) cur.inputs.push(c.i);
    else { if (cur) out.push(cur); cur = { key, s: c.s, f: c.f, inputs: [c.i] }; }
}
if (cur) out.push(cur);
fs.writeFileSync(process.argv[3], out.map((c) => JSON.stringify({ s: c.s, f: c.f, inputs: c.inputs })).join("\n") + "\n");
