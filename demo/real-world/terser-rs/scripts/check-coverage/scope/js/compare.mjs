import fs from "node:fs";
const W = (process.env.COV_W || "/tmp/check-coverage-scope-work");
const suffix = process.argv[2] || "";  // e.g. "" or ".pm"
const kindJs = process.argv[3] || "js", kindRs = process.argv[4] || "rs";
function diff(a, b, p = "") {
  if (a === b) return null;
  if (typeof a !== typeof b || a === null || b === null || typeof a !== "object") return `${p}: js=${JSON.stringify(a)?.slice(0, 120)} rs=${JSON.stringify(b)?.slice(0, 120)}`;
  if (Array.isArray(a) !== Array.isArray(b)) return `${p}: array/object mismatch`;
  if (Array.isArray(a)) {
    if (a.length !== b.length) return `${p}: length js=${a.length} rs=${b.length}`;
    for (let i = 0; i < a.length; i++) { const d = diff(a[i], b[i], p + "[" + i + "]"); if (d) return d; }
    return null;
  }
  const ka = Object.keys(a).sort(), kb = Object.keys(b).sort();
  if (ka.join() !== kb.join()) return `${p}: keys js=${ka} rs=${kb}`;
  for (const k of ka) { const d = diff(a[k], b[k], p + "." + k); if (d) return d; }
  return null;
}
const man = JSON.parse(fs.readFileSync(`${W}/manifest.json`));
let total = 0, same = 0; const bad = [];
const perCombo = {};
for (const e of man) for (const fl of e.flavors || []) {
  const jf = `${W}/${e.id}.${fl}.${kindJs}.json`, rf = `${W}/${e.id}.${fl}.${kindRs}.json`;
  if (!fs.existsSync(jf)) continue;
  const js = JSON.parse(fs.readFileSync(jf));
  let rs = {};
  try { rs = JSON.parse(fs.readFileSync(rf)); } catch (_) {}
  for (const k of Object.keys(js)) {
    total++; perCombo[k] ??= [0, 0];
    perCombo[k][0]++;
    const d = rs[k] === undefined ? "missing in rust" : diff(js[k], rs[k]);
    if (!d) { same++; perCombo[k][1]++; } else bad.push(`${e.id}.${fl} ${k}: ${d}`);
  }
}
console.log(`compared ${total}, identical ${same}, different ${bad.length}`);
for (const [k, [n, s]] of Object.entries(perCombo)) console.log(`  ${k}: ${s}/${n}`);
console.log(bad.slice(0, +(process.env.SHOW || 15)).join("\n"));
