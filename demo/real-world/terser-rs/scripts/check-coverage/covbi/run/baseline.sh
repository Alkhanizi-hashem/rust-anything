#!/bin/bash
# coverage of the five files by the repository's own `cargo test` (the original sources), in /tmp/agents/covbi/old
cd /tmp/agents/covbi/old/core
export CARGO_TARGET_DIR=/tmp/agents/covbi/target_oldcov
eval "$(cargo llvm-cov show-env --sh 2>/dev/null)"
export CARGO_PROFILE_RELEASE_OPT_LEVEL=1 CARGO_BUILD_JOBS=1
rm -rf /tmp/agents/covbi/prof_old; mkdir -p /tmp/agents/covbi/prof_old
for i in 1 2 3 4 5 6; do
  if cargo build --release --tests > /tmp/agents/covbi/work/oldbuild.log 2>&1; then break; fi
  echo "build failed $i"; timeout 20 tail -f /dev/null
done
export LLVM_PROFILE_FILE=/tmp/agents/covbi/prof_old/p-%8m.profraw
D=$CARGO_TARGET_DIR/release/deps
for b in $(ls -t $D/terser_core-* | grep -v '\.d$' | head -1) $(ls -t $D/compress-* | grep -v '\.d$' | head -1) $(ls -t $D/fixtures-* | grep -v '\.d$' | head -1); do $b 2>&1 | grep -E "^test result"; done
T=/root/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/lib/rustlib/x86_64-unknown-linux-gnu/bin
OBJS=""; for f in $(ls -t $D/terser_core-* $D/compress-* $D/fixtures-* | grep -v '\.d$'); do [ -x "$f" ] && OBJS="$OBJS -object $f"; done
find /tmp/agents/covbi/prof_old -name '*.profraw' -size -2k -delete
$T/llvm-profdata merge -sparse -o /tmp/agents/covbi/old.profdata /tmp/agents/covbi/prof_old/*.profraw
S=/tmp/agents/covbi/old/core/src
$T/llvm-cov report -instr-profile=/tmp/agents/covbi/old.profdata $OBJS -ignore-filename-regex='/.cargo/|/rustc/' --sources $S/js_builtins.rs $S/js_math.rs $S/js_ops.rs $S/js_bigint.rs $S/compress/evaluate.rs > /tmp/agents/covbi/work/baseline.txt 2>&1
echo BASELINE-DONE
