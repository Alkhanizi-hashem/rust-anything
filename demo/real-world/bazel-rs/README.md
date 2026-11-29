# bazel-rs

A first slice of [Bazel](https://github.com/bazelbuild/bazel) (Apache-2.0) in Rust, through
rust-anything, ten units: `net.starlark.java.spelling.SpellChecker`, the "did you mean 'x'?" suggester of
Starlark's error messages (56 lines, three static functions), and `lib/util/StringUtilities` (five of
its six functions; `joinLines` is overloaded and stays in Java). This is ten units, not a port of
Bazel (546k lines of Java and tests).

## What was run

On Bazel at `24c5dcf` (shallow clone, 2026-11-28), JDK 21, x86-64 Linux, 4 vCPU:

| Step | Result |
| --- | --- |
| `analyze --lang java` | 74 units on the first run (the walker then skipped every folder named `build`: 277 units now); this one is ranked first (readiness 83, JNI bridge) |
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

### `StringUtilities` (`stringutilities-rs`)

2026-11-29, same machine, real Guava 33.4.6 (from Gradle's `lib/`) and jsr305 on `CLASSPATH`:

| Step | Result |
| --- | --- |
| `bridge` | `replaceAllLiteral`, `prettyPrintBytes`, `bytesCountToDisplayString`, `sanitizeControlChars`, `capitalize`; `joinLines` kept (overloaded) |
| `record` | 20,071 cases of the Java original: 7,515 byte counts per function (every power of two and its neighbours, `Long.MAX_VALUE`, negatives, the `x.25`/`x.75` ties of `DecimalFormat("0.0")`), 2,758 literal replacements, 1,752 control-character strings, 531 capitalizations |
| `diff` | 20,071/20,071 match, including the exceptions (`IllegalArgumentException: null`, `StringIndexOutOfBoundsException`) |
| `fuzz` seeds 7919, 15838, 23757 | 481/481, 472/472, 467/467 fresh cases match |
| `gate` | passes |
| Break the port once | rounding the display value with `round()` instead of `{:.1}` fails 600 of 20,071, first at `bytesCountToDisplayString(1280)` (`1.2 KiB` expected) |
| Bazel's own `StringUtilitiesTest` (7 tests) | passes on the Java original and on the Rust-backed class (the generated class is Bazel's file with the five bodies replaced, so `joinLines` and its Guava joiner are still there); Truth is shimmed for `isEqualTo`/`isEmpty`/`containsExactly` |

The `capitalize("")` message is JDK 21's (`Range [0, 1) out of bounds for length 0`); JDK 17 words it
differently. No speed number: the bridge crosses JNI on every call, and nothing was timed.

### `StringUtil` (`stringutil-rs`)

2026-11-29, same setup: `formatNested`, `formatCount` and `ordinal` bridged; `joinEnglishList` (overloaded),
`joinEnglishListSingleQuoted` (takes `Iterable<?>`/`Object`) and `listItemsWithLimit` (a `StringBuilder`) stay in Java.

| Step | Result |
| --- | --- |
| `record` | 8,889 cases: 6,322 `formatNested` (every Unicode white-space character against `Character.isWhitespace`, `\r`, `\r\n`, `null` and blank messages, prefixes with and without a colon), 1,634 `formatCount` (around 10,000, 2^31, 2^53, `Long.MAX_VALUE`, negatives), 933 `ordinal` |
| `diff` | 8,889/8,889 match |
| `fuzz` seeds 11, 22, 33 | 185/185, 189/189, 190/190 fresh cases match |
| `gate` | passes (clippy found `% 3 == 0`; fixed) |
| Break the port once | `char::is_whitespace` for `Character.isWhitespace` fails 1,016 of 8,889 (U+00A0, U+0085, U+001C...) |
| Bazel's own `StringUtilTest` (9 tests) | passes on the original and on the Rust-backed class; Truth shimmed, Guava real |

Java's `@Nullable String childMessage` is `Option<String>` in the port (the port's signature decides;
the generated Java passes `null` through the JSON wire). `strip`, `isBlank` and `indent` use
`Character.isWhitespace`, which differs from Rust's `char::is_whitespace`.

