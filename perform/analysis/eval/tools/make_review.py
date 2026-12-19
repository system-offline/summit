"""Research tool: build the review page and the annotated plots.
  python make_review.py FEAT_DIR TRUTH_DIR OUT_DIR RESULT.json [RESULT2.json ...]
OUT_DIR/review.html: one self-contained page (audio is referenced by file:// path, never copied).
OUT_DIR/truth/<id> <title>.png: annotated evidence plots.
"""
import sys, os, json, glob, re, urllib.parse
import numpy as np

fd, td, out = sys.argv[1:4]; results = [json.load(open(p)) for p in sys.argv[4:]]
os.makedirs(os.path.join(out, 'truth'), exist_ok=True)
COL = dict(peak='#ec4647', build='#f2a600', groove='#257de0', low='#00b894', edge='#9c9c9c')

def q(v, ref=None):
    db = 10 * np.log10(np.maximum(v, 1e-12)); db -= np.percentile(db, 99) if ref is None else ref
    return [int(x) for x in np.clip(np.round(db + 40), 0, 40)]

tracks = []
for f in sorted(glob.glob(os.path.join(td, '*.json'))):
    if f.endswith('index.json'): continue
    T = json.load(open(f)); F = np.load(f'{fd}/{T["id"]}.npz')
    d = dict(truth=T, beats=[round(float(b) * 1000) for b in F['beats']], L=q(F['full']), B=q(F['bass']), D=q(F['drums']), V=q(F['vocals']),
             H=q(F['bands'][:, 4]), src='file://' + urllib.parse.quote(T['path']), preds={}, scores={}, checks={})
    for R in results:
        t = next((x for x in R['tracks'] if x['uid'] == T['uid']), None)
        if t:
            d['preds'][R['algo']] = [[round(s['start_ms']), round(s['end_ms']), s['label'], s['lclass']] for s in t['pred']]
            sc = t['score']; d['scores'][R['algo']] = {k: sc[k] for k in ('cost_per_min', 'acc3', 'wrong_s', 'build_in_peak_s', 'peak_in_low_s', 'peak_in_build_s', 'peak_missed_s', 'mean_offset_beats')} | dict(f1=sc['hit_1beat']['f1'], f1bar=sc['hit_1bar']['f1'], peak1=sc['peak_hit_1beat'])
            d['checks'][R['algo']] = {k: v for k, v in t['checks'].items() if k != 'vocal_source'}
    tracks.append(d)

