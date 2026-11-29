// A long-lived worker that runs the ORIGINAL command line (`bin/terser`'s `run_cli`, from the same
// dist/bundle.min.js) once per request, in-process, so that cli_diff.py does not pay Node's start-up
// for every case. It replays what bin/terser does: a fresh commander `Command`, process.argv, the real
// fs in a scratch copy of the fixture folder, stubbed stdin / stdout / stderr / process.exit.
// Requests and responses are JSON lines. `-o ast` output carries SymbolDef ids from a process-wide
// counter, so cli_diff.py starts a new worker for each of those.
import fs from "node:fs";
import path from "node:path";
import os from "node:os";
import crypto from "node:crypto";
import readline from "node:readline";
import { createRequire } from "node:module";
import { EventEmitter } from "node:events";

const ROOT = process.env.TERSER_ROOT || "/tmp/work2/terser";
const require = createRequire(path.join(ROOT, "bin/terser"));
const { Command } = require("commander");
const packageJson = require(path.join(ROOT, "package.json"));
let run_cli;
if (process.env.ORIG_KIND === "scratch") {
    // the lib/ copy with the logging hooks (see make-scratch.sh): ESM, so imported
    const main = process.env.SCRATCH_MAIN;
    await import(path.join(path.dirname(main), "trace.mjs"));
    run_cli = (await import(main))._run_cli;
} else {
    run_cli = require(ROOT)._run_cli;
}

// bin/terser installs source-map-support, which formats `error.stack` headers as "Name: message"
try { require("source-map-support").install(); } catch (e) {}

class ExitSignal { constructor(code) { this.code = code; } }

const realExit = process.exit;
const stdoutWrite = process.stdout.write.bind(process.stdout);
const realStderr = process.stderr.write.bind(process.stderr);
let out, err;
process.stdout.write = (chunk, enc, cb) => { out.push(Buffer.from(chunk, typeof enc === "string" ? enc : undefined)); if (typeof enc === "function") enc(); else if (cb) cb(); return true; };
process.stderr.write = (chunk, enc, cb) => { err.push(Buffer.from(chunk, typeof enc === "string" ? enc : undefined)); if (typeof enc === "function") enc(); else if (cb) cb(); return true; };
// The first call is the exit; a `catch (ex)` of the program may swallow the signal and go on, as a
// process that is already gone cannot, so what is written after the first call is dropped.
let exitInfo = null;
process.exit = (code) => {
    const c = code === undefined ? (process.exitCode ?? 0) : code;
    if (!exitInfo) exitInfo = { code: c, out: out.length, err: err.length };
    throw new ExitSignal(c);
};

let stdinData = Buffer.alloc(0);
let stdinStream;
function newStdin() {
    const s = new EventEmitter();
    s.setEncoding = () => s;
    s.resume = () => {
        setImmediate(() => {
            const text = stdinData.toString("utf8");
            if (text.length) s.emit("data", text);
            s.emit("end");
        });
        return s;
    };
    return s;
}
Object.defineProperty(process, "stdin", { configurable: true, get() { return stdinStream; } });

function walk(dir, base, acc) {
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
        const p = path.join(dir, ent.name);
        const rel = path.relative(base, p);
        if (ent.isSymbolicLink()) acc[rel] = "link:" + fs.readlinkSync(p);
        else if (ent.isDirectory()) { acc[rel + "/"] = "dir"; walk(p, base, acc); }
        else if (ent.isFile()) acc[rel] = crypto.createHash("md5").update(fs.readFileSync(p)).digest("hex");
        else acc[rel] = "?";
    }
}

function applyFiles(dir, files) {
    for (const [name, spec] of files) {
        const p = path.join(dir, name);
        fs.mkdirSync(path.dirname(p), { recursive: true });
        if (spec.link !== undefined) { try { fs.symlinkSync(spec.link, p); } catch {} }
        else fs.writeFileSync(p, Buffer.from(spec.b64, "base64"));
    }
}

// an exit requested from a callback no `await` of ours waits for (a real process would just be gone)
let abortCase = null;
let wasAborted = false;
let currentArgs = null;
process.on("uncaughtException", (e) => {
    if (e instanceof ExitSignal && abortCase) { abortCase(); return; }
    realStderr("worker: uncaught exception in " + JSON.stringify(currentArgs) + ": " + (e && e.stack) + "\n");
});
async function runCase(req) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "ow-"));
    try {
        fs.cpSync(req.template, dir, { recursive: true, verbatimSymlinks: true });
        if (req.files) applyFiles(dir, req.files);
        const before = {}; walk(dir, dir, before);
        out = []; err = []; exitInfo = null; wasAborted = false;
        stdinData = Buffer.from(req.stdin_b64 || "", "base64");
        stdinStream = newStdin();
        process.chdir(path.join(dir, req.cwd || ""));
        process.exitCode = undefined;
        if (globalThis.__trace_reset) globalThis.__trace_reset();
        const savedEnv = {};
        for (const [k, v] of Object.entries(req.env || {})) { savedEnv[k] = process.env[k]; process.env[k] = v; }
        process.argv = [process.argv[0], path.join(ROOT, "bin/terser"), ...req.args];
        let code = 0;
        try {
            const program = new Command();
            const aborted = new Promise((resolve) => { abortCase = () => { wasAborted = true; resolve(); }; });
            currentArgs = req.args;
            await Promise.race([run_cli({ program, packageJson, fs, path }), aborted]);
            code = process.exitCode ?? 0;
        } catch (e) {
            if (e instanceof ExitSignal) code = e.code;
            else { console.error(e); code = 1; }
        }
        if (exitInfo) { code = exitInfo.code; out.length = exitInfo.out; err.length = exitInfo.err; }
        for (const [k, v] of Object.entries(savedEnv)) { if (v === undefined) delete process.env[k]; else process.env[k] = v; }
        process.chdir(os.tmpdir());
        const after = {}; walk(dir, dir, after);
        const changed = {};
        for (const [k, v] of Object.entries(after)) {
            if (before[k] === v) continue;
            const p = path.join(dir, k);
            let st; try { st = fs.lstatSync(p); } catch { st = null; }
            changed[k] = st && st.isFile() ? { b64: fs.readFileSync(p).toString("base64") } : { m: v };
        }
        return { aborted: wasAborted, code, out: Buffer.concat(out).toString("base64"), err: Buffer.concat(err).toString("base64"), changed };
    } finally {
        process.chdir(os.tmpdir());
        fs.rmSync(dir, { recursive: true, force: true });
    }
}

const rl = readline.createInterface({ input: process.stdin === undefined ? fs.createReadStream("/dev/stdin") : fs.createReadStream("/dev/stdin"), crlfDelay: Infinity });
let chain = Promise.resolve();
rl.on("line", (line) => {
    chain = chain.then(async () => {
        const req = JSON.parse(line);
        let res;
        try { res = await runCase(req); } catch (e) { res = { code: -1, out: "", err: Buffer.from("WORKER ERROR " + (e && e.stack)).toString("base64"), changed: {} }; }
        stdoutWrite(JSON.stringify(res) + "\n");
    });
});
rl.on("close", () => { chain.then(() => realExit(0)); });