### `ShellEscaper` and `GccParamFileEscaper` (`shellescaper-rs`, `gccparamfileescaper-rs`)

2026-11-29, same setup. One function each, `escapeString`; `escapeAll` (a lazy `Iterables.transform` view,
kept with `--keep`), `escapeJoinAll` (overloaded) and the instance `escape` methods stay in Java.

| Step | ShellEscaper | GccParamFileEscaper |
| --- | --- | --- |
| `record` | 4,993 cases (every safe and unsafe ASCII character, `~` first and not first, quotes, non-ASCII, NUL) | 4,983 cases (each of the nine escaped characters, empty string, non-ASCII) |
| `diff` | 4,993/4,993 | 4,983/4,983 |
| `fuzz` seeds 5, 6, 7 | 140, 138, 137 fresh cases match | 140, 138, 137 fresh cases match |
| `gate` | passes | passes |
| Break the port once | allowing a leading `~`: 24 of 4,993 fail (`"~"`) | not escaping `\u000b`: 552 of 4,983 fail |
| Bazel's own test | `ShellEscaperTest` (6) passes on both | `GccParamFileEscaperTest` (2) passes on both |

The generated class is Bazel's file with the `escapeString` body replaced, so the Java in these
files that calls `INSTANCE.escape(...)` (`escapeJoinAll`, `escapeAll`) still runs the Java
implementation; only direct callers of `escapeString` reach Rust. `bridge` took about a minute here:
it analyzes all 4,192 source files each time.

### The lexer (`lexer-rs`, `net.starlark.java.syntax.Lexer`)

2026-11-29, JDK 21 with `--enable-preview` (four files of the package use unnamed variables), AutoValue
1.11.0 from Maven Central, Guava, jsr305 and error_prone_annotations on `CLASSPATH`.

`Lexer` is package-private and works on object state, so it does not cross the bridge as it is. The unit is an
adapter, `lexer-rs/adapter/LexerDump.java` (not part of Bazel; `setup.sh` copies it into the clone): it runs the
real `Lexer` over a string and returns a text dump of every token (kind, offsets, value), comment and error.
The Rust port (`lexer-rs/src/port.rs`, 931 lines for Bazel's 810-line `Lexer.java` plus `IntLiteral.scan` and
`FileLocations`) produces the same dump. Offsets and errors count UTF-16 code units, as Java's `char[]` does.

| Step | Result |
| --- | --- |
| `record` (committed set) | 3,273 cases: 3,061 from `inputs.jsonl` (about 330 hand-written edge cases in both option sets: indentation, tabs, CRLF, every escape, raw and triple-quoted strings, octal/hex/binary/float literals, doc comments, unclosed everything, token soup) and 212 generated |
| `diff` | 3,273/3,273 match |
| Bazel's whole Starlark corpus | 3,265/3,265 match (the 3,200 inputs and 65 generated cases): all 706 `.bzl`, `.star`, `BUILD` and `WORKSPACE` files of the clone in two option sets, and 1,788 mutated copies (cut off, a character changed, tabs, CRLF, deleted). The set is 10 MB of input and 37 MB of recording, so `verify.sh` regenerates it (`scripts/gen_lexer_inputs.py`) and does not commit it |
| `fuzz` seeds 101, 202, 303 | 84/84, 80/80, 84/84 fresh cases match |
| `gate` | passes; the size check counts `Lexer.java` too (`counts_also` in `rust-anything.json`), since the adapter is 79 lines |
| Break the port once | `>` for `>=` in the two-character-operator check fails 150 of 3,273; a doc-comment line number off by one fails 16; a shifted octal escape fails 3. None of the three is reached by the corpus alone: the committed set carries them |

#### The lexer behind Bazel's parser

`lexer-rs/integration/` has a 30-line patch for `Lexer.java` (applied by `setup.sh`) and `RustLexerTokens.java`, which reads
the dump back into the tokens, comments and errors the parser expects. With `-Drust-anything.lexer=rust` every `Lexer`
(the parser's, `StringLiteral`'s, Bazel's tests') takes its tokens from the Rust port; without it nothing changes. The dump
gives each error the number of the `nextToken` call that reported it, so errors land in the shared error list in the
order the Java scanner would have put them among the parser's own.

