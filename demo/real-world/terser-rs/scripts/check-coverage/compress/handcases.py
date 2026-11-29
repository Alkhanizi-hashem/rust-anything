#!/usr/bin/env python3
"""handcases.py out.jsonl: hand-written inputs aimed at branches of lib/compress/*.js that the fixtures and the
fuzzers did not reach (found from the uncovered lines of the Rust port). Each entry is (code, compress options or
a full minify options dict); diffbatch.py compares Rust with Terser's minify on each."""
import json, sys
CASES = []
def add(code, opts=None, top=None, **kw):
    """opts and kw are compress options; top holds top-level minify options (parse, module, ecma, toplevel, mangle...)"""
    c = dict(opts or {})
    c.update(kw)
    o = {'compress': c, 'mangle': False}
    o.update(top or {})
    CASES.append({'code': code, 'options': o})
def D(**kw):  # defaults off
    return dict(defaults=False, **kw)

# --- index_b: associative reordering (a | (1 | (2 | d)))
for op in ['|', '&', '^']:
    add('x = a %s (1 %s (2 %s d));' % (op, op, op))
    add('x = (a %s 1) %s ((2 %s d) %s e);' % (op, op, op, op))
    add('x = (a %s 1) %s (2 %s d);' % (op, op, op))
    add('x = (+a %s 1) %s (2 %s +d);' % (op, op, op))
for op in ['*', '+']:
    add('x = (+a %s 1) %s (2 %s +d);' % (op, op, op), unsafe_math=True)
    add('x = +a %s (2 %s (3 %s +d));' % (op, op, op), unsafe_math=True)
    add('x = (+a %s 2) %s 3; y = (2 %s +a) %s 3; z = 3 %s (+a %s 2);' % (op, op, op, op, op, op), unsafe_math=True)
    add('x = (a %s 1n) %s (2n %s d);' % (op, op, op), unsafe_math=True)

# --- loops with a body that starts with break
add('for (i = 0; x; y) { break; }')
add('for (var i = 0; x; y) { break; }')
add('for (i = 0; ; y) { break; z(); }', D(dead_code=True, loops=True))
add('for (;;) { if (a) break; b(); }', D(dead_code=True, loops=True))
add('while (a) { if (b) break; c(); } do { if (b) break; c(); } while (a);', D(loops=True, dead_code=True))
add('for (var i = 0; i < n; i++) { if (a(i)) { break; } else { c(); } d(); }', D(loops=True, dead_code=True))
add('for (var i = 0; i < n; i++) { if (a(i)) { c(); } else { break; } d(); }', D(loops=True, dead_code=True))
add('for (var i in o) { if (a(i)) { break; } d(); }', D(loops=True, dead_code=True))
add('L: for (var i = 0; i < n; i++) { if (a(i)) { break L; } d(); }', D(loops=True, dead_code=True))

# --- switch
for opts in (D(switches=True), D(switches=True, dead_code=True), D(switches=True, dead_code=True, evaluate=True), dict(), D(switches=True, dead_code=True, evaluate=True, conditionals=True, side_effects=True)):
    add('switch (1) { case 2: a(); break; case 1: b(); break; }', opts)
    add('switch (x) { case 2: a(); break; default: z(); case 1: b(); break; }', opts)
    add('switch (x) { case 1: a(); case 2: a(); break; default: a(); }', opts)
    add('switch (x) { default: a(); }', opts)
    add('switch (x) { }', opts)
    add('switch (x()) { case 1: }', opts)
    add('switch (3) { case 1: a(); break; case 2: b(); }', opts)
    add('switch (3) { case 1: a(); break; default: z(); case 3: b(); }', opts)
    add('switch (3) { case 1: a(); case 3: b(); default: z(); }', opts)
    add('switch (x) { case 1: a(); break; case 1: b(); break; case 2: b(); break; }', opts)
    add('switch (x) { case f(): a(); break; case 1: b(); break; default: c() }', opts)
    add('switch (x) { case 1: case 2: a(); break; case 3: default: b(); }', opts)
    add('switch (x) { case 1: a(); return; case 2: return; default: b(); }', opts, top={'parse': {'bare_returns': True}})
    add('L: switch (x) { case 1: a(); break L; default: b(); break L; }', opts)
    add('switch (x) { case 1: { a(); break; } case 2: { b(); break; } default: { c(); } }', opts)
    add('switch (typeof x) { case "number": a(); break; case "string": b(); break; default: c(); }', opts)
    add('switch (x) { case 0: switch (y) { case 0: a(); } break; default: switch (y) { case 1: b(); } }', opts)
    add('switch (x) { default: case 1: a(); break; case 2: b(); }', opts)
    add('switch (x) { case 1: break; case 2: break; default: break; }', opts)
    add('switch (x) { case 1: var q = 1; break; case 2: function ff() {} break; default: let z = 1; }', opts)

