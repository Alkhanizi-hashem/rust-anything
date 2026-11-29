// node gen-e2e.mjs SEED N cases.jsonl : N programs {code, options} that give Terser's `unsafe`
// evaluator a RegExp to run (literals Terser accepts as safe, and string patterns of any syntax
// passed to match/search/matchAll), for scripts/check-compress/diffbatch.py (Rust vs Terser).
import fs from "fs";
import { seedWith, ri, pick, chance, alphabet, genDisj, genInput, witness } from "./lib.mjs";
const seed = Number(process.argv[2] ?? Date.now() % 2 ** 31);
const N = Number(process.argv[3] ?? 2000);
const outFile = process.argv[4] ?? "e2e.jsonl";
console.error("seed", seed);
seedWith(seed);
const q = (s) => JSON.stringify(s);

// ---- patterns Terser's regexp_is_safe accepts: no quantifiers, ranges, braces, `?` ----
const SAFE_CH = ["a", "b", "c", "A", "B", "_", "0", "1", "9", " ", "\\u00e9", "\\u0130", "\\u017f", "\\u212a", "\\xe9", "\\ud835\\udcb3", "\\u2028", "\\n", "\\t", "\\0", "\\cA", "\\/", "\\.", "\\\\", "\\$", "\\^", "\\(", "\\)", "\\[", "\\]", "\\|", "\\ ", "\\q", "\\e", "\\_", "\\é"];
function safeAtom(depth, st) {
    const k = ri(100);
    if (k < 30) return pick(SAFE_CH.slice(0, 11));
    if (k < 38) return pick(SAFE_CH.slice(11));
    if (k < 44) return ".";
    if (k < 54) return pick(["\\d", "\\D", "\\w", "\\W", "\\s", "\\S"]);
    if (k < 60) return pick(["\\b", "\\B", "^", "$"]);
    if (k < 72) { let s = "[" + (chance(0.3) ? "^" : ""); for (let i = ri(4); i > 0; i--) s += chance(0.7) ? pick(SAFE_CH) : pick(["\\d", "\\w", "\\s", "\\S", "\\W", "\\D", "\\b"]); return s + "]"; }
    if (k < 90 && depth < 3) { st.groups++; return "(" + safeDisj(depth + 1, st) + ")"; }
    if (k < 94) return "\\" + (1 + ri(3));
    return pick(["\\x41", "\\u0041", "\\u00e9", "\\8", "\\18", "\\00", "\\012", "\\k", "\\c", "\\x4"]);
}
function safeAlt(depth, st) { let s = ""; for (let i = ri(5); i > 0; i--) s += safeAtom(depth, st); return s; }
function safeDisj(depth, st) { const a = []; for (let i = chance(0.75) ? 1 : 2 + ri(2); i > 0; i--) a.push(safeAlt(depth, st)); return a.join("|"); }
function flagsE2E() { let f = ""; for (const c of "gimsuyd") if (chance(c === "g" ? 0.3 : 0.15)) f += c; if (chance(0.02)) f += "v"; return f; }
const SUBJ = ["a", "ab", "abc", "aab", "AbC", "a b", "a\nb", "é", "İ", "ſ", "K", "\u{1d4b3}", "x\u{1d4b3}y", "ba", "aaaa", "0a1b9", "a_b", " ", "abcabc", "foo bar", "", " ", "  a  "];
const subj = () => chance(0.5) ? pick(SUBJ) : genInput(alphabet(2), "").replace(/[\ud800-\udfff]/g, (c) => c);

