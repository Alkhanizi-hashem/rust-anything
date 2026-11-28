#!/bin/sh
# one.sh '<js source>' '<options json>' : prints Terser's output and the port's output
set -e
d=$(mktemp -d)
printf '%s' "$1" > $d/in.js
cat > $d/run.mjs <<'JS'
import fs from "node:fs"; import path from "node:path"; import { pathToFileURL } from "node:url";
process.env.RUST_ANYTHING_UNIT_UTILS = "original";
const here = process.argv[2], root = "/tmp/work2/terser";
const { A, P } = await (await import(pathToFileURL(path.join(here, "dump-ids.mjs")).href)).load(root);
const { dumper } = await import(pathToFileURL(path.join(here, "dump-ids.mjs")).href);
await import(pathToFileURL(root + "/lib/output.js").href); await import(pathToFileURL(root + "/lib/scope.js").href);
const text = fs.readFileSync(process.argv[3], "utf8"); const o = JSON.parse(process.argv[4]);
if (o.comments && typeof o.comments === "object") o.comments = new RegExp(o.comments.$regex[0], o.comments.$regex[1]);
const parse = () => { try { return P.parse(text, { module: false }); } catch { return P.parse(text, { module: true }); } };
fs.writeFileSync(process.argv[3] + ".ast", JSON.stringify(dumper(A).node(parse())));
fs.writeFileSync(process.argv[3] + ".expected", parse().print_to_string(o));
JS
node $d/run.mjs "$(dirname $0)" $d/in.js "${2:-{\}}"
echo "${2:-{\}}" > $d/opts.json
/tmp/agents/output/core/target/release/examples/print_ast $d/in.js.ast $d/opts.json > $d/actual || true
echo "--- expected"; cat $d/in.js.expected; echo; echo "--- actual"; cat $d/actual; echo
cmp $d/in.js.expected $d/actual && echo SAME
