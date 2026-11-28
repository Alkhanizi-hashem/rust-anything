# terser-rs

A Rust front door for [Terser](https://github.com/terser/terser) (BSD-2-Clause) v5.51.4, commit
`bd270d0`. One unit is ported (`utils-rs`, below); the front door still runs the Node original for every
command (fallback 100%), because Terser's CLI is one JavaScript pipeline and the front door has no
Rust command yet. This folder holds what is needed to record the original's behavior and replay it
against a build.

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

## `utils-rs`: the first unit

`lib/utils/` bridged with napi-rs (`rust-anything bridge . lib/utils/ --force --keep ...`), keeping
in JavaScript what takes AST nodes, classes or callbacks (`defaults`, `make_node`, `MAP`,
`mergeSort`, `push_uniq`, `remove` and the rest). Six pure functions are ported in `src/port.rs`:
`regexp_is_safe`, `characters`, `member`, `regexp_source_fix`, `sort_regexp_flags`,
`string_template`.

- `diff`: 3,985/3,985 recorded cases match (385 from the first recording, 3,600 random strings over an alphabet
  of backslashes, line terminators, `\0`, braces, flag letters and non-BMP characters); breaking
  the backslash-run parity in `regexp_source_fix` makes `diff` fail, as it should. `gate` passes.
- **`member` is not switched on**: Terser calls it with AST nodes (circular objects), which cannot
  cross a JSON bridge. The recorded cases only held JSON values, so `diff` could not show this;
  replaying the 633 app cases with everything on crashed at `tighten-body.js:804`. `enable --only`
  switches on the four string functions, which is what the table below is about.
- `regexp_is_safe` is an arrow function constant, so `enable` leaves callers on the original.
- Replaying the app cases through `node lib/cli.js` (a small ESM entry instead of the bundle) with the
  unit on: 385/633 pass, the same 385 as with it off; the other 248 print stack traces that name
  `file://` paths and cannot match the bundle's. So the unit is correct where it can be compared, but
  those 248 do not check it.
- Terser calls these functions rarely (`characters` while `lib/parse.js` loads, `string_template`
  on two error paths); startup time with the unit on and off was the same, about 92 ms per run.
  `lib/utils/` was never where the time goes: the next units are `lib/parse.js` and `lib/compress/`.
- `string_template` reads `props[p]` for plain objects, the strings, arrays and numbers a caller
  could pass, and the `Object.prototype` names; array and string methods (`props = []`, key `map`)
  are not reproduced.
