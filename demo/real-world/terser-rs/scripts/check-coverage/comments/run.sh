#!/bin/bash
# run.sh SEED NREGEX NSNIPS [print_ast binary] : the printer with random `comments` regexes, Rust against Terser
set -e
H=$(cd "$(dirname "$0")" && pwd)
W=${WORK:-/tmp/agents/covre/work}/comments; rm -rf $W; mkdir -p $W
BIN=${4:-/tmp/agents/covre/target-fast/release/examples/print_ast}
export OPTSETS=$W/optsets.json
node $H/gen-optsets.mjs $1 $2 > $OPTSETS
node $H/gen-snips.mjs $1 $3 > $W/tiny.snips.json
CORPUS=${CORPUS:-}
node $H/gen-cases.mjs ${TERSER:-/tmp/work2/terser} $W/cases $W/tiny.snips.json $CORPUS 2>&1 | tail -2
node $H/compare.mjs $BIN $W/cases
