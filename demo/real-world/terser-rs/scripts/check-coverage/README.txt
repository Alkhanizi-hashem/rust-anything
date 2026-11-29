Differential tests of the two regular expression engines of the port (core/src/js_regex.rs, used by the
`unsafe` evaluator, and core/src/jsregex.rs, used by `comments: /re/`, `keep_fnames` and
`mangle.properties.regex`) against V8 (Node) and against Terser. Every script takes a seed (printed, so a
failure can be replayed) and writes its work files to $WORK (default /tmp/agents/covre/work). The
binaries are cargo examples: build them with `cargo build --release --examples` in demo/real-world/terser-rs/core
and pass their folder as the last argument where a script takes one (default: target-fast under /tmp/agents/covre).

regex/    js_regex against `RegExp.prototype.exec` in Node
  lib.mjs          the random pattern generator (and the hand-written syntax cases)
  gen.mjs          SEED N [file]  cases {s, f, i, st}: strings are arrays of UTF-16 units
  expected.mjs     V8's answer for each case (a vm timeout stops a catastrophic pattern)
  compare.py       classifies Rust against V8: same, V8 quirk (named), unsupported, MISMATCH; error messages compared
  run.sh           SEED N [bin dir]  one round of the above
  gen-e2e.mjs      SEED N file  programs for scripts/check-compress/diffbatch.py: Terser's `unsafe` evaluator on
                   RegExp literals and on string patterns (Rust compress_run against Terser's minify)
  make-fixtures.mjs / make-e2e-fixtures.mjs / gen-gc.mjs   write core/tests/fixtures/regex_*.jsonl (read by core/tests/regex_v8.rs)
                   and core/src/js_regex_gc.txt (the General_Category of every code point, for \p{..})
jsregex/  JsRegex::test (lastIndex of g and y included) against `RegExp.prototype.test` in Node; run.sh SEED N [bin dir]
comments/ the printer with `comments: /re/` option sets (fixed and random), print_ast against Terser's print_to_string;
          run.sh SEED NREGEX NSNIPS [print_ast]  (CORPUS="dir ..." adds the corpus files)
