// (coverage harness copy: also revives {"$undef": 1} as undefined, and keeps option key order)
// node run_code.mjs in.jsonl out.jsonl : lines {code, options}; runs Terser's minify_sync (module fallback).
import fs from "fs";
import { minify_sync } from "/tmp/work2/terser/main.js";
const [, , inp, outp] = process.argv;
const out = fs.createWriteStream(outp);
function revive(o) {
    if (Array.isArray(o)) return o.map(revive);
    if (o && typeof o === "object") {
        if (Object.keys(o).length === 1 && o.$re) return new RegExp(o.$re[0], o.$re[1]);
        if (Object.keys(o).length === 1 && o.$num) return Number(o.$num);
        if (Object.keys(o).length === 1 && o.$undef) return undefined;
        const r = {}; for (const k of Object.keys(o)) r[k] = revive(o[k]); return r;
    }
    return o;
}
for (const line of fs.readFileSync(inp, "utf8").split("\n")) {
    if (!line) continue;
    const c = JSON.parse(line);
    let rec = {};
    function run(options) { return minify_sync(c.code, revive(JSON.parse(JSON.stringify(options)))); }
    try {
        const r = run(c.options);
        if (r.error) throw r.error;
        rec.code = r.code;
    } catch (e) {
        try {
            const r = run({ ...c.options, module: true });
            if (r.error) throw r.error;
            rec.code = r.code; rec.module = true;
        } catch (e2) { rec.error = String(e2 && e2.message || e2); }
    }
    out.write(JSON.stringify(rec) + "\n");
}
out.end();
