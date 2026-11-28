import json, random, sys
seed = int(sys.argv[1]); n = int(sys.argv[2]); out = sys.argv[3]
random.seed(seed)
cases = [json.loads(l) for l in open('cases.jsonl')]
inputs = [c['input'] for c in cases if 'input' in c and 'skip' not in c and 'import ' not in c['input'] and 'export ' not in c['input'] and len(c['input']) < 1500]
wr = ['(function(){\n%s\n})();', 'function wrap_f(a,b){\n%s\n}wrap_f(1,2);', '{\n%s\n}', 'async function wrap_g(){\n%s\n}wrap_g();', '(()=>{\n%s\n})();', 'class WrapC{m(){\n%s\n}}new WrapC().m();', 'if (typeof window != "undefined") {\n%s\n}', 'try {\n%s\n} catch (e) { throw e }', 'for (var wi = 0; wi < 2; wi++) {\n%s\n}', 'function* wrap_gen(){\n%s\n}wrap_gen().next();', 'label: {\n%s\n}', '%s', '"use strict";\n%s', '(function(){"use strict";\n%s\n})();', '(function(){"use asm";\n%s\n})();']
opts = [
 {'compress': {}, 'mangle': False}, {'compress': {}, 'mangle': {}},
 {'compress': {'passes': 2, 'unsafe': True}, 'mangle': False, 'toplevel': True},
 {'compress': {'hoist_funs': True, 'hoist_vars': True, 'pure_getters': True, 'keep_fargs': False}, 'mangle': False},
 {'compress': {'inline': False}, 'mangle': {'toplevel': True}, 'toplevel': True},
 {'compress': {'passes': 3, 'toplevel': True, 'unsafe': True, 'unsafe_math': True, 'unsafe_comps': True}, 'mangle': {'toplevel': True}},
]
with open(out, 'w') as f:
    for _ in range(n):
        k = random.choice([1, 2, 2, 3, 4])
        parts = random.sample(inputs, k)
        body = '\n'.join(parts)
        code = random.choice(wr) % body
        if random.random() < 0.3:
            code = random.choice(wr) % code
        for o in random.sample(opts, 3):
            f.write(json.dumps({'code': code, 'options': o}) + '\n')
print(n * 3)
