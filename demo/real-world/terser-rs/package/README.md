# terser-rs

The `terser` command-line minifier as a native binary: a port of [Terser](https://github.com/terser/terser)
5.51.4 to Rust, checked against Terser's own output (compress, mangle, output options, source maps,
SpiderMonkey trees). It needs no Node at run time; npm only picks the binary of your platform.

```sh
npm install terser-rs
npx terser input.js -c -m --source-map -o output.js
```

The command accepts the options of `terser`, writes the same code and `.map` files, and exits like it. It is
the command only: there is no `require("terser")`.

Not the same as Terser: `-p acorn` parses with Terser's own parser (acorn is not ported); TypeScript parsing is
off; an input source map in `sections` is refused. The list of what was compared, and the known differences, is in
the repository: `demo/real-world/terser-rs/README.md`.
