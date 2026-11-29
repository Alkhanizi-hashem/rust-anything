#!/usr/bin/env python3
"""Inputs for the parser wire port (ParserWire.tree, exprTree, resolveTree and resolveExprTree): the sources of the parser's and the resolver's inputs.
Usage: gen_wire_inputs.py <parser inputs folder> <resolver inputs folder> <out folder>   (the folders gen_parser_inputs.py and
gen_from_parser_inputs.py resolver write)"""
import json, os, sys

parser_inputs, resolver_inputs, out = sys.argv[1:4]
os.makedirs(out, exist_ok=True)
UNIVERSALS = ["None", "True", "False", "len", "print", "range", "str", "int", "list", "dict", "type", "fail"]
PREDECLARED = ["native", "glob", "select", "depset", "provider"]
GLOBALS = ["G1", "G2", "existing"]
# The answers of the test module of ResolverDump, which the Java resolveTree resolves against.
answers = json.dumps({
    "names": {**{n: "UNIVERSAL" for n in UNIVERSALS}, **{n: "PREDECLARED" for n in PREDECLARED}, **{n: "GLOBAL" for n in GLOBALS}},
    "default": ["name '{}' is not defined", UNIVERSALS + PREDECLARED + GLOBALS, "nocand"],
})
DOCS = ["#: a\nx = 1\n#: b\nx = 2\n", "#: a\nx = 1\n#: b\ny = 2\n#: c\nx = 3\n", "#: a\nG1 = 1\n#: b\nG1 = 2\n",
        "#: first\nx = 1\ny = 2\n#: second\nx = 3\n", "#: a\nx: int = 1\n#: b\nx: int = 2\n"]
EXPR_OPTION_SETS = [(True, False, False, True), (False, True, True, False)]
OPTION_SETS = [(True, False, False, True, True, False), (True, False, True, False, True, False), (True, False, True, True, True, True)]

def rows_of(folder, name):
    rows, seen = [], set()
    def add(fn, args):
        key = json.dumps([fn, args])
        if key not in seen:
            seen.add(key)
            rows.append({"fn": fn, "args": args})
    for line in open(os.path.join(parser_inputs, name)):
        source, ascii_only, type_syntax, tolerate, mode = json.loads(line)["args"]
        if mode == 0:
            add("tree", [source, ascii_only, type_syntax, tolerate])
        else:
            add("exprTree", [source, ascii_only, type_syntax, tolerate, mode])
        if mode != 0:
            for o in EXPR_OPTION_SETS:
                add("resolveExprTree", [source, ascii_only, type_syntax, tolerate, *o, answers, mode])
    for line in open(os.path.join(resolver_inputs, name)):
        a = json.loads(line)["args"]
        add("resolveTree", [a[0], False] + a[1:] + [answers])
    if name == "inputs-small.jsonl":
        for s in DOCS:
            for o in OPTION_SETS:
                add("resolveTree", [s, False, *o, answers])
    return rows

for name in ("inputs-small.jsonl", "inputs-corpus.jsonl"):
    rows = rows_of(None, name)
    with open(os.path.join(out, name), "w") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(name, len(rows), file=sys.stderr)
