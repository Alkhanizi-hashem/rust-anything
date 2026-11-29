// Random regexp generator shared by gen.mjs and gen-e2e.mjs.
// node gen.mjs SEED N [cases.jsonl] : N random (pattern, flags, input, start) cases for
// core/examples/regex_diff.rs, plus a fixed list of hand-written syntax cases. Strings are arrays of
// UTF-16 code units. The seed is printed to stderr.
let x = 1;
export function seedWith(seed) { x = seed >>> 0 || 1; }
export const rnd = () => { x ^= x << 13; x >>>= 0; x ^= x >>> 17; x ^= x << 5; x >>>= 0; return x / 4294967296; };
export const ri = (n) => Math.floor(rnd() * n);
export const pick = (a) => a[ri(a.length)];
export const chance = (p) => rnd() < p;
export const units = (s) => Array.from({ length: s.length }, (_, i) => s.charCodeAt(i));

const ASCII = ["a", "b", "c", "A", "B", "_", "0", "1", "9", " ", "-", "\n", "x", "."];
const NONASCII = ["é", "É", "İ", "ı", "ſ", "s", "S", "K", "k", "K", "ǅ", "ǆ", "Ǆ", "σ", "ς", "Σ", "ÿ", "Ÿ", "ß", "ẞ", " ", " ", "﻿", "ͅ", "ͅ", "Ω", "Ω", "ω", "µ", "μ", "Μ", "ǰ", "Å", "Å", "å"];
const ASTRAL = ["\u{1d4b3}", "\u{1f600}", "\u{10400}", "\u{10428}", "\u{1f4a9}", "\ud835", "\udcb3", "\ud83d"];
export function alphabet(mode) {
    const a = [...ASCII];
    if (mode >= 1) a.push(...NONASCII);
    if (mode >= 2) a.push(...ASTRAL);
    return a;
}

