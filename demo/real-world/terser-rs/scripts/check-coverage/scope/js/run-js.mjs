import fs from "node:fs";
import path from "node:path";
import { writeCombos, corpusFiles, parseBoth, tryParse, dumper, runCombo, COMBOS, events, S } from "./common.mjs";
const W = (process.env.COV_W || "/tmp/check-coverage-scope-work");
const only = process.argv[2];
const manifest = [];
for (const f of corpusFiles()) {
  if (only && !f.id.includes(only)) continue;
  const text = fs.readFileSync(f.file, "utf8");
  const pb = parseBoth(text);
  if (!pb.main) { manifest.push({ id: f.id, skip: "unparseable" }); continue; }
  const flavors = { s: pb.mainModule ? "m" : "s" };
  const parseFlavor = (fl) => tryParse(text, fl === "m");
  const have = { s: true, m: pb.hasModule };
  const entry = { id: f.id, flavors: [] };
  for (const fl of ["s", "m"]) {
    if (fl === "m" && pb.mainModule) continue;   // the "s" flavor already is the module parse
    if (!have[fl]) continue;
    const mod = fl === "m" || pb.mainModule;
    const tree = tryParse(text, mod);
    fs.writeFileSync(`${W}/${f.id}.${fl}.ast.json`, JSON.stringify(dumper.node(tree)));
    const ev = f.id.includes("__mq-") ? { text: "", hooks: [] } : events(tryParse(text, mod));
    fs.writeFileSync(`${W}/${f.id}.${fl}.events.json`, JSON.stringify(ev));
    entry.flavors.push(fl);
    const results = {};
    // `mq-*` inputs hold nodes the printer cannot print (`new AST_Node()`): only the walkers and `equivalent_to` see them
    for (const c of f.id.includes("__mq-") ? [] : COMBOS) {
      const want = c.ast || "s";
      // a combo on the "s" flavor runs on the module parse when the script parse does not exist
      if (want === "m" && !(fl === "m" || pb.mainModule)) continue;
      if (want === "s" && fl !== "s") continue;
      results[c.name] = runCombo(tryParse(text, mod), c);
    }
    fs.writeFileSync(`${W}/${f.id}.${fl}.js.json`, JSON.stringify(results));
  }
  // files that only parse as modules: run the "s" combos on the module parse
  manifest.push(entry);
}
writeCombos(`${W}/combos.json`);
fs.writeFileSync(`${W}/manifest.json`, JSON.stringify(manifest));
console.log("files", manifest.length);
