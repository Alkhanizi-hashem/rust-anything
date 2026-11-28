import { AST_Node } from "./lib/ast.js";
export function dumpv(v) {
  const q = (s) => JSON.stringify(s);
  if (v === undefined) return '{"$undef":1}';
  if (v === null) return "null";
  if (typeof v === "boolean") return String(v);
  if (typeof v === "number") return Number.isFinite(v) && !Object.is(v, -0) ? String(v) : `{"$num":"${Object.is(v, -0) ? "-0" : String(v)}"}`;
  if (typeof v === "string") return q(v);
  if (Array.isArray(v)) return "[" + v.map(dumpv).join(",") + "]";
  if (v instanceof RegExp) return `{"$regex":[${q(v.source)},${q(v.flags)}]}`;
  if (v instanceof Map) return '{"$map":[' + [...v].map(([k, x]) => `[${q(k)},${dumpv(x)}]`).join(",") + "]}";
  if (v instanceof AST_Node) return `{"$node":${q(v.TYPE)},"src":${q(v.print_to_string({ quote_keys: true }))}}`;
  if (typeof v === "object") {
    if (Object.values(v).some((x) => typeof x === "function")) return '{"$opaque":"base54"}';
    return "{" + Object.keys(v).map((k) => q(k) + ":" + dumpv(v[k])).join(",") + "}";
  }
  return '{"$undef":1}';
}