// ---- pattern generation ----
export function genClass(al, uni) {
    let s = "[" + (chance(0.3) ? "^" : "");
    const n = ri(5);
    for (let i = 0; i < n; i++) {
        const k = ri(10);
        if (k < 4) s += esc1(pick(al));
        else if (k < 6) { const a = pick(al), b = pick(al); s += esc1(a) + "-" + esc1(b); }
        else if (k < 8) s += pick(["\\d", "\\D", "\\w", "\\W", "\\s", "\\S"]);
        else if (k < 9) s += pick(["\\b", "\\-", "\\]", "\\\\", "\\^", "\\n", "\\t", "\\u0041", "\\x41", "\\cJ", "\\0", "\\.", "\\/", "-"]);
        else s += pick(["a-z", "A-Z", "0-9", "a-c", "\\w-a", "a-\\d", "\\d-\\w", "\\u0041-\\u005a", "\\x61-\\x7a", "\\u{1d4b3}", "\\u{10400}-\\u{10428}", "\u{10400}-\u{10428}"]);
    }
    return s + "]";
}
const VSYN = /[()\[\]{}\/\-\\|]/;
const vch = (c) => (VSYN.test(c) || "&!#$%*+,.:;<=>?@^`~".includes(c) && chance(0.5) ? "\\" + c : c);
function vOperand(al, depth) {
    const k = ri(10);
    if (k < 4) return vch(pick(al));
    if (k < 6) return pick(["\\d", "\\w", "\\s", "\\D", "\\W", "\\S", "\\b", "\\n", "\\u0041", "\\x61", "\\-", "\\&", "\\p", "\\q", "\\q{ab|c}", "\\u{1d4b3}", "\\0"]);
    if (k < 9 && depth < 3) return genClassV(al, depth + 1);
    return pick(["&", "!", "-", "|", "(", "&&", "--", "!!", "a&", "[", "]"]);
}
export function genClassV(al, depth = 0) {
    let s = "[" + (chance(0.25) ? "^" : "");
    const mode = ri(5);
    const n = 1 + ri(4);
    if (mode === 0) { for (let i = 0; i < n; i++) s += vOperand(al, depth) + (chance(0.3) ? "&&" : ""); }
    else if (mode === 1) { s += vOperand(al, depth); for (let i = 0; i < n; i++) s += "&&" + vOperand(al, depth); }
    else if (mode === 2) { s += vOperand(al, depth); for (let i = 0; i < n; i++) s += "--" + vOperand(al, depth); }
    else if (mode === 3) { for (let i = 0; i < n; i++) s += chance(0.4) ? vch(pick(al)) + "-" + vch(pick(al)) : vOperand(al, depth); }
    else { for (let i = 0; i < n; i++) s += chance(0.5) ? vch(pick(al)) : vOperand(al, depth); }
    return s + "]";
}
export function esc1(c) { return /[\\^$.*+?()[\]{}|\/-]/.test(c) ? "\\" + c : c; }
export function genAtom(al, uni, depth, st) {
    const k = ri(100);
    if (k < 30) return esc1(pick(al));
    if (k < 36) return ".";
    if (k < 44) return pick(["\\d", "\\D", "\\w", "\\W", "\\s", "\\S"]);
    if (k < 49) return pick(["\\b", "\\B", "^", "$"]);
    if (k < 58) return st.v && chance(0.7) ? genClassV(al) : genClass(al, uni);
    if (k < 70 && depth < 3) { st.groups++; return "(" + genDisj(al, uni, depth + 1, st) + ")"; }
    if (k < 75 && depth < 3) return "(?:" + genDisj(al, uni, depth + 1, st) + ")";
    if (k < 80 && depth < 3) return pick(["(?=", "(?!", "(?<=", "(?<!", "(?<=", "(?<!"]) + genDisj(al, uni, depth + 1, st) + ")";
    if (k < 83 && depth < 3) { st.groups++; st.names = (st.names ?? 0) + 1; return "(?<" + pick(["n", "ab", "$x", "é", "\\u0061", "\\u{1d4b3}", "\u{1d4b3}", "\\ud835\\udcb3", "\\ud835", "\\u00", "\\x", "1", "\u00a0"]) + st.names + ">" + genDisj(al, uni, depth + 1, st) + ")"; }
    if (k < 85) return chance(0.7) || !st.names ? "\\" + (1 + ri(4)) : "\\k<" + pick(["n", "ab", "$x", "é", "a", "\\u0061", "\\u{1d4b3}"]) + (1 + ri(st.names + 1)) + ">";
    if (k < 87) return pick(["\\0", "\\x41", "\\u0041", "\\u{1d4b3}", "\\u{41}", "\\cA", "\\ud835\\udcb3", "\\ud835", "\\n", "\\t", "\\r", "\\f", "\\v", "\\012", "\\101", "\\8", "\\q", "\\-", "\\/", "\\ ", "\\c", "\\x4", "\\u00", "\\k", "\\k<a>", "\\e", "\\a", "\\_", "\\ß"]);
    if (k < 89) return pick(["{", "}", "]", "{1", "a{,3}", "{1,2}", "x{2", "{a}", "\\{", "\\}", "{,}"]);
    if (k < 90) return pick(["(?<a>x)", "(?<=a)", "(?<!a)", "\\p{L}", "\\P{Lu}", "\\p{Script=Greek}", "\\p{Lu}", "\\p{Nd}", "\\P{Ll}", "[\\p{L}\\d]", "[^\\p{Lu}]", "(?<n>.)\\k<n>", "\\pL", "[\\p{L}]"]);
    return esc1(pick(al));
}
export function genTerm(al, uni, depth, st) {
    let a = genAtom(al, uni, depth, st);
    if (chance(0.35)) {
        a += pick(["*", "+", "?", "*", "+", "?", "{2}", "{1,}", "{0,2}", "{1,3}", "{0}", "{2,1}", "{0,0}", "{3,}"]);
        if (chance(0.3)) a += "?";
    }
    return a;
}
export function genAlt(al, uni, depth, st) {
    let s = "";
    const n = ri(5);
    for (let i = 0; i < n; i++) s += genTerm(al, uni, depth, st);
    return s;
}
export function genDisj(al, uni, depth, st) {
    const n = chance(0.7) ? 1 : 2 + ri(2);
    const a = [];
    for (let i = 0; i < n; i++) a.push(genAlt(al, uni, depth, st));
    return a.join("|");
}
export function genFlags(mode) {
    let f = "";
    if (chance(0.3)) f += "i";
    if (chance(0.25)) f += "m";
    if (chance(0.25)) f += "s";
    if (chance(mode >= 2 ? 0.5 : 0.25)) f += "u";
    if (chance(0.12)) f += "y";
    if (chance(0.1)) f += "g";
    if (chance(0.03)) f += "d";
    if (!f.includes("u") && chance(0.12)) f += "v";
    if (chance(0.005)) f += "q";
    if (chance(0.005)) f += "ii";
    return f;
}
export function genInput(al, pat) {
    let s = "";
    const n = ri(12);
    for (let i = 0; i < n; i++) s += chance(0.15) ? pick(["\n", "\r\n", "  ", "abc", "ABC", "aaa", "foo", "ab", "ba"]) : pick(al);
    return s;
}
// A string shaped like the pattern: strip syntax and keep literal characters.
export function witness(pat, al) {
    let s = "";
    for (const ch of pat.replace(/\\[dD]/g, "5").replace(/\\[wW]/g, "a").replace(/\\[sS]/g, " ").replace(/\\./g, (m) => m[1]))
        if (!"[]()*+?{}|^$.\\".includes(ch)) s += ch;
        else if (chance(0.3)) s += pick(al);
    return s;
}


