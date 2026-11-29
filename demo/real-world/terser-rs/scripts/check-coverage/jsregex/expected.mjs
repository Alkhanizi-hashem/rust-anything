// node expected.mjs jcases.jsonl > expected.jsonl : V8's answer for each {s, f, inputs} case of
// core/examples/jsregex_diff.rs: {"err": message} or {"t": [test results on one RegExp object]}.
import fs from "fs";
import vm from "vm";
const str = (a) => { let s = ""; for (let k = 0; k < a.length; k += 4096) s += String.fromCharCode(...a.slice(k, k + 4096)); return s; };
const out = [];
for (const line of fs.readFileSync(process.argv[2], "utf8").split("\n")) {
    if (!line) continue;
    const c = JSON.parse(line);
    const src = str(c.s);
    let re;
    try { re = new RegExp(src, c.f); } catch (e) { out.push(JSON.stringify({ err: e.message })); continue; }
    const inputs = c.inputs.map(str);
    try { out.push(JSON.stringify({ t: vm.runInNewContext("inputs.map((i) => re.test(i))", { re, inputs }, { timeout: 1000 }) })); }
    catch (e) { out.push('{"timeout":true}'); }
}
fs.writeFileSync(1, out.join("\n") + "\n");
