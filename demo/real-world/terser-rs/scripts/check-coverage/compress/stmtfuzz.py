#!/usr/bin/env python3
"""stmtfuzz.py seed n out.jsonl: random statement-level programs aimed at the structural optimizations
(switch, try, loops, labels, if/return chains, var flow for collapse_vars / reduce_vars / inline /
drop_unused / hoist_*, functions and arrows with returns, classes, destructuring, generators, async), each
with a random option set. Cases are {code, options} for diffbatch.py (Rust vs Terser's minify)."""
import json, random, sys
seed = int(sys.argv[1]); n = int(sys.argv[2]); out = sys.argv[3]
random.seed(seed)
R = random.random
def ch(l): return random.choice(l)
def ri(a, b): return random.randint(a, b)

VARS = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h']
CONSTS = ['0', '1', '2', '"x"', '"y"', 'null', 'undefined', 'true', 'false', '[]', '{}', '1.5', '-1', 'NaN', '"1"', '[1]', '({a:1})', '5', '10']
FUNCS = ['f', 'g', 'h', 'foo', 'bar', 'console.log', 'Math.max', 'pure', 'effect']

def var(): return ch(VARS)
LID = [0]
def lid():
    LID[0] += 1
    return LID[0]
def const(): return ch(CONSTS)
def atom():
    return var() if R() < .55 else const()
NULLISH = ['null', 'undefined', 'void 0', '(void 0)', 'a', 'b', 'o', 'f()', 'x.y', '(0, null)', '(a, undefined)']
def optchain():
    b = ch(NULLISH)
    k = R()
    if k < .2: return '%s?.%s' % (b, ch(['x', 'y', 'p']))
    if k < .35: return '%s?.[%s]' % (b, ch(['0', '"a"', 'a', 'f()']))
    if k < .5: return '%s?.(%s)' % (b, ch(['', '1', 'f()']))
    if k < .65: return '%s?.%s.%s' % (b, ch(['x', 'y']), ch(['z', 'w']))
    if k < .75: return '%s?.%s()' % (b, ch(['m', 'x']))
    if k < .85: return '(%s?.%s).%s' % (b, ch(['x', 'y']), ch(['z', 'w']))
    if k < .92: return 'delete %s?.%s' % (b, ch(['x', 'y']))
    return '%s?.%s ?? %s' % (b, ch(['x', 'y']), atom())

def simple(d=0):
    k = R()
    if k < .07: return optchain()
    k = R()
    if k < .3: return atom()
    if k < .45: return '%s(%s)' % (ch(FUNCS), ','.join(atom() for _ in range(ri(0, 2))))
    if k < .6: return '%s %s %s' % (atom(), ch(['+', '-', '*', '&&', '||', '??', '==', '===', '<', '|', '&', ',']), atom())
    if k < .7: return '%s.%s' % (var(), ch(['x', 'y', 'length', 'a', 'b', 'p']))
    if k < .78: return '%s[%s]' % (var(), ch(['0', '1', '"a"', var()]))
    if k < .84: return '!%s' % atom()
    if k < .9: return '%s ? %s : %s' % (atom(), atom(), atom())
    if k < .95: return '[%s]' % ','.join(atom() for _ in range(ri(0, 3)))
    return '{%s}' % ','.join('%s:%s' % (ch(['a', 'b', 'c', '"d"', '[e]']), atom()) for _ in range(ri(0, 3)))

def block(d):
    return '{ %s }' % ' '.join(stmt(d + 1) for _ in range(ri(0, 3)))

