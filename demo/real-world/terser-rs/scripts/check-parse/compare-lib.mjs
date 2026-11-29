// Shared by compare-corpus.mjs, compare-cases.mjs and fuzz.mjs: runs Terser's parser (in a worker
// with a time limit, because parse.js loops forever on `type x`) and the Rust dump_ast, and compares.
import { Worker } from "node:worker_threads";
import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
export const ROOT = process.env.TERSER_ROOT || "/tmp/work2/terser";
export const BIN = process.env.DUMP_AST || path.join(here, "../core/target/release/examples/dump_ast");

let worker = null, ready = null, nextId = 1;
const pending = new Map();
function start() {
  worker = new Worker(path.join(here, "js-worker.mjs"), { workerData: { root: ROOT }, resourceLimits: { maxOldGenerationSizeMb: 1024, stackSizeMb: 256 } });
  ready = new Promise((res) => { pending.set(-1, res); });
  worker.on("message", ({ id, out }) => { const r = pending.get(id); pending.delete(id); if (r) r(out); });
  worker.on("error", () => { for (const [id, r] of pending) if (id >= 0) r(JSON.stringify({ error: { internal: true, hang: true, message: "worker crashed" } })); worker = null; });
}
let chain = Promise.resolve();
export function jsParse(text, opts, timeoutMs = +process.env.JS_TIMEOUT_MS || 4000) {
  // one at a time, so that the time limit starts when the worker does
  const r = chain.then(() => jsParseNow(text, opts, timeoutMs));
  chain = r.catch(() => {});
  return r;
}
async function jsParseNow(text, opts, timeoutMs) {
  if (!worker) start();
  await ready;
  const id = nextId++;
  const p = new Promise((res) => pending.set(id, res));
  worker.postMessage({ id, text, opts });
  let timer;
  const t = new Promise((res) => { timer = setTimeout(() => res("TIMEOUT"), timeoutMs); });
  const r = await Promise.race([p, t]);
  clearTimeout(timer);
  if (r === "TIMEOUT") {
    pending.delete(id);
    await worker.terminate(); worker = null;
    return JSON.stringify({ error: { internal: true, hang: true, message: "hang" } });
  }
  return r;
}
export async function closeJs() { if (worker) { await worker.terminate(); worker = null; } }

export function rustParse(text, flags = []) {
  return new Promise((resolve) => {
    const c = spawn(BIN, flags, { stdio: ["pipe", "pipe", "pipe"] });
    const chunks = [];
    c.stdout.on("data", (d) => chunks.push(d));
    let err = "";
    c.stderr.on("data", (d) => (err += d));
    c.on("close", (code) => resolve(code === 0 ? Buffer.concat(chunks).toString("utf8").trim() : JSON.stringify({ error: { internal: true, message: "rust crashed: " + err.slice(0, 300) } })));
    c.stdin.on("error", () => {});
    c.stdin.end(wtf8(text));
  });
}

function canon(v) {
  if (Array.isArray(v)) return v.map(canon);
  if (v && typeof v === "object") { const o = {}; for (const k of Object.keys(v).sort()) o[k] = canon(v[k]); return o; }
  return v;
}
export function normalize(jsonText) { return JSON.stringify(canon(JSON.parse(jsonText))); }

// first differing path of two parsed values, for reports
export function firstDiff(a, b, p = "$") {
  if (a === b) return null;
  if (typeof a !== typeof b || a === null || b === null || typeof a !== "object") return `${p}: js=${JSON.stringify(a)?.slice(0, 120)} rust=${JSON.stringify(b)?.slice(0, 120)}`;
  if (Array.isArray(a) !== Array.isArray(b)) return `${p}: array/object`;
  const keys = new Set([...Object.keys(a), ...Object.keys(b)]);
  for (const k of keys) { const d = firstDiff(a[k], b[k], p + "." + k); if (d) return d; }
  return null;
}

export function optsToFlags(o) {
  const f = [];
  if (o.module) f.push("--module");
  if (o.expression) f.push("--expression");
  if (o.strict) f.push("--strict");
  if (o.bare_returns) f.push("--bare-returns");
  if (o.html5_comments === false) f.push("--no-html5-comments");
  if (o.shebang === false) f.push("--no-shebang");
  return f;
}

/** Compare one input under one option set. Returns {ok, kind, detail}. */
export async function compareOne(text, opts) {
  const js = await jsParse(text, opts);
  const rs = await rustParse(text, optsToFlags(opts));
  const jo = JSON.parse(js), ro = JSON.parse(rs);
  const jerr = jo.error, rerr = ro.error;
  if (jerr && jerr.internal) {
    // JS threw something that is not a JS_Parse_Error
    if (jerr.hang) return rerr && rerr.internal && /^InternalError/.test(rerr.message || "") ? { ok: true, kind: "hang" } : { ok: false, kind: "hang", detail: "js hangs; rust: " + rs.slice(0, 200) };
    if (/^RangeError/.test(jerr.message)) return rerr && rerr.internal ? { ok: true, kind: "range" } : { ok: false, kind: "range", detail: "js stack overflow; rust: " + rs.slice(0, 200) };
    return rerr && rerr.internal && rerr.message === jerr.message ? { ok: true, kind: "internal" } : { ok: false, kind: "internal", detail: `js=${js.slice(0, 200)} rust=${rs.slice(0, 200)}` };
  }
  if (normalize(js) === normalize(rs)) return { ok: true, kind: jerr ? "error" : "tree" };
  return { ok: false, kind: jerr ? "error" : "tree", detail: firstDiff(canon(jo), canon(ro)) || "differs", js: js.slice(0, 400), rs: rs.slice(0, 400) };
}

/** UTF-8 with lone surrogates kept as 3-byte sequences (WTF-8), which dump_ast decodes. */
export function wtf8(s) {
  const out = [];
  for (let i = 0; i < s.length; i++) {
    let c = s.charCodeAt(i);
    if (c >= 0xd800 && c < 0xdc00 && i + 1 < s.length && s.charCodeAt(i + 1) >= 0xdc00 && s.charCodeAt(i + 1) < 0xe000) { c = 0x10000 + ((c - 0xd800) << 10) + (s.charCodeAt(i + 1) - 0xdc00); i++; }
    if (c < 0x80) out.push(c);
    else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
    else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
    else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
  }
  return Buffer.from(out);
}
