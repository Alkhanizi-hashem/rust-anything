#!/usr/bin/env python3
"""gen.py MODE SEED N OUT: JSONL of {code, options} for diffbatch.py (Rust compress_run --batch vs Terser's
minify_sync) that drives the constant folder (`unsafe` evaluation of natives, operators, property reads).
MODE random : random expressions (receivers x methods x arguments of every kind)
MODE sweep  : every (receiver, method, argument tuple) of a small domain per method
MODE ops    : every binary / unary operator over a pool of literals of every type
MODE props  : property reads and special forms
The statement is `console.log(EXPR)`; each case is one statement so a difference is its own case."""
import json, random, sys, itertools
mode, seed, n, out = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
R = random.Random(seed)

NUM = ['0','-0','1','-1','2','3','4','5','7','10','16','31','32','36','37','0.5','-0.5','1.5','-1.5','2.5','0.1','0.2','100','101','255','256','1000',
       '1e21','1e-7','1e300','5e-324','1.7976931348623157e308','NaN','Infinity','-Infinity','4294967295','4294967296','2147483647','2147483648','-2147483648',
       '-2147483649','9007199254740991','9007199254740992','9007199254740993','123.456','65535','65536','1114111','1114112','55295','55296','56320','57343','1e100','-100',
       '0.000001','1e-6','123456789012345680000','1e20','1.5e300','8','9','-5','-2','0.9','-0.9','1e6','0xff','0o17','0b101','.5','5.','1_000']
IDX = ['0','-0','1','-1','2','3','4','5','10','100','-100','0.5','-0.5','1.5','-1.5','NaN','Infinity','-Infinity','4294967295','4294967296','2147483647','2147483648','-2147483649','1e21','5e-324','9007199254740992']
STR = ['""','"a"','"b"','"abc"','"ABC"','"abcabc"','"a-b-c"','"5"','" 12 "','"0x1f"','"1e3"','"Infinity"','"-0"','"NaN"','"true"','"null"','"undefined"','"3.14abc"','"  "',
       '"\\t\\n x \\u00a0\\ufeff"','"\\u00e9"','"e\\u0301"','"\\ud83d\\ude00"','"\\ud800"','"\\udc00"','"a\\ud83d\\ude00b"','"\\u0130"','"i\\u0307"','"\\u0131"','"\\u00df"',
       '"\\u03a3"','"A\\u03a3"','"A\\u03a3 B"','"\\u03c2"','"\\u1e9e"','"\\ufb01"','"\\u212a"','"\\u0149"','"hello world"','"Hello, World!"','"a,b,c"','"aaa"','"ab"','"ba"',
       '"I"','"i"','"\\u0307"','"\\u2028"','"\\u180e"','"\\u200b"','"\\u1680"','"\\u3000"','"\\u0041\\u030a"','"\\u212b"','"\\u1e9b\\u0323"','"\\ufb01"','"\\ud800\\udc00"','"x"','"xx"','"$&"','"$1"','"[$`]"',"\"$'\"",'"$$"','"$0"','"$10"','"$01"','"$<n>"','"-"','", "']
REG = ['/a/','/a/g','/a/gi','/(?:)/','/(\\d+)/','/(\\d+)/g','/x/y','/./gu','/\\w+/g','/(a)|(b)/g','/a*/g','/^/gm','/$/g','/[a-c]/ig','/(?<n>a)/','/\\b/g','/a|b/y',
       '/\\u{1f600}/u','/./su','/(?=a)/g','/(?!a)/g','/(?<=a)b/','/[\\s\\S]/g','/\\d/','/b+/','/\\s+/','/,/','/(a)(b)?/g','/(?:)/g','/(?:)/u','/(?:)/gu','/./','/.*/','/[^]/g','/\\//','/a/d','/a/m','/(a)\\1/','/[\\u{1f600}]/u','/\\p{L}/u','/\\bz/g','/$^/m']
ARR = ['[]','[1]','[1,2,3]','[1,2,3,4,5]','["a","b"]','[[1],[2,[3,[4]]]]','[,]','[1,,3]','[NaN]','[0,-0]','[null,undefined]','[1,"1",true]','[[]]','[[],[]]','[{}]','[/a/]','[1n]',
       '["a",["b",["c"]]]','[undefined]','[null]','[-0]','[true,false]','[1,2,3,1,2,3]','["a","b","a"]','[NaN,NaN]','[1,[2],[[3]]]','[,,]','[1,,]','[[1,2],[3,4]]','[0]','["1"]','[1.5,"x",null]','[(function(){})]']
OBJ = ['({})','({a:1})','({a:1,b:"x"})','({0:1,1:2})','({1:"a",a:"b",0:"c"})','({constructor:1})','({hasOwnProperty:2})','({a:[1,2]})','({a:{b:1}})','({"1":1,"01":2})',
       '({get a(){return 1}})','({[1+1]:3})','({a(){}})','({a:function(){}})','({...{a:1}})','({toString:1})','({valueOf:1})','({length:3})','({a:1,a:2})','({"a b":1})','({1.5:1})','({[Symbol.iterator]:1})','({undefined:1})','({null:1})']
FUN = ['(function(){})','(function(a,b){return a})','(function f(){})','(function f(a){})','(()=>1)','(async function(){})','(function*(){})','(function(a,b=1,c){})','(function(...a){})','(function([a],{b}){})','(class{})','(function(){return 1})']
BIG = ['0n','1n','-1n','2n','10n','255n','-255n','123456789012345678901234567890n','(1n<<100n)','(-(1n<<64n))','0xffn','9007199254740993n','18446744073709551616n']
OTH = ['true','false','null','undefined','void 0','`x`','`a${1}b`','`${1}`','`\\n`','typeof 1','!0','!1','-"1"','+"x"','~1','(0,1)','(1,"a")','(void 0, 3)']
ALL = NUM + STR + REG + ARR + OBJ + FUN + BIG + OTH
def pick(l): return R.choice(l)
def anyv(): return R.choice([pick(NUM), pick(STR), pick(REG), pick(ARR), pick(OBJ), pick(FUN), pick(BIG), pick(OTH)])
def paren(e): return e if e[0] in '"[(`' or e.replace('.','').replace('e','').lstrip('-').isalnum() and not e[0].isdigit() and e[0] != '-' else '(%s)' % e
def recv(e):
    # a receiver that parses as a member expression
    if e[0] in '"[`(' and e[-1] in '"])`': return e
    return '(%s)' % e

