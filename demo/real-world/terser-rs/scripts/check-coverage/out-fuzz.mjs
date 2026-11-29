// node out-fuzz.mjs <terser clone> <print_ast binary> <workdir> <seed> <count> [--keep]
// Tree-surgery fuzz of the code generator. Each case starts from a parse of a program of tour.mjs (or a corpus
// snippet) and applies 0..4 random surgeries: an expression child replaced by a random expression of the pool
// (every parent/child pairing the parentheses logic has to decide), a subtree stripped of its tokens (as the
// compressor builds them), a scalar changed (a boolean flipped, an operator, a name, a number, a quote). The
// tree is printed by Terser and by the port under random option sets and the two texts must be identical.
// The tree is rebuilt from the seed for every option set (printing mutates it), so Terser's text is that of
// exactly the tree the port is given.
import fs from "node:fs";
import path from "node:path";
import os from "node:os";
import { spawn } from "node:child_process";
import { pathToFileURL, fileURLToPath } from "node:url";
process.env.RUST_ANYTHING_UNIT_UTILS = "original";
const here = path.dirname(fileURLToPath(import.meta.url));
const [rootArg, bin, work, seedArg, countArg, ...flags] = process.argv.slice(2);
const root = path.resolve(rootArg);
const A = await import(pathToFileURL(path.join(root, "lib/ast.js")).href);
const P = await import(pathToFileURL(path.join(root, "lib/parse.js")).href);
await import(pathToFileURL(path.join(root, "lib/output.js")).href);
await import(pathToFileURL(path.join(root, "lib/scope.js")).href);
await import(pathToFileURL(path.join(root, "lib/transform.js")).href); // AST_Node.clone(true)
const { dumper } = await import(pathToFileURL(path.join(here, "../check-output/dump-ids.mjs")).href);
const tour = (await import(pathToFileURL(path.join(here, "tour.mjs")).href)).default;
const extra = process.env.OUT_FUZZ_EXTRA ? JSON.parse(fs.readFileSync(process.env.OUT_FUZZ_EXTRA, "utf8")) : [];
const parseTop = (text) => { try { return P.parse(text, { module: false }); } catch { return P.parse(text, { module: true }); } };
// OUT_FUZZ_ONLY_EXTRA=1: only the programs of OUT_FUZZ_EXTRA; OUT_FUZZ_FIXED_OPTS=<file>: that array of option sets for every tree
const programs = (process.env.OUT_FUZZ_ONLY_EXTRA ? extra : [...tour, ...extra]).filter((t) => { try { parseTop(t); return true; } catch { return false; } });

let seed0 = (+seedArg || 1) >>> 0;
function rngOf(s) { let x = s >>> 0; const r = () => { x = (Math.imul(x, 1664525) + 1013904223) >>> 0; return x / 4294967296; }; r.i = (n) => Math.floor(r() * n); r.pick = (a) => a[r.i(a.length)]; return r; }