`scripts/syntax_tests.sh` runs Bazel's own `SyntaxTests` (lexer, parser, resolver, node printer, type checker and tagger:
492 tests, unchanged) twice, 2026-11-29:

| Lexer | Result |
| --- | --- |
| Java (patched sources, switch off) | OK (492 tests) |
| Rust, and the Rust `SpellChecker` (the resolver's "did you mean") | OK (492 tests) |

A wrong library path fails every test with `UnsatisfiedLinkError`, so the Rust code is what ran; with the lexer's doc-comment
line number off by one, 6 of the 492 fail. The tests that run on a Rust-backed `Lexer` include Bazel's own `LexerTest`
(`new Lexer(...)` takes the Rust path) and `ParserTest`.

It is slower, not faster. Parsing all 706 Starlark files of the clone (3.48 million characters, the full parser, same 24
syntax errors in both) on JDK 21, 4 vCPU, five rounds in one JVM: the Java lexer takes 50-54 ms a round once warm
(287 ms the first), the Rust lexer behind the text dump 214-416 ms (463 the first). The HotSpot-compiled Java scanner is
fast and each call crosses JNI with the whole file as text, then a dump that is parsed back; the port is a correctness
result here, not a performance one. A binary token buffer instead of text would cut the cost but was not tried.

Not done: Starlark's evaluator tests (`eval/`) did not compile here (sealed classes with private permits and a flogger
dependency; the evaluator is written for JDK 22), so the lexer was not run under them. The parser (1,756 lines),
`Resolver` and the type checker are not ported.

### The parser (`parser-rs`, `net.starlark.java.syntax.Parser`)

2026-11-29, same environment as the lexer. The Java side is another adapter, `parser-rs/adapter/ParserDump.java`
(not part of Bazel; `setup.sh` copies it in): it runs `Parser.parseFile`, `parseExpression` or `parseTypeExpression`
and dumps the tree as `(Kind start end child...)` using the node classes' own `getStartOffset`/`getEndOffset` and
getters, then the comments and every error (lexer and parser errors in the order they were reported). The Rust port
(`parser-rs/src/port/`: `parser.rs` for `Parser.java`'s 1,756 lines, `ast.rs` for the node classes' offsets, `dump.rs`,
and `lexer.rs`, a copy of the lexer port above that the parser pulls tokens from one at a time, as the Java parser does,
so lexer and parser errors interleave as they do there) writes the same text.

| Step | Result |
| --- | --- |
| `record` (committed set) | 6,489 cases: 6,288 from `inputs.jsonl` (about 330 hand-written statements, expressions and type expressions covering every error message the parser reports, in four option combinations, and the five-error cap; 4,000 token-soup inputs in the three modes) and 201 generated |
| `diff` | 6,489/6,489 match |
| Bazel's Starlark corpus | 11,137/11,137 match: all 706 Starlark files of the clone in two option sets, 1,788 mutated copies (cut, changed, deleted, swapped lines, inserted tokens), and every string literal of Bazel's syntax and eval tests as a file and as an expression (the parser and resolver tests pass their sources that way). 5,097 of the 11,137 produce errors; 43 node kinds appear. 10 MB of input and 30 MB of recording: `verify.sh` regenerates it (`scripts/gen_parser_inputs.py`), the repository does not hold it |
| `fuzz` seeds 11, 22, 33 | 171/171, 169/169, 171/171 fresh cases match |
| `gate` | passes; the size check counts `Parser.java` and `Lexer.java` (`counts_also`): 3,476 lines of Rust (after `cargo fmt`) for 2,525 of Java |
| Break the port once | eleven one-line breaks (error cap 5 to 6, load-symbol offsets (two), doc-comment line, `bare_identifier`, int negation at 2^63, `not in`, chained-comparison check, the `assert` message, trailing-comma rule, string `+` folding): each fails 4 to 96 of the 6,141 to 6,237 cases, except the error cap and string folding which failed none until cases for them were added (40 and 24 now); the corpus alone misses both |

What the comparison found in the port, and fixed: a double minus on a literal of 2^63 or more (`--10000000000000000000`) kept both signs;
the mode argument of the adapter is any `int` and every value but 0 and 1 is a type expression; `Double.toString` writes the closest two-digit
decimal when one digit would do (`4.9E-324`, not `5.0E-324`), which shows in an error message about a float token.