def arg(kind):
    k = R.random()
    if kind == 'idx':
        if k < .75: return pick(IDX)
        return anyv() if k < .9 else pick(['undefined','null','true','false','"2"','"x"','[]','[1]','({})','1n','""'])
    if kind == 'search':
        if k < .6: return pick(STR)
        if k < .75: return pick(REG)
        return anyv()
    if kind == 'str':
        return pick(STR) if k < .8 else anyv()
    if kind == 'pat':
        if k < .5: return pick(REG)
        if k < .9: return pick(STR)
        return anyv()
    if kind == 'repl':
        if k < .55: return pick(STR)
        if k < .75: return pick(FUN)
        return anyv()
    if kind == 'num':
        return pick(NUM) if k < .85 else anyv()
    if kind == 'any':
        return anyv()
    if kind == 'form':
        return pick(['"NFC"','"NFD"','"NFKC"','"NFKD"','"nfc"','""','undefined','null','1','"NFC "','"NFX"'])
    if kind == 'loc':
        return pick(['"tr"','"en"','"lt"','"az"','"el"','"en-US"','"TR"','"tr-TR"','"x"','"i-klingon"','"en_US"','""','"zh-Hant-TW"','"de-DE-1996"','"en-u-ca-gregory"','"en-x-a"',
                     '"EN-us"','"nan"','"0x1f"','"true"','"en-t-en-h0-hybrid"','"en-u-ca"','"a-bc-a-de"','undefined','null','["tr"]','["en","tr"]','[]','[1]','[null]','[undefined]','({})','1','true','"sr-Latn"',
                     '"tr-u-ca-gregory"','"lt-LT"','"el-GR"','"az-Latn"','["tr","x"]','["x","tr"]','[["tr"]]','[/a/]','"und"','"en-u-a-bcd-ca-gregory"','"en-t-fr-h0-a"','"abcdefgh"','"abcdefghi"','"en-1996-1996"'])
    if kind == 'radix':
        return pick(['2','3','8','10','16','36','37','1','0','-1','2.5','NaN','Infinity','undefined','null','"16"','"x"','true','[]','1n','255','35','12','7'])
    if kind == 'digits':
        return pick(['0','1','2','3','5','10','20','21','100','101','-1','undefined','null','NaN','Infinity','1.9','"3"','"x"','true','1n','[]'])
    if kind == 'depth':
        return pick(['0','1','2','3','Infinity','-1','NaN','undefined','null','"2"','1.5','true','1e9','-Infinity','[]'])
    if kind == 'sep':
        if k < .5: return pick(['""','","','"-"','"a"','"ab"','" "','"b"','"abc"','"x"','undefined','null'])
        if k < .75: return pick(REG)
        return anyv()
    return anyv()

STRM = {'at':['idx'],'charAt':['idx'],'charCodeAt':['idx'],'codePointAt':['idx'],'concat':['any','any','any'],'endsWith':['search','idx'],'includes':['search','idx'],
        'indexOf':['search','idx'],'italics':[],'lastIndexOf':['search','idx'],'localeCompare':['str','loc'],'match':['pat'],'matchAll':['pat'],'normalize':['form'],
        'padStart':['idx','str'],'padEnd':['idx','str'],'repeat':['idx'],'replace':['pat','repl'],'replaceAll':['pat','repl'],'search':['pat'],'slice':['idx','idx'],
        'split':['sep','idx'],'startsWith':['search','idx'],'substr':['idx','idx'],'substring':['idx','idx'],'toLocaleLowerCase':['loc'],'toLocaleUpperCase':['loc'],
        'toLowerCase':[],'toUpperCase':[],'trim':[],'trimEnd':[],'trimStart':[],'trimLeft':[],'trimRight':[],'toString':[],'valueOf':[],'constructor':['any']}
ARRM = {'at':['idx'],'flat':['depth'],'includes':['any','idx'],'indexOf':['any','idx'],'join':['sep'],'lastIndexOf':['any','idx'],'slice':['idx','idx'],'toString':[],'valueOf':[],'constructor':['any','any']}
NUMM = {'toExponential':['digits'],'toFixed':['digits'],'toPrecision':['digits'],'toString':['radix'],'valueOf':[],'constructor':['any']}
BOOLM = {'toString':[],'valueOf':[],'constructor':['any']}
OBJM = {'toString':[],'valueOf':[],'constructor':['any']}
FUNM = {'toString':[],'valueOf':[],'constructor':['any']}
REGM = {'test':['str'],'toString':[],'valueOf':[],'constructor':['any']}
MATH1 = ['abs','acos','acosh','asin','asinh','atan','atanh','cbrt','ceil','clz32','cos','cosh','exp','expm1','floor','fround','f16round','log','log10','log1p','log2','round','sign','sin','sinh','sqrt','tan','tanh','trunc']
MATHN = ['atan2','hypot','imul','max','min','pow']
STATICS = {'Number.isFinite':1,'Number.isInteger':1,'Number.isSafeInteger':1,'Number.isNaN':1,'Number.parseFloat':1,'Number.parseInt':2,'Array.isArray':1,'Array.of':3,
           'Object.is':2,'Object.isExtensible':1,'Object.isFrozen':1,'Object.isSealed':1,'Object.keys':1,'Object.getOwnPropertyNames':1,'Object.getOwnPropertySymbols':1,
           'Object.hasOwn':2,'Object.getOwnPropertyDescriptor':2,'Object.getOwnPropertyDescriptors':1,'String.fromCharCode':3,'String.fromCodePoint':3,
           'Object.values':1,'Object.entries':1,'Object.assign':2,'Object.freeze':1,'Array.from':1,'String.raw':1,'Number.isNegative':1,'Math.PI':0,'parseInt':2,'parseFloat':1,'isNaN':1,'isFinite':1}

def call_args(spec, extra=True):
    a = [arg(k) for k in spec]
    r = R.random()
    if r < .12 and a: a = a[:R.randrange(len(a))]       # missing arguments
    elif r < .2 and extra: a = a + [anyv()]             # extra argument
    return ','.join(a)

def method_call(recvs, table):
    m = pick(list(table))
    return '%s.%s(%s)' % (recv(pick(recvs)), m, call_args(table[m]))

