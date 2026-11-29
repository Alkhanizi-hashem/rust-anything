// node mkfixtures.mjs in.jsonl out.jsonl: each line {input, options, mangle?, parse?, format?}; adds `jsout` or `jserror`
// computed the way test/compress.js does (new Compressor(options, {false_by_default}).compress(parse(input))), for
// comparing with examples/fixture_run (the Rust `compress_with` route, which `minify` does not take).
import fs from "fs";
import { parse } from "/tmp/work2/terser/lib/parse.js";
import { OutputStream } from "/tmp/work2/terser/lib/output.js";
import { Compressor } from "/tmp/work2/terser/lib/compress/index.js";
import { defaults } from "/tmp/work2/terser/lib/utils/index.js";
import "/tmp/work2/terser/main.js";
function revive(o) {
    if (Array.isArray(o)) return o.map(revive);
    if (o && typeof o === "object") {
        if (Object.keys(o).length === 1 && o.$re) return new RegExp(o.$re[0], o.$re[1]);
        if (Object.keys(o).length === 1 && o.$num) return Number(o.$num);
        const r = {}; for (const k of Object.keys(o)) r[k] = revive(o[k]); return r;
    }
    return o;
}
const [, , inp, outp] = process.argv;
const out = fs.createWriteStream(outp);
for (const line of fs.readFileSync(inp, "utf8").split("\n")) {
    if (!line) continue;
    const c = JSON.parse(line);
    try {
        const test_options = revive(c.options);
        const test_mangle = revive(c.mangle);
        const input = parse(c.input, revive(c.parse));
        input.figure_out_scope(test_mangle);
        const options = defaults(test_options, {});
        const cmp = new Compressor(options, { false_by_default: options.defaults === undefined ? true : !options.defaults, mangle_options: test_mangle });
        const output = cmp.compress(input);
        output.figure_out_scope(test_mangle);
        if (test_mangle) { output.compute_char_frequency(test_mangle); output.mangle_names(test_mangle); }
        const stream = OutputStream(revive(c.format) || {});
        output.print(stream);
        c.jsout = stream.get();
    } catch (e) { c.jserror = (e && e.name ? e.name : "Error") + ": " + String(e && e.message || e); }
    out.write(JSON.stringify(c) + "\n");
}
out.end();
