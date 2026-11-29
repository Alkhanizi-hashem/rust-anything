#!/usr/bin/env python3
"""Differential test of the whole command line: Rust `terser` against `node bin/terser` (Terser 5.51.4).

usage: cli_diff.py [--seed N] [--fuzz N] [--only SECTION] [--show N] [--jobs N]

Every case runs in a fresh copy of the fixture folder, for both programs, and compares exit code,
stdout, stderr (without Node's `    at ...` frame lines, and with the digits of --timings masked) and
the files each program wrote. Env: RUST_BIN (binary), TERSER_ORIG (the original's bin/terser),
RUST_PROFILE_FILE (LLVM_PROFILE_FILE for the Rust runs, when measuring coverage).
A case is a dict: args, stdin (str|bytes|None), files (extra fixtures), env, name.
"""
import base64, json, os, pickle, queue, random, re, select, shutil, subprocess, sys, tempfile, threading, hashlib, time, collections
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import fixtures
import cases as C

RUST = os.environ.get("RUST_BIN", os.path.join(HERE, "../../../core/target/release/terser"))
ORIG = ["node", os.environ.get("TERSER_ORIG", "/tmp/work2/terser/bin/terser")]
# a copy of Terser's lib/ with two logging hooks (scratch/*.patch), for the cases that dump the options
SCRATCH = ["node", os.environ.get("TERSER_SCRATCH", "/tmp/covcli-scratch/bin.mjs")]
DEFAULT_STDIN = "var x = 1;\n"
TIMEOUT = 60

_TEMPLATE = None


def template():
    global _TEMPLATE
    if _TEMPLATE is None:
        _TEMPLATE = tempfile.mkdtemp(prefix="cli-tpl-")
        fixtures.apply(_TEMPLATE, fixtures.F)
    return _TEMPLATE


def snapshot(d):
    out = {}
    for root, dirs, files in os.walk(d):
        for f in files:
            p = os.path.join(root, f)
            rel = os.path.relpath(p, d)
            try:
                if os.path.islink(p):
                    out[rel] = "link:" + os.readlink(p)
                else:
                    out[rel] = hashlib.md5(open(p, "rb").read()).hexdigest()
            except Exception:
                out[rel] = "?"
        for dd in dirs:
            out[os.path.relpath(os.path.join(root, dd), d) + "/"] = "dir"
    return out


def run(cmd, case, rust):
    d = tempfile.mkdtemp(prefix="cli-run-")
    try:
        shutil.copytree(template(), d, symlinks=True, dirs_exist_ok=True)
        if case.get("files"):
            fixtures.apply(d, case["files"])
        before = snapshot(d)
        env = dict(os.environ)
        env.pop("CARGO_TARGET_DIR", None)
        env.pop("LLVM_PROFILE_FILE", None)
        if rust and os.environ.get("RUST_PROFILE_FILE"):
            env["LLVM_PROFILE_FILE"] = os.environ["RUST_PROFILE_FILE"]
        env.update(case.get("env", {}))
        stdin = case.get("stdin")
        if stdin is None:
            stdin = DEFAULT_STDIN
        if isinstance(stdin, str):
            stdin = stdin.encode("utf-8")
        try:
            p = subprocess.run(cmd + case["args"], cwd=os.path.join(d, case.get("cwd", "")), input=stdin, capture_output=True, timeout=TIMEOUT, env=env)
            code, out, err = p.returncode, p.stdout, p.stderr
        except subprocess.TimeoutExpired:
            code, out, err = -999, b"", b"TIMEOUT"
        after = snapshot(d)
        changed = {k: v for k, v in after.items() if before.get(k) != v}
        contents = {}
        for k in changed:
            pth = os.path.join(d, k)
            if os.path.isfile(pth) and not os.path.islink(pth):
                contents[k] = open(pth, "rb").read()
            else:
                contents[k] = changed[k]
        return code, out, err, norm_trace(case, norm_debug(contents))
    finally:
        shutil.rmtree(d, ignore_errors=True)


def norm_trace(case, contents):
    """Trace cases compare what `minify()` merged and its own defaults() call: Terser's other internal
    defaults() calls (one per OutputStream, Compressor, ...) are not all mirrored by the port."""
    if case.get("name") == "trace" and ".trace" in contents and isinstance(contents[".trace"], bytes):
        keep = [l for l in contents[".trace"].decode("utf-8", "replace").split("\n") if l.startswith("merged =>") or l.startswith("defaults [compress,ecma,enclose,")]
        if keep:
            contents[".trace"] = "\n".join(keep).encode()
        else:
            del contents[".trace"]  # the original's hook may write lines of other stages only
    return contents


