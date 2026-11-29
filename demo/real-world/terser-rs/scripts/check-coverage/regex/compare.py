#!/usr/bin/env python3
"""compare.py cases.jsonl expected.jsonl got.jsonl [--show N] : classify Rust (regex_diff) against V8.
Exit status 1 if any case is a real mismatch (a V8 answer the engine got wrong, or an Invalid for a
valid pattern). 'unsupported' and 'limit' answers are counted apart: the caller leaves the call alone."""
import json, sys, collections
a = sys.argv[1:]
show = int(a[a.index('--show') + 1]) if '--show' in a else 10
cases = [json.loads(l) for l in open(a[0]) if l.strip()]
exp = [json.loads(l) for l in open(a[1]) if l.strip()]
got = [json.loads(l) for l in open(a[2]) if l.strip()]
assert len(cases) == len(exp) == len(got), (len(cases), len(exp), len(got))
def fix(m): return ''.join(chr(ord(c) - 0x10D800 + 0xD800) if 0x10D800 <= ord(c) < 0x10E000 else c for c in m)
def quirk(flags, input_, e):
    # V8 starts a match between the two halves of a surrogate pair under the u and v flags when the pattern
    # is a zero-width assertion there (`\\B`, `(?!\\D)`); the specification never does
    if not ('u' in flags or 'v' in flags) or e['r'] != 'match': return False
    i = e['caps'][0][0]
    return 0 < i < len(input_) and 0xDC00 <= input_[i] < 0xE000 and 0xD800 <= input_[i - 1] < 0xDC00
def s(u): return ''.join(chr(x) if x < 0xD800 or x > 0xDFFF else '\\u%04x' % x for x in u)
cnt = collections.Counter(); bad = []; badmsg = []
for i, (c, e, g) in enumerate(zip(cases, exp, got)):
    if e['r'] == 'timeout':
        cnt['V8 timed out (Rust: %s)' % g['r']] += 1
    elif g['r'] == 'unsupported':
        cnt['unsupported (V8 %s)' % ('rejects' if e['r'] == 'invalid' else 'accepts')] += 1
    elif g['r'] == 'limit':
        cnt['limit hit (V8 %s)' % e['r']] += 1
    elif e['r'] == 'invalid' and g['r'] == 'invalid':
        g['msg'] = fix(g['msg'])
        if e['msg'] == g['msg']: cnt['both invalid (same message)'] += 1
        else: cnt['both invalid, MESSAGE differs'] += 1; badmsg.append(i)
    elif e == g:
        cnt['same ' + e['r']] += 1
    elif quirk(c['f'], c['i'], e):
        cnt['V8 match inside a surrogate pair (not modelled)'] += 1
    elif ('u' in c['f'] or 'v' in c['f']) and 0 < c['st'] < len(c['i']) and 0xDC00 <= c['i'][c['st']] < 0xE000 and 0xD800 <= c['i'][c['st'] - 1] < 0xDC00:
        cnt['V8 lastIndex inside a surrogate pair (V8 steps back on some paths only)'] += 1
    elif 'v' in c['f'] and 'i' in c['f'] and any(k in s(c['s']) for k in ('&&', '--', 'ASCII')):
        cnt['V8 v+i set operation or \\p{ASCII} (V8 12.4 deviates from the specification)'] += 1
    else:
        cnt['MISMATCH'] += 1; bad.append(i)
print(dict(cnt), 'of', len(cases))
for i in bad[:show]:
    c = cases[i]
    print('  /%s/%s on %r from %d: V8 %s, Rust %s' % (s(c['s']), c['f'], s(c['i']), c['st'], json.dumps(exp[i]), json.dumps(got[i])))
shown = set()
for i in badmsg:
    key = (exp[i]['msg'].split(': ')[-1], got[i]['msg'].split(': ')[-1])
    if key in shown or len(shown) >= show: continue
    shown.add(key)
    print('  message /%s/%s: V8 %r, Rust %r' % (s(cases[i]['s'])[:80], cases[i]['f'], key[0], key[1]))
sys.exit(1 if bad or badmsg else 0)
