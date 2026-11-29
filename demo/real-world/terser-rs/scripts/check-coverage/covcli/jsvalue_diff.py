#!/usr/bin/env python3
"""Differential test of core/src/jsvalue.rs: thousands of generated operations run by the Rust example
`jsvalue_check` and by Node (`jsvalue_node.mjs`: JSON.parse, JSON.stringify, Number(), |0, String(),
strict-mode property access and Terser's own `defaults`), compared line by line.

usage: jsvalue_diff.py [--seed N] [--n N]    env: JSVALUE_BIN (the example binary)
"""
import json, os, random, subprocess, sys, time, struct, collections

HERE = os.path.dirname(os.path.abspath(__file__))
BIN = os.environ.get("JSVALUE_BIN", os.path.join(HERE, "../../../core/target/release/examples/jsvalue_check"))
argv = sys.argv[1:]
def opt(n, d):
    return argv[argv.index(n) + 1] if n in argv else d
seed = int(opt("--seed", int(time.time()) % 1000000))
N = int(opt("--n", 20000))
rng = random.Random(seed)
print("seed", seed, "n", N)

ops = []

# ---------------------------------------------------------------- JSON.parse
def rnd_string(r):
    pool = ["a", "b", "z", "é", "日", "😀", "\u2028", "\u00a0", " ", "\\", '"', "/", "\n", "\t", "\u0001", "\u007f", "\ud83d" if False else "x", "0", "$", "_", "__proto__", "length", "1", "0x", "constructor", "toString"]
    return "".join(r.choice(pool) for _ in range(r.choice([0, 0, 1, 1, 2, 3, 5, 8])))

def js_escape(s, r):
    out = []
    for ch in s:
        c = ord(ch)
        k = r.random()
        if ch == '"': out.append('\\"')
        elif ch == "\\": out.append("\\\\")
        elif ch == "\n": out.append("\\n")
        elif ch == "\t": out.append("\\t")
        elif c < 0x20: out.append("\\u%04x" % c if k < 0.5 else "\\u%04X" % c)
        elif c > 0xffff:
            hi = 0xd800 + ((c - 0x10000) >> 10); lo = 0xdc00 + ((c - 0x10000) & 0x3ff)
            out.append("\\u%04x\\u%04x" % (hi, lo) if k < 0.4 else ch)
        elif ch == "/" and k < 0.3: out.append("\\/")
        elif k < 0.05: out.append("\\u%04x" % c)
        else: out.append(ch)
    return "".join(out)

def rnd_number(r):
    k = r.random()
    if k < 0.3: return str(r.randint(-1000, 1000))
    if k < 0.5: return "%s%d.%d" % (r.choice(["", "-"]), r.randint(0, 99), r.randint(0, 999))
    if k < 0.7: return "%s%d%s%s%d" % (r.choice(["", "-"]), r.randint(0, 9), r.choice(["e", "E"]), r.choice(["", "+", "-"]), r.randint(0, 400))
    if k < 0.8: return "%s%d.%d%s%d" % (r.choice(["", "-"]), r.randint(0, 9), r.randint(0, 99999), r.choice(["e", "E"]), r.randint(-330, 330))
    if k < 0.9: return r.choice(["0", "-0", "0.0", "-0.0", "1e999", "-1e999", "1e-999", "0e0", "123456789012345678901234567890", "0.1", "1.7976931348623157e308", "5e-324", "9007199254740993", "4.9e-324", "2.2250738585072014e-308"])
    return "".join(r.choice("0123456789") for _ in range(r.randint(1, 25)))

def ws(r):
    return r.choice(["", "", "", " ", "\n", "\t", "\r\n", "  ", " \n "])

def rnd_json(r, depth=0):
    k = r.random()
    if depth > 4: k = r.random() * 0.6
    if k < 0.15: return rnd_number(r)
    if k < 0.3: return '"' + js_escape(rnd_string(r), r) + '"'
    if k < 0.4: return r.choice(["true", "false", "null"])
    if k < 0.7:
        n = r.choice([0, 1, 2, 3, 5])
        return "[" + ws(r) + ("," + ws(r)).join(rnd_json(r, depth + 1) + ws(r) for _ in range(n)) + "]"
    n = r.choice([0, 1, 2, 3, 4])
    keys = [r.choice(["a", "b", "1", "0", "10", "2", "__proto__", "constructor", "toString", "length", "$x", "", "é", "01", "4294967295", "4294967294", "-1", "1.5", "a", "b"]) for _ in range(n)]
    return "{" + ws(r) + ("," + ws(r)).join('"%s"%s:%s%s' % (js_escape(key, r), ws(r), ws(r), rnd_json(r, depth + 1)) for key in keys) + ws(r) + "}"

