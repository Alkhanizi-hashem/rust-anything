// node gen-snips.mjs SEED N > snips.json : N small programs full of comments (block, line, doc, multi-line,
// before and after tokens, in argument lists, arrays and objects), for the `comments` option.
import { seedWith, ri, pick, chance } from "../regex/lib.mjs";
const seed = Number(process.argv[2] ?? Date.now() % 2 ** 31);
const N = Number(process.argv[3] ?? 100);
console.error("seed", seed);
seedWith(seed);
const WORDS = ["license", "LICENSE", "@license", "@preserve", "!", "foo", "Bar", "bar123", "foofoo", "barbar", "ÉCOLE", "école", "\u{1f600}", "İ", "ſ", "K", "k", "K", "123", "_", "a b c", "$", "^", "#__PURE__", "@__PURE__", "@cc_on", "eslint-disable", "TODO", "Copyright (c) 2024", "x", "o", "ooo", "/", "*", "\\", "{", "a{", "\u{10400}", "\u{10428}", " ", "﻿", " ", "\t", "ab", "abab", "@", "(foo)", "[x]", "σ", "ς", "Σ", "@w", "foo\nbar", "\n* @license\n", "\n *! x\n", "\n\n", "a\r\nb"];
const text = () => { let s = ""; for (let i = 1 + ri(3); i > 0; i--) s += (chance(0.6) ? " " : "") + pick(WORDS); return s + (chance(0.6) ? " " : ""); };
const block = (multi) => "/*" + (chance(0.15) ? "!" : chance(0.1) ? "*" : "") + text() + "*/";
const LT = new RegExp("[\\n\\r\\u2028\\u2029]", "g");
const line = () => "//" + text().replace(LT, " ") + "\n";
const comment = () => chance(0.65) ? block() : line();
const PARTS = [
    () => `${comment()} var a = 1;`,
    () => `function f(${comment()} x, ${comment()} y) ${comment()} { ${comment()} return x ${comment()} + y; ${comment()} }`,
    () => `var o = { ${comment()} a: 1, ${comment()} b: [ ${comment()} 1, 2 ${comment()} ] };`,
    () => `if (a) ${comment()} b(); else ${comment()} c();`,
    () => `${comment()}\nx = ${comment()} y ${comment()};\n${comment()}`,
    () => `/*! ${text()} */\n/* ${text()} */ foo(); // ${text().replace(LT, " ")}\n`,
    () => `call(${comment()} 1, ${comment()});`,
    () => `var f = ${comment()} function () { ${comment()} };`,
    () => `class A { ${comment()} m() {} ${comment()} }`,
    () => `export default ${comment()} 1;`,
    () => `/* ${text()} */`,
    () => `x = /* #__PURE__ */ f(); y = ${comment()} (g());`,
];
const out = [];
for (let n = 0; n < N; n++) { let s = ""; for (let i = 1 + ri(4); i > 0; i--) s += pick(PARTS)() + "\n"; out.push(s); }
console.log(JSON.stringify(out));