# --- inline.rs
add('function f(){ return 1 } export default f;', top={'module': True})
add('function f(){ return 1 } export default f;', top={'module': True}, toplevel=True, passes=2)
add('export default function f(){ return 1 } g(f());', top={'module': True})
add('function f(){ return 1 } x = f();', top={'toplevel': True}, top_retain=['f'])
add('function f(){ return g(1) } x = f(); y = function(){ return f }', top={'toplevel': True}, top_retain='f')
add('x = (function(a){ var b = a; return })(g()); y = (function(a){ var b = a; return })();')
add('for (var i = 0; i < 2; i++) { x = (function(a){ var b = a; return })(g()); }')
add('for (var i = 0; i < 2; i++) { var t = (function(a){ if (a) return; g(); })(i); }')
add('/*@__PURE__*/ (function(a){ return a; })(x);')
add('/*@__NOINLINE__*/ (function(a){ var q = a; return q + 1; })(x);')
add('var f = function(a){ var q = a; return q + 1; }; y = /*@__NOINLINE__*/ f(x); z = /*@__INLINE__*/ f(x);')
add('var f = function(a){ for (var q = a; q < 3; q++) g(q); return q; }; y = /*@__INLINE__*/ f(x);')
add('function f(a){ for (var q = a; q < 3; q++) g(q); return q; } y = /*@__INLINE__*/ f(x); z = f(1);', toplevel=True)
add('x = /*@__INLINE__*/ (function(a){ for (var q = a; q < 3; q++) g(q); return q; })(x);')
# --- switch on BigInt and RegExp (strict_eq of Val::Any / Val::Regex)
for opts in (D(switches=True, dead_code=True, evaluate=True), dict()):
    add('switch (1n) { case 1n: a(); break; case 2n: b(); break; default: c() }', opts)
    add('switch (2n) { case 1n: a(); break; case 2n: b(); break; default: c() }', opts)
    add('switch (/a/) { case /a/: a(); break; default: c() }', opts)
    add('switch ([1]) { case [1]: a(); break; default: c() }', opts)
    add('switch (x) { case 1n: a(); break; case 1n: b(); break; default: c() }', opts)
    add('switch (x) { case /a/: a(); break; case /a/: b(); break; default: c() }', opts)
    add('switch (null) { case null: a(); break; case undefined: b(); break; default: c() }', opts)
    add('switch (undefined) { case null: a(); break; case void 0: b(); break; default: c() }', opts)
    add('switch ("a") { case "a": a(); break; case "b": b(); break; default: c() }', opts)
    add('switch (true) { case true: a(); break; case !0: b(); break; default: c() }', opts)
    add('switch (NaN) { case NaN: a(); break; default: c() }', opts)
    add('switch (0) { case -0: a(); break; default: c() }', opts)
# --- sequences option as strings / arrays / numbers
for v in ['1', '5', '+5', '1e+1', [1], [], [True], ['1'], ' 7 ', 'abc', None, 1.5, 0, 200, 800]:
    add('a(); b(); c(); d(); e(); f(); g(); x = 1; y = 2; for (;;) { h(); i(); j(); }', D(sequences=v))
    add('a(); b(); c(); d(); e(); f(); g(); x = 1; y = 2; if (u) { h(); i(); j(); } else { k(); l(); m(); }', D(sequences=v, conditionals=True))
    add('function f() { a(); b(); c(); d(); e(); return x }', D(sequences=v, if_return=True))

