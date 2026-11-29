#!/usr/bin/env python3
"""Inputs for the node printer and the resolver ports, made from the parser's: python3
gen_from_parser_inputs.py <printer|resolver> <folder with inputs-small.jsonl and inputs-corpus.jsonl of
gen_parser_inputs.py> <out folder>. Every file-mode source of the parser's inputs, with the options each
unit takes."""
import json, sys, os, random

unit, src, out = sys.argv[1:4]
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
    with open(os.path.join(out, target), "w") as fh:
        for r in rows:
            fh.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(target, len(rows), os.path.getsize(os.path.join(out, target)))
