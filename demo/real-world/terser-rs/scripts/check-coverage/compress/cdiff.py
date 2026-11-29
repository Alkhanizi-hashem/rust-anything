#!/usr/bin/env python3
"""cdiff.py (coverage harness copy of diffbatch.py: scratch files in $WORK, compress_batch binary) cases.jsonl [--j 4] [--tag NAME]: each line {code, options, tag?}; compares Rust (compress_run --batch)
with Terser. Writes mismatches to diff_<tag>.jsonl."""
import json, subprocess, sys, os, threading, collections, time
H = os.path.dirname(os.path.abspath(__file__))
W = os.environ.get('WORK', '/tmp/cdiff-work')  # scratch files
os.makedirs(W, exist_ok=True)
args = sys.argv[1:]
def opt(n, d=None): return args[args.index(n)+1] if n in args else d
src = args[0]; J = int(opt('--j', '4')); TAG = opt('--tag', 'run')
BIN = opt('--bin', os.environ.get('CARGO_TARGET_DIR', 'target') + '/release/examples/compress_batch')
TIMEOUT = float(opt('--timeout', '60'))
lines = [l for l in open(src).read().split('\n') if l]
cases = [json.loads(l) for l in lines]
def mod_fallback(c):
    o = dict(c['options']); o['module'] = True
    return {'code': c['code'], 'options': o}
# JS side
jin = '%s/_js_in_%s.jsonl' % (W, TAG); jout = '%s/_js_out_%s.jsonl' % (W, TAG)
with open(jin, 'w') as f:
    for c in cases: f.write(json.dumps({'code': c['code'], 'options': c['options']}) + '\n')
# split the JS work too
def run_js(lo, hi, k):
    fi = '%s/_js_in_%s_%d.jsonl' % (W, TAG, k); fo = '%s/_js_out_%s_%d.jsonl' % (W, TAG, k)
    with open(fi, 'w') as f:
        for c in cases[lo:hi]: f.write(json.dumps({'code': c['code'], 'options': c['options']}) + '\n')
    subprocess.run(['node', H + '/run_code.mjs', fi, fo])
    return [json.loads(l) for l in open(fo)]
n = len(cases); chunk = (n + J - 1) // J
jres = [None] * J
def jw(k):
    jres[k] = run_js(k * chunk, min(n, (k+1) * chunk), k)
ts = [threading.Thread(target=jw, args=(k,)) for k in range(J)]
[t.start() for t in ts]
# Rust side: per chunk, one process batch with resume
def run_rust(lo, hi, out):
    i = lo
    while i < hi:
        p = subprocess.Popen([BIN, '--batch'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        end = min(hi, i + 150)  # a batch process keeps what it leaked (Rc cycles), so restart it often
        data = ''.join(json.dumps({'code': cases[j]['code'], 'options': cases[j]['options']}) + '\n' for j in range(i, end))
        th = threading.Thread(target=lambda: (p.stdin.write(data), p.stdin.close()))
        th.start()
        got = 0
        state = {'dl': time.time() + TIMEOUT}
        def wd():
            while p.poll() is None:
                if time.time() > state['dl']: p.kill(); return
                time.sleep(0.2)
        w = threading.Thread(target=wd); w.start()
        for line in p.stdout:
            try: r = json.loads(line)
            except Exception: continue
            out[i + got] = r; got += 1; state['dl'] = time.time() + TIMEOUT
        p.wait(); w.join(); th.join()
        i += got
        if i < end:
            out[i] = {'crash': True}; i += 1
rres = [dict() for _ in range(J)]
rt = [threading.Thread(target=run_rust, args=(k*chunk, min(n, (k+1)*chunk), rres[k])) for k in range(J)]
[t.start() for t in rt]; [t.join() for t in rt]; [t.join() for t in ts]
js = [r for part in jres for r in part]
rust = {}
for d in rres: rust.update(d)
cnt = collections.Counter(); bad = []
for i, c in enumerate(cases):
    j = js[i]; r = rust.get(i, {'crash': True})
    if r.get('crash') or r.get('panic'):
        cnt['CRASH' if r.get('crash') else 'PANIC'] += 1; bad.append((i, 'crash')); continue
    if 'error' in j and 'error' in r:
        if j['error'] == r['error']: cnt['both error (same)'] += 1
        else: cnt['error text differs'] += 1; bad.append((i, 'errtext'))
        continue
    if 'error' in j or 'error' in r:
        cnt['error mismatch'] += 1; bad.append((i, 'error')); continue
    if j['code'] == r['code']: cnt['match'] += 1
    else: cnt['MISMATCH'] += 1; bad.append((i, 'mismatch'))
print(TAG, dict(cnt), 'of', n)
with open('%s/diff_%s.jsonl' % (W, TAG), 'w') as f:
    for i, why in bad:
        f.write(json.dumps({'i': i, 'why': why, 'case': cases[i], 'js': js[i], 'rust': rust.get(i)}) + '\n')