# --- reduce_vars: IIFE with `arguments`, compound assignment / ++ on variables with no or odd fixed values
for opts in (dict(), D(reduce_vars=True, unused=True, evaluate=True, toplevel=True, collapse_vars=True), D(reduce_vars=True, evaluate=True, toplevel=True, passes=2)):
    add('(function(a, b){ console.log(arguments[0], a, b); })(1, 2); (function(a){ a = 2; return arguments[0] + a })(1);', opts)
    add('(function(a){ "use strict"; return arguments[0] + a })(1); (function(a, b){ return arguments.length + b })(g());', opts)
    add('var a; a += 1; console.log(a); var b; b++; console.log(b); var c; c *= 2; ++c; console.log(c);', opts)
    add('function f(){} f += 1; console.log(f); function g(){} g++; console.log(g); var h = function(){}; h -= 1; console.log(h);', opts)
    add('var a = 1; a += 2; a += 3; console.log(a); var b = "s"; b += "t"; b += 1; console.log(b);', opts)
    add('var a = 1; if (x) a++; console.log(a); var b = 0; for (;x;) b += 1; console.log(b);', opts)
    add('(function(){ var a, b = 1; a ||= 2; b &&= 3; console.log(a, b); var c = null; c ??= 4; console.log(c) })();', opts)
    add('(function(a, b){ var q = a ? b : 2; console.log(q) })(1);', opts)
    add('(function(a, a){ return a })(1, 2); (function([a], {b}, ...c){ return a + b + c })([1], {b: 2}, 3);', opts)
    add('(function(a = 1, b = a){ return a + b })(); (async function(a){ await a; return a })(1);', opts)
# --- collapse_vars with `using`, funarg, destructuring
for opts in (dict(), D(collapse_vars=True), D(collapse_vars=True, reduce_vars=True, unused=True, evaluate=True, toplevel=True)):
    add('function t(){ var a = f(); using u = g(); return a + u }', opts)
    add('function t(){ var a = f(); { using u = g(); h(a); } }', opts)
    add('async function t(){ var a = f(); await using u = g(); h(a); }', opts)
    add('function t(){ var a = f(); for (using u of g()) h(a); }', opts)
    add('(function(a, b){ return b })(1); (function(a, b){ return b + a })(undefined); (function(a, b){ return a })(NaN, Infinity);', opts)
    add('(function(a, b){ x = b; y = a; })(1); (function(a, b){ x = a; y = b; })(f(), NaN);', opts)
    add('(function(a, b){ return a(b) })(Infinity); (function(a, b){ g(a); return b; })(undefined, NaN);', opts, unsafe_undefined=True)
    add('function f(a){ var b = a; return b + 1 } function g(a, b){ b = a; a = 1; return b }', opts)
    add('var a = f(); var b = a; var c = b; g(c);', opts)
    add('var {a, b} = f(); g(a); var [c, d] = h(); g(d, c);', opts)
    add('x = [1, y].join(false); z = [1, y].join(true); w = [1, y].join(0); v = [y].join(null); u = [y, 2].join(undefined);', opts)
