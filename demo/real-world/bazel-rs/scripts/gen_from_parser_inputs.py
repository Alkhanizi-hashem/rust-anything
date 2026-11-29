#!/usr/bin/env python3
"""Inputs for the node printer, resolver and program ports, made from the parser's: python3
gen_from_parser_inputs.py <printer|resolver|program> <folder with inputs-small.jsonl and inputs-corpus.jsonl of
gen_parser_inputs.py> <out folder>. Every file-mode source of the parser's inputs, with the options each
unit takes."""
import json, sys, os, random

unit, src, out = sys.argv[1:4]
program = unit == "program"
if program:
    unit = "resolver"   # the same sources and option sets, with a mode added at the end
os.makedirs(out, exist_ok=True)
random.seed(7)

def convert(name):
    rows, seen = [], set()
    for line in open(os.path.join(src, name)):
        a = json.loads(line)["args"]
        source, ascii_only, type_syntax, tolerate, mode = a
        if mode != 0:
            continue
        if unit == "printer":
            args = [source, type_syntax, tolerate]
        else:
            # resolveTypeSyntax, loadBindsGlobally, allowToplevelRebinding, requireLoadStatementsFirst
            variants = [(True, False, False, True), (False, False, False, True), (True, True, True, False), (True, False, False, False)]
            v = variants[hash(source) % len(variants)] if False else random.choice(variants)
            args = [source, type_syntax, tolerate, *v]
        key = json.dumps(args, ensure_ascii=False)
        if key not in seen:
            seen.add(key)
            rows.append({"fn": "print" if unit == "printer" else "resolve", "args": args})
    return rows

for name, target in (("inputs-small.jsonl", "inputs-small.jsonl"), ("inputs-corpus.jsonl", "inputs-corpus.jsonl")):
    rows = convert(name)
    if unit == "resolver" and name == "inputs-small.jsonl":
        # the recording of every source of the parser's set is large; the resolver's own programs below
        # carry the cases of interest
        rows = random.Random(5).sample(rows, min(len(rows), 700))
    if unit == "resolver" and name == "inputs-small.jsonl":
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        import resolver_extras
        variants = ((True, False, False, True), (False, False, False, True), (True, True, True, False), (True, False, False, False))
        for src_text, all_options in resolver_extras.sources(random.Random(11)):
            for v in (variants if all_options else variants[:1]):
                rows.append({"fn": "resolve", "args": [src_text, True, False, *v]})
    if program:
        rows = [{"fn": "compile", "args": r["args"] + [0]} for r in rows]
        if name == "inputs-small.jsonl":
            exprs = ["x", "x + y", "[x for x in y]", "[x for x in x]", "lambda: x", "lambda y: y + x", "len(x)", "G1", "G1 + z", "[lambda: i for i in range(3)]", "{k: v for k, v in a}", "x.y", "f(x)",
                     "f(x)[1]", "-1", "(a, b)", "nocand1", "itemz + itemy", "isinstance(x, int)", "cast(int, x)", "x if y else z", "[i for i in j for j in i]", "lambda *a, **k: (a, k)",
                     "lambda a, a: 1", "lambda: lambda: x", "a = 1", "1 = x", "[x for]", "x +", "", "  ", "x\n", "\nx\n", "f(a=1, a=2)", "f(*a, b)", "x[1:2]", "[x for x in y if z]", "#: doc\nG1\n", "G1 #: trailing\n", "(G1,\n#: d\n G2)\n", "#: a\n#: b\nlen\n"]
            for e in exprs:
                for v in ((True, False, False, True), (False, True, True, False)):
                    rows.append({"fn": "compile", "args": [e, True, False, *v, 1]})
            docs = ["#: a\n#: b\nx = 1\n", "#: orphan\n", "x = 1\n#: after\n", "def f():\n  #: in\n  x = 1\n", "#: a\ny = 1\n\n#: b\n\nx = 2\n", "x = 1  #: trailing\n#: next\n", "#: x\nload('a', 'b')\n",
                    "#: doc\nx, y = 1, 2\n", "#: a\ndef f(): pass\n", "#: a\nx: int\n", "load('a', 'x')\nload('b', 'y')\nload('a', 'z')\n", "load('a', x='y')\n", "load('a', 'x')\nx = 1\n", "x = f()\n", "x = 1\ny = 2\n", "def f():\n  x.y = 1\n",
                    "x = [1]\nx[0] = 2\n", "x = 1\ndef f():\n  return x\n", "x = f()\ndef g():\n  pass\n", "x += 1\n", "y = 1\nx += y\n"]
            for d in docs:
                for v in ((True, False, False, True), (True, True, True, False), (False, False, False, False)):
                    rows.append({"fn": "compile", "args": [d, True, False, *v, 0]})
    with open(os.path.join(out, target), "w") as fh:
        for r in rows:
            fh.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(target, len(rows), os.path.getsize(os.path.join(out, target)), flush=True)
