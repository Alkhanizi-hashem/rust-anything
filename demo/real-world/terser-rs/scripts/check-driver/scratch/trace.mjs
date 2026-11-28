import fs from "node:fs";
import { dumpv } from "./dump.mjs";
const file = process.env.TERSER_RS_TRACE_FILE;
let first = true;
function line(s) { if (!file) return; fs.appendFileSync(file, (first ? "" : "\n") + s); first = false; }
globalThis.__trace_dump = (defs, ret) => line(`defaults [${Object.keys(defs).join(",")}] => ${dumpv(ret)}`);
globalThis.__trace_merged = (options) => line(`merged => ${dumpv(options)}`);