const EXPR = new Set("TemplateSegment Number String True False Null NaN Infinity Undefined Binary Assign UnaryPrefix UnaryPostfix Conditional Call New Sub Dot DotHash SymbolRef Array Object Function Arrow ClassExpression Sequence TemplateString PrefixedTemplateString RegExp BigInt Await Yield This Super ImportMeta NewTarget Chain PrivateIn Import Expansion Hole".split(" "));
const noHole = () => true;
const STMT = new Set("SimpleStatement BlockStatement If For ForIn ForOf While Do With Return Throw Break Continue EmptyStatement LabeledStatement Var Let Const Try Switch Defun DefClass Debugger Directive Import Export".split(" "));
const OPTIONAL = { If: ["body", "alternative"], Return: ["value"], Throw: ["value"], Break: ["label"], Continue: ["label"], For: ["init", "condition", "step"], Try: ["bcatch", "bfinally"], VarDef: ["value"], Yield: ["expression"], DefClass: ["extends"], ClassExpression: ["name", "extends"], Function: ["name"], Catch: ["argname"], ObjectGetter: ["value"], ObjectSetter: ["value"], ConciseMethod: ["value"], PrivateGetter: ["value"], PrivateSetter: ["value"], PrivateMethod: ["value"], Arrow: [], Export: ["exported_value", "exported_definition"], Import: ["imported_name", "imported_names"] };
const OPS = {
  Binary: ["+", "-", "*", "/", "%", "**", "==", "===", "!=", "!==", "<", ">", "<=", ">=", "<<", ">>", ">>>", "&", "|", "^", "&&", "||", "??", "in", "instanceof"],
  Assign: ["=", "+=", "-=", "*=", "/=", "%=", "**=", "<<=", ">>=", ">>>=", "&=", "|=", "^=", "&&=", "||=", "??="],
  UnaryPrefix: ["!", "~", "-", "+", "typeof", "void", "delete", "++", "--"],
  UnaryPostfix: ["++", "--"],
};
const NAMES = ["a", "b", "undefined", "NaN", "Infinity", "let", "yield", "await", "async", "of", "static", "get", "set", "if", "class", "default", "enum", "eval", "arguments", "é", "\u{1d49c}", "a‌b", "x·", "1a", "", " ", "a b", "$", "_", "\ud800", "constructor", "prototype", "__proto__", "#a", "a-b"];
const NUMS = [0, -0, 1, -1, 0.5, -0.5, 1.5, 255, 1e21, 1e-7, 123456789012345680000, NaN, Infinity, -Infinity, 2 ** 53, 2 ** 31, 0.1, 1e100, 5e-324, 4294967296, 100, 1000, 0x10, 1e3, 12e-6];
const STRS = ["", "a", "a'b", 'a"b', "a'b\"c", "\n", "\r\n", " ", "é", "😀", "\ud800", "\0", "\0" + "1", "</script>", "<!--", "-->", "\\", "\t\b\v\f", "\x7f", "\u0080", "﻿", "${", "`", "use strict", "a b"];

const ALL = []; // every node of the pool programs, for OUT_FUZZ_CONFUSE: a node of the wrong class in a slot
function pool(rand) {
  const out = []; out.all = [];
  for (let k = 0; k < 6; k++) {
    const text = rand.pick(programs);
    try {
      const ast = parseTop(text);
      ast.walk(new A.TreeWalker((n) => { if (EXPR.has(n.TYPE) && noHole(n)) out.push(n); if (process.env.OUT_FUZZ_CONFUSE) out.all.push(n); }));
    } catch {}
  }
  return out;
}

function slots(root) {
  const res = [];
  root.walk(new A.TreeWalker((n) => {
    for (const p of new Set(n.CTOR.PROPS)) {
      if (p === "start" || p === "end" || p === "thedef" || p === "scope" || p === "block_scope" || p === "variables" || p === "parent_scope" || p === "enclosed" || p === "references") continue;
      const v = n[p];
      if (v instanceof A.AST_Node) res.push({ n, p, v });
      else if (Array.isArray(v)) v.forEach((x, i) => { if (x instanceof A.AST_Node) res.push({ n, p, i, v: x }); });
    }
  }));
  return res;
}
function clone(x) { return x.clone(true); }