def norm_debug(contents):
    """The debug log's name holds a random number: both programs get the same placeholder."""
    out = {}
    for k, v in contents.items():
        out[re.sub(r"terser-debug-\d+\.log$", "terser-debug-N.log", k)] = v
    return out


def norm_err(e: bytes, mask_timings=False) -> str:
    s = e.decode("utf-8", "replace")
    out = []
    for l in s.split("\n"):
        if l.startswith("    at "):
            if l.endswith(" {"):
                out[-1] += " {"
            continue
        out.append(l)
    s = "\n".join(out)
    s = re.sub(r"terser-debug-\d+\.log", "terser-debug-N.log", s)
    # the scratch folder of each run has its own random name, which a relative `base` puts in a path
    s = re.sub(r"\b(ow|cli-run)-[A-Za-z0-9_]{6,8}\b", "TMPDIR", s)
    # --timings prints elapsed times (also from a config file): compare their shape only
    s = re.sub(r"(?m)^(- \w+: )[0-9]+\.[0-9]{3}s$", r"\1N.NNNs", s)
    return s


def has_timings(case):
    return any(a == "--timings" or a.startswith("--timings") for a in case["args"]) or "timings" in json.dumps(case.get("files", {}), default=str)



# ---------------------------------------------------------------------------------------------
# the original, in-process: orig_worker.mjs keeps Node and the bundle loaded and runs one command line
# per request (a fresh commander, a scratch folder, stubbed stdio), instead of one `node bin/terser`
# per case. `--validate-worker N` checks it against real processes.
class Worker:
    def __init__(self, kind):
        self.kind = kind
        env = dict(os.environ)
        env["ORIG_KIND"] = kind
        env["SCRATCH_MAIN"] = os.environ.get("SCRATCH_MAIN", "/tmp/covcli-scratch/main.js")
        self.p = subprocess.Popen(["node", os.path.join(HERE, "orig_worker.mjs")], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env)
        self.served = 0

    def call(self, req, timeout):
        self.p.stdin.write((json.dumps(req) + "\n").encode())
        self.p.stdin.flush()
        r, _, _ = select.select([self.p.stdout], [], [], timeout)
        if not r:
            self.kill()
            return None
        line = self.p.stdout.readline()
        if not line:
            self.kill()
            return None
        self.served += 1
        return json.loads(line)

    def kill(self):
        try:
            self.p.kill()
        except Exception:
            pass
        try:
            self.p.wait()
        except Exception:
            pass


_POOLS = {}
_POOL_LOCK = threading.Lock()


def worker_run(case):
    kind = "scratch" if case.get("scratch") else "bundle"
    fresh = any(a == "ast" or a.endswith("=ast") for a in case["args"])
    with _POOL_LOCK:
        q = _POOLS.setdefault(kind, queue.Queue())
    try:
        w = q.get_nowait()
    except queue.Empty:
        w = Worker(kind)
    if fresh and w.served:
        w.kill()
        w = Worker(kind)
    stdin = case.get("stdin")
    if stdin is None:
        stdin = DEFAULT_STDIN
    if isinstance(stdin, str):
        stdin = stdin.encode("utf-8")
    files = []
    for name, content in (case.get("files") or {}).items():
        if isinstance(content, tuple):
            files.append([name, {"link": content[1]}])
        else:
            data = content if isinstance(content, bytes) else content.encode("utf-8")
            files.append([name, {"b64": base64.b64encode(data).decode()}])
    req = {"template": template(), "cwd": case.get("cwd", ""), "args": case["args"], "stdin_b64": base64.b64encode(stdin).decode(), "env": case.get("env") or {}, "files": files}
    res = w.call(req, TIMEOUT)
    if res is None:
        return -999, b"", b"TIMEOUT", {}
    if fresh or w.served >= 300 or res.get("aborted"):
        w.kill()
    else:
        q.put(w)
    changed = {}
    for k, v in res["changed"].items():
        changed[k] = base64.b64decode(v["b64"]) if "b64" in v else v["m"]
    return res["code"], base64.b64decode(res["out"]), base64.b64decode(res["err"]), norm_trace(case, norm_debug(changed))


CACHE = os.environ.get("ORIG_CACHE", "")
ORIG_MODE = os.environ.get("ORIG_MODE", "worker")  # worker | process


