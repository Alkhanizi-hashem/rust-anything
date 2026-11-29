// node scripts/dump-ast.mjs <terser clone> <file.js | -> [--module] > ast.json
// Parses with Terser's own parser and prints the tree as JSON in the format core/src/astjson.rs reads
// and writes: nodes are {"_": "Binary", ...props} in `Kind::props()` order, tokens are {"$tok": ...},
// numbers that JSON cannot hold are {"$num": "NaN"|"Infinity"|"-Infinity"|"-0"}, strings with lone
// surrogates are {"$u16": [units]}, regular expressions are {"$regex": [source, flags]}.
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

export async function load(root) {
  const A = await import(pathToFileURL(path.join(root, "lib/ast.js")).href);
  const P = await import(pathToFileURL(path.join(root, "lib/parse.js")).href);
  return { A, P };
}

const SKIP = new Set(["scope", "parent_scope", "thedef", "variables", "globals", "enclosed", "references", "block_scope", "uses_arguments", "uses_eval", "uses_with", "cname", "screwy_argnames_scope"]);

function str(s) {
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c >= 0xd800 && c < 0xe000) {
      const next = s.charCodeAt(i + 1);
      if (c < 0xdc00 && next >= 0xdc00 && next < 0xe000) { i++; continue; }
      return { $u16: Array.from({ length: s.length }, (_, k) => s.charCodeAt(k)) };
    }
  }
  return s;
}

export function dumper(A) {
  const tok = (t) => t && {
    $tok: t.type, value: val(t.value), line: t.line, col: t.col, pos: t.pos, nlb: !!t.nlb,
    quote: t.quote || "", file: t.file ?? null,
    comments_before: t.comments_before ? t.comments_before.map(tok) : null,
    comments_after: t.comments_after ? t.comments_after.map(tok) : null,
    ...(t.end !== undefined ? { end: t.end } : {}),
    ...(t.template_end !== undefined ? { template_end: !!t.template_end } : {}),
  };
  const val = (v) => {
    if (v === undefined) return { $undef: true };
    if (v === null || typeof v === "boolean") return v;
    if (typeof v === "string") return str(v);
    if (typeof v === "number") return Number.isNaN(v) ? { $num: "NaN" } : v === Infinity ? { $num: "Infinity" } : v === -Infinity ? { $num: "-Infinity" } : Object.is(v, -0) ? { $num: "-0" } : v;
    if (typeof v === "bigint") return { $bigint: String(v) };
    if (v instanceof RegExp) return { $regex: [str(v.source), v.flags] };
    // 5.51.4's parser stores AST_RegExp.value as a plain {source, flags} object
    if (v && typeof v === "object" && !Array.isArray(v) && !(v instanceof A.AST_Node) && !(v instanceof A.AST_Token) && "source" in v && "flags" in v) return { $regex: [str(v.source), v.flags] };
    if (Array.isArray(v)) return v.map(val);
    if (v instanceof A.AST_Token) return tok(v);
    if (v instanceof A.AST_Node) return node(v);
    throw new Error("cannot dump " + Object.prototype.toString.call(v));
  };
  const node = (n) => {
    const o = { _: n.TYPE };
    const props = n.TYPE === "ClassPrivateProperty" && !n.CTOR.PROPS.includes("static") ? ["static", ...n.CTOR.PROPS] : n.CTOR.PROPS;
    for (const p of props) {
      if (SKIP.has(p) || p === "_annotations") continue;
      if (p === "start" || p === "end") o[p] = tok(n[p]) ?? null;
      else if (n[p] !== undefined) o[p] = val(n[p]);
    }
    if (n._annotations) o._annotations = n._annotations;
    return o;
  };
  return { node, tok, val };
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [root, file, ...flags] = process.argv.slice(2);
  const { A, P } = await load(path.resolve(root));
  const text = fs.readFileSync(file === "-" ? 0 : file, "utf8");
  const ast = P.parse(text, { module: flags.includes("--module"), filename: file === "-" ? undefined : file });
  console.log(JSON.stringify(dumper(A).node(ast)));
}
