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
for crate in spelling-rs stringutilities-rs stringutil-rs shellescaper-rs gccparamfileescaper-rs lexer-rs parser-rs nodeprinter-rs resolver-rs program-rs types-rs typecheck-rs parserwire-rs; do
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
cp "$here/parser-rs/adapter/ParserDump.java" "$dest/src/main/java/net/starlark/java/syntax/ParserDump.java"
cp "$here/nodeprinter-rs/adapter/NodePrinterDump.java" "$dest/src/main/java/net/starlark/java/syntax/NodePrinterDump.java"
cp "$here/resolver-rs/adapter/ResolverDump.java" "$dest/src/main/java/net/starlark/java/syntax/ResolverDump.java"
cp "$here/program-rs/adapter/ProgramDump.java" "$dest/src/main/java/net/starlark/java/syntax/ProgramDump.java"
cp "$here/types-rs/adapter/TypesDump.java" "$dest/src/main/java/net/starlark/java/syntax/TypesDump.java"
cp "$here/typecheck-rs/adapter/TypeCheckDump.java" "$dest/src/main/java/net/starlark/java/syntax/TypeCheckDump.java"
# The parser can take its tree from the Rust port (off unless -Drust-anything.parser=rust): ParserWire writes the tree as
# text, RustParserTree builds Bazel's nodes from it, and a small patch makes Parser.parseFile ask it first.
cp "$here/parserwire-rs/adapter/ParserWire.java" "$dest/src/main/java/net/starlark/java/syntax/ParserWire.java"
# RustResolver does the same for Resolver.resolveFile (off unless -Drust-anything.resolver=rust, and only for a file the
# Rust parser parsed): the bindings, functions, doc comments and errors come from ParserWire.resolveTree.
for f in RustParserTree RustResolver RustParserRoundTrip RustParserBench; do
  cp "$here/parserwire-rs/integration/$f.java" "$dest/src/main/java/net/starlark/java/syntax/$f.java"
done
for patch in Parser StarlarkFile Resolver Expression; do
  if git -C "$dest" apply --check "$here/parserwire-rs/integration/$patch.patch" 2>/dev/null; then
    git -C "$dest" apply "$here/parserwire-rs/integration/$patch.patch"
  fi
done
# Lexer can take its tokens from the Rust port (off unless -Drust-anything.lexer=rust): a 30-line patch and
# the class that reads the dump.
cp "$here/lexer-rs/integration/RustLexerTokens.java" "$dest/src/main/java/net/starlark/java/syntax/RustLexerTokens.java"
if git -C "$dest" apply --check "$here/lexer-rs/integration/Lexer.patch" 2>/dev/null; then
  git -C "$dest" apply "$here/lexer-rs/integration/Lexer.patch"
fi
echo "Next: scripts/verify.sh $dest"
