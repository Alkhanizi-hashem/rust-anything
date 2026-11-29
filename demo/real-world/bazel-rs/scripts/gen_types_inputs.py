#!/usr/bin/env python3
"""Inputs for the type-system port (TypesDump.run): one operation per line, on types written as s-expressions.

Usage: gen_types_inputs.py <out folder> [seed]
Writes inputs.jsonl (the committed set: hand-written operations plus a sample) and inputs-corpus.jsonl
(every operation on every pair of a pool of types, and operations on random nested types)."""
import itertools, json, random, sys, os

ATOMS = ["Any", "object", "Never", "None", "bool", "int", "float", "str", "Type", "Callable", "NUMERIC",
         "EMPTY_TUPLE", "ANY_STRUCT", "EMPTY_STRUCT", "NO_PARAMS", "ANY_TUPLE", "ANY_COLLECTION"]
GFN = [
    "(gfn int 0 2 (a b) _ _ (a int) (b str))",
    "(gfn int 0 1 (a) _ _ (a int) (b str))",
    "(gfn Any 1 2 (a) (list int) (dict str int) (a int) (b str))",
    "(gfn None 0 0 () _ _)",
    "(gfn int 0 0 (k) _ _ (k int))",
    "(gfn int 2 2 () Any Any (a int) (b int))",
    "(gfn str 0 2 (a) _ _ (a Any) (c Any))",
    "(gfn int 0 2 (a b) _ _ (a Any) (b Any))",
    "(gfn int 0 1 () int str (a int))",
    "(gfn int 1 3 (b) _ _ (a int) (b str) (c int))",
]
POOL = ATOMS + [
    "(list int)", "(listr int)", "(list Any)", "(listr str)", "(list (list int))", "(listr (listr int))",
    "(dict str int)", "(dictr str int)", "(dict str Any)", "(dictr Any Any)", "(dict int (list str))",
    "(set int)", "(set str)", "(set Any)",
    "(tuple int str)", "(tuple)", "(tuple int)", "(tuple int int)", "(htuple int)", "(htuple Any)", "(htuple str)",
    "(coll int)", "(coll Any)", "(coll str)", "(seq int)", "(seq Any)", "(seq (union int str))",
    "(map str int)", "(map Any Any)", "(map str Any)",
    "(union int str)", "(union int None)", "(union str None int)", "(union int float)", "(union (list int) None)",
    "(union Any int)", "(union int Never)", "(union object int)", "(union (listr int) (dict str int))",
    "(struct (a int))", "(struct (a int) (b str))", "(pstruct (a int))", "(pstruct)", "(struct)", "(struct (b str) (a int))",
    "(sfn int)", "(sfn int int str)", "(sfn None Any)", "(sfn Any int)", "(vfn Any)", "(vfn int)",
] + GFN

OPS = ["PLUS", "MINUS", "STAR", "SLASH", "SLASH_SLASH", "PERCENT", "AMPERSAND", "PIPE", "CARET", "LESS_LESS",
       "GREATER_GREATER", "IN", "NOT_IN", "EQUALS_EQUALS", "LESS", "AND", "TILDE", "NOT", "TILDE"]
FIELDS = ["upper", "join", "size", "append", "count", "keys", "get", "add", "a", "b", "zzz"]


def line(*parts):
    return json.dumps({"fn": "run", "args": [" ".join(str(p) for p in parts)]})


def unary(t):
    out = [line(op, t) for op in ("repr", "show", "lv", "rv", "supers", "unfold", "setidx", "setfield", "iscoll",
                                   "sig", "homog", "elem", "tocall", "cinfo")]
    out += [line("field", t, f) for f in FIELDS]
    out += [line("repeat", t, n) for n in (0, 1, 3)]
    out += [line("wret", t, r) for r in ("int", "Never", "(list int)")]
    out += [line("ptype", t, i) for i in (-1, 0, 1, 2)]
    out += [line("ismand", t, i) for i in (-1, 0, 1, 2)]
    out += [line("kwidx", t, n) for n in ("a", "b", "k")]
    return out


