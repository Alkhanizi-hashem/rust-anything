#!/usr/bin/env python3
"""genopts.py out.jsonl: option-handling cases for lib/compress/index.js's Compressor constructor and
compress(): every option given in odd JS types (strings, arrays, numbers, null, regexps) over a bank of
small programs. Compare with `diffbatch.py` (Rust vs Terser's minify)."""
import json, sys, itertools

BANK = [
    # sequences, join_vars, conditionals, side effects
    "var a = 1; a++; b(); c(); if (x) y(); else z(); for (var i = 0; i < 3; i++) d(i); return_(a);",
    "function f(a, b) { if (a) return 1; else return 2; } function g(c) { var d = c + 1; return d; } console.log(f(1), g(2));",
    "var o = {a: 1, b: 2}; console.log(o.a + o.b, typeof o.c, typeof x === 'undefined', void 0 === y);",
    "!function(){ var t = Math.floor(1.5); console.log(t, Math.max(1, 2), [1,2,3].length, 'abc'.length); }();",
    "(function(){ console.log('x'); debugger; foo.bar(); console.warn('y'); console.error(1) })(); pure(1); Math.sin(1); var q = new Foo();",
    "var a = function() { return 1 }; var b = () => 2; class C { m() { return 3 } } console.log(a(), b(), new C().m());",
    "function f() { var x = 5; return function() { return x } } var h = f(); console.log(h());",
    "var u = undefined, i = Infinity, n = NaN; console.log(u, i, n, -i, 1/0, 0/0);",
    "'use strict'; var a = 1; function f() { 'use strict'; return a } console.log(f());",
    "label: for (var i = 0; i < 5; i++) { if (i) continue label; else break label; } switch (x) { case 1: a(); break; case 2: b(); break; default: c() }",
    "var s = 'a' + 'b' + c + 'd'; var t = `x${1}y${s}`; var r = /a/.test(s); var e = [1,2,3].indexOf(2); var j = [1,2].join('-');",
    "export var a = 1; export function b() { return a } export default class {}; import x from 'y'; console.log(x);",
    "try { a() } catch (e) { b(e) } finally { c() } if (0) { d() } while (0) e(); do f(); while (0);",
    "var a = {x: 1, y: [1, 2], z: {w: 3}}; console.log(a.x, a.y[0], a.z.w); function g() { return a }",
    "console.log(X, Y, Z, W, A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, a.b.c, Math.PI, x.y, x.y.z, o, undefined, NaN, Infinity, Z.a, Z[1], W[0], Z['b']); X = 2; Y.k = 1; delete Z.b; typeof X; X++; ({X}); (function(X){ return X })(1); try{}catch(X){X}; for (X in o); [X] = [1]; ({Y} = {}); new X; X`t`; X?.a; X(); a.b.c = 1; a.b.c(); Math.PI++; var u = undefined; u = NaN; Infinity = 1;",
    "async function f() { await 1; for await (var x of y) z(x); } function* g() { yield 1; yield* h(); } f(); g();",
    "var a = b ? c : d; var e = f && g || h; var i = !!j; var k = !(l == m); var n = typeof o == 'string'; if (!p) q(); else r();",
]

GD = [
    {"DEBUG": False},
    {"@PROD": "1+1", "X": 3},
    {"a": {"b": 1}},
    {"obj": {"x": 1, "y": [1, 2]}, "arr": [1, "a", None], "nul": None, "str": "s", "t": True},
    {"@fn": "function(){ return 1 }", "b.c": 5},
    {"@a": "[1,2,{b:3}]", "console.log": "noop"},
    {"@X": "1", "Y": {"$re": ["x", "g"]}, "Z": {"1": 2, "0": 3, "b": 4, "a": {"$re": ["y", ""]}}, "W": [{"$re": ["z", "i"]}, {"n": [1]}]},
    {"@A": "'s'", "@B": "undefined", "@C": "-1", "@D": "!0", "@E": "a.b", "@F": "typeof x", "@G": "[]", "@H": "({})", "@I": "(function(){ return 1 })", "@J": "(()=>2)", "@K": "x = 1", "@L": "`t`", "@M": "1n", "@N": "/r/", "@O": "null", "@P": "void 0", "@Q": "a, b"},
    {"undefined": 1, "NaN": 2, "Infinity": 3},
    {"a.b.c": 1, "Math.PI": 3, "x.y": {"z": 1}, "o": {"$re": ["q", ""]}},
    {"1": 1, "0": 2, "x": 3},
]

