// Worker: parses with Terser's own parser and answers with the dump (or the error), as JSON text.
import { parentPort, workerData } from "node:worker_threads";
import path from "node:path";
import { load, dumper } from "./dump-ast.mjs";

const root = workerData.root;
const { A, P } = await load(path.resolve(root));
const D = dumper(A);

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

parentPort.on("message", ({ id, text, opts }) => {
  let out;
  try {
    const ast = P.parse(text, opts);
    out = JSON.stringify(D.node(ast));
  } catch (e) {
    if (e && e.name === "SyntaxError" && typeof e.line === "number") {
      out = JSON.stringify({ error: { message: str(e.message), line: e.line, col: e.col, pos: e.pos } });
    } else {
      out = JSON.stringify({ error: { message: String(e && e.name) + ": " + String(e && e.message), internal: true } });
    }
  }
  parentPort.postMessage({ id, out });
});
parentPort.postMessage({ id: -1, out: "ready" });