def binary(a, b, ops):
    out = [line("assign", a, b), line("consistent", a, b), line("comparable", a, b), line("eq", a, b),
           line("concat", a, b)]
    out += [line("bin", a, op, b) for op in ops]
    out += [line("binh", a, op, b, side) for op in ops[:6] for side in "LR"]
    return out


def rand_type(rng, depth):
    if depth == 0 or rng.random() < 0.3:
        return rng.choice(ATOMS[:11])
    k = rng.choice(["list", "listr", "set", "htuple", "coll", "seq", "dict", "dictr", "map", "tuple", "union", "struct", "pstruct", "sfn"])
    d = depth - 1
    if k in ("list", "listr", "set", "htuple", "coll", "seq"):
        return f"({k} {rand_type(rng, d)})"
    if k in ("dict", "dictr", "map"):
        return f"({k} {rand_type(rng, d)} {rand_type(rng, d)})"
    if k == "tuple":
        return "(tuple " + " ".join(rand_type(rng, d) for _ in range(rng.randint(0, 3))) + ")"
    if k == "union":
        return "(union " + " ".join(rand_type(rng, d) for _ in range(rng.randint(2, 4))) + ")"
    if k in ("struct", "pstruct"):
        names = rng.sample(["a", "b", "c"], rng.randint(0, 3))
        return f"({k} " + " ".join(f"({n} {rand_type(rng, d)})" for n in names) + ")"
    return "(sfn " + rand_type(rng, d) + " " + " ".join(rand_type(rng, d) for _ in range(rng.randint(0, 2))) + ")"


CTORS = [
    "ctor Any", "ctor object", "ctor Never", "ctor None", "ctor bool", "ctor int", "ctor float", "ctor str", "ctor Type",
    "ctor Any int", "ctor list", "ctor list int", "ctor list int str", "ctor list ...", "ctor list ()", "ctor list [ int ]",
    "ctor set", "ctor set (list int)", "ctor dict", "ctor dict int", "ctor dict int str", "ctor dict int str str",
    "ctor Collection", "ctor Collection int", "ctor Sequence", "ctor Sequence str", "ctor Mapping", "ctor Mapping int str",
    "ctor Mapping int", "ctor tuple", "ctor tuple int", "ctor tuple int str", "ctor tuple int ...", "ctor tuple ...",
    "ctor tuple int ... str", "ctor tuple ... int", "ctor tuple ()", "ctor tuple () int", "ctor tuple int () ",
    "ctor tuple int int ...", "ctor tuple [ int ]", "ctor tuple { a int }",
    "ctor struct", "ctor struct { a int }", "ctor struct { a int b str }", "ctor struct { b str a int }",
    "ctor struct { a int } ...", "ctor struct { a int } int", "ctor struct int", "ctor struct { a [ int ] }",
    "ctor struct { }", "ctor struct { } ...", "ctor struct { a int } ... int", "ctor struct [ int ]",
    "ctor Callable", "ctor Callable ... int", "ctor Callable [ int str ] bool", "ctor Callable [ ] None",
    "ctor Callable int int", "ctor Callable [ int ] ...", "ctor Callable [ ... ] int", "ctor Callable [ int ]",
    "ctor Callable ... int str", "ctor Callable { } int", "ctor Callable [ [ int ] ] int", "ctor Callable [ int ] (list int)",
    "ctor Callable [ (union int str) ] (union int None)", "ctor nosuch",
]

HAND = []
for t in ["(union None int str)", "(union (list int) (listr int))", "(union (struct (a int)) (struct (a str)))",
          "(union int (union str None))", "(union None)", "(union)", "(union Never)", "(union Never Never)",
          "(union int int)", "(union (sfn int) (sfn str))", "(union (list int) (list str) (list float))"]:
    HAND += [line(op, t) for op in ("show", "lv", "rv", "unfold", "supers")]
HAND += [line("union", "int", "str"), line("union"), line("union", "Never"), line("union", "int"), line("union", "object", "int"),
         line("union", "None", "int"), line("union", "(list int)", "(listr int)", "(dict str int)", "(set int)"),
         line("union", "(tuple int)", "(htuple int)", "(sfn int)", "(vfn int)", "(struct)", "(pstruct)", "Callable", "NO_PARAMS"),
         line("union", "(map str int)", "(coll int)", "(seq int)", "Type", "float", "bool", "Any")]
