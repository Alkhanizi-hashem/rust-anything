// Every file of a list, as a script and as a module: the trees and the errors acorn and the port give.
// Usage: node scripts/check-acorn/corpus.mjs <file with one path per line>   (LIMIT=n SKIP=n SHOW=n)
// The list used for the README: the .js files of Terser's node_modules and test/input (1,383), and
// `find / -name '*.js' -size -300k` outside the repository (npm, eslint, node's lib: 4,768).
import { readFileSync } from "node:fs";
import { compare, report } from "./oracle.mjs";

const list = readFileSync(process.argv[2], "utf8").split("\n").filter(Boolean);
const skip = +process.env.SKIP || 0;
const limit = +process.env.LIMIT || list.length;
const cases = [];
for (const f of list.slice(skip, skip + limit)) {
    let src;
    try { src = readFileSync(f, "utf8"); } catch { continue; }
    for (const module of [false, true]) cases.push({ src, module, file: "a.js", name: f });
}
report(compare(cases, { chunk: 20 }), +process.env.SHOW || 15);