def case_key(case):
    h = hashlib.sha1()
    h.update(json.dumps([case["args"], case.get("stdin"), case.get("env")], default=repr, sort_keys=True).encode())
    h.update(json.dumps({k: repr(v) for k, v in sorted(case.get("files", {}).items())}).encode())
    h.update(open(os.path.join(HERE, "fixtures.py"), "rb").read())
    if any(a.endswith("=ast") for a in case["args"]):
        h.update(b"fresh-worker")  # earlier results of `--output=ast` ran in a worker that had served other cases
    h.update((SCRATCH if case.get("scratch") else ORIG)[1].encode())
    return h.hexdigest()


def orig_result(case):
    """The original's result, cached on disk (it does not change between runs of the Rust side)."""
    if CACHE:
        p = os.path.join(CACHE, case_key(case) + ".pickle")
        if os.path.exists(p):
            try:
                return pickle.load(open(p, "rb"))
            except Exception:
                pass
    if ORIG_MODE == "worker" and not case.get("proc"):
        o = worker_run(case)
    else:
        o = run(SCRATCH if case.get("scratch") else ORIG, case, False)
    if CACHE and o[0] != -999:
        os.makedirs(CACHE, exist_ok=True)
        tmp = p + ".%d" % os.getpid()
        pickle.dump(o, open(tmp, "wb"))
        os.replace(tmp, p)
    return o


DONE = [0]


RESUME = os.environ.get("RESUME_LOG", "")
_RUST_ID = hashlib.sha1(("%s:%s" % (RUST, os.path.getmtime(RUST) if os.path.exists(RUST) else 0)).encode()).hexdigest()[:10]
_DONE_KEYS = {}
if RESUME and os.path.exists(RESUME):
    for l in open(RESUME):
        f = l.rstrip("\n").split("\t")
        if len(f) == 4 and f[0] == _RUST_ID:
            _DONE_KEYS[f[1]] = (f[2], f[3])  # case -> (section, kind); the last line of a case wins
_LOG_LOCK = threading.Lock()


def compare(case):
    """One case: the original (cached, in-process) against the Rust binary. With RESUME_LOG set, every
    outcome is appended to the log, and a case that already matched with this very binary is not run
    again after the harness was killed (the machine is shared and OOM kills it now and then)."""
    rk = hashlib.sha1(case_key(case).encode()).hexdigest()
    if rk in _DONE_KEYS and _DONE_KEYS[rk][1] == "same":
        return "same", None, None, None, None
    res = compare_run(case)
    if RESUME:
        with _LOG_LOCK:
            with open(RESUME, "a") as fh:
                fh.write("%s\t%s\t%s\t%s\n" % (_RUST_ID, rk, case.get("section", "?"), res[0]))
    return res


def compare_run(case):
    if os.environ.get("VERBOSE"):
        print("CASE", json.dumps(case["args"]), file=sys.stderr, flush=True)
    o = orig_result(case)
    o = (o[0], o[1], o[2], norm_trace(case, norm_debug(o[3])))  # cached results predate these masks
    r = run([RUST], case, True)
    DONE[0] += 1
    if DONE[0] % 500 == 0:
        print("  ... %d done" % DONE[0], file=sys.stderr, flush=True)
    mt = has_timings(case)
    if b"terser-rs:" in r[2]:
        kind = "stage"
    else:
        kind = "same"
    oe, re_ = norm_err(o[2], mt), norm_err(r[2], mt)
    ok = o[0] == r[0] and o[1] == r[1] and oe == re_ and o[3] == r[3]
    if not ok:
        kind = "diff" if kind != "stage" else "stage-diff"
    elif kind == "stage":
        kind = "same"
    if kind in ("same", "stage"):
        return kind, None, None, None, None  # keep only what a mismatch report needs
    cut = lambda x: (x[0], x[1][:20000], x[2][:20000], {k: (v[:2000] if isinstance(v, bytes) else v) for k, v in x[3].items()})
    return kind, cut(o), cut(r), oe[:20000], re_[:20000]



def show(case, o, r, oe, re_):
    print("MISMATCH", json.dumps(case["args"], ensure_ascii=False), "stdin=%r" % (case.get("stdin"),) if case.get("stdin") is not None else "", case.get("name", ""))
    if case.get("files"):
        print("  files:", {k: (v if len(str(v)) < 200 else str(v)[:200] + "...") for k, v in case["files"].items()})
    for what, a, b in (("code", o[0], r[0]), ("stdout", o[1][:600], r[1][:600]), ("stderr", oe[:600], re_[:600]), ("files", {k: (v[:200] if isinstance(v, bytes) else v) for k, v in o[3].items()}, {k: (v[:200] if isinstance(v, bytes) else v) for k, v in r[3].items()})):
        if a != b:
            print("  %s orig: %r" % (what, a))
            print("  %s rust: %r" % (what, b))


