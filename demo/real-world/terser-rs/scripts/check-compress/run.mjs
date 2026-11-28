// node run.mjs cases.jsonl out.jsonl : cases are {id, file, options}; runs Terser's minify_sync.
import fs from "fs";
import { minify_sync } from "/tmp/work2/terser/main.js";
const [, , cases, outp] = process.argv;
const out = fs.createWriteStream(outp);
for (const line of fs.readFileSync(cases, "utf8").split("\n")) {
    if (!line) continue;
    const c = JSON.parse(line);
    const code = fs.readFileSync(c.file, "utf8");
    function run(options) {
        const o = JSON.parse(JSON.stringify(options));
        for (const k of Object.keys(o.compress || {})) { if (o.compress[k] && o.compress[k].$re) o.compress[k] = new RegExp(...o.compress[k].$re); }
        return minify_sync(code, o);
    }
    let rec = { id: c.id };
    let r;
    try {
        r = run(c.options);
        if (r.error) throw r.error;
        rec.code = r.code; rec.module = false;
    } catch (e) {
        try {
            r = run({ ...c.options, module: true });
            if (r.error) throw r.error;
            rec.code = r.code; rec.module = true;
        } catch (e2) { rec.error = String(e2 && e2.message || e2); }
    }
    out.write(JSON.stringify(rec) + "\n");
}
out.end();
