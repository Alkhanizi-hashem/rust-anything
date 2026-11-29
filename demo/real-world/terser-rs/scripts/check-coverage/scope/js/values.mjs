// node values.mjs <out.json>: `scripts/dump-ast.mjs`'s own encoding (`dumper.val`) of values of every kind, for
// astjson.rs to read and write back (tests/fixtures.rs `json_loaders_round_trip_the_dumpers_values`).
import fs from "node:fs";
import { A, P, dumper, walkNodes } from "./common.mjs";
const out = process.argv[2];
const D = dumper;
const vals = [undefined, null, true, false, 0, -0, 1, -1.5, 1e300, 5e-324, NaN, Infinity, -Infinity, 2 ** 53, 2 ** 53 + 2, "", "a", "é", "a\"b\\c\n", "\ud800", "\udc00", "😀", "a\ud800b", "\udbff\udbff", "\ude00\ud83d",
  10n, -5n, 123456789012345678901234567890n, /a\/b/gi, /x/, new RegExp("\ud800"), { source: "x", flags: "u" }, { source: "\udc00y", flags: "" },
  [], [1, "a", undefined, null, [2, [3]]], [undefined], [[], [[]]], [NaN, -0, Infinity]];
const entries = vals.map((v) => ({ what: typeof v === "bigint" ? "bigint" : v instanceof RegExp ? "regexp" : Array.isArray(v) ? "array" : typeof v, json: D.val(v) }));
// tokens, with comments before and after, the end-of-line mark of a comment and a template
const src = "/* c0 */ `a${b}c`; /* c1 */ x; // c2\n/* c3 */ y; // c4\n'q' + \"r\" + /re/g + 10n + 1e3;\nz /* c5 */\n";
const tree = P.parse(src, { module: false });
const seen = new Set();
const addTok = (t, what) => { if (t && !seen.has(t)) { seen.add(t); entries.push({ what, json: D.tok(t) }); for (const c of [...(t.comments_before || []), ...(t.comments_after || [])]) if (!seen.has(c)) { seen.add(c); entries.push({ what: "comment token", json: D.tok(c) }); } } };
for (const n of walkNodes(tree)) { addTok(n.start, "start token"); addTok(n.end, "end token"); }
// tokens made by hand: no comment lists, a file name, quotes, a template end
for (const [type, value, quote, file, tend] of [["name", "x", "", undefined, false], ["string", "s", "'", "a.js", false], ["string", "t", '"', null, false], ["template_string", "`", "", "t.js", true]]) {
  const t = new A.AST_Token(type, value, 3, 4, 5, type === "name", null, undefined, file);
  if (quote) t.quote = quote;
  if (tend) t.template_end = true;
  entries.push({ what: "hand-made token", json: D.tok(t) });
}
entries.push({ what: "node", json: D.node(P.parse("a = [1, , 'x', /r/i, 2n];", { module: false })) });
fs.writeFileSync(out, JSON.stringify(entries));
console.log(entries.length, "values");
