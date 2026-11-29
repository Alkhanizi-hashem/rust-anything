#!/usr/bin/env python3
"""inlinefuzz.py seed n out.jsonl: functions of many shapes (bodies of 0..4 statements, returns with and
without a value, vars, loops, arguments, this, recursion, closures, generators, async, arrows, classes,
default parameters, rest/destructuring) called from many contexts (statements, expressions, loops, callbacks,
nested functions, IIFEs, `/*@__INLINE__*/`, `/*@__NOINLINE__*/`, `/*@__PURE__*/`), under the options that
steer inlining, reduce_vars, unused and collapse_vars. Cases are {code, options} for diffbatch.py."""
import json, random, sys
seed = int(sys.argv[1]); n = int(sys.argv[2]); out = sys.argv[3]
random.seed(seed)
R = random.random
def ch(l): return random.choice(l)
def ri(a, b): return random.randint(a, b)

ARGS = ['1', '2', '"s"', 'x', 'y', 'o', 'null', 'undefined', '[1,2]', '{a:1}', 'g()', 'x + 1', 'this', '...r', 'void 0', 'true', 'x++', 'arguments.length']
PARAMS = ['a', 'b', 'c', 'd']

def body_stmt(params):
    k = R()
    p = ch(params) if params and R() < .7 else ch(['x', 'y', 'z', 'a'])
    if k < .10: return 'return %s;' % ch([p, '1', 'x', p + ' + 1', '[%s]' % p, '{p: %s}' % p, 'this', '%s.length' % p, 'g(%s)' % p, 'void 0', '"s"', 'typeof %s' % p, p + ' || 2', '!%s' % p, 'arguments', 'arguments[0]', 'f(%s)' % p])
    if k < .17: return 'return;'
    if k < .27: return 'var %s = %s;' % (ch(['t', 'u', 'v', 'w']), ch([p, '1', 'g()', '[]', '{}', p + ' + 1', 'x']))
    if k < .33: return 'let %s = %s;' % (ch(['t', 'u']), ch([p, '1', 'g()']))
    if k < .39: return 'g(%s);' % p
    if k < .45: return '%s = %s;' % (ch(['x', 'y', 'z', p]), ch(['1', p, 'g()', 'x + 1']))
    if k < .50: return 'if (%s) return %s;' % (p, ch(['1', '2', p, 'x']))
    if k < .54: return 'if (%s) { g(1); } else { g(2); }' % p
    if k < .58: return 'for (var i = 0; i < %s; i++) g(i);' % ch(['3', p, 'x'])
    if k < .61: return 'while (%s) { g(); break; }' % p
    if k < .64: return 'try { g(%s); } catch (e) { g(e); }' % p
    if k < .67: return 'switch (%s) { case 1: g(1); break; default: g(2); }' % p
    if k < .70: return 'function inner() { return %s; }' % ch([p, 'x', '1'])
    if k < .73: return 'var inner2 = function() { return %s; };' % ch([p, 'x', 'this', 'arguments'])
    if k < .76: return 'var fnc = () => %s;' % ch([p, 'x', 'this'])
    if k < .79: return 'x++;' if R() < .5 else '%s++;' % p
    if k < .82: return 'this.p = %s;' % p
    if k < .85: return 'g(arguments[%s]);' % ch(['0', '1', 'i'])
    if k < .88: return 'throw %s;' % ch([p, '1', 'new Error()'])
    if k < .91: return 'debugger;'
    if k < .94: return '%s;' % ch([p, '1', 'x', 'void 0'])
    if k < .97: return 'class K { m() { return %s; } }' % p
    return 'label: g(%s);' % p

def func(name=None):
    kind = R()
    params = random.sample(PARAMS, ri(0, 3))
    if R() < .08: params = [p + ' = 1' if i == 0 else p for i, p in enumerate(params)] or ['q = 1']
    if R() < .05: params = params + ['...r']
    if R() < .04: params = ['{a, b}'] if R() < .5 else ['[a, b]']
    plain = []
    for p in params:
        plain += ['a', 'b'] if p[0] in '{[' else [p.split(' ')[0].replace('...', '')]
    body = ' '.join(body_stmt(plain) for _ in range(ri(0, 4)))
    ps = ','.join(params)
    if kind < .45: return 'function %s(%s) { %s }' % (name or 'f', ps, body)
    if kind < .6: return 'var %s = function(%s) { %s };' % (name or 'f', ps, body)
    if kind < .72: return 'var %s = (%s) => { %s };' % (name or 'f', ps, body)
    if kind < .8: return 'var %s = (%s) => %s;' % (name or 'f', ps, ch(['1', 'a', 'g()', '({a:1})', 'a + 1', 'void 0', 'this']))
    if kind < .85: return 'function* %s(%s) { %s }' % (name or 'f', ps, body)
    if kind < .9: return 'async function %s(%s) { %s }' % (name or 'f', ps, body)
    if kind < .95: return 'var %s = function inner(%s) { %s };' % (name or 'f', ps, body)
    return 'var %s = { m(%s) { %s } }.m;' % (name or 'f', ps, body)

