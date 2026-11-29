import fs from "node:fs";
import { corpusFiles, parseBoth, tryParse, A, S, PM, walkNodes } from "./common.mjs";
const W = (process.env.COV_W || "/tmp/check-coverage-scope-work");
const man = JSON.parse(fs.readFileSync(`${W}/manifest.json`));
export const PM_COMBOS = [
  { name: "pm", op: "mp", o: {} },
  { name: "pm-regex", op: "mp", o: { regex: "re:^_" } },
  { name: "pm-regex2", op: "mp", o: { regex: "re:o" } },
  { name: "pm-reserved", op: "mp", o: { reserved: ["foo", "bar", "length"], builtins: true } },
  { name: "pm-builtins", op: "mp", o: { builtins: true } },
  { name: "pm-debug", op: "mp", o: { builtins: true, debug: "" } },
  { name: "pm-debug2", op: "mp", o: { builtins: true, debug: "XYZ" } },
  { name: "pm-debugtrue", op: "mp", o: { builtins: true, debug: true } },
  { name: "pm-keep_quoted", op: "mp", o: { builtins: true, keep_quoted: true } },
  { name: "pm-undeclared", op: "mp", o: { builtins: true, undeclared: true } },
  { name: "pm-cache", op: "mp", o: { builtins: true, cache: [["foo", "zz"], ["a", "b"]] } },
  { name: "pm-only_cache", op: "mp", o: { builtins: true, only_cache: true, cache: [["foo", "zz"]] } },
  { name: "pm-only_annotated", op: "mp", o: { builtins: true, only_annotated: true } },
  { name: "pm-mangled", op: "mp", o: { builtins: true }, mangle: true },
  // the Rust side prints the callee with the code generator, as the compressor does, instead of its shortcut
  { name: "pm-printer", op: "mp", o: { builtins: true }, printer: true },
  { name: "pm-printer-mangled", op: "mp", o: { builtins: true }, mangle: true, printer: true },
  { name: "pm-nth", op: "mp", o: { builtins: true, nth: "custom" } },
  { name: "pm-nth-debug", op: "mp", o: { builtins: true, nth: "custom", debug: "T" } },
  { name: "rq", op: "rq" }, { name: "priv", op: "priv" }, { name: "annot", op: "annot" },
];
export function sig(tree) {
  const out = [];
  for (const n of walkNodes(tree)) {
    const parts = [];
    for (const p of [...n.CTOR.PROPS].sort()) {
      if (p === "_annotations") continue;
      if (typeof n[p] === "string") parts.push(p + "=" + n[p]);
    }
    if (n._annotations) parts.push("_annotations=" + n._annotations);
    out.push(n.TYPE + "|" + parts.join("|"));
  }
  return out;
}
function mk(o) {
  const r = { ...o };
  if (typeof r.regex === "string") r.regex = new RegExp(r.regex.slice(3));
  if (r.cache) r.cache = { props: new Map(r.cache) };
  if (r.nth === "custom") { r.nth_identifier = { get: (n) => "q" + n }; delete r.nth; }
  return r;
}
export function runPm(tree, c) {
  S.SymbolDef.next_id = 1; S.base54.reset(); S.base54.sort();
  const out = {};
  try {
    try { tree.figure_out_scope({}); } catch (e) { out.scope_error = e.message; }
    if (c.mangle) { try { tree.mangle_names({ toplevel: true }); } catch (e) {} }
    if (c.op === "mp") {
      const o = mk(c.o); if (!o.cache) o.cache = { props: new Map() };
      const r = PM.mangle_properties(tree, o);
      out.cache = Array.from(o.cache.props.entries());
    } else if (c.op === "rq") {
      const r = []; PM.reserve_quoted_keys(tree, r); out.rq = r;
    } else if (c.op === "priv") {
      PM.mangle_private_properties(tree, {});
    } else if (c.op === "annot") {
      out.annot = Array.from(PM.find_annotated_props(tree)).sort();
    }
    out.sig = sig(tree);
  } catch (e) { out.error = { kind: e.name, message: e.message }; }
  return out;
}
if (import.meta.url === new URL(process.argv[1], "file://").href) {
  for (const e of man) {
    if (!e.flavors || e.id.includes("__mq-")) continue;   // `mq-*` inputs are for run-misc2.mjs only
    const f = corpusFiles().find(x => x.id === e.id);
    const text = fs.readFileSync(f.file, "utf8");
    for (const fl of e.flavors) {
      const mod = fl === "m" || parseBoth(text).mainModule;
      const res = {};
      for (const c of PM_COMBOS) res[c.name] = runPm(tryParse(text, mod), c);
      fs.writeFileSync(`${W}/${e.id}.${fl}.jspm.json`, JSON.stringify(res));
    }
  }
  console.log("done");
}
