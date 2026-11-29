#!/usr/bin/env python3
"""groupdiff.py diff_TAG.jsonl [skip-regex]: counts of differing cases per (callee, kind), with one example each."""
import json, sys, re, collections
skip = re.compile(sys.argv[2]) if len(sys.argv) > 2 else None
g = collections.OrderedDict()
for l in open(sys.argv[1]):
    d = json.loads(l)
    code = d['case']['code']
    if skip and skip.search(code): continue
    m = re.findall(r'\.(\w+)\(', code)
    key = (m[-1] if m else code[12:30], d['why'])
    g.setdefault(key, []).append(d)
for key, v in sorted(g.items(), key=lambda kv: -len(kv[1])):
    d = v[0]
    print('%4d %-22s %-9s e.g. %s\n         js=%s rust=%s' % (len(v), key[0], key[1], d['case']['code'][:110], json.dumps(d['js'])[:90], json.dumps(d['rust'])[:110]))
