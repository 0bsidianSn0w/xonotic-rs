import sys,subprocess,bisect,collections
f,dur=sys.argv[1],float(sys.argv[2]); focus=sys.argv[3] if len(sys.argv)>3 else None
maps=[];S=[]
for l in open(f):
    p=l.split()
    if p[0]=='M':maps.append((int(p[1],16),int(p[2],16),int(p[3],16),p[4] if len(p)>4 else'?'))
    elif p[0]=='S':S.append((int(p[1]),int(p[2]),[int(x,16) for x in p[4:]] or [int(p[3],16)]))
maps.sort();st=[m[0] for m in maps];end=max(s[1] for s in S);S=[s for s in S if s[1]>end-(dur+.15)*1e9 and s[1]<end-.15e9]
cache={};syms={}
def load(d):
    if d in syms:return syms[d]
    r=[]
    for a in([],['-D']):
        o=subprocess.run(['nm','-nC','--defined-only',*a,d],capture_output=True,text=True).stdout
        r=[(int(x.split()[0],16),x.split(None,2)[2]) for x in o.splitlines() if len(x.split())>2 and x.split()[1] in 'tTwWiV']
        if r:break
    # vaddr-offset delta for exec segment
    ph=subprocess.run(['readelf','-lW',d],capture_output=True,text=True).stdout;seg=[x.split() for x in ph.splitlines() if ' LOAD ' in x and ' E ' in x]
    delta=int(seg[0][2],16)-int(seg[0][1],16) if seg else 0
    syms[d]=([x[0] for x in r],r,delta);return syms[d]
def sym(ip):
    if ip in cache:return cache[ip]
    i=bisect.bisect_right(st,ip)-1;n='?'
    if i>=0:
        b,l,o,d=maps[i]
        if ip<b+l and d.startswith('/'):
            A,r,dl=load(d);v=ip-b+o+dl;j=bisect.bisect_right(A,v)-1;b_=d.split('/')[-1][:14]
            eng='sym' in b_ or 'darkplaces' in b_
            n=(r[j][1] if j>=0 else '?') if eng else f'[{b_}]'+(r[j][1] if j>=0 and 'libc' in b_ else '')
    cache[ip]=n;return n
th=collections.Counter(s[0] for s in S);print('samples',len(S),'threads',th.most_common(5))
main=th.most_common(1)[0][0]
ex=collections.Counter();inc=collections.Counter();call=collections.Counter()
for t,_,c in S:
    if t!=main:continue
    n=[sym(x) for x in c];ex[n[0]]+=1
    for x in set(n):inc[x]+=1
    if focus and focus in n[0]:call[' < '.join(n[1:6])]+=1
T=th[main]
for k,v in ex.most_common(45):print(f'{100*v/T:6.2f}% {100*inc[k]/T:6.2f}% {k}')
print('--- inclusive');[print(f'{100*v/T:6.2f}% {k}') for k,v in inc.most_common(45)]
for k,v in call.most_common(12):print(f'{100*v/T:6.2f}% {k}')