def main():
    argv = sys.argv[1:]
    def opt(name, default=None):
        if name in argv:
            return argv[argv.index(name) + 1]
        return default
    seed = int(opt("--seed", int(time.time()) % 1000000))
    nfuzz = int(opt("--fuzz", 0))
    only = opt("--only")
    nshow = int(opt("--show", 40))
    sample_spec = opt("--sample", "")  # "regex=fraction,regex=fraction": keep a deterministic fraction of a section
    fracs = [(re.compile(a), float(b)) for a, b in (x.split("=") for x in sample_spec.split(",") if x)]
    jobs = int(opt("--jobs", 6))
    print("seed", seed)
    rng = random.Random(seed)
    sections = C.sections(rng, nfuzz)
    todo = []
    for name, cs in sections:
        if only and not re.search(only, name):
            continue
        for c in cs:
            c["section"] = name
            todo.append(c)
    def keep(c):
        for rx, f in fracs:
            if rx.search(c["section"]):
                return int(hashlib.md5(json.dumps([c["args"], c.get("stdin")], default=repr).encode()).hexdigest()[:8], 16) / 2**32 < f
        return True
    todo = [c for c in todo if keep(c)]
    # de-duplicate
    seen = set(); uniq = []
    for c in todo:
        k = json.dumps([c["args"], c.get("stdin") if isinstance(c.get("stdin"), (str, type(None))) else repr(c.get("stdin")), {k: repr(v) for k, v in c.get("files", {}).items()}, c.get("env")], sort_keys=True, default=str)
        if k in seen:
            continue
        seen.add(k); uniq.append(c)
    todo = uniq
    nval = int(opt("--validate-worker", 0))
    if nval:
        sample = rng.sample(todo, min(nval, len(todo)))
        def both(c):
            return c, worker_run(c), run(SCRATCH if c.get("scratch") else ORIG, c, False)
        with ThreadPoolExecutor(jobs) as ex:
            pairs = list(ex.map(both, sample))
        bad = 0
        for c, w, p in pairs:
            mt = has_timings(c)
            if w[0] != p[0] or w[1] != p[1] or norm_err(w[2], mt) != norm_err(p[2], mt) or w[3] != p[3]:
                bad += 1
                print("WORKER DIFF", json.dumps(c["args"])[:200], "env", c.get("env"))
                for what, a, b in (("code", w[0], p[0]), ("out", w[1][:300], p[1][:300]), ("err", norm_err(w[2], mt)[:300], norm_err(p[2], mt)[:300]), ("files", {k: str(v)[:80] for k, v in w[3].items()}, {k: str(v)[:80] for k, v in p[3].items()})):
                    if a != b:
                        print("   %s worker: %r\n   %s process: %r" % (what, a, what, b))
        print("validate-worker: %d cases, %d differ" % (len(pairs), bad))
        return
    with ThreadPoolExecutor(jobs) as ex:
        res = list(ex.map(compare, todo))
    per = collections.defaultdict(collections.Counter)
    bad = []
    stages = []
    for c, (kind, o, r, oe, re_) in zip(todo, res):
        if kind == "stage":
            kind = "same"
        per[c["section"]][kind] += 1
        if kind in ("diff", "stage-diff"):
            bad.append((c, o, r, oe, re_))
        if kind == "stage-diff":
            stages.append(c)
    tot = collections.Counter()
    for s, cnt in per.items():
        print("%-28s %s" % (s, dict(cnt)))
        tot.update(cnt)
    print("TOTAL", len(todo), dict(tot))
    for c, o, r, oe, re_ in bad[:nshow]:
        show(c, o, r, oe, re_)
    if opt("--dump"):
        fl = lambda x: {k: (v.decode("utf-8", "replace")[:6000] if isinstance(v, bytes) else v) for k, v in x[3].items()}
        json.dump([{"case": {k: (v if not isinstance(v, bytes) else v.decode("latin-1")) for k, v in c.items() if k != "files"}, "files": {k: (v if isinstance(v, str) else repr(v)[:300]) for k, v in (c.get("files") or {}).items()}, "orig": [o[0], o[1].decode("utf-8", "replace"), oe, fl(o)], "rust": [r[0], r[1].decode("utf-8", "replace"), re_, fl(r)]} for c, o, r, oe, re_ in bad], open(opt("--dump"), "w"), indent=1, ensure_ascii=False)
    sys.exit(0)


main()
