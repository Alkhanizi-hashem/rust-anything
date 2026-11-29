// node make-fixtures.mjs SEED N OUT_DIR : the cases of core/tests/regex_v8.rs, with V8's answers:
//   OUT_DIR/regex_engine.jsonl  {"s","f","i","st","e"} for js_regex (e: "none", {"invalid": message units} or caps)
//   OUT_DIR/regex_test.jsonl    {"s","f","inputs","e"} for jsregex (e: {"err": message units} or {"t": [bool]})
// Every hand-written syntax case with a few flag sets, plus N random cases; V8 timeouts and the V8
// quirks that compare.py names are left out.
import fs from "fs";
import vm from "vm";
import { seedWith, ri, pick, chance, units, alphabet, genFlags, genDisj, genInput, witness, SYN, FLAGSETS, INPUTS } from "./lib.mjs";
const seed = Number(process.argv[2] ?? 1), N = Number(process.argv[3] ?? 1500), out = process.argv[4] ?? ".";
seedWith(seed);
const str = (a) => String.fromCharCode(...a);
const cases = [];
const add = (s, f, i, st = 0) => cases.push({ s: units(s), f, i: units(i), st: Math.min(st, i.length) });
const SMALL = ["", "i", "u", "iu", "m", "s", "y", "v", "iv", "imsu", "g"];
for (const s of SYN) for (const f of new Set([pick(SMALL), "", "u", "v"])) {
    for (const i of [pick(INPUTS), witness(s, alphabet(2))]) add(s, f, i, chance(0.2) ? ri(i.length + 1) : 0);
}
for (let n = 0; n < N; n++) {
    const mode = ri(3), al = alphabet(mode), f = genFlags(mode);
    const pat = genDisj(al, f.includes("u"), 0, { groups: 0, v: f.includes("v") });
    const inp = chance(0.5) ? witness(pat, al) + genInput(al, pat) : genInput(al, pat);
    add(pat, f, inp, chance(0.3) ? ri(inp.length + 1) : 0);
}
const quirk = (c) => {
    const midPair = (c.f.includes("u") || c.f.includes("v")) && c.st > 0 && c.st < c.i.length && c.i[c.st] >= 0xdc00 && c.i[c.st] < 0xe000 && c.i[c.st - 1] >= 0xd800 && c.i[c.st - 1] < 0xdc00;
    const B = (c.f.includes("u") || c.f.includes("v")) && c.s.includes(92) && c.s.includes(66) && c.i.some((x) => x >= 0xd800 && x < 0xdc00);
    const setop = c.f.includes("v") && c.f.includes("i") && /&&|--|ASCII/.test(str(c.s));
    return midPair || B || setop;
};
const engine = [], tests = [];
for (const c of cases) {
    if (quirk(c)) continue;
    const src = str(c.s), inp = str(c.i);
    let e;
    try { new RegExp(src, c.f); } catch (err) { engine.push({ ...c, e: { invalid: units(err.message) } }); continue; }
    const re = new RegExp(src, [...new Set(c.f + "dg")].join(""));
    re.lastIndex = c.st;
    let m;
    try { m = vm.runInNewContext("re.exec(inp)", { re, inp }, { timeout: 300 }); } catch { continue; }
    engine.push({ ...c, e: m ? m.indices.map((x) => (x ? [x[0], x[1]] : null)) : "none" });
}
// jsregex: group the inputs of one pattern and flag set (one RegExp object, several test calls)
const groups = new Map();
for (const c of cases) { if (quirk(c)) continue; const k = JSON.stringify([c.s, c.f]); if (!groups.has(k)) groups.set(k, { s: c.s, f: c.f, inputs: [] }); groups.get(k).inputs.push(c.i); }
for (const g of groups.values()) {
    let re;
    try { re = new RegExp(str(g.s), g.f); } catch (err) { tests.push({ ...g, e: { err: units(err.message) } }); continue; }
    try { tests.push({ ...g, e: { t: vm.runInNewContext("inputs.map((i) => re.test(i))", { re, inputs: g.inputs.map(str) }, { timeout: 300 }) } }); } catch { }
}
// `lastIndex` of a g or y expression: between the two halves of a surrogate pair, and past the end of the next string
for (const [src, f, inputs] of [["a|\\ude00", "gu", ["a", "\u{1f600}"]], ["a|\\ude00", "yu", ["a", "\u{1f600}"]], ["a|\\ude00", "gv", ["a", "\u{1f600}", "\u{1f600}"]], ["a$", "g", ["xxxa", "a", "xa"]], ["a", "y", ["a", "", "a"]], ["", "g", ["ab", "", "abc"]]]) {
    const re = new RegExp(src, f);
    tests.push({ s: units(src), f, inputs: inputs.map(units), e: { t: inputs.map((i) => re.test(i)) } });
}
fs.writeFileSync(`${out}/regex_engine.jsonl`, engine.map((c) => JSON.stringify(c)).join("\n") + "\n");
fs.writeFileSync(`${out}/regex_test.jsonl`, tests.map((c) => JSON.stringify(c)).join("\n") + "\n");
console.error("engine", engine.length, "test", tests.length);