What it found in Bazel: `Parameter.Star.getEndOffset()` throws a NullPointerException for a bare `*` (`def f(*, a)`): the dump writes the
start only for it.

Not the same: a deeply nested input overflows the Java parser's stack, which it reports as a syntax error with the Java stack trace in the message
(`internal error: stack overflow in Starlark parser`); the port parses on a 1 GiB stack thread and finishes. No recorded input is that deep.

The parser is wired behind `StarlarkFile.parse` since the unit below (`parserwire-rs`).
The evaluator is not ported.

### The node printer (`nodeprinter-rs`, `net.starlark.java.syntax.NodePrinter`)

2026-11-29. The adapter `NodePrinterDump` writes `prettyPrint()` of every top-level statement and `toString()` of every expression
that is a direct child of a statement (`P` and `T` lines), then the parse errors. The Rust port (`printer.rs`: the printer, and
the `toString` overrides of binary, unary, call, list, type-application, cast and isinstance nodes, with their 32-unit
abbreviation of long lists) reads the parser port's lexer, parser and tree, included by path from `../parser-rs`. The resolver
needs it: its "cannot assign to '...'" messages quote a node's `toString`.

| Step | Result |
| --- | --- |
| `record` (committed set) | 4,341 cases: the parser's hand-written statements and token soup (file mode), with the printing cases added for it: long argument lists, control characters in strings, tuples, type aliases and annotations, every assignment target kind |
| `diff` | 4,341/4,341 match |
| Corpus | 7,116/7,116 match: the Starlark files of the clone, mutated copies, and the string literals of Bazel's tests |
| `fuzz` seeds 11, 22, 33 | 85/85 each |
| `gate` | passes (633 lines of Rust for 503 of Java, counting `NodePrinter.java`) |
| Break the port once | eleven one-line breaks (the 32-unit and 4-element abbreviations, `\x1f` escape bound, one-element tuple comma, `\r`, type-alias parentheses, load alias form, `*` argument, parameter separators, `->`, `cast(`): each fails 3 to 250 cases |

### The resolver (`resolver-rs`, `net.starlark.java.syntax.Resolver`)

2026-11-29. `ResolverDump` parses a source, runs `Resolver.resolveFile` with a fixed test module (universals, predeclared names, three
existing globals, and an `Undefined` with and without spelling candidates) in four combinations of the file options
(`resolveTypeSyntax`, `loadBindsGlobally`, `allowToplevelRebinding`, `requireLoadStatementsFirst`), and writes the tree again with the binding of
every identifier (`scope.index.id.S|s.T|t.firstOffset`), one `F` line per function (the toplevel one, then every def and lambda in `NodeVisitor`
order: id, locals, cell indices, free variables, globals at that moment, `pure`, documentation), the global doc comments, the comments and all
errors in the order reported. The Rust port (`resolver.rs`, 1,476 lines with the dump for the 1,289 of `Resolver.java` and `NodeVisitor.java`) uses
the lexer, parser and tree of `../parser-rs`, the printer of `../nodeprinter-rs` ("cannot assign to '...'" quotes a node's `toString`) and the
spelling suggestions of `../spelling-rs`, all included by path.

| Step | Result |
| --- | --- |
| `record` (committed set) | 2,375 cases: 700 of the parser's inputs, about 270 programs written for the resolver (closures and cells, comprehension scopes, load, global and local conflicts, parameter and argument order, top-level mutation, doc comments) in all four option sets, and 800 generated ones for spelling suggestions |
| `diff` | 2,375/2,375 match (one case throws `IllegalStateException` in both: a type alias with a duplicate parameter, which only a parse error lets through) |
| Corpus | 7,152/7,152 match: the Starlark files of the clone, mutated copies and the string literals of Bazel's tests |
| `fuzz` seeds 11, 22, 33 | 193, 189, 185 fresh cases match |
| `gate` | passes (counting `Resolver.java` and `NodeVisitor.java`) |
| Break the port once | fifteen one-line breaks (the hash-table growth rule and bucket spread, cell conversion, free-variable index, keyword-only count, top-level mutation, rebinding, loop depth, augmented list assignment, first-clause visit, global/local wording, load rebinding, docstring of a one-statement file, `*args`): each fails 3 to 104 cases |

What this needed beyond the straightforward port: the "did you mean" suggestion is the first minimal candidate in the iteration order of a Java `HashSet` of
the names in scope, so ties depend on `String.hashCode`, the table size (16, doubled past three quarters full) and put order; the port reproduces that order
and the suggestions of 33 different names match. It only matters for names of at least three characters (the speller's distance limit is `(length + 1) / 2`,
exclusive), which is why the first tie cases, written with two-letter names, showed nothing.

Not done for the resolver: it is not behind Bazel's `Resolver.resolveFile`, so Bazel's `ResolverTest` does not run on it.

### Program (`program-rs`, `net.starlark.java.syntax.Program`)

2026-11-29. `ProgramDump.compile` runs `Program.compileFile` (parse, resolve, refuse any error) or `Program.compileExpr` (parse an expression, resolve it with
`Resolver.resolveExpr`) and writes `FAIL` and the errors, or `OK pure`, the loads with their locations, the doc comments of globals, the doc comment lines
no global uses, and the program's function. The port (140 lines on top of the resolver's) also gave the resolver its expression mode (`resolve_expr`,
a function named `<expr>`), which `ResolverDump` does not reach.

