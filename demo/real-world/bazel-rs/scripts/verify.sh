#!/usr/bin/env bash
# Records, builds, diffs and gates the spelling port, then runs Bazel's own SpellCheckerTest on
# the original and on the Rust-backed class; then the same for StringUtilities (guava on CLASSPATH). Needs a JDK (21 is enough for this unit; the whole
# Bazel tree needs 22+, which is why `record` compiles only the unit and what it uses),
# `rust-anything` on PATH, and jsr305 plus JUnit 4 jars (CLASSPATH below).
set -euo pipefail
dest="${1:?usage: verify.sh <bazel clone made by setup.sh>}"
here="$(cd "$(dirname "$0")" && pwd)"
crate="$dest/rust/spelling-rs"
: "${GUAVA:?set GUAVA to guava-33.4.6-jre.jar}" "${JSR305:?set JSR305 to jsr305-3.0.2.jar}" "${JUNIT:?set JUNIT to junit-4.13.2.jar}" "${HAMCREST:?set HAMCREST to hamcrest-core-1.3.jar}"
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

# StringUtilities (lib/util): real Guava, Truth shimmed for assertThat().isEqualTo/isEmpty.
crate="$dest/rust/stringutilities-rs"
export CLASSPATH="$GUAVA:$JSR305"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"
rust-anything build "$crate"
rust-anything diff "$crate"
rust-anything gate "$crate"
for seed in 7919 15838 23757; do rust-anything fuzz "$crate" --seed "$seed"; done
test_src="$dest/src/test/java/com/google/devtools/build/lib/util/StringUtilitiesTest.java"
cp="$JUNIT:$HAMCREST:$GUAVA:$JSR305"
for mode in original rust; do
  mkdir -p "$work/su-$mode"
  if [ "$mode" = original ]; then
    src=("$dest/src/main/java/com/google/devtools/build/lib/util/StringUtilities.java")
  else
    src=("$crate/java/com/google/devtools/build/lib/util/StringUtilities.java" "$crate"/java/rustanything/*.java)
  fi
  javac -nowarn -encoding UTF-8 -cp "$cp" -d "$work/su-$mode" "$here/shim/com/google/common/truth/Truth.java" "${src[@]}" "$test_src"
  echo "== StringUtilitiesTest on the $mode implementation"
  java -Drust-anything.lib.stringutilities_rs="$crate/target/release/libstringutilities_rs.so" \
    -cp "$work/su-$mode:$cp" org.junit.runner.JUnitCore com.google.devtools.build.lib.util.StringUtilitiesTest
done

# StringUtil (lib/util): the same, with its own test.
crate="$dest/rust/stringutil-rs"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"
rust-anything build "$crate"
rust-anything diff "$crate"
rust-anything gate "$crate"
for seed in 11 22 33; do rust-anything fuzz "$crate" --seed "$seed"; done
test_src="$dest/src/test/java/com/google/devtools/build/lib/util/StringUtilTest.java"
for mode in original rust; do
  mkdir -p "$work/s-$mode"
  if [ "$mode" = original ]; then
    src=("$dest/src/main/java/com/google/devtools/build/lib/util/StringUtil.java")
  else
    src=("$crate/java/com/google/devtools/build/lib/util/StringUtil.java" "$crate"/java/rustanything/*.java)
  fi
  javac -nowarn -encoding UTF-8 -cp "$cp" -d "$work/s-$mode" "$here/shim/com/google/common/truth/Truth.java" "${src[@]}" "$test_src"
  echo "== StringUtilTest on the $mode implementation"
  java -Drust-anything.lib.stringutil_rs="$crate/target/release/libstringutil_rs.so" \
    -cp "$work/s-$mode:$cp" org.junit.runner.JUnitCore com.google.devtools.build.lib.util.StringUtilTest
done

# ShellEscaper and GccParamFileEscaper (lib/util): escapeString only; their own tests run with the
# repository's classes on the source path (the files import Bazel's ThreadSafety annotations).
for unit in ShellEscaper:shellescaper-rs:shellescaper_rs GccParamFileEscaper:gccparamfileescaper-rs:gccparamfileescaper_rs; do
  IFS=: read -r cls name lib <<<"$unit"
  crate="$dest/rust/$name"
  rust-anything record "$crate" --inputs "$crate/inputs.jsonl"
  rust-anything build "$crate"
  rust-anything diff "$crate"
  rust-anything gate "$crate"
  for seed in 5 6 7; do rust-anything fuzz "$crate" --seed "$seed"; done
  for mode in original rust; do
    mkdir -p "$work/$cls-$mode"
    if [ "$mode" = original ]; then
      src=("$dest/src/main/java/com/google/devtools/build/lib/util/$cls.java")
    else
      src=("$crate/java/com/google/devtools/build/lib/util/$cls.java" "$crate"/java/rustanything/*.java)
    fi
    javac -nowarn -encoding UTF-8 -cp "$cp" -sourcepath "$dest/src/main/java" -d "$work/$cls-$mode" \
      "$here/shim/com/google/common/truth/Truth.java" "${src[@]}" "$dest/src/test/java/com/google/devtools/build/lib/util/${cls}Test.java"
    echo "== ${cls}Test on the $mode implementation"
    java -Drust-anything.lib.$lib="$crate/target/release/lib$lib.so" \
      -cp "$work/$cls-$mode:$cp" org.junit.runner.JUnitCore "com.google.devtools.build.lib.util.${cls}Test"
  done
done

# Lexer (net.starlark.java.syntax): the Java side is `LexerDump`, which setup.sh adds to the clone.
# FileOptions needs AutoValue (jars from Maven Central), and four files of the package use JDK 22's
# unnamed variables, so javac and java run with --enable-preview. AUTOVALUE and AUTOVALUE_ANNOTATIONS
# are the jars, ERRORPRONE the error_prone_annotations jar.
: "${AUTOVALUE:?set AUTOVALUE to auto-value-1.11.0.jar}" "${AUTOVALUE_ANNOTATIONS:?set AUTOVALUE_ANNOTATIONS to auto-value-annotations-1.11.0.jar}" "${ERRORPRONE:?set ERRORPRONE to error_prone_annotations-2.36.0.jar}"
crate="$dest/rust/lexer-rs"
export CLASSPATH="$GUAVA:$JSR305:$ERRORPRONE:$AUTOVALUE:$AUTOVALUE_ANNOTATIONS"
export JDK_JAVAC_OPTIONS="--release 21 --enable-preview" JDK_JAVA_OPTIONS="--enable-preview"
python3 "$here/gen_lexer_inputs.py" "$dest" "$work/lexer-inputs"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"
rust-anything build "$crate"
rust-anything diff "$crate"
rust-anything gate "$crate"
for seed in 101 202 303; do rust-anything fuzz "$crate" --seed "$seed"; done
# every Starlark file of the clone, in two option sets, and mutated copies (large: not committed)
rust-anything record "$crate" --count 50 --inputs "$work/lexer-inputs/inputs-corpus.jsonl"
rust-anything diff "$crate"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"   # back to the committed set
unset JDK_JAVAC_OPTIONS JDK_JAVA_OPTIONS

# Bazel's own SyntaxTests on the Java lexer and on the Rust one (needs JARS: see syntax_tests.sh).
if [ -n "${JARS:-}" ]; then
  "$here/syntax_tests.sh" "$dest"
fi

# Parser (net.starlark.java.syntax): the Java side is `ParserDump` (setup.sh adds it), same environment
# as the lexer above (JDK 21 --enable-preview, AutoValue on CLASSPATH).
crate="$dest/rust/parser-rs"
export JDK_JAVAC_OPTIONS="--release 21 --enable-preview" JDK_JAVA_OPTIONS="--enable-preview"
python3 "$here/gen_parser_inputs.py" "$dest" "$work/parser-inputs"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"
rust-anything build "$crate"
rust-anything diff "$crate"
rust-anything gate "$crate"
for seed in 11 22 33; do rust-anything fuzz "$crate" --seed "$seed"; done
# every Starlark file of the clone, mutated copies, and the string literals of Bazel's own syntax and
# eval tests (large: not committed)
rust-anything record "$crate" --count 50 --inputs "$work/parser-inputs/inputs-corpus.jsonl"
rust-anything diff "$crate"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"   # back to the committed set
unset JDK_JAVAC_OPTIONS JDK_JAVA_OPTIONS

# NodePrinter (net.starlark.java.syntax): prettyPrint of the statements and toString of the expressions of the
# parser's inputs. The crate includes the parser port's lexer, parser and tree by path (../parser-rs).
crate="$dest/rust/nodeprinter-rs"
export JDK_JAVAC_OPTIONS="--release 21 --enable-preview" JDK_JAVA_OPTIONS="--enable-preview"
python3 "$here/gen_from_parser_inputs.py" printer "$work/parser-inputs" "$work/printer-inputs"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"
rust-anything build "$crate"
rust-anything diff "$crate"
rust-anything gate "$crate"
for seed in 11 22 33; do rust-anything fuzz "$crate" --seed "$seed"; done
rust-anything record "$crate" --count 50 --inputs "$work/printer-inputs/inputs-corpus.jsonl"
rust-anything diff "$crate"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"   # back to the committed set
unset JDK_JAVAC_OPTIONS JDK_JAVA_OPTIONS

# Resolver (net.starlark.java.syntax): bindings, functions and errors of the parser's inputs plus programs written for it
# (scripts/resolver_extras.py). Includes the lexer, parser, tree, node printer and spelling ports by path.
crate="$dest/rust/resolver-rs"
export JDK_JAVAC_OPTIONS="--release 21 --enable-preview" JDK_JAVA_OPTIONS="--enable-preview"
python3 "$here/gen_from_parser_inputs.py" resolver "$work/parser-inputs" "$work/resolver-inputs"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"
rust-anything build "$crate"
rust-anything diff "$crate"
rust-anything gate "$crate"
for seed in 11 22 33; do rust-anything fuzz "$crate" --seed "$seed"; done
rust-anything record "$crate" --count 50 --inputs "$work/resolver-inputs/inputs-corpus.jsonl"
rust-anything diff "$crate"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"   # back to the committed set
unset JDK_JAVAC_OPTIONS JDK_JAVA_OPTIONS

# Program (net.starlark.java.syntax): compileFile and compileExpr of the resolver's inputs, with loads and doc comments.
crate="$dest/rust/program-rs"
export JDK_JAVAC_OPTIONS="--release 21 --enable-preview" JDK_JAVA_OPTIONS="--enable-preview"
python3 "$here/gen_from_parser_inputs.py" program "$work/parser-inputs" "$work/program-inputs"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"
rust-anything build "$crate"
rust-anything diff "$crate"
rust-anything gate "$crate"
for seed in 11 22 33; do rust-anything fuzz "$crate" --seed "$seed"; done
rust-anything record "$crate" --count 50 --inputs "$work/program-inputs/inputs-corpus.jsonl"
rust-anything diff "$crate"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"   # back to the committed set
unset JDK_JAVAC_OPTIONS JDK_JAVA_OPTIONS

# Types (net.starlark.java.syntax): the type system (Types, StarlarkType, TypeConstructor) on types written as
# s-expressions: representation, assignability, lvalue/rvalue, binary operators, comparison, fields, callables and
# the type constructors (scripts/gen_types_inputs.py: every operation on every pair of a pool of types, and random
# nested types). The classes come from the AutoValue processor: CLASSPATH needs auto-value and guava.
crate="$dest/rust/types-rs"
export JDK_JAVAC_OPTIONS="--release 21 --enable-preview" JDK_JAVA_OPTIONS="--enable-preview"
python3 "$here/gen_types_inputs.py" "$work/types-inputs"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"
rust-anything build "$crate"
rust-anything diff "$crate"
rust-anything gate "$crate"
for seed in 11 22 33; do rust-anything fuzz "$crate" --seed "$seed"; done
rust-anything record "$crate" --count 50 --inputs "$work/types-inputs/inputs-corpus.jsonl"
rust-anything diff "$crate"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"   # back to the committed set
unset JDK_JAVAC_OPTIONS JDK_JAVA_OPTIONS

# Type tagger and checker (net.starlark.java.syntax): the type table and the errors after TypeTagger and TypeChecker
# (scripts/gen_typecheck_inputs.py: programs, expressions, grids of type expressions and operators, mutations).
crate="$dest/rust/typecheck-rs"
export JDK_JAVAC_OPTIONS="--release 21 --enable-preview" JDK_JAVA_OPTIONS="--enable-preview"
python3 "$here/gen_typecheck_inputs.py" "$work/typecheck-inputs"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"
rust-anything build "$crate"
rust-anything diff "$crate"
rust-anything gate "$crate"
for seed in 11 22 33; do rust-anything fuzz "$crate" --seed "$seed"; done
rust-anything record "$crate" --count 50 --inputs "$work/typecheck-inputs/inputs-corpus.jsonl"
rust-anything diff "$crate"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"   # back to the committed set
unset JDK_JAVAC_OPTIONS JDK_JAVA_OPTIONS

# Parser wire (net.starlark.java.syntax): the parse result written as text with every field a node constructor takes, for
# RustParserTree (the parser behind StarlarkFile.parse). The inputs are the file-mode sources of the parser's.
crate="$dest/rust/parserwire-rs"
export JDK_JAVAC_OPTIONS="--release 21 --enable-preview" JDK_JAVA_OPTIONS="--enable-preview"
python3 "$here/gen_wire_inputs.py" "$work/parser-inputs" "$work/resolver-inputs" "$work/wire-inputs"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"
rust-anything build "$crate"
rust-anything diff "$crate"
rust-anything gate "$crate"
for seed in 11 22 33; do rust-anything fuzz "$crate" --seed "$seed"; done
rust-anything record "$crate" --count 50 --inputs "$work/wire-inputs/inputs-corpus.jsonl"
rust-anything diff "$crate"
rust-anything record "$crate" --inputs "$crate/inputs.jsonl"   # back to the committed set
unset JDK_JAVAC_OPTIONS JDK_JAVA_OPTIONS

# Does RustParserTree rebuild, from the text of a parse, nodes that write back as the same text? Every source of the parser's
# corpus, with and without type syntax (the Java classes, no Rust involved).
mkdir -p "$work/roundtrip"
python3 - "$work/parser-inputs/inputs-corpus.jsonl" "$work/roundtrip" <<'PY'
import json, os, sys
src, out = sys.argv[1:3]
paths = []
for line in open(src):
    a = json.loads(line)["args"]
    if a[4] != 0:
        continue
    p = os.path.join(out, "%d.bzl" % len(paths))
    try:
        open(p, "w", encoding="utf-8").write(a[0])
    except UnicodeEncodeError:
        continue
    paths.append(p)
open(os.path.join(out, "list.txt"), "w").write("\n".join(paths) + "\n")
PY
export JDK_JAVAC_OPTIONS="--release 21 --enable-preview" JDK_JAVA_OPTIONS="--enable-preview"
(cd "$dest" && javac -nowarn -d "$work/roundtrip/classes" -sourcepath src/main/java src/main/java/net/starlark/java/syntax/*.java)
java -cp "$work/roundtrip/classes:$CLASSPATH" net.starlark.java.syntax.RustParserRoundTrip "$work/roundtrip/list.txt"
unset JDK_JAVAC_OPTIONS JDK_JAVA_OPTIONS

