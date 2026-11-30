// Shared by corpus.mjs, mutate.mjs and snippets.mjs: runs acorn 8.15 (Node, from a Terser checkout) and the
// Rust port (`cargo build --release --example acorn_dump`) on the same cases and compares the trees and the
// errors (message, pos, loc, raisedAt). A case is {src, module, ecma, file, locations, ranges, preserveParens,
// allowReserved, allowHashBang, checkPrivateFields, allow...}; the tree is compared as JSON with sorted keys.
import { spawnSync } from "node:child_process";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
export const ROOT = process.env.TERSER_ROOT || "/tmp/work/terser";
export const BIN = process.env.ACORN_DUMP || path.join(here, "../../core/target/release/examples/acorn_dump");
export const acorn = createRequire(path.join(ROOT, "package.json"))("acorn");
const bigintAsNull = (k, v) => (typeof v === "bigint" ? null : v);

export function canon(v) {
    if (Array.isArray(v)) return v.map(canon);
    if (v && typeof v === "object") {
        const o = {};
        for (const k of Object.keys(v).sort()) o[k] = canon(v[k]);
        return o;
    }
    return v;
}

export function acornRun(c) {
    const opts = { ecmaVersion: c.ecma ?? 2024, locations: c.locations !== false, sourceType: c.module ? "module" : "script" };
    if (c.file) opts.sourceFile = c.file;
    for (const k of ["allowReserved", "allowHashBang", "checkPrivateFields"]) if (c[k] !== undefined) opts[k] = c[k];
    for (const k of ["ranges", "preserveParens", "allowReturnOutsideFunction", "allowImportExportEverywhere", "allowAwaitOutsideFunction", "allowSuperOutsideMethod"]) if (c[k]) opts[k] = true;
    try {
        return JSON.parse(JSON.stringify(acorn.parse(c.src, opts), bigintAsNull));
    } catch (e) {
        if (e instanceof SyntaxError && "pos" in e) return { error: { message: e.message, pos: e.pos, loc: { line: e.loc.line, column: e.loc.column }, raisedAt: e.raisedAt } };
        return { jsError: String(e && e.message).slice(0, 100) };
    }
}

export function rustRun(cases) {
    const input = cases.map((c) => JSON.stringify(c)).join("\n") + "\n";
    const r = spawnSync(BIN, [], { input, maxBuffer: 1 << 30, encoding: "utf8" });
    if (r.status !== 0) console.error("acorn_dump exit", r.status, String(r.stderr).slice(0, 500));
    const lines = r.stdout.split("\n");
    lines.pop();
    return lines.map((l) => JSON.parse(l));
}

export function compare(cases, { chunk = 100 } = {}) {
    let treeDiff = 0, errDiff = 0, ok = 0, bothErr = 0, bothTree = 0;
    const diffs = [];
    for (let i = 0; i < cases.length; i += chunk) {
        const part = cases.slice(i, i + chunk);
        const rs = rustRun(part);
        for (let j = 0; j < part.length; j++) {
            const a = acornRun(part[j]);
            const r = rs[j];
            if (JSON.stringify(canon(a)) === JSON.stringify(canon(r))) {
                ok++;
                if (a.error) bothErr++; else bothTree++;
                continue;
            }
            if (a.error || (r && r.error)) errDiff++; else treeDiff++;
            diffs.push({ c: part[j], a, r });
        }
    }
    return { total: cases.length, ok, bothErr, bothTree, treeDiff, errDiff, diffs };
}

export function report(res, show = 15) {
    console.log(JSON.stringify({ total: res.total, identical: res.ok, bothTree: res.bothTree, bothError: res.bothErr, treeDiff: res.treeDiff, errorDiff: res.errDiff }));
    for (const d of res.diffs.slice(0, show)) {
        console.log("DIFF", d.c.name || "", d.c.module ? "module" : "script", JSON.stringify(d.c).slice(0, 160));
        const sa = JSON.stringify(d.a), sr = JSON.stringify(d.r);
        if (d.a.error || d.r?.error || d.r?.panic || d.a.jsError) console.log(" acorn:", sa.slice(0, 300), "\n rust: ", sr.slice(0, 300));
        else {
            let i = 0;
            while (sa[i] === sr[i]) i++;
            console.log(" at", i, "\n acorn:", sa.slice(Math.max(0, i - 100), i + 150), "\n rust: ", sr.slice(Math.max(0, i - 100), i + 150));
        }
    }
}
