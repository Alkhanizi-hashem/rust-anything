import json, random, sys
seed = int(sys.argv[1]); per = int(sys.argv[2]); out = sys.argv[3]
random.seed(seed)
cases = [json.loads(l) for l in open('cases.jsonl')]
inputs = [c['input'] for c in cases if 'input' in c and 'skip' not in c]
import glob
for f in sorted(glob.glob('/tmp/work/corpus/snip/*.js')) + sorted(glob.glob('/tmp/work/corpus/lib/*.js'))[:5]:
    inputs.append(open(f, encoding='utf-8', errors='replace').read())
bools = ['arguments','arrows','booleans','booleans_as_integers','collapse_vars','comparisons','computed_props','conditionals','dead_code','directives','drop_console','drop_debugger','evaluate','expression','hoist_funs','hoist_props','hoist_vars','if_return','join_vars','keep_classnames','keep_fargs','keep_fnames','keep_infinity','lhs_constants','loops','negate_iife','properties','pure_new','reduce_funcs','reduce_vars','side_effects','switches','typeofs','unsafe','unsafe_arrows','unsafe_comps','unsafe_Function','unsafe_math','unsafe_symbols','unsafe_methods','unsafe_proto','unsafe_regexp','unsafe_undefined','unused','toplevel','module','ie8','builtins_pure','defaults']
vals = {
 'passes': [0,1,2,3,5], 'sequences': [0,1,2,5,200,True,False], 'inline': [0,1,2,3,True,False],
 'ecma': [5,2015,2016,2017,2018,2019,2020,2021,2022], 'builtins_ecma': [5,2015,2020],
 'pure_getters': [True,False,'strict'], 'top_retain': [['f','g'],'a,b',{'$re':['^[a-c]','']}],
 'pure_funcs': [['Math.floor','console.log'],['f']], 'global_defs': [{'DEBUG':False},{'@PROD':'1+1','X':3}],
 'keep_fnames': [True,False,{'$re':['^f','']}], 'keep_classnames': [True,False,{'$re':['^[A-C]','']}],
}
def rand_opts():
    o = {}
    for b in random.sample(bools, random.randint(0, 8)):
        o[b] = random.random() < 0.5
    for k in random.sample(list(vals), random.randint(0, 4)):
        o[k] = random.choice(vals[k])
    return o
with open(out, 'w') as f:
    for code in inputs:
        for _ in range(per):
            o = rand_opts()
            top = {}
            if 'module' in o: top['module'] = o.pop('module')
            if 'ie8' in o: top['ie8'] = o.pop('ie8')
            mangle = random.choice([False, False, {}, {'toplevel': True}])
            f.write(json.dumps({'code': code, 'options': dict(top, compress=o, mangle=mangle, toplevel=random.random() < 0.4)}) + '\n')
print(len(inputs) * per)