def expr(d=0):
    k = R.random()
    if d < 2 and k < .12:
        # nested: result of an inner expression is the receiver or an argument
        inner = expr(d + 1)
        t = R.choice([STRM, ARRM, NUMM])
        m = pick(list(t))
        return '%s.%s(%s)' % (recv(inner), m, call_args(t[m]))
    if k < .50: return method_call(STR + STR + OTH, STRM) if R.random() < .85 else method_call(NUM + ARR + OBJ + REG + FUN, STRM)
    if k < .62: return method_call(ARR, ARRM) if R.random() < .85 else method_call(STR + NUM + OBJ, ARRM)
    if k < .72: return method_call(NUM + ['(-0)','(-1)','(0.5)','(1e21)','(NaN)','(Infinity)','(-Infinity)'], NUMM) if R.random() < .9 else method_call(STR + BIG + ARR, NUMM)
    if k < .75: return method_call(['true','false','!0','!1','null','undefined'], BOOLM)
    if k < .77: return method_call(OBJ, OBJM)
    if k < .79: return method_call(FUN, FUNM)
    if k < .84: return method_call(REG, REGM)
    if k < .91:
        m = pick(MATH1 + MATHN)
        if m in MATH1: args = [arg('num')]
        else: args = [arg('num') for _ in range(R.choice([0, 1, 2, 2, 2, 3, 4]))]
        if R.random() < .1 and args: args = args[:-1]
        return 'Math.%s(%s)' % (m, ','.join(args))
    f = pick(list(STATICS)); c = STATICS[f]
    if c == 0: return f
    if f.startswith('Object.') and R.random() < .7 and f not in ('Object.is',):
        args = [pick(STR + ARR + OBJ + REG + FUN + ['null','undefined','1','true','1n'])] + [arg('any') for _ in range(c - 1)]
    else:
        args = [arg('any') if R.random() < .7 else arg('num') for _ in range(R.randint(0, c))]
    return '%s(%s)' % (f, ','.join(args))

OPS = ['+','-','*','/','%','**','<<','>>','>>>','&','|','^','==','!=','===','!==','<','>','<=','>=','&&','||','??','in','instanceof',',']
UOPS = ['-','+','!','~','typeof ','void ','delete ']

def opcases():
    pool = NUM[:40] + STR[:30] + REG[:3] + ARR[:12] + OBJ[:6] + FUN[:3] + BIG + OTH[:6]
    for op in OPS:
        for a in pool:
            for b in pool:
                yield '(%s %s %s)' % (a, op, b)
    for op in UOPS:
        for a in NUM + STR + REG + ARR + OBJ + FUN + BIG + OTH:
            yield '(%s%s)' % (op, a)

def propcases():
    forms = []
    for s in STR[:40]:
        forms += ['%s.length' % s, '%s[0]' % s, '%s[1]' % s, '%s["length"]' % s, '%s[-1]' % s, '%s["1"]' % s, '%s["01"]' % s, '%s.constructor' % s, '%s.foo' % s, '%s.toString' % s, '%s[1.5]' % s]
    for a in ARR:
        forms += ['%s.length' % a, '%s[0]' % a, '%s[1]' % a, '%s[2]' % a, '%s["length"]' % a, '%s[5]' % a, '%s.constructor' % a, '%s.foo' % a, '%s[-1]' % a, '%s["0"]' % a, '%s[0.5]' % a, '%s[4294967295]' % a, '%s[4294967294]' % a]
    for o in OBJ:
        forms += ['%s.a' % o, '%s["a"]' % o, '%s[0]' % o, '%s[1]' % o, '%s.length' % o, '%s.constructor' % o, '%s.hasOwnProperty' % o, '%s.toString' % o, '%s.__proto__' % o, '%s.b' % o, '%s["a b"]' % o, '%s.undefined' % o, '%s[undefined]' % o, '%s[null]' % o, '%s[1.5]' % o]
    for r in REG:
        forms += ['%s.source' % r, '%s.flags' % r, '%s.global' % r, '%s.sticky' % r, '%s.unicode' % r, '%s.ignoreCase' % r, '%s.multiline' % r, '%s.dotAll' % r, '%s.lastIndex' % r, '%s.hasIndices' % r, '%s.foo' % r, '%s["source"]' % r]
    for f in FUN:
        forms += ['%s.name' % f, '%s.length' % f, '%s.toString' % f, '%s.prototype' % f, '%s.foo' % f, '%s.node' % f, '%s["name"]' % f]
    for g, ks in [('Math', ['E','LN10','LN2','LOG2E','LOG10E','PI','SQRT1_2','SQRT2','abs','foo','random']),
                  ('Number', ['EPSILON','MAX_SAFE_VALUE','MIN_SAFE_VALUE','MAX_VALUE','MIN_VALUE','NaN','NEGATIVE_INFINITY','POSITIVE_INFINITY','MAX_SAFE_INTEGER','MIN_SAFE_INTEGER','foo','isNaN']),
                  ('String', ['length','name','fromCharCode','prototype']), ('Object', ['keys','prototype','name']), ('Array', ['isArray','length','prototype','from']),
                  ('hasOwnProperty', ['call','apply']), ('JSON', ['stringify']), ('Infinity', ['toFixed'])]:
        for k in ks:
            forms += ['%s.%s' % (g, k), '%s["%s"]' % (g, k)]
    for n_ in NUM[:30]:
        forms += ['(%s).constructor' % n_, '(%s).foo' % n_, '(%s).toFixed' % n_]
    forms += ['null.a','undefined.a','true.a','(1n).a','(void 0).a','({a:1}).a.b','[1,2].length.foo','"ab".length.foo','x.a','[x].length','[x,1].length','[f(),1].length','[...x].length','[1,...x].length',
              '[1,,3].length','[,].length','("a"+x).length','({a:1,b:x}).a','({a:x}).a','({a:f()}).a','({[x]:1}).a','({a:1,[x]:2}).a','({...x}).a','({a:1}).hasOwnProperty.call({a:1},"a")',
              '({a:1}).hasOwnProperty.call(x,"a")','hasOwnProperty.call(x,"a")','hasOwnProperty.call({a:1},"a")','hasOwnProperty.call(null,"a")','hasOwnProperty.call(undefined,"a")','hasOwnProperty.call("abc","length")',
              'hasOwnProperty.call([1],0)','hasOwnProperty.call(1,"a")','hasOwnProperty.call()','hasOwnProperty.call(x.y,"a")','hasOwnProperty.call(Math,"a")',
              'a?.b','a?.["b"]','a?.()','null?.a','undefined?.a','(void 0)?.a.b','"ab"?.length','[1]?.[0]','({a:1})?.a','({a:1})?.b.c','({a:null})?.a?.b','null?.a.b.c','null?.[1]','(null)?.(1)','Math?.abs(-1)','Math.abs?.(-1)','Math?.PI',
              '"abc"?.at(-1)','"abc"?.at?.(-1)','(null?.a)()','(null?.a).b','null?.a?.()','[]?.length','(null)?.length','(1,null?.a)','typeof null?.a','(null?.a)+1']
    for f in forms: yield f

