import { P } from "./common.mjs";
import fs from "node:fs";
const t = fs.readFileSync("/tmp/work/corpus/snip/snip-importexp.js", "utf8");
try { P.parse(t, { module: true }); console.log("ok") } catch (e) { console.log(e.message) }