ALPHA = list('{}[],:"\\ 0123456789eE+-.truefalsnx\n\t\r\u00a0é😀\ud83d/') + ["true", "false", "null", "\\u00", "\\ud8", "nul", "e+", "-0", "0.", "{\"", "\":", "[1,", "}", "]", "\x01", "\x7f", "\u2028", "\ufeff", "undefined", "NaN", "Infinity", "-Infinity"]

def mutate(s, r):
    for _ in range(r.choice([1, 1, 1, 2, 3])):
        if not s:
            s = r.choice(ALPHA); continue
        k = r.random(); i = r.randrange(len(s) + 1)
        if k < 0.25: s = s[:i] + s[i + 1:]
        elif k < 0.5: s = s[:i] + r.choice(ALPHA) + s[i:]
        elif k < 0.7: s = s[:i] + r.choice(ALPHA) + s[i + 1:]
        elif k < 0.85: s = s[:i]
        else: s = s + r.choice(ALPHA)
    return s

def clean(s):
    # lone surrogates cannot travel through UTF-8 JSON lines of the Rust side; replace them
    return s.replace("\ud83d", "\ufffd") if "\ud83d" in s else s

for _ in range(N):
    k = rng.random()
    if k < 0.3: t = rnd_json(rng)
    elif k < 0.75: t = mutate(rnd_json(rng), rng)
    elif k < 0.9: t = "".join(rng.choice(ALPHA) for _ in range(rng.randint(0, 30)))
    else: t = mutate(rnd_json(rng) * rng.choice([1, 2, 5]), rng)
    ops.append({"op": "parse", "text": clean(t)})
# long and deep inputs and fixed edge cases
for t in ["", " ", "\n", "[" * 500 + "]" * 500, "[" * 3000, "{\"a\":" * 300 + "1" + "}" * 300, "1" * 400, "-", "- 1", "-a", "0.", "0.e1", "0e", "0e+", "0x1", "00", "01", "-01", "1.5.5", "1e1.5", "tru", "truee", "nul", "n", "t", "f", "fal", "[1", "[1,", "[1,]", "[,1]", "[1 2]", "{", "{\"a\"", "{\"a\":", "{\"a\":1", "{\"a\":1,", "{\"a\":1,}", "{,}", "{\"a\" 1}", "{a:1}", "{'a':1}", "\"", "\"abc", "\"\\", "\"\\u", "\"\\u1", "\"\\u12", "\"\\u123", "\"\\u1234", "\"\\u123g\"", "\"\\ug234\"", "\"\\x41\"", "\"\\'\"", "\"\n\"", "\"\t\"", "\"\x01\"", "\"\x1f\"", "\"\x7f\"", "\"\u2028\"", "\"\\/\\b\\f\\n\\r\\t\\\"\\\\\"", "\"\\ud83d\"", "\"\\ud83d\\ude00\"", "\"\\ude00\\ud83d\"", "\"\\u0000\"", "undefined", "NaN", "Infinity", "-Infinity", " undefined ", "undefined1", "NaN1", "Infinity x", "x", "xx", "x" * 20, "x" * 21, "x" * 22, "a" * 9 + "x" + "a" * 9, "a" * 10 + "x" + "a" * 10, "a" * 11 + "x" + "a" * 11, "a" * 10 + "x", "a" * 11 + "x", "x" + "a" * 10, "x" + "a" * 11, "\ufeff{}", "{}\ufeff", "\u00a0{}", "[]\u2028", "[] x", "[]\n\nx", "[]\r\nx", "[]\rx", "{}\n\r\n\rx", "\r\n\r\n[", "\n\n\n{\"a\"\n\n:\n\n", "\r\r\r1 2", "1 2", "1\n2", "[1]\n[2]", "{} {}", "nullx", "null x", "truefalse", "1e", "1e+", "1E-", "-1e", "-.5", ".5", "+1", "1_0", "0b1", "0o1", "[0x]", "[-]", "[-,1]", "[1e]", "{\"a\":1e}", "{\"a\":-}", "{\"a\":01}", "{\"a\":\"\\q\"}", "{\"\\q\":1}", "{\"a\":\"\\u12\"}", "[\"\\u12\"", "[\"x\"", "[\"x", "{\"a\":\"x", "[tru]", "[nul]", "[truex]", "{\"a\":nulx}", "{\"a\":truex}", "{\"a\":fals}", "[fals", "[t", "{\"a\":t", "😀", "\"😀\"", "{\"😀\":1}", "[😀]", "a😀", "😀a", "é", "日本", "[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,x]", "{\"key\":\"value\",\"other\":123,\"third\":[1,2,3],bad}", "{\"key\":\"value\",\"other\":123,\"third\":[1,2,3],\"bad\"}", "[\"a\",\"b\",\"c\",\"d\",\"e\",\"f\",\"g\",\"h\",\"i\",\"j\",\"k\",\"l\" \"m\"]"]:
    ops.append({"op": "parse", "text": t})

