#!/usr/bin/env python3
"""Inputs for the parser wire port (ParserWire.tree): the file-mode sources of the parser's inputs.
Usage: gen_wire_inputs.py <folder with inputs-small.jsonl and inputs-corpus.jsonl of gen_parser_inputs.py> <out folder>"""
import json, os, sys

src, out = sys.argv[1:3]
os.makedirs(out, exist_ok=True)
for name in ("inputs-small.jsonl", "inputs-corpus.jsonl"):
    seen, rows = set(), []
    for line in open(os.path.join(src, name)):
        source, ascii_only, type_syntax, tolerate, mode = json.loads(line)["args"]
        if mode != 0:
            continue
        args = [source, ascii_only, type_syntax, tolerate]
        key = json.dumps(args)
        if key not in seen:
            seen.add(key)
            rows.append({"fn": "tree", "args": args})
    with open(os.path.join(out, name), "w") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(name, len(rows), file=sys.stderr)