def emit(f, e, opts):
    f.write(json.dumps({'code': 'console.log(%s);' % e, 'options': opts}) + '\n')

def options(i):
    k = i % 10
    base = {'unsafe': True, 'builtins_ecma': 2026, 'sequences': False}
    if k < 6: c = dict(base)
    elif k == 6: c = dict(base, builtins_ecma=2015)
    elif k == 7: c = dict(base, builtins_ecma=2022, unsafe_math=True, passes=2)
    elif k == 8: c = dict(base, builtins_ecma=5)
    else: c = dict(base, unsafe=False)
    return {'compress': c, 'mangle': False}


import struct, math
def rand_double():
    k = R.random()
    if k < .25:
        bits = R.getrandbits(64)
        v = struct.unpack('<d', struct.pack('<Q', bits))[0]
        if math.isnan(v) or math.isinf(v): v = 1.5
        return v
    if k < .5: return R.uniform(-1000, 1000)
    if k < .65: return R.randint(-10**R.randint(1, 22), 10**R.randint(1, 22)) / 10**R.randint(0, 6)
    if k < .8: return float(R.randint(-10**6, 10**6)) + R.choice([0, .5, .25, .125, .05, .005, .0005, .1, .9])
    if k < .9: return R.choice([5e-324, 1e21, 1e-7, 1.5e21, 123456789012345680000.0, 0.000001, 1e-6, 4.35, 1.005, 8.345, 0.5, 1.5, 2.5, 1e20, 999999999999999900000.0, 0.1+0.2, 1/3, 2**53, 2**53+2, 2**-1074, 1.7976931348623157e308, 2.2250738585072014e-308, 4.9e-324, 1e23, 9.5, 99.5, 0.00001, 123456.789])
    return R.random() * 10 ** R.randint(-10, 25)
def lit_double(v):
    t = repr(v)
    if t.startswith('-'): return '(%s)' % t
    return t if ('e' in t or '.' in t) else t + '.0'
def num_expr():
    v = lit_double(rand_double())
    k = R.random()
    if k < .35:
        return '%s.toString(%s)' % (v, R.choice(['2','3','5','7','8','10','12','16','20','25','32','35','36', str(R.randint(2, 36))]))
    if k < .55: return '%s.toFixed(%s)' % (v, R.choice(['0','1','2','3','5','10','15','20','30','50','100', str(R.randint(0, 100))]))
    if k < .75: return '%s.toExponential(%s)' % (v, R.choice(['', '0','1','2','3','5','10','15','20','50','100', str(R.randint(0, 100))]))
    if k < .9: return '%s.toPrecision(%s)' % (v, R.choice(['', '1','2','3','5','10','15','17','21','22','50','100', str(R.randint(1, 100))]))
    return v + '.toString()'
def str_num_expr():
    chars = '0123456789abcdefABCDEFxXoObBeE+-._ \\t\\n Infinity NaN'
    s = ''.join(R.choice(chars) for _ in range(R.randint(0, 12)))
    s = s.replace('\\', '\\\\').replace('"', '\\"')
    lit = '"%s"' % s
    k = R.random()
    if k < .2: return 'parseInt(%s)' % lit
    if k < .45: return 'parseInt(%s,%s)' % (lit, R.choice(['2','8','10','16','36','37','1','0','-1','NaN','undefined','Infinity','4294967312','"16"','3','7','11','13','17','19','23','29','31','35']))
    if k < .6: return 'parseFloat(%s)' % lit
    if k < .75: return 'Number.parseFloat(%s)' % lit
    if k < .85: return 'Number.parseInt(%s,%s)' % (lit, R.choice(['2','8','10','16','36','undefined','0']))
    if k < .95: return '(+%s)' % lit
    return '(%s * 1)' % lit
def digits_str():
    # long digit strings (precision of parseInt in radix 10 / others) and numeric literals
    base = R.choice([2, 3, 5, 7, 8, 10, 12, 16, 20, 32, 36])
    alphabet = '0123456789abcdefghijklmnopqrstuvwxyz'[:base]
    s = ''.join(R.choice(alphabet) for _ in range(R.randint(1, 40)))
    return 'parseInt("%s",%d)' % (s, base)
BOPS_NUM = ['+','-','*','/','%','**','<<','>>','>>>','&','|','^','==','!=','===','!==','<','>','<=','>=']
def bigexpr():
    def bigv():
        k = R.random()
        if k < .5:
            d = R.randint(1, 60); v = R.randint(0, 10**d)
            return ('%dn' % v) if R.random() < .8 else ('0x%xn' % v)
        if k < .6: return R.choice(['0n','1n','-1n','2n','(-1n)','(-(1n<<64n))','(1n<<64n)','(1n<<63n)','((1n<<64n)-1n)','9007199254740993n','9007199254740992n','18446744073709551615n'])
        if k < .8: return '(-%dn)' % R.randint(1, 10**R.randint(1, 40))
        return '(%dn<<%dn)' % (R.randint(1, 1000), R.randint(0, 200))
    def other():
        return R.choice(['0','1','-1','2','1.5','NaN','Infinity','-Infinity','9007199254740993','2**53','1e21','"1"','"0x10"','" 12 "','""','"a"','"1n"','"-5"','true','false','null','undefined','[]','[1]','({})','"9007199254740993"','-0','1e300','5e-324','"1e3"','"0b11"','"  "','"-0x1"','"12345678901234567890123"'])
    a = bigv() if R.random() < .8 else other()
    b = bigv() if R.random() < .7 else other()
    op = R.choice(BOPS_NUM)
    if R.random() < .1:
        return '(%s%s)' % (R.choice(['-','~','!','+','typeof ','void ']), a)
    if op == '**' and R.random() < .7: b = R.choice(['0n','1n','2n','3n','(-1n)','0','2'])
    if op in ('<<','>>') and R.random() < .7: b = R.choice(['0n','1n','2n','63n','64n','65n','100n','(-1n)','(-64n)','(-100n)','1000n','(1n<<64n)','(1n<<100n)','(-(1n<<100n))'])
    return '(%s %s %s)' % (a, op, b)
