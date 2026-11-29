#!/usr/bin/env python3
"""Inputs for the parser port: python3 gen_parser_inputs.py <bazel clone> <out folder>.

Writes `inputs-small.jsonl` (hand-written statements, expressions, type syntax and every error the
parser reports, plus token soup; committed with the crate) and `inputs-corpus.jsonl` (every Starlark
file of the clone, with and without type syntax, and mutated copies; large, not committed).
Arguments of each case: source, asciiOnly, typeSyntax, tolerateInvalidTypeExpressions, mode (0 file,
1 expression, 2 type expression).
"""
import json, random, subprocess, sys, os

clone, out = sys.argv[1], sys.argv[2]
os.makedirs(out, exist_ok=True)
random.seed(20261130)

def case(src, ascii_only=False, type_syntax=True, tolerate=False, mode=0):
    return {"fn": "parse", "args": [src, ascii_only, type_syntax, tolerate, mode]}

def clean(s):
    return s.encode("utf-16", "surrogatepass").decode("utf-16", "replace")

stmts = [
    "", "\n", "x\n", "x = 1\n", "x = 1; y = 2\n", "x = 1;\n", "x, y = 1, 2\n", "x += 1\n", "x -= 1\n", "x *= 2\n", "x /= 2\n", "x //= 2\n",
    "x %= 2\n", "x &= 2\n", "x |= 2\n", "x ^= 2\n", "x >>= 2\n", "x <<= 2\n", "x[1] = 2\n", "x.y = 2\n", "(x, y) = z\n", "[x, y] = z\n",
    "pass\n", "break\n", "continue\n", "return\n", "return 1\n", "return 1, 2\n", "f()\n", "f(1)\n", "f(1, 2,)\n", "f(a=1)\n", "f(*a)\n", "f(**a)\n",
    "f(a, *b, c=1, **d)\n", "f(x for x in y)\n", "f(a=1, 2)\n", "(a)=1\n", "f((a)=1)\n",
    "load('a', 'b')\n", "load('a', x='b')\n", "load('a', 'b', 'c',)\n", "load('a')\n", "load()\n", "load(1)\n", "load('a', 1)\n", "load('a', x=1)\n", "load('a', x)\n",
    "load('a', x=)\n", "load('a' 'b')\n", "load('a', 'b'\n", "load\n",
    "def f():\n  pass\n", "def f(a, b=1, *c, d, **e):\n  pass\n", "def f(*, a):\n  pass\n", "def f(*):\n  pass\n", "def f(a,):\n  pass\n", "def f(a b):\n  pass\n",
    "def f(): pass\n", "def f():\n", "def f()\n  pass\n", "def (x):\n  pass\n", "def f(a: int) -> str:\n  pass\n", "def f[T](a: T) -> T:\n  pass\n",
    "def f[T, T](a):\n  pass\n", "def f[](a):\n  pass\n", "def f[T,](a):\n  pass\n",
    "if x:\n  pass\n", "if x: pass\n", "if x:\n  pass\nelse:\n  pass\n", "if x:\n  pass\nelif y:\n  pass\nelif z:\n  pass\nelse:\n  pass\n", "if x:\npass\n", "if x\n  pass\n",
    "else:\n  pass\n", "elif x:\n  pass\n", "if x:\n  pass\nelse\n  pass\n", "if x:\n  if y:\n    pass\n  else:\n    pass\n",
    "for x in y:\n  pass\n", "for x, y in z:\n  pass\n", "for x, in z:\n  pass\n", "for x in y: pass\n", "for in y:\n  pass\n", "for x y:\n  pass\n", "for (x, y) in z:\n  pass\n",
    "while x:\n  pass\n", "import x\n", "assert x\n", "del x\n", "raise x\n", "try:\n  pass\n", "with x:\n  pass\n", "yield x\n", "class A:\n  pass\n", "global x\n",
    "nonlocal x\n", "x is y\n", "from x import y\n", "as\n", "except\n", "finally\n",
    "x if y else z\n", "x if y\n", "lambda: 1\n", "lambda x: x\n", "lambda x, y=1, *a, **k: x\n", "lambda x: x if y else z\n", "f = lambda: (yield)\n",
    "[x for x in y]\n", "[x for x in y if z]\n", "[x for x in y for z in w]\n", "[x for x in y if z if w]\n", "{k: v for k, v in x}\n", "{x for x in y}\n", "[x for x in lambda: y]\n",
    "[x for x in y if lambda: z]\n", "[x for x in y if a, b]\n", "[x for x in a if b else c]\n", "[x for]\n", "[x for x]\n", "[x for x in]\n", "[x for x in y\n",
    "(x for x in y)\n", "[1, 2, 3]\n", "[1, 2, 3,]\n", "[1 2]\n", "[1,, 2]\n", "[\n1,\n2,\n]\n", "[]\n", "[,]\n", "[1,\n", "[1\n",
    "(1, 2)\n", "(1,)\n", "()\n", "(1)\n", "(1 2)\n", "1, 2\n", "1,\n", "1, 2,\n", "x = 1,\n", "x = 1, 2,\n", "((1,),)\n", "(1, 2\n",
    "{1: 2}\n", "{1: 2,}\n", "{1: 2, 3: 4}\n", "{}\n", "{1}\n", "{1: }\n", "{: 2}\n", "{1: 2 3: 4}\n", "{1: 2,, }\n", "{1: 2\n",
    "x.y\n", "x.y.z\n", "x.\n", "x.1\n", "x.[1]\n", "x[1]\n", "x[1:2]\n", "x[1:2:3]\n", "x[:]\n", "x[::]\n", "x[::3]\n", "x[1:]\n", "x[:2]\n", "x[1::3]\n", "x[:2:3]\n",
    "x[1, 2]\n", "x[]\n", "x[1\n", "x[1:2:3:4]\n", "x[(1, 2)]\n", "x[1,]\n", "x[1:2,3]\n",
    "-x\n", "+x\n", "~x\n", "not x\n", "not not x\n", "-1\n", "- 1\n", "-1.5\n", "-0\n", "-0.0\n", "--1\n", "-(-1)\n", "-2147483648\n", "-2147483649\n",
    "--1\n", "---5\n", "- -1\n", "--1.5\n", "--2147483648\n", "--9223372036854775808\n", "--9223372036854775809\n", "--10000000000000000000\n", "---10000000000000000000\n", "--0x8000000000000000\n",
    "-9223372036854775807\n", "-9223372036854775808\n", "-9223372036854775809\n", "-0x80000000\n", "-0x8000000000000000\n", "-x.y\n", "-1.y\n", "-f(1)\n", "-1[0]\n",
    "2147483648\n", "9223372036854775808\n", "123456789012345678901234567890\n", "0x7fffffff\n", "0xffffffff\n", "0o777\n", "0b101\n", "0755\n", "1e3\n", "1.5e-3\n", ".5\n", "5.\n", "1e999\n",
    "1.0E10\n", "x 1.5\n", "x 1e10\n", "x 1e-5\n", "x 10000000.0\n", "x 0.001\n", "x 0.0001\n", "x 123456789.123\n", "x 5e-324\n", "x 1.7976931348623157e308\n", "x 100.0\n", "x 1234567.0\n",
    "x 12345678.0\n", "x 0.5\n", "x 1e7\n", "x 1e22\n", "x 4.35\n", "x 0.30000000000000004\n", "x 9007199254740993.0\n",
    "x + y\n", "x - y\n", "x * y\n", "x / y\n", "x // y\n", "x % y\n", "x & y\n", "x | y\n", "x ^ y\n", "x << y\n", "x >> y\n", "x == y\n", "x != y\n", "x < y\n", "x <= y\n",
    "x > y\n", "x >= y\n", "x in y\n", "x not in y\n", "x not y\n", "x and y\n", "x or y\n", "x == y == z\n", "x < y < z\n", "x in y in z\n", "x == y < z\n", "x + y + z\n", "x or y or z\n",
    "x and y or z\n", "x or y and z\n", "not x == y\n", "x == not y\n", "x + - y\n", "a + b * c - d / e\n", "x | y ^ z & w\n", "a << b + c\n", "x not in\n", "x not\n", "x ==\n", "x +\n", "+\n", "*\n",
    "'a' + 'b'\n", "'a' + 'b' + 'c'\n", "'a' + x + 'b'\n", "'a' 'b'\n", "'a' + 'b' 'c'\n", "r'a' + 'b'\n", "'é' + '😀'\n", "'a'\n", "'''a\nb'''\n", "\"a\" + \"b\"\n",
    "x = (1 +\n  2)\n", "x = [\n  1,\n  2,\n]\n", "f(\n  a,\n  b,\n)\n", "x = 1 \\\n  + 2\n",
    "...\n", "x = ...\n", "x: ...\n", "def f(x: ...):\n  pass\n",
    "x: int\n", "x: int = 1\n", "x: List[int] = []\n", "x: int | None = None\n", "x: Dict[str, List[int]]\n", "x: dict[str: int]\n", "x: {'a': int}\n", "x: [int, str]\n", "x: ()\n", "x: 'a'\n",
    "x: int += 1\n", "x.y: int = 1\n", "x[1]: int = 1\n", "x, y: int = 1, 2\n", "x: int, y: int\n", "x: \n", "x: 1\n", "x: int | \n", "x: List[\n", "x: List[int\n", "x: List[]\n", "x: List[int,]\n",
    "x: int  #: doc\n", "x = 1  #: doc\n", "#: doc\nx = 1\n", "#: a\n#: b\nx = 1\n", "#: a\n\nx = 1\n", "#: a\n# b\nx = 1\n", "x = 1\n#: a\n", "x: int\n#: doc\n", "y = 1\n#: doc\nx: int\n",
    "def f():\n  #: doc\n  x = 1\n", "def f():\n  x = 1  #: doc\n", "def f():\n  pass\n  #: doc\nx = 1\n", "#: doc\ndef f():\n  pass\n", "x = 1; y = 2  #: doc\n", "x = (1,  #: doc\n  2)\n",
    "type X = int\n", "type X[T] = List[T]\n", "type X[T, T] = int\n", "type X = \n", "type = 1\n", "type\n", "type X\n", "type X Y\n", "type X[] = int\n", "type X[T = int\n", "type X[T,] = int\n", "x = type\n",
    "cast(int, x)\n", "cast(int, x,)\n", "cast(List[int], x)\n", "cast(x)\n", "cast()\n", "cast(int x)\n", "cast(int, x\n", "isinstance(x, int)\n", "isinstance(x, int | str)\n", "isinstance(x)\n", "isinstance\n",
    "cast = 1\n", "x = cast\n",
    "x = (\n", "x = )\n", "x = ]\n", "x = }\n", "x = {\n", "x = [\n", ")\n", "]\n", "}\n", "x = 1 2\n", "x = = 1\n", "= 1\n", "x =\n", "1 = x\n", "f() = 1\n", "x y\n", "x\ny\n", "x;;y\n",
    "if\n", "def\n", "for\n", "return return\n", "x = $\n", "x = ?\n", "x = `a`\n", "x = @\n", "x = 'a\n", "x = \"a\n", "$ x\n", "\\\n", "x \\ y\n", "  x\n", "x\n  y\n", "if x:\n    pass\n  pass\n",
    "if x:\n\tpass\n", "def f():\n  x = 1\n   y = 2\n", "def f():\n  pass\nx\n  y\n", "if x:\n  pass\n\n\n  y\n",
    "x = 1 if 2\n", "x = 1 if 2 else\n", "x = 1 if 2 else 3 if 4 else 5\n", "x = (1 if 2 else 3)\n", "x = [1 if 2 else 3]\n", "x = 1 if 2 else lambda: 3\n",
    "x.y(z)[w].v\n", "f(x)(y)(z)\n", "f(x).g(y)\n", "x[1][2][3]\n", "x[f(1)]\n", "f(x=1, y=2)\n", "f(x = 1)\n", "f((x) = 1)\n", "f(x=)\n", "f(=1)\n", "f(1=2)\n", "f(x.y=1)\n", "f(*)\n", "f(**)\n", "f(a b)\n", "f(a,, b)\n", "f(a\n",
    "x = 1 # c\n", "# c\nx = 1\n", "x = 1\n# c", "x = (1 # c\n  )\n",
    "\ufeffx = 1\n", "x = 'é'\n", "é\n", "x\u00a0= 1\n", "x = 1\x00\n", "\x01\n",
]
# the parser stops reporting after five errors of its own (the lexer's are not counted)
stmts += [
    "x = 1,\n" * 10, "'a' 'b'\n" * 8, "import x\n" * 9, "x = 1,\n" * 3 + "$ $ $ $ $ $ $ $\n" + "'a' 'b'\n" * 4, "$ $ $ $ $ $ $ $ $ $\n", "x = [1 2]\ny = (3 4)\nz = {5 6}\n" * 3,
    "if x:\n  pass\n  y = 1,\n  z = 2,\n" * 4, "f(x for x in y)\n" * 8, "assert x\ndel y\nraise z\ntry\nwhile q\nis r\nclass A\n", "a == b == c\n" * 8,
    "x = 1 if 2\n" * 8, "{1: 2,,}\n" * 3, "x: int\n" + "x: int += 1\n" * 8, "def f(x,):\n  pass\n" * 2 + "x = (1,\n" * 6,
]
# printing (NodePrinter and toString): abbreviation of long argument lists, control characters, tuples
stmts += [
    "f(1, 2, 3, 4, 5, 6)\n", "f(aaaaaaaaaaaaaaaa, bbbbbbbbbbbbbbbbbbbbbbb, c)\n", "f(1, 2, 3, 4, 5)\n", "f(1, 2, 3, 4)\n", "[1,2,3,4,5,6,7]\n", "(1,2,3,4,5)\n", "[aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa, b]\n",
    "x = (1,)\n", "(1,)\n", "[1]\n", "()\n", "((1,),)\n", "1 = x\n", "f(x) = 1\n", "[a, f(x)] = y\n", "a + b = c\n", "-a = b\n", "not a = b\n", "a.b = 1\n", "(a, 1) = x\n",
    "'\x1f' = 1\n", "'\x01\x02' + x = 1\n", "'a\\tb\\n' = 1\n", "'\"' = 1\n", "\"\\\\\" = 1\n", "'\r' = 1\n", "'\t' = 1\n", "'é😀' = 1\n", "r'\\n' = 1\n",
    "type X = int | str\n", "type X[T] = A | B[T]\n", "type X = List[int | str]\n", "x: int | str = 1\n", "def f(a: int | str, b: List[int] = [], *c: int, **d: str) -> int | None:\n  pass\n",
    "cast(int | str, a + b) = 1\n", "isinstance(a, b | c) = 1\n", "lambda a, b=1, *c, **d: a = 1\n", "lambda: (1, 2) = 1\n", "[x for x in y if z] = 1\n", "{k: v for k, v in x if y} = 1\n", "{1: 2, 3: 4} = 1\n",
    "x[1:2:3] = 1\n", "x[:] = 1\n", "x[::2] = 1\n", "(a if b else c) = 1\n", "x.y.z = 1\n", "x[1][2] = 1\n", "f(a, *b, c=1, **d) = 1\n", "f(a=1) = 2\n", "... = 1\n", "1.5 = 1\n", "1e10 = 1\n", "123456789012345678901234567890 = 1\n", "-5 = 1\n",
    "load('a', x='b', y='y')\n", "if a:\n  pass\nelif b:\n  pass\nelif c:\n  pass\nelse:\n  pass\n", "if a:\n  pass\nelse:\n  if b:\n    pass\n", "for x, y in z:\n  break\n  continue\n", "def f[T, U](x: T) -> U:\n  return\n  return 1, 2\n",
    "x: int\n", "x += 1\n", "x <<= 1\n", "x: int = 1\n",
]
exprs = ["1", "x", "x + y", "x, y", "x,", "(x, y)", "f(x)", "[1, 2]", "x if y else z", "lambda: x", "not x", "-1", "x for x in y", "", " ", "\n", "#c\nx", "x\n", "x\n\n", "x y", "x)", "(x", "1 +", "...", "x:", "cast(int, x)", "x\n#: doc\n", "#: doc\nx\n"]
types = ["int", "List[int]", "int | str", "Dict[str, List[int]]", "list[int]", "x", "", "1", "[int]", "{'a': int}", "()", "...", "int |", "int | 1", "List[", "List[int", "List[int,]", "List[]", "'a'", "x.y", "x[1]", "int,", "int, str", "(int)", "lambda: x", "a b", "A[B[C]]", "A[[B, C], D]", "A[{'k': B}]", "A[(), B]", "A[..., B]", "A['s', B]", "A[1]", "Callable[[int], str]"]

