import json, os, re, subprocess, sys, tempfile, shutil, hashlib
from concurrent.futures import ThreadPoolExecutor
import vectors

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.environ.get("RUST_BIN", os.path.join(HERE, "../../../core/target/release/terser"))
ORIG = ["node", "/tmp/work2/terser/bin/terser"]
SCRATCH = ["node", os.path.join(HERE, "../scratch/bin.mjs")]
STDIN = "var x = 1;\n"

def setup(empty_js=False):
    d = tempfile.mkdtemp(prefix="tv-")
    for name, content in vectors.FIXTURES.items():
        p = os.path.join(d, name)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        if empty_js and name.endswith(".js"):
            content = ""
        open(p, "w", encoding="utf-8").write(content)
    return d

def snapshot(d):
    out = {}
    for root, dirs, files in os.walk(d):
        for f in files:
            p = os.path.join(root, f)
            rel = os.path.relpath(p, d)
            try:
                out[rel] = hashlib.md5(open(p, "rb").read()).hexdigest()
            except Exception:
                out[rel] = "?"
        for dd in dirs:
            out[os.path.relpath(os.path.join(root, dd), d) + "/"] = "dir"
    return out

def run(cmd, args, env_extra, stdin, empty_js=False):
    d = setup(empty_js)
    before = snapshot(d)
    env = dict(os.environ)
    env.pop("CARGO_TARGET_DIR", None)
    env.update(env_extra)
    try:
        p = subprocess.run(cmd + args, cwd=d, input=stdin.encode("utf-8"), capture_output=True, timeout=30, env=env)
        code, out, err = p.returncode, p.stdout.decode("utf-8", "replace"), p.stderr.decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        code, out, err = -999, "", "TIMEOUT"
    after = snapshot(d)
    changed = {k: v for k, v in after.items() if before.get(k) != v}
    contents = {}
    for k in changed:
        pth = os.path.join(d, k)
        if os.path.isfile(pth):
            contents[k] = open(pth, "rb").read().decode("utf-8", "replace")
    shutil.rmtree(d, ignore_errors=True)
    return code, out, err, contents

def norm_err(e):
    lines = e.split("\n")
    out = []
    for l in lines:
        if l.startswith("    at "):
            if l.endswith(" {"):
                out[-1] += " {"
            continue
        out.append(l)
    return "\n".join(out)

def is_stage(err):
    return "terser-rs:" in err

def compare_full(args):
    o = run(ORIG, args, {}, STDIN)
    r = run([RUST], args, {}, STDIN)
    if is_stage(r[2]):
        return "stage", o, r
    oe, re_ = norm_err(o[2]), norm_err(r[2])
    ok = o[0] == r[0] and o[1] == r[1] and oe == re_ and o[3] == r[3]
    return ("same" if ok else "diff"), (o[0], o[1], oe, o[3]), (r[0], r[1], re_, r[3])

def compare_dump(args):
    env = {"TERSER_RS_DUMP_OPTIONS": "1"}
    o = run(SCRATCH, args, env, STDIN)
    r = run([RUST], args, env, STDIN)
    oe, re_ = norm_err(o[2]), norm_err(r[2])
    if is_stage(r[2]) and "not ported yet" in r[2]:
        return "stage", (o[0], o[1], oe), (r[0], r[1], re_)
    ok = o[0] == r[0] and o[1] == r[1] and oe == re_
    return ("same" if ok else "diff"), (o[0], o[1], oe), (r[0], r[1], re_)

def dedupe(lines):
    out = []
    for l in lines:
        if not out or out[-1] != l:
            out.append(l)
    return out

def main():
    mode = sys.argv[1]
    seen = set(); vs = []
    for a in vectors.cases_from_app() + vectors.CUSTOM:
        k = json.dumps(a)
        if k in seen: continue
        seen.add(k); vs.append(a)
    fn = {"full": compare_full, "dump": compare_dump}[mode]
    skip_acorn = lambda a: any(x in ("acorn", "spidermonkey") for x in a) and mode != "full"
    todo = [a for a in vs if not skip_acorn(a)]
    with ThreadPoolExecutor(8) as ex:
        res = list(ex.map(fn, todo))
    counts = {}
    mism = []
    for a, (st, o, r) in zip(todo, res):
        counts[st] = counts.get(st, 0) + 1
        if st == "diff": mism.append((a, o, r))
    print(mode, "vectors:", len(todo), counts)
    json.dump([{"args": a, "orig": o, "rust": r} for a, o, r in mism], open(os.path.join(tempfile.gettempdir(), f"mism-{mode}.json"), "w"), indent=1, ensure_ascii=False)
    for a, o, r in mism[:40]:
        print("MISMATCH", json.dumps(a, ensure_ascii=False))
        print("  orig:", json.dumps(o, ensure_ascii=False)[:400])
        print("  rust:", json.dumps(r, ensure_ascii=False)[:400])
main()