UNDEF = {"$undef": 1}
VARIANTS = []
def add(**kw): VARIANTS.append(kw)

# numbers/strings/arrays for numeric options
for v in [0, 1, 2, 3, 5, 800, 1.5, -1, "1", "5", " 7 ", "+5", ".5e1", "1e1", "\u00a05", "5\u00a0", "\u16805", "\u20005", "\u200a5", "\u20285", "\u20295", "\u202f5", "\u205f5", "\u30005", "\ufeff5", "\u180e5", "\u200b5", "\u00855", "\t5\n", "\u000b5\u000c\r", "1e+1", "1E-1", ".5e+1", "-1e+0", "+0x1", "-0b1", "1_0", "١", "1 2", "0x1p3", "0b11", "0o17", "Infinity", "-Infinity", "abc",
          "", "1e", "0x", "5.", None, True, False, [1], [], [5], [None], [1, 2], [True], ["1"], [[1]], [[]], [{"$re": ["a", ""]}], ["1e0"], ["0x1"], [False], [None, None], [0], {"$num": "Infinity"}, {"$num": "NaN"}, 1e10, 4294967297, -4294967297]:
    add(sequences=v)
add(sequences=UNDEF)
for k in ["passes", "inline", "ecma", "builtins_ecma", "toplevel", "pure_getters", "pure_funcs", "top_retain", "global_defs", "keep_fnames", "keep_classnames", "drop_console", "unsafe", "defaults", "module", "evaluate", "reduce_vars", "unused", "collapse_vars", "hoist_props", "booleans", "side_effects"]:
    add(**{k: UNDEF})
    add(**{k: UNDEF, "toplevel": True, "unsafe": True, "passes": 2})
for v in [0, 1, 2, 3, "2", "3", None, True, False, [2], {"$num": "NaN"}, 1.5, -1]:
    add(passes=v)
for v in [0, 1, 2, 3, True, False, "2", None, "abc", [3]]:
    add(inline=v)
for v in [3, 5, 6, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023, 2100, "2017", 7, 8, 9, 10, 11, 12, None, True, False, "abc", [2020]]:
    add(ecma=v)
for v in [5, 2015, 2020, 6, 11, "2020", None, False, "x"]:
    add(builtins_ecma=v, unsafe=True)
    add(builtins_ecma=v, unsafe=False, builtins_pure=True)
for v in [True, False, "funcs", "vars", "funcs,vars", "vars,funcs", "other", "", None, 1, 0, [], ["funcs"], {"$re": ["funcs", ""]}]:
    add(toplevel=v)
    add(toplevel=v, unused=True)
for v in [True, False, "strict", "other", "", None, 0, 1, [], ["a"], ["strict"], ["a", "strict"], [None, "strict"], {"$re": ["strict", ""]}, {"x": "strict"}, "strictly", "STRICT"]:
    add(pure_getters=v)
    add(pure_getters=v, unsafe=True, toplevel=True)
for v in [None, False, True, "Math.floor", "Math", "Math.floor,pure", "pure", ["Math.floor"], ["pure", "Math.sin"], [], [1, None], 0, 1, "", {"a": 1}]:
    add(pure_funcs=v)
    add(pure_funcs=v, toplevel=True, unsafe=True)
for v in [None, False, True, "a,b", "a", "f,g,h", ["a", "b"], ["f"], [], {"$re": ["^[a-c]", ""]}, {"$re": ["", ""]}, {"$re": ["x", "i"]}, 0, 1, "", [1, None], {"a": 1}]:
    add(top_retain=v)
    add(top_retain=v, toplevel=True)
    add(top_retain=v, toplevel=False)
