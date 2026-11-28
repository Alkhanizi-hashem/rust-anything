import json,sys
H='/tmp/agents/comp/harness'
cases=[json.loads(l) for l in open(H+'/cases.jsonl')]
res=json.load(open(H+'/fixture_results.json'))
fails=res['fails']
sel=sys.argv[1:]
for i,why in fails:
    c=cases[i]
    if sel and not any(s in c['file']+':'+c['name'] for s in sel): continue
    r=res['results'].get(str(i),{})
    print('=====',c['file'],c['name'],why)
    print('options:',json.dumps(c.get('options')), 'mangle:', json.dumps(c.get('mangle')))
    print('--input:\n'+c['input'])
    print('--js:\n'+str(c.get('jsout')))
    print('--rust:\n'+str(r.get('code', r)))
