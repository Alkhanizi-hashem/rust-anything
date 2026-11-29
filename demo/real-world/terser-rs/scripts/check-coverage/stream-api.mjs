// node stream-api.mjs <terser clone> <stream_api binary> <seed> <count>: random scripts of OutputStream calls
// (print, space, newline, comma, with_block, ..., get/last/col/pos/...) run on Terser's OutputStream and on the port.
import { spawnSync } from "node:child_process";
import path from "node:path";
import { pathToFileURL } from "node:url";
const [rootArg, bin, seedArg, countArg] = process.argv.slice(2);
const root = path.resolve(rootArg);
const { OutputStream } = await import(pathToFileURL(path.join(root, "lib/output.js")).href);
let x = (+seedArg || 1) >>> 0;
const rnd = () => { x = (Math.imul(x, 1664525) + 1013904223) >>> 0; return x / 4294967296; };
const ri = (n) => Math.floor(rnd() * n);
const pick = (a) => a[ri(a.length)];
const STR = ["a", "b", "if", "x1", " ", "  ", "\n", "\t", ";", "}", ")", "(", "[", "+", "-", "++", "--", "*", "/", ".", ",", "`", "1", "1.5", ".5", "e", "$", "é", "\u{1d49c}", "😀", "a\nb", "a\r\nb", "'q'", '"q"', "a\\b", "</script>", "<!--", "-->", " ", "﻿", "x‌y", "a·", "", "a b", "${", "ab\0c", "\x7f", " ", "\\u0041"];
const OPT = {
  ascii_only: [true, false], beautify: [true, false], braces: [true, false], comments: ["all", "some", false], ecma: [5, 2015, 2020], ie8: [true, false], indent_level: [0, 1, 2, 4, 8],
  indent_start: [0, 1, 3], inline_script: [true, false], keep_numbers: [true, false], keep_quoted_props: [true, false], max_line_len: [0, 5, 10, 20, 80], preserve_annotations: [true, false],
  quote_keys: [true, false], quote_style: [0, 1, 2, 3], safari10: [true, false], semicolons: [true, false], shebang: [true, false], shorthand: [true, false], webkit: [true, false], width: [0, 10, 20, 80],
  wrap_iife: [true, false], wrap_func_args: [true, false],
};
const QUERY = ["get", "indentation", "current_width", "should_break", "has_parens", "last", "line", "col", "pos", "next_indent"];
const OPTNAMES = ["ascii_only", "beautify", "braces", "ie8", "inline_script", "keep_numbers", "keep_quoted_props", "preserve_annotations", "quote_keys", "safari10", "semicolons", "shebang", "shorthand", "webkit", "wrap_iife", "wrap_func_args", "_destroy_ast", "nonexistent"];
function genOps(depth) {
  const ops = []; const n = 1 + ri(depth ? 6 : 14);
  for (let i = 0; i < n; i++) {
    const k = ri(30);
    if (k < 6) ops.push(["print", pick(STR)]);
    else if (k === 6) ops.push(["space"]);
    else if (k === 7) ops.push(["newline"]);
    else if (k === 8) ops.push(["indent", rnd() < 0.5]);
    else if (k === 9) ops.push(["comma"]);
    else if (k === 10) ops.push(["colon"]);
    else if (k === 11) ops.push(["star"]);
    else if (k === 12) ops.push(["semicolon"]);
    else if (k === 13) ops.push(["force_semicolon"]);
    else if (k === 14) ops.push(["print_name", pick(STR)]);
    else if (k === 15) ops.push(["print_string", pick(STR), pick(["", "'", '"', "`"]), rnd() < 0.5]);
    else if (k === 16) ops.push(["print_template_string_chars", pick(STR)]);
    else if (k === 17 && depth < 3) ops.push(["with_indent", rnd() < 0.5 ? true : pick([0, 2, 4, -1, 3.5]), genOps(depth + 1)]);
    else if (k === 18 && depth < 3) ops.push(["with_block", genOps(depth + 1)]);
    else if (k === 19 && depth < 3) ops.push(["with_parens", genOps(depth + 1)]);
    else if (k === 20 && depth < 3) ops.push(["with_square", genOps(depth + 1)]);
    else if (k === 21) ops.push(["to_utf8", pick(STR), rnd() < 0.5, rnd() < 0.5]);
    else if (k === 22) ops.push(["encode_string", pick(STR), pick(["", "'", '"', "`"])]);
    else if (k === 23) ops.push(["option", pick(OPTNAMES)]);
    else ops.push([pick(QUERY)]);
  }
  return ops;
}
function jsExec(out, ops, res) {
  for (const op of ops) {
    const [name, a1, a2, a3] = op;
    switch (name) {
      case "print": out.print(a1); break;
      case "space": out.space(); break;
      case "newline": out.newline(); break;
      case "indent": out.indent(a1); break;
      case "comma": out.comma(); break;
      case "colon": out.colon(); break;
      case "star": out.star(); break;
      case "semicolon": out.semicolon(); break;
      case "force_semicolon": out.force_semicolon(); break;
      case "print_name": out.print_name(a1); break;
      case "print_string": out.print_string(a1, a2, a3); break;
      case "print_template_string_chars": out.print_template_string_chars(a1); break;
      case "with_indent": out.with_indent(a1 === true ? true : a1, () => jsExec(out, a2, res)); break;
      case "with_block": out.with_block(() => jsExec(out, a1, res)); break;
      case "with_parens": out.with_parens(() => jsExec(out, a1, res)); break;
      case "with_square": out.with_square(() => jsExec(out, a1, res)); break;
      case "get": res.push(out.get()); break;
      case "indentation": res.push(out.indentation()); break;
      case "current_width": res.push(out.current_width()); break;
      case "should_break": res.push(!!out.should_break()); break;
      case "has_parens": res.push(out.has_parens()); break;
      case "last": res.push(out.last()); break;
      case "line": res.push(out.line()); break;
      case "col": res.push(out.col()); break;
      case "pos": res.push(out.pos()); break;
      case "next_indent": res.push(out.next_indent()); break;
      case "to_utf8": res.push(out.to_utf8(a1, a2, a3)); break;
      case "encode_string": res.push(out.encode_string(a1, a2)); break;
      case "option": res.push(!!out.option(a1)); break;
    }
  }
}
let ok = 0, bad = 0, errs = 0;
const N = +countArg || 500;
for (let i = 0; i < N; i++) {
  const opts = {}; const kn = rnd() < 0.15 ? -1 : ri(10);
  if (kn >= 0) for (let k = 0; k < kn; k++) { const key = pick(Object.keys(OPT)); opts[key] = pick(OPT[key]); }
  // numbers JSON cannot carry
  const nums = {};
  if (kn >= 0 && rnd() < 0.15) { const key = pick(["indent_level", "indent_start", "width", "max_line_len"]); nums[key] = pick(["NaN", "Infinity", "-Infinity"]); }
  const ops = genOps(0);
  let want;
  try {
    const out = OutputStream(kn < 0 ? undefined : { ...opts, ...Object.fromEntries(Object.entries(nums).map(([k, v]) => [k, v === "NaN" ? NaN : v === "Infinity" ? Infinity : -Infinity])) }); const res = [];
    jsExec(out, ops, res); res.push(out.get());
    want = { ok: res };
  } catch (e) { want = { error: String(e && e.message || e) }; errs++; }
  const r = spawnSync(bin, [], { input: JSON.stringify({ options: kn < 0 ? null : opts, nums, ops }) });
  let got; try { got = JSON.parse(r.stdout.toString()); } catch { got = { crash: r.stderr.toString().slice(0, 200) }; }
  if (got.error_state) got = { error: got.error_state }; else delete got.error_state; // the port records what Terser throws
  if (JSON.stringify(want) === JSON.stringify(got)) ok++;
  else { bad++; if (bad <= 15) console.log("MISMATCH", JSON.stringify({ opts: kn < 0 ? null : opts, ops }), "\n  js:", JSON.stringify(want).slice(0, 400), "\n  rs:", JSON.stringify(got).slice(0, 400)); }
}
console.log(`stream-api seed ${seedArg}: ${N} scripts, ${ok} identical, ${bad} different (${errs} where Terser threw)`);
process.exit(bad ? 1 : 0);
