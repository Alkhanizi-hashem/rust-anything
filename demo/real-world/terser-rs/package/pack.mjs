// node package/pack.mjs <out dir> <key>=<binary> [<key>=<binary> ...]
// Lays out the npm packages of the `terser` binary: `terser-rs` (a launcher, the `terser` command) and one
// `terser-rs-<key>` per platform given, then runs `npm pack` on each into <out dir>. Never publishes.
// Keys: darwin-arm64 darwin-x64 linux-x64-gnu linux-arm64-gnu win32-x64-msvc.
import { execFileSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const [out, ...specs] = process.argv.slice(2);
if (!out || specs.length === 0) {
    console.error("usage: node pack.mjs <out dir> <key>=<binary> ...");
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
    const manifest = {
        name: "terser-rs-" + key,
        version,
        description: "The terser-rs binary for " + key,
        license,
        os: [p.os],
        cpu: [p.cpu],
        ...(p.libc ? { libc: [p.libc] } : {}),
        files: ["bin"],
    };
    writeFileSync(join(dir, "package.json"), JSON.stringify(manifest, null, 2) + "\n");
    optionalDependencies["terser-rs-" + key] = version;
    pack(dir);
}
const main = join(work, "terser-rs");
mkdirSync(join(main, "bin"), { recursive: true });
copyFileSync(join(here, "bin", "terser.js"), join(main, "bin", "terser.js"));
chmodSync(join(main, "bin", "terser.js"), 0o755);
writeFileSync(join(main, "README.md"), readFileSync(join(here, "README.md"), "utf8"));
writeFileSync(
    join(main, "package.json"),
    JSON.stringify(
        {
            name: "terser-rs",
            version,
            description: "A Rust port of Terser 5.51.4: the same output, as one native binary (the `terser` command)",
            license,
            bin: { terser: "bin/terser.js" },
            files: ["bin", "README.md"],
            optionalDependencies,
            engines: { node: ">=12" },
        },
        null,
        2,
    ) + "\n",
);
pack(main);
