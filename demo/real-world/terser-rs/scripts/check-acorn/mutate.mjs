// Break valid files: delete, duplicate, replace or insert one token (or cut the file there), as a script and as a
// module, and compare what acorn and the port say (an error nearly every time: the message and the position).
// Usage: node scripts/check-acorn/mutate.mjs <file with one path per line>   (SEED=n PER=n MAXSIZE=bytes LIMIT=n SHOW=n)
import { readFileSync } from "node:fs";
import { acorn, compare, report } from "./oracle.mjs";

const list = readFileSync(process.argv[2], "utf8").split("\n").filter(Boolean);
let seed = +process.env.SEED || 1;
const rnd = () => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed / 4294967296; };
const pick = (a) => a[Math.floor(rnd() * a.length)];
const perFile = +process.env.PER || 6;
const maxSize = +process.env.MAXSIZE || 6000;
const extra = ["{", "}", "(", ")", "[", "]", ",", ";", ":", "=>", "...", "?.", "??", "#x", "`", "${", "async", "await", "yield", "let", "static", "get", "set", "of", "new", "class", "extends", "super", "import", "export", "default", "function", "*", "=", "in", "instanceof", "typeof", "delete", "var", "const", "return", "break", "continue", "/", "/=", "\\u0061", "0", "08", "1_0", "1n", "'x'", "\"use strict\"", "<!--", "-->", "#!", "@", "\n", "arguments", "eval", "with", "if", "else", "for", "do", "while", "try", "catch", "finally", "throw", "debugger", "enum", "null", "true", "this", "/a/", "/[/", "'\\", "`${", "*/", "/*"];
const cases = [];
let files = 0;
for (const f of list.slice(0, +process.env.LIMIT || list.length)) {
    let src;
    try { src = readFileSync(f, "utf8"); } catch { continue; }
    if (src.length > maxSize || src.length < 20) continue;
    const toks = [];
    try {
        const t = acorn.tokenizer(src, { ecmaVersion: 2024, sourceType: "module" });
        for (let tok = t.getToken(); tok.type !== acorn.tokTypes.eof; tok = t.getToken()) toks.push([tok.start, tok.end]);
    } catch { continue; }
    if (toks.length < 3) continue;
    files++;
    for (let i = 0; i < perFile; i++) {
        const [s, e] = pick(toks);
        const kind = Math.floor(rnd() * 6);
        let out;
        if (kind === 0) out = src.slice(0, s) + src.slice(e);
        else if (kind === 1) out = src.slice(0, e) + src.slice(s, e) + src.slice(e);
        else if (kind === 2) { const [s2, e2] = pick(toks); out = src.slice(0, s) + src.slice(s2, e2) + src.slice(e); }
        else if (kind === 3) out = src.slice(0, s) + pick(extra) + " " + src.slice(s);
        else if (kind === 4) out = src.slice(0, s) + pick(extra) + src.slice(e);
        else out = src.slice(0, s + Math.floor(rnd() * (e - s + 1)));
        for (const module of [false, true]) cases.push({ src: out, module, file: "m.js", name: f + "#" + i });
    }
}
console.error("files", files, "cases", cases.length);
report(compare(cases, { chunk: 300 }), +process.env.SHOW || 10);
