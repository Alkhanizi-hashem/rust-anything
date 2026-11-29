#!/bin/bash
# run-all.sh <terser clone> <examples dir> <workdir> [seed] : the differential tests that drive core/src/parse.rs and
# core/src/output.rs to full coverage (see the report of the coverage push). <examples dir> holds the built examples
# (dump_ast, dump_ast_ext, print_ast_fn, stream_api); build them with `cargo build --release --examples` in core/.
# For coverage, build with `cargo llvm-cov show-env` (see the brief) and read the report afterwards.
# Every stage prints one summary line; a stage that finds a difference exits non-zero and lists the first ones.
# Fresh seeds on every run: the default seed is the time.
set -u
terser=${1:?terser clone}; bins=${2:?examples dir}; work=${3:?work dir}; seed=${4:-$(date +%s)}
here=$(cd "$(dirname "$0")" && pwd)
scripts=$(dirname "$here")
export TERSER_ROOT=$terser DUMP_AST=$bins/dump_ast DUMP_AST_EXT=$bins/dump_ast_ext JS_TIMEOUT_MS=${JS_TIMEOUT_MS:-15000} FUZZ_FAILURES=$work/fuzz-failures
mkdir -p "$work"; cd "$here"
rc=0
echo "seed $seed"
# parse: hand-written inputs, numbers, options, using, corners (each under several option sets)
node run-parse.mjs cases-numbers.mjs cases-misc1.mjs cases-misc2.mjs cases-misc3.mjs cases-using.mjs || rc=1
# parse: every prefix / deletion / replacement of the grammar tour
node gen-mutants.mjs "$work/mutants.mjs" "$seed" 200 && node run-parse.mjs "$work/mutants.mjs" || rc=1
# parse: the existing harnesses of check-parse
(cd "$scripts/check-parse" && for f in cases.mjs cases-extra.mjs cases-fuzz1.mjs cases-gen.mjs; do node compare-cases.mjs "$f" | tail -1 | cut -c1-200; done; node compare-corpus.mjs | tail -1; node fuzz.mjs 20000 "$seed" | tail -1) || rc=1
# parse: toplevel and filename options
node run-parse-ext.mjs || rc=1
# output: random OutputStream scripts (the API the compressor uses)
node stream-api.mjs "$terser" "$bins/stream_api" "$seed" 6000 || rc=1
# output: every program of out-extra (sweep) and random tree surgery under random option sets
node -e "import('$here/gen-out-extra.mjs').then(m=>process.stdout.write(JSON.stringify(m.default)))" > "$work/out-extra.json"
OUT_FUZZ_SWEEP=1 OUT_FUZZ_EXTRA="$work/out-extra.json" node out-fuzz.mjs "$terser" "$bins/print_ast_fn" "$work/of-sweep" "$seed" 15000 || rc=1
OUT_FUZZ_EXTRA="$work/out-extra.json" node out-fuzz.mjs "$terser" "$bins/print_ast_fn" "$work/of-random" "$seed" 5000 || rc=1
# output: the corpus and the hand-built trees of check-output, with the printer that reads the dumps correctly
sh "$scripts/check-output/run-all.sh" "$terser" "$bins/print_ast_fn" "$work/out-corpus" | tail -1 || rc=1
exit $rc
