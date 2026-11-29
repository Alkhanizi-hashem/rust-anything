// node opt-diff.mjs <terser clone> <print_ast binary>: a few programs under option values of unusual types, Terser against the binary
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { pathToFileURL } from "node:url";
process.env.RUST_ANYTHING_UNIT_UTILS = "original";
const [root, bin] = process.argv.slice(2);
const A = await import(pathToFileURL(path.join(path.resolve(root), "lib/ast.js")).href);
const P = await import(pathToFileURL(path.join(path.resolve(root), "lib/parse.js")).href);
await import(pathToFileURL(path.join(path.resolve(root), "lib/output.js")).href);
await import(pathToFileURL(path.join(path.resolve(root), "lib/scope.js")).href);
const { dumper } = await import(pathToFileURL(path.join(path.dirname(new URL(import.meta.url).pathname), "../check-output/dump-ids.mjs")).href);
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "od-"));
const progs = ["x = 'a' + \"b\" + 'it\\'s';", "/* c */ x = 1; // d\ny = 2;", "if (a) { b } else { c }", "x = [1, 2, 3].map(function (a) { return a * 2; }); y = 'a\"b';"];
const sets = [{ quote_style: 1.5 }, { quote_style: 1 }, { quote_style: "1" }, { quote_style: null }, { ecma: "2015" }, { ecma: [6] }, { ecma: true }, { width: "20", beautify: true }, { max_line_len: "10" }, { max_line_len: true }, { preamble: true }, { preamble: 1 }, { preamble: [] }, { preamble: false }, { preamble: 0 }, { indent_level: true, beautify: true }, { indent_start: null, beautify: true }, { indent_level: 1e9, beautify: true }, { indent_start: 1e21, beautify: true }, { indent_level: 1, beautify: true }, { comments: "all" }];
let bad = 0, n = 0;
for (const prog of progs) {
  const dump = JSON.stringify(dumper(A).node(P.parse(prog)));
  fs.writeFileSync(path.join(tmp, "ast.json"), dump);
  for (const o of sets) {
    n++;
    let want; try { want = { ok: P.parse(prog).print_to_string({ ...o }) }; } catch (e) { want = { err: String(e.message) }; }
    fs.writeFileSync(path.join(tmp, "o.json"), JSON.stringify([o]));
    const r = spawnSync(bin, ["--batch", path.join(tmp, "ast.json"), path.join(tmp, "o.json"), path.join(tmp, "r.json")]);
    let got; try { got = JSON.parse(fs.readFileSync(path.join(tmp, "r.json"), "utf8"))[0]; } catch { got = { crash: String(r.stderr).slice(0, 80) }; }
    if (JSON.stringify(want) !== JSON.stringify(got)) { bad++; console.log("DIFF", JSON.stringify(prog.slice(0, 30)), JSON.stringify(o), "\n  js:", JSON.stringify(want).slice(0, 150), "\n  rs:", JSON.stringify(got).slice(0, 150)); }
  }
}
console.log(`${n} (program, options) pairs, ${bad} different`);