HAND += [line(c.replace("ctor ", "ctor ", 1)) if False else json.dumps({"fn": "run", "args": [c]}) for c in CTORS]
# struct field names that need quoting by the printer
for name in ['q"x', 'a\\b', "tab\t", "x\ny", "\x01z", "é", "x y"]:
    pass
HAND += [json.dumps({"fn": "run", "args": ["repr (struct (a\"b int))"]}),
         json.dumps({"fn": "run", "args": ["repr (pstruct (a\\b int) (é str))"]}),
         json.dumps({"fn": "run", "args": ["repr (struct (z int) (a int) (m int))"]}),
         json.dumps({"fn": "run", "args": ["repr (struct (Z int) (a int) (_ int) (B int))"]})]
# errors of the constructors and of the reader
for bad in ["nosuch", "repr", "repr (list", "repr (nosuch int)", "repr foo", "assign int", "bin int PLUS", "bin int NOSUCH int",
            "ctor", "field", "repeat (tuple int) x", "ptype (gfn int 0 0 () _ _) 0", "ismand (gfn int 0 0 () _ _) 0",
            "repr (gfn int 1 0 () _ _)", "repr (gfn int 0 3 () _ _ (a int))", "repr (vfn int) extra", "repr (sfn int) )",
            "repr (gfn int 0 1 () _ _ (a Any))", "repr (gfn int 0 1 (zz) _ _ (a int))", "repr (vfn int int)"]:
    HAND.append(json.dumps({"fn": "run", "args": [bad]}))
for t in ["(gfn int 0 0 (k) _ _ (k int))", "(gfn int 0 1 (a) _ _ (a int) (b str))", "(gfn int 1 1 (a) _ _ (a int))"]:
    HAND += [line("assign", u, t) for u in GFN + ["(sfn int)", "(sfn int int)", "Callable"]]
    HAND += [line("assign", t, u) for u in GFN + ["(sfn int)", "(sfn int int)", "Callable", "(vfn int)", "(vfn Any)"]]


def main():
    out = sys.argv[1]
    seed = int(sys.argv[2]) if len(sys.argv) > 2 else 1
    os.makedirs(out, exist_ok=True)
    rng = random.Random(seed)
    corpus = []
    for t in POOL:
        corpus += unary(t)
    for a, b in itertools.product(POOL, POOL):
        corpus += binary(a, b, OPS)
    for _ in range(20000):
        a, b = rand_type(rng, 3), rand_type(rng, 3)
        for op in ("assign", "consistent", "comparable", "eq"):
            corpus.append(line(op, a, b))
        corpus.append(line("bin", a, rng.choice(OPS), b))
        corpus.append(line("show", a))
        corpus.append(line("lv", a))
        corpus.append(line("supers", a))
    corpus = list(dict.fromkeys(corpus))
    small = HAND[:]
    srng = random.Random(seed + 1)
    for t in POOL:
        small += [line(op, t) for op in ("show", "lv", "rv", "supers", "unfold", "sig", "cinfo", "homog", "tocall")]
        small += [line("field", t, f) for f in ("upper", "append", "keys", "a", "zzz")]
    pairs = list(itertools.product(POOL, POOL))
    srng.shuffle(pairs)
    for a, b in pairs[:1400]:
        small += [line("assign", a, b), line("comparable", a, b)]
        small += [line("bin", a, op, b) for op in srng.sample(OPS, 3)]
    small += corpus[-3000:-2500]
    small = list(dict.fromkeys(small))
    with open(os.path.join(out, "inputs.jsonl"), "w") as f:
        f.write("\n".join(small) + "\n")
    with open(os.path.join(out, "inputs-corpus.jsonl"), "w") as f:
        f.write("\n".join(corpus) + "\n")
    print(len(small), "committed inputs,", len(corpus), "corpus inputs", file=sys.stderr)


main()
