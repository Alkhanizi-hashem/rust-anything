import json, re, glob, collections, sys
cats = collections.Counter(); other = []
tot = collections.Counter()
for f in sorted(glob.glob('/tmp/agents/covbi/work/d/diff_f_*.jsonl')):
    tag = f.split('diff_')[1][:-6]
    for l in open(f):
        d = json.loads(l); code = d['case']['code']; js = d['js']; rs = d['rust'] or {}
        err = js.get('error', '') if isinstance(js, dict) else ''
        cat = None
        if 'BigInt' in err or 'BigInt' in str(rs.get('error', '')): cat = 'Terser throws on BigInt (known)'
        elif 'Maximum call stack' in err: cat = 'Terser stack overflow (hasOwnProperty.call as own argument)'
        elif 'Invalid regular expression' in err: cat = 'Terser throws: RegExp(invalid pattern)'
        elif 'getter called on non-RegExp' in err or "reading 'name'" in err or 'Cannot convert object to primitive' in err: cat = 'Terser throws: object with exotic prototype'
        elif 'localeCompare' in code or '.normalize' in code: cat = 'localeCompare/normalize of non-ASCII or tailored locale (ICU data)'
        elif re.search(r'\bn\b|\dn\b|\bn[,)]', code) and ('0n' in code or '`' in code or 'n)' in code or 'n,' in code): cat = 'BigInt Val::truthy / template string (other files)'
        elif re.search(r'/[a-z]*v[a-z]*[.,)\]]', code) or '/v)' in code: cat = 'regexp v flag (js_regex)'
        elif re.search(r'constructor\(', code) and 'RegExp' not in code: cat = 'Object(primitive) wrapper object'
        elif re.search(r'\d\.\d{9,}', code) or re.search(r'\d{14,}', code): cat = 'number literal printing tie (output.rs)'
        if cat is None:
            other.append((tag, code, js, rs))
            cat = 'UNCLASSIFIED'
        cats[(tag, cat)] += 1
        tot[cat] += 1
for k, v in sorted(tot.items(), key=lambda kv: -kv[1]): print('%5d %s' % (v, k))
print()
for t, c, j, r in other[:40]:
    print(t, c[:150]); print('    js  ', json.dumps(j)[:200]); print('    rust', json.dumps(r)[:200])