| Step | Result |
| --- | --- |
| `record` (committed set) | 2,507 cases: the resolver's inputs as files, about 80 expressions (including ones that do not parse or resolve and ones with doc comments) in two option sets, and doc comment, load and top-level mutation programs |
| `diff` | 2,507/2,507 match |
| Corpus | 7,149/7,149 match (files of the clone, mutated copies, string literals of Bazel's tests) |
| `fuzz` seeds 11, 22, 33 | 175, 191, 183 fresh cases match |
| `gate` | passes (140 lines of Rust for 186 of Java) |
| Break the port once | nine one-line breaks (unused-doc-line rule, the `pure` flag in both modes, load column, expression parse mode, the `#:` prefix test, the expression function's location, body size, mutation flag, `mode` guard): each fails 8 to 560 cases |

### Types (`types-rs`, `net.starlark.java.syntax.Types`, `StarlarkType`, `TypeConstructor`)

2026-11-29. The static type system of Starlark's typed syntax: the interned `AutoValue` types (`list[int]` and the list rvalue are different classes), unions
sorted by `UNION_ELEMENT_COMPARATOR` (`None` last, then the Java class name, then `typeRepr`), assignability and its per-class hooks (collections, mappings,
tuples, structs, callables), lvalue and rvalue conversion, the binary-operator tables, comparability, fields through a `TypeContext`, `toSignatureString`
and the type constructors (`list[...]`, `tuple[...]`, `struct[...]`, `Callable[...]`). `TypesDump.run` takes one line, an operation and types written as s-expressions
(`assign (list int) (listr Any)`, `bin (set int) PIPE (set str)`, `ctor tuple int ...`), and prints the result with the Java class and the whole structure
(`AutoValue_Types_ListRvalueType list[list[int]] ~ LR(L(int))`), or `EXC` with the Java exception where Guava or `checkArgument` throws. The port
(`types-rs/src/port/types.rs`) is a module the tagger and the checker will include by path.

What it needed beyond the straightforward port: Java's `IndexOutOfBoundsException` messages depend on the `ImmutableList` class (a one-element list checks the
index with Guava, the empty and the longer lists index their array: `ArrayIndexOutOfBoundsException`), and `assignableFrom` can throw (a callable with a
mandatory keyword-only parameter that the other lacks calls `isMandatory(-1)`), so the port returns `Result` through `assignable_from`.

| Step | Result |
| --- | --- |
| `record` (committed set) | 9,023 cases: operations on a pool of 78 types (atoms, collections, mappings, tuples, unions, structs, simple and general callables), `assign` between general callables (the ones that throw `isMandatory(-1)`), the constructors' errors and the reader's errors |
| `diff` | 9,023/9,023 match |
| Corpus | 334,019/334,019 match (every operation on every pair of the pool, and 20,000 random nested types) |
| `fuzz` seeds 11, 22, 33 | 163, 166, 165 fresh cases match |
| `gate` | passes (2,138 lines of Rust for 2,577 of Java; `counts_also` lists `Types`, `StarlarkType` and `TypeConstructor`) |
| Break the port once | 47 one-line breaks, 46 built: 41 fail between 1 and 1,744 cases of the committed set or the corpus; 5 are equivalent (a shortcut `assignableFrom` reaches through supertypes anyway, `STAR` returning `None` in a table that returns `None`, an early return of an equal value, two redundant checks in the tuple constructor and the callable hook) |

The first mutation run showed a gap: the dump printed `typeRepr` and the outer class, and a list whose element was an rvalue read the same as one whose element
was not (`rv (list (list int))`). The dump now prints the structure with every class, and that mutation fails.

The tagger and the checker are the next unit.

### Type tagger and checker (`typecheck-rs`, `TypeTagger`, `TypeTable`, `TypeChecker`)

2026-11-29. `TypeCheckDump.check` parses and resolves a source against a module with typed symbols (universals, predeclared names, the type constructors of `Types.TYPE_UNIVERSE`
and `struct`, and two loadable modules `m1` and `m2`), runs `TypeTagger.tagFile` (or `tagExpr`), then `TypeChecker.checkFile` (or `inferTypeOf`), and writes the type table after
each step: the errors, every binding's declared or inferred type (with its type constructor applied to zero, one and two arguments), every def's and lambda's annotated type, and
each cast's type. Types are printed with their classes and their structure, as in the types unit. The port (`typecheck-rs/src/port/{tagger,checker,table,tmodule,walk}.rs`, 3,221 lines
with the files it includes) uses the parser's tree, the resolver's bindings and functions, the node printer for `'%s'` of an expression, the speller and the types port, all by path.