def stmt(d=0):
    k = R()
    if d > 3: k *= .5
    if k < .10: return '%s(%s);' % (ch(FUNCS), ','.join(simple() for _ in range(ri(0, 2))))
    if k < .17: return '%s = %s;' % (var(), simple())
    if k < .22: return '%s %s= %s;' % (ch(['x', 'y', var()]), ch(['+', '-', '||', '&&', '??', '|']), simple())
    if k < .26: return 'var %s = %s%s;' % (var(), simple(), (', %s = %s' % (var(), simple())) if R() < .4 else '')
    if k < .28: return 'let %s = %s;' % (ch(['l1', 'l2', var()]), simple())
    if k < .30: return 'const %s = %s;' % (ch(['k1', 'k2']), simple())
    if k < .33: return '%s.%s = %s;' % (var(), ch(['x', 'y', 'p']), simple())
    if k < .35: return '%s++;' % var() if R() < .5 else '--%s;' % var()
    if k < .40: return 'return %s;' % simple() if R() < .8 else 'return;'
    if k < .42: return 'throw %s;' % simple()
    if k < .48: return 'if (%s) %s %s' % (simple(), block(d), ('else ' + block(d)) if R() < .6 else '')
    if k < .52: return 'if (%s) { %s } else { %s }' % (simple(), stmt(d + 1), stmt(d + 1))
    if k < .58:
        cases = []
        used = set()
        n_c = ri(0, 4)
        default_at = ri(0, n_c) if R() < .8 else -1
        parts = []
        for i in range(n_c + 1):
            if i == default_at:
                parts.append('default: %s' % ' '.join(stmt(d + 1) for _ in range(ri(0, 2))) + (' break;' if R() < .5 else ''))
            if i < n_c:
                lab = ch(['1', '2', '3', '"a"', '"b"', 'a', 'b', 'f()', '0', 'null', 'undefined', 'NaN', '-0', '1', '2'])
                parts.append('case %s: %s' % (lab, ' '.join(stmt(d + 1) for _ in range(ri(0, 2))) + ch([' break;', '', ' break;', ' return;', ' continue;' if False else ''])))
        return 'switch (%s) { %s }' % (ch([simple(), '1', '2', '"a"', 'a', 'f()', '"b"', '0']), ' '.join(parts))
    if k < .61: return 'for (var %s = %s; %s < %s; %s++) %s' % ('i', ch(['0', '1', 'a']), 'i', ch(['3', 'n', 'a.length']), 'i', block(d))
    if k < .63: return 'for (%s in %s) %s' % (ch(['var k', 'k', 'let k', 'a.p']), ch(['a', 'obj', '{a:1}']), block(d))
    if k < .65: return 'for (%s of %s) %s' % (ch(['var v', 'let v', 'const v']), ch(['a', 'arr', '[1,2]']), block(d))
    if k < .67: return 'while (%s) %s' % (simple(), block(d))
    if k < .69: return 'do %s while (%s);' % (block(d), ch(['0', 'a', '1', simple(), '!1']))
    if k < .71: return 'for (;;) { %s break; }' % stmt(d + 1)
    if k < .73:
        i = lid(); return 'L%d: for (var q = 0; q < 2; q++) { %s if (%s) continue L%d; else break L%d; }' % (i, stmt(d + 1), simple(), i, i)
    if k < .75:
        i = lid(); return 'L%d: { %s if (%s) break L%d; %s }' % (i, stmt(d + 1), simple(), i, stmt(d + 1))
    if k < .79: return 'try %s catch (%s) %s %s' % (block(d), ch(['e', 'err', 'a']), block(d), ('finally ' + block(d)) if R() < .5 else '') if R() < .8 else 'try %s finally %s' % (block(d), block(d))
    if k < .81: return 'try %s catch %s' % (block(d), block(d))
    if k < .86: return 'function %s(%s) %s' % (ch(['f', 'g', 'h', 'foo', 'bar']), ','.join(random.sample(VARS, ri(0, 3))), '{ %s }' % ' '.join(stmt(d + 1) for _ in range(ri(0, 4))))
    if k < .89: return 'var %s = %s(%s) %s;' % (ch(['f', 'g', 'h']), ch(['function', 'function*', 'async function']), ','.join(random.sample(VARS, ri(0, 2))), '{ %s }' % ' '.join(stmt(d + 1) for _ in range(ri(0, 3))))
    if k < .91: return 'var %s = %s => %s;' % (ch(['f', 'g', 'h']), ch(['()', '(a)', '(a,b)', 'a', '(...r)', '({a})', '([a])']), ch(['%s' % simple(), '{ %s }' % stmt(d + 1), '({a:1})']))
    if k < .93: return '(function(%s) { %s })(%s);' % (','.join(random.sample(VARS, ri(0, 2))), ' '.join(stmt(d + 1) for _ in range(ri(1, 3))), ','.join(simple() for _ in range(ri(0, 2))))
    if k < .945: return '(%s) => { %s };' % (ch(['', 'a', 'a,b']), ' '.join(stmt(d + 1) for _ in range(ri(1, 3)))) if R() < .5 else '(() => { %s })();' % ' '.join(stmt(d + 1) for _ in range(ri(1, 3)))
    if k < .96: return 'class %s%s { %s }' % (ch(['A', 'B', 'C']), ch(['', ' extends Foo', ' extends A']), ' '.join(ch(['m() { %s }', 'static s() { %s }', 'get g() { %s }', 'set s(v) { %s }', 'constructor() { %s }', 'static { %s }', '#p = 1; pm() { %s }', '[c]() { %s }', 'async am() { %s }', '*gm() { %s }']) % stmt(d + 1) for _ in range(ri(0, 3))))
    if k < .975: return 'var {%s} = %s;' % (ch(['a, b', 'a: x, b: y', 'a = 1, b', '...r', 'a, ...r', '[c]: z']), ch(['obj', '{a:1}', 'f()'])) if R() < .5 else 'var [%s] = %s;' % (ch(['a, b', 'a, , b', 'a = 1', '...r', 'a, ...r']), ch(['arr', '[1,2]', 'f()']))
    if k < .978: return ch(['class %s%s { static { %s } %s %s }', 'class %s%s { static p = %s; %s %s }', 'class %s%s { [%s] = 1; %s %s }']) % (ch(['A', 'B', 'C']), ch(['', ' extends Foo', ' extends f()', ' extends null']), ch([simple(), stmt(d + 1)]) if True else '', ch(['', '#x = 1;', 'static #y = 2;', 'static s = f();', '[g()] = 3;', 'static [h()]() {}', 'get [k]() { return 1 }', 'static async *gen() {}']), ch(['', 'static {}', 'constructor() { super(); }', 'static { this.x = 1; }', 'static { var q = 1; }']))
    if k < .982: return '%s;' % optchain() if R() < .6 else 'try { %s; } catch (e) { g(e); }' % optchain()
    if k < .985: return '"use strict"; ' + stmt(d + 1)
    if k < .99: return 'debugger;'
    return '%s;' % ch(['', 'void 0', '"use strict"', '1', 'a', 'f'])

