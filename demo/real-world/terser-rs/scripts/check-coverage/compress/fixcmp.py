#!/usr/bin/env python3
"""fixcmp.py cases.jsonl [--bin fixture_run]: runs mkfixtures.mjs (Terser, the harness route) and examples/fixture_run
(Rust `compress_with`) on the same {input, options, mangle} lines and compares. Prints the summary and the differences."""
import json, subprocess, sys, os
H = os.path.dirname(os.path.abspath(__file__))
src = sys.argv[1]
BIN = sys.argv[sys.argv.index('--bin') + 1] if '--bin' in sys.argv else os.environ.get('CARGO_TARGET_DIR', '/tmp/agents/covcp/target') + '/release/examples/fixture_run'
tmp = src + '.js.jsonl'
subprocess.run(['node', H + '/mkfixtures.mjs', src, tmp], check=True)
cases = [json.loads(l) for l in open(tmp) if l.strip()]
p = subprocess.run([BIN], input=''.join(json.dumps(c) + '\n' for c in cases), capture_output=True, text=True, timeout=600)
res = {}
for l in p.stdout.split('\n'):
    if l.strip():
        r = json.loads(l); res[r['i']] = r
same = diff = 0
for i, c in enumerate(cases):
    r = res.get(i, {'error': '<no output>'})
    js = c.get('jsout') if 'jsout' in c else 'ERR ' + c.get('jserror', '')
    rs = r['code'] if 'code' in r else 'ERR ' + r.get('error', '')
    if js == rs: same += 1
    else:
        diff += 1
        print('DIFF', json.dumps(c.get('options'))[:200], json.dumps(c['input'])[:200]); print('  JS  :', js[:300]); print('  RUST:', rs[:300])
print('fixcmp: same', same, 'different', diff, 'of', len(cases))
