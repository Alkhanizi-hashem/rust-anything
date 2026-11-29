import re, sys
want = sys.argv[1:] 
cur=None; out={}
for l in open('/tmp/agents/covbi/work/show.txt', errors='replace'):
    m=re.match(r'^(/\S+\.rs):$', l.strip())
    if m: cur=m.group(1).split('/')[-1]; continue
    m=re.match(r'^\s*(\d+)\|\s*(\d+)\|(.*)$', l)
    if m and cur and m.group(2)=='0':
        out.setdefault(cur,[]).append((int(m.group(1)), m.group(3)))
for k,v in out.items():
    if want and k not in want: continue
    print('==',k,len(v))
    for n,t in v: print(n, t[:140])
