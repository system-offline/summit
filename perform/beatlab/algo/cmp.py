import sys, os, json, numpy as np
sys.path.insert(0,'../eval'); import blcommon, sbt, devscore
for kv in sys.argv[2:]:
<<<<<<< HEAD
    k,v=kv.split('='); sbt.P[k]=float(v) if v.replace('.','').isdigit() else v
T=blcommon.load_truths(sys.argv[1].split(','))
for id_,t in T.items():
    r=sbt.analyze(t.audio,key=id_); s=devscore.score(t,r['beats'])
    print(f"{id_:22s} {r['klass']:14s} mk {len(r['markers']):4d} bias {s['bias']:8.3f} mad {s['mad']:6.3f} p99 {s['p99']:7.3f} mx {s['mx']:7.3f} hit {s['hit']}")
=======
    k,v=kv.split('='); sbt.P[k]=float(v)
T=blcommon.load_truths(sys.argv[1].split(','))
for id_,t in T.items():
    r=sbt.analyze(t.audio,key=id_); s=devscore.score(t,r['beats'])
    b=np.array(r['beats']); j=np.clip(np.searchsorted(b,t.pulse),1,len(b)-1); ep=(np.where(np.abs(b[j-1]-t.pulse)<np.abs(b[j]-t.pulse),b[j-1],b[j])-t.pulse)*1000
    ep=ep[np.abs(ep)<120]; pu=f"pulse: med|e| {np.median(np.abs(ep-np.median(ep))):6.2f} p95 {np.percentile(np.abs(ep-np.median(ep)),95):6.2f} n {len(ep)}/{len(t.pulse)} lam {r.get('dynamic',{}).get('lam') if r.get('dynamic') else None}"
    print(f"{id_:22s} {r['klass']:14s} mk {len(r['markers']):4d} bias {s['bias']:8.3f} mad {s['mad']:6.3f} p99 {s['p99']:7.3f} mx {s['mx']:7.3f} hit {s['hit']} | {pu}")
>>>>>>> agent/beatlab
