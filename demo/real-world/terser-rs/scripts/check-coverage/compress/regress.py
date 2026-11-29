#!/usr/bin/env python3
"""regress.py out.jsonl: one or more inputs for every difference this campaign found between the Rust
compressor and Terser (each was a bug of the port); cdiff.py must report all of them as a match."""
import json, sys
C = []
def add(code, compress=None, top=None):
    o = {'compress': compress if compress is not None else {}, 'mangle': False}
    o.update(top or {})
    C.append({'code': code, 'options': o})
U = {'$undef': 1}
# 1. BigInt in a template literal was left as `${10n}`, a long one printed as "[object Object]"
for c in ['x=`a${10n}b`', 'x=`a${12345678901234567890n}b`', 'x=`${0n}`', 'x=`a${-1n}b`']:
    add(c); add(c, {'defaults': False, 'evaluate': True})
# 2. 0n is falsy: `0n && q`, `0n || q`, `if (0n)`, `0n ? a : b`, `for (;0n;)`, `switch (0n)`
add('x = -(0n && q); y = -(1n && q); z = 0n || q; if (0n) a(); else b(); if (!0n) c(); w = 0n ? 1 : 2; for(;0n;) d();')
add('switch (1n) { case 1n: a(); break; case 2n: b(); break; default: c() }', {'defaults': False, 'switches': True, 'dead_code': True, 'evaluate': True})
# 3. `.call(this_arg, ...)` of a function: Terser builds the sequence with `this` undefined (no start/end) and
#    crashes printing a `return` of it ("Cannot read properties of undefined (reading 'comments_before')")
add('x=function(){return (function(){}).call(1,t)}', {'defaults': False, 'unsafe': True})
add('x=function(){throw (function(){}).call(1,t)}', {'defaults': False, 'unsafe': True})
add('x = function(){ var a = (function(){}).call(1,t); return a}', {'defaults': False, 'unsafe': True})
add('x = (function(){}).call(1,t);', {'defaults': False, 'unsafe': True})
# 4. pure_functions / top_retain that are not a list, string, regexp or function: `.includes` is not a function
for v in [True, 1, {'a': 1}]:
    add('x = f(1); var a = 1; console.log(a);', {'pure_funcs': v})
    add('x = f(1); var a = 1; console.log(a);', {'top_retain': v})
    add('var a = 1; x = a;', {'top_retain': v, 'toplevel': True, 'unused': True})
add('x = f(1);', {'pure_funcs': U}); add('var a = 1; x = a;', {'top_retain': U, 'toplevel': True})
# 5. global_defs "@key" whose value is not a string: `S.input is not a function`
for v in [1, None, True, ['x'], {'a': 1}]:
    add('console.log(a);', {'global_defs': {'@a': v}})
# 6. pure_getters / `== true` comparisons on odd values (an array is its join(","), "1" == true)
for v in [['strict'], [None, 'strict'], ['a', 'strict'], {'$re': ['strict', '']}, '1', [1], ['1'], [True], [[1]], 1, True]:
    add('var o = {p: 1}; function f(a) { return a.b.c } console.log(o.p, f({b: {c: 1}}), typeof q.x);', {'pure_getters': v, 'toplevel': True, 'unsafe': True})
    add('var {a, b} = f(); var [c] = g(); console.log(a, c);', {'pure_getters': v, 'toplevel': True, 'unused': True})
    add('function t(){ var {a: u, ...r} = f(); return 1 } t(); var {k} = o;', {'pure_getters': v, 'toplevel': True, 'unused': True})
# 7. sequences / numeric options given as arrays and strings (ToNumber of `[true]` is NaN, of `[[1]]` is 1)
for v in [[True], [[1]], ['1'], [[]], ['0x1'], '1e+1', U]:
    add('a(); b(); c(); d(); e(); f(); g(); x = 1; y = 2;', {'defaults': False, 'sequences': v})
if __name__ == '__main__':
    with open(sys.argv[1], 'w') as f:
        for c in C: f.write(json.dumps(c) + '\n')
    print(len(C), 'cases ->', sys.argv[1])
