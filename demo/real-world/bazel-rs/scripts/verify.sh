#!/usr/bin/env bash
# Records, builds, diffs and gates the spelling port, then runs Bazel's own SpellCheckerTest on
# the original and on the Rust-backed class. Needs a JDK (21 is enough for this unit; the whole
# Bazel tree needs 22+, which is why `record` compiles only the unit and what it uses),
# `rust-anything` on PATH, and jsr305 plus JUnit 4 jars (CLASSPATH below).
set -euo pipefail
dest="${1:?usage: verify.sh <bazel clone made by setup.sh>}"
here="$(cd "$(dirname "$0")" && pwd)"
crate="$dest/rust/spelling-rs"
: "${JSR305:?set JSR305 to jsr305-3.0.2.jar}" "${JUNIT:?set JUNIT to junit-4.13.2.jar}" "${HAMCREST:?set HAMCREST to hamcrest-core-1.3.jar}"
export CLASSPATH="$JSR305"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"
rust-anything build "$crate"
rust-anything diff "$crate"
rust-anything gate "$crate"
for seed in 9001 777 424242; do rust-anything fuzz "$crate" --seed "$seed"; done
work="$(mktemp -d)"
test_src="$dest/src/test/java/net/starlark/java/spelling/SpellCheckerTest.java"
cp="$JUNIT:$HAMCREST:$JSR305"
for mode in original rust; do
  mkdir -p "$work/$mode"
  if [ "$mode" = original ]; then
    src=("$dest/src/main/java/net/starlark/java/spelling/SpellChecker.java")
  else
    src=("$crate/java/net/starlark/java/spelling/SpellChecker.java" "$crate"/java/rustanything/*.java)
  fi
  # Truth and Guava are shimmed with the two calls the test uses (assertThat().isEqualTo/isNull
  # and Lists.newArrayList), so the test file itself is Bazel's, unchanged.
  javac -nowarn -encoding UTF-8 -cp "$cp" -d "$work/$mode" \
    "$here/shim/com/google/common/truth/Truth.java" "$here/shim/com/google/common/collect/Lists.java" \
    "${src[@]}" "$test_src"
  echo "== SpellCheckerTest on the $mode implementation"
  java -Drust-anything.lib.spelling_rs="$crate/target/release/libspelling_rs.so" \
    -cp "$work/$mode:$cp" org.junit.runner.JUnitCore net.starlark.java.spelling.SpellCheckerTest
done
