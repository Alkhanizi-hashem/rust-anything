#!/usr/bin/env python3
"""Replays /tmp/work2/terser/rust/app-cases (trycmd cases) against a terser binary.
usage: replay.py BINARY [--cases DIR] [--only NAME...]   -> classifies failures a/b/c"""
import os, re, subprocess, sys, tempfile, json, tomllib
from concurrent.futures import ThreadPoolExecutor
CASES = "/tmp/work2/terser/rust/app-cases"
def norm(e):
    out = []
    for l in e.split("\n"):
        if l.startswith("    at "):
            if l.endswith(" {"): out[-1] += " {"
            continue
        out.append(l)
    return "\n".join(out)
def run_case(binary, name):
    t = tomllib.load(open(f"{CASES}/{name}.toml", "rb"))
    args = t["args"]
    stdin = open(f"{CASES}/{name}.stdin", "rb").read() if os.path.exists(f"{CASES}/{name}.stdin") else b""
    want_out = open(f"{CASES}/{name}.stdout", "rb").read()
    want_err = open(f"{CASES}/{name}.stderr", "rb").read()
    want_code = t.get("status", {}).get("code", 0)
    d = tempfile.mkdtemp(prefix="rc-")
    try:
        p = subprocess.run([binary] + args, cwd=d, input=stdin, capture_output=True, timeout=60)
        code, out, err = p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired:
        code, out, err = -999, b"", b"TIMEOUT"
    subprocess.run(["rm", "-rf", d])
    cls = None
    ok_out = out == want_out
    ok_err = err == want_err
    ok_err_norm = norm(err.decode("utf-8", "replace")) == norm(want_err.decode("utf-8", "replace"))
    if ok_out and ok_err and code == want_code: status = "pass"
    elif ok_out and ok_err_norm and code == want_code: status = "pass-stack"
    else:
        status = "fail"
        if b"terser-rs:" in err: status = "stage"
    return dict(name=name, args=args, status=status, code=(code, want_code), out=out.decode("utf-8","replace"), want_out=want_out.decode("utf-8","replace"), err=err.decode("utf-8","replace"), want_err=want_err.decode("utf-8","replace"), stdin=stdin.decode("utf-8","replace"))
def main():
    binary = sys.argv[1]
    names = sorted(f[:-5] for f in os.listdir(CASES) if f.endswith(".toml"))
    only = sys.argv[sys.argv.index("--only")+1:] if "--only" in sys.argv else None
    if only: names = [n for n in names if n in only]
    with ThreadPoolExecutor(8) as ex:
        res = list(ex.map(lambda n: run_case(binary, n), names))
    counts = {}
    for r in res: counts[r["status"]] = counts.get(r["status"], 0) + 1
    print(len(res), counts)
    json.dump(res, open(os.path.join(tempfile.gettempdir(), "replay-results.json"), "w"), indent=1)
main()
