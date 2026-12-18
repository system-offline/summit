"""Dev report on the real truth tracks (vs Lab A's confident onsets and pulse)."""
import sbt, json, numpy as np, sys, os, glob
sys.path.insert(0,'../eval'); import blcommon
def err(b,ref):
    b=np.asarray(b); j=np.clip(np.searchsorted(b,ref),1,len(b)-1); return (np.where(np.abs(b[j-1]-ref)<np.abs(b[j]-ref),b[j-1],b[j])-ref)*1000
only=sys.argv[1:]
for f in sorted(glob.glob('../groundtruth/truth/core*.json')):
    d=json.load(open(f)); t=blcommon.Truth(d,f); id_=d['id']
    if only and not any(o in id_ for o in only): continue
    r=sbt.analyze(t.audio,key=id_)
    sbt.write_preds(r, id_, sum(r['timings'].values()))
    print(f"== {id_} {d.get('artist')} - {d.get('title')} | truth bpm {t.bpm:.2f} | {r['klass']} cov {r['tight_coverage']:.2f} mk {len(r['markers'])} loose {r['n_loose_segments']} hits {r['n_hits']}+{r['n_hits_cfd']} t {sum(r['timings'].values()):.1f}s")
    print('   segs', [(round(s['t0'],1),round(s['bpm'],3),round(s['sigma_ms'],2),'L' if s['loose'] else 'T') for s in r['segments']][:14], 'dyn', {k:(round(v,2) if isinstance(v,float) else (len(v) if isinstance(v,list) else v)) for k,v in (r.get('dynamic') or {}).items()})
    on=t.onset; m=np.isfinite(on); ibi=60000/t.bpm
    if m.sum():
        e=err(r['beats'],on[m])
        print(f"   vs {m.sum()} conf onsets: bias {np.median(e):.2f} med|e| {np.median(np.abs(e)):.2f} p90 {np.percentile(np.abs(e),90):.1f} <1ms {(np.abs(e)<1).mean():.2f} <5ms {(np.abs(e)<5).mean():.2f} half-beat-off {(np.abs(np.abs(e)-ibi/2)<30).mean():.2f}")
    e=err(r['beats'],t.pulse); print(f"   vs pulse: med|e| {np.median(np.abs(e)):.2f} p90 {np.percentile(np.abs(e),90):.1f}")
