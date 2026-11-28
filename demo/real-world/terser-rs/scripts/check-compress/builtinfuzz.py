import json, random, sys
seed = int(sys.argv[1]); n = int(sys.argv[2]); out = sys.argv[3]
random.seed(seed)
nums = ['0','-0','1','-1','2','3','0.1','0.5','1.5','-1.5','10','255','256','1e21','1e-7','123456789.123','0xffffffff','2147483648','4294967296','NaN','Infinity','-Infinity','7','100','0.000001','5e-324','1.7976931348623157e308','9007199254740993','36','37','-37','1e100','123.456','12345678901234567890']
strs = ['"abc"','""','"a-b-c"','"ABC"','"5"','" 12 "','"0x1f"','"1e3"','"hello world"','"\\u00e9"','"\\ud83d\\ude00"','"a,b"','"NaN"','"Infinity"','"-0"','"3.14abc"','"  "','"true"','"null"']
others = ['true','false','null','undefined','[1,2,3]','[]','["a","b"]','[1,[2,[3]]]','/a/','/b/g','/(\\d+)/','/x/i','({a:1})','({})','`x`','`a${1}b`','[,]','[[]]','[0]','[null]','[undefined,1]','(function(){})','1n','10n']
others = [o for o in others if not o.endswith('n') or o == '`${1}b`'] if __import__('os').environ.get('NOBIG') else others
lits = nums + strs + others
def lit(): return random.choice(lits)
def lit_num(): return random.choice(nums)
def lit_str(): return random.choice(strs)
smeth = ['charAt','charCodeAt','codePointAt','concat','endsWith','includes','indexOf','lastIndexOf','localeCompare','match','normalize','padEnd','padStart','repeat','replace','search','slice','split','startsWith','substr','substring','toLowerCase','toUpperCase','trim','trimEnd','trimStart','toString','at','replaceAll','matchAll','anchor','big','bold','fixed','link','sub','sup','toLocaleLowerCase','toLocaleUpperCase','valueOf','isWellFormed','toWellFormed']
nmeth = ['toFixed','toExponential','toPrecision','toString','valueOf','toLocaleString']
math = ['abs','acos','acosh','asin','asinh','atan','atan2','atanh','cbrt','ceil','clz32','cos','cosh','exp','expm1','floor','fround','hypot','imul','log','log10','log1p','log2','max','min','pow','round','sign','sin','sinh','sqrt','tan','tanh','trunc']
ameth = ['concat','join','slice','indexOf','includes','lastIndexOf','flat','at','toString','entries','keys','values','valueOf','flatMap','findLast','toReversed','toSorted','with','toSpliced']
statics = ['Number.isInteger','Number.isNaN','Number.isFinite','Number.isSafeInteger','Number.parseFloat','Number.parseInt','parseInt','parseFloat','isNaN','isFinite','String','Number','Boolean','Array','Array.isArray','Array.of','Array.from','Object.keys','Object.values','Object.entries','String.fromCharCode','String.fromCodePoint','BigInt','Symbol','Object','Math.random','JSON.stringify','JSON.parse','encodeURIComponent','decodeURIComponent','escape','unescape','Array.prototype.slice.call','Number.MAX_SAFE_INTEGER.toString','Date.UTC','Object.is','Object.assign','Object.freeze','Object.fromEntries','Reflect.has','Math.PI.toFixed']
bops = ['+','-','*','/','%','**','<<','>>','>>>','&','|','^','==','!=','===','!==','<','>','<=','>=','&&','||','??','in','instanceof',',']
uops = ['-','+','!','~','typeof ','void ','delete ']
def expr():
    k = random.random()
    if k < 0.2:
        return '(%s %s %s)' % (lit(), random.choice(bops), lit())
    if k < 0.3:
        return '(%s%s)' % (random.choice(uops), lit())
    if k < 0.5:
        recv = random.choice([lit_str(), lit_str(), lit()])
        args = ','.join(lit() for _ in range(random.randint(0, 3)))
        return '%s.%s(%s)' % (recv, random.choice(smeth), args)
    if k < 0.6:
        recv = lit_num(); args = ','.join(lit_num() if random.random() < .8 else lit() for _ in range(random.randint(0, 2)))
        if recv.startswith('-') or recv[0].isdigit() or recv in ('NaN','Infinity'): recv = '(%s)' % recv
        return '%s.%s(%s)' % (recv, random.choice(nmeth), args)
    if k < 0.75:
        args = ','.join(lit_num() if random.random() < .85 else lit() for _ in range(random.randint(0, 3)))
        return 'Math.%s(%s)' % (random.choice(math), args)
    if k < 0.85:
        recv = random.choice(['[1,2,3]','[]','["a","b"]','[1,[2,[3]]]','[0,-0,NaN]','[null,undefined,1]','["b","a"]','[,]', '[1,2,3,4,5]'])
        args = ','.join(lit() for _ in range(random.randint(0, 3)))
        return '%s.%s(%s)' % (recv, random.choice(ameth), args)
    if k < 0.95:
        args = ','.join(lit() for _ in range(random.randint(0, 3)))
        return '%s(%s)' % (random.choice(statics), args)
    # nested
    return '(%s %s %s)' % (expr(), random.choice(bops), expr())
sets = [
 {'compress': {'unsafe': True, 'unsafe_math': True, 'unsafe_comps': True, 'unsafe_regexp': True, 'unsafe_undefined': True, 'unsafe_proto': True, 'unsafe_methods': True, 'unsafe_symbols': True, 'unsafe_arrows': True}, 'mangle': False},
 {'compress': {}, 'mangle': False},
 {'compress': {'unsafe': True, 'passes': 2, 'booleans_as_integers': True}, 'mangle': False, 'toplevel': True},
]
with open(out, 'w') as f:
    for i in range(n):
        e = expr()
        code = 'var a = %s;\nconsole.log(%s, %s);\nx = %s;' % (expr(), e, expr(), e)
        for o in sets:
            f.write(json.dumps({'code': code, 'options': o}) + '\n')
print(n * len(sets))
