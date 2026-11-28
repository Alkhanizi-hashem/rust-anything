# bazel-rs

A first slice of [Bazel](https://github.com/bazelbuild/bazel) (Apache-2.0) in Rust, through
rust-anything: `net.starlark.java.spelling.SpellChecker`, the "did you mean 'x'?" suggester of
Starlark's error messages (56 lines of Java, three static functions). This is one unit, not a port of
Bazel (about 640k lines of Java in `src/main/java`).

## What was run

On Bazel at `24c5dcf` (shallow clone, 2026-11-28), JDK 21, x86-64 Linux, 4 vCPU:

| Step | Result |
| --- | --- |
| `analyze --lang java` | 74 units; this one is ranked first (readiness 83, JNI bridge) |
| `bridge --lang java` | `editDistance`, `suggest`, `didYouMean` |
| `record` | 4,365 cases of the Java original: 655 generated, 3,710 from `inputs.jsonl` (final sigma, `İ`, `ß`, surrogate pairs, `±int` bounds) |
| `diff` | 4,365/4,365 match |
| `fuzz` seeds 9001, 777, 424242 | 548/548, 549/549, 547/547 fresh cases match |
| `gate` | passes (53 lines of Rust for 56 of Java) |
| Break the port once | with UTF-16 units replaced by `char`s, `diff` fails on `editDistance("ǅ", "😀", 1)` |
| Bazel's own `SpellCheckerTest` (4 tests) | passes on the Java original and on the Rust-backed class |

`SpellCheckerTest` is Bazel's file, unchanged. Truth and Guava are not installed here, so
`scripts/shim/` stands in for the two calls it uses (`assertThat(..).isEqualTo/isNull` and
`Lists.newArrayList`); the numbers above do not include a run under Bazel's own build.

`suggest` returns `null` in Java for "no suggestion". The port returns `Option<String>`, and the
recorded `null` cases match.

## Not done

- No profile of a real Bazel build, so nothing says this unit is hot. `rust-anything profile` needs
  a Bazel binary to run a build under; building Bazel here was not attempted.
- The Starlark lexer and parser (`syntax/`), the evaluator (`eval/`) and the options parser are the
  next units; `analyze` marks them `caution`.
- No speed number: the bridge crosses JNI on every call, and nothing was timed.
- Not run under Bazel's own build (`bazel test //src/test/java/net/starlark/java/spelling:all`).

## Reproduce

```sh
scripts/setup.sh /path/to/clone            # clones Bazel, copies spelling-rs to rust/, points root at it
JSR305=.../jsr305-3.0.2.jar JUNIT=.../junit-4.13.2.jar HAMCREST=.../hamcrest-core-1.3.jar \
  scripts/verify.sh /path/to/clone         # record, build, diff, gate, fuzz, then the JUnit test twice
```

`record` compiles the unit and the classes it uses (`javac -sourcepath`), not the whole tree: Bazel's
tree needs JDK 22 (unnamed variables), and the unit needs only `javax.annotation.Nullable`
(jsr305) on `CLASSPATH`.
