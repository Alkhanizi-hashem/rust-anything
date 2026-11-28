#!/usr/bin/env python3
"""Compares the Rust terser with Terser (node) on /tmp/work/corpus/*/*.js with option combos, via stdin.
usage: corpus.py RUST_BINARY [combo-filter]"""
import os, subprocess, sys, glob, json, collections
from concurrent.futures import ThreadPoolExecutor
ORIG = ["node", "/tmp/work2/terser/bin/terser"]
EXTRA = [
 ["-m","--mangle-props"], ["-m","--mangle-props","keep_quoted"], ["-m","--toplevel","--mangle-props","regex=/^_/"],
 ["-m","--mangle-props","debug"], ["-m","keep_fnames","--keep-classnames"], ["-m","reserved=[a,b,c]","--toplevel"],
 ["-m","--safari10"], ["-m","--ie8"], ["--wrap","X"], ["--enclose"], ["--enclose","window,undefined:window"],
 ["--comments","/preserve|license/"], ["--format","ascii_only"], ["-b","width=40"], ["-b","indent_level=2,quote_style=1"], ["--format","semicolons=false"],
 ["--format","max_line_len=40"], ["--format","preamble=\"/* hi */\""], ["--format","braces,wrap_iife,wrap_func_args"], ["--format","shorthand,ecma=2015"],
 ["--format","keep_quoted_props"], ["--format","quote_keys,keep_numbers"], ["--ecma","5","-m","--toplevel"], ["-m","-b","--comments","all","--ecma","2022","--module"],
 ["--format","webkit,inline_script=false"], ["-m","properties","--mangle-props","builtins"],
]
COMBOS = [["-m"], ["-m", "--toplevel"], ["-b"], ["-m", "-b"], ["--comments", "all"], ["--ecma", "2020"], ["--module"]]
# the compressor: `-c` alone and with options, with and without the mangler
COMPRESS = [
 ["-c"], ["-c", "-m"], ["-c", "-m", "--toplevel"], ["-c", "-b"], ["-c", "passes=2", "-m"], ["-c", "toplevel,passes=3,unsafe", "-m"],
 ["-c", "unsafe,unsafe_comps,unsafe_math,unsafe_proto,unsafe_regexp,unsafe_undefined,unsafe_methods", "-m"],
 ["-c", "pure_getters,keep_fargs=false", "-m"], ["-c", "keep_fnames", "-m", "keep_fnames"], ["-c", "ecma=2020", "--ecma", "2020", "-m"],
 ["-c", "hoist_funs,hoist_vars", "-m"], ["-c", "reduce_vars=false,collapse_vars=false,inline=false", "-m"], ["-c", "sequences=false,booleans_as_integers", "-m"],
 ["-c", "drop_console,pure_funcs=[console.log]", "-m"], ["-c", "defaults=false,unused,toplevel,reduce_vars", "-m"], ["-c", "-m", "--mangle-props"], ["-c", "global_defs=[DEBUG=false]", "-m", "--toplevel"],
 ["-c", "top_retain=[a,b]", "--toplevel", "-m"], ["-c", "-m", "--module"], ["-c", "-m", "--keep-fnames", "--keep-classnames"], ["-c", "-m", "--ie8", "--safari10"],
]
COMBOS = COMBOS + COMPRESS
files = sorted(glob.glob("/tmp/work/corpus/*/*.js"))
def norm(e):
    out = []
    for l in e.split("\n"):
        if l.startswith("    at "):
            continue
        out.append(l)
    return "\n".join(out)
def run(cmd, args, data):
    p = subprocess.run(cmd + args, input=data, capture_output=True, timeout=300)
    return p.returncode, p.stdout, p.stderr
def one(job):
    rust, f, combo = job
    data = open(f, "rb").read()
    o = run(ORIG, combo, data)
    r = run([rust], combo, data)
    same = o[0] == r[0] and o[1] == r[1] and norm(o[2].decode("utf-8", "replace")) == norm(r[2].decode("utf-8", "replace"))
    return (f, combo, same, o, r)
def main():
    rust = sys.argv[1]
    combos = COMBOS
    if len(sys.argv) > 2 and sys.argv[2] == 'extra2': combos = [c for c in EXTRA if c[0] in ('--format',) and ('ascii_only' in c or c[1].startswith('preamble')) or 'reserved=[a,b,c]' in c]
    elif len(sys.argv) > 2 and sys.argv[2] == 'extra': combos = EXTRA
    elif len(sys.argv) > 2 and sys.argv[2] == 'compress': combos = COMPRESS
    elif len(sys.argv) > 2: combos = [c for c in COMBOS if " ".join(c) == sys.argv[2]]
    jobs = [(rust, f, c) for f in files for c in combos]
    with ThreadPoolExecutor(8) as ex: res = list(ex.map(one, jobs))
    tot = collections.Counter(); ok = collections.Counter(); both_err = collections.Counter()
    bad = []
    for f, c, same, o, r in res:
        k = " ".join(c); tot[k] += 1
        if same: ok[k] += 1
        else: bad.append((f, k, o, r))
        if same and o[0] != 0: both_err[k] += 1
    for c in combos:
        k = " ".join(c); print(f"{k:16} {ok[k]}/{tot[k]}  (of which both fail identically: {both_err[k]})")
    print("total", sum(ok.values()), "/", sum(tot.values()))
    for f, k, o, r in bad[:40]:
        print("MISMATCH", f, k, "orig code", o[0], "rust code", r[0], "stdout equal", o[1] == r[1])
    json.dump([(f, k, o[0], o[1].decode("utf-8","replace"), o[2].decode("utf-8","replace"), r[0], r[1].decode("utf-8","replace"), r[2].decode("utf-8","replace")) for f, k, o, r in bad], open(os.path.join(__import__("tempfile").gettempdir(), "corpus-mismatch.json"), "w"))
main()