// A tree is a pure function of (program index, surgery seed): build() makes it again for every option set.
function build(spec) {
  const rand = rngOf(spec.seed);
  const tree = parseTop(spec.text);
  tree.walk(new A.TreeWalker((n) => { if (n.thedef !== undefined) n.thedef = undefined; })); // the parser links labels to their Label node; the dump leaves links out
  const pl = pool(rand);
  const nsurg = rand.i(5);
  for (let s = 0; s < nsurg; s++) {
    const sl = slots(tree);
    if (!sl.length) break;
    const kind = rand.i(10);
    const t = rand.pick(sl);
    if (kind <= 3 && (EXPR.has(t.v.TYPE) || (process.env.OUT_FUZZ_CONFUSE && rand() < 0.3)) && pl.length) {
      const repl = clone(rand.pick(process.env.OUT_FUZZ_CONFUSE && pl.all.length && rand() < 0.3 ? pl.all : pl));
      if (t.i === undefined) t.n[t.p] = repl; else t.n[t.p][t.i] = repl;
    } else if (kind === 4) {
      t.v.walk(new A.TreeWalker((n) => { n.start = undefined; n.end = undefined; }));
    } else if (kind === 5) {
      tree.walk(new A.TreeWalker((n) => { if (rand() < 0.5) { n.start = undefined; n.end = undefined; } }));
    } else if (kind === 8 && process.env.OUT_FUZZ_CONFUSE) {
      // an instance of a class that is only a base class (Terser has printers for a few of them)
      const e = () => (pl.length ? clone(rand.pick(pl)) : new A.AST_Number({ value: 1 }));
      const mkAbs = rand.pick([
        () => new A.AST_Node({}), () => new A.AST_Statement({ body: e() }), () => new A.AST_Constant({ value: rand.pick([1, "x", true, null]) }), () => new A.AST_Atom({}),
        () => new A.AST_Block({ body: [e()] }), () => new A.AST_Scope({ body: [e()] }), () => new A.AST_StatementWithBody({ body: e() }), () => new A.AST_Jump({}), () => new A.AST_Exit({ value: e() }),
        () => new A.AST_LoopControl({}), () => new A.AST_Lambda({ argnames: [], body: [] }), () => new A.AST_SwitchBranch({ body: [e()] }), () => new A.AST_Unary({ operator: "!", expression: e() }), () => new A.AST_PropAccess({ expression: e(), property: "p" }),
        () => new A.AST_ObjectProperty({ key: "k", value: e() }), () => new A.AST_Symbol({ name: "s" }), () => new A.AST_SymbolDeclaration({ name: "d" }), () => new A.AST_DefinitionsLike({ definitions: [] }), () => new A.AST_Definitions({ definitions: [] }),
        () => new A.AST_VarDefLike({ name: new A.AST_SymbolVar({ name: "v" }), value: e() }), () => new A.AST_IterationStatement({ body: e() }), () => new A.AST_DWLoop({ condition: e(), body: e() }), () => new A.AST_Class({ name: null, extends: null, properties: [] }), () => new A.AST_Binary({ operator: "+", left: e(), right: e() }),
      ]);
      const repl = mkAbs();
      if (t.i === undefined) t.n[t.p] = repl; else t.n[t.p][t.i] = repl;
    } else if (kind === 7 && sl.some((x) => x.i === undefined && (OPTIONAL[x.n.TYPE] || []).includes(x.p))) {
      // a child that may be missing (a `body` or `value` that code left out): `undefined`, as `new AST_If({condition})` has it
      const o = rand.pick(sl.filter((x) => x.i === undefined && (OPTIONAL[x.n.TYPE] || []).includes(x.p)));
      o.n[o.p] = undefined;
    } else if (kind === 9 && sl.some((x) => x.v.TYPE === "Number")) {
      // a Number whose value is a string (what `make_num` of Terser makes of any text)
      rand.pick(sl.filter((x) => x.v.TYPE === "Number")).v.value = rand.pick(["1.5e", "1.e5", "1.5ex", "1.5e-", "0.5", "1e21", "1.5e5", "1.25e-10", "5e-7", "1e+3", "0.000001", ".5", "5.", " 5 ", "Infinity", "NaN", "1e1000", "0x10", "-1", "", "x", "0", "00", "1.0", "100", "1e5"]);
    } else if (kind === 7 && t.i === undefined && process.env.OUT_FUZZ_CONFUSE) {
      t.n[t.p] = undefined; // a child that must be there: Terser throws a TypeError whose text names the first property it reads
    } else if (kind === 6) {
      // fresh tokens, as code that builds nodes by hand makes them: with no comment arrays, empty ones, or comments of every type
      const cm = () => { const n = rand.i(4); return rand() < 0.25 ? undefined : Array.from({ length: n }, () => new A.AST_Token(rand.pick(["comment1", "comment2", "comment3", "comment4", "comment5"]), rand.pick([" c ", "! keep", " @license ", "@__PURE__", " x ", "", " </script> "]), 1, 0, 0, rand() < 0.5)); };
      const mkTok = () => new A.AST_Token(rand.pick(["name", "punc", "keyword", "operator", "string"]), "t", 1, 0, 0, rand() < 0.4, cm(), cm());
      const first = mkTok();
      t.v.walk(new A.TreeWalker((n) => { if (rand() < 0.4) { n.start = rand() < 0.7 ? first : mkTok(); n.end = rand() < 0.5 ? first : mkTok(); } }));
    } else {
      // scalar change on the node of the slot
      const n = t.v;
      const props = [...new Set(n.CTOR.PROPS)].filter((p) => p !== "start" && p !== "end");
      const p = rand.pick(props.length ? props : ["name"]);
      const cur = n[p];
      if (process.env.OUT_FUZZ_CONFUSE && rand() < 0.5) n[p] = rand.pick([0, 1, -1.5, NaN, Infinity, true, false, null, undefined, "", "x", "1", "a b", "1.5e", "1.e5", "1.5ex", "1.5e-", "0.5", "1e21", "-1", "0x10", 1n, []]); // a value of another type, as a buggy transform leaves
      else if (typeof cur === "boolean") n[p] = !cur;
      else if (p === "operator" && OPS[n.TYPE]) n[p] = rand.pick(OPS[n.TYPE]);
      else if (p === "quote") n[p] = rand.pick(["", "'", '"', "`"]);
      else if (typeof cur === "number") n[p] = rand.pick(NUMS);
      else if (p === "value" && n.TYPE === "String") n[p] = rand.pick(STRS);
      else if ((p === "name" || p === "property" || p === "key") && typeof cur === "string") n[p] = rand.pick(NAMES);
      else if (p === "value" && n.TYPE === "BigInt") n[p] = rand.pick(["0", "1", "-1", "255", "123456789012345678901234567890"]);
      else if (typeof cur === "string") n[p] = rand.pick(STRS);
      else if (cur === undefined && ["async", "is_generator", "static", "optional", "await", "is_array"].includes(p)) n[p] = rand() < 0.5;
    }
  }
  // print a subtree as it stands, as the compressor does (`node.print_to_string()`): no parents, no Toplevel
  if (rand() < 0.15) { const all = []; tree.walk(new A.TreeWalker((n) => { all.push(n); })); return rand.pick(all); }
  return tree;
}