// ---- hand-written syntax cases ----
export const SYN = [
    "[--a]", "[--]", "[&&a]", "[a&&b c]", "[a--b c]", "[a&&b-c]", "[a--b-c]", "[a&&b&&]", "[a b&&c]", "[ab--c]", "[a&&b&&c--d]",
    "\\x\ud835", "\\u\ud835", "\\u12\ud835", "\\ud835\\u", "[a-\\u]", "[a-\\x]", "[a-\\u{]", "[\\u-a]", "[a-\\u{110000}]",
    "(?<\u{1d4b3}>a)\\k<\u{1d4b3}>", "(?<\\ud835\\udcb3>a)\\k<\\u{1d4b3}>", "(?<a\\ud835>x)", "(?<a\\x41>x)", "(?<a\\u00>x)", "(?<a\\u{110000}>x)", "(?<a\\u{>x)", "(?<a\\u{41}>x)\\k<aA>", "(?<a-b>x)", "(?<\u200c>x)", "(?<a\u200c>x)", "(?<$>x)", "(?<_$1>x)", "(?<\\ud835\\u0041>x)", "(?<>x)", "(?<", "(?<a", "\\k<a", "\\k<>", "\\k<a>(?<a>x)", "(?<a>x)\\k<a", "(?<a>x)\\k<b>", "(?<a>x)\\k", "(?<a>x)\\k<1>", "[a-", "[a&&", "[a--", "[[", "[[a", "[\\", "[^", "[a-\\u{1d4b3}]", "[\\u{1d4b3}-a]", "\\u{1d4b3}", "[\\k]", "(?<=a)b", "(?<=a|bc)d", "(?<=(a)\\1)b", "(?<=\\1(a))b", "(?<!a)b", "(?<=^)a", "(?<=$)", "(?<=\\b)a", "(?<=[a-c]+)d", "(?<=a*)b", "(?<=a+?)b", "(?<=(?<=a)b)c", "(?<=(?=a)a)b", "(?<!(?<!a)b)c",
    "\\p{Lu}", "\\P{Lu}", "\\p{Ll}+", "\\p{L}", "\\P{L}", "\\p{N}", "\\p{Nd}", "\\p{P}", "\\p{S}", "\\p{Z}", "\\p{M}", "\\p{C}", "\\p{LC}", "\\p{Letter}", "\\p{Uppercase_Letter}", "\\p{General_Category=Lu}", "\\p{gc=Lu}", "\\p{gc=L}", "\\p{Any}", "\\p{ASCII}", "\\p{Assigned}", "\\P{Any}", "\\P{Assigned}", "\\p{digit}", "\\p{punct}", "\\p{cntrl}", "\\p{Cc}", "\\p{Cn}", "\\p{Cs}", "\\p{Co}", "\\p{Combining_Mark}", "[\\p{Lu}\\p{Nd}]", "[^\\p{Lu}]", "[\\P{Lu}]", "[^\\P{Lu}]", "[\\p{L}--\\p{Lu}]", "[\\p{L}&&\\p{Lu}]", "\\p{Lu}", "\\p{Script=Latin}", "\\p{Alphabetic}", "\\p{Foo}", "\\p{", "\\p{L", "\\p{}", "\\p{L-}", "\\pL", "\\p", "\\p{Lu}{2}", "\\p{ L}", "\\p{l}", "\\p{gc}", "\\p{General_Category}", "\\p{gc=}", "\\p{Lu=L}",
    "[a&&b]", "[a--b]", "[\\w--\\d]", "[\\w&&\\d]", "[[a-z]--[aeiou]]", "[[a-z]&&[^aeiou]]", "[^[a]]", "[[a][b]]", "[a-z&&b]", "[a&&b&&c]", "[a&&&b]", "[a--b--c]", "[a&&b--c]", "[ab&&c]", "[&&a]", "[a&&]", "[a--]", "[(]", "[)]", "[{]", "[}]", "[/]", "[|]", "[-]", "[a-]", "[\\-]", "[\\&]", "[&]", "[&a]", "[a&]", "[!!]", "[##]", "[a!!b]", "[\\q{ab}]", "[^\\q{a}]", "[\\p{L}]", "[\\d-a]", "[a-\\d]", "[z-a]", "[]", "[^]", "[[]]", "[[^]]", "[[]", "[\\b]", "[\\B]", "[\\u{1d4b3}-\\u{1d4b9}]", "[\\u{1d4b3}&&\\u{1d4b3}]", "[a-c&&[b-d]]", "[^a-c--b]", "[\\W&&\\S]", "[\\W--\\D]", "[σς]&&", "[\\u212a&&k]", "[\\u017f--s]", "[^\\w]", "[^\\W]", "[[^\\W]]",
    "", "a", "ab", "a|b", "a||b", "|", "(|a)", "a*", "a+", "a?", "a*?", "a+?", "a??", "a{2}", "a{2,}", "a{2,3}", "a{2,3}?", "a{3,2}", "a{0}", "a{0,0}", "a{,3}", "a{", "a{1", "a{1,", "a{1,2", "a{x}", "{", "}", "{1}", "x{1}{2}", "a**", "a+*", "*", "+", "?", "a|*", "(*)", "(?", "(?x)", "(?:", "(?:a", "(a", "a)", ")", "(?:a)", "(a)(b)", "(a)|(b)", "((a)|(b))+", "(a*)*", "(a*)+", "(a|b)*c", "(?=a)", "(?!a)", "(?=a)*", "(?=a){2}", "a(?=b)", "a(?!b)", "(?=(a))\\1", "(?!(a))\\1", "(?=a)b", ".", ".+", "[", "[a", "[]", "[^]", "[a-]", "[-a]", "[a-c]", "[c-a]", "[a-c-e]", "[\\d-x]", "[x-\\d]", "[\\d-\\w]", "[\\b]", "[\\B]", "[\\-]", "[\\]]", "[^\\]]", "[\\\\]", "\\d", "\\D", "\\w", "\\W", "\\s", "\\S", "\\b", "\\B", "\\b+", "\\B*", "^*", "$+", "^", "$", "^^", "$$", "\\", "a\\", "\\1", "(a)\\1", "(a)\\2", "\\2(a)", "(a)\\10", "(a)\\01", "\\01", "\\0", "\\00", "\\07", "\\08", "\\377", "\\400", "\\8", "\\9", "\\18", "(a)\\8", "\\u", "\\u0", "\\u00", "\\u0041", "\\u00zz", "\\u{41}", "\\u{", "\\u{}", "\\u{110000}", "\\u{10ffff}", "\\ud835\\udcb3", "\\ud835\\u0041", "\\ud835", "\\udcb3", "\\x", "\\x4", "\\x41", "\\xzz", "\\c", "\\cA", "\\cz", "\\c1", "\\c_", "[\\c1]", "[\\c_]", "[\\cA]", "\\k", "\\k<a>", "\\k<", "(?<a>b)\\k<a>", "\\p", "\\p{L}", "\\P{L}", "\\pL", "\\p{", "\\p{Foo}", "(?<a>b)", "(?<a", "(?<=a)", "(?<!a)", "(?<=a)b", "(?<a>b)(?<a>c)", "\\q", "\\-", "\\/", "\\ ", "\\e", "\\z", "\\_", "\\é", "é", "É", "[é-ü]", "\\n\\r\\t\\f\\v", "\\v", "[\\n-\\r]", "[\\0]", "[\\00]", "[\\1]", "[\\8]", "[\\u]", "[\\x]", "[\\x4]", "[\\u{1d4b3}]", "[\\u{1d4b3}-\\u{1d4b9}]", "[𝒳]", "[𝒳-𝒹]", "𝒳", "𝒳+", "\ud835", "\udcb3", "^𝒳$", ".𝒳", "[^a]", "[^𝒳]", "\\w+\\s\\w+", "\\bfoo\\b", "\\Bfoo\\B", "(?:a|ab)(?:c|bcd)(?:d*)", "(z)((a+)?(b+)?(c))*", "(a*)b\\1+", "(a*)*", "(a*)+", "(?:a?)*?b", "(?:a*)*b", "(?:(a)|b)*", "(?:(a)|(b))+", "((a)|(ab))((c)|(bc))", "a[a-z]{2,4}", "a[a-z]{2,4}?", "(aa|aabaac|ba|b|c)*", "^$", "^\\s*$", "(?:^|\\s)x", "x(?:$|\\s)", "\\s\\S", "[\\s\\S]", "[^\\s\\S]", "[\\w]", "[\\W]", "[^\\w]", "[^\\W]", "\\u00e9", "\\xe9", "\\u0130", "\\u0131", "\\u017f", "\\u212a", "[\\u0130]", "[a-z]", "[A-Z]", "[^a-z]", "[\\u0000-\\uffff]", "[\\u{0}-\\u{10ffff}]", "[\\0-\\u{10ffff}]", "[a-\\u{10ffff}]", "[\\u{1d4b3}-\\u{1d4b9}]", "[\\u{10000}-\\u{10ffff}]", "[\\ud800-\\udfff]", "[\\ud835-\\udcb3]", "(?:)", "()", "(?:)*", "()*", "()+", "(|)*", "(?:|a)*b", "(?:a|)*b", "(?:a*)+?", "(a?)??b", "x*y+$", "a{1,2}{3}", "a|b|c|d", "\\/", "[/]", "/", "\\\\", "\\.", "\\*", "\\+", "\\?", "\\(", "\\)", "\\[", "\\]", "\\{", "\\}", "\\|", "\\^", "\\$", "[\\^\\$\\.\\*\\+\\?\\(\\)\\[\\]\\{\\}\\|\\/\\-]", "]", "a]", "a}", "a{1}}", "{1}a", "(?<=\\d)x", "\\k<a>(?<a>x)", "\\u{1F600}", "\\u{1F600}+", "\\u{0000000041}", "\\u{41", "\\u{g}", "[\\u{g}]",
];
export const FLAGSETS = ["", "i", "m", "s", "u", "iu", "ms", "y", "g", "mu", "su", "ius", "imsu", "gi", "d", "v", "iv", "uv", "imsv", "sv", "mv", "gv", "dv", "gg", "x", "yu"];
export const INPUTS = ["", "a", "ab", "abc", "aab", "abcd", "a\nb", "A", "é", "É", "\u{1d4b3}", "\ud835", "\udcb3", "x\u{1d4b3}y", "\u{1d4b3}\u{1d4b3}", "foo bar", "foo\nbar\nfoo", "a{", "a{1", "aaaaaaaaaa", "ba", "baaac", "zaacbbbcac", "xyz", " \t\n", "_09", "İ", "ı", "ſ", "K", "K", "k", "İı", "s", "S", "ß", "ẞ", "σςΣ", "ǅǆǄ", " ", "a b", "a\r\nb", "(a)", "a1a", "aa", "\u0000", "\u0001", "A\nB"];
