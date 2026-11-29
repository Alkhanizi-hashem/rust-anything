// Writes core/tests/fixtures/sourcemap_cli.jsonl: command lines with the files they read and what
// Terser's own CLI wrote (the code, and the `.map` file when there is one).
// Usage: node scripts/check-sourcemap-fixtures.mjs <terser checkout> <maps dir> > core/tests/fixtures/sourcemap_cli.jsonl
// <maps dir> holds `*.json` input maps; every one is used with the fixed input `g.js` below.
import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync, readFileSync, readdirSync, existsSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const terser = join(process.argv[2], "bin/terser");
const mapsDir = process.argv[3];
const snippets = {
    "add.js": "function add(first, second) {\n  // comment\n  var total = first + second;\n  if (total > 10) { console.log('big', total); }\n  return { a: total, b: [1,2,3].map(function (x) { return x * 2; }), get g() { return 1; } };\n}\nadd(1, 2);\n",
    "class.js": "class K extends Object { #p = 1; static s = 2; static { K.t = 3; } m() { return this.#p; } get v() { return `x${this.#p}y`; } }\nlabel: for (var i = 0; i < 3; i++) { continue label; }\nnew K().m(); a.b.c[d](e);\n",
    "es.js": "export const f = async ({ a, ...rest }, [b, c = 2] = []) => { for await (const x of y) { try { await x?.z ?? a; } catch { throw rest; } finally { b ||= c; } } };\nexport default function* g() { yield* [1, 2]; }\n",
    "sw.js": "switch (x) { case 1: a(); break; case 2: { let b = 2; b++; } default: c(); }\ndo { k++; } while (k < 5);\nvar o = { 'quoted': 1, [computed]: 2, m() {}, async *n() {} };\n",
    "multi.js": "var a = 1;\n\n\nfunction f(x) {\n\treturn x + a;\n}\nconsole.log(f(2), 'é', \"ü\", `t`);\n",
};
const argSets = [
    ["--source-map", "url=m.map"],
    ["-c", "-m", "--source-map", "includeSources,url=m.map"],
    ["-b", "--source-map", "url=inline"],
    ["--source-map", "root=http://x/,filename=o.js,url=m.map"],
];
const g = "var a = 1;\nvar bb = a + 2;\nfoo(bb);\nbar();";

function run(files, args) {
    const d = mkdtempSync(join(tmpdir(), "smfix-"));
    try {
        for (const [n, t] of Object.entries(files)) writeFileSync(join(d, n), t);
        const inputs = Object.keys(files).filter(n => n.endsWith(".js"));
        execFileSync("node", [terser, ...inputs, ...args, "-o", "out.js"], { cwd: d, stdio: ["ignore", "ignore", "pipe"] });
        return { code: readFileSync(join(d, "out.js"), "utf8"), map: existsSync(join(d, "out.js.map")) ? readFileSync(join(d, "out.js.map"), "utf8") : null };
    } finally { rmSync(d, { recursive: true }); }
}
const emit = (files, args) => process.stdout.write(JSON.stringify({ files, args, ...run(files, args) }) + "\n");
for (const [name, text] of Object.entries(snippets)) for (const args of argSets) emit({ [name]: text }, args);
emit({ "add.js": snippets["add.js"], "multi.js": snippets["multi.js"] }, ["-c", "-m", "--source-map", "includeSources,url=m.map"]);
for (const f of readdirSync(mapsDir).filter(f => f.endsWith(".json")).sort()) {
    const map = readFileSync(join(mapsDir, f), "utf8");
    for (const extra of ["url=m.map", "includeSources,root=/r/,filename=f.js,url=m.map"])
        emit({ "g.js": g, [f]: map }, ["--source-map", `content=${f},${extra}`]);
}
