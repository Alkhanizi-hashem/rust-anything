import json, subprocess, sys, os
n = int(sys.argv[1]); seed = int(sys.argv[2]); strict = sys.argv[3] if len(sys.argv) > 3 else '0'
out = sys.argv[4] if len(sys.argv) > 4 else 'fuzz_%d.jsonl' % seed
env = dict(os.environ, FUZZ_N=str(n), FUZZ_SEED=str(seed), FUZZ_STRICT=strict)
progs = [json.loads(l)['code'] for l in subprocess.run(['node', 'ufuzz_gen.mjs'], env=env, capture_output=True, text=True).stdout.split('\n') if l]
uf = json.load(open('ufuzz.json'))
extra = [
 {'compress': {'passes': 2, 'unsafe': True, 'unsafe_comps': True, 'unsafe_math': True, 'unsafe_proto': True, 'unsafe_regexp': True, 'unsafe_undefined': True}, 'toplevel': True},
 {'compress': {'pure_getters': True, 'hoist_funs': True, 'hoist_vars': True, 'keep_fargs': False}, 'toplevel': True},
 {'compress': {'inline': False, 'reduce_vars': False, 'collapse_vars': False}},
 {'compress': {'passes': 3, 'booleans_as_integers': True, 'keep_infinity': True}, 'mangle': False, 'toplevel': True},
 {'ecma': 2020, 'toplevel': True, 'compress': {'passes': 2}},
 {'compress': {'sequences': False, 'join_vars': False, 'conditionals': False}, 'mangle': False},
]
with open(out, 'w') as f:
    for p in progs:
        for o in [u for u in uf if u.get('compress', True) is not False] + extra:
            f.write(json.dumps({'code': p, 'options': o}) + '\n')
print(len(progs), 'programs ->', out)
