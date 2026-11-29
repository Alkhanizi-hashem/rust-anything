// node gen-mutants.mjs <out.mjs> <seed> [maxPerProgram]: derives inputs from the tour (and any extra .js/.mjs given in EXTRA env):
// every prefix (cut at each token-ish boundary and at random offsets), every single-token deletion, and every single-token
// replacement by a random bit. Each is run under {} and {module: true} (and a few other option sets) by run-parse.mjs.
import fs from "node:fs";
import { pathToFileURL } from "node:url";
import path from "node:path";
const [out, seedArg, maxArg] = process.argv.slice(2);
let seed = (+seedArg || 1) >>> 0;
const rnd = () => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed / 4294967296; };
const ri = (n) => Math.floor(rnd() * n);
const here = path.dirname(new URL(import.meta.url).pathname);
const tour = (await import(pathToFileURL(path.join(here, "tour.mjs")).href)).default;
const BITS = ["(", ")", "{", "}", "[", "]", ";", ",", ".", "`", "'", "\"", "/", "\\", "*", "=>", "=", "?", ":", "${", "/*", "*/", "//", "#", "@", "\n", "...", "?.", "await ", "yield ", "async ", "class ", "function ", "static ", "get ", "set ", "of ", "let ", "in ", "new ", "super", "this", "null", "1", "a", "x", "'use strict';", "-", "+", "!", "++", "--", "export ", "import ", "default ", "from ", "as ", "*/", "<!--", "-->"];
const TOK = /\s+|\/\*[\s\S]*?\*\/|\/\/[^\n]*|`(?:[^`\\]|\\.)*`|'(?:[^'\\\n]|\\.)*'|"(?:[^"\\\n]|\\.)*"|[A-Za-z_$#@\u0080-\uffff][\w$\u0080-\uffff]*|\d[\w.]*|\.\.\.|=>|\?\.|[^\s]/g;
const max = +maxArg || 400;
const set = new Set();
for (const prog of tour) {
  const toks = prog.match(TOK) || [];
  const offs = []; let o = 0; for (const t of toks) { offs.push(o); o += t.length; }
  const muts = [];
  for (let i = 0; i <= toks.length; i++) muts.push(prog.slice(0, offs[i] ?? prog.length)); // prefixes at token boundaries
  for (let i = 0; i < toks.length; i++) if (!/^\s+$/.test(toks[i])) { muts.push(prog.slice(0, offs[i]) + prog.slice(offs[i] + toks[i].length)); } // deletions
  for (let k = 0; k < Math.min(max, toks.length * 2); k++) {
    const i = ri(toks.length); if (/^\s+$/.test(toks[i])) continue;
    muts.push(prog.slice(0, offs[i]) + BITS[ri(BITS.length)] + prog.slice(offs[i] + toks[i].length)); // replacement
    muts.push(prog.slice(0, offs[i]) + BITS[ri(BITS.length)] + prog.slice(offs[i])); // insertion
  }
  for (let k = 0; k < 15; k++) muts.push(prog.slice(0, ri(prog.length + 1))); // prefixes at any offset
  muts.push(prog);
  for (const m of muts) set.add(m);
}
fs.writeFileSync(out, "export default " + JSON.stringify([...set]) + ";\n");
console.error("mutants:", set.size);
