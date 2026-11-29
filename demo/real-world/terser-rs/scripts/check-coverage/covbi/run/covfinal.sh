#!/bin/bash
export LLVM_PROFILE_FILE=/tmp/agents/covbi/prof/p-%8m.profraw
D=/tmp/agents/covbi/target/release
W=/tmp/agents/covbi/work
C=/tmp/agents/covbi/terser-rs/scripts/check-coverage/covbi
CR=$(ls -t $D/examples/compress_run-* | grep -v '\.d$' | head -1)
OPC=$(ls -t $D/examples/opcheck-* | grep -v '\.d$' | head -1)
MC=$(ls -t $D/examples/mathcheck-* | grep -v '\.d$' | head -1)
rm -f /tmp/agents/covbi/prof/*.profraw
exec > $W/final.log 2>&1
echo "== unit tests"
for b in $(ls -t $D/deps/terser_core-* | grep -v '\.d$' | head -1) $(ls -t $D/deps/compress-* | grep -v '\.d$' | head -1) $(ls -t $D/deps/fixtures-* | grep -v '\.d$' | head -1); do $b 2>&1 | grep -E "^test result|FAILED|panicked" | head -5; done
echo "== mathcheck"
for f in $W/math_*.txt; do echo $f; $MC $f 2>&1 | tail -1; done
echo "== opcheck"
for f in $W/op_*.jsonl; do echo $f; $OPC $f 2>&1 | grep -E "^total|BUG|DIFF" | head -8; done
echo "== compress differential"
cd $C
for t in f_eval f_props f_random f_arr f_strre f_nums f_bigint f_ops f_sweep; do
  COVBI_WORK=$W/d python3 diffbatch.py $W/$t.jsonl --j 2 --bin $CR --tag $t > $W/res_$t.txt 2>&1
  echo "$t: $(tail -1 $W/res_$t.txt)"
done
echo "== done"
