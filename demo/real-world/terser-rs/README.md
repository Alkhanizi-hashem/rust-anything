# terser-rs

A Rust front door for [Terser](https://github.com/terser/terser) (BSD-2-Clause) v5.51.4, commit
`bd270d0`. **Nothing is ported yet**: every case still runs the Node original (fallback 100%).
This folder holds what is needed to record the original's behavior and replay it against a build.

- `app/`: the front door `rust-anything app front-door` generated (a `terser` binary that hands
  every command to `node bin/terser`). Wire a unit with `rust-anything app wire . <unit> --command terser`.
- `scripts/gen-inputs.mjs`: writes `inputs.jsonl`, 325 cases: 160 real JS files from Terser's own
  `node_modules` (under 40 KB, one option set each), 150 snippets of modern syntax across five
  option sets, and 15 command-line cases (`--help`, bad options, source maps, property mangling).
- `scripts/setup.sh <work dir>`: clones the tag, builds `dist/bundle.min.js` (`bin/terser` needs it),
  generates the inputs and links `app/` as `rust/app`.

```sh
sh scripts/setup.sh /tmp/work && cd /tmp/work/terser
rust-anything app record . --inputs ../inputs.jsonl --name terser -- node bin/terser
rust-anything app replay .                                   # the original: 633/633
(cd rust/app && RUST_ANYTHING_REPO=$PWD/../.. cargo build --release)
rust-anything app replay . --build rust/app/target/release/terser
```

Last run (Linux x86-64): 633 cases (8 from the docs, 325 from the inputs, 300 traps); the original
passes 633/633, the front door 633/633 with 100% fallback. `--timings` is left out because it
prints elapsed times, which never match between two runs. The cases (8.5 MB) are not kept here;
the order to port in is `rust-anything analyze .`: `lib/utils/`, `main.js`, then `lib/`, then `lib/compress/`.