small = []
for s in stmts:
    small.append(case(s))
    small.append(case(s, True, True))
    small.append(case(s, False, False))
    small.append(case(s, False, True, True))
for e in exprs:
    for ts in (True, False):
        small.append(case(e, False, ts, False, 1))
        small.append(case(e, False, ts, True, 1))
for t in types:
    for ts in (True, False):
        small.append(case(t, False, ts, False, 2))
        small.append(case(t, False, ts, True, 2))
frags = ["x", "y", "f", "_a", "1", "1.5", "0x1f", "'s'", "\"t\"", "r'u'", "None", "True", "def", "if", "else", "elif", "for", "in", "not", "and", "or", "lambda", "return", "pass", "break", "load", "cast", "isinstance", "type",
         ":", ",", ".", "(", ")", "[", "]", "{", "}", "=", "==", "+=", "+", "-", "*", "**", "/", "//", "%", "<", ">", "<=", "|", "&", "^", "~", "->", ";", "...", "#c", "#: d", "\n", "\n  ", "\n    ", "\n\n", " ", "\t", "$"]
for _ in range(4000):
    toks = [random.choice(frags) for _ in range(random.randint(1, 18))]
    small.append(case(" ".join(toks) if random.random() < .6 else "".join(toks) + "\n", random.random() < .1, random.random() < .8, random.random() < .2, random.choice([0, 0, 0, 0, 1, 2])))

