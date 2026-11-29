#!/bin/bash
# run.sh SEED N [BIN_DIR] : one round of the `comments` regex differential (same patterns as ../regex).
set -e
# a Node process killed for lack of memory (rc 137) is run again
retry() { for t in 1 2 3 4 5 6; do "$@" && return 0; rc=$?; [ $rc -ne 137 ] && return $rc; sleep 20; done; return 1; }
H=$(cd "$(dirname "$0")" && pwd)
W=${WORK:-/tmp/agents/covre/work}/j; mkdir -p $W
BIN=${3:-/tmp/agents/covre/target-fast/release/examples}
node $H/../regex/gen.mjs $1 $2 $W/rcases.jsonl
node $H/group.mjs $W/rcases.jsonl $W/cases.jsonl
retry node $H/expected.mjs $W/cases.jsonl > $W/expected.jsonl
# a case V8 gave up on would run as long in Rust (no step limit): replace it by an empty case
python3 - $W <<'PY'
import json, sys
W = sys.argv[1]
exp = [json.loads(l) for l in open(W + '/expected.jsonl')]
with open(W + '/cases_rust.jsonl', 'w') as f:
    for l, e in zip(open(W + '/cases.jsonl'), exp):
        f.write(('{"s":[],"f":"","inputs":[]}' if e.get('timeout') else l.strip()) + '\n')
PY
timeout 900 $BIN/jsregex_diff < $W/cases_rust.jsonl > $W/got.jsonl
python3 $H/compare.py $W/cases.jsonl $W/expected.jsonl $W/got.jsonl --show ${SHOW:-15}
