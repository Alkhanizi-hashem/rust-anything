# Pitfalls

Mistakes already made in this repository, each with the rule that prevents it. Add one in the
same change whenever a mistake is worth not repeating.

## Generated code and bridges

**A helper in `port.rs` became part of the bridged API.** Making `parse_options` `pub` exported it
through the bridge. Keep helpers private; only the unit's exports are `pub`.

**Wiring every napi function broke crates without `serde_json`.** `required_deps` must add each
crate the generated code uses. After changing codegen, bridge a unit with no JSON parameters and
build it.

**Generated helpers unused by a crate failed clippy.** Emit each helper only when the crate needs
it (as `JOINED_IN_RS` and `JOINED_OUT_RS` are), and run `gate` on a crate that uses none.

**Number formatting picked the wrong digit on ties.** A hand-written shortest-digits routine gave
`...813` where V8 gives `...812`. Take digits from `serde_json` (zmij), which rounds to the closest
value as V8 does, and test ties.

**Two front doors overwrote each other's binary.** With `CARGO_TARGET_DIR` set, every app built
into the same `target/`, so replays ran another app's binary. The front door now builds into its
own `rust/app/target`; run `cargo test` with the variable set after touching the build.

**Glue could not hand a single case back.** A wired unit that covers only part of the input (a
formatter with unported syntax) had no way to decline after reading stdin. Glue calls
`crate::original::run_with_stdin(args, input)` to pass the case and the bytes it already read;
`lift` refuses to finish while any glue still contains `original::`.

**A bridged function passed every case and crashed in the app.** Terser's `member(name, array)`
was recorded with JSON values and matched 3,985/3,985, but the app calls it with AST nodes
(circular objects), so `enable` made `rust-anything app replay` crash at the first compress run.
After `enable`, replay the app's own cases (`--only` the functions that pass), and keep a
function in the original when its callers pass objects the bridge cannot carry.

**`fixed()` returned `void 0` where Terser returns `null`.** A `VarDef`'s `fixed` closure returns
`node.value`, which is `null` once `let x = undefined` has been optimized; substituting `void 0` made
the compressor fold `len === 123` to `"PASS"` where Terser keeps it. A ported closure that can return
nothing returns `Option`, and every `Val`-level helper (`to_js_string`, `strict_eq`) must handle the
BigInt held in `Val::Any`.

**A fixture harness compared different inputs.** Terser's own `test/compress` runner compresses the
parsed AST of a block input, while the Rust side was given the printed text, so 55 cases looked like
compressor bugs. Give both sides the same text, and keep the AST-route output separate.

**A Rust process that compresses many inputs keeps what it leaked.** The scope graph (`Label.thedef`,
`SymbolDef.scope`) is `Rc` cycles, as in the JavaScript; a batch run reached 3 GB. Restart a batch
harness every few hundred inputs; the CLI exits after one.

**The reference checkout still had a switched-on unit.** After a one-off `enable` on Terser's
`lib/utils/index.js`, the clone every comparison used as the original ran six of its helpers through
Rust. Undo an experiment (`rust-anything disable`, or `git checkout` the file) as soon as it is over,
and check `git status` of the original before using it as the oracle.

**A fuzz run with fixed seeds said "0 mismatches" about a bug it could not reach.** `indexOf` and
`includes` on an empty array returned after converting `fromIndex`, where the spec returns before it
(`lastIndexOf` had the early return): `[].indexOf("-0", 1n, Infinity)` folded in Terser and not in the
port. Port a builtin in the order of the spec's steps, early returns included, and re-run every fuzz with
new seeds before quoting its result.

**Numbers were repeated from a report before they were re-run.** Quote a figure only after running its
script from the repository (`scripts/check-*`), and name what the original does that the port does not
(here: Terser throws on a BigInt in `+1n`, the port leaves it alone).

**Deep JSON stopped recording at 128 levels.** serde_json's recursion limit rejected Prettier's
doc trees. Case and input lines are read with `unbounded_depth` and the limit disabled, in the
harness and in generated `from_json`; a test reads a 200-deep line.