def strre_expr():
    pat = R.choice(REG + ['/a/g', '/(?:)/g', '/b/g', '/\\s*/g', '/(?<x>a)(?<y>b)?/g', '/(a)|(b)/g'])
    s = R.choice(STR)
    m = R.choice(['match','replace','replaceAll','search','split','test_','matchAll'])
    if m == 'test_': return '%s.test(%s)' % (pat, s)
    if m in ('replace', 'replaceAll'): return '%s.%s(%s,%s)' % (recv(s), m, pat, R.choice(STR[-14:] + ['"$<x>"','"$1$2"','"[$&]"','(function(){})']))
    if m == 'split': return '%s.split(%s%s)' % (recv(s), pat, R.choice(['', ',0', ',1', ',2', ',-1', ',undefined', ',4294967296', ',NaN']))
    return '%s.%s(%s)' % (recv(s), m, pat)
def arr_expr():
    def sparse():
        k = R.random()
        parts = []
        for _ in range(R.randint(0, 6)):
            parts.append(R.choice(['', '', '1', '"a"', 'NaN', '-0', '0', 'null', 'undefined', '[1,[2]]', '[]', 'true', '/a/', '({})', '1n']))
        return '[' + ','.join(parts) + (',' if R.random() < .15 else '') + ']'
    a = sparse()
    m = R.choice(['at','flat','includes','indexOf','join','lastIndexOf','slice','toString','valueOf'])
    nargs = R.randint(0, 3)
    args = []
    for _ in range(nargs):
        args.append(R.choice(IDX + ['"a"','1','-0','NaN','null','undefined','[]','[1]','true','1n','"1"','"-0"','({})']))
    return '%s.%s(%s)' % (a, m, ','.join(args))