# --- inference: may_throw / has_side_effects / is_constant_expression on classes, chains, optional calls
for opts in (dict(), D(side_effects=True), D(dead_code=True, evaluate=True), D(unused=True, toplevel=True, reduce_vars=True, reduce_funcs=True), D(inline=True, reduce_vars=True, toplevel=True, unused=True)):
    add('try { class A extends B {} } catch (e) { g(e) }', opts)
    add('try { class A { static { g() } } } catch (e) { h() }', opts)
    add('try { class A { static x = 1; [k]() {} } } catch (e) { h() }', opts)
    add('try { class A { static [f()] = 1; } } catch (e) { h() }', opts)
    add('class A { static { g() } } x = A; var B = class extends C {}; y = B;', opts)
    add('class A { [k] = 1; static p = f(); } x = new A();', opts)
    add('function f(){ class A { static { this.x = 1 } } return A } y = f();', opts)
    add('try { null?.a } catch (e) { g() } try { undefined?.[x] } catch (e) { g() } try { void 0?.() } catch (e) { g() } try { null?.a.b.c } catch (e) { g() }', opts)
    add('null?.a; undefined?.[x]; void 0?.(); null?.a.b(); (null)?.[f()]; (void 0)?.m(g());', opts)
    add('var n = null; n?.a; n?.[f()]; n?.(); var u; u?.a; u?.b(g()); y = n?.a.b;', opts)
    add('a?.b.c; a?.[0]; a?.(); a?.b?.(); (a?.b).c; delete a?.b; delete a?.b.c; x = a?.b ?? 1;', opts)
    add('try { a?.b } catch (e) { g() } try { a?.[b] } catch (e) { g() } try { a?.() } catch (e) { g() }', opts)
    add('x = typeof null?.a; y = void null?.[0]; z = !undefined?.a;', opts)
    add('x = -(~a); y = ~(~a); z = ~-a; w = -(1 | a); v = (a | 0) | 0; u = ~(a | b);', opts)
    add('x = !(a & b); y = !(~a); z = !(-a); w = ~~a; u = ~(~a & b); t = !!~a; s = !~a;', opts)
    add('if (!(a | 0)) g(); if (!(a === 1)) h(); x = !(a, b); y = !(a ? b : c); z = !(a && b); w = !(a || b);', opts)
    add('x = !(typeof a); y = !(void 0); z = !(a = 1); w = !(a += 1); v = !(a++); u = !(function(){}); t = !(class {}); s = !(() => 1);', opts)
    add('x = !(a, !b); y = !(!a); z = !!(a, b); w = !(+a); v = !(-1); u = !(1n); t = !(`a`); s = !([]);', opts)
    add('x = !((a, b) ? c : d); y = ~(a, b); z = -(a, b); w = +(a ? b : c);', opts)
    add('x = ~(~(1)); y = ~(1000000000000); z = ~(-1); w = ~(0); v = ~(4294967296); u = -(~(1.5));', opts, evaluate=True)

# --- drop_side_effect_free: computed keys with values, class members; get_simple_key with true/null/bigint keys
for opts in (dict(), D(side_effects=True), D(side_effects=True, unused=True, toplevel=True), D(side_effects=True, pure_getters=True, unsafe=True)):
    add('({[a()]: b()}); ({[a()]: 1, [b()]: c()}); ({ get [a()]() { return 1 } }); ({ [a()]() {} }); ({ [a()]: b, c: d() });', opts)
    add('(class { [a()]() {} static [b()] = c(); }); (class extends f() { [a()] = 1; }); (class { static { g() } });', opts)
    add('[...a()]; [a(), , b()]; ({...a()}); ({a: b()}); ({a, b}); (function(){}); (() => g()); `${a()}`; a`${b()}`; new a(); (a, b, c());', opts)
    add('var o = {true: 1, null: 2, 1: 3, "x": 4, undefined: 5}; console.log(o[true], o[null], o[1], o["x"], o[undefined], o[void 0], o[!0], o[1n]);', opts, toplevel=True)
    add('var o = {true: 1, null: 2, 1: 3}; o[true] = 5; o[null]++; o[1] = o[true] + 1; console.log(o);', opts, toplevel=True)
    add('var o = {a: 1}; o[true] = 2; o[null] = 3; o.b = o[true]; g(o.b);', opts, toplevel=True)
    add('x = [1, 2, 3][true]; y = [1, 2][null]; z = {a: 1}[null]; w = "abc"[true]; v = [1,2,3][1n]; u = [1,2,3]["1"]; t = [1,2,3][1.5];', opts, unsafe=True)
    add('x = ({a: 1, b: 2}).a; y = ({a: 1, b: g()}).a; z = ({a: g(), b: 2}).b; w = ({[k]: 1}).a; v = ({a: 1, ...o}).a; u = ({a: 1, a: 2}).a;', opts, unsafe=True)
    add('x = ({get a() { return 1 }}).a; y = ({set a(v) {}}).a; z = ({a() { return 1 }}).a(); w = ({__proto__: p, a: 1}).a; v = ({a: 1}).__proto__;', opts, unsafe=True)

