#!/usr/bin/env python3
# python3 union-coverage.py [file stem ...]   (env COV_TARGET = the CARGO_TARGET_DIR of the instrumented build, COV_SRC = core/src/,
# COV_TMP = a scratch folder). Union of the executed lines over every instrumented binary: `llvm-cov export` per object,
# so that a function that two binaries hash differently (`cargo llvm-cov report` warns "functions have mismatched
# data" and counts such a function as not executed) is still counted where it ran.
import subprocess, glob, os, sys, collections, re
T = glob.glob('/root/.rustup/toolchains/*/lib/rustlib/*/bin')[0]
target = os.environ.get('COV_TARGET', 'target')
root = target + '/release'
tmp = os.environ.get('COV_TMP', '/tmp')
prof = tmp + '/all.profdata'
subprocess.run([f'{T}/llvm-profdata', 'merge', '-sparse', '-o', prof] + glob.glob(target + '/*.profraw'), check=True)
objs = [p for p in glob.glob(root + '/examples/*') if os.path.isfile(p) and os.access(p, os.X_OK) and '.' not in os.path.basename(p)]
objs += [p for p in glob.glob(root + '/deps/*') if os.path.isfile(p) and os.access(p, os.X_OK) and re.match(r'^(fixtures|compress|terser_core|terser)-[0-9a-f]+$', os.path.basename(p))]
mine = sys.argv[1:] or ['equivalent_to','size','scope','propmangle','walk','transform','node','val','utils','js','jsnum','unicode','unicode_out','native_objects','compressor_flags','astjson','astload']
src = os.environ.get('COV_SRC', 'core/src').rstrip('/') + '/'
total = collections.defaultdict(set); hit = collections.defaultdict(set)
for o in objs:
    r = subprocess.run([f'{T}/llvm-cov', 'export', '-format=lcov', f'-instr-profile={prof}', o] + sum([['-sources', src + m + '.rs'] for m in mine], []), capture_output=True, text=True)
    cur = None
    for line in r.stdout.splitlines():
        if line.startswith('SF:'): cur = line[3:]
        elif line.startswith('DA:') and cur:
            n, c = line[3:].split(',')[:2]
            total[cur].add(int(n))
            if int(c) > 0: hit[cur].add(int(n))
out = []
for f in sorted(total):
    miss = sorted(total[f] - hit[f])
    out.append((os.path.basename(f), len(total[f]), len(miss), miss))
for name, t, m, miss in out:
    print(f'{name:22s} lines {t:5d} missed {m:4d} cover {100*(t-m)/t:6.2f}%  {miss if m else ""}')
