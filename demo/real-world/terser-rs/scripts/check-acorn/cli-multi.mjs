// Several files in one run: `terser f0.js f1.js f2.js -p acorn` (acorn's `program` option joins them): small pairs about
// directives and errors, then PAIRS random sets of two or three files of a list; code, map and first line of stderr.
// Usage: TERSER_RS=<terser binary> node scripts/check-acorn/cli-multi.mjs <file with one path per line>
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, existsSync, rmSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const RUST = process.env.TERSER_RS || join(here, "../../core/target/release/terser");
const NODE_TERSER = join(process.env.TERSER_ROOT || "/tmp/work/terser", "bin/terser");
const list = readFileSync(process.argv[2], "utf8").split("\n").filter(Boolean).filter((f) => { try { return readFileSync(f).length < 40000; } catch { return false; } });
const run = (cmd, args, cwd) => new Promise((resolve) => {
  const p = spawn(cmd, args, { cwd, stdio: ["ignore", "pipe", "pipe"] });
  let out = "", err = "";
  p.stdout.on("data", (d) => (out += d)); p.stderr.on("data", (d) => (err += d));
  p.on("close", (code) => resolve({ code, out, err }));
});
const rd = (f) => (existsSync(f) ? readFileSync(f, "utf8") : null);
let seed = 5;
const rnd = () => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed / 4294967296; };
const small = [
  ["'use strict'; var a = 1;", "var b = 2; b++"], ["(\"use strict\"); a()", "'use strict'; b()"], ["var a = ('x'); ", "'y'; b"], ["", "a"], ["a", ""], ["'a'; 'b'", "'c'"], ["x = 1", "y = ;"], ["x = ;", "y = 1"], ["// c\n'use strict'", "foo()\n// d"], ["foo()", "'use strict'; bar()"], ["a\n", "'use strict'\n(1)"], ["'use strict'\n", "+1"],
];
const sets = [];
for (const [a, b] of small) sets.push([[a, b], false]);
for (let i = 0; i < +(process.env.PAIRS || 120); i++) sets.push([[list[Math.floor(rnd() * list.length)], list[Math.floor(rnd() * list.length)], ...(rnd() < 0.3 ? [list[Math.floor(rnd() * list.length)]] : [])].map((f) => (f.endsWith(".js") || f.endsWith(".mjs") ? readFileSync(f, "utf8") : f)), rnd() < 0.3]);
const base = mkdtempSync(join(tmpdir(), "e2em-"));
let same = 0, bothFail = 0; const diffs = [];
const opts = [["--source-map", "url=m.map"], ["-c", "-m", "--source-map", "url=m.map"]];
for (const [srcs, module] of sets) {
  const dn = join(base, "n"), dr = join(base, "r");
  for (const d of [dn, dr]) { rmSync(d, { recursive: true, force: true }); mkdirSync(d); srcs.forEach((s, i) => writeFileSync(join(d, `f${i}.js`), s)); }
  for (const o of opts) {
    const args = srcs.map((_, i) => `f${i}.js`).concat(["-p", "acorn", ...(module ? ["--module"] : []), ...o, "-o", "out.js"]);
    const [n, r] = await Promise.all([run("node", [NODE_TERSER, ...args], dn), run(RUST, args, dr)]);
    const ok = n.code === r.code && (n.code !== 0 ? n.err.split("\n")[0] === r.err.split("\n")[0] : rd(join(dn, "out.js")) === rd(join(dr, "out.js")) && rd(join(dn, "out.js.map")) === rd(join(dr, "out.js.map")));
    if (ok) { if (n.code !== 0) bothFail++; else same++; } else diffs.push({ srcs: srcs.map((s) => s.slice(0, 40)), module, o, n: n.code, r: r.code, ne: n.err.split("\n")[0], re: r.err.split("\n")[0] });
  }
}
rmSync(base, { recursive: true, force: true });
console.log(JSON.stringify({ sets: sets.length, runs: sets.length * opts.length, identical: same, bothFail, diffs: diffs.length }));
for (const d of diffs.slice(0, 8)) console.log(JSON.stringify(d));
