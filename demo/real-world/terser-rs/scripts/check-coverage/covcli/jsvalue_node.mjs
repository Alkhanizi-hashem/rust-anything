// node jsvalue_node.mjs < ops.jsonl > out.jsonl : the same operations as examples/jsvalue_check.rs,
// computed by Node itself (JSON, Number, strict-mode property access) and Terser's own `defaults`.
import readline from "node:readline";
import { defaults } from "/tmp/work2/terser/lib/utils/index.js";

function fromTagged(v) {
    if (v === null || typeof v !== "object") return v;
    if (Array.isArray(v)) return v.map(fromTagged);
    const keys = Object.keys(v);
    if (keys.length === 1 && keys[0] === "$undef") return undefined;
    const o = {};
    for (const k of keys) Object.defineProperty(o, k, { value: fromTagged(v[k]), enumerable: true, writable: true, configurable: true });
    return o;
}

function q(s) { return JSON.stringify(s); }
function numStr(n) {
    return String(n);
}
// the canonical dump of jsvalue::dump
function dump(v) {
    if (v === undefined) return '{"$undef":1}';
    if (v === null) return "null";
    switch (typeof v) {
      case "boolean": return v ? "true" : "false";
      case "number":
        if (Number.isFinite(v) && !Object.is(v, -0)) return numStr(v);
        return '{"$num":"' + (Object.is(v, -0) ? "-0" : numStr(v)) + '"}';
      case "string": return q(v);
    }
    if (Array.isArray(v)) return "[" + Array.from(v, dump).join(",") + "]";
    return "{" + Object.keys(v).map(k => q(k) + ":" + dump(v[k])).join(",") + "}";
}
function typeOf(v) { return v === null ? "object" : typeof v; }
function own(v) {
    if (v === null || v === undefined) return [];
    if (typeof v === "object" || typeof v === "string") return Object.keys(v);
    return [];
}
function errOf(e) { return { err: [e.name, e.message.toWellFormed()] }; }

function op(line) {
    switch (line.op) {
      case "parse": {
        try {
            const v = JSON.parse(line.text);
            return { ok: dump(v), min: JSON.stringify(v) ?? null, ind: JSON.stringify(v, null, 4) ?? null };
        } catch (e) { return errOf(e); }
      }
      case "num": {
        const n = Number(line.text);
        return { num: numStr(n), i32: n | 0 };
      }
      case "numstr": {
        const b = new BigUint64Array(1); b[0] = BigInt("0x" + line.bits);
        const x = new Float64Array(b.buffer)[0];
        return { str: numStr(x), i32: x | 0, json: JSON.stringify(x) ?? null };
      }
      case "val": {
        const v = fromTagged(line.v);
        const t = (f) => { try { return f(); } catch (e) { return "THROWS " + e.name + ": " + e.message.toWellFormed(); } };
        // String(x), as `to_js_string` models it (an array's join, `[object Object]`)
        return { str: t(() => String(v)), num: t(() => numStr(Number(v))), i32: t(() => v | 0), typeof: typeOf(v), truthy: !!v, keys: own(v), json: JSON.stringify(v, null, 2) ?? null, dump: dump(v) };
      }
      case "get": {
        const v = fromTagged(line.v);
        try { return { ok: dump(Function("v", "k", '"use strict"; return v[k]')(v, line.key)) }; } catch (e) { return errOf(e); }
      }
      case "set": {
        const v = fromTagged(line.v);
        const val = fromTagged(line.val);
        try { Function("v", "k", "x", '"use strict"; v[k] = x')(v, line.key, val); return { ok: dump(v) }; } catch (e) { return errOf(e); }
      }
      case "has_delete": {
        const v = fromTagged(line.v);
        const has = v !== null && typeof v === "object" && (Array.isArray(v) ? (line.key === "length" || (/^(0|[1-9][0-9]*)$/.test(line.key) && Number(line.key) < v.length && Number(line.key) < 4294967295)) : Object.prototype.hasOwnProperty.call(v, line.key));
        if (v !== null && typeof v === "object" && !Array.isArray(v)) delete v[line.key];
        return { has, after: dump(v) };
      }
      case "defaults": {
        const args = fromTagged(line.args);
        const defs = fromTagged(line.defs);
        try { return { ok: dump(defaults(args, defs, line.croak)) }; } catch (e) {
            if (e.name === "DefaultsError") return { err: [e.name, e.message.toWellFormed()], defs: Object.keys(e.defs) };
            return { err: [e.name, e.message.toWellFormed()], defs: null };
        }
      }
      case "fmt": {
        // format_object of lib/cli.js
        const obj = fromTagged(line.defs);
        var lines = [];
        var padding = "";
        Object.keys(obj).map(function(name) {
            if (padding.length < name.length) padding = Array(name.length + 1).join(" ");
            return [ name, JSON.stringify(obj[name]) ];
        }).forEach(function(tokens) {
            lines.push("  " + tokens[0] + padding.slice(tokens[0].length - 2) + tokens[1]);
        });
        return { fmt: lines.join("\n") };
      }
      case "map": {
        const obj = fromTagged(line.obj);
        const map = new Map();
        if (obj !== null && typeof obj === "object") for (var key in obj) if (Object.prototype.hasOwnProperty.call(obj, key) && key.charAt(0) === "$") map.set(key.substr(1), obj[key]);
        const m = "{\"$map\":[" + [...map].map(([k, x]) => "[" + q(k) + "," + dump(x) + "]").join(",") + "]}";
        const back = Object.create(null);
        map.forEach((value, key) => { back["$" + key] = value; });
        return { map: m, back: dump(back) };
      }
    }
    return { err: ["?", "unknown op"] };
}

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const out = [];
rl.on("line", (l) => { if (l) out.push(JSON.stringify(op(JSON.parse(l)))); });
rl.on("close", () => { process.stdout.write(out.join("\n") + "\n"); });
