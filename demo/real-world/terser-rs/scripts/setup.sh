#!/bin/sh
# scripts/setup.sh <work dir>
# Clones Terser v5.51.4, installs it, builds dist/bundle.min.js (bin/terser needs it), generates
# inputs.jsonl, and links this folder's front door as rust/app, so that from <work>/terser:
#   rust-anything app record . --inputs ../inputs.jsonl --name terser -- node bin/terser
#   rust-anything app replay .
#   rust-anything app front-door .
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
work=$1
mkdir -p "$work" && cd "$work" && work=$(pwd)

git clone -q --depth 1 --branch v5.51.4 https://github.com/terser/terser.git terser
test "$(git -C terser rev-parse HEAD)" = bd270d079070403e398df8a3b6652de0ed4dcc20
(cd terser && npm ci --ignore-scripts --no-audit --no-fund && npx rollup -c --silent)
mkdir -p terser/rust && ln -s "$here/app" terser/rust/app
node "$here/scripts/gen-inputs.mjs" "$work/terser" "$work/inputs.jsonl"