EVAL_TEMPLATES = [
 'var f = function(){}; console.log(Object.keys(f), Object.getOwnPropertyNames(f), Object.hasOwn(f, "name"), Object.hasOwn(f, "length"), Object.getOwnPropertyDescriptor(f, "name"), Object.is(f, f), Object.is(f, function(){}), [f].includes(f), [f].indexOf(f), Object.isFrozen(f), Object.isExtensible(f), Object.keys(f).length)',
 'var f = function(){}; var g = f; console.log(Object.is(f, g), [f, g].lastIndexOf(g), [f].concat === 1, "a".replace(/a/, f), "aa".replace(/a/g, f), "abc".replace("b", f), "abc".replaceAll("b", f))',
 'console.log((x ? 1 : 2) + 1, (x ? 1 : 2) * 2, !(x ? 1 : 2), typeof (x ? 1 : "a"), (1 ? 2 : y) + 1, (0 ? y : 3) + 1, ($1 ? "a" : "b") + $2, [x ? 1 : 2].length)',
 'console.log((null?.a) + 1, typeof a?.b, !a?.b, a?.b + 1, (a?.b ?? 2) + 1, [a?.b].length, `${a?.b}`, ("abc"?.length) + 1, (null?.[0]) * 2, ((x, null)?.a) + 1)',
 'console.log(RegExp($1), RegExp($1, $2), new RegExp("a", "g"), RegExp("["), RegExp(/a/), RegExp("a", "gg"), RegExp("\\\\"), RegExp())',
 'console.log(RegExp("a/b"), RegExp("a", "g").test("a"), RegExp("a").source, RegExp("(").source)',
 'var x = null; console.log(x?.a, x?.[1], x?.(), x?.a.b.c, x?.a?.b, (x?.a).b)',
 'var x = undefined; console.log(x?.a, delete x?.a, typeof x?.a, x?.a ?? "d", x?.a || 1, !x?.a)',
 'var x = {a: null}; console.log(x.a?.b, x?.a?.b?.c, x.a?.(), x?.["a"]?.[0])',
 'console.log(null?.(), undefined?.(), (null)?.(1), (void 0)?.a(), "a"?.length, "abc"?.at?.(1), (1)?.toFixed?.(1), [1]?.[0], ({a:1})?.a?.b)',
 'var a = [b]; var b = [a]; console.log(a.length, b.length, a[0] === b)',
 'var a = b, b = a; console.log(a, b)',
 'var a = a + 1; console.log(a)',
 'for (var i = 0; i < 3; i++) { var k = i; console.log(k, i + 1) }',
 'var f = function(){}; console.log(f.node, f.prototype, f.toString, f.foo, f.name, f.length, f.call, f.apply, f.bind)',
 'var f = function g(a, b){}; console.log(f.name, f.length, f.toString(), f + "", `${f}`)',
 'var o = {f(){}, g: function(){}, h: () => 1}; console.log(Object.keys(o), o.f.name, o.g.name, o.h.length, typeof o.h)',
 'console.log({1:$1, 2:$2, "a":1, [`b`]:2, [1+1]:3, [$1]:4}, {1.5:1, 0x10:2, 1e3:3}[1000], {a:1}[$1], {a:1}["a"+""])',
 'console.log({__proto__:null}, {__proto__:{a:1}}.a, {__proto__:1}.a, {"__proto__":2}, {["__proto__"]:3})',
 'console.log({a:1,a:2}.a, {a:1,b:2}.b, {a:{b:{c:1}}}.a.b.c, {a:[1,2,{b:3}]}.a[2].b)',
 'console.log({toString:1}.toString, {valueOf(){}}.valueOf, {constructor:1}.constructor, {hasOwnProperty:1}.hasOwnProperty, {isPrototypeOf:2}.isPrototypeOf)',
 'console.log(typeof (class {}), typeof class {}, typeof (() => 1), typeof (function*(){}), typeof new Object, typeof Symbol(), typeof 1n, typeof null)',
 'var c = class {}; console.log(typeof c, c.name); var g = function*(){}; console.log(typeof g)',
 'console.log($1 === $2 ? "same" : "diff", $1 !== $2, $1 == null, $1 === null, $1 === undefined, null == undefined, null === undefined)',
 'console.log(!!$1 && "t", !!$1 || "f", $1 ?? "n", ($1 ?? $2) ?? "z", $1 ? $2 : $1, ($1, $2, 3))',
 # unary / typeofs
 'console.log(typeof $1, typeof (function(){}), typeof [1], typeof {a:1}, typeof /a/, typeof null, typeof void 0, typeof $2)',
 'var f = function(){}; console.log(typeof f); var o = {a:1}; console.log(typeof o); var a = [1,2]; console.log(typeof a);',
 'var o = {a:$1}; console.log(typeof o, o.a, o["a"]);',
 'var o = {a:$1}; foo(o); console.log(typeof o, o.a);',
 'var a = [$1, $2]; console.log(a.length, a[0], a[1], a.join("-"), a.indexOf($1));',
 'var a = [$1, $2]; foo(a); console.log(a.length, a[0], a.join("-"));',
 'console.log(!$1, ~$1, -$1, +$1, void $1)',
 'console.log(!!$1, !~$1, -(-$1), +(+$1), void void $1, ~~$1, -~$1)',
 'console.log($1 ? "a" : "b", $2 ? $1 : $2, !$1 ? $2 : "x")',
 'console.log($1 && $2, $1 || $2, $1 ?? $2, ($1, $2))',
 'console.log(`x`, `a${1}b`, `${$1}`, `${$1}${$2}`, `\\n${1}`)',
 'with (o) { console.log(0/0, 1+x, $1 * $2) }',
 'with (o) { console.log($1 + $2) }',
 'var x = $1; var y = x + $2; console.log(y, x * y, x === y, x == y)',
 'var x = $1; x = $2; console.log(x)',
 'var x = $1; if (cond) x = $2; console.log(x)',
 'var x = $1; function g() { return x } console.log(x, g())',
 'var x = $1; var y = $2; console.log(x + y, [x, y].length, [x, y][0], {a: x}.a)',
 'var f = function(a, b) { return a + b }; console.log(f.length, f.name, typeof f, f.toString())',
 'var f = function foo(a, b) { }; console.log(f.length, f.name, f.toString())',
 'var f = function(a, b=1, ...c) { }; console.log(f.length, f.name)',
 'console.log((function(a,b){}).length, (function f(){}).name, (function(){}).foo, (function(){}).toString())',
 'console.log((() => 1).length, (async function(){}).length, (function*(){}).name, (class {}).name)',
 'console.log({a:1,b:$1}.b, {a:1,b:$1}["a"], {a:1}.c, {[1+1]:3}[2], {[$1]:3}[$1], {1:$2}[1], {a(){}}.a, {get a(){return 1}}.a)',
 'console.log({a:1,...x}.a, [1,...x].length, [...x].length, [1,2,...[3]].length)',
 'console.log("abc"[1], "abc"["length"], "abc"[5], "abc".length, [1,2,3].length, [1,2,3][1], [1,,3].length, [,].length)',
 'console.log($1.length, $1[0], $1["length"], $1.foo, $1.constructor)',
 'console.log(/a/g.test($1), /a/g.test($1), /a/.test($1), /a/y.test($1))',
 'var r = /a/g; console.log(r.test("aa"), r.test("aa"), r.test("aa"), r.lastIndex)',
 'console.log(/a/.source, /a\\/b/.source, /a/g.flags, /a/gi.global, /a/gi.ignoreCase, /a/.sticky, /a/s.dotAll, /a/u.unicode, /a/m.multiline, /a/.lastIndex)',
 'console.log("abc".replace(/b/g, "X"), "abc".match(/b/g), "abc".split(/b/), "abc".search(/c/))',
 'console.log(/(?:)/.source, new RegExp("a").source, /[/]/.source, /\\u{61}/u.source)',
 'console.log(Math.max($1, $2), Math.min($1, $2), Math.pow($1, $2), Math.abs($1), Math.PI, Math.E, Math.SQRT2)',
 'console.log(Number.MAX_VALUE, Number.MIN_VALUE, Number.EPSILON, Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY, Number.MAX_SAFE_INTEGER, Number.MIN_SAFE_VALUE, Number.MAX_SAFE_VALUE)',
 'console.log(String.fromCharCode($1, $2), Array.isArray($1), Array.of($1, $2), Object.keys($1), Object.is($1, $2))',
 'console.log(hasOwnProperty.call(x, "a"), hasOwnProperty.call({a:1}, "a"), hasOwnProperty.call(null, "a"), hasOwnProperty.call(undefined), hasOwnProperty.call($1, "length"))',
 'console.log({}.hasOwnProperty.call({a:1}, "a"), Object.prototype.hasOwnProperty.call($1, "a"), ({a:1}).hasOwnProperty("a"))',
 'var hasOwnProperty = function(){}; console.log(hasOwnProperty.call(x, "a"))',
 'console.log(a?.b, a?.[0], a?.(), null?.a, undefined?.a.b, $1?.length, $1?.[0], ($1)?.toString(), null?.a?.b, (null?.a).b)',
 'console.log($1?.toString(), $1?.at?.(0), $1?.foo?.bar, ($1?.a).b)',
 'console.log($1[$2], $1["length"], $1[0], $1[1], $1[-1], $1[1.5], $1["1"])',
 'console.log($1.toString(), $1.valueOf(), $1.constructor, $1.hasOwnProperty, $1.toFixed)',
 'console.log("abc"[$1](), "abc"["to" + "UpperCase"](), "abc"[1+1], [1,2,3]["join"]("-"), "abc"[x]())',
 'console.log([$1, $2].map(function(a){return a}), [$1].concat($2), [$1, $2].includes($1), [$1, $2].at(-1))',
 'console.log(typeof Math, typeof Math.abs, typeof Number, typeof String, typeof Array, typeof Object, Math + "", String + "", Number, Array, Object)',
 'console.log(Math.abs + 1, Math + 1, Number + "", Math == Math, String === String, Object == Object, Math.abs === Math.abs)',
 'console.log($1 == $2, $1 === $2, $1 != $2, $1 !== $2, $1 < $2, $1 > $2, $1 <= $2, $1 >= $2)',
 'console.log([1,2] == [1,2], [] == [], ({}) == ({}), /a/ == /a/, (function(){}) == (function(){}), [] == false, [] == "", [0] == 0, [[]] == 0, ({}) == "[object Object]")',
 'var a = []; console.log(a == a, a === a, a == []); var o = {}; console.log(o == o, o === {}, o != o)',
 'console.log(`a` + $1, "a" + $1, $1 + "a", [] + $1, {} + $1, $1 + [], $1 + {})',
 'console.log(0n, 1n + 2n, $1 + 1n, 1n == 1, 1n === 1, 0n || 1, 0n && 1, !0n, 0n ? 1 : 2, -1n, ~1n, +1n, 1n << 2n, 2n ** 3n, 1n / 0n, 1n % 0n, 1n >>> 1n)',
 'var x = 1n; console.log(x + 1n, x * 2n, typeof x, x == 1, x < 2n, x.toString())',
 'switch ($1) { case 1: console.log(1); break; case "a": console.log(2); default: console.log(3) }',
 'if ($1) console.log("yes"); else console.log("no"); while ($2) { break } for (var i = 0; $1 && i < 1; i++) {}',
 'console.log($1 ? $2 ? 1 : 2 : 3, ($1 || $2) ? "t" : "f", ($1 && $2) ? "t" : "f")',
 'var f = function() { return $1 }; console.log(f(), f() + 1)',
 'var o = {f: function() { return 1 }}; console.log(o.f(), typeof o.f, o.f.length, Object.keys(o), o.f.name)',
 'var o = {a: 1, b: {c: 2}}; console.log(o.b.c, o.b, o["b"]["c"], Object.keys(o).length, Object.keys(o.b))',
 'console.log(Object.keys({b:1,a:2,1:3,0:4}), Object.getOwnPropertyNames([1,2]), Object.getOwnPropertyNames("ab"), Object.getOwnPropertyDescriptor("ab", "length"), Object.getOwnPropertyDescriptors([1]))',
 'console.log(Object.isFrozen(1), Object.isFrozen({}), Object.isExtensible({}), Object.isSealed("a"), Object.is(NaN, NaN), Object.is(0, -0), Object.hasOwn({a:1}, "a"), Object.hasOwn("ab", 1))',
 'console.log(Object.create(null), Object.create({}), Object.create([]))',
 'console.log(Object.getOwnPropertySymbols({}), Object.getOwnPropertySymbols(1), Object.getOwnPropertySymbols(null))',
 'console.log(String.fromCodePoint($1, $2), String.fromCharCode(), String.fromCharCode(65, 0x1F600), String.fromCodePoint(0x1F600, 65))',
 'console.log("a".concat($1, $2), "a".repeat($1), "abc".at($1), "abc".charAt($1), "abc".slice($1, $2), "abc".substring($1, $2), "abc".substr($1, $2))',
 'console.log($1.toString($2), $1.toFixed($2), $1.toExponential($2), $1.toPrecision($2))',
 'var arr = [1,2,3]; arr.push(4); console.log(arr.length, arr[0])',
 'var arr = [1,2,3]; console.log(arr.length, arr.slice(1), arr.indexOf(2), arr.join()); arr = null',
 'var s = "abc"; console.log(s.length, s[0], s.toUpperCase(), s + s, s.indexOf("b"))',
 'var n = $1; n++; console.log(n); var m = $2; m += 1; console.log(m)',
 'function f(a) { return a ? 1 : 2 } console.log(f($1), f(0), f(1))',
 'function f() { return arguments.length } console.log(f($1), f())',
 'var x = $1; console.log(x?.a, x?.[0], x?.(), x.foo?.bar)',
 'var a = {b: [1,2,3]}; console.log(a.b.length, a.b[1], a?.b?.[2], a.b?.length)',
 'console.log((1, 2), (x, 2), (2, x), ($1, $2), void ($1, $2))',
 'var a = $1, b = $2; console.log(a && b, a || b, a ?? b, a ? b : a)',
 'console.log("x" in {x:1}, "x" in $1, 1 in [1,2], typeof $1 === "string", $1 instanceof Object, delete $1, delete x.y)',
 'async function f() { await 1 } console.log(typeof f, f.length)',
 'class A { static x = 1; y = $1 } console.log(A.x, new A().y, typeof A)',
 'console.log(new Array($1).length, new String($1), new Object($1), new Number($1), Array($1), String($1), Number($1), Boolean($1), Object($1))',
 'console.log(Math.floor($1), Math.ceil($1), Math.round($1), Math.trunc($1), Math.sign($1), Math.sqrt($1), Math.cbrt($1), Math.log($1), Math.exp($1), Math.sin($1), Math.cos($1), Math.tan($1), Math.atan2($1, $2), Math.hypot($1, $2), Math.imul($1, $2), Math.clz32($1), Math.fround($1))',
 'console.log(isNaN($1), isFinite($1), parseInt($1), parseFloat($1), Number.isInteger($1), Number.isSafeInteger($1), Number.isFinite($1), Number.isNaN($1), Number.parseFloat($1), Number.parseInt($1, $2))',
 'console.log(escape($1), unescape($1), encodeURI($1), decodeURI($1), encodeURIComponent($1), decodeURIComponent($1), JSON.stringify($1), JSON.parse("1"))',
 'console.log(Date.now(), Date.UTC(2000), new Date(0).getTime(), Symbol("a"), Symbol.iterator, Reflect.has({}, "a"), Proxy, Promise, Map, Set, WeakMap)',
 'console.log([[1,2],[3]].flat(), [[1,[2]]].flat($1), [1,2,3].flat(0), [].flat(), [1,2,3].lastIndexOf($1), [1,2,3].includes($1), [1,2,3].slice($1, $2))',
 'console.log(Array.prototype.slice.call($1), Array.prototype.join.call($1), String.prototype.toUpperCase.call($1), Function.prototype.toString.call($1))',
 'label: for (;;) { console.log($1 ? 1 : 2); break label }',
 'try { throw $1 } catch (e) { console.log(e, $2) } finally { console.log($1) }',
 'console.log(`${1}`, `${"a"}b`, `a${$1}`, `${`b`}`, String.raw`a${1}b`, tag`a${1}`)',
 'console.log(1 / 3, 0.1 + 0.2, 1e21, 1e-7, 123456789012345680000, -0, 0 * -1, 5e-324, 2**53, 2**53 + 1, 0xffffffff | 0, 1 << 31, -1 >>> 0, 2**32 >> 0, NaN | 0)',
 'console.log("a" < "b", "a" < 1, "10" < "9", "10" < 9, null < 1, undefined < 1, null == 0, null >= 0, undefined == null, NaN == NaN, [] + [], [] + {}, 1 + null, 1 + undefined, "1" - 1, "a" - 1, true + true)',
]
def eval_case(i):
    t = R.choice(EVAL_TEMPLATES)
    vals = lambda: R.choice([pick(NUM), pick(NUM), pick(STR), pick(ARR), pick(OBJ), pick(REG), pick(BIG), pick(OTH), 'x', 'undefined', 'null'])
    code = t.replace('$1', vals() if R.random() < .85 else 'x').replace('$2', vals())
    k = R.random()
    c = {'unsafe': R.random() < .8, 'builtins_ecma': R.choice([2026, 2026, 2015, 2022, 5]), 'sequences': False}
    if R.random() < .3: c['passes'] = R.choice([2, 3])
    if R.random() < .2: c['typeofs'] = False
    if R.random() < .1: c['evaluate'] = False
    if R.random() < .15: c['toplevel'] = True
    if R.random() < .15: c['reduce_vars'] = False
    if R.random() < .1: c['unsafe_regexp'] = True
    if R.random() < .1: c['pure_getters'] = R.choice([True, 'strict'])
    if R.random() < .1: c['booleans_as_integers'] = True
    if R.random() < .1: c['unsafe_math'] = True
    o = {'compress': c, 'mangle': False}
    if R.random() < .2: o['toplevel'] = True
    if R.random() < .1: o['ecma'] = 2020
    return {'code': code, 'options': o}

