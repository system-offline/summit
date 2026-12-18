"""Show-level comparison: my rendered show vs SoundSwitch's MAIN script, on the rekordbox bar grid."""
import json, math, sys, statistics as st, bisect
exec(open('eval.py').read().split("rows=[]")[0])
def show_pal(show, t0, t1):
    m=show['meta']; mpb=60000/m['bpm']; off=m['beat_offset_ms']
    tb=(lambda b: b*mpb+off) if show.get('timebase')=='beats' else (lambda b: b)
    pal=set()
    for tr in show['tracks']:
        if tr['group']=='all': continue
        for c in tr['cues']:
            if tb(c['start'])<t1 and tb(c['end'])>t0 and c.get('intensity',1)>0.05:
                cols=[c['color']]+([c['color_to']] if c.get('color_to') else [])
                e=c.get('effect') or {}
                cols+=e.get('colors',[])
                if e.get('type')=='rainbow': pal|={('rb',i) for i in range(6)}
                for x in cols:
                    if x['r']+x['g']+x['b']>0: pal.add(q([x['r'],x['g'],x['b']]))
    return pal
def my_bars(rig, d0, beat, nbars, show):
    ts=[r[0] for r in rig]
    out=[]
    for k in range(nbars):
        t0=(d0+k*4*beat)*1000; t1=t0+4*beat*1000
        i0=bisect.bisect_left(ts,t0); i1=bisect.bisect_left(ts,t1)
        rows=rig[i0:i1]
        if not rows: out.append((0,0,set(),0)); continue
        w=sum(sum(r[1][:10]) for r in rows)/(10*len(rows)); v=sum(sum(r[1][10:]) for r in rows)/(5*len(rows))
        pal=show_pal(show,t0,t1) if (w+v)>0.02 else set()
        ups=0
        for j in range(10):
            for x,y in zip(rows,rows[1:]):
                if y[1][j]-x[1][j]>0.3: ups+=1
        out.append((w,v,pal,2*ups/10))
    return out
A=dict(gt=0,me=0,rb=0,rB=0,pb=0,pB=0); D=[]
for t in tracks:
    try: a=json.load(open(f"{outdir}/{t['guid']}.analysis.json")); rig=json.load(open(f"{outdir}/{t['guid']}.rig.json")); show=json.load(open(f"{outdir}/{t['guid']}.show.json"))
    except FileNotFoundError: continue
    g=json.load(open(f"gt/{t['guid']}.json"))
    ins,rbpm,bat=t['rb'][0]; beat=60/a['bpm']; bar=4*beat; d0=ins-(bat-1)*60/rbpm; d0=d0-math.floor(d0/bar)*bar
    nb=int((a['duration']-d0)/bar)
    G=gt_bars(g,d0,beat,nb); M=my_bars(rig,d0,beat,nb,show)
    gb=gt_boundaries(G); mb=gt_boundaries(M)
    hit=lambda x,ys,tol: any(abs(x-y)<=tol for y in ys)
    A['gt']+=len(gb); A['me']+=len(mb)
    A['rb']+=sum(hit(x,mb,0) for x in gb); A['rB']+=sum(hit(x,mb,1) for x in gb)
    A['pb']+=sum(hit(x,gb,0) for x in mb); A['pB']+=sum(hit(x,gb,1) for x in mb)
    mins=a['duration']/60
    def dyn(B):
        lit=[b for b in B if b[0]+b[1]>0.02]
        return dict(dark=1-len(lit)/max(1,len(B)), pal=sum(1 for k in range(1,len(B)) if B[k][2] and B[k-1][2] and jacc(B[k][2],B[k-1][2])<0.5)/mins,
            isd=st.pstdev([b[0] for b in B]) if B else 0, imean=st.mean([b[0] for b in B]) if B else 0, pulse=sum(1 for b in B if b[3]>=6)/max(1,len(B)),
            ncol=len(set().union(*[b[2] for b in B])) if B else 0, changes=None)
    D.append((dyn(G),dyn(M),len(gb)/mins,len(mb)/mins))
R=lambda x,y: x/max(1,y)
print(f"look changes: SoundSwitch {A['gt']}, Summit {A['me']}")
print(f"  SS changes matched by a Summit change: same bar (±1 beat) {R(A['rb'],A['gt']):.0%}, ±1 bar {R(A['rB'],A['gt']):.0%}")
print(f"  Summit changes matching an SS change:  same bar {R(A['pb'],A['me']):.0%}, ±1 bar {R(A['pB'],A['me']):.0%}")
print(f"{'metric (median over tracks)':34s} {'SoundSwitch':>11s} {'Summit':>8s}")
for k,name in [('dark','fraction of bars dark'),('pal','palette changes / min'),('ncol','distinct colours / track'),('imean','mean wedge intensity'),('isd','wedge intensity sd (bars)'),('pulse','bars with beat pulsing')]:
    print(f"  {name:32s} {st.median(d[0][k] for d in D):11.2f} {st.median(d[1][k] for d in D):8.2f}")
print(f"  {'look changes / min':32s} {st.median(d[2] for d in D):11.2f} {st.median(d[3] for d in D):8.2f}")
