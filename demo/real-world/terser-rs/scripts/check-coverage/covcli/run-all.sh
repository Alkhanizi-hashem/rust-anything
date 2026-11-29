#!/bin/bash
# The whole command-line differential run of scripts/check-coverage/covcli, resumable.
#   RUST_BIN       the Rust `terser` (default core/target/release/terser)
#   TERSER_ORIG    the original's bin/terser (default /tmp/work2/terser/bin/terser, never modified)
#   SCRATCH_MAIN   main.js of the lib/ copy that `make-scratch.sh` builds (dump and trace cases)
#   ORIG_CACHE     folder where the original's results are kept (they do not change between runs)
#   RESUME_LOG     one line per finished case: a run killed by the OOM killer resumes from it
#   RUST_PROFILE_FILE  LLVM_PROFILE_FILE for the Rust runs, when measuring coverage
#   SEED, FUZZ     seed and size of the random argument vectors
# The sample fractions are what the numbers in REPORT.md were measured with; the sections without one run in full.
HERE=$(cd "$(dirname "$0")" && pwd)
export ORIG_CACHE=${ORIG_CACHE:-/tmp/covcli-orig-cache}
export RESUME_LOG=${RESUME_LOG:-/tmp/covcli-resume.log}
SAMPLE=${SAMPLE:-"^flags=0.3,^source maps=0.15,^config-file=0.6,^dump flags=0.2,^dump sub=0.25,^dump plain=0.3,^dump files=0.12,^dump config=0.3,^dump flow=0.2,^trace flow=0.15,^trace sub=0.3,^files/stdin=0.7,^minify options=0.7,^flow=0.7,^sub-option forms=0.6,^plain options=0.7"}
cd "$HERE"
SEED=${SEED:-$(( $(date +%s) % 1000000 ))}   # one seed for every attempt, so a resumed run is the same run
for try in $(seq 1 100); do
  python3 cli_diff.py --seed "$SEED" --jobs "${JOBS:-3}" --fuzz "${FUZZ:-5000}" --show 500 --sample "$SAMPLE" "$@" && break
  echo "attempt $try ended with $?; resuming" >&2
  sleep 20
done
