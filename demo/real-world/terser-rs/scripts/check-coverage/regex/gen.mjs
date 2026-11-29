// node gen.mjs SEED N [cases.jsonl] : N random (pattern, flags, input, start) cases for
// core/examples/regex_diff.rs, plus every hand-written syntax case with every flag set. Strings are
// arrays of UTF-16 code units. The seed is printed to stderr.
import fs from "fs";
import { seedWith, ri, pick, chance, units, alphabet, genFlags, genDisj, genInput, witness, SYN, FLAGSETS, INPUTS } from "./lib.mjs";
const seed = Number(process.argv[2] ?? Date.now() % 2 ** 31);
const N = Number(process.argv[3] ?? 5000);
const outFile = process.argv[4] ?? "cases.jsonl";
console.error("seed", seed);
seedWith(seed);
const cases = [];
const add = (s, f, i, st = 0) => cases.push({ s: units(s), f, i: units(i), st: Math.min(st, i.length) });
for (const s of SYN) for (const f of FLAGSETS) {
    // every syntax case with every flag set, on a handful of inputs (not the full product)
    const ins = [pick(INPUTS), pick(INPUTS), pick(INPUTS), witness(s, alphabet(2))];
    for (const i of ins) add(s, f, i, chance(0.2) ? ri(i.length + 1) : 0);
}

// ---- random patterns ----
for (let n = 0; n < N; n++) {
    const mode = ri(3);
    const al = alphabet(mode);
    const f = genFlags(mode);
    const st = { groups: 0, v: f.includes("v") };
    const pat = genDisj(al, f.includes("u"), 0, st);
    const k = 1 + ri(3);
    for (let j = 0; j < k; j++) {
        let inp = chance(0.5) ? witness(pat, al) + genInput(al, pat) : genInput(al, pat);
        if (chance(0.3)) inp = genInput(al, pat) + inp;
        add(pat, f, inp, chance(0.3) ? ri(inp.length + 1) : 0);
    }
}
fs.writeFileSync(outFile, cases.map((c) => JSON.stringify(c)).join("\n") + "\n");
console.error("cases", cases.length);