# ---------------------------------------------------------------- ToNumber of strings
NUMALPHA = list("0123456789") * 3 + list(".eE+-xXoObBaAfF_ ") + ["\t", "\n", "\u00a0", "\ufeff", "\u2028", "\u2029", "\u3000", "\u180e", "\u200b", "\u0085", "Infinity", "-Infinity", "+Infinity", "infinity", "NaN", "0x", "0X", "0b", "0o", "1e", "e1", "٣", "１", "\u0000", "n", "ⅷ"]
numtexts = []
for _ in range(max(2000, N // 2)):
    k = rng.random()
    if k < 0.5:
        numtexts.append("".join(rng.choice(NUMALPHA) for _ in range(rng.randint(0, 12))))
    elif k < 0.8:
        numtexts.append(rng.choice(["", " ", "\t", "\n", "\u00a0", "\ufeff"]) + rnd_number(rng) + rng.choice(["", " ", "\n", "\u2028", "\u3000", "x", "n", "_", "e", "."]))
    else:
        base = rng.choice(["0x", "0X", "0b", "0B", "0o", "0O", "-0x", "+0x", "0x-", "0b2", "0o8", "0xg"]) + "".join(rng.choice("0123456789abcdefABCDEFgG_") for _ in range(rng.randint(0, 20)))
        numtexts.append(base)
numtexts += ["", " ", "0", "-0", "+0", "0.0", "00", "-", "+", ".", "-.", "+.", ".e1", "1.", ".1", "1.e1", "+.1e1", "Infinity", "-Infinity", "+Infinity", "infinity", "INFINITY", "Infinityx", "NaN", "nan", "-NaN", "0x", "0x1", "0X1F", "0xFfFf", "-0x1", "+0x1", "0b101", "0B12", "0o17", "0O18", "1e1000", "-1e1000", "1e-1000", "123456789012345678901234567890", "0.1", "9007199254740993", "9007199254740992.5", "4294967295", "4294967296", "-4294967297", "2147483648", "-2147483648", "-2147483649", "1e21", "1e-7", "0x20000000000000", "0xffffffffffffffffff", "1_000", "1__0", "١٢٣", "\t\n\r 1 \t\n\r", "\u00a01\u00a0", "\ufeff1\ufeff", "\u180e1", "1\u200b", "\u20281\u2029", "5e", "5e+", "5e+1", "5E-1", "5ee1", "5e1.5", "0.0000001", "1" * 400, "-" + "1" * 400, "0." + "0" * 400 + "1", "1e" + "9" * 20, "0x" + "f" * 300, "0b" + "1" * 80, "0o" + "7" * 80]
for t in numtexts:
    ops.append({"op": "num", "text": t})

# ---------------------------------------------------------------- Number#toString
def bits(x):
    return "%016x" % struct.unpack("<Q", struct.pack("<d", x))[0]
SPECIAL = [0.0, -0.0, 1.0, -1.0, float("inf"), float("-inf"), float("nan"), 0.1, 0.2, 0.3, 0.1 + 0.2, 1e21, 1e-7, 1e-6, 123456789012345680000.0, 1.7976931348623157e308, 5e-324, 2.2250738585072014e-308, 9007199254740992.0, 9007199254740993.0, 9007199254740991.0, -9007199254740991.0, 4294967296.0, 4294967295.0, 2147483648.0, -2147483649.0, 1e100, 1.5e300, 0.000001, 0.0000001, 100.0, 1e20, 1e21, 12345.6789, 5e-7, 4.35, 0.5, 2.5, 1/3, 2/3, 8.41e21, 123e-20, 1.2345678901234567e-7, 2**53 + 2.0, 2**63 + 0.0, 2**64 + 0.0, 2**31 + 0.0, 2**32 + 0.0, 2**32 + 1.0, -2**31 + 0.0, 1e15, 1e16, 1.5e16, 123456789.123456789, 5.0e-324, 1.0e23, 8.5e-8, 9.999999999999999e22, 1e22, 1e23, 4.8e-324, 3e-324]
bitslist = [bits(x) for x in SPECIAL]
for _ in range(max(4000, N // 2)):
    k = rng.random()
    if k < 0.35:
        bitslist.append("%016x" % rng.getrandbits(64))
    elif k < 0.55:
        e = rng.randint(-330, 310); m = rng.randint(1, 10**rng.randint(1, 17))
        try: x = float("%de%d" % (m, e))
        except Exception: x = 0.0
        bitslist.append(bits(x * rng.choice([1, -1])))
    elif k < 0.7:
        x = float(rng.randint(-2**60, 2**60)) / rng.choice([1, 1, 1, 2, 4, 10, 100, 1000]); bitslist.append(bits(x))
    elif k < 0.85:
        # near ties: a short decimal one ulp apart
        x = float(rng.randint(1, 10**15)) * 10.0 ** rng.randint(-25, 25)
        b = struct.unpack("<Q", struct.pack("<d", x))[0] + rng.randint(-2, 2)
        bitslist.append("%016x" % (b & 0xffffffffffffffff))
    else:
        x = rng.choice([0.5, 1.5, 2.5, 3.5, 0.25, 0.75]) * 10.0 ** rng.randint(-30, 30); bitslist.append(bits(x))
for b in bitslist:
    ops.append({"op": "numstr", "bits": b})

# ---------------------------------------------------------------- tagged values
UNDEF = {"$undef": 1}
def rnd_val(r, depth=0):
    k = r.random()
    if depth > 2: k *= 0.6
    if k < 0.07: return UNDEF
    if k < 0.14: return None
    if k < 0.22: return r.choice([True, False])
    if k < 0.34: return r.choice([0, 1, -1, 5, 2015, 6, 7, 1.5, -0.5, 1e21, 1e-7, 4294967301, 2147483648, -2147483649, 123456789.5, 0.1, 1e300])
    if k < 0.55:
        return r.choice(["", " ", "0", "5", "x", "abc", "0x10", " 7 ", "1e3", "1e", "-1", "+1", "Infinity", "-Infinity", "NaN", "null", "undefined", "true", "[]", "5x", "\t6\n", "0b11", "0o7", "1_0", ".5", "5.", "é", "😀", "length", "__proto__", "constructor", "toString", "2015", "\u00a05", "\ud83d".replace("\ud83d", "x") + "y", "a\u2028b", "0.0", "00", "010", "-0", "1e400"])
    if k < 0.78:
        return [rnd_val(r, depth + 1) for _ in range(r.choice([0, 0, 1, 1, 1, 2, 3]))]
    d = {}
    for _ in range(r.choice([0, 1, 1, 2, 3])):
        d[r.choice(["a", "b", "ecma", "x", "0", "1", "2", "10", "length", "$a", "$b", "", "__proto__", "constructor", "hasOwnProperty", "é", "01", "4294967295", "9", "-1"])] = rnd_val(r, depth + 1)
    return d

def prune_proto(v):
    return v

for _ in range(max(3000, N // 3)):
    ops.append({"op": "val", "v": rnd_val(rng)})
# objects with non-callable toString / valueOf own properties (ToPrimitive quirks)
for v in [{"toString": 1}, {"valueOf": 1}, {"toString": 1, "valueOf": 2}, [{"toString": 1}], [[{"valueOf": 1}]], {"toString": None}, {"toString": "x", "valueOf": "y"}, {"a": 1}, {}, [], [[]], [[], []], [None], [UNDEF], [[None]], [1, [2, [3]]], [[5]], [["5"]], [True], [False], ["  7  "], [{}], [[{}]], {"__proto__": 1}, {"__proto__": {"toString": 1}}]:
    ops.append({"op": "val", "v": v})

KEYS = ["length", "0", "1", "x", "a", "", "properties", "cache", "vars", "props", "global_defs", "comments", "reserved", "domprops", "files", "url", "base", "compress", "ecma", "é", "2", "10", "5", "01", "-1", "1.5"]
for _ in range(max(3000, N // 3)):
    ops.append({"op": "get", "v": rnd_val(rng), "key": rng.choice(KEYS)})
    ops.append({"op": "set", "v": rnd_val(rng), "key": rng.choice(KEYS[1:]), "val": rnd_val(rng, 1)})
    ops.append({"op": "has_delete", "v": rnd_val(rng), "key": rng.choice(KEYS)})

# ---------------------------------------------------------------- stringify of tagged values (via val.json) and map conversion
for _ in range(max(1500, N // 6)):
    d = {}
    for _ in range(rng.randint(0, 6)):
        d[rng.choice(["$a", "$b", "a", "$", "$$", "$x$y", "$0", "$10", "$length", "$__proto__", "x", "$é", "", "$ ", "$constructor"])] = rnd_val(rng, 2)
    ops.append({"op": "map", "obj": d})
for v in [UNDEF, None, 1, "x", [1], [], {}, [UNDEF]]:
    ops.append({"op": "map", "obj": v})

# ---------------------------------------------------------------- defaults()
DEF_KEYS = ["a", "b", "ecma", "builtins_ecma", "c", "0", "1", "length", "constructor", "x", "toplevel", "compress", "__proto__", "hasOwnProperty", "10", "é"]
for _ in range(max(6000, N // 2)):
    nd = rng.randint(0, 5)
    defs = {}
    for _ in range(nd):
        defs[rng.choice(DEF_KEYS)] = rnd_val(rng, 2)
    k = rng.random()
    if k < 0.12: args = rng.choice([True, False, None, UNDEF, 0, 1, "", "abc", "x", 5, [], [1], [1, 2], {}])
    elif k < 0.45:
        args = {}
        for _ in range(rng.randint(0, 5)):
            args[rng.choice(DEF_KEYS)] = rnd_val(rng, 2)
    elif k < 0.6:
        args = {}
        for key in list(defs)[:rng.randint(0, 4)]:
            args[key] = rnd_val(rng, 2)
        if rng.random() < 0.3: args[rng.choice(DEF_KEYS)] = rnd_val(rng, 2)
    elif k < 0.8:
        args = {}
        for key in list(defs):
            args[key] = rnd_val(rng, 2)
        args["ecma"] = rnd_val(rng, 2)
        if "ecma" not in defs and rng.random() < 0.5: defs["ecma"] = rnd_val(rng, 2)
    else:
        args = rnd_val(rng)
    ops.append({"op": "defaults", "args": args, "defs": defs, "croak": rng.random() < 0.6})
for ecma in [5, 6, 7, 8, 9, 2015, 2014, 4, 0, -1, 2020, 1.9, 6.9, 2014.9, 5.5, "6", "2015", "x", " 7 ", None, UNDEF, True, False, [], [6], [[6]], ["7"], [6, 7], {}, "0x10", 4294967301, 4294967302, -4294967290, 1e10, "1e1", "Infinity", float(2**31), 2**31 - 1, "NaN"]:
    for key in ("ecma", "builtins_ecma"):
        ops.append({"op": "defaults", "args": {key: ecma}, "defs": {key: 5, "other": 1}, "croak": True})
        ops.append({"op": "defaults", "args": {key: ecma}, "defs": {key: UNDEF}, "croak": False})

# ---------------------------------------------------------------- format_object
for _ in range(max(400, N // 30)):
    defs = {}
    for _ in range(rng.randint(0, 6)):
        defs[rng.choice(["a", "bb", "ccc", "reserved", "x", "", "\u00e9\u00e9", "nth_identifier", "ab", "cache", "0", "1", "10"])] = rnd_val(rng, 2)
    ops.append({"op": "fmt", "defs": defs})

with open("/tmp/jsvalue-ops-%d.jsonl" % seed, "w") as fh:
    for o in ops:
        fh.write(json.dumps(o, ensure_ascii=False) + "\n")
path = "/tmp/jsvalue-ops-%d.jsonl" % seed
data = open(path, "rb").read()

def run(cmd):
    p = subprocess.run(cmd, input=data, capture_output=True, timeout=3000)
    if p.returncode != 0:
        print(cmd, "exit", p.returncode, p.stderr.decode()[:500])
    return p.stdout.decode("utf-8", "replace").split("\n")

rs = run([BIN])
ns = run(["node", os.path.join(HERE, "jsvalue_node.mjs")])
bad = 0
by = collections.Counter(); badby = collections.Counter()
for o, a, b in zip(ops, rs, ns):
    by[o["op"]] += 1
    ja, jb = json.loads(a) if a else None, json.loads(b) if b else None
    # V8 messages hold lone surrogates as such; ours print U+FFFD (what stderr gets anyway)
    def wf(x):
        return json.loads(json.dumps(x).replace("\\ud83d", "\\ufffd")) if isinstance(x, (dict, list)) else x
    if ja != jb:
        badby[o["op"]] += 1
        bad += 1
        if bad <= 25:
            print("MISMATCH", json.dumps(o, ensure_ascii=False)[:300].encode("utf-8", "replace").decode())
            print("  rust:", json.dumps(ja, ensure_ascii=False)[:400].encode("utf-8", "replace").decode())
            print("  node:", json.dumps(jb, ensure_ascii=False)[:400].encode("utf-8", "replace").decode())
print("ops %d (%s), lines rust %d node %d, mismatches %d (%s)" % (len(ops), dict(by), len(rs), len(ns), bad, dict(badby)))
os.remove(path)
sys.exit(1 if bad else 0)
