#!/usr/bin/env python3
"""Inputs for the lexer port: python3 gen_lexer_inputs.py <bazel clone> <out folder>.

Writes `inputs-small.jsonl` (hand-written edge cases and random token soup, committed with the
crate) and `inputs-corpus.jsonl` (every Starlark file of the clone, in both option sets, plus
mutated copies of the small ones: cut off, one character changed, tabs, CRLF; large, not committed).
"""
import json, random, subprocess, sys, os

clone, out = sys.argv[1], sys.argv[2]
os.makedirs(out, exist_ok=True)
random.seed(20261129)

def case(src, ascii_only=False, type_syntax=True):
    return {"fn": "tokens", "args": [src, ascii_only, type_syntax]}

def clean(s):
    # lone surrogates cannot be written as JSON
    return s.encode("utf-16", "surrogatepass").decode("utf-16", "replace")

small = []
hand = [
    "", "\n", "\n\n", " ", "  \n", "x", "x\n", "x = 1\n", "def f():\n  pass\n", "def f():\n  if x:\n    pass\n  y\n",
    "def f():\n    pass\n  z\n", "if x:\n\tpass\n", "x = (1,\n  2)\n", "x = [\n  1,\n\n  2,\n]\n", ")\n", "]\n", "}\n",
    "(\n", "((((", "x = 'a\n", "x = \"a", "x = 'a\\", "x = r'a\\", "x = r\"a\\\n", "x = r'a\\\r\nb'\n",
    "x = '''a\nb'''\n", "x = '''a\nb", "x = \"\"\"a'b\"\"c\"\"\"\n", "x = '\\n\\t\\r\\a\\b\\f\\v\\\\\\'\\\"'\n",
    "x = '\\0\\1\\12\\123\\377\\400\\777'\n", "x = '\\x41\\u1234\\U0001F600\\N{x}\\q'\n", "x = 'a\\\nb'\n", "x = 'a\\\r\nb'\n",
    "x = 'a\\\rb'\n", "x = 'é😀'\n", "x = r'é😀\\n'\n", "x = '''é\n😀'''\n", "é = 1\n", "x = 😀\n", "x = \u00a0 1\n",
    "0", "00", "007", "0755", "0x", "0xg", "0x1F", "0X1f", "0xFFFFFFFFFFFFFFFFFFFF", "0o", "0o17", "0O8", "0o89", "0b", "0b101",
    "0B2", "0b1020", "1", "12", "2147483647", "2147483648", "9223372036854775807", "9223372036854775808",
    "123456789012345678901234567890", "1.", ".5", "1.5", "1e5", "1E5", "1e+5", "1e-5", "1e", "1e+", "1.e3", "0.0", "0e0", "0e",
    "1e400", "1e-400", "1.7976931348623157e308", "4.9e-324", "00.5", "0.5.5", "1..2", "1...2", "a...b", "a.b", "...", "..", ".",
    "x.5", "5x", "5_0", "0_0",
    "a==b", "a!=b", "a>=b", "a<=b", "a+=b", "a-=b", "a*=b", "a/=b", "a%=b", "a^=b", "a&=b", "a|=b", "a//=b", "a>>=b", "a<<=b",
    "a**b", "a**=b", "a//b", "a>>b", "a<<b", "a->b", "a~b", "a!b", "a=", "a==", "a<=", "a>>", "a>>=", "a//", "a//=", "**", "=", "==", "<=",
    "a$b", "a?b", "a`b", "@", "\\", "\\\n", "\\\r\n", "x = 1 \\\n  + 2\n", "x \\ y", "x = 1 \\ \n",
    "# c\n", "# c", "#", "#\n", "x # c\n", "x\n# c\ny\n", "def f():\n  # c\n  pass\n", "def f():\n  pass\n# c\n  pass\n",
    "#: doc\n", "#: doc", "#:", "#:\n#: two\n", "#: a\n\n#: b\n", "#: a\n# plain\n#: b\n", "x = 1 #: trailing\n", "x = (1 #: in paren\n)\n",
    "#: a\nx = 1\n", "def f():\n  #: a\n  #: b\n  pass\n", "#: a\r\n#: b\r\n", "  #: indented\nx\n", "x = [\n#: in\n]\n",
    "load('a', 'b')\n", "cast(x)\n", "isinstance(x, y)\n", "def f(x: int) -> str:\n  pass\n", "lambda x: x", "and as assert break class continue def del elif else except finally for from global if import in is lambda load nonlocal not or pass raise return try while with yield",
    "x\r\ny\r\n", "x\ry\r", "def f():\r\n  pass\r\n", "x = (1,\r\n 2)\r\n", "if x:\n  y\n\n\n  z\n", "if x:\n  y\n    z\n", "if x:\n    y\n  z\n",
    "if x:\n  if y:\n    z\nw\n", "   x\n", "   x\ny\n", "\t\tx\n", "  \t x\n", "x = 1\n  \n  \n", "x\n  \n    \n", "\n  x\n", "\f x\n", "\v x\n",
    "x\x00y", "\x01", "x\u2028y", "\ufeffx", "x\u200by",
]
small += [case(h) for h in hand]
for h in hand:
    small.append(case(h, True, True))
    small.append(case(h, False, False))
frags = ["x", "foo", "_a1", "def", "if", "else", ":", "(", ")", "[", "]", "{", "}", ",", ".", "...", "=", "==", "<=", ">>=", "//=", "**", "-", "->",
         "'s'", "\"t\"", "r'u'", "'''v'''", "'a\\n'", "'é'", "1", "0x1f", "0755", "1.5", "1e9", "#c", "#:d", "\n", "\n  ", "\n    ", "\n\n", " ", "\t", "\r\n", "\\\n", "$", "😀"]
for _ in range(2500):
    small.append(case("".join(random.choice(frags) for _ in range(random.randint(1, 14))), random.random() < .2, random.random() < .8))

files = subprocess.run(["git", "ls-files"], cwd=clone, capture_output=True, text=True, check=True).stdout.split("\n")
star = [f for f in files if f.endswith((".bzl", ".star", ".bazel")) or os.path.basename(f) in ("BUILD", "WORKSPACE")]
corpus = []
for f in star:
    src = clean(open(os.path.join(clone, f), "rb").read().decode("utf-8", "replace"))
    corpus.append(case(src))
    corpus.append(case(src, True, False))
    if len(src) <= 6000:
        for _ in range(3):
            kind = random.choice(["cut", "change", "tabs", "crlf", "delete"])
            if kind == "cut":
                s = src[: random.randint(0, len(src))]
            elif kind == "change":
                i = random.randrange(max(1, len(src)))
                s = src[:i] + random.choice(frags) + src[i + 1:]
            elif kind == "tabs":
                s = src.replace("  ", "\t", random.randint(1, 5))
            elif kind == "crlf":
                s = src.replace("\n", "\r\n")
            else:
                i = random.randrange(max(1, len(src)))
                s = src[:i] + src[i + random.randint(1, 5):]
            corpus.append(case(s, random.random() < .2, random.random() < .8))

def write(name, rows):
    with open(os.path.join(out, name), "w") as fh:
        for r in rows:
            fh.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(name, len(rows), os.path.getsize(os.path.join(out, name)))

write("inputs-small.jsonl", small)
write("inputs-corpus.jsonl", corpus)
