#!/usr/bin/env python3
"""exprfuzz.py seed n out.jsonl: random programs built from expressions of every operator over variables,
literals, calls, members, templates, classes, arrows, destructuring..., each with a random option set
(`defaults: false` with a few optimizations on, or the defaults with a few off). Cases are {code, options}
for diffbatch.py (Rust vs Terser's minify)."""
import json, random, sys
seed = int(sys.argv[1]); n = int(sys.argv[2]); out = sys.argv[3]
random.seed(seed)
R = random.random
def ch(l): return random.choice(l)

NUMS = ['0', '1', '2', '3', '-1', '1.5', '0.5', '10', '255', '256', '1e3', '0xff', '-0', '4294967295', '2147483648', 'NaN', 'Infinity', '-Infinity', '1e21', '1e-7', '9007199254740993', '123456789.123']
STRS = ['""', '"a"', '"b"', '"abc"', '"0"', '"1"', '"-1"', '" "', '"a,b"', '"NaN"', '"Infinity"', '"true"', '"null"', '"undefined"', '"1e3"', '"\\u00e9"', '"x-y"', '"ab".repeat(2)']
VARS = ['a', 'b', 'c', 'd', 'e', 'x', 'y', 'z', 'o', 'p', 'q', 'arr', 'obj', 'fn', 's', 'n', 't']
GLOBALS = ['undefined', 'NaN', 'Infinity', 'window', 'Math', 'JSON', 'Object', 'Array', 'String', 'Number', 'Boolean', 'Symbol', 'console', 'globalThis', 'RegExp', 'Date', 'Function', 'Reflect', 'Map', 'Set', 'Promise', 'BigInt', 'Error', 'parseInt', 'isNaN', 'eval']
BINOPS = ['+', '-', '*', '/', '%', '**', '<<', '>>', '>>>', '&', '|', '^', '==', '!=', '===', '!==', '<', '>', '<=', '>=', '&&', '||', '??', 'in', 'instanceof', ',']
ASSIGNOPS = ['=', '+=', '-=', '*=', '/=', '%=', '**=', '<<=', '>>=', '>>>=', '&=', '|=', '^=', '&&=', '||=', '??=']
UNOPS = ['- ', '+ ', '!', '~', 'typeof ', 'void ', 'delete ']
PROPS = ['length', 'a', 'b', 'x', 'prototype', 'constructor', 'name', 'toString', 'valueOf', '__proto__', 'call', 'apply', 'bind', 'foo', 'bar', 'then', 'size']
METHODS = ['toString', 'valueOf', 'concat', 'slice', 'indexOf', 'join', 'push', 'pop', 'map', 'forEach', 'call', 'apply', 'bind', 'charAt', 'substr', 'split', 'replace', 'test', 'exec', 'keys', 'has', 'get', 'set', 'then', 'log', 'floor', 'max', 'toFixed', 'hasOwnProperty', 'trim', 'repeat', 'at', 'includes']

def lit():
    k = R()
    if k < .35: return ch(NUMS)
    if k < .6: return ch(STRS)
    if k < .7: return ch(['true', 'false', 'null', 'undefined', 'void 0', '!0', '!1'])
    if k < .8: return ch(['[]', '[1,2,3]', '["a","b"]', '[,]', '[1,,2]', '[[]]', '[a]', '[...arr]'])
    if k < .9: return ch(['({})', '({a:1})', '({a:1,b:2})', '({a,b})', '({[x]:1})', '({...obj})', '({m(){return 1}})', '({get g(){return 1}})'])
    return ch(['/a/', '/b/g', '/(\\d+)/', '`x`', '`a${1}b`', '`${a}`', '1n', '10n', '0n', '(function(){})', '(()=>1)', 'class{}', 'new.target', 'this', 'arguments'])

def ident():
    return ch(VARS) if R() < .85 else ch(GLOBALS)