def call(name='f'):
    args = ','.join(ch(ARGS) for _ in range(ri(0, 3)))
    k = R()
    c = '%s(%s)' % (name, args)
    if k < .15: c = '/*@__INLINE__*/ ' + c
    elif k < .25: c = '/*@__NOINLINE__*/ ' + c
    elif k < .32: c = '/*@__PURE__*/ ' + c
    elif k < .38: c = '%s.call(%s)' % (name, args or '1')
    elif k < .42: c = '%s.apply(null, [%s])' % (name, args)
    elif k < .46: c = 'new %s(%s)' % (name, args)
    elif k < .5: c = '(0, %s)(%s)' % (name, args)
    elif k < .54: c = '%s?.(%s)' % (name, args)
    return c

def ctx():
    k = R()
    c = call()
    if k < .2: return '%s;' % c
    if k < .3: return 'console.log(%s);' % c
    if k < .38: return 'x = %s;' % c
    if k < .44: return 'var r%d = %s;' % (ri(0, 9), c)
    if k < .5: return 'for (var j = 0; j < 3; j++) { %s; }' % c
    if k < .55: return 'while (x) { x--; y = %s; }' % c
    if k < .6: return 'if (%s) g(1); else g(2);' % c
    if k < .64: return 'g(%s, %s);' % (c, call())
    if k < .68: return '[1,2].forEach(function(v) { %s; });' % c
    if k < .72: return '(function() { return %s; })();' % c
    if k < .76: return '(function() { %s; %s; })();' % (c, call())
    if k < .8: return 'z = %s + %s;' % (c, call())
    if k < .84: return 'return_(%s ? 1 : 2);' % c
    if k < .88: return 'o.m = function() { return %s; };' % c
    if k < .92: return 'class Q { m() { return %s; } }' % c
    if k < .96: return 'async function ag() { await %s; }' % c
    return 'switch (%s) { case 1: g(); }' % c

BOOLS = ['arguments', 'arrows', 'booleans', 'collapse_vars', 'comparisons', 'conditionals', 'dead_code', 'evaluate', 'hoist_funs', 'hoist_props',
         'hoist_vars', 'if_return', 'join_vars', 'keep_fargs', 'keep_fnames', 'loops', 'negate_iife', 'properties', 'pure_new', 'reduce_funcs',
         'reduce_vars', 'side_effects', 'switches', 'unsafe', 'unsafe_arrows', 'unsafe_methods', 'unused', 'toplevel', 'sequences', 'expression']
def rand_opts():
    o = {}
    if R() < .35:
        o['defaults'] = False
        for b in random.sample(BOOLS, ri(1, 8)): o[b] = True
        o['inline'] = ch([1, 2, 3, True])
    else:
        for b in random.sample(BOOLS, ri(0, 5)): o[b] = R() < .4
    if R() < .6: o['inline'] = ch([0, 1, 2, 3, True, False])
    if R() < .5: o['toplevel'] = True
    if R() < .3: o['passes'] = ch([2, 3])
    if R() < .15: o['ecma'] = ch([5, 2015, 2020])
    return dict(compress=o, mangle=ch([False, False, {}, {'toplevel': True}]), parse={'bare_returns': True})

with open(out, 'w') as f:
    for _ in range(n):
        parts = ['var x = 1, y = 2, z, o = {}, r = [];', 'function g() {}'] if R() < .7 else []
        names = ['f']
        parts.append(func('f'))
        if R() < .35: parts.append(func('h'))
        for _ in range(ri(1, 4)): parts.append(ctx())
        code = '\n'.join(parts)
        for _ in range(ri(2, 4)):
            f.write(json.dumps({'code': code, 'options': rand_opts()}) + '\n')
print('done')