What it needed beyond the straightforward port: `Resolver.Function.getParameters` is not the def's parameter list (a bare `*` is not in it and `*args` comes before `**kwargs`),
so the number of non-residual parameters, the mandatory flags and the names come from that order; `NodeVisitor` visits in a fixed order, which the tagger relies on (it visits
a lambda's parameters and a cast anywhere in an expression, and it does not descend into `load`, `type` and variable declarations), so `walk.rs` is that visitor; the exceptions the Java
code throws (a `null` binding in `resolveTypeConstructor`, `checkState` without a message, the helpful `NullPointerException` text for `return` without a value in a function that
declares a type) are reproduced as text; and `SyntaxError` has no `equals`, so the errors "relevant only in typed code" are identified by position in the list, not by value.
The shared resolver gained a field for the module's name table, so `resolver-rs` and `program-rs` were rebuilt and diffed (2,375/2,375 and 2,507/2,507 still match).

| Step | Result |
| --- | --- |
| `record` (committed set) | 4,521 cases: 220 programs and 119 expressions written for the tagger and checker (the checker's error messages, calls with positional, keyword, star and double-star arguments, slices and indexing of tuples, assignment targets, generic aliases, loads) in several option sets, each statement of the programs without indentation alone, and a sample of the grids and mutations below |
| `diff` | 4,521/4,521 match |
| Corpus | 19,160/19,160 match (the grids: every type expression as a variable, parameter, default, return, alias and cast, and every operator on every pair of 15 expressions; 40 token-level mutations of each program) |
| `fuzz` seeds 11, 22, 33 | 165, 174, 172 fresh cases match |
| `gate` | passes (1.5x: 3,221 lines of Rust for 2,219 of Java) |
| Break the port once | 66 one-line breaks: 56 fail between 1 and 1,143 of the 3,913 cases the set had then, 10 do not. Each of the 10 was read: a parser rejection makes it unreachable (a non-type annotation, `Term` outside a type argument), the module cannot reach it (an undefined type name is a resolver error first, so the suggestion branch of `resolveTypeConstructor` is never taken here), or the mutated code returns the same value (clamps of a slice bound, plurals and counts that are never 0, a cache that is recomputed identically). Equivalence was argued, not proved |

Not done: the tagger and checker are not behind Bazel's classes, `tagProgram` and `checkProgram` are the same code as the file route and were not run separately, the module is the test module of the dump (the
real one is in `eval/`, which does not compile here), and the Undefined branch of the tagger has no test that reaches it. The speed was not measured.

### The parser behind `StarlarkFile.parse` (`parserwire-rs`)

2026-11-29. The parser port is compared through a dump that keeps only start and end offsets, which cannot rebuild a tree. `ParserWire.tree` writes the whole parse
result as text instead: every field a node constructor takes (the offsets of punctuation, operator kinds, int values as `i`, `l` or `b`, float bits, the doc comment lines of an
assignment, which `load` bindings share an identifier), then the comments and the errors. The Java `ParserWire` is the oracle; the Rust one (`parserwire-rs`, 524 lines on the parser
port's tree) is compared with it. `RustParserTree` (430 lines of Java, in `integration/`) reads that text and calls Bazel's package-private node constructors, and `Parser.patch`
(15 added lines) makes `Parser.parseFile` ask it first when `-Drust-anything.parser=rust` is set. Bazel's `StarlarkFile.parse` then returns nodes the Rust parser made.

What it needed beyond the straightforward port: Bazel interns identifier names and shares one instance for equal string literal values (`testStringsAreDeduped` failed without
that, 490 of 492 first); a call's `(` is a `Location`, not an offset, so it is written as line and column; and a source nested more than 1,000 brackets deep goes to the Java parser,
because Java's stack overflow (and the error it reports, with the Java stack trace in it, which `testParseFileStackOverflow` checks) is not something the Rust port can reproduce. That
threshold is a heuristic count of brackets (strings and comments included), not Java's real limit.

| Step | Result |
| --- | --- |
| `record` (committed set) | 6,619 cases: the parser's committed inputs, 4,637 files (`tree`) and 1,569 expressions and type expressions (`exprTree`), plus the harness's own |
| `diff` | 6,619/6,619 match |
| Corpus | 11,158/11,158 match (Bazel's Starlark files, mutated copies, string literals of its tests; 7,117 files and 4,041 expressions) |
| `fuzz` seeds 11, 22, 33 | 360, 350, 362 fresh cases match |
| `gate` | passes (551 lines of Rust for 442 of Java by the gate's count) |
| Break the port once | 12 one-line breaks of the writer (tuple flag, slice operand order, load alias sharing, doc comment lines, the assignment operator, call column, long literals, comprehension kind, `elif`, a star parameter's offset, a cast's `)`, a dict colon): each fails 4 to 292 cases |
| Round trip | 23,616/23,616: 11,808 sources of the corpus, with and without type syntax, parsed in Java, written, rebuilt by `RustParserTree`, written again, equal |
| Bazel's `SyntaxTests` | 492/492 with the Rust parser behind `StarlarkFile.parse`, `Parser.parseExpression` and `parseTypeExpression` (`ParserTest`, `ResolverTest`, `TypeTaggerTest`, `TypeCheckerTest` and the rest parse through it); 325 of them fail if the library path is wrong, which shows it is Rust that runs |
| Speed | slower: 707 Starlark files (3,466,241 characters) parsed in 274-419 ms (rounds 2 to 5) against 40-61 ms for the Java parser, one run of five rounds each on 4 cores, JDK 21, not repeated on a quiet machine. The Rust parser is fast; the text, JNI and the Java node construction are not |

Not done: the type tagger and checker are still checked through dumps and run in Java; the resolver is wired in the next section. The speed above says the parser wiring is not a speedup (it was measured for files; expressions were not timed).

#### The resolver behind `Resolver.resolveFile`

2026-11-29. The same crate (`parserwire-rs`) has a third export, `resolveTree`: it parses and resolves the source again in Rust and writes only the resolution, keyed by the
offsets the tree already has: `IB offset binding` for each identifier, `B` for each binding (scope, index, id, whether it is syntactic or a file-level local, its first identifier,
the comprehension it belongs to), `F` for each function (kind and offset of its def or lambda, name, location, id, bindings in file, `*args`, `**kwargs`, keyword-only count, locals, free
variables, globals, mutation freedom), `D` for each doc comment of a global, `R` (the number of errors of the parse) and the errors the resolution added. `RustResolver` (Java, in
`integration/`) reads it and gives the nodes `RustParserTree` built their bindings and `Resolver.Function`s (three small patches make the constructors of `Binding`, `ComprehensionBinding`
and `Function` package-private and remember the source on `StarlarkFile`), and `Resolver.resolveFile` asks it first when `-Drust-anything.resolver=rust` is set and the file came from the Rust parser.

What it needed: the Rust resolver cannot call Bazel's `Resolver.Module`, so Java asks the module for every identifier name of the file beforehand (its scope, or the `Undefined` message and the
candidates it offers, in the order it offers them) and sends the answers as JSON; the shared resolver port now takes the module as a closure and `Undefined` carries its message and candidates
(`resolver-rs`, `program-rs` and `typecheck-rs` were rebuilt and diffed, 2,375, 2,507 and 4,521 still match). A function's parameters and body are not in the dump: `RustResolver` rebuilds the
reordered parameter list (ordinary, then `*args`, then `**kwargs`) and the body (a lambda's `return`, the toplevel's synthesized final `return`) from the tree.

| Step | Result |
| --- | --- |
| `record` (committed set) | 12,377 cases in all: 2,402 of `resolveTree` (2,153 of the resolver's committed inputs, 15 of repeated doc comments, and the harness's own) and 3,356 of `resolveExprTree` (every expression and type expression of the parser's inputs in two option sets) |
| `diff` | 12,377/12,377 match |
| Corpus | 26,357/26,357 match (7,169 `resolveTree`, 8,030 `resolveExprTree`, and the parser's `tree` and `exprTree`) |
| `fuzz` seeds 11, 22, 33 | 747, 731, 748 fresh cases match |
| `gate` | passes (911 lines of Rust for 653 of Java by the gate's count) |
| Break the port once | 12 one-line breaks of the two writers: 11 fail 31 to 1,778 cases; one does not, and cannot (a later doc comment for a global the resolver already put: Java puts it only when the binding is created, so a second put never happens) |
| Bazel's `SyntaxTests` | 492/492 with the Rust parser and the Rust resolver (858 files and expressions resolved by Rust, none by Java; `ResolverTest`, `TypeTaggerTest`, `TypeCheckerTest` and `ProgramTest` among them) |
| Speed | slower: parse and resolve of the 707 files in 810-972 ms (rounds 2 to 5) against 139-190 ms in Java, one run of five rounds, 4 cores, JDK 21 (both report the same 5,000 errors against the test module). The source is parsed twice, once for the tree and once for the resolution |

`Resolver.resolveExpr` (used by `Program.compileExpr`) goes through `resolveExprTree` the same way, for an expression (or a type expression: the wire is told which) the Rust parser parsed; the first run failed 4 of `TypeTaggerTest`'s tests because the wire parsed every expression as a value, where `...` is not allowed.

Not done: `TypeTagger` and `TypeChecker` run in Java on the resolved tree (their tests pass on it); the answers are asked for every identifier name, not only the
ones the resolver looks up, so a module that behaves differently for a name it would not be asked about would be asked anyway; the parse is done twice.

## Not done

- No profile of a real Bazel build, so nothing says this unit is hot. `rust-anything profile` needs
  a Bazel binary to run a build under; building Bazel here was not attempted.
- The Starlark lexer and parser (`syntax/`), the evaluator (`eval/`) and the options parser are the
  next units; `analyze` marks them `caution`. Of Bazel's 277 units, 93 are `ready`; most have no
  function that crosses the bridge (they pass objects around).
- No speed number: the bridge crosses JNI on every call, and nothing was timed.
- Not run under Bazel's own build (`bazel test //src/test/java/net/starlark/java/spelling:all`).

## Reproduce

```sh
scripts/setup.sh /path/to/clone            # clones Bazel, copies spelling-rs to rust/, points root at it
GUAVA=.../guava-33.4.6-jre.jar JSR305=.../jsr305-3.0.2.jar JUNIT=.../junit-4.13.2.jar HAMCREST=.../hamcrest-core-1.3.jar \
  scripts/verify.sh /path/to/clone         # record, build, diff, gate, fuzz, then the JUnit test twice
```

`record` compiles the unit and the classes it uses (`javac -sourcepath`), not the whole tree: Bazel's
tree needs JDK 22 (unnamed variables), and the unit needs only `javax.annotation.Nullable`
(jsr305) on `CLASSPATH`.