# ---------- plots ----------
import matplotlib; matplotlib.use('Agg'); import matplotlib.pyplot as plt
from matplotlib.patches import Rectangle
def plot(d, path):
    T = d['truth']; F = np.load(f'{fd}/{T["id"]}.npz'); bt = F['beats']; st = np.where(F['bib'] == 1)[0]; nb = len(st)
    fig, ax = plt.subplots(5, 1, figsize=(16, 9.5), gridspec_kw=dict(height_ratios=[0.5, 0.5, 2.2, 1.6, 3.2]), constrained_layout=True)
    dur = T['duration_ms'] / 1000
    def strip(a, secs, name):
        a.set_xlim(0, dur); a.set_ylim(0, 1); a.set_yticks([]); a.set_xticks([])
        for s0, s1, lab, c in secs:
            a.add_patch(Rectangle((s0 / 1000 + 0.15, 0.08), max((s1 - s0) / 1000 - 0.3, 0.1), 0.84, color=COL[c], alpha=0.85, lw=0))
            if (s1 - s0) / 1000 > dur * 0.035: a.text(s0 / 1000 + 0.6, 0.5, lab, va='center', fontsize=8, color='#191919')
        a.set_ylabel(name, rotation=0, ha='right', va='center', fontsize=9)
        for sp in a.spines.values(): sp.set_visible(False)
    S = T['sections']
    strip(ax[0], [(S[i]['start_ms'], S[i + 1]['start_ms'] if i + 1 < len(S) else T['end_ms'], S[i]['label'] + ('?' if S[i]['uncertain'] else '') + ('' if not S[i].get('alt') else ' (' + S[i]['lclass'] + '/' + S[i]['alt'] + ')'), S[i]['lclass']) for i in range(len(S))], 'truth\n(evidence)')
    algo = next(iter(d['preds']), None)
    if algo: strip(ax[1], [(a, b, l, c) for a, b, l, c in d['preds'][algo]], f'sections\n{algo}')
    a = ax[2]
    for key, name, col in (('full', 'mix', '#191919'), ('bass', 'bass stem', '#257de0'), ('drums', 'drum stem', '#666666'), ('vocals', 'vocal stem', '#ec4647')):
        db = 10 * np.log10(np.maximum(F[key], 1e-12)); db -= np.percentile(db, 99)
        bars = np.array([db[st[j]:(st[j + 1] if j + 1 < nb else len(db))].mean() for j in range(nb)])
        a.step(bt[st], np.maximum(bars, -40), where='post', lw=1.6 if key == 'full' else 1.1, color=col, label=name)
    a.set_ylim(-40, 3); a.set_xlim(0, dur); a.set_ylabel('dB per bar\n(rel. own p99)', fontsize=9); a.legend(loc='lower right', ncol=4, fontsize=8, frameon=False); a.grid(axis='y', color='#e6e6e6', lw=0.6)
    # log-mel per beat
    a = ax[3]; M = 10 * np.log10(np.maximum(F['mel'], 1e-9)).T
    a.imshow(M, aspect='auto', origin='lower', extent=(0, dur, 0, M.shape[0]), cmap='Blues', vmin=np.percentile(M, 5), vmax=np.percentile(M, 99.5)); a.set_ylabel('log-mel\nper beat', fontsize=9); a.set_yticks([])
    # bar self-similarity (chroma + timbre), z-scored
    a = ax[4]
    X = np.array([np.concatenate([np.log1p(F['chroma'][min(s + k, len(bt) - 1)] / (np.median(F['chroma']) + 1e-12)) for k in range(4)] + [0.7 * np.log1p(F['mel'][min(s + k, len(bt) - 1)] / (np.median(F['mel']) + 1e-12)) for k in range(4)]) for s in st])
    X = (X - X.mean(0)) / (X.std(0) + 1e-6); X /= np.linalg.norm(X, axis=1, keepdims=True) + 1e-9
    a.imshow(X @ X.T, origin='lower', cmap='Blues', vmin=0, vmax=1, extent=(0, nb, 0, nb), aspect='auto'); a.set_ylabel('bar', fontsize=9); a.set_xlabel('self-similarity of bars (chroma + timbre); truth boundaries as lines; bar numbers on the truth grid', fontsize=9)
    for s in S[1:]:
        for x in ax[2:4]: x.axvline(s['start_ms'] / 1000, color='#191919', lw=0.8, ls=':' if s['uncertain'] else '-', alpha=0.7)
        ax[4].axvline(s['start_bar'], color='#191919', lw=0.6, ls=':' if s['uncertain'] else '-', alpha=0.6); ax[4].axhline(s['start_bar'], color='#191919', lw=0.6, ls=':' if s['uncertain'] else '-', alpha=0.6)
    for c in T.get('user_cue_hints', []):
        if c['slot'] in 'ABCDEFGH': ax[2].text(c['ms'] / 1000, 1.5, c['slot'], fontsize=8, ha='center', color='#666666')
    fig.suptitle(f"{T['id']}  {T['artist']} — {T['title']}   [{T['group']}; confidence {T['confidence']}; grid {T['grid']['source']} {T['grid']['bpm']:.2f} BPM]   letters = the user's hot cues (hints only); dotted = uncertain boundary", fontsize=10, x=0.01, ha='left')
    fig.savefig(path, dpi=110); plt.close(fig)
want = os.environ.get('PLOT_IDS')
for d in tracks:
    T = d['truth']
    if want is not None and str(T['id']) not in want.split(','): continue
    plot(d, os.path.join(out, 'truth', re.sub(r'[^\w .()\'-]', '_', f"{T['id']} {T['title']}")[:80] + '.png'))

html = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'review_template.html')).read()
html = html.replace('/*DATA*/', json.dumps(tracks, separators=(',', ':'), ensure_ascii=False).replace('</', '<\\/'))
open(os.path.join(out, 'review.html'), 'w').write(html)
print(len(tracks), 'tracks ->', os.path.join(out, 'review.html'))
