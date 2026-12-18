import json, math, statistics as st
exec(open('eval.py').read().split("rows=[]")[0])
from collections import defaultdict
S=defaultdict(list)
for t in tracks:
    a=json.load(open(f"{outdir}/{t['guid']}.analysis.json")); g=json.load(open(f"gt/{t['guid']}.json"))
    ins,rbpm,bat=t['rb'][0]; beat=60/a['bpm']; bar=4*beat; d0=ins-(bat-1)*60/rbpm; d0=d0-math.floor(d0/bar)*bar
    nb=int((a['duration']-d0)/bar); G=gt_bars(g,d0,beat,nb)
    for k,b in enumerate(G):
        tm=d0+(k+0.5)*bar
        s=[x for x in a['sections'] if x['start']<=tm<x['end']]
        if not s: continue
        kind=s[0]['kind']
        S[kind].append(b)
print(f"{'kind':10s} {'bars':>5s} {'dark%':>6s} {'wedge':>6s} {'bars':>6s} {'pulse%':>7s} {'ncol':>5s}")
for k,v in S.items():
    print(f"{k:10s} {len(v):5d} {sum(1 for b in v if b[0]+b[1]<=0.02)/len(v):6.0%} {st.mean(b[0] for b in v):6.2f} {st.mean(b[1] for b in v):6.2f} {sum(1 for b in v if b[3]>=6)/len(v):7.0%} {st.mean(len(b[2]) for b in v):5.1f}")
