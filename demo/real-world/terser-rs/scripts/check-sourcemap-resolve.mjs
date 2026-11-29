// Writes core/tests/fixtures/resolve_uri.json: [sourceRoot, source, resolved] for what Terser's input
// map reader (`new SourceMapConsumer(map).sources`, @jridgewell/source-map) makes of a `sourceRoot` and a
// source, which covers resolve-uri as it is called.
// Usage: node scripts/check-sourcemap-resolve.mjs <terser checkout> > core/tests/fixtures/resolve_uri.json
import { join } from "node:path";
const { SourceMapConsumer } = await import(join(process.argv[2], "node_modules/@jridgewell/source-map/dist/source-map.mjs"));
function resolve(root, source) {
    return new SourceMapConsumer({ version: 3, sourceRoot: root, sources: [source], names: [], mappings: "" }).sources[0];
}
const parts = [
    "", "a.js", "./a.js", "../a.js", "../../a.js", "a/b.js", "a/../b.js", "a/./b.js", "a//b.js", "a/", "/a/b.js", "/",
    "//cdn.com/x.js", "http://h/p/q.js", "http://h:80/p?x#y", "https://u@h:8080/a/../b", "file:///a/b.js", "file://host/a",
    "file:a/b", "file:///c:/x/y", "file://c:/x", "C:/x", "a b.js", "é.js", "?q", "#f", ".", "..", "./", "../", "a/..",
    "a/../..", "x:y", "x://", "HTTP://H/A", "lib", "lib/", "/lib", "./lib/", "http://a.com:8080/x", "http://a.com", "http://a.com/",
];
const out = [];
for (const root of parts) for (const source of parts) {
    let expected;
    try { expected = resolve(root, source); } catch (e) { continue; }
    out.push([root, source, expected]);
}
process.stdout.write(JSON.stringify(out));