files = subprocess.run(["git", "ls-files"], cwd=clone, capture_output=True, text=True, check=True).stdout.split("\n")
star = [f for f in files if f.endswith((".bzl", ".star", ".bazel")) or os.path.basename(f) in ("BUILD", "WORKSPACE")]
corpus = []
for f in star:
    src = clean(open(os.path.join(clone, f), "rb").read().decode("utf-8", "replace"))
    corpus.append(case(src))
    corpus.append(case(src, True, False))
    if len(src) <= 5000:
        for _ in range(3):
            kind = random.choice(["cut", "change", "delete", "swap", "insert"])
            if kind == "cut":
                s = src[: random.randint(0, len(src))]
            elif kind == "change":
                i = random.randrange(max(1, len(src)))
                s = src[:i] + random.choice(frags) + src[i + 1:]
            elif kind == "delete":
                i = random.randrange(max(1, len(src)))
                s = src[:i] + src[i + random.randint(1, 8):]
            elif kind == "swap":
                lines = src.split("\n")
                if len(lines) > 2:
                    a, b = random.randrange(len(lines)), random.randrange(len(lines))
                    lines[a], lines[b] = lines[b], lines[a]
                s = "\n".join(lines)
            else:
                i = random.randrange(max(1, len(src)))
                s = src[:i] + random.choice(frags) + src[i:]
            corpus.append(case(s, False, random.random() < .8, random.random() < .15))

# Starlark in Bazel's own Java tests: every string literal of the syntax and eval tests (the parser and
# resolver tests pass their sources as literals), as a file and as an expression.
import re, glob
literal = re.compile(r'"((?:[^"\\\n]|\\.)*)"')
tests = []
for pattern in ("src/test/java/net/starlark/java/syntax/*.java", "src/test/java/net/starlark/java/eval/*.java"):
    tests += glob.glob(os.path.join(clone, pattern))
seen = set()
for f in sorted(tests):
    for m in literal.finditer(open(f, encoding="utf-8", errors="replace").read()):
        try:
            text = json.loads('"' + m.group(1) + '"')
        except ValueError:
            continue
        text = clean(text)
        if 2 <= len(text) <= 600 and text not in seen:
            seen.add(text)
            corpus.append(case(text + ("\n" if not text.endswith("\n") else "")))
            corpus.append(case(text, False, True, False, 1))

def write(name, rows):
    with open(os.path.join(out, name), "w") as fh:
        for r in rows:
            fh.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(name, len(rows), os.path.getsize(os.path.join(out, name)))

write("inputs-small.jsonl", small)
write("inputs-corpus.jsonl", corpus)
