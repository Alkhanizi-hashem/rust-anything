// node expected.mjs cases.jsonl > expected.jsonl : V8's answer for each {s, f, i, st} case of
// core/examples/regex_diff.rs (strings are arrays of UTF-16 code units).
import fs from "fs";
import vm from "vm";
const str = (a) => { let s = ""; for (let k = 0; k < a.length; k += 4096) s += String.fromCharCode(...a.slice(k, k + 4096)); return s; };
const out = [];
for (const line of fs.readFileSync(process.argv[2], "utf8").split("\n")) {
    if (!line) continue;
    const c = JSON.parse(line);
    const src = str(c.s), inp = str(c.i), flags = c.f;
    let re;
    try { new RegExp(src, flags); } catch (e) { out.push(JSON.stringify({ r: "invalid", msg: e.message })); continue; }
    const f2 = [...new Set(flags + "dg")].join("");
    re = new RegExp(src, f2);
    re.lastIndex = c.st;
    let m;
    try { m = vm.runInNewContext("re.exec(inp)", { re, inp }, { timeout: 500 }); } catch (e) { out.push('{"r":"timeout"}'); continue; }
    if (!m) { out.push('{"r":"none"}'); continue; }
    out.push(JSON.stringify({ r: "match", caps: m.indices.map((x) => (x ? [x[0], x[1]] : null)) }));
}
fs.writeFileSync(1, out.join("\n") + "\n");
