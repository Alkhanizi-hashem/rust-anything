#!/usr/bin/env bash
# Bazel's own tests of the Starlark syntax package (SyntaxTests: lexer, parser, resolver, type checker,
# 492 tests) with the Java lexer, and with the Rust lexer (and the Rust SpellChecker) behind it.
# Usage: scripts/syntax_tests.sh <bazel clone after setup.sh and verify.sh>   (needs JARS, see below)
#
# JARS is a folder with: guava, jsr305, error_prone_annotations, auto-value and auto-value-annotations,
# junit-4.13.2, hamcrest-core-1.3, truth-1.4.4, test-parameter-injector-1.18, snakeyaml-2.2,
# checker-qual, failureaccess, protobuf-java (Maven Central; versions as in README.md).
set -euo pipefail
dest="${1:?usage: syntax_tests.sh <bazel clone>}"
: "${JARS:?set JARS to the folder of jars}"
CP=$(ls "$JARS"/*.jar | tr '\n' ':')
export JDK_JAVAC_OPTIONS="--release 21 --enable-preview" JDK_JAVA_OPTIONS="--enable-preview"
cd "$dest"
lexer="$dest/rust/lexer-rs"; spell="$dest/rust/spelling-rs"
work="$(mktemp -d)"
syntax=$(ls src/main/java/net/starlark/java/syntax/*.java | grep -v '/LexerDump.java')
tests=$(ls src/test/java/net/starlark/java/syntax/*.java)

mkdir "$work/java"
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath src/main/java -d "$work/java" \
  src/main/java/net/starlark/java/syntax/*.java $tests
echo "== SyntaxTests, Java lexer"
java -cp "$work/java:$CP" org.junit.runner.JUnitCore net.starlark.java.syntax.SyntaxTests

mkdir "$work/rust"
# The Rust-backed LexerDump and SpellChecker replace the originals; the runtime classes are the same
# in both crates.
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath src/main/java -d "$work/rust" \
  $syntax "$lexer/java/net/starlark/java/syntax/LexerDump.java" "$lexer"/java/rustanything/*.java \
  "$spell/java/rustanything/SpellingRsNative.java" "$spell/java/net/starlark/java/spelling/SpellChecker.java" $tests
echo "== SyntaxTests, Rust lexer and Rust SpellChecker"
java -Drust-anything.lexer=rust \
  -Drust-anything.lib.lexer_rs="$lexer/target/release/liblexer_rs.so" \
  -Drust-anything.lib.spelling_rs="$spell/target/release/libspelling_rs.so" \
  -cp "$work/rust:$CP" org.junit.runner.JUnitCore net.starlark.java.syntax.SyntaxTests
