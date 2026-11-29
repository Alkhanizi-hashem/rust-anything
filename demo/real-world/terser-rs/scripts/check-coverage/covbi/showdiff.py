#!/usr/bin/env python3
"""showdiff.py diff_TAG.jsonl [N] [filter]: print the differing cases (expression, Terser's output, Rust's output)."""
import json, sys
n = int(sys.argv[2]) if len(sys.argv) > 2 else 30
flt = sys.argv[3] if len(sys.argv) > 3 else None
k = 0
for l in open(sys.argv[1]):
    d = json.loads(l)
    code = d['case']['code']
    if flt and flt not in code: continue
    o = d['case']['options']['compress']
    print('%s [%s unsafe=%s es=%s]' % (code, d['why'], o.get('unsafe'), o.get('builtins_ecma')))
    print('   js  :', json.dumps(d['js']))
    print('   rust:', json.dumps(d['rust']))
    k += 1
    if k >= n: break
