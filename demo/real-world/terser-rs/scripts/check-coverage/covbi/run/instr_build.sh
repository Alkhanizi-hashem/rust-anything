#!/bin/bash
cd /tmp/agents/covbi/terser-rs/core
export CARGO_TARGET_DIR=/tmp/agents/covbi/target
eval "$(cargo llvm-cov show-env --sh 2>/dev/null)"
export CARGO_PROFILE_RELEASE_OPT_LEVEL=1 CARGO_BUILD_JOBS=1
for attempt in 1 2 3 4 5; do
  if cargo build --release --lib --example compress_run --example opcheck --example mathcheck > /tmp/agents/covbi/work/instr_build.log 2>&1 && cargo build --release --tests > /tmp/agents/covbi/work/instr_build2.log 2>&1; then echo BUILD-OK; exit 0; fi
  echo "attempt $attempt failed"; sleep 20
done
echo BUILD-FAILED
