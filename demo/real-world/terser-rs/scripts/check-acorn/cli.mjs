// End to end: `terser a.js -p acorn <opts> -o out.js` in Node vs the Rust binary (`cargo build --release`): the code,
// the .map file, the exit status and, when both fail, the first line of stderr, for every STEP-th file of a list
// (script and module, with and without `-c -m`; CONFIGS and EXTRA change the options).
// Usage: node scripts/check-acorn/cli.mjs <file with one path per line>   (STEP=n OFFSET=n LIMIT=n MAXSIZE=bytes)
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, existsSync, rmSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const RUST = process.env.TERSER_RS || join(here, "../../core/target/release/terser");
const NODE_TERSER = join(process.env.TERSER_ROOT || "/tmp/work/terser", "bin/terser");
const list = readFileSync(process.argv[2], "utf8").split("\n").filter(Boolean);
const step = +process.env.STEP || 4;
const offset = +process.env.OFFSET || 0;
const maxSize = +process.env.MAXSIZE || 150000;
const configs = JSON.parse(process.env.CONFIGS || JSON.stringify([
  ["--source-map", "url=m.map"],
  ["-c", "-m", "--source-map", "url=m.map"],
]));
const extraArgs = process.env.EXTRA ? JSON.parse(process.env.EXTRA) : [];

function run(cmd, args, cwd) {
  return new Promise((resolve) => {
    const p = spawn(cmd, args, { cwd, stdio: ["ignore", "pipe", "pipe"] });
    let out = "", err = "";
    p.stdout.on("data", (d) => (out += d));
    p.stderr.on("data", (d) => (err += d));
    const t = setTimeout(() => p.kill("SIGKILL"), 120000);
    p.on("close", (code) => { clearTimeout(t); resolve({ code, out, err }); });
  });
}
const rd = (f) => (existsSync(f) ? readFileSync(f, "utf8") : null);

const files = list.filter((_, i) => i % step === offset % step).filter((f) => { try { return readFileSync(f).length <= maxSize; } catch { return false; } });
const limit = +process.env.LIMIT || files.length;
const todo = [];
for (const f of files.slice(0, limit)) for (const c of configs) for (const module of [false, true]) todo.push({ f, c, module });
let done = 0, same = 0, bothFail = 0, codeDiff = 0, mapDiff = 0, statusDiff = 0, errDiff = 0;
const diffs = [];
const base = mkdtempSync(join(tmpdir(), "e2e-"));
async function worker(id) {
  const dn = join(base, "n" + id), dr = join(base, "r" + id);
  mkdirSync(dn); mkdirSync(dr);
  while (todo.length) {
    const { f, c, module } = todo.shift();
    const src = readFileSync(f);
    writeFileSync(join(dn, "a.js"), src); writeFileSync(join(dr, "a.js"), src);
    for (const d of [dn, dr]) { rmSync(join(d, "out.js"), { force: true }); rmSync(join(d, "out.js.map"), { force: true }); }
    const args = ["a.js", "-p", "acorn", ...(module ? ["--module"] : []), ...c, ...extraArgs, "-o", "out.js"];
    const [n, r] = await Promise.all([run("node", [NODE_TERSER, ...args], dn), run(RUST, args, dr)]);
    done++;
    const nc = rd(join(dn, "out.js")), rc = rd(join(dr, "out.js"));
    const nm = rd(join(dn, "out.js.map")), rm = rd(join(dr, "out.js.map"));
    const nerr = n.err.split("\n")[0], rerr = r.err.split("\n")[0];
    const failed = n.code !== 0;
    if (n.code !== r.code) { statusDiff++; diffs.push({ f, c, module, kind: "status", n: n.code, r: r.code, nerr, rerr }); continue; }
    if (failed) { if (nerr === rerr) bothFail++; else { errDiff++; diffs.push({ f, c, module, kind: "err", nerr, rerr }); } continue; }
    if (nc !== rc) { codeDiff++; diffs.push({ f, c, module, kind: "code" }); continue; }
    if (nm !== rm) { mapDiff++; diffs.push({ f, c, module, kind: "map" }); continue; }
    same++;
  }
}
await Promise.all([0, 1, 2, 3].map(worker));
console.log(JSON.stringify({ runs: done, files: files.slice(0, limit).length, identical: same, bothFail, codeDiff, mapDiff, statusDiff, errDiff }));
for (const d of diffs.slice(0, 15)) console.log(JSON.stringify(d));
rmSync(base, { recursive: true, force: true });
