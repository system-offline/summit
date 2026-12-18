"""Compare Summit auto-script output (out/*.analysis.json, *.show.json) with ground truth:
rekordbox grid (downbeats) and SoundSwitch MAIN scripts (gt/*.json). Usage: eval.py [outdir] [-v]"""
import json, sys, statistics as st, math
outdir=sys.argv[1] if len(sys.argv)>1 and not sys.argv[1].startswith('-') else 'out'
V='-v' in sys.argv
tracks=json.load(open('tracks.json'))
def lvl_at(keys,t):
    # keys sorted by time; step-hold of last key <= t (SS steps are encoded as key pairs 1 ms apart)
    lo,hi=0,len(keys)
    while lo<hi:
        m=(lo+hi)//2
        if keys[m][0]<=t: lo=m+1
        else: hi=m
    return keys[lo-1][1] if lo>0 else 0.0
def q(c): return tuple(int(round(x/64)) for x in c)
def gt_bars(g, d0, beat, nbars):
    """per bar: wedge mean intensity, bar mean intensity, palette set, keys per fixture"""
    W=[f for f in g if f['id']<1400]; B=[f for f in g if f['id']>=1400]
    out=[]
    for k in range(nbars):
        t0=(d0+k*4*beat)*1000; t1=t0+4*beat*1000
        samp=[t0+(i+0.5)*beat*1000/4 for i in range(16)]
        w=sum(lvl_at(f['intensity'],t) for f in W for t in samp)/max(1,len(W)*16)
        v=sum(lvl_at(f['intensity'],t) for f in B for t in samp)/max(1,len(B)*16)
        pal=set()
        for f in g:
            for (s,e,c1,c2) in f['clips']:
                if s<t1 and e>t0 and (e-s)>50: pal.add(q(c1)); pal.add(q(c2))
        nk=sum(1 for f in W for (tt,x) in f['intensity'] if t0<=tt<t1)/max(1,len(W))
        out.append((w,v,pal,nk))
    return out
def jacc(a,b):
    if not a and not b: return 1.0
    return len(a&b)/len(a|b)
def gt_boundaries(bars):
    """bar k is a SoundSwitch section change when the look over the next 2 bars differs from the previous 2."""
    res=[]
    for k in range(2,len(bars)-1):
        pre=bars[k-2:k]; post=bars[k:k+2]
        pw=sum(x[0] for x in pre)/2; qw=sum(x[0] for x in post)/2
        pv=sum(x[1] for x in pre)/2; qv=sum(x[1] for x in post)/2
        pp=set().union(*[x[2] for x in pre]); qp=set().union(*[x[2] for x in post])
        pa=sum(x[3] for x in pre)/2; qa=sum(x[3] for x in post)/2
        lit_pre=pw+pv>0.05; lit_post=qw+qv>0.05
        change=(abs(qw-pw)>0.3 or abs(qv-pv)>0.3 or (lit_pre and lit_post and jacc(pp,qp)<0.5)
                or (pa<6)!=(qa<6) and abs(qa-pa)>8)
        # only the first bar of a change run counts
        if change: res.append(k)
    # a change shows in the 2-bar windows of consecutive bars: keep the first bar of each run
    def d1(k):
        a,b=bars[k-1],bars[k]
        return abs(a[0]-b[0])+abs(a[1]-b[1])+(1-jacc(a[2],b[2]))+(0.5 if (a[3]<6)!=(b[3]<6) else 0)
    runs=[]
    for k in res:
        if runs and k-runs[-1][-1]<2: runs[-1].append(k)
        else: runs.append([k])
    return [max(r+[r[-1]+1] if r[-1]+1<len(bars) else r, key=d1) for r in runs]
