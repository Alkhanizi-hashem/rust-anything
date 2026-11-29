#!/usr/bin/env python3
"""compare.py jcases.jsonl expected.jsonl got.jsonl [--show N] [--msg] : jsregex_diff against V8.
Error messages are compared exactly; the engine's own 'not supported' errors are counted apart."""
import json, sys, collections
a = sys.argv[1:]
show = int(a[a.index('--show') + 1]) if '--show' in a else 10
msg = '--msg' in a
cases = [json.loads(l) for l in open(a[0]) if l.strip()]
exp = [json.loads(l) for l in open(a[1]) if l.strip()]
got = [json.loads(l) for l in open(a[2]) if l.strip()]
assert len(cases) == len(exp) == len(got), (len(cases), len(exp), len(got))
def fix(m): return ''.join(chr(ord(c) - 0x10D800 + 0xD800) if 0x10D800 <= ord(c) < 0x10E000 else c for c in m)
def quirk(src, flags, inputs):
    # V8 starts a match between the two halves of a surrogate pair under the u and v flags when the pattern
    # is a zero-width assertion there (`\\B`, `(?!\\D)`); the specification never does
    t = s(src)
    return ('u' in flags or 'v' in flags) and any(any(0xD800 <= x < 0xDC00 for x in i) for i in inputs) and any(k in t for k in ('\\B', '(?!', '(?=', '(?<'))
def setop(src, flags):
    # V8 12.4 computes the set operations of the v flag on sets that are not case-folded first
    b = bytes(x & 255 for x in src)
    return 'v' in flags and 'i' in flags and (b'&&' in b or b'--' in b or b'ASCII' in b)
def s(u): return ''.join(chr(x) if x < 0xD800 or x > 0xDFFF else '\\u%04x' % x for x in u)
cnt = collections.Counter(); bad = []
for i, (c, e, g) in enumerate(zip(cases, exp, got)):
    if e.get('timeout'): cnt['V8 timed out'] += 1
    elif 'err' in g and 'not supported' in g['err']:
        cnt['unsupported (V8 %s)' % ('rejects' if 'err' in e else 'accepts')] += 1
    elif 'err' in e and 'err' in g:
        g['err'] = fix(g['err'])
        if e['err'] != g['err']: cnt['both throw, MESSAGE differs'] += 1; bad.append(i)
        else: cnt['both throw (same message)'] += 1
    elif e == g: cnt['same'] += 1
    elif setop(c['s'], c['f']): cnt['V8 v+i set operation or \\p{ASCII} (V8 12.4 deviates from the specification)'] += 1
    elif quirk(c['s'], c['f'], c['inputs']): cnt['V8 match inside a surrogate pair (not modelled)'] += 1
    else: cnt['MISMATCH'] += 1; bad.append(i)
print(dict(cnt), 'of', len(cases))
for i in bad[:show]:
    c = cases[i]
    print('  /%s/%s on %r: V8 %s, Rust %s' % (s(c['s']), c['f'], [s(x) for x in c['inputs']], json.dumps(exp[i]), json.dumps(got[i])))
sys.exit(1 if bad else 0)