# --- inference: constant class expressions inlined into functions, bitwise_negate of numbers
for opts in (dict(), D(reduce_vars=True, unused=True, toplevel=True, evaluate=True, reduce_funcs=True), D(reduce_vars=True, toplevel=True, unused=True, inline=True, reduce_funcs=True, collapse_vars=True)):
    add('var A = class { [f()]() {} }; function g() { return new A() } g();', opts, toplevel=True)
    add('var B = class { static p = f(); }; function h() { return new B() } h();', opts, toplevel=True)
    add('var C = class { static { f() } }; function i() { return new C } i();', opts, toplevel=True)
    add('var D = class extends E {}; function j() { return new D } j();', opts, toplevel=True)
    add('var F = class { static p = 1; q = f(); [1]() {} }; function k() { return new F } k();', opts, toplevel=True)
    add('var G = class { static [1+1] = 2; static r = [1, {a: 2}]; }; function l() { return G } l();', opts, toplevel=True)
    add('var H = class extends (1, Object) {}; function m() { return new H } m();', opts, toplevel=True)
    add('var I = {a: 1, [k]: 2}; function n() { return I } n(); var J = [1, ...x]; function o() { return J } o();', opts, toplevel=True)
    add('var K = {a: 1, get b() { return 1 }}; function p() { return K } p(); var L = -1n + 2n; function q() { return L } q();', opts, toplevel=True)
    add('x = ~(a ^ 1.5); y = ~(a ^ 0.5); z = ~(a ^ 1e-7); w = ~(a ^ 5); v = ~(a ^ ~b); u = ~(~a ^ b); t = a ^ -1; s = (a | 0) ^ -1;', opts, evaluate=True)
    add('x = ~(a ^ 1.5) | 0; y = (~(a ^ 0.5)) & b; z = ~(a ^ 2147483648); w = ~(a ^ 4294967295); v = (a >> 0) ^ -1; u = (+a) ^ -1;', opts, evaluate=True)

# --- nullish short-circuited chains as unused values / collapse_vars candidates, classes passed as arguments
for opts in (D(unused=True), D(unused=True, toplevel=True, reduce_vars=True, side_effects=True), D(collapse_vars=True), D(collapse_vars=True, reduce_vars=True, unused=True, toplevel=True, evaluate=True), dict()):
    add('function f(){ var u = null?.a; var v = undefined?.[b()]; var w = null?.(); var x = void 0?.c.d; var y = null?.m(g()); }', opts)
    add('function t(){ var a = null?.x; return foo(a) } function t2(){ var a = undefined?.[k()]; g(); return a } function t3(){ var a = null?.(); g(); return a }', opts)
    add('function t(){ var a = null?.x.y; var b = a; return foo(b) } function t2(){ var a = (null)?.[0].z; h(); return a }', opts)
    add('var q = null?.a; var r = undefined?.[0]; var s = null?.(); var t = void 0?.m(); g(q, r, s, t);', opts, toplevel=True)
    add('function t(n){ var a = n?.x; g(); return a } function t2(n){ var a = n?.[0]; g(); return a } function t3(n){ var a = n?.(); g(); return a }', opts)
    add('(function(A){ return new A() })(class { [f()]() {} }); (function(A){ return new A() })(class { static p = f() });', opts)
    add('(function(A){ return new A() })(class { static { f() } }); (function(A){ return new A() })(class extends B {});', opts)
    add('(function(A){ return new A() })(class { static p = 1; static q = [1, {}]; [1]() {} });', opts)
    add('(function(A, B){ return [new A(), new B()] })(class { static p = 1 }, class extends (1, Object) {});', opts)
    add('(function(f){ return f() })(function(){ return g() }); (function(f){ return f() })(() => this);', opts)
    add('(function(f){ return f() })(function(){ return h }); (function(o){ return o.a })({a: g(), b: 2}); (function(o){ return o.a })({a: 1, [k]: 2});', opts)

if __name__ == '__main__':
    with open(sys.argv[1], 'w') as f:
        for c in CASES:
            f.write(json.dumps(c) + '\n')
    print(len(CASES), 'cases ->', sys.argv[1])
