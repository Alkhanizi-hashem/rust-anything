const D = await import(new URL("../scope/dump-ast.mjs", import.meta.url).href);
const { A } = await D.load("/tmp/work2/terser");
for (const [k, C] of Object.entries(A)) {
  if (!k.startsWith("AST_") || typeof C !== "function" || !C.PROPS) continue;
  const read = new Set();
  const p = new Proxy({}, { get: (_, n) => { read.add(String(n)); return undefined; } });
  try { new C(p); } catch (e) { }
  const extra = [...read].filter((n) => !C.PROPS.includes(n) && n !== "start" && n !== "end");
  if (extra.length) console.log(k, "reads", extra.join(","), "PROPS:", C.PROPS.join(","));
}
