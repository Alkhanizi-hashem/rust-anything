// node make-e2e-fixtures.mjs SEED N OUT.jsonl : N programs from gen-e2e.mjs with what Terser's own Compressor
// prints for them (the way test/compress.js runs a case: parse, figure_out_scope, Compressor with only the
// options given when "defaults" is false), in the layout of core/tests/fixtures/compress_cases.jsonl.
import fs from "fs";
import { execFileSync } from "child_process";
import { parse } from "/tmp/work2/terser/lib/parse.js";
import { OutputStream } from "/tmp/work2/terser/lib/output.js";
import { Compressor } from "/tmp/work2/terser/lib/compress/index.js";
import "/tmp/work2/terser/main.js";
const [seed, n, outFile] = [process.argv[2] ?? "1", process.argv[3] ?? "300", process.argv[4] ?? "regex_cases.jsonl"];
const here = new URL(".", import.meta.url).pathname;
execFileSync("node", [here + "gen-e2e.mjs", seed, n, outFile + ".tmp"], { stdio: "inherit" });
// the options of a minify call, as the Compressor's own (defaults off, the options a case needs on)
const ON = { evaluate: true, unsafe: true, reduce_vars: true, collapse_vars: true, toplevel: true };
const out = [];
let k = 0;
for (const line of fs.readFileSync(outFile + ".tmp", "utf8").split("\n")) {
    if (!line) continue;
    const c = JSON.parse(line);
    const options = { ...ON, ...c.options.compress, defaults: false };
    delete options.passes_default;
    let expect;
    try {
        const top = parse(c.code);
        top.figure_out_scope({});
        const cmp = new Compressor(JSON.parse(JSON.stringify(options)), { false_by_default: true });
        const o = cmp.compress(top);
        o.figure_out_scope({});
        const s = OutputStream({});
        o.print(s);
        expect = s.get();
    } catch (e) { continue; }
    out.push(JSON.stringify({ file: "regex.js", name: `e2e_${k++}`, input: c.code, options, format: {}, expect }));
}
fs.writeFileSync(outFile, out.join("\n") + "\n");
fs.unlinkSync(outFile + ".tmp");
console.error("fixtures", out.length);
