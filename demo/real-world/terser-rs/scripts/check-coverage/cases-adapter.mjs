// The inputs of check-parse/cases*.mjs under the option sets compare-cases.mjs gives them (same selection by index),
// in the [src, options] form of run-parse.mjs, so that they can be run in chunks: CASES=<file> node run-parse.mjs cases-adapter.mjs
import { pathToFileURL } from "node:url";
import path from "node:path";
const here = path.dirname(new URL(import.meta.url).pathname);
const file = path.resolve(here, "../check-parse", process.env.CASES || "cases.mjs");
const cases = (await import(pathToFileURL(file).href)).default;
const sets = [
  [{}, () => true],
  [{ module: true }, () => true],
  [{ strict: true }, (i) => i % 3 === 0],
  [{ bare_returns: true }, (i) => i % 3 === 1],
  [{ html5_comments: false }, (i) => i % 4 === 0],
  [{ shebang: false }, (i) => i % 7 === 0],
  [{ expression: true }, (i) => i % 2 === 0],
  [{ module: true, strict: true, bare_returns: true }, (i) => i % 5 === 0],
];
export default cases.map((src, i) => [src, sets.filter(([, sel]) => sel(i)).map(([o]) => o)]);
