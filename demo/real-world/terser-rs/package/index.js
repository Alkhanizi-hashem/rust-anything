// `require("terser-rs")`: Terser's `minify()` and `minify_sync()` on top of the native addon of this platform
// (the optional dependency `terser-rs-<key>`, file `terser-rs.<key>.node`). The addon takes and returns JSON text;
// this file encodes what JSON cannot hold, rebuilds Terser's `Error` objects and result, and says clearly what
// cannot be passed (a function, a BigInt). See README.md for the options that are not supported.
"use strict";

const keys = {
    "darwin arm64": "darwin-arm64",
    "darwin x64": "darwin-x64",
    "linux x64": "linux-x64-gnu",
    "linux arm64": "linux-arm64-gnu",
    "win32 x64": "win32-x64-msvc",
};

function loadAddon() {
    if (process.env.TERSER_RS_ADDON) return require(process.env.TERSER_RS_ADDON);
    const key = keys[process.platform + " " + process.arch];
    if (!key) throw new Error("terser-rs: no native addon for " + process.platform + " " + process.arch);
    try {
        return require("terser-rs-" + key + "/terser-rs." + key + ".node");
    } catch (e) {
        throw new Error(
            "terser-rs: could not load the addon of terser-rs-" + key + " (" + e.message + "); the package is an optional dependency, install without --no-optional",
        );
    }
}
const addon = loadAddon();

// Values JSON cannot carry travel as one-key objects with a `$$` key (core's `node/src/engine.rs` reads them).
function encode(value, path, stack) {
    switch (typeof value) {
        case "undefined":
            return { $$u: 1 };
        case "boolean":
        case "string":
            return value;
        case "number":
            return Number.isFinite(value) && !Object.is(value, -0) ? value : { $$n: Object.is(value, -0) ? "-0" : String(value) };
        case "bigint":
        case "symbol":
            throw new TypeError("terser-rs: option " + path + " cannot be passed as a " + typeof value);
        case "function":
            throw new TypeError("terser-rs: option " + path + " cannot be passed as a function");
    }
    if (value === null) return null;
    if (stack.includes(value)) throw new TypeError("terser-rs: option " + path + " is a circular structure");
    stack.push(value);
    try {
        if (value instanceof RegExp) return { $$re: [value.source, value.flags] };
        if (Array.isArray(value)) return value.map((x, i) => encode(x, path + "[" + i + "]", stack));
        if (value instanceof Map) {
            return { $$map: Array.from(value, ([k, v]) => {
                if (typeof k !== "string") throw new TypeError("terser-rs: option " + path + " is a Map with a key that is not a string");
                return [k, encode(v, path + "." + k, stack)];
            }) };
        }
        const out = {};
        let tagged = false;
        for (const k of Object.keys(value)) {
            if (k.startsWith("$$")) tagged = true;
            out[k] = encode(value[k], path ? path + "." + k : k, stack);
        }
        return tagged ? { $$o: out } : out;
    } finally {
        stack.pop();
    }
}

// What `minify()` takes as its first argument, as the object of file name to code that `lib/minify.js` walks.
function normalizeFiles(files, options) {
    const spidermonkey = options && typeof options === "object" && options.parse && options.parse.spidermonkey;
    if (spidermonkey && files !== null && typeof files === "object") {
        // `files = [files]` and the tree of each entry (the first one gets the others' statements appended)
        if (!Array.isArray(files)) return files;
        return files.reduce((top, tree) => {
            if (!top) return tree;
            top.body = top.body.concat(tree.body);
            return top;
        }, null);
    }
    if (typeof files === "string") return { 0: files };
    if (files === null || typeof files !== "object") return {};
    // an array's entries are the files "0", "1", ...; an object's own keys are the names
    const out = {};
    for (const k of Object.keys(files)) out[k] = files[k];
    return out;
}

function prepare(files, options) {
    const stack = [];
    return [JSON.stringify(encode(normalizeFiles(files, options), "files", stack)), JSON.stringify(encode(options, "", stack))];
}

class JS_Parse_Error extends Error {
    constructor(message, filename, line, col, pos) {
        super();
        this.name = "SyntaxError";
        this.message = message;
        this.filename = filename;
        this.line = line;
        this.col = col;
        this.pos = pos;
    }
}

class DefaultsError extends Error {
    constructor(msg, defs) {
        super();
        this.name = "DefaultsError";
        this.message = msg;
        this.defs = defs;
    }
}

const builtinErrors = { Error, TypeError, RangeError, SyntaxError, ReferenceError, EvalError, URIError };

function makeError(e) {
    if (e.kind === "syntax") return new JS_Parse_Error(e.message, e.filename, e.line, e.col, e.pos);
    if (e.name === "DefaultsError") return new DefaultsError(e.message, e.defs);
    const Ctor = builtinErrors[e.name];
    if (Ctor) return new Ctor(e.message);
    const err = new Error(e.message);
    err.name = e.name;
    return err;
}

function finish(text, options) {
    const r = JSON.parse(text);
    for (const w of r.warnings || []) console.warn(w);
    if (r.error) throw makeError(r.error);
    // Terser fills `nameCache.vars` and `.props` in place
    if (r.name_cache && options && typeof options.nameCache === "object" && options.nameCache) {
        Object.assign(options.nameCache, r.name_cache);
    }
    const result = {};
    if (r.code !== undefined) result.code = r.code;
    if (r.map !== undefined) result.map = r.map_object !== undefined ? r.map_object : r.map;
    if (r.ast !== undefined) result.ast = r.ast;
    if (r.timings !== undefined) result.timings = r.timings;
    return result;
}

function minify_sync(files, options) {
    const [f, o] = prepare(files, options);
    return finish(addon.minifySync(f, o), options);
}

async function minify(files, options) {
    const [f, o] = prepare(files, options);
    return finish(await addon.minifyAsync(f, o), options);
}

module.exports = { minify, minify_sync };