def expr(d=0):
    if d > 3 or R() < .18:
        return lit() if R() < .45 else ident()
    k = R()
    if k < .30:
        op = ch(BINOPS)
        l, r = expr(d + 1), expr(d + 1)
        if op == '**': l = '(%s)' % l
        return '(%s %s %s)' % (l, op, r)
    if k < .40:
        return '(%s%s)' % (ch(UNOPS), expr(d + 1))
    if k < .47:
        return '(%s ? %s : %s)' % (expr(d + 1), expr(d + 1), expr(d + 1))
    if k < .53:
        return '(%s %s %s)' % (ch(['a', 'b', 'c', 'x', 'obj.p', 'arr[0]', 'o.a.b']), ch(ASSIGNOPS), expr(d + 1))
    if k < .58:
        return '(%s%s)' % (ch(['++', '--']), ch(['a', 'b', 'x', 'obj.p', 'arr[0]'])) if R() < .5 else '(%s%s)' % (ch(['a', 'b', 'x', 'obj.p', 'arr[0]']), ch(['++', '--']))
    if k < .68:
        recv = expr(d + 1) if R() < .5 else ident()
        return '%s.%s(%s)' % (recv if recv[0] in '(' or recv.isidentifier() else '(%s)' % recv, ch(METHODS), ','.join(expr(d + 1) for _ in range(random.randint(0, 3))))
    if k < .76:
        recv = expr(d + 1)
        r = recv if recv[0] == '(' or recv.isidentifier() else '(%s)' % recv
        return (ch(['%s.%s', '%s?.%s']) % (r, ch(PROPS))) if R() < .6 else ('%s[%s]' % (r, expr(d + 1)))
    if k < .82:
        f = ch(['f', 'g', 'fn', 'Math.max', 'Math.floor', 'String', 'Number', 'Boolean', 'Array', 'Object', 'parseInt', 'isNaN', 'eval', 'Symbol', 'BigInt', 'RegExp', 'Function', 'pure', 'console.log', 'JSON.stringify', 'Math.random'])
        return '%s(%s)' % (f, ','.join(expr(d + 1) for _ in range(random.randint(0, 3))))
    if k < .86:
        return 'new %s(%s)' % (ch(['Foo', 'Array', 'Object', 'Date', 'Function', 'RegExp', 'Map', 'Set', 'Error', 'Number', 'String', 'Boolean', 'Promise', 'Symbol']), ','.join(expr(d + 1) for _ in range(random.randint(0, 2))))
    if k < .90:
        return '(%s, %s)' % (expr(d + 1), expr(d + 1))
    if k < .93:
        return ch(['(function(a,b){return %s})(%s,%s)', '((a,b)=>%s)(%s,%s)', '(function(){return %s}).call(%s,%s)']) % (expr(d + 1), expr(d + 1), expr(d + 1))
    if k < .96:
        return '`%s${%s}%s`' % (ch(['', 'x', 'a']), expr(d + 1), ch(['', 'y', 'b']))
    return '[%s]' % ','.join(expr(d + 1) for _ in range(random.randint(0, 3)))

def stmt(d=0):
    k = R()
    if d > 2 or k < .25:
        return gen_simple()
    if k < .35:
        return 'if (%s) { %s } else { %s }' % (expr(), stmt(d + 1), stmt(d + 1))
    if k < .40:
        return 'if (%s) { %s }' % (expr(), stmt(d + 1))
    if k < .46:
        return 'for (var i = %s; i < %s; i++) { %s }' % (ch(['0', '1', 'a']), ch(['3', 'n', 'arr.length']), stmt(d + 1))
    if k < .50:
        return 'for (var k in %s) { %s }' % (ch(['obj', '{a:1}', 'arr']), stmt(d + 1))
    if k < .54:
        return 'while (%s) { %s; break; }' % (expr(), stmt(d + 1))
    if k < .57:
        return 'do { %s } while (%s);' % (stmt(d + 1), ch(['0', 'a', '!1', expr()]))
    if k < .62:
        return 'switch (%s) { case %s: %s break; case %s: %s default: %s }' % (expr(), ch(NUMS), stmt(d + 1), ch(NUMS + STRS), stmt(d + 1), stmt(d + 1))
    if k < .66:
        return 'try { %s } catch (e) { %s } finally { %s }' % (stmt(d + 1), stmt(d + 1), stmt(d + 1)) if R() < .5 else 'try { %s } catch { %s }' % (stmt(d + 1), stmt(d + 1))
    if k < .70:
        return 'L%d: { %s; if (%s) break L%d; %s }' % (d, stmt(d + 1), expr(), d, stmt(d + 1))
    if k < .76:
        return 'function F%d(%s) { %s return %s; }' % (random.randint(0, 99), ','.join(ch(VARS[:6]) for _ in range(random.randint(0, 3))), stmt(d + 1), expr())
    if k < .80:
        return 'var %s = function(%s) { %s; return %s };' % (ch(['f', 'g', 'fn']), ch(['', 'a', 'a,b']), stmt(d + 1), expr())
    if k < .84:
        return 'var %s = (%s) => { %s; return %s };' % (ch(['f', 'g', 'fn']), ch(['', 'a', 'a,b', '...r']), stmt(d + 1), expr())
    if k < .87:
        return 'class C%d%s { %s %s(%s) { return %s } static %s = %s; }' % (random.randint(0, 9), ch(['', ' extends Foo', ' extends Object']), ch(['', 'constructor(){ super(); }' if False else '']), ch(['m', 'n', '[x]', 'get g', 'static s', 'async am', '*gm']), '', expr(), ch(['p', 'q']), expr())
    if k < .90:
        return 'var {a: %s, b = %s, ...rest} = %s;' % (ch(['a', 'x']), expr(1), ch(['obj', '{a:1}', 'o'])) if R() < .5 else 'var [%s, %s = %s, ...rest] = %s;' % (ch(['a', 'x']), ch(['b', 'y']), expr(1), ch(['arr', '[1,2]', 'o']))
    if k < .93:
        return '(function(){ %s })();' % stmt(d + 1)
    if k < .96:
        return '(async function(){ await %s; %s })();' % (expr(1), stmt(d + 1))
    return '{ %s %s }' % (stmt(d + 1), stmt(d + 1))

