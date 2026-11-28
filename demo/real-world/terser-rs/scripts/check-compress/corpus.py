#!/usr/bin/env python3
"""Compares Rust and Terser on the corpus with each compress option set (mangle: false).
Usage: corpus.py [--sets name,name] [--dirs real,snip,lib,big] [--j 4] [--timeout 120]"""
import json, subprocess, sys, os, glob, collections, concurrent.futures as cf, time
H = os.path.dirname(os.path.abspath(__file__))
args = sys.argv[1:]
def opt(n, d=None): return args[args.index(n)+1] if n in args else d
BIN = opt('--bin', '/tmp/agents/comp/core/target/release/examples/compress_run')
SETS = {
 'default': {},
 'passes2': {'passes': 2},
 'toplevel': {'toplevel': True},
 'unsafe': {'unsafe': True},
 'unsafe_all': {'unsafe': True, 'unsafe_comps': True, 'unsafe_math': True, 'unsafe_proto': True, 'unsafe_regexp': True, 'unsafe_undefined': True, 'unsafe_methods': True},
 'pure_getters': {'pure_getters': True},
 'keep_fargs_false': {'keep_fargs': False},
 'keep_fnames': {'keep_fnames': True},
 'ecma2020': {'ecma': 2020},
 'hoist': {'hoist_funs': True, 'hoist_vars': True},
 'no_reduce_vars': {'reduce_vars': False},
 'no_collapse': {'collapse_vars': False},
 'no_inline': {'inline': False},
 'no_sequences': {'sequences': False},
 'booleans_int': {'booleans_as_integers': True},
 'drop_console': {'drop_console': True},
 'max': {'passes': 3, 'toplevel': True, 'unsafe': True},
}
names = opt('--sets', ','.join(SETS)).split(',')
dirs = opt('--dirs', 'real,snip,lib,big').split(',')
J = int(opt('--j', '4')); TIMEOUT = float(opt('--timeout', '300'))
files = []
for d in dirs: files += sorted(glob.glob('/tmp/work/corpus/%s/*.js' % d))
total = collections.Counter(); bad = collections.defaultdict(list)
for name in names:
    copts = SETS[name]
    cases = [{'id': i, 'file': f, 'options': {'compress': copts, 'mangle': False}} for i, f in enumerate(files)]
    cf_path = '%s/corpus_%s.jsonl' % (H, name)
    with open(cf_path, 'w') as fh:
        for c in cases: fh.write(json.dumps(c) + '\n')
    jp = subprocess.Popen(['node', H + '/run.mjs', cf_path, '%s/js_%s.jsonl' % (H, name)])
    def rust(c, module):
        o = dict(c['options']); 
        if module: o['module'] = True
        code = open(c['file'], encoding='utf-8', errors='surrogateescape').read()
        try:
            p = subprocess.run([BIN, json.dumps(o)], input=code.encode('utf-8', 'surrogateescape'), capture_output=True, timeout=TIMEOUT)
        except subprocess.TimeoutExpired:
            return {'crash': 'timeout'}
        if p.returncode != 0: return {'crash': 'rc=%s %s' % (p.returncode, p.stderr.decode()[:200])}
        out = p.stdout.decode('utf-8', 'replace')
        if out.startswith('ERROR: '): return {'error': out[7:]}
        return {'code': out}
    def work(c):
        r = rust(c, False)
        if 'error' in r:
            r2 = rust(c, True)
            r2['module'] = True
            return c['id'], r2
        r['module'] = False
        return c['id'], r
    res = {}
    with cf.ThreadPoolExecutor(J) as ex:
        for i, r in ex.map(work, cases): res[i] = r
    jp.wait()
    js = {}
    for l in open('%s/js_%s.jsonl' % (H, name)):
        r = json.loads(l); js[r['id']] = r
    cnt = collections.Counter()
    for c in cases:
        r = res[c['id']]; j = js.get(c['id'])
        if j is None: cnt['js missing'] += 1; continue
        if 'crash' in r: cnt['crash'] += 1; bad[name].append((c['file'], 'crash: ' + r['crash'])); continue
        if 'error' in j and 'error' in r: cnt['both error'] += 1; continue
        if 'error' in j or 'error' in r: cnt['error mismatch'] += 1; bad[name].append((c['file'], 'error js=%s rust=%s' % (j.get('error'), r.get('error')))); continue
        if j['code'] == r['code']: cnt['match'] += 1
        else:
            cnt['MISMATCH'] += 1; bad[name].append((c['file'], 'mismatch'))
            open('%s/mm_%s_%s' % (H, name, os.path.basename(c['file'])), 'w').write(json.dumps({'js': j['code'], 'rust': r['code']}))
    print(name, dict(cnt), 'of', len(cases), flush=True)
json.dump(bad, open(H + '/corpus_bad.json', 'w'), indent=1)