const OPT_POOL = {
  ascii_only: [true, false], beautify: [true, false], braces: [true, false], comments: [true, false, "all", "some", "/lic/i", "/^!/", { $regex: ["@__", ""] }, { $regex: ["x", "gi"] }, 0, 1, "", { $fn: "never" }, { $fn: "always" }, { $fn: "value_x" }, { $fn: "block" }, { $fn: "line" }, { $fn: "nlb" }, { $fn: "stmt" }, { $fn: "call" }],
  ecma: [5, 2015, 2016, 2020, 2022, 6, 7, 2009, 0, 1.5, 4, 3, 2014, 2021, 9999, -1, "2015", "x", null, true, [], {}], ie8: [true, false], indent_level: [0, 1, 2, 4, 8, 3.5, -1, -2, null, true, false, 1e21, 0.5, 1e9], indent_start: [0, 1, 2, 4, -1, -40, null, 1e21, true, false, 1e9], inline_script: [true, false], keep_numbers: [true, false],
  keep_quoted_props: [true, false], max_line_len: [0, 10, 20, 40, 80, false, 5, 1, -1, "20", null, true, 1e9], preamble: [null, "/* p */", "// p", "x\ny", "/* a */\r\n// b\n  ", "", 1, true, false, [], "\n", "\r", "/* c */\n\n"], preserve_annotations: [true, false],
  quote_keys: [true, false], quote_style: [0, 1, 2, 3, 4, -1, "1", null, "x", 1.5], safari10: [true, false], semicolons: [true, false], shebang: [true, false], shorthand: [true, false], webkit: [true, false],
  width: [0, 20, 40, 80, 120, -5, "20", null, 1e9], wrap_iife: [true, false], wrap_func_args: [true, false], _destroy_ast: [true, false],
};
const CURATED = [{ quote_keys: true }, { ie8: true }, { ecma: 5 }, { safari10: true }, { keep_quoted_props: true }, { shorthand: false }, { ecma: 2015 }, { ascii_only: true }, { beautify: true }, { beautify: true, comments: "all" }, { comments: "all" }, { braces: true }, { semicolons: false }, { wrap_iife: true }, { wrap_func_args: true }, { webkit: true }, { quote_style: 1 }, { quote_style: 2 }, { quote_style: 3 }, { keep_numbers: true }, { ecma: 2015, quote_keys: true }, { ecma: 5, keep_quoted_props: true }, { ecma: 2020, ie8: true }, { max_line_len: 10 }, { max_line_len: 40, beautify: true }];
function randomOpts(rand) {
  if (rand() < 0.3) return { ...rand.pick(CURATED) };
  const o = {};
  const keys = Object.keys(OPT_POOL);
  const n = rand.i(8);
  for (let i = 0; i < n; i++) { const k = rand.pick(keys); o[k] = rand.pick(OPT_POOL[k]); }
  return o;
}
// comments functions: named, so that the port (examples/print_ast_fn.rs) has the same ones
const FNS = {
  never: () => false, always: () => true, value_x: (n, c) => c.value.includes("x"), block: (n, c) => c.type == "comment2", line: (n, c) => c.type == "comment1",
  nlb: (n, c) => c.nlb, stmt: (n) => n instanceof A.AST_Statement, call: (n) => n instanceof A.AST_Call || n instanceof A.AST_Symbol,
};
const jsOpts = (o) => {
  const r = { ...o };
  if (r.comments && typeof r.comments === "object") r.comments = r.comments.$fn ? FNS[r.comments.$fn] : new RegExp(r.comments.$regex[0], r.comments.$regex[1]);
  return r;
};