def gen_simple():
    k = R()
    e = expr()
    if k < .3: return 'console.log(%s);' % e
    if k < .45: return '%s;' % e
    if k < .6: return '%s = %s;' % (ch(['x', 'a', 'b', 'obj.p', 'arr[0]']), e)
    if k < .75: return 'var %s = %s;' % (ch(VARS[:10]), e)
    if k < .85: return 'let %s = %s;' % (ch(['w', 'u', 'v']), e)
    if k < .92: return 'const %s = %s;' % (ch(['kk', 'kj']), e)
    return 'return_(%s);' % e

def program():
    p = []
    if R() < .5: p.append(ch(['var a = 1, b = "s", c = [1,2], d = {a:1}, x = 0;', 'var a = 5, b = 6, x, y, z;', 'var obj = {p: 1, a: {b: 2}}, arr = [1,2,3], n = 3;', 'function f(a){return a+1} function g(){return f(2)}']))
    for _ in range(random.randint(1, 6)):
        p.append(stmt())
    return '\n'.join(p)

BOOLS = ['arguments', 'arrows', 'booleans', 'booleans_as_integers', 'collapse_vars', 'comparisons', 'computed_props', 'conditionals',
         'dead_code', 'directives', 'drop_console', 'drop_debugger', 'evaluate', 'expression', 'hoist_funs', 'hoist_props', 'hoist_vars',
         'if_return', 'join_vars', 'keep_classnames', 'keep_fargs', 'keep_fnames', 'keep_infinity', 'lhs_constants', 'loops', 'negate_iife',
         'properties', 'pure_new', 'reduce_funcs', 'reduce_vars', 'side_effects', 'switches', 'typeofs', 'unsafe', 'unsafe_arrows',
         'unsafe_comps', 'unsafe_Function', 'unsafe_math', 'unsafe_symbols', 'unsafe_methods', 'unsafe_proto', 'unsafe_regexp',
         'unsafe_undefined', 'unused', 'toplevel', 'builtins_pure']
VALS = {
    'passes': [1, 2, 3], 'sequences': [False, True, 0, 1, 2, 5, 200], 'inline': [0, 1, 2, 3, True, False],
    'ecma': [5, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022], 'builtins_ecma': [5, 2015, 2020],
    'pure_getters': [True, False, 'strict'], 'top_retain': [['f', 'g'], 'a,b', {'$re': ['^[a-c]', '']}],
    'pure_funcs': [['Math.floor', 'console.log'], ['f', 'pure'], 'f'], 'global_defs': [{'DEBUG': False}, {'@PROD': '1+1', 'X': 3, 'obj': {'p': 1}}],
    'keep_fnames': [True, False, {'$re': ['^f', '']}], 'keep_classnames': [True, False, {'$re': ['^[A-C]', '']}],
    'drop_console': [True, False, 'log', ['log', 'warn']], 'toplevel': [True, False, 'funcs', 'vars'],
}
def rand_opts():
    o = {}
    mode = R()
    if mode < .45:
        o['defaults'] = False
        for b in random.sample(BOOLS, random.randint(1, 8)):
            o[b] = True
    elif mode < .85:
        for b in random.sample(BOOLS, random.randint(0, 6)):
            o[b] = R() < .4
    else:
        for b in random.sample(BOOLS, random.randint(10, 30)):
            o[b] = R() < .5
    for k in random.sample(list(VALS), random.randint(0, 4)):
        o[k] = ch(VALS[k])
    top = {}
    for k in ('module', 'ie8'):
        if k in o: top[k] = o.pop(k)
    return dict(top, compress=o, mangle=ch([False, False, False, {}, {'toplevel': True}]))

with open(out, 'w') as f:
    for _ in range(n):
        code = program()
        for _ in range(random.randint(2, 4)):
            f.write(json.dumps({'code': code, 'options': rand_opts()}) + '\n')
print('done')
