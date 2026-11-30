// The hand-written snippets of core/tests/fixtures (acorn_broad.jsonl and acorn_trees.jsonl) under any options:
// every ecmaVersion, script and module, allowReserved, allowHashBang, checkPrivateFields, locations, ranges,
// preserveParens... (a JSON array of option objects in CFGS; default: script and module at ecmaVersion 2024).
// Usage: CFGS='[{"ecma":5},{"ranges":true,"module":true}]' node scripts/check-acorn/snippets.mjs
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { compare, report } from "./oracle.mjs";

const fixtures = path.join(path.dirname(fileURLToPath(import.meta.url)), "../../core/tests/fixtures");
const srcs = new Set();
for (const l of readFileSync(path.join(fixtures, "acorn_broad.jsonl"), "utf8").split("\n").filter(Boolean)) srcs.add(JSON.parse(l)[0]);
for (const l of readFileSync(path.join(fixtures, "acorn_trees.jsonl"), "utf8").split("\n").filter(Boolean)) srcs.add(JSON.parse(l).src);
const cfgs = process.env.CFGS ? JSON.parse(process.env.CFGS) : [{ ecma: 2024 }, { ecma: 2024, module: true }];
const cases = [];
for (const src of srcs) for (const cfg of cfgs) cases.push({ src, file: "h.js", ...cfg, name: "snippet" });
console.error("snippets", srcs.size, "configurations", cfgs.length);
report(compare(cases, { chunk: 200 }), +process.env.SHOW || 20);
