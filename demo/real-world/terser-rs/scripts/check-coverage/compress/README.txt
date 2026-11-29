Differential tests written to reach the lines of lib/compress/*.js that the fixtures and corpus did not
(the coverage campaign of the Rust compressor). Every script writes {code, options} lines; `cdiff.py` runs
Terser's `minify_sync` (node, /tmp/work2/terser) and `examples/compress_batch` (Rust `minify`) on them and
reports matches / mismatches. Option values the JSON cannot hold: {"$re": [src, flags]}, {"$num": "Infinity"},
{"$undef": 1} (an own property set to `undefined`, which `defaults()` keeps).

  genopts.py out.jsonl          every option in odd JS types (strings, arrays, null, undefined, regexps, global_defs
                                of every shape) x 17 programs
  optfuzz2.py seed per out      Terser's own test/compress fixtures (../../check-compress/cases.jsonl) with their
                                options perturbed (one to three options flipped / re-valued, defaults on or off)
  exprfuzz.py seed n out        random programs: every operator, call, member, template, class, arrow, destructuring
  stmtfuzz.py seed n out        random statement structures: switch / try / loops / labels / var flow / classes / ?.
  inlinefuzz.py seed n out      functions of many shapes called from many contexts (+ /*@__INLINE__*/ etc.)
  handcases.py out.jsonl        hand-written inputs for single branches (switch, loops, reduce_vars, inference, ...)
  regress.py out.jsonl          one or more inputs per bug found (the original Rust fails 34 of the 70)
  mkfixtures.mjs / fixcmp.py    the other route into the compressor, `new Compressor(options, {false_by_default})`
                                (what test/compress.js does and `deps::compress_with` implements); fixcmp_cases.jsonl
  cdiff.py                      diffbatch.py of ../../check-compress with scratch files in $WORK and the batch
                                binary that keeps the key order of `options` (global_defs objects print in it)
  run_code.mjs                  the Terser side (revives $re, $num, $undef)

Usage (from a checkout where /tmp/work2/terser is the unmodified Terser 5.51.4 and `cargo build --release --examples`
has run):
  python3 genopts.py /tmp/go.jsonl
  WORK=/tmp/w python3 cdiff.py /tmp/go.jsonl --j 3 --tag go --bin target/release/examples/compress_batch
  python3 fixcmp.py fixcmp_cases.jsonl --bin target/release/examples/fixture_run
