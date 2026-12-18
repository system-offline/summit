import sys, os, json, numpy as np
sys.path.insert(0,'../eval'); import blcommon, sbt, devscore
for kv in sys.argv[2:]:
    k,v=kv.split('='); sbt.P[k]=float(v) if v.replace('.','').isdigit() else v
T=blcommon.load_truths(sys.argv[1].split(','))
for id_,t in T.items():
    r=sbt.analyze(t.audio,key=id_); s=devscore.score(t,r['beats'])
    print(f"{id_:22s} {r['klass']:14s} mk {len(r['markers']):4d} bias {s['bias']:8.3f} mad {s['mad']:6.3f} p99 {s['p99']:7.3f} mx {s['mx']:7.3f} hit {s['hit']}")