**`analyze` suggested a unit `bridge` refused.** It judged exports with its own copy of
`bridge`'s rules, which lacked the sibling `.d.ts`, alias resolution and the class-method check,
so a unit `bridge` keeps in JS went into `start_here`. Both now call `bridge::ts_functions` and
`bridge::class_reason`; a new rule for what crosses the bridge goes there, not into one command.
`profile` and `go` made the same mistake per function (a hot callback-taking export was "port
it"); they call `bridge::ts_functions` and `bridge::js_only_reason` too.

**`bridge` refused a Java unit over an overload it keeps in Java.** The duplicate-name check
listed every kept overload, so `pad(String)` and `pad(String, int)` were "defined twice".
The overloads of one name in one file are now one kept entry, also under `--keep`; other
kept functions that share a name still clash. `tests/overloads.rs` covers Java, Kotlin, C# and
Ruby.

**`profile` advised porting a function that was waiting.** A loop of `execSync("sleep 0.2")`
took 41% of a run and was "port it", and `go` picked it when it was the hottest; the same loop in
Rust still waits for every process. `profile` now counts the time under Node's blocking
`child_process` calls and Python's `subprocess` and `os.system` as waiting, lists it with the
command and the call, and `go` passes over a function that mostly waits (and stops when waiting
is most of the run). An asynchronous `spawn` or `exec` waits while the thread is idle, so it
makes nothing look hot and is not listed.

**`bridge` scaffolded a function as pure that read app state through another.** Each export was
judged by its own signature, so `instance()` stayed in Java for returning `Config` while
`getContinuationQuery`, which calls it, was bridged with a clean `String -> String`. Plugins now
list each export's calls, and `bridge::state_through_calls` keeps a caller of a function that hands
over a class object, in `bridge`, `analyze` and `profile` alike. A plugin with such a reason fills
`ExportedFn::calls` and builds the reason with `lang::uses_class`.

**A coverage build left its library where every loader reads it.** `gate`'s port coverage builds
the port instrumented, and `build` installs that library next to the normal one (`<lib>.node`,
`_native.abi3.so`): the next `diff` would have run the instrumented port, writing profile data
wherever the host's cwd was. `portcov::measure` builds in its own target folder and always runs
the normal `harness::build` afterwards, also when the measurement failed; `tests/port_coverage.rs`
compares the installed library's bytes before and after. `cargo llvm-cov report` reads
`<CARGO_TARGET_DIR>/llvm-cov-target` and needs `--release` for a release build, so the build runs
in that folder.

**A bridge found no functions in a module that exports a list.** `export { a, b as c }` was not
read. `ts/exports.rs` reads export lists; check `bridge` on a unit written that way.

**`analyze` and `bridge` read a Java repository as Python.** Bazel has a `pyproject.toml` at the root
and no root `pom.xml`, so detection chose Python (22 files) over Java (1,117); `bridge` had no `--lang`
and said "no unit". Pass `--lang java` to `analyze`, `bridge` and `go`, and check the first line of
the plan ("Rust migration plan: x (Java)").

**One nested `build.gradle` made `analyze` panic.** `unit_id` cut a file's path by the length of the
package folder, and the package was `third_party/.../buildscripts` while the file was elsewhere
(`start byte index 53 is out of bounds`). A file outside the package folder is a unit of the root.
`tests/bazel_shapes.rs` has the layout.

**`record` compiled the whole source tree for one 56-line unit.** Bazel's `Eval.java` uses Java 22
syntax, so a JDK 21 machine could not record `SpellChecker`. The Java harness now compiles the unit's
files with `-sourcepath` and falls back to the whole tree only when that fails.

**An `Iterable` parameter did not compile in the wrapper.** The generated encoder wrote `a.size()`
for every list type, and an `Iterable` has none. The wrapper copies it with
`RustAnythingWire.listOf` first.

**A CLI option added to `bridge` was missing from the MCP tool.** `bridge --lang` shipped without a `lang`
parameter in `mcp.rs`, and `tests/tools.rs` (`every_tool_parameter_has_a_cli_option_and_back`) failed only in a
full `cargo test`. After adding a CLI option, add the tool parameter, run `UPDATE_TOOLS_DOC=1 cargo test --test tools`,
and run the whole suite, not the tests of the file you touched. The Java app tests need
`env -u JAVA_TOOL_OPTIONS -u _JAVA_OPTIONS LC_ALL=C.UTF-8` in a container that sets a proxy banner (either variable prints
"Picked up ..." on stderr, which the replay compares) and no locale; `cargo test --no-fail-fast` runs every target.

**`analyze` skipped Bazel's whole main tree.** The Java walker skipped every folder named `build`, and
Bazel's code is in `com/google/devtools/build/...`: 1,117 of 5,889 files were read (74 units instead of 277), and
`lib/util`, `lib/vfs` and `lib/skyframe` were not in the plan. A folder named like a build output is skipped only
when no `src` folder is above it (Kotlin already did this). After `analyze` on a big repository, compare the file
count with `git ls-files '*.java' | wc -l`.

**A Java wrapper dropped the functions it kept.** `bridge` kept `joinLines` (overloaded) in Java and wrote a
replacement `StringUtilities` class with only the five ported methods, so Bazel's own test no longer compiled
against it. A class with kept functions is now the original file with the ported bodies replaced
(`lang::java::replace_bodies`); run the project's own test on the Rust-backed class, not only `diff`.

**The Rust-side compile could not see the repository's other classes.** A wrapper that is the original file
keeps its imports (`ShellEscaper` imports Bazel's `ThreadSafety`), and only the original side compiled with
the source path, so `diff` failed on a class it had recorded. Both sides use the source roots of the unit's
files; a unit that compiles in `record` must compile in `diff`.

**`gate`'s size check compared a port with its adapter.** `LexerDump` is 79 lines of Java in front of the 810-line
package-private `Lexer`, so the lexer port was "11.8x" its source and failed. The manifest's `counts_also` lists the
files the bridged one stands for (set by hand). Whenever the unit is an adapter, say what it wraps.

**AutoValue classes were not generated for files found on the source path.** javac runs annotation processors on the
files it is given, not on implicitly compiled ones (its warning: "Implicitly compiled files were not subject to
annotation processing"), so `FileOptions` needed `AutoValue_FileOptions` and the lazy compile failed. The harness
retries with the whole folder of each bridged file before the whole tree. The jars come from `CLASSPATH`.

**A corpus of real files did not reach the branches that matter.** All 3,265 Starlark files and their mutations
passed with a `>` where the lexer has `>=` (a file that ends in two operator characters) and with a doc-comment line
off by one; the hand-written set failed 150 and 16 cases. Break the port once against each recording, and keep the
small hand-written set next to the corpus.

**A dump that was enough to compare was not enough to feed a parser.** The lexer's errors came as one list at
the end, but Bazel's parser adds its own errors to the same list while it reads, so the order of the two kinds
changed; and a quote inside a string ended the string for the reader. Each error now carries the number of the call
that reported it, and the quote is written `\u0022`. When a recording is going to be read back by the code it
replaced, write it for that reader, and run the project's own tests on the swapped build.

**A speed claim was assumed and not measured.** A Rust lexer behind a text dump parsed 706 files in 214-416 ms where
Bazel's Java lexer took 50-54 ms (JNI per file, a dump to build and read back, a warmed-up JIT on the other side).
Time the swapped build once the tests pass, and say so when the port is slower.

**A mutation check passed for a branch no recorded case reached.** Raising the parser's five-error cap to six, and
folding `'a' + 'b'` only for minus, failed no case: no input had more than five parser errors, and the string
cases were all inside expressions the corpus did not combine. Each one-line break of the port is a test of the
recording; when one passes, add the input that reaches it (the cap now has repeated-error files) before trusting the count.

**An adapter's `int` argument was not an enum.** `ParserDump.parse(..., int mode)` treats every value but 0 and 1 as a type
expression, and `fuzz` generates any `int`; the port read only 2. Port the test the original makes (`mode == 1 ? a : b`),
not the values its author meant.

**Java's `Double.toString` is not the shortest digits.** It writes the closest two-digit decimal when one digit would
do, so the smallest subnormal prints `4.9E-324` where Rust and V8 print `5e-324`. It showed in an error message that
quotes a float token; port the printing a message uses, and test the subnormal end.

**Spelling-suggestion ties follow Java's `HashSet` order.** The resolver's "did you mean" takes the first of the equally
close names in the iteration order of a `HashSet` it builds, which is by hash bucket (`String.hashCode`, the table
doubled past three quarters full, put order within a bucket). A port that takes them in insertion order is right until two
names tie. Reproduce the order (`hash_iteration_order` in `resolver-rs`) and sweep the set size across the table sizes.

**A tie test used names the speller never suggests.** `suggest` only accepts a distance below `(length + 1) / 2`, so
two-letter names never get a suggestion and the first tie cases showed nothing, whatever the hash order. A mutation that
passes may mean the input never reaches the code; read one expected output before adding more of the same.

**Shared modules are included by path, so a change to one is a change to every crate that includes it.** `ast.rs`,
`lexer.rs`, `parser.rs` and `dump.rs` of `parser-rs` are included by `nodeprinter-rs` and `resolver-rs` with `#[path]`;
adding the identifier `uid` for the resolver changed all three. Rebuild, `diff` and `gate` every crate that includes a file
you edit, and re-record the one whose adapter changed.

**A dump of the type system hid what a mutation changed.** `TypesDump` printed `typeRepr` and the outer Java class, and
`list[list[int]]` reads the same whether the inner list is an lvalue or an rvalue, so breaking `toRvalue` to convert the element
passed 334,019 cases. A dump of a value that has types inside it prints the class of every part. Also: a private helper overload
taking the more specific interface (`show(Term)` next to `show(Object)`) won the overload resolution for every `StarlarkType`,
so the first re-record with the new dump looked unchanged; and `record` replays a cached original build, so delete
`.rust-anything/java-original` after editing an adapter.

**A shared module changed under three crates.** Giving the resolver port a field for the module's name table (`resolver.rs` is included by
`resolver-rs`, `program-rs` and `typecheck-rs`) and adding generic aliases to `types.rs` (included by `types-rs` and `typecheck-rs`) needed each
crate rebuilt and diffed, and `types-rs` re-recorded because its adapter changed too. Also: a release profile with `lto = true` takes minutes per
mutation of a port this size; mutate with LTO off (`lto = false`, `codegen-units = 16`, `opt-level = 1`) and put `Cargo.toml` back, and stop a mutation
script with SIGTERM handled, or the last mutation stays in the source.

**A compile error in an adapter showed up as 17 missing AutoValue classes.** `record` of `ParserWire` failed with `cannot find symbol AutoValue_Types_*`
from the last tier (the whole tree), while the real error was one wrong accessor name (`getKind` for `getFlowKind`) in the adapter, which an earlier tier had
reported and the last one hid among errors of its own. Compile the adapter and its folder by hand
(`javac -d /tmp/x -sourcepath src/main/java src/main/java/.../syntax/*.java`, with `--enable-preview` and the jars on `CLASSPATH`) and read the first error.

**A module a port cannot call became a table of answers.** `Resolver.Module.resolve` is Java code (Bazel's own module, or a test's), and the Rust resolver
cannot call back into Java, so the wire asks the module for every identifier name of the file first and sends the scope or the `Undefined` message and the candidates in the order
the module offers them (that order decides spelling-suggestion ties). Asking for names the resolver would not ask about is only safe while `resolve` has no side effects. Also: a
recording's own arguments are replaced by the harness's trap strings, so an argument the Java side ignores (here the answers) must still be accepted when it is not what the port
expects, or the case "throws" in Rust only.

**An option set through JSON meant something else.** The npm library passes options to the Rust addon as JSON text, and
`JSON.stringify` drops `{ compress: undefined }`: Terser then turns the compressor off (`defaults` keeps the key, the value is
falsy) while the addon saw no key and ran it with the defaults; `NaN`, `-0` and `Infinity` became `null` or `0` the same way. Encode
`undefined`, the special numbers, RegExp and Map as tagged one-key objects (`package/index.js`, `node/src/engine.rs`),
and refuse a function or a BigInt with a `TypeError` that names the option; compare `undefined` and absent in a test.

**An engine error came back as a syntax error.** `terser-core`'s parser reports `RangeError: Maximum call stack size exceeded`
as a parse error (message with the prefix, line 0) because the command line prints both the same way, so the library
threw `SyntaxError` with that text where Terser throws a `RangeError`. A real syntax error never has line 0; the addon turns
the prefixed ones into the error they name. Compare the error's `name` and `message`, not only that something was thrown.

**A library tested only with the inputs of its command line missed the call shapes.** `require("terser-rs")` took
`minify(code)`, `minify([a, b])`, `minify({name: code})`, no options, `null` options, a Map in `nameCache` and a lone
surrogate in a string, none of which `terser a.js` can send; `scripts/check-node-api.mjs` runs them against Terser, and
`package/test.mjs` replays the recorded answers on a machine without Terser. Lone surrogates travel as JSON escapes
(`\ud800`) both ways: a Rust `String` or a napi string would turn them into U+FFFD.

## Recording

**Capture code tripped the project's coverage threshold.** Code `record --from-tests` appends to
the original counted against Jest's limit. Wrap anything added to user files in
`/* c8 ignore start */` and `/* istanbul ignore next */`.

**A recording held a secret from the environment.** A recorded function that returns an
environment variable (`os.environ.get("API_TOKEN")`) put its value into `cases.jsonl`, the file
the workflow says to commit. `record` now fails and removes the file when it holds the value of
a variable whose name says secret (token, password, secret, credential, API key, private key,
8 characters or more); record with `env -u NAME`, or change the inputs.

**Two Python units would not link into one front door.** Each bridged crate defines
`PyInit__native`, and `rust/app` links units as rlibs, so the second unit made the release link
fail with `duplicate symbol`. The module sits behind the `python-module` feature and the front
door turns it off; after changing what a PyO3 crate defines at link time, wire two units into
one front door and build release (a glue that never calls its crate links, as the linker drops
it).

**A test command's output corrupted the MCP stream.** The child wrote to the server's stdout.
Send every child's stdout to stderr or a pipe, never to the MCP server's stdout.

**A project header shadowed the C library's.** ffmpeg ships `libavutil/time.h`, and with that
folder on the `-I` path, `#include <time.h>` in `parseutils.c` found it instead of the system's.
A header folder holding a file named like a C standard header goes on `-iquote`; check that a
C project's originals compile before reading anything into a failed `record`.

**A relative crate path pointed nowhere.** The compiler and cargo run in a scratch folder, so
`rust-anything build .` looked for `./Cargo.toml` there. The CLI makes crate paths absolute;
anything new that passes a path to a child process should take it absolute too.

**A test runner in watch mode never ends.** Run every outside program through `crate::process`,
which closes stdin and stops it at a time limit; `from_tests` also sets `CI=1`.

**Coverage listed one file three times.** Paths from import walking kept `..` segments. Compare
and print canonical paths.

**A CLI's recorded writes were invisible because the fixture already held them.** A CLI that
regenerates project files was recorded on a project it had just generated, so every case rewrote
files with the bytes they already had, and a front door that wrote nothing passed. Record such
CLIs from a fixture whose generated files are stale (overwrite them with a marker first), and
check that the `*.out` folders are not empty.

**A front door could not find the original through a symlinked `rust/`.** The generated
`original.rs` resolved the repository as `CARGO_MANIFEST_DIR/../..`, which is the link target's
parent. Builds by rust-anything now set `RUST_ANYTHING_REPO`; set it yourself when you build such
a front door with `cargo`.

**A server's recording carried state from its previous run.** json-server rewrites its database
on every POST, so the second recording run started from the first one's writes. Record servers
that write files with `--fresh <path>`, and `--pace` when they do work after answering.

**Mail cases timed out on macOS CI.** Python's `smtplib` looks up the machine's full host name
for its greeting, and on GitHub's macOS runners that lookup outlasted the 30-second case limit.
Test apps that send mail pass `local_hostname="localhost"`; an app under test that hangs the same
way needs it too, or a longer `--timeout`.

**Recorded case names were cut to 24 characters.** Hundreds of `--inputs` names shared a prefix
and collided. Given names keep 96 characters (`given_slug`); look at the case count after
recording against the number of input lines.

**A Java case failed on a JVM warning.** With many JVMs starting at once, one found its
`/tmp/hsperfdata_<user>/<pid>` file locked and printed `[warning][perf,memops] Cannot use file`
to stdout, so the replay's stdout differed. Java test apps run with `-XX:-UsePerfData`; an app
recorded on a busy machine needs it too.

**A broken port passed because its case was never recorded.** Recording drops a case whose
result JSON cannot hold (a PHP string that is not UTF-8). The only `html_entity_decode` input with
`&#39;` also decoded `&nbsp;` to a lone Latin-1 byte, so a port that wrongly decoded `&#39;` passed.
After writing inputs for a behavior, check that `cases.jsonl` holds them, and break the port once
to see `diff` fail.

**`fuzz` on an `any` parameter ran one round and stopped.** The generator draws a JSON-typed
parameter from nine fixed values, so the second round's cases were all seen and the loop
`break`ed on "nothing fresh", so a bug that needs a list of three items was out of reach. `fuzz` now also
mutates the recorded cases' arguments (`mutate.rs`), counts seeds up (`--seeds`, `--time`) and
prints the ones it used; an exhausted domain ends a `--time` run after 50 idle seeds, not on the
first. A new generator needs a test whose planted mismatch only its inputs reach.

**An oracle check blocked the unit's own recording.** Looking for `>>> rust-anything` blocks in
the original refused `record` of a unit that was switched on, though that run sets the unit's kill
switch and reads the original. `oracle::guard` takes the crate whose block the command already
neutralizes and skips it; `record --from-tests` runs the sources as they are, with no switch, so it
skips nothing. Another unit's block always counts.

**An instrumented build left a process chain that filled the pid table.** Under `cargo llvm-cov
show-env`'s `RUSTC_WRAPPER=cargo-llvm-cov`, a build that fails or is killed leaves
`cargo-llvm-cov rustc --print cfg` processes that each start the next (about 28,000, no command could
fork). Run a plain `cargo check` first, never retry a failing build in a loop, never run
`show-env`'s variables in the shell that runs `cargo llvm-cov report`; to stop a chain, SIGSTOP the
processes whose environment names your target dir, then SIGKILL.

**A falsy name from a name cache became the text `null`.** `{"vars":{"props":{"$a":null}}}` leaves
Terser's `mangled_name` falsy, so the printer keeps the plain name; converting every cache value with
`to_js_string` printed `var null=1`. A config value of the wrong type (`{"compress":1}`) also ran with
defaults where Terser throws. Test each option with a config of every JSON type, and port the order of
two errors, not only the errors.

**A `g` regexp option was tested as a fresh object each time.** `keep_fnames: /foo/g` keeps its `lastIndex`
between `test` calls, and one RegExp object serves the whole run (`compute_char_frequency`,
`mangle_names`, the compressor), so Terser keeps `foo`, mangles the next match and so on. The port built a new
`JsRegex` per step, then per call. A RegExp option is one object with state: key it by its `Rc`, keep that `Rc`
alive in the map, and test it with `scripts/check-compress/keep_regexp_cases.jsonl` (`diffbatch.py`) and
`terser -m keep_fnames=/foo/g`.

**`sources` held the text `undefined`, and a `root` was written as a string.** Terser puts an undefined
source (a token with no file, an index outside the input map's `sources`) into the generator as `undefined`:
`sources` gets `null`, and only the lookup in `sourcesContent` uses the key `"undefined"`. A `root=/r/` on the
command line is a RegExp in Terser's option parser, so `sourceRoot` is written `{}`, and `file`/`sourceRoot`
are any truthy value as given (`filename=5`). Keep these as JavaScript values, not strings, and compare a
map made with an input map and with odd option values, not only the plain case.

**A comparison script rewrote the strings it compared.** To make two map names equal, a script ran `sed` over
both outputs, and it also changed a corpus file that contains `.min.js.map` in its own code (two false
`CODE` differences). Give both sides the same `url=` and compare the files as they are.

**A node printed to a string kept its comments.** The compressor's `print_to_string()` (and the ESTree
`raw` of a directive) is `OutputStream()` with no options, a readonly stream that prints no comments; the port
passed the default options, so a `/*! ... */` before `"use strict"` came out inside `raw`. A `None` options
argument is a different stream from the default options; check it in anything that prints a node to text.

**A cleanup that walks the final tree misses what the printer empties.** The printer's `_destroy_ast` empties a
function's body and arguments once it is printed, so a walk of the toplevel afterwards finds none of the
symbols inside functions, and the scope graph's `Rc` cycles (symbol.scope, def.orig, label.thedef) stayed:
a 15 KB file leaked about 1 MB per run. Release the links of a function's contents before the printer
empties it, and register what the compressor can detach (scopes, labels, definitions) to cut their cycles
too. Test a leak by running `minify` in a loop and reading the resident size (`tests/leak.rs`), once per
construct: labels, closures and objects each leaked in a different way.

**A corpus run listed a failure that was Terser's own crash.** `RegExp.$1` with `unsafe` throws in Terser
(`global_objs.RegExp` is not there, `debug/src/browser.js`), so the port compressing the file showed up as
`EXIT 1/0`. Read the original's error before treating a difference as the port's bug, and record it in the
README as Terser's own failure.

**A stand-in judged by the code it printed hid every wrong location.** `-p acorn` first ran Terser's own parser and
an ESTree round trip: the code matched Node's on 1,383 files, and the `.map` file on about a third, because the
locations of a tree depend on which parser made it (Terser overwrites a parenthesised expression's start and end
with the parentheses). When a stand-in replaces a component, compare the output that depends on what it
cannot reproduce (the map, the error text and position), and port the component when that output is the point.

**Files joined after parsing are not files joined by the parser.** acorn's `program` option appends the second
file's statements to the first file's `Program` node and runs `adaptDirectivePrologue` over all of them against the
second file's text, and the node keeps the first file's `loc.source`. Concatenating the `body` arrays of two finished
trees gives neither; `acorn::parse_program` takes the previous `Program` as acorn does.

**`charCodeAt` past the end is NaN, not -1.** The port reads `-1` for NaN, and every comparison written for NaN
(`next2 < 48 || next2 > 57`, which is false for NaN, so `a?.` at the end of the input is `?` and `.`) is true for
-1. When a JavaScript condition tests a code unit that may be missing, port it with the missing case spelled out.

**A regular expression literal's `value` depends on the engine's Unicode data.** acorn validates `\p{Script=Hrkt}` with
its own tables and then calls `new RegExp`, which Node 22 refuses, so `value` is `null` there while the
`regex.pattern` is set. Terser reads only `regex`, but a differential test on the whole tree sees it: the port
compiles the literal with `js_regex` (an invalid pattern gives `null`) and knows the two script names V8 rejects.

## Numbers and claims

**Benchmarks taken while other builds ran were off by a wide margin.** Run `bench` on a quiet
machine, run it twice, and name the hardware and core count next to every published number.

**A slow server row was the network, not the code.** json-server's lifted binary served a large
list at 33 req/s while the same handler took 7 ms in process: no `TCP_NODELAY`, so the second
write of each response waited for a delayed ACK. Time the handler in process next to every HTTP
number; generated servers set `TCP_NODELAY`.

**Every number in the docs is measured.** Say what was run, on what, and the result, including the
slow cases (the single-call row is slower than JS on some units). No rounding up for a headline.

**Recorded CLI cases never saw a config file.** `app record` runs each case in an empty
directory, so Prettier's `.prettierrc`, `.editorconfig`, `package.json` `"prettier"` key and
`.gitignore`/`.prettierignore` never applied, and a front door that ignored them passed every
case; run from inside a project it formatted differently from Prettier. A CLI that reads files
around its input needs cases recorded with those files, or glue that sends such cases back.

**A replay reported the original, not the front door.** `app replay` without `--build` runs the
recorded command (the Node CLI), passes everything, and prints no fallback rate; `app wire
--no-check` replays nothing. Pass `--build <front door binary>` and read the fallback line.

**`gate` checked less than it seemed for a split port.** Its unwrap, panic and size checks read
`port.rs` only, and `size` counts the whole import closure (node_modules included). When the port
lives in a dependency crate, run clippy with `-D warnings` on that crate and grep it for
`unwrap`/`panic!` yourself, and do not quote the size ratio.

**A port followed the wrong path key.** Prettier's `path.match(...)` gives predicate *i* the node
*i* levels up and the key under which the level below sits. Port the semantics and test a
`needs-parens` case before reusing it.

**A port compiled its regexes on every call.** Prettier's `printNumber` is four regex replaces;
ported with `Regex::new` inside the function, an array of 100 numbers took 23 ms instead of 0.7.
Compile once (`OnceLock` or a thread-local cache), and look at the slowest cases of every bench,
not only the mean.

**A port read its AST through hashed maps.** Bridge crates turn on serde_json's
`preserve_order`, and Cargo unifies features across the binary, so every field lookup in a
`serde_json::Value` tree hashed the key. Reading oxc's ESTree into a small vector-backed value
type with interned keys made the printer about 1.7x faster. Profile before blaming the algorithm.

**A benchmark timed a stale binary.** `cargo build --example bench | tail -1 && run` took the
pipe's status from `tail`, so a missing example went unnoticed and the old binary skipped every
CSS file (`total_us 0`). Check the build's own exit status (`set -o pipefail`) and that the
timed run covered as many files as the list it was given.

**A filter hid real cases from a count.** The corpus checker skipped every name containing
`config-` to leave out the config cases, and four real files (`vitest.config.ts`, ...) went with
them. Match the exact prefix you mean, and check a group's total against the corpus.

**A harvester dropped whole rules.** ESLint's tests for no-unused-vars, prefer-const and
no-useless-assignment give their `RuleTester` a test-only plugin, and the script that turned
RuleTester cases into CLI runs skipped every case of a tester with plugins: 715 cases of three
of the most used rules were missing, and the rules showed "0 cases" instead of an error. Skip
only the cases that use what you cannot express, and check every unit's case count after
harvesting.

**A copy of a crate built into the same target folder replaced it.** A scratch copy of the port,
with the same package name and version, was built with the same `CARGO_TARGET_DIR`; cargo gave
both the same artifact name, and examples of the real crate linked the copy's library and
reported stale numbers. Give a copy its own package name or its own target folder.

**A grep hid the bug it was meant to show.** Filtering diffs with a pattern that drops comment-like
lines removed the one line that differed (`/* name */ value`). Write the expected and actual
output to files and diff them whole.

**An exhaustive check covered a different input set from the one the port builds.** The Prettier
doc printer was checked on every doc up to size 5, read from JSON through `from_value`, which
turns `align: ""` into a no-op as Prettier does. The YAML and Markdown printers build
`Align::Text("")` directly, and the printer indented for it. Enumerate the values the code really
passes (native `Doc` values), not a serialised form of them.

**Mutation jobs tested each other's binaries.** With `CARGO_TARGET_DIR` set, every
`cargo mutants -j N` job built into one target dir, so 401 of 693 logs ran a binary another job
had built. Run cargo-mutants with `CARGO_TARGET_DIR` unset, and check that every log under
`mutants.out/log` compiles the mutated crate.

**Recorded crash messages held Prettier's install path.** Prettier prints a stack trace when it
crashes, so cases recorded with one copy of Prettier fail when the front door falls back to
another. Record with the copy the front door's `ROOT` resolves to.

**Sorting cannot pair lines that are matched loosely.** An `unordered` output was compared by
sorting both sides as text and pairing the lines by position, while the lines were then matched
within `float_tolerance`: `10.0` sorts before `2.0`, so it met `2.0` instead of the
`9.999999999999999` it matched, and the weaker check failed output the ordered one accepted.
Sorting by value instead only moved the problem -- `[..]` and `2` against `2.0` then paired wrong,
because a loose match is not transitive and no order agrees with it. Pair the lines against each
other (identical ones first, then a search that gives a line up when another needs it), and keep
the sort for showing the diff.

**A demo's lockfile missed a dependency.** The Prettier front door gained `ignore` for config
resolution, but its `Cargo.lock` was not updated: the next plain build rewrote it, and a
`cargo build --locked`, as the release workflow runs, would have failed. After adding a dependency
to a demo crate, build it and keep the lockfile it writes.

**An installed CLI failed replays on paths it prints about itself.** ESLint's stack traces and
"There was a problem loading formatter" name the file ESLint was loaded from, so 93 recorded runs
differed once ESLint lived in an install prefix. Replay the original from the same install too:
a run that fails both ways is the path, not the port.

## Language plugins

**A tree-sitter supertype never appears in the tree.** `tree-sitter-kotlin-ng` lists
`class_member_declaration` as a child of `class_body`, but it is a hidden supertype: the tree
holds the concrete `function_declaration` directly. Filter on the concrete kind you parse, and
check a small fixture's S-expression before trusting `node-types.json` child lists.

**Kotlin's JVM owner is not the file name.** A top-level function compiles to a static method on
`<File>Kt` (`NativeLib.kt` → `NativeLibKt`); only `@JvmStatic` members of an `object` or
`companion object` live on the enclosing class. Emit prototypes in that Java shape, or the
generated JNI symbol and the reflection driver look for a class that does not exist.

**The generated Java runtime needs API 26, not API 21.** `RustAnythingError` resolves exception
constructors with plain reflection instead of `MethodHandle.invokeExact` (which Android only
supports from API 26), but the runtime also uses `java.util.Optional` and `java.util.function`
(API 24) and `ThreadLocal.withInitial` (API 26). `build --profile android` therefore rejects
`--api` below 26: a lower library would load but fail in the wrapper before reaching Rust.
Link with `-Wl,-z,max-page-size=16384 -Wl,-z,common-page-size=16384` for 64-bit ABIs, or Play
rejects the library on 16 KB devices.

**ART is not a desktop JVM, even when the bytecode is Java 8.** The generated driver uses
`Paths.get`, not `Path.of`, and reads/writes files with `Files.readAllBytes`/`Files.write`, not
Java 11's `Files.readString`/`writeString`: those methods throw `NoSuchMethodError` on Android even
at API 30. The driver is dexed with `d8 --min-api 26` and started with `app_process`.

**On-device recording needs Android SDK build-tools.** `d8` and a platform's `android.jar` come
from the SDK, which can live somewhere other than `ANDROID_HOME` (the variable often points at an
old SDK); the device scratch directory under `/data/local/tmp` is removed after every run.

**NDK discovery must ignore half-installed NDKs.** `--ndk` wins, then `ANDROID_NDK_HOME` /
`ANDROID_NDK_ROOT`, then the newest *complete* NDK under `ANDROID_HOME` / `ANDROID_SDK_ROOT`, then
the usual `~/Android/Sdk`, `~/Library/Android/sdk` and `~/Documents/Android/Sdk`. Completeness
means `toolchains/llvm/prebuilt/<host>/bin` exists: an interrupted `sdkmanager` download leaves a
newer directory with only `source.properties`, which must not shadow a working NDK. The linker is
the NDK's clang, so `cargo-ndk` is not needed, and cargo runs in the crate's directory so the
caller's `.cargo/config.toml` cannot leak into the generated crate.

**Two parsers for one manifest drifted apart.** `whole_app::declared()` re-read go.mod, pom.xml,
Gradle files, Gemfiles and requirements files with its own code, and five comment fixes landed
there while the plugins' `discover()` kept the bugs. Read a manifest in one place, the plugin's
`discover()`, and have every other consumer take `Package.deps` from it.

**A name join split one library in two.** `--whole-app` matched imported names (`yaml`) against
declared ones (`PyYAML`) as strings, so most libraries showed up twice. Join spellings by the crate
table row they resolve to (`CrateMatch::row`), not by the name or the `crates` text.

**A PowerShell binding error depended on the process.** The driver splatted recorded arguments
from a plain `@{}`, whose key order follows .NET's randomized string hashes, so a case with two bad
arguments failed on one parameter while recording and on the other while diffing. Splat from
`[ordered]@{}` in parameter order, and record twice to see the same `cases.jsonl`.

**`$x = if (...) { $array }` unrolled the array.** An `if`, `foreach` or `switch` statement used
as a value sends its output through the pipeline, so a one-item argument list became a scalar. In
generated PowerShell, assign inside each branch, and return arrays with `, $value`.

**`ConvertFrom-Json` turns strings into dates.** A string shaped like an ISO date comes back as
`[datetime]`, and the switch that stops it (`-DateKind String`) needs PowerShell 7.5, while 7.4 is
the current LTS. The first driver needed it; generated PowerShell now reads JSON with
`System.Text.Json.JsonDocument`, and `doctor` asks for 7.4.

**.NET casing is not Unicode casing.** `ToLowerInvariant` leaves `İ` alone, `OrdinalIgnoreCase`
never folds `ı` or `ſ` to ASCII, and `-replace '[a-z]'` (case-insensitive) matches `İ` on
macOS: a port that folded with Rust's `to_lowercase` failed every recorded case with `İ`, `ı` or `ſ`.
Record `REGEX_TRAPS` for every PowerShell string function and fold per character as .NET does.

**`-replace '[a-z]'` matching `İ` depended on the machine.** On macOS the
case-insensitive class matches `İ`; on GitHub's Ubuntu 26.04 runner it does not, as under .NET's
invariant globalization mode, so a port written against a macOS recording failed on Linux CI.
The original itself differs, so record on the machine the code runs on, and reproduce with
`DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1`.

## Repository

**A local path reached a committed manifest.** Demo manifests keep a placeholder `root`; check
`git diff --cached` for `/Users/` and `/home/` before committing (`scripts/check-secrets.sh`
does this in the pre-commit hook).

**A new translation was listed right after English.** Language lines list English, Türkçe,
Українська first, then the other existing languages in their order, then new ones at the end (see
CONTRIBUTING.md).

**The debug CLI overflowed its stack on Windows.** Unoptimized, `run`'s one `match` over every
command needs between 1.5 and 2 MB of stack, and Windows gives the main thread 1 MB, so every
`cargo run` and every CLI test crashed with `thread 'main' has overflowed its stack` before parsing
its arguments, while the release build and Linux (8 MB) were fine. `main` runs `run` on a thread
with an 8 MB stack, and the Windows CI job runs a few CLI tests to keep it that way.

**Two sessions edited one checkout.** When another agent is working in the repository, work in
a separate worktree and bring the change over when its files do not overlap.

**The Ruby tests failed on a clean macOS shell.** `/usr/bin/ruby` is Ruby 2.6, which rb-sys's
stable API does not support (`Stable API is needed but could not find a candidate`). A test that
builds a Ruby extension checks for Ruby 3 with `common::have_ruby_3()`, not `common::have("ruby")`,
and skips without it; to run those tests, put a current Ruby first on `PATH` (Homebrew's
`/opt/homebrew/opt/ruby/bin`) before `cargo test`.

**A test failed on Linux CI with "Text file busy".** It wrote a fake `nm` script and ran it while
other tests were starting processes; a child forked during the write still held the file open for
writing, so exec failed. Write a script that a test runs from a separate process (`cp` from a text
file) and never rewrite one that already ran.