const TOK = /\s+|\/\*[\s\S]*?\*\/|\/\/[^\n]*|`(?:[^`\\]|\\.)*`|'(?:[^'\\\n]|\\.)*'|"(?:[^"\\\n]|\\.)*"|[A-Za-z_$#@\u0080-\uffff][\w$\u0080-\uffff]*|\d[\w.]*|\.\.\.|=>|\?\.|[^\s]/g;
const COMMENTS = ["/* c */", "/*! keep */", "/** @license x */", "/*@__PURE__*/", "/*#__PURE__*/", "/* @preserve */", "/*@__NOINLINE__*/", "/*@__INLINE__*/", "/* x */", "/*\n multi\n line */", "/* </script> */", "/* < / ScRiPt */", "/*   */", "/**/", "// line\n", "//! keep\n", "// x\n", "//@__PURE__\n", "// </script>\n", "//\n", "/* a */ /* b */", "/*@__PURE__*/ /* d */", "\n", "/* @cc_on */", "/* @copyright */", "/*@__MANGLE_PROP__*/"];
// the text of a program with comments inserted at random token boundaries (kept only when it still parses)
function commentize(text, rand) {
  const toks = text.match(TOK) || [];
  const n = 1 + rand.i(5);
  const at = new Set(); for (let k = 0; k < n; k++) at.add(rand.i(toks.length + 1));
  let out = "";
  toks.forEach((t, i) => { if (at.has(i)) out += " " + rand.pick(COMMENTS) + " "; out += t; });
  if (at.has(toks.length)) out += " " + rand.pick(COMMENTS);
  try { parseTop(out); return out; } catch { return text; }
}
function pickText(rand, i) {
  // OUT_FUZZ_SWEEP=1: every program in turn (`count` of them from OUT_FUZZ_OFFSET on), commented one time in three
  let t = process.env.OUT_FUZZ_SWEEP ? programs[(i + (+process.env.OUT_FUZZ_OFFSET || 0)) % programs.length] : rand.pick(programs);
  if (process.env.OUT_FUZZ_SWEEP && rand() >= 0.34) { try { parseTop(t); return t; } catch { return rand.pick(programs); } }
  if (rand() < 0.5) t = commentize(t, rand);
  if (rand() < 0.1) t = "#!/usr/bin/env node\n" + t;
  try { parseTop(t); return t; } catch { return rand.pick(programs); }
}
const count = +countArg || 1000;
fs.rmSync(work, { recursive: true, force: true });
fs.mkdirSync(work, { recursive: true });
const cases = []; const skipped = {};
for (let i = 0; i < count; i++) {
  const rand = rngOf(seed0 + i * 7919);
  const spec = { text: pickText(rand, i), seed: (seed0 * 31 + i * 104729) >>> 0 };
  const sets = [];
  const nsets = 1 + rand.i(4);
  if (process.env.OUT_FUZZ_FIXED_OPTS) sets.push(...JSON.parse(fs.readFileSync(process.env.OUT_FUZZ_FIXED_OPTS, "utf8")));
  else for (let k = 0; k < nsets; k++) sets.push(randomOpts(rand));
  const dir = path.join(work, String(i));
  fs.mkdirSync(dir);
  let ast;
  try { ast = build(spec); fs.writeFileSync(path.join(dir, "ast.json"), JSON.stringify(dumper(A).node(ast))); } catch (e) { skipped[String(e.message).slice(0, 60)] = (skipped[String(e.message).slice(0, 60)] || 0) + 1; continue; }
  const expected = sets.map((o) => {
    try { return { ok: build(spec).print_to_string(jsOpts(o)) }; } catch (e) { return { err: String((e && e.message) || e) }; }
  });
  fs.writeFileSync(path.join(dir, "expected.json"), JSON.stringify(expected));
  fs.writeFileSync(path.join(dir, "opts.json"), JSON.stringify(sets));
  fs.writeFileSync(path.join(dir, "spec.json"), JSON.stringify({ spec }));
  cases.push(String(i));
}
const decode = (x) => (x && typeof x === "object" && x.$u16 ? String.fromCharCode(...x.$u16) : x);
function runOne(c) {
  return new Promise((resolve) => {
    const p = spawn(bin, ["--batch", path.join(work, c, "ast.json"), path.join(work, c, "opts.json"), path.join(work, c, "actual.json")], { stdio: ["ignore", "ignore", "pipe"] });
    let err = ""; p.stderr.on("data", (d) => (err += d));
    p.on("close", (code) => resolve({ c, code, err }));
  });
}
const queue = [...cases]; const results = [];
await Promise.all(Array.from({ length: 4 }, async () => { while (queue.length) results.push(await runOne(queue.shift())); }));
let total = 0, same = 0; const kinds = { ok: 0, err: 0 }; const bad = [];
for (const { c, code, err } of results) {
  const exp = JSON.parse(fs.readFileSync(path.join(work, c, "expected.json"), "utf8"));
  const sets = JSON.parse(fs.readFileSync(path.join(work, c, "opts.json"), "utf8"));
  let act = null; try { act = JSON.parse(fs.readFileSync(path.join(work, c, "actual.json"), "utf8")); } catch {}
  exp.forEach((e, i) => {
    total++;
    const a = act && act[i];
    let ok = false, detail = "";
    if (!a) detail = `no result (exit ${code}) ${err.slice(0, 200)}`;
    else if ("ok" in e && "ok" in a) { const y = decode(a.ok); ok = e.ok === y; kinds.ok++; if (!ok) { let k = 0; while (k < e.ok.length && k < y.length && e.ok[k] === y[k]) k++; detail = `differs at ${k}: expected ${JSON.stringify(e.ok.slice(Math.max(0, k - 40), k + 50))} actual ${JSON.stringify(y.slice(Math.max(0, k - 40), k + 50))}`; } }
    else if ("err" in e && "err" in a) { kinds.err++; ok = e.err === a.err; if (!ok) detail = `error expected ${JSON.stringify(e.err)} actual ${JSON.stringify(a.err)}`; }
    else detail = `expected ${JSON.stringify(e).slice(0, 200)} actual ${JSON.stringify(a).slice(0, 200)}`;
    if (ok) same++; else bad.push({ c, i, opts: sets[i], detail });
  });
}
if (Object.keys(skipped).length) console.log("trees not built:", JSON.stringify(skipped));
console.log(`out-fuzz seed ${seed0}: ${cases.length} trees, ${total} (tree, options) pairs: ${same} identical, ${bad.length} different`, JSON.stringify(kinds));
for (const b of bad.slice(0, 40)) console.log("MISMATCH", b.c, "#" + b.i, JSON.stringify(b.opts), b.detail);
if (!flags.includes("--keep") && !bad.length) fs.rmSync(work, { recursive: true, force: true });
process.exit(bad.length ? 1 : 0);