for v in GD:
    add(global_defs=v)
    add(global_defs=v, toplevel=True)
    add(global_defs=v, unsafe=True, passes=2)
add(global_defs={"@bad": "1 +"})
add(global_defs={"@bad": 1})
add(global_defs={"@bad": None})
add(global_defs={"@bad": True})
add(global_defs={"@bad": ["x"]})
add(global_defs=True)
add(global_defs=None)
add(global_defs=[1])
add(global_defs="x")
add(global_defs=0)
for v in [True, False, {"$re": ["^f", ""]}, {"$re": ["^[a-c]", "i"]}, {"$re": ["", ""]}, "f", None, 1, "x,y", ["f"], 0]:
    add(keep_fnames=v)
    add(keep_classnames=v)
    add(keep_fnames=v, keep_classnames=v, toplevel=True, unused=True)
for v in [True, False, "console", ["log"], ["console.log"], {"$re": ["a", ""]}, 0, 1, "", None, "log", ["warn", "log"]]:
    add(drop_console=v)
    add(drop_console=v, passes=2)
for b in ["arguments", "arrows", "booleans", "booleans_as_integers", "collapse_vars", "comparisons", "computed_props", "conditionals",
          "dead_code", "directives", "drop_console", "drop_debugger", "evaluate", "expression", "hoist_funs", "hoist_props", "hoist_vars",
          "if_return", "join_vars", "keep_fargs", "keep_infinity", "lhs_constants", "loops", "negate_iife", "properties",
          "pure_new", "reduce_funcs", "reduce_vars", "side_effects", "switches", "typeofs", "unsafe", "unsafe_arrows", "unsafe_comps",
          "unsafe_Function", "unsafe_math", "unsafe_symbols", "unsafe_methods", "unsafe_proto", "unsafe_regexp", "unsafe_undefined",
          "unused", "toplevel", "module", "ie8", "builtins_pure", "defaults"]:
    for val in (True, False):
        add(**{b: val})
        add(**{b: val, "toplevel": True, "unsafe": True})
        add(**{b: val, "defaults": False})
        add(**{b: val, "passes": 2, "hoist_funs": True})
        add(**{b: val, "ecma": 2020, "toplevel": True, "unsafe": True, "passes": 2})
for v in [0, 1, "x", None, True]:
    add(unknown_option=v)
add(defaults=False)
add(defaults=False, toplevel=True)
add(defaults=False, unused=True, toplevel=True, reduce_vars=True)
add(defaults=False, sequences=True, join_vars=True, evaluate=True, conditionals=True, booleans=True)
add(defaults=0)
add(defaults=None)
add(defaults="")
add(hoist_funs=True, hoist_vars=True, hoist_props=True, toplevel=True)
add(module=True, toplevel=False)
add(module=True, ecma=2015)
add(expression=True, passes=3)
add(arguments=True, keep_fargs=False, unused=True)
add(unsafe=True, unsafe_math=True, unsafe_comps=True, unsafe_proto=True, unsafe_regexp=True, unsafe_undefined=True, unsafe_methods=True, unsafe_symbols=True, unsafe_arrows=True, unsafe_Function=True, ecma=2020, passes=3, toplevel=True)
add(pure_new=True, side_effects=True, toplevel=True)

MANGLES = [False, {}, {"toplevel": True}, {"keep_fnames": True}, {"module": True}, {"reserved": ["a", "b"], "toplevel": True}, {"eval": True}, {"safari10": True}]

def main(out):
    n = 0
    with open(out, "w") as f:
        for ci, code in enumerate(BANK):
            for vi, v in enumerate(VARIANTS):
                top = {}
                comp = dict(v)
                for k in ("module", "ie8"):
                    if k in comp:
                        top[k] = comp.pop(k)
                mg = MANGLES[(ci + vi) % len(MANGLES)] if (ci + vi) % 5 == 0 else False
                opts = dict(top, compress=comp, mangle=mg)
                if (vi + ci) % 7 == 0:
                    opts["toplevel"] = True
                f.write(json.dumps({"code": code, "options": opts}) + "\n")
                n += 1
    print(n, "cases ->", out)

main(sys.argv[1])
