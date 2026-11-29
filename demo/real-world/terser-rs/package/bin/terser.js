#!/usr/bin/env node
// `terser` for npm: runs the native binary of this platform (the optional dependency `terser-rs-<key>`),
// which is a port of Terser 5.51.4 and needs no Node. Arguments, stdin, stdout and the exit code pass through.
"use strict";
const { spawnSync } = require("node:child_process");
const keys = {
    "darwin arm64": "darwin-arm64",
    "darwin x64": "darwin-x64",
    "linux x64": "linux-x64-gnu",
    "linux arm64": "linux-arm64-gnu",
    "win32 x64": "win32-x64-msvc",
};
const key = keys[process.platform + " " + process.arch];
let exe;
try {
    if (!key) throw new Error("no binary for " + process.platform + " " + process.arch);
    exe = require.resolve("terser-rs-" + key + "/bin/terser" + (process.platform === "win32" ? ".exe" : ""));
} catch (e) {
    console.error("terser-rs: " + e.message + " (the package terser-rs-" + (key || "<platform>") + " is an optional dependency; install without --no-optional)");
    process.exit(1);
}
const r = spawnSync(exe, process.argv.slice(2), { stdio: "inherit" });
if (r.error) {
    console.error("terser-rs: " + r.error.message);
    process.exit(1);
}
process.exit(r.status === null ? 1 : r.status);
