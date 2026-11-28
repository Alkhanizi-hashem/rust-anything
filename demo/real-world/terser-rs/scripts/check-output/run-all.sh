#!/bin/sh
# run-all.sh <terser clone> <print_ast binary> <workdir> : regenerates every case from the corpus and the
# tiny inputs with Terser's own parser/printer and compares the port's output byte for byte.
set -e
here=$(cd "$(dirname "$0")" && pwd)
terser=$1; bin=$2; work=$3
rm -rf "$work/cases"; mkdir -p "$work"
node "$here/gen-tiny.mjs" > "$work/tiny.snips.json"
node "$here/gen-cases.mjs" "$terser" "$work/cases" /tmp/work/corpus/real /tmp/work/corpus/snip /tmp/work/corpus/lib /tmp/work/corpus/big "$work/tiny.snips.json"
node "$here/gen-synth.mjs" "$terser" "$work/cases"
node "$here/compare.mjs" "$bin" "$work/cases"
