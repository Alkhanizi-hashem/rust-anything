#!/bin/bash
# usage: run-all.sh [only]   (env COV_W, COV_EXTRA, BIN = directory with the example binaries)
# Runs the JavaScript side (Terser's own dumps) and the Rust side, then compares.
set -u
export RUST_ANYTHING_MODE=old
H=$(cd "$(dirname "$0")" && pwd)
W=${COV_W:-/tmp/check-coverage-scope-work}; export COV_W=$W
BIN=${BIN:-$H/../../../core/target/release/examples}
ONLY=${1:-}
node $H/js/run-js.mjs $ONLY && node $H/js/gen-pm-combos.mjs && node $H/js/run-misc.mjs $ONLY && node $H/js/run-misc2.mjs $ONLY && node $H/js/run-pm.mjs $ONLY || exit 1
$BIN/scope_check $W $ONLY; $BIN/misc_check $W $ONLY; $BIN/misc2_check $W $ONLY; $BIN/pm_check $W $ONLY
node $H/js/compare.mjs "" js rs; node $H/js/compare.mjs "" jsmisc rsmisc; node $H/js/compare.mjs "" jsmisc2 rsmisc2; node $H/js/compare.mjs "" jspm rspm
