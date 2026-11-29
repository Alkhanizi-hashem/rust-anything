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
for crate in spelling-rs stringutilities-rs stringutil-rs shellescaper-rs gccparamfileescaper-rs lexer-rs; do
  (cd "$here/$crate" && tar cf - --exclude=./target --exclude=./.rust-anything .) | (mkdir -p "$dest/rust/$crate" && cd "$dest/rust/$crate" && tar xf -)
  # Point the manifest at the clone.
  python3 - "$dest" "$crate" <<'PY'
import json, sys
p = sys.argv[1] + "/rust/" + sys.argv[2] + "/rust-anything.json"
m = json.load(open(p))
m["root"] = "../.."
json.dump(m, open(p, "w"), indent=2)
PY
done
# The lexer unit goes through an adapter that is not in Bazel: a text dump of what Lexer produces.
cp "$here/lexer-rs/adapter/LexerDump.java" "$dest/src/main/java/net/starlark/java/syntax/LexerDump.java"
echo "Next: scripts/verify.sh $dest"