if mode == 'pools':
    json.dump({'NUM': NUM, 'IDX': IDX, 'STR': STR, 'REG': REG, 'ARR': ARR, 'OBJ': OBJ, 'BIG': BIG, 'OTH': OTH,
               'STRM': STRM, 'ARRM': ARRM, 'NUMM': NUMM, 'BOOLM': BOOLM, 'OBJM': OBJM, 'REGM': REGM,
               'MATH1': MATH1, 'MATHN': MATHN, 'STATICS': STATICS}, open(out, 'w'))
    sys.exit(0)
with open(out, 'w') as f:
    if mode == 'random':
        for i in range(n): emit(f, expr(), options(i))
    elif mode == 'sweep':
        # every (receiver, method, args) over small domains
        recvs = {'str': STR[:24] + ['"abcabcabc"'], 'arr': ARR, 'num': ['0','-0','1','-1','0.5','1.5','255','1e21','1e-7','123.456','NaN','Infinity','-Infinity','1e300','5e-324','4294967296','-1.5','0.1','100','1.005','2.5','(-2.5)','0.000001','123456789012345680000']}
        idx = IDX[:14]
        cnt = 0
        for m, spec in STRM.items():
            if m in ('constructor',): continue
            doms = []
            for kind in spec:
                if kind == 'idx': doms.append(idx)
                elif kind in ('search', 'pat', 'str', 'sep'): doms.append(['"a"','""','"b"','"abc"','"\\ud83d"','"\\u0130"','/a/','/a/g','/(?:)/g','/b*/g','/./gu','undefined','null','1','[]'])
                elif kind == 'repl': doms.append(['"X"','"$&"','"[$1]"','"$`$\'"','"$$"','"$0"','(function(){})','undefined','1','"$<n>"'])
                elif kind == 'loc': doms.append(['"tr"','"en"','"lt"','undefined','"x"','["tr"]'])
                elif kind == 'form': doms.append(['"NFC"','undefined','"x"','"NFD"'])
                else: doms.append(['1','"a"','undefined'])
            for r in recvs['str']:
                combos = [()] if not doms else None
                for take in range(len(doms) + 1):
                    for tup in itertools.product(*doms[:take]):
                        cnt += 1
                        emit(f, '%s.%s(%s)' % (recv(r), m, ','.join(tup)), options(cnt))
        for m, spec in ARRM.items():
            doms = []
            for kind in spec:
                if kind == 'idx': doms.append(idx)
                elif kind == 'depth': doms.append(['0','1','2','Infinity','-1','undefined','NaN','"1"'])
                elif kind == 'sep': doms.append(['","','""','undefined','null','"-"','1'])
                else: doms.append(['1','"1"','NaN','undefined','null','0','-0','[]','"a"','1n','true','[1]'])
            for r in recvs['arr']:
                for take in range(len(doms) + 1):
                    for tup in itertools.product(*doms[:take]):
                        cnt += 1
                        emit(f, '%s.%s(%s)' % (recv(r), m, ','.join(tup)), options(cnt))
        for m, spec in NUMM.items():
            doms = []
            for kind in spec:
                if kind in ('digits',): doms.append(['0','1','2','3','5','10','20','21','100','101','-1','undefined','null','NaN','1.9','"3"','"x"','Infinity','true','50','99'])
                elif kind == 'radix': doms.append(['2','3','7','8','10','16','32','36','37','1','0','undefined','2.5','NaN','"16"','-1','Infinity','35','12','4','5','6','9','11','13','17','19','23','29','31'])
                else: doms.append(['1','"a"','undefined','1n','[]'])
            for r in recvs['num']:
                for take in range(len(doms) + 1):
                    for tup in itertools.product(*doms[:take]):
                        cnt += 1
                        emit(f, '%s.%s(%s)' % (recv(r), m, ','.join(tup)), options(cnt))
        # Math: every function over the numeric pool, one and two arguments
        pool = NUM[:50]
        for m in MATH1:
            for a in pool:
                cnt += 1; emit(f, 'Math.%s(%s)' % (m, a), options(cnt))
        for m in MATHN:
            for a in pool[:30]:
                for b in pool[:30]:
                    cnt += 1; emit(f, 'Math.%s(%s,%s)' % (m, a, b), options(cnt))
        for m in ('max','min','hypot'):
            for _ in range(300):
                cnt += 1; emit(f, 'Math.%s(%s)' % (m, ','.join(arg('num') for _ in range(R.randint(0, 5)))), options(cnt))
        for f_, c in STATICS.items():
            if c == 0: continue
            for a in (STR + NUM[:20] + ARR + OBJ + REG + FUN + ['null','undefined','true','false','1n']):
                cnt += 1; emit(f, '%s(%s)' % (f_, a), options(cnt))
                if c > 1:
                    for b in IDX[:12] + STR[:6] + ['null','undefined','"a"','"length"','0','1','"0"','"x"','2','10','16','36']:
                        cnt += 1; emit(f, '%s(%s,%s)' % (f_, a, b), options(cnt))
        print('sweep cases', cnt)
    elif mode == 'nums':
        for i in range(n):
            k = R.random()
            e = num_expr() if k < .6 else (str_num_expr() if k < .9 else digits_str())
            emit(f, e, options(i))
    elif mode == 'bigint':
        for i in range(n): emit(f, bigexpr(), options(i))
    elif mode == 'strre':
        for i in range(n): emit(f, strre_expr(), options(i))
    elif mode == 'arr':
        for i in range(n): emit(f, arr_expr(), options(i))
    elif mode == 'eval':
        for i in range(n): f.write(json.dumps(eval_case(i)) + '\n')
    elif mode == 'ops':
        cs = list(opcases()); R.shuffle(cs)
        for i, e in enumerate(cs[:n]): emit(f, e, options(i))
    elif mode == 'props':
        cs = list(propcases())
        for i, e in enumerate(cs): emit(f, e, options(i))
        for i in range(n):
            e = expr()
            emit(f, e, options(i))
