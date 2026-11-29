// node gen-cases.mjs <terser clone> <outdir> <dir-or-file.js>...   (a tiny-inputs file: *.snips.json, an array of strings)
// For every input: <outdir>/<group>__<name>/ast.json (dump with token/array identity, see dump-ids.mjs)
// and expected.json: for each option set of optsets.json, {"ok": text} or {"err": message} from Terser's own
// print_to_string on a fresh parse (printing mutates the tree).
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { fileURLToPath } from "node:url";
process.env.RUST_ANYTHING_UNIT_UTILS = "original";
const here = path.dirname(fileURLToPath(import.meta.url));
const [root, outdir, ...inputs] = process.argv.slice(2);
const { A, P } = await (await import(pathToFileURL(path.join(here, "dump-ids.mjs")).href)).load(path.resolve(root));
const { dumper } = await import(pathToFileURL(path.join(here, "dump-ids.mjs")).href);
await import(pathToFileURL(path.join(path.resolve(root), "lib/output.js")).href);
await import(pathToFileURL(path.join(path.resolve(root), "lib/scope.js")).href); // AST_Symbol.definition()
const optsets = JSON.parse(fs.readFileSync((process.env.OPTSETS || path.join(here, "optsets.json")), "utf8"));
const jsOpts = (o) => {
  const r = { ...o };
  if (r.comments && typeof r.comments === "object") r.comments = new RegExp(r.comments.$regex[0], r.comments.$regex[1]);
  return r;
};
function parse(text, file) {
  try { return P.parse(text, { module: false, filename: file }); }
  catch (e) { return P.parse(text, { module: true, filename: file }); }
}
let count = 0, failed = 0;
function doOne(group, name, text) {
  const dir = path.join(outdir, `${group}__${name}`);
  let ast;
  try { ast = parse(text, name); } catch (e) { failed++; console.error("parse failed:", group, name, e.message); return; }
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, "ast.json"), JSON.stringify(dumper(A).node(ast)));
  const expected = optsets.map((o) => {
    try { return { ok: parse(text, name).print_to_string(jsOpts(o)) }; }
    catch (e) { return { err: String(e && e.message || e) }; }
  });
  fs.writeFileSync(path.join(dir, "expected.json"), JSON.stringify(expected));
  count++;
}
for (const inp of inputs) {
  const group = path.basename(path.dirname(inp.endsWith(".js") || inp.endsWith(".json") ? inp : inp + "/x"));
  if (inp.endsWith(".snips.json")) {
    const snips = JSON.parse(fs.readFileSync(inp, "utf8"));
    snips.forEach((s, i) => doOne("tiny", String(i).padStart(4, "0"), s));
  } else if (fs.statSync(inp).isDirectory()) {
    for (const f of fs.readdirSync(inp).filter((f) => f.endsWith(".js")).sort()) {
      doOne(path.basename(inp), f.replace(/\.js$/, ""), fs.readFileSync(path.join(inp, f), "utf8"));
    }
  } else doOne(group, path.basename(inp, ".js"), fs.readFileSync(inp, "utf8"));
}
console.error(`generated ${count} inputs, ${failed} failed to parse`);
