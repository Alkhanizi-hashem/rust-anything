// node gen-gc.mjs > core/src/js_regex_gc.txt : the General_Category of every code point as Node's
// regular expressions know it, as `first last category` lines (hexadecimal) for `\p{..}` in js_regex.rs.
const CATS = ["Lu", "Ll", "Lt", "Lm", "Lo", "Mn", "Mc", "Me", "Nd", "Nl", "No", "Pc", "Pd", "Ps", "Pe", "Pi", "Pf", "Po", "Sm", "Sc", "Sk", "So", "Zs", "Zl", "Zp", "Cc", "Cf", "Cs", "Co", "Cn"];
const res = CATS.map((c) => new RegExp(`^\\p{${c}}$`, "u"));
const out = [];
let start = 0, cur = null;
const cat = (cp) => {
    const s = String.fromCodePoint(cp);
    for (let k = 0; k < res.length; k++) if (res[k].test(s)) return CATS[k];
    throw new Error("no category for " + cp);
};
for (let cp = 0; cp <= 0x10ffff; cp++) {
    // surrogates cannot be written as one code point string: test them as lone units
    const c = cp >= 0xd800 && cp < 0xe000 ? "Cs" : cat(cp);
    if (c !== cur) { if (cur) out.push(`${start.toString(16)} ${(cp - 1).toString(16)} ${cur}`); start = cp; cur = c; }
}
out.push(`${start.toString(16)} 10ffff ${cur}`);
console.log(out.join("\n"));
