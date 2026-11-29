#!/bin/sh
# Builds the "scratch" copy of the original that cli_diff.py uses for its dump and trace cases:
# Terser's lib/ with two logging hooks (the two .patch files of scripts/check-driver/scratch, applied
# here with sed because the patch files name another checkout's paths), plus the dump helpers.
# The original under TERSER_ROOT is only read.
#   usage: make-scratch.sh [TERSER_ROOT] [OUT_DIR]
ROOT=${1:-/tmp/work2/terser}
OUT=${2:-/tmp/covcli-scratch}
HERE=$(cd "$(dirname "$0")" && pwd)
set -e
rm -rf "$OUT"
mkdir -p "$OUT"
cp -r "$ROOT/lib" "$OUT/lib"
cp "$ROOT/package.json" "$ROOT/main.js" "$OUT/"
ln -sfn "$ROOT/node_modules" "$OUT/node_modules"
ln -sfn "$ROOT/tools" "$OUT/tools"
cp "$HERE/../../check-driver/scratch/bin.mjs" "$HERE/../../check-driver/scratch/dump.mjs" "$HERE/../../check-driver/scratch/main.js" "$OUT/"
cp "$HERE/trace.mjs" "$OUT/trace.mjs"
# the hooks: minify() logs its merged options, defaults(croak) its result
sed -i 's|^    // -- Parse phase --$|    if (process.env.TERSER_RS_TRACE_FILE) globalThis.__trace_merged(options);\n    // -- Parse phase --|' "$OUT/lib/minify.js"
sed -i '0,/^    return ret;$/s||    if (croak \&\& process.env.TERSER_RS_TRACE_FILE) {\n        globalThis.__trace_dump(defs, ret);\n    }\n    return ret;|' "$OUT/lib/utils/index.js"
grep -c __trace "$OUT/lib/minify.js" "$OUT/lib/utils/index.js"