rows=[]
agg=dict(gt=0,me=0,hit_beat=0,hit_bar=0,prec_beat=0,prec_bar=0)
grid=dict(n=0,beat_ok=0,db_ok=0,errs=[])
dyn=[]
for t in tracks:
    try:
        a=json.load(open(f"{outdir}/{t['guid']}.analysis.json"))
    except FileNotFoundError: continue
    g=json.load(open(f"gt/{t['guid']}.json"))
    rbt=t['rb']; ins,rbpm,bat=rbt[0]
    beat=60/a['bpm']
    d0=ins-(bat-1)*60/rbpm
    d0=d0-math.floor(d0/(4*60/rbpm))*(4*60/rbpm)
    const=len(rbt)==1 and abs(rbpm-a['bpm'])<0.05
    # --- grid vs rekordbox
    my_beat=a['beats'][0] if a['beats'] else 0
    my_db=a['beat_offset_ms']/1000
    if const:
        e=((my_beat-d0+beat/2)%beat)-beat/2
        grid['n']+=1; grid['errs'].append(abs(e)*1000)
        grid['beat_ok']+= abs(e)<0.07
        eb=((my_db-d0+2*beat)%(4*beat))-2*beat
        grid['db_ok']+= abs(eb)<beat/4
    # --- sections vs SoundSwitch (on the rekordbox bar grid)
    nbars=int((a['duration']-d0)/(4*beat))
    bars=gt_bars(g,d0,beat,nbars)
    gb=gt_boundaries(bars)
    gtimes=[d0+k*4*beat for k in gb]
    mine=[s['start'] for s in a['sections'][1:]]
    def hit(x,ys,tol): return any(abs(x-y)<=tol+1e-6 for y in ys)
    hb=sum(hit(x,mine,beat*1.01) for x in gtimes); hB=sum(hit(x,mine,4*beat*1.01) for x in gtimes)
    pb=sum(hit(x,gtimes,beat*1.01) for x in mine); pB=sum(hit(x,gtimes,4*beat*1.01) for x in mine)
    # phrase-grid alignment: GT boundaries on my 4-bar / 8-bar grid (from my bars + phrase phase)
    mb=a['bars']; pp=a['phrase_phase']
    g4=[mb[i] for i in range(pp%4,len(mb),4)]; g8=[mb[i] for i in range(pp,len(mb),8)]
    agg['on4']=agg.get('on4',0)+sum(hit(x,g4,beat*1.01) for x in gtimes)
    agg['on8']=agg.get('on8',0)+sum(hit(x,g8,beat*1.01) for x in gtimes)
    agg['gt']+=len(gtimes); agg['me']+=len(mine); agg['hit_beat']+=hb; agg['hit_bar']+=hB; agg['prec_beat']+=pb; agg['prec_bar']+=pB
    # dynamics of the SS script
    lit=[b for b in bars if b[0]+b[1]>0.02]
    ss_pal_changes=sum(1 for k in range(1,len(bars)) if bars[k][2] and bars[k-1][2] and jacc(bars[k][2],bars[k-1][2])<0.5)
    mins=a['duration']/60
    dyn.append(dict(title=t['title'][:40],ss_dark_frac=1-len(lit)/max(1,len(bars)),ss_pal_per_min=ss_pal_changes/mins,
        ss_int_sd=st.pstdev([b[0] for b in bars]) if bars else 0, ss_pulse_frac=sum(1 for b in bars if b[3]>=6)/max(1,len(bars)),
        ss_bound_per_min=len(gb)/mins, me_bound_per_min=len(mine)/mins))
    if V:
        print(f"\n{t['title'][:50]} ({t['genre']}) bpm {a['bpm']:.1f} rb-downbeat {d0:.3f} my-db {my_db:.3f} gtB {len(gb)} mine {len(mine)} hit±beat {hb} ±bar {hB}")
        print('  GT bars :',gb)
        print('  my bars :',[round((x-d0)/(4*beat),2) for x in mine])
        print('  my kinds:',[(round((s['start']-d0)/(4*beat)),s['kind']) for s in a['sections']])
R=lambda x,y: x/max(1,y)
print(f"grid vs rekordbox ({grid['n']} constant-tempo tracks): beat phase within 70 ms (mp3 decoder-delay convention differs by 20-55 ms) {R(grid['beat_ok'],grid['n']):.0%}, median |err| {st.median(grid['errs']) if grid['errs'] else 0:.1f} ms; downbeat correct {R(grid['db_ok'],grid['n']):.0%}")
print(f"sections vs SoundSwitch: GT boundaries {agg['gt']}, mine {agg['me']}")
print(f"  recall ±1 beat {R(agg['hit_beat'],agg['gt']):.0%}  ±1 bar {R(agg['hit_bar'],agg['gt']):.0%}")
print(f"  GT boundaries on my 4-bar grid ±1 beat {R(agg['on4'],agg['gt']):.0%}, on my 8-bar phrase grid {R(agg['on8'],agg['gt']):.0%}")
print(f"  precision ±1 beat {R(agg['prec_beat'],agg['me']):.0%}  ±1 bar {R(agg['prec_bar'],agg['me']):.0%}")
for k in ['ss_dark_frac','ss_pal_per_min','ss_int_sd','ss_pulse_frac','ss_bound_per_min','me_bound_per_min']:
    print(f"  {k:18s} median {st.median(d[k] for d in dyn):.2f}")
if '--oracle' in sys.argv:
    tot=0;best4=0;best8=0;mine4=0
    for t in tracks:
        a=json.load(open(f"{outdir}/{t['guid']}.analysis.json")); g=json.load(open(f"gt/{t['guid']}.json"))
        ins,rbpm,bat=t['rb'][0]; beat=60/a['bpm']; d0=ins-(bat-1)*60/rbpm; d0=d0-math.floor(d0/(4*60/rbpm))*(4*60/rbpm)
        nb=int((a['duration']-d0)/(4*beat)); gb=gt_boundaries(gt_bars(g,d0,beat,nb))
        if not gb: continue
        tot+=len(gb); best4+=max(sum(1 for k in gb if k%4==p) for p in range(4)); best8+=max(sum(1 for k in gb if k%8==p) for p in range(8))
    print(f"oracle: best single 4-bar phase per track covers {best4/tot:.0%}, best 8-bar phase {best8/tot:.0%}")
