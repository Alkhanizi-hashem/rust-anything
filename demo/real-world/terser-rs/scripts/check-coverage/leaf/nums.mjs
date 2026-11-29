const D = await import(new URL("../scope/dump-ast.mjs", import.meta.url).href);
const { A } = await D.load("/tmp/work2/terser");
await import("/tmp/work2/terser/lib/output.js"); await import("/tmp/work2/terser/lib/size.js");
const vals = [];
for (let e = 0; e <= 308; e++) { const p = Number("1e" + e); vals.push(p, p - 1, p + 1, p * 9.999999999999999, p * 0.9999999999999999, Math.nextDown ? p : p); }
for (let i = 0; i < 200000; i++) vals.push(Math.floor(Math.random() * 2 ** (Math.random() * 1024 % 1024)) , Math.random() * 10 ** (Math.random() * 30 | 0), Math.round(Math.random() * 10 ** (Math.random() * 25 | 0)) + 0.5);
vals.push(0, -0, 0.1, 1e-7, 5e-324, 1.7976931348623157e308, Infinity, NaN, 2**53, 2**53+2, 999999999999999900000, 1e21-1);
const lines = vals.filter(v => v >= 0 || Number.isNaN(v)).map(v => v + " " + new A.AST_Number({ value: v }).size());
import fs from "node:fs"; fs.writeFileSync("nums.txt", lines.join("\n"));
console.log(lines.length);
