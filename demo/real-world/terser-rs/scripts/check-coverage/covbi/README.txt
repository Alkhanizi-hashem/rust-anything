Differential checks for the evaluator and the native methods (core/src/js_builtins.rs, js_math.rs, js_ops.rs,
js_bigint.rs, compress/evaluate.rs). Every expected value comes from Node 22 or from Terser 5.51.4 itself.

mathgen.mjs + examples/mathcheck.rs      Math.* (every function, random and edge arguments) as bit patterns: Node's
                                         result against js_math. `node mathgen.mjs SEED N OUT [fn,fn]`, then
                                         `cargo run --release --example mathcheck -- OUT`.
opgen.mjs + examples/opcheck.rs          native methods (String/Array/Number/Boolean/RegExp), Math/Number/Object/
                                         Array/String statics, every binary operator, BigInt arithmetic, number
                                         formatting and parsing: Node computes the result of a random call, opcheck runs
                                         js_builtins::call_method/call_static and js_ops::binary_op on the same values.
                                         `node opgen.mjs SEED N OUT [m,s,b,x,g]`, then `opcheck OUT`.
gen.py + diffbatch.py (+ run_code.mjs)   expressions through the whole compressor: compress_run --batch against
                                         Terser's minify_sync with `unsafe`; modes random, sweep, ops, props, nums,
                                         bigint, strre, arr, eval. `python3 gen.py MODE SEED N OUT.jsonl`, then
                                         `COVBI_WORK=dir python3 diffbatch.py OUT.jsonl --j 3 --tag NAME [--bin compress_run]`.
showdiff.py / groupdiff.py               read dir/diff_NAME.jsonl: the differing cases, or counts per method.
ascii_order.mjs, tailor.mjs              how ASCII_COLLATION_ORDER and ASCII_TAILORED_LANGUAGES of js_builtins.rs
                                         were probed from Node's Intl.Collator (ICU).
pools.json                               written by `gen.py pools 0 0 pools.json`; opgen.mjs reads it.

Memory: opgen.mjs and run_code.mjs can use a few hundred MB per process; run them on a machine with room.

run/                                     the shell scripts of the coverage run (paths are those of /tmp/agents/covbi):
                                         instr_build.sh builds the instrumented binaries, covfinal.sh runs unit tests, mathcheck,
                                         opcheck and the compress differentials with LLVM_PROFILE_FILE set, cov.sh merges the
                                         profiles and prints the table (`cov.sh show` for the line view, uncov.py lists the missed
                                         lines), baseline.sh measures `cargo test` alone on the original sources, classify.py sorts
                                         the differing compressor cases of the final run into their known classes.
