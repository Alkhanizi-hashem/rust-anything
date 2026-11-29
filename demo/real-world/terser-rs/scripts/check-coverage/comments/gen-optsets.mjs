// node gen-optsets.mjs SEED N > optsets.json : option sets {"comments": {"$regex": [source, flags]}} for the
// printer: a fixed list of what `comments` regexes look like in practice and of every construct the
// matcher implements, then N random patterns (only those V8 accepts and this port can run, no \p).
import { seedWith, ri, pick, chance, alphabet, genDisj, genFlags, SYN } from "../regex/lib.mjs";
const seed = Number(process.argv[2] ?? Date.now() % 2 ** 31);
const N = Number(process.argv[3] ?? 300);
console.error("seed", seed);
seedWith(seed);
const FIXED = [
    ["@license", ""], ["@license", "i"], ["license|preserve", "i"], ["^!", ""], ["^\\*!", ""], ["^\\s*!", ""], ["^!|@preserve|@license|@cc_on", ""],
    ["@preserve", "g"], ["o", "g"], ["o", "y"], ["foo", "gy"], ["^foo", "gm"], ["o+", "g"], ["\\d", "g"], ["", "g"], ["", "y"], ["x*", "y"], ["a|b", "g"],
    ["^\\s*[@!]", "m"], ["^ *!", "m"], ["(?:^|\\s)@\\w+", ""], ["\\b(?:license|copyright)\\b", "i"], ["Copyright \\(c\\) \\d{4}", ""], ["(foo|bar)\\1", ""],
    ["(?<=@)\\w+", ""], ["(?<!@)\\bfoo", ""], ["foo(?=bar)", ""], ["foo(?!bar)", ""], ["(?<w>foo)\\k<w>", ""], ["\\u00e9", "i"], ["é", "iu"], ["É", "i"], ["İ", "i"],
    ["K", "i"], ["k", "iu"], ["\\u{1f600}", "u"], ["\u{1f600}", "u"], ["^.$", "u"], ["^.$", ""], [".", "su"], ["[^]", ""], ["\\ud83d", ""], ["\\ud83d", "u"], ["[\\u{10400}-\\u{10428}]", "iu"],
    ["\\p{L}", "u"], ["\\p{Lu}+", "u"], ["a[[b]--[c]]", "v"], ["[\\w&&\\d]", "v"], ["^[\\w--\\d]+$", "v"], ["foo", "d"], ["\\/\\*", ""], ["\\*\\/", ""], ["[a-z]{3,}", ""], ["x{2,3}?", ""],
    ["\\x41", "i"], ["\\cJ", ""], ["\\0", ""], ["\\8", ""], ["\\08", ""], ["[\\b]", ""], ["\\B", ""], ["$", "m"], ["^$", "m"], ["\\s\\S", ""], ["\\W", "i"], ["\\w", "iu"],
    ["a{", ""], ["a{1", ""], ["{", ""], ["}", ""], ["]", ""], ["(?:)", ""], ["(", ""], ["a**", ""], ["[b-a]", ""], ["\\", ""], ["a", "gg"], ["a", "z"], ["(?<a>x)(?<a>y)", ""], ["\\k<a>", "u"],
];
const opts = FIXED.filter(([s]) => s.isWellFormed()).map(([s, f]) => ({ comments: { $regex: [s, f] } }));
const al = alphabet(2).filter((c) => c.length === 1 || c.length === 2).concat(["l", "i", "c", "e", "n", "s", "p", "r", "o", "f", "!", "@", "*", "#"]);
let tries = 0;
while (opts.length < FIXED.length + N && tries++ < N * 20) {
    const f = genFlags(2).replace(/[dq]/g, "");
    let src;
    try {
        src = chance(0.2) ? pick(SYN) : genDisj(alphabet(ri(3)).concat(al), f.includes("u"), 0, { groups: 0, v: f.includes("v") });
        new RegExp(src, f);
    } catch { continue; }
    if (!src.isWellFormed() || /\\[pP]/.test(src) || /\\q/.test(src)) continue;
    opts.push({ comments: { $regex: [src, f] } });
}
// the invalid and unsupported ones above are expected to throw, in both
console.log(JSON.stringify(opts));
