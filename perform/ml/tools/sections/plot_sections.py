"""Labels vs v3 vs model for truth tracks, with the model's boundary activation and the stem levels per bar.
SECML_WORK holds cache/<uid>/{spec,act}.f32 (allin1_tool) and pred2/<uid>.json (sections_ml predict).

    SECML_WORK=DIR python plot_sections.py [ID:name.png ...]   (needs numpy + matplotlib)
"""
import json, os, sys, numpy as np
import matplotlib; matplotlib.use('Agg')
import matplotlib.pyplot as plt
S=os.environ['SECML_WORK']
TD=os.path.expanduser('~/summit-wt/secml/perform/analysis/eval/sections_truth/')
OUT=os.path.expanduser('~/Documents/Summit Sections/ml/')
COL={'intro':'#257de0','verse':'#f47230','build':'#00b894','chorus':'#f2a600','break':'#ee7fac','bridge':'#008a17','outro':'#6a4ce2','inst':'#ec4647'}
NAME={'drop':'chorus','breakdown':'break','instrumental':'inst','solo':'inst'}
SHOW={'chorus':'chorus / drop','break':'breakdown','inst':'instrumental'}
INK='#191919'; INK2='#666666'
idx={json.load(open(TD+u+'.json'))['id']:u for u in json.load(open(TD+'index.json'))}
def lane(ax, y, secs, end):
    for i,(st,lab) in enumerate(secs):
        en = secs[i+1][0] if i+1<len(secs) else end
        k=NAME.get(lab,lab)
        ax.barh(y, en-st, left=st, height=0.72, color=COL.get(k,'#999999'), edgecolor='white', linewidth=2)
        if en-st > 7:
            ax.text((st+en)/2, y, SHOW.get(k,k) if en-st>22 else k, ha='center', va='center', fontsize=8, color='#0b0b0b' if k=='chorus' else 'white')
def plot(tid, fname):
    u=idx[tid]; t=json.load(open(TD+u+'.json')); p=json.load(open(f'{S}/pred2/{u}.json'))
    act=np.fromfile(f'{S}/cache/{u}/act.f32','<f4').reshape(-1,13); spec=np.fromfile(f'{S}/cache/{u}/spec.f32','<f4').reshape(4,-1,81)
    end=t['end_ms']/1000; dur=len(act)/100; bars=np.array(t['bars_ms'])/1000
    truth=[(s['start_ms']/1000,s['label']) for s in t['sections']]
    v3=[(s['start_ms']/1000,s['label']) for s in p['v3']]
    ml=[(s['start_ms']/1000,s['label']) for s in p['sections']]
    fig,axs=plt.subplots(3,1,figsize=(14,7.2),sharex=True,gridspec_kw={'height_ratios':[2.3,1.5,2.2],'hspace':0.12})
    ax=axs[0]
    lane(ax,2,truth,end); lane(ax,1,v3,dur); lane(ax,0,ml,dur)
    ax.set_yticks([2,1,0]); ax.set_yticklabels(['hand labels','Summit analysis (v3)','structure model'],fontsize=9,color=INK)
    ax.set_ylim(-0.6,2.6)
    for st,_ in truth[1:]:
        for a in axs: a.axvline(st,color='#bbbbbb',lw=0.8,zorder=0)
    top=ax.secondary_xaxis('top'); tb=list(range(0,len(bars),8)); top.set_xticks(bars[tb]); top.set_xticklabels([str(b) for b in tb],fontsize=8,color=INK2); top.set_xlabel('bar',fontsize=8,color=INK2)
    ax.set_title(f"{t['artist']} — {t['title']}",loc='left',fontsize=12,color=INK,pad=28)
    ax=axs[1]
    x=np.arange(len(act))/100
    ax.plot(x,act[:,2],color='#257de0',lw=1.2)
    ax.axhline(0.07,color=INK2,lw=0.8,ls=(0,(4,3))); ax.text(dur,0.075,' price of a boundary',fontsize=7.5,color=INK2,va='bottom',ha='right')
    ax.set_ylabel('model: section\nboundary (0–1)',fontsize=8.5,color=INK2); ax.set_ylim(0,max(0.5,act[:,2].max()*1.1))
    ax=axs[2]
    lv=20*np.log10((10**spec-1).sum(axis=2)+1e-3)
    # one-bar means, each stem in its own band (no shared colour meaning: direct labels)
    names=['bass','drums','other','vocals']
    for k in range(4):
        m=np.array([lv[k,int(bars[i]*100):int(bars[i+1]*100)].mean() for i in range(len(bars)-1)])
        ref=np.percentile(m,90); rel=np.clip((m-ref+40)/40,0,1.05)
        base=3-k
        ax.fill_between(np.repeat(bars,2)[1:-1],base,base+0.85*np.repeat(rel,2),color='#9c9c9c',lw=0)
        ax.text(-0.004*dur,base+0.4,names[k],ha='right',va='center',fontsize=9,color=INK)
    ax.set_yticks([]); ax.set_ylim(0,4); ax.set_xlabel('time (s)      ·      bottom: stem level per bar, 40 dB range under each stem\'s usual level',fontsize=9,color=INK2)
    pass
    for a in axs:
        for sp in ('top','right','left'): a.spines[sp].set_visible(False)
        a.spines['bottom'].set_color('#cccccc'); a.tick_params(colors=INK2,labelsize=8,length=0); a.set_xlim(0,dur)
    fig.savefig(OUT+fname,dpi=110,bbox_inches='tight',facecolor='white'); plt.close(fig)
plot(3874,'heads-carolina-original.png'); plot(1952,'heads-carolina-remix.png')
for a in sys.argv[1:]: plot(int(a.split(':')[0]),a.split(':')[1])
