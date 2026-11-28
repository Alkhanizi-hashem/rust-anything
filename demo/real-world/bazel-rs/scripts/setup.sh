#!/usr/bin/env bash
# Clones Bazel at the commit the port was recorded from and puts the crate beside it.
# Usage: scripts/setup.sh [folder]   (default: ./bazel-src)
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
dest="${1:-$here/bazel-src}"
if [ ! -d "$dest/.git" ]; then
  GIT_LFS_SKIP_SMUDGE=1 git clone --depth 1 https://github.com/bazelbuild/bazel "$dest"
fi
# The recorded commit; a newer Bazel may have changed the unit, `rust-anything map` shows it.
git -C "$dest" fetch --depth 1 origin 24c5dcf 2>/dev/null || true
echo "Bazel at $(git -C "$dest" rev-parse --short HEAD): $dest"
mkdir -p "$dest/rust"
(cd "$here/spelling-rs" && tar cf - --exclude=./target --exclude=./.rust-anything .) | (mkdir -p "$dest/rust/spelling-rs" && cd "$dest/rust/spelling-rs" && tar xf -)
# Point the manifest at the clone.
python3 - "$dest" <<'PY'
import json, sys
p = sys.argv[1] + "/rust/spelling-rs/rust-anything.json"
m = json.load(open(p))
m["root"] = "../.."
json.dump(m, open(p, "w"), indent=2)
PY
echo "Next: scripts/verify.sh $dest"
