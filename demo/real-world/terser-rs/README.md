# terser-rs

A Rust port of [Terser](https://github.com/terser/terser) (BSD-2-Clause) 5.51.4, commit `bd270d0`:
`core/` is the crate `terser-core` with a `terser` binary that is a drop-in for `bin/terser`, written
module by module from `lib/*.js` (see `PORTING.md`). Every stage was checked against Terser itself in
Node before it was merged; the numbers below are what was run, on Linux x86-64 (4 cores), 2026-11-28.

| Stage (`lib/` file) | Checked against Terser | Result |
| --- | --- | --- |
| parser (`parse.js`, `unicode.js`) | 216 corpus files as script and module, 5,469 hand-written and 14,274 generated inputs under up to 8 option sets, mutation and truncation fuzzing (21,000 inputs), every code point for the identifier tests | identical trees, or the same error message, line, column and position |
| code generator (`output.js`) | 212,466 (input, option set) pairs: 51 option sets over the corpus, 3,694 tiny parenthesization and comment inputs, 259 hand-built trees | byte-identical |
| walker, transformer, scope, mangler, property mangler | 5,080 scope and mangle dumps, 6,600 walk/transform/clone dumps, 7,480 property-mangling dumps | identical, except 10 dumps lost by the JSON dump (fixed) |
| `size.js`, native-object tables | 1,010,460 node sizes, 150 table dumps, 318,000 builtin-call checks | identical |
| compressor (`compress/*.js`) | 2,606 of Terser's own `test/compress` fixtures (input and options, Rust vs Terser's output), the 216-file corpus under 17 compress option sets, 21 `-c` CLI combinations over the corpus, about 400,000 differential cases (Terser's `ufuzz` programs, random option sets, builtin calls with the `unsafe*` options) | identical; 32 inputs differ only because Terser itself crashes on a BigInt there and Rust leaves the expression alone |
| command line and `minify()` (`cli.js`, `minify.js`, commander 2.20) | 622 argument vectors, the 633 recorded cases, the corpus under about 50 flag combinations | identical stdout and exit code; stderr identical except Node's stack-frame lines |

Replay of the 633 recorded cases (`rust-anything app replay . --build core/target/release/terser`):
389 match exactly, and the other 244 differ only in the `    at ...` stack-frame lines Node prints for
an uncaught error (they name Node internals and the bundle's path, and cannot be reproduced).

Re-run on 2026-11-28 from this repository, against an unmodified Terser, with fresh fuzz seeds: the
17 compress option sets over the corpus, 2,607 of 2,607 fixtures (2,606 plus the regression found by
the fresh run), 39,000 + 19,500 + 15,864 + 60,000 + 18,000 new differential cases (`ufuzz` programs,
random options, builtin calls, wrapped fixtures: all identical, except 88 where only Terser throws on a
BigInt), the parser corpus, 74,291 case pairs and 6,000 + 2,000 fuzzed inputs, 212,466 printer pairs,
6,048 CLI runs, the 633 recorded cases (389 exact, 244 differing in stack-frame lines only), 622 argument
vectors (598 identical, 17 stop at unported stages, 7 are `--timings`), and every code point of
`unicode.js` (0 of 1,114,112 differ).

Line coverage of `core/src` (`cargo llvm-cov --release`, measured 2026-11-30 with the release profile's LTO off):
`cargo test` alone covers **90.10%** of 48,112 lines (4,763 missed; 88.38% of regions). That includes the new
code: `sourcemap.rs` 95.7%, `mozilla.rs` 86.3% and the acorn port 91-99% by file, while `cli.rs` (61%) and
`minify.rs` (54%) are mostly reached by the command-line harness, not by `cargo test`. The differential harnesses
reach more: six coverage passes (regexp engines, builtins and `Math`, scope and utilities, compressor, parser
and printer, command line) each measured the files they own against Terser in earlier sessions and reported
between about 95% and 99.5% line coverage of those files (`scripts/check-coverage/*`; their figures were not
re-measured). The command-line pass was re-run on 2026-11-30 with `scripts/check-coverage/covcli/run-all.sh`
(seed 424242, 5,000 fuzzed argument vectors, after the work of that day): of 29,522 argument vectors, config files and
option shapes, 29,497 give the same exit code, stdout, stderr and files as Node's Terser, 4 more are the `sections`
input maps the port refuses, and 21 differ: V8's stack depth (18, with the one under `--name-cache`: Node throws a
RangeError at a few thousand levels of nesting, the port has a 512 MB stack), a native assertion that aborts Node on
`"files":[-0]`, the option trace of `-d __proto__=1`, and `-m properties,nth_identifier=a`, where the comparison
harness keeps one Node process for many cases and `base54` (module state in Terser) carries over from the previous
case (a fresh `node bin/terser` prints the same as the port). `jsvalue.rs` (60,976 operations, 0 differ) was not
re-run. 100% is not claimed; what is left is listed in `scripts/check-coverage/*/`.

Speed and memory, `terser -c -m` on one file, best of 7 runs, two rounds (peak RSS from `wait4`), this machine (4
cores, Node 22.23.5, nothing else running), measured 2026-11-30:

| Input | Node | Rust | Peak RSS Node / Rust | Output |
| --- | --- | --- | --- | --- |
| moment.js (183 KB) | 0.39 / 0.40 s | 0.09 / 0.08 s | 109 / 39 MB | identical |
| lodash.js (546 KB) | 0.54 / 0.58 s | 0.14 / 0.18 s | 121 / 54 MB | identical |
| d3.js (595 KB) | 1.42 / 1.55 s | 0.47 / 0.52 s | 188 / 116 MB | identical |

That is about 3x to 5x faster than Node, which includes about 90 ms of its start-up. What changed since the
earlier table (1.4x to 2.7x): the class test of every node (`instanceof`) is a table lookup instead of a walk up the
class chain (that walk was 10% of the instructions), the maps of the scope analysis and the printer use FxHash
instead of SipHash, the release profile is `lto = "fat"` with one codegen unit, and the `terser` binary links
mimalloc (a default feature of the crate, `--no-default-features` turns it off: it costs about 16 MB of resident
memory). In callgrind, lodash went from 1,743 M to 1,146 M instructions before the allocator change. What is left is
mostly allocation (about 19% in malloc and free) and the dynamic property layer, which mirrors Terser's classes and
keeps the port line-for-line comparable. Nothing was measured on a Raspberry Pi.

For a Raspberry Pi 4 (or any aarch64 Linux), cross-compile a static binary with
`rustup target add aarch64-unknown-linux-musl` and
`RUSTFLAGS="-C linker=rust-lld -C link-self-contained=yes" cargo build --release --target aarch64-unknown-linux-musl --bin terser`
(5.1 MB). Run under `qemu-aarch64-static`, it produced byte-identical output to Node's Terser on
468 of 468 corpus runs (`-c -m`, `-m`, `-b`, `-c passes=2 -m --toplevel`): that checks correctness on
aarch64, not speed. `scripts/pi-bench.sh` measures time, peak RAM and output equality on the Pi itself.

Source maps (`--source-map`, the `sourceMap` option, an input map through `content`, `includeSources`,
`root`, `filename`, `url=inline`) are ported (`core/src/sourcemap.rs`, the printer's mapping hooks in
`output.rs`) and checked against Terser's own CLI, code and `.map` file byte for byte: 1,383 JavaScript files
(Terser's `node_modules` and `test/input`) under 4 option sets (`--source-map`; `-c -m`; `-b` with
`includeSources,url=inline`; `-c passes=2 -m --toplevel` with `root`/`filename`; the first three re-run on the final code), and each of them minified again
with its own map as `content` (a file and `content=inline`, plain and `-c -m`, 4 x 1,383 runs), plus 10 hand-made
input maps in 12 option combinations each (`sourceRoot` with `..`, `file:` and `//` sources, unsorted segments,
out-of-range sources and names); 0 differences. `cargo test` re-checks 41 of these command lines and 1,764 `sourceRoot`/source
resolutions. Not ported: an input map in `sections` or with sources, names or `sourcesContent` that are not
strings (refused after everything else has run).

SpiderMonkey trees (`-p spidermonkey`, `-o spidermonkey`, `format.spidermonkey`; `core/src/mozilla.rs`, a
port of `lib/mozilla-ast.js`) in both directions: `-o spidermonkey` prints the same JSON as Terser for 1,383
files under two option sets (plain and `-c -m`), and `-p spidermonkey` fed with acorn's tree of each file
writes the same code (the files acorn accepts, two option sets); `cargo test` re-checks 17 snippets
(78 runs). Terser 5.51.4's tokens have no end position, so `loc.end` is always `null` and `range` is never
written, and the port reproduces that. Terser throws `Cannot read properties of null (reading 'definition')`
for an anonymous `export default class {}` under `-m`; the port does not.

`-p acorn` (`core/src/acorn/`: a port of acorn 8.15.0's `dist/acorn.js`, function by function: the tokenizer and its
context stack, the parser, `toAssignable` and the `checkLVal*` family, scopes and labels, the regular expression
validator, every early error with acorn's message and position, ecmaVersion 3 to 17 and `latest`). The command parses
each file as `lib/cli.js` does (`ecmaVersion: 2024`, `locations: true`, `sourceFile`, `sourceType` from `--module` or
`-p acorn,module`, and `program`: the next file's statements are appended to the first file's `Program` node) and gives
the tree to `from_mozilla_ast`, so the code **and the `.map` file** are Node's. A syntax error prints acorn's message
with its position and file (`ERROR: Unexpected token (1:5) in a.js`; Node adds its stack frames after that line, the
port does not).

Checked against acorn in Node (22.23, acorn 8.15.0; `scripts/check-acorn/`; a tree is compared as JSON with sorted keys,
an error by `message`, `pos`, `loc` and `raisedAt`), 0 differences in trees and 0 in errors: 2,766 parses of the 1,383
files of Terser's `node_modules` and `test/input` (script and module: 2,680 trees, 86 errors); 9,534 parses of 4,767 files
of this machine's npm, ESLint and Node `lib` (8,976 trees, 558 errors); 76,552 mutants of those files (one token deleted,
duplicated, replaced or inserted, or the file cut there: 17,823 trees, 58,729 errors); and 162,246 runs of 3,696
hand-written snippets (every error message acorn raises, ASI, regular expression or division, patterns, classes,
modules, `using`, the identifier characters of every Unicode version, code units around the end of the input) under
every ecmaVersion, as script and module, and with `allowReserved`, `allowHashBang`, `checkPrivateFields`, `locations`,
`ranges`, `preserveParens` and the `allow*` options. The command line, `terser FILE -p acorn [-c -m] [--source-map
url=m.map] -o out.js` against `bin/terser` in Node, writes the same code and the same `.map` file, byte for byte, on 445
corpus files (1,720 runs: script and `--module`, plain, `-c -m`, `-b`, `-c passes=2 -m --toplevel`), and refuses the
same inputs with the same first line of stderr (60 more runs); on 162 sets of two or three files given together (324
runs: 289 identical, 35 refused alike); and on 400 files with one token broken (800 runs: 213 identical, 587 refused
alike). `cargo test` re-checks 3,732 snippets (21,022 digests of the tree or the error under up to 15 ecmaVersions, 97
trees and 490 errors in full) and 21 programs with the code and map `-p acorn` writes (84 runs), 8 tests in
`core/tests/acorn.rs` (`scripts/check-acorn-fixtures.mjs` writes the fixtures); ten one-line breaks of the port (a position
off by one, a flipped precedence test, a gate at the wrong ecmaVersion, the `NaN` that `charCodeAt` returns past the end)
are each caught by them.

What differs: Node stops at a nesting of a few thousand levels with `Maximum call stack size exceeded` (30,000 nested
arrays, 100,000 chained `+`) where the port, on the 512 MB stack of the `terser` binary, parses the input. The `value`
of a regular expression literal is `new RegExp(pattern, flags)` in acorn; the port sets it to `null` when its own engine
rejects the pattern and for the two script names Node 22's ICU refuses (`\p{Script=Hrkt}`, `Katakana_Or_Hiragana`), so
a pattern that V8 refuses for another reason and acorn accepts would differ (none found; Terser reads `regex.pattern`,
not `value`). Not ported: `onToken`, `onComment`, `onInsertedSemicolon`, `onTrailingComma`, `directSourceFile`,
`parseExpressionAt`, `tokenizer()` and `Parser.extend`. The identifier tables are acorn's own
(`scripts/gen-acorn-tables.mjs`), not `unicode.rs`'s: acorn 8.15's Unicode is older than the 17.0 of Node's ICU 78, and
`\p{ID_Start}` and `\p{ID_Continue}` there disagree with acorn on 4,647 and 4,699 characters.

TypeScript parsing (an experimental option that is off) is not ported. Known differences: Terser crashes on
some BigInt expressions where Rust keeps them, and on `RegExp.$1` with `unsafe` (`Cannot read properties of
undefined (reading '$1')`, as in `debug/src/browser.js`), which the port compresses. `Math.pow` matched V8 bit for bit on 1,350,000 random and
special cases (`scripts/check-coverage/covbi/mathgen.mjs`, Node 22, V8 12.4, Linux; the older "1 ulp in 1.7%"
figure no longer holds). Probes of the folds this list used to name (`localeCompare`, `normalize`,
`matchAll`, `exec`, look-behind, named groups, `\\p{..}`, the `v` flag) give the same output as Node's with
`unsafe`: Terser folds none of them except `localeCompare`'s ASCII cases and `String.prototype.match`, whose
results now carry `index`, `input` and `groups` here too (`"abc".match(/b/).index` folded in Node and not in
the port). Rust compresses left-leaning
chains deeper than Node accepts. The scope graph is made of `Rc` cycles, which the JavaScript leaves to its
garbage collector: `minify` now takes it apart once the code is printed (also what the compressor dropped),
so a process that minifies many inputs stays flat (`cargo test` runs 18 inputs of 80 KB and allows 20 MB of
growth; before, one 15 KB file cost about 1 MB per run). The command line skips that cleanup, it exits.

As an npm package: `package/pack.mjs` lays out `terser-rs` (the `terser` command, and `require("terser-rs")` with
`minify` and `minify_sync`, `index.js` and `index.d.ts`) and one `terser-rs-<platform>` package per platform, holding the
binary and the Node addon `terser-rs.<platform>.node`; `.github/workflows/terser-rs-npm.yml` is set to build the five platforms,
run `package/test.mjs` on each addon and pack them (never publishes; it was not run here). The Linux x64 packages were installed into a clean
project here, `npx terser a.js -c -m --source-map url=inline` ran, and so did `require("terser-rs").minify_sync` and
`package/test.mjs --installed`; the other platforms were not built or run.

The library (`node/`, crate `terser-rs-node`: a napi-rs addon over `terser-core`, which it does not change). The wrapper
(`package/index.js`) sends the input and the options to the addon as JSON text (`undefined`, `NaN`, `-0`, `Infinity`,
RegExp and Map as tagged objects), the addon runs `minify` on a thread with a 512 MB stack (`minify` on the libuv pool, so
it does not block the event loop; `minify_sync` waits) and answers with JSON text; the wrapper rebuilds Terser's result and its
`Error` objects (`JS_Parse_Error` with `filename`, `line`, `col`, `pos`, `DefaultsError` with `defs`, `TypeError`,
`RangeError`). `nameCache` is filled in place, as in Terser, and `console.warn("inline source map not found")` is called.
Compared with `require("terser")` in Node 22.23.5 (`scripts/check-node-api.mjs`, 2026-11-30, Linux x86-64, Terser dist
bundle 5.51.4, the 1,383 files of `/tmp/sm/list.txt`: Terser's `node_modules` and `test/input`): 16,751 comparisons of `code`, `map` (text or object, key order included), the result's keys,
and the error's class, `name`, `message`, `filename`, `line`, `col`, `pos`, the warnings and the `nameCache` after the call, **0
differ**: the 1,383 files under 10 option sets (13,830 runs: `{}`, `{compress:true, mangle:true}`, `{compress:{passes:2},
mangle:{toplevel:true}, toplevel:true}`, `{format:{beautify:true}}`, `{sourceMap:{url:"inline"}}`, `{sourceMap:{filename:"o.js",
includeSources:true, asObject:true}}`, `{ecma:2015, module:true}`, and three with RegExp and `undefined` options, `keep_fnames`,
`comments`, property mangling, `global_defs`), 2,766 mutated copies (a deletion, duplication, truncation, insertion or
replacement; 1,534 of them throw in Terser, and in the port the same error), 154 hand-written calls (a string, an array or an object of
files, no, `null` and `true` options, lone surrogates, name caches including a Map, input maps, `spidermonkey` in and out,
`wrap`, bad options, deep nesting) and one batch of six calls at once; 13,215 with `minify` and 3,535 with `minify_sync`;
11 files fail in Terser itself under every set and fail identically. A second run with other seeds (`default` and
`-c -m`, 6 mutants per file, seed 77: 11,215 comparisons) has 1 difference, the generator-shorthand crash below. The 16
refusals (functions, BigInt, `format.ast`, a map in `sections`, a circular option) are checked to throw the message that
names the option.
`package/test.mjs` replays 287 recorded results from `package/fixtures/node-api.jsonl` (148 KB,
`scripts/check-node-api-fixtures.mjs`) without Terser: code, map (text or object), the keys of the result, error class,
name, message, `filename`, `line`, `col`, `pos`, warnings and the `nameCache`; it is run by the workflow on each platform and
against the installed packages.

Not supported by the library, each a `TypeError` that names the option (`terser-rs: option format.comments cannot be passed
as a function`) where it is a function: `format.comments` and `compress.pure_funcs` as functions, `mangle.nth_identifier`
and `mangle.properties.nth_identifier` (objects with functions), a BigInt option, `format.ast` (the tree stays in Rust; use
`format.spidermonkey` for an ESTree, or `parse.spidermonkey` to give one). Not in the result: `decoded_map`. A source map in
`sections` as `sourceMap.content`, or one with sources, names or `sourcesContent` that are not strings, throws
`source maps are not supported by terser-rs`. The `_fs_module` argument and `TERSER_DEBUG_DIR` are not there, and a RegExp
option is rebuilt from `source` and `flags` (its `lastIndex` is not read from the object). Known difference found by the
mutants: Terser throws `TypeError: Cannot read properties of null (reading 'toString')` when it prints a generator shorthand
without a body (`x = {c, *d}`, a mutated ESLint file), where the port prints `x={c:c,null:null}`.

```sh
cd core && cargo build --release           # core/target/release/terser
cargo test --release                       # 129 unit tests, the 2,606 fixtures, the scope fixtures
sh ../scripts/setup.sh /tmp/work           # the Node original and its recorded inputs, see below
cd ../node && cargo build --release        # the addon: target/release/libterser_rs_node.so (.dylib, terser_rs_node.dll)
cp target/release/libterser_rs_node.so /tmp/terser-rs.node
node ../package/test.mjs --addon /tmp/terser-rs.node                   # the recorded Node API results, no Terser needed
node ../scripts/check-node-api.mjs /tmp/work/terser list.txt /tmp/terser-rs.node   # against Terser, a file per line
node ../package/pack.mjs /tmp/tarballs linux-x64-gnu=../core/target/release/terser --addon linux-x64-gnu=/tmp/terser-rs.node
```

The original is not copied here. `scripts/check-*` hold the comparison scripts for each stage and
`PORTING.md` the conventions the modules were written under.

## The earlier front door and `utils-rs`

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