const REPL = ["x", "[$&]", "$1", "<$1|$2>", "$`", "$'", "$$", "$0", "$01", "$10", "$<a>", "", "-$&-$&-"];
function safeLit(st = { groups: 0 }) {
    let p = safeDisj(0, st);
    const f = flagsE2E();
    return { src: p, flags: f, lit: "/" + (p === "" ? "(?:)" : p) + "/" + f, groups: st.groups };
}
function expr() {
    const k = ri(100);
    const S = q(subj());
    if (k < 60) {
        const { lit, src, flags } = safeLit();
        const S2 = chance(0.5) ? q(witness(src, alphabet(1)) + subj()) : S;
        switch (ri(9)) {
            case 0: return `${lit}.test(${S2})`;
            case 1: return `${S2}.match(${lit})`;
            case 2: return `${S2}.search(${lit})`;
            case 3: return `${S2}.replace(${lit}, ${q(pick(REPL))})`;
            case 4: return `${S2}.replaceAll(${lit.replace(/\/[a-z]*$/, "/g" + flags.replace("g", ""))}, ${q(pick(REPL))})`;
            case 5: return `${S2}.split(${lit})`;
            case 6: return `${S2}.split(${lit}, ${ri(4)})`;
            case 7: return `[...${S2}.matchAll(${lit.replace(/\/[a-z]*$/, "/g" + flags.replace("g", ""))})]`;
            default: return `${S2}.match(${lit.replace(/\/[a-z]*$/, "/g" + flags.replace("g", ""))})`;
        }
    }
    if (k < 85) {
        // a string pattern of any syntax
        const st = { groups: 0 };
        const al = alphabet(ri(3));
        const pat = genDisj(al, false, 0, st);
        const P = q(pat);
        const S2 = chance(0.6) ? q(witness(pat, al) + genInput(al, pat)) : S;
        switch (ri(4)) {
            case 0: return `${S2}.match(${P})`;
            case 1: return `${S2}.search(${P})`;
            case 2: return `[...${S2}.matchAll(${P})]`;
            default: return `${S2}.match(${P})`;
        }
    }
    if (k < 93) {
        const { src, flags } = safeLit();
        const f = chance(0.6) ? `, ${q(flags)}` : "";
        return chance(0.5) ? `RegExp(${q(src)}${f})` : `RegExp(${q(src)}${f}).test(${S})`;
    }
    // a regexp that keeps its lastIndex between calls
    const { lit } = safeLit();
    const g = lit.replace(/\/[a-z]*$/, "/g");
    const t = (n) => Array.from({ length: n }, () => `r.test(${q(subj())})`).join(",");
    return `(function(){var r=${g};return [${t(2 + ri(4))}]})()`;
}
const OPTS = [
    { compress: { unsafe: true }, mangle: false },
    { compress: { unsafe: true, unsafe_regexp: true, passes: 2 }, mangle: false },
    { compress: { unsafe: true, toplevel: true, passes: 2, evaluate: true, reduce_vars: true }, mangle: false },
    { compress: { unsafe: true, hoist_props: true, pure_getters: true, passes: 3 }, mangle: false },
];
const out = [];
// hand-written: global matches with empty results over astral characters (the code that steps through the
// string must step by code points with the u and v flags), lastIndex state, flags, group numbering
const HAND = [];
for (const re of ["/|/gv", "/|/gu", "/(?:)/gv", "/\\b/gv", "/(?:)/gy", "/()/gu", "/(a)|b/gv", "/[^a]/gv", "/./gu", "/./gv", "/./g", "/\\w|/gd"])
    for (const s of ['"a\\u{1f600}b"', '"\\u{1f600}"', '"\\ud83d"', '"\\ude00x"'])
        for (const m of ["match", "replace", "split", "search", "matchAll"]) {
            const g = re.replace(/\/[a-z]*$/, "/g" + re.split("/").pop().replace("g", ""));
            HAND.push(m === "replace" ? `${s}.replace(${re}, "[$&]")` : m === "matchAll" ? `[...${s}.matchAll(${g})]` : `${s}.${m}(${re})`);
        }
HAND.push("(function(){var r=/a/g;return [r.test(\"aaa\"),r.test(\"aaa\"),r.test(\"aaa\"),r.test(\"aaa\"),r.test(\"b\")]})()");
HAND.push("(function(){var r=/a/y;return [r.test(\"aab\"),r.test(\"aab\"),r.test(\"aab\"),r.test(\"aab\")]})()");
for (const h of HAND) out.push(JSON.stringify({ code: `console.log(${h});`, options: OPTS[0] }));
for (let n = 0; n < N; n++) {
    const opts = pick(OPTS);
    const body = chance(0.25) ? `var r = ${expr()}; console.log(r, r);` : `console.log(${expr()});`;
    out.push(JSON.stringify({ code: body, options: opts }));
}
fs.writeFileSync(outFile, out.join("\n") + "\n");
console.error("cases", out.length);
