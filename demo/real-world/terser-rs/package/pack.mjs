// node package/pack.mjs <out dir> <key>=<binary> [<key>=<binary> ...] [--addon <key>=<terser-rs.node> ...]
// Lays out the npm packages of terser-rs: `terser-rs` (the `terser` command, and `require("terser-rs")` with
// `minify` and `minify_sync`: index.js, index.d.ts) and one `terser-rs-<key>` per platform given, holding the
// `terser` binary and, with `--addon <key>=<file>`, the Node addon as `terser-rs.<key>.node` (the file
// `require("terser-rs")` loads). Then runs `npm pack` on each into <out dir>. Never publishes.
// Keys: darwin-arm64 darwin-x64 linux-x64-gnu linux-arm64-gnu win32-x64-msvc.
import { execFileSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const argv = process.argv.slice(2);
const addons = {};
const rest = [];
for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--addon") {
        const [key, file] = (argv[++i] || "").split("=");
        if (!key || !file) {
            console.error("--addon takes <key>=<file>");
            process.exit(2);
        }
        addons[key] = file;
    } else rest.push(argv[i]);
}
const [out, ...specs] = rest;
if (!out || specs.length === 0) {
    console.error("usage: node pack.mjs <out dir> <key>=<binary> ... [--addon <key>=<terser-rs.node> ...]");
    process.exit(2);
}
const platforms = {
    "darwin-arm64": { os: "darwin", cpu: "arm64" },
    "darwin-x64": { os: "darwin", cpu: "x64" },
    "linux-x64-gnu": { os: "linux", cpu: "x64", libc: "glibc" },
    "linux-arm64-gnu": { os: "linux", cpu: "arm64", libc: "glibc" },
    "win32-x64-msvc": { os: "win32", cpu: "x64" },
};
const version = process.env.TERSER_RS_VERSION || "0.1.0";
const license = "BSD-2-Clause";
const work = mkdtempSync(join(tmpdir(), "terser-rs-pack-"));
mkdirSync(resolve(out), { recursive: true });
const pack = (dir) => execFileSync("npm", ["pack", dir, "--pack-destination", resolve(out)], { stdio: ["ignore", "inherit", "inherit"] });
const optionalDependencies = {};
for (const spec of specs) {
    const [key, binary] = spec.split("=");
    const p = platforms[key];
    if (!p) throw new Error("unknown platform key " + key);
    const dir = join(work, "terser-rs-" + key);
    mkdirSync(join(dir, "bin"), { recursive: true });
    const exe = "terser" + (p.os === "win32" ? ".exe" : "");
    copyFileSync(binary, join(dir, "bin", exe));
    chmodSync(join(dir, "bin", exe), 0o755);
    if (addons[key]) copyFileSync(addons[key], join(dir, "terser-rs." + key + ".node"));
    const manifest = {
        name: "terser-rs-" + key,
        version,
        description: "The terser-rs binary" + (addons[key] ? " and Node addon" : "") + " for " + key,
        license,
        os: [p.os],
        cpu: [p.cpu],
        ...(p.libc ? { libc: [p.libc] } : {}),
        files: ["bin", "*.node"],
    };
    writeFileSync(join(dir, "package.json"), JSON.stringify(manifest, null, 2) + "\n");
    optionalDependencies["terser-rs-" + key] = version;
    pack(dir);
}
for (const key of Object.keys(addons)) {
    if (!specs.some((s) => s.startsWith(key + "="))) throw new Error("--addon " + key + " has no binary given for that key");
}
const main = join(work, "terser-rs");
mkdirSync(join(main, "bin"), { recursive: true });
copyFileSync(join(here, "bin", "terser.js"), join(main, "bin", "terser.js"));
copyFileSync(join(here, "index.js"), join(main, "index.js"));
copyFileSync(join(here, "index.d.ts"), join(main, "index.d.ts"));
chmodSync(join(main, "bin", "terser.js"), 0o755);
writeFileSync(join(main, "README.md"), readFileSync(join(here, "README.md"), "utf8"));
writeFileSync(
    join(main, "package.json"),
    JSON.stringify(
        {
            name: "terser-rs",
            version,
            description: "A Rust port of Terser 5.51.4: the same output, as a native binary (the `terser` command) and a Node addon (`minify`, `minify_sync`)",
            license,
            main: "index.js",
            types: "index.d.ts",
            bin: { terser: "bin/terser.js" },
            files: ["bin", "index.js", "index.d.ts", "README.md"],
            optionalDependencies,
            engines: { node: ">=12" },
        },
        null,
        2,
    ) + "\n",
);
pack(main);
