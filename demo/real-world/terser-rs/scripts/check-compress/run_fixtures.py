#!/usr/bin/env python3
"""Runs fixture_run over cases.jsonl (resuming after a crash/timeout) and compares with Terser's own
output (jsout) and the fixture's expect. Usage: run_fixtures.py [--bin PATH] [--filter SUBSTR] [--json OUT]"""
import json, subprocess, sys, os, collections, threading, time
H = os.path.dirname(os.path.abspath(__file__))
args = sys.argv[1:]
def opt(name, default=None):
    if name in args:
        return args[args.index(name)+1]
    return default
BIN = opt('--bin', '/tmp/agents/comp/core/target/release/examples/fixture_run')
FILT = opt('--filter')
OUT = opt('--json', H + '/fixture_results.json')
TIMEOUT = float(opt('--timeout', '20'))
cases = [json.loads(l) for l in open(H + '/cases.jsonl')]
todo = [i for i, c in enumerate(cases) if 'skip' not in c and 'unsupported' not in c and (not FILT or FILT in c['file'] or FILT in c['name'])]
results = {}
lines = open(H + '/cases.jsonl').read().split('\n')
def run_from(start_i):
    """Runs cases from index start_i on; returns when done or on crash/timeout (returns the crashed idx)."""
    p = subprocess.Popen([BIN, '--from', str(start_i)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, bufsize=1)
    data = '\n'.join(lines)
    t = threading.Thread(target=lambda: (p.stdin.write(data), p.stdin.close()))
    t.start()
    cur = None
    last = time.time()
    state = {'cur': None, 'deadline': time.time()+TIMEOUT}
    def watchdog():
        while p.poll() is None:
            if time.time() > state['deadline']:
                p.kill(); state['timeout'] = True; return
            time.sleep(0.2)
    w = threading.Thread(target=watchdog); w.start()
    for line in p.stdout:
        try: r = json.loads(line)
        except Exception: continue
        if r.get('start'):
            state['cur'] = r['i']; state['deadline'] = time.time()+TIMEOUT
        else:
            results[r['i']] = r; state['cur'] = None
    p.wait(); w.join()
    return state['cur'], state.get('timeout')
start = 0
while True:
    cur, to = run_from(start)
    if cur is None:
        break
    results[cur] = {'i': cur, 'crash': 'timeout' if to else 'crash(signal %s)' % 'abort/stack'}
    start = cur + 1
cnt = collections.Counter()
fails = []
for i in todo:
    c = cases[i]; r = results.get(i)
    if r is None:
        cnt['no result'] += 1; fails.append((i, 'noresult')); continue
    if 'crash' in r: cnt['crash'] += 1; fails.append((i, r['crash'])); continue
    if 'panic' in r: cnt['panic'] += 1; fails.append((i, 'panic')); continue
    if 'error' in r:
        if 'jserror' in c: cnt['both error'] += 1; continue
        cnt['error'] += 1; fails.append((i, 'error: ' + r['error'][:150])); continue
    code = r['code']
    js = c.get('jsout')
    if js is None: cnt['js failed'] += 1; fails.append((i, 'js failed')); continue
    if code == js:
        cnt['match js'] += 1
        if c.get('expect') is not None and code != c['expect']: cnt['(js != expect)'] += 1
    else:
        cnt['MISMATCH'] += 1; fails.append((i, 'mismatch'))
print(dict(cnt), 'of', len(todo))
json.dump({'fails': fails, 'results': {str(k): v for k, v in results.items()}}, open(OUT, 'w'))
byfile = collections.Counter(cases[i]['file'] for i, _ in fails)
print(sorted(byfile.items(), key=lambda x: -x[1])[:40])
