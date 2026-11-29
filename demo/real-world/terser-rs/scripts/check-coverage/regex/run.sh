#!/bin/bash
# run.sh SEED N [BIN_DIR] : one round of the engine differential: generate, ask V8, ask Rust, compare.
set -e
# a Node process killed for lack of memory (rc 137) is run again
retry() { for t in 1 2 3 4 5 6; do "$@" && return 0; rc=$?; [ $rc -ne 137 ] && return $rc; sleep 20; done; return 1; }
H=$(cd "$(dirname "$0")" && pwd)
W=${WORK:-/tmp/agents/covre/work}; mkdir -p $W
BIN=${3:-/tmp/agents/covre/target-fast/release/examples}
node $H/gen.mjs $1 $2 $W/cases.jsonl
retry node $H/expected.mjs $W/cases.jsonl > $W/expected.jsonl
timeout 900 $BIN/regex_diff < $W/cases.jsonl > $W/got.jsonl
python3 $H/compare.py $W/cases.jsonl $W/expected.jsonl $W/got.jsonl --show ${SHOW:-15}