BOOLS = ['arguments', 'arrows', 'booleans', 'booleans_as_integers', 'collapse_vars', 'comparisons', 'computed_props', 'conditionals',
         'dead_code', 'directives', 'drop_console', 'drop_debugger', 'evaluate', 'expression', 'hoist_funs', 'hoist_props', 'hoist_vars',
         'if_return', 'join_vars', 'keep_classnames', 'keep_fargs', 'keep_fnames', 'keep_infinity', 'lhs_constants', 'loops', 'negate_iife',
         'properties', 'pure_new', 'reduce_funcs', 'reduce_vars', 'side_effects', 'switches', 'typeofs', 'unsafe', 'unsafe_arrows',
         'unsafe_comps', 'unsafe_Function', 'unsafe_math', 'unsafe_symbols', 'unsafe_methods', 'unsafe_proto', 'unsafe_regexp',
         'unsafe_undefined', 'unused', 'toplevel', 'builtins_pure']
CORE = ['dead_code', 'switches', 'conditionals', 'if_return', 'join_vars', 'collapse_vars', 'reduce_vars', 'unused', 'loops', 'sequences',
        'side_effects', 'evaluate', 'booleans', 'comparisons', 'inline', 'toplevel', 'hoist_funs', 'hoist_vars', 'hoist_props', 'passes', 'negate_iife', 'reduce_funcs', 'arrows', 'keep_fargs', 'arguments', 'pure_getters', 'properties']
VALS = {
    'passes': [1, 2, 3], 'sequences': [False, True, 0, 1, 2, 5, 200], 'inline': [0, 1, 2, 3, True, False],
    'ecma': [5, 2015, 2017, 2019, 2020, 2022], 'pure_getters': [True, False, 'strict'], 'toplevel': [True, False, 'funcs', 'vars'],
    'top_retain': [['f', 'g'], 'a,b'], 'keep_fnames': [True, False], 'drop_console': [True, False],
}
def rand_opts():
    o = {}
    mode = R()
    if mode < .4:
        o['defaults'] = False
        for b in random.sample(CORE, ri(1, 7)):
            o[b] = ch(VALS[b]) if b in VALS else True
    elif mode < .85:
        for b in random.sample(CORE + BOOLS, ri(0, 6)):
            o[b] = ch(VALS[b]) if b in VALS else (R() < .4)
    else:
        for b in random.sample(BOOLS, ri(10, 30)):
            o[b] = R() < .5
    top = {}
    for k in ('module', 'ie8'):
        if k in o: top[k] = o.pop(k)
    pr = {'parse': {'bare_returns': True}} if R() < .8 else {}
    return dict(top, compress=o, mangle=ch([False, False, False, {}, {'toplevel': True}]), **pr)

with open(out, 'w') as f:
    for _ in range(n):
        code = '\n'.join(stmt() for _ in range(ri(2, 7)))
        for _ in range(ri(2, 4)):
            f.write(json.dumps({'code': code, 'options': rand_opts()}) + '\n')
print('done')
