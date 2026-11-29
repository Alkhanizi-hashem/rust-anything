#!/bin/bash
# usage: cov.sh [show]  -- merges /tmp/agents/covbi/prof/*.profraw and reports my files
T=/root/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/lib/rustlib/x86_64-unknown-linux-gnu/bin
D=/tmp/agents/covbi/target/release
OBJS=""
for f in $(ls -t $D/examples/compress_run-* $D/examples/opcheck-* $D/examples/mathcheck-* $D/deps/terser_core-* $D/deps/compress-* $D/deps/fixtures-* 2>/dev/null); do
  case "$f" in *.d|*.rlib|*.rmeta|*.o) continue;; esac
  [ -x "$f" ] && OBJS="$OBJS -object $f"
done
find /tmp/agents/covbi/prof -name '*.profraw' -size -2k -delete
$T/llvm-profdata merge -sparse -o /tmp/agents/covbi/all.profdata /tmp/agents/covbi/prof/*.profraw || exit 1
S=/tmp/agents/covbi/terser-rs/core/src
FILES="--sources $S/js_builtins.rs $S/js_math.rs $S/js_ops.rs $S/js_bigint.rs $S/compress/evaluate.rs"
if [ "$1" = show ]; then
 $T/llvm-cov show -instr-profile=/tmp/agents/covbi/all.profdata $OBJS -format=text -show-line-counts -ignore-filename-regex='/.cargo/|/rustc/' $FILES
else
 $T/llvm-cov report -instr-profile=/tmp/agents/covbi/all.profdata $OBJS -ignore-filename-regex='/.cargo/|/rustc/' $FILES
fi
