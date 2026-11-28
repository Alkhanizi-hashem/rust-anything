import "./lib/transform.js";
import "./lib/mozilla-ast.js";
import { minify as real_minify } from "./lib/minify.js";
import { dumpv } from "./dump.mjs";
export async function minify(files, options, fs) {
  if (process.env.TERSER_RS_DUMP_OPTIONS && typeof files !== "string") {
    console.log("OPTIONS " + dumpv(options));
    console.log("FILES " + JSON.stringify(Object.keys(files)));
    process.exit(0);
  }
  return real_minify(files, options, fs);
}

export { minify_sync } from "./lib/minify.js";
export { run_cli as _run_cli } from "./lib/cli.js";

export async function _default_options() {
    const defs = {};

    Object.keys(infer_options({ 0: 0 })).forEach((component) => {
        const options = infer_options({
            [component]: {0: 0}
        });

        if (options) defs[component] = options;
    });
    return defs;
}

async function infer_options(options) {
    try {
        await minify("", options);
    } catch (error) {
        return error.defs;
    }
}
