#!/usr/bin/env python3
"""optfuzz2.py seed per out.jsonl: random perturbations of Terser's own test/compress fixtures.
Each fixture's options (with `defaults: false` unless it sets it, as the fixture harness does) are
kept, then one to three options are flipped or given another value, so the code of the optimization
the fixture was written for runs with its neighbours switched on and off. Cases are
{code, options} for diffbatch.py (Rust vs Terser's minify)."""
import json, random, sys, os
seed = int(sys.argv[1]); per = int(sys.argv[2]); out = sys.argv[3]
random.seed(seed)
H = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..', 'check-compress')
cases = [json.loads(l) for l in open(os.path.join(H, 'cases.jsonl'))]
cases = [c for c in cases if 'input' in c and 'skip' not in c and len(c['input']) < 6000 and '$fn' not in json.dumps(c.get('options'))]
BOOLS = ['arguments', 'arrows', 'booleans', 'booleans_as_integers', 'collapse_vars', 'comparisons', 'computed_props', 'conditionals',
         'dead_code', 'directives', 'drop_console', 'drop_debugger', 'evaluate', 'expression', 'hoist_funs', 'hoist_props', 'hoist_vars',
         'if_return', 'join_vars', 'keep_classnames', 'keep_fargs', 'keep_fnames', 'keep_infinity', 'lhs_constants', 'loops', 'negate_iife',
         'properties', 'pure_new', 'reduce_funcs', 'reduce_vars', 'side_effects', 'switches', 'typeofs', 'unsafe', 'unsafe_arrows',
         'unsafe_comps', 'unsafe_Function', 'unsafe_math', 'unsafe_symbols', 'unsafe_methods', 'unsafe_proto', 'unsafe_regexp',
         'unsafe_undefined', 'unused', 'toplevel', 'builtins_pure']
VALS = {
    'passes': [1, 2, 3, 5], 'sequences': [False, True, 0, 1, 2, 3, 5, 200], 'inline': [0, 1, 2, 3, True, False],
    'ecma': [5, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022], 'builtins_ecma': [5, 2015, 2020],
    'pure_getters': [True, False, 'strict', 1], 'top_retain': [['f', 'g'], 'a,b', {'$re': ['^[a-c]', '']}, 'x'],
    'pure_funcs': [['Math.floor', 'console.log'], ['f'], 'f'], 'global_defs': [{'DEBUG': False}, {'@PROD': '1+1', 'X': 3}],
    'keep_fnames': [True, False, {'$re': ['^f', '']}], 'keep_classnames': [True, False, {'$re': ['^[A-C]', '']}],
    'drop_console': [True, False, 'log', ['log', 'warn']],
    'toplevel': [True, False, 'funcs', 'vars'],
}
with open(out, 'w') as f:
    n = 0
    for c in cases:
        base = c.get('options') or {}
        if not isinstance(base, dict):
            base = {}
        for _ in range(per):
            o = dict(base)
            if 'defaults' not in o:
                o['defaults'] = False
            for _ in range(random.randint(0, 3)):
                if random.random() < 0.75:
                    k = random.choice(BOOLS)
                    o[k] = (not o[k]) if isinstance(o.get(k), bool) else (random.random() < 0.6)
                else:
                    k = random.choice(list(VALS))
                    o[k] = random.choice(VALS[k])
            if random.random() < 0.15:
                o['defaults'] = True
            top = {}
            for k in ('module', 'ie8'):
                if k in o:
                    top[k] = o.pop(k)
            tl = o.get('toplevel')
            mangle = random.choice([False, False, False, {}, {'toplevel': True}])
            opts = dict(top, compress=o, mangle=mangle)
            f.write(json.dumps({'code': c['input'], 'options': opts}) + '\n')
            n += 1
print(n, 'cases ->', out)
