"""Research tool: a section strip per track for eyeballing the held-out truth (never run by the app).
  python song_strip.py TRUTH_DIR STEMS_CACHE OUT_DIR ID...
Three lanes on one time axis: the mix waveform, the vocal stem's level, and the truth labels (colour = lighting
class). A black triangle marks an entry the lights must hit; a dashed edge is an uncertain boundary; hatched grey
bars are events (stop / fill). Audio is decoded read-only through an ffmpeg pipe.
"""
import sys, os, json, glob, subprocess
import numpy as np
import matplotlib
matplotlib.use('Agg')
import matplotlib.pyplot as plt
from matplotlib.patches import Patch

CLS = {'low': '#257de0', 'groove': '#f47230', 'build': '#00b894', 'peak': '#f2a600'}   # fixed order, light surface
INK, INK2, GRID = '#191919', '#666666', '#e4e4e4'


def decode(path, sr=8000):
    p = subprocess.run(['ffmpeg', '-v', 'error', '-i', path, '-map', '0:a:0', '-ac', '1', '-ar', str(sr), '-f', 'f32le', '-'], stdout=subprocess.PIPE, check=True)
    return np.frombuffer(p.stdout, dtype=np.float32), sr


def main():
    tdir, stems, out = sys.argv[1:4]; ids = set(sys.argv[4:])
    os.makedirs(out, exist_ok=True)
    stem_by_path = {json.load(open(m))['path']: os.path.dirname(m) for m in glob.glob(os.path.join(stems, '*/meta.json'))}
    for f in sorted(glob.glob(os.path.join(tdir, '*.json'))):
        if f.endswith('index.json'): continue
        T = json.load(open(f))
        if str(T['id']) not in ids: continue
        x, sr = decode(T['path']); dur = len(x) / sr; cols = 1800; n = len(x) // cols
        seg = x[:n * cols].reshape(cols, n); tt = (np.arange(cols) + 0.5) * dur / cols
        fig, ax = plt.subplots(3, 1, figsize=(18, 5.6), sharex=True, gridspec_kw={'height_ratios': [2.2, 1.3, 1.5], 'hspace': 0.12})
        ax[0].fill_between(tt, seg.min(1), seg.max(1), color='#8a8a8a', lw=0)
        ax[0].set_ylim(-1, 1); ax[0].set_yticks([]); ax[0].set_ylabel('mix', color=INK2)
        sd = stem_by_path.get(T['path'])
        if sd:
            v, _ = decode(os.path.join(sd, 'vocals.flac')); m = len(v) // cols
            rms = np.sqrt((v[:m * cols].reshape(cols, m) ** 2).mean(1)); db = 20 * np.log10(np.maximum(rms, 1e-5))
            top = np.percentile(db, 98); lvl = np.clip((db - (top - 36)) / 36, 0, 1)
            ax[1].fill_between(tt, 0, lvl, color='#8a8a8a', lw=0)
        for a, b in T.get('vocal_spans_ms', []): ax[1].plot([a / 1000, b / 1000], [1.08, 1.08], color=INK, lw=2, solid_capstyle='butt')
        ax[1].set_ylim(0, 1.18); ax[1].set_yticks([]); ax[1].set_ylabel('vocal stem', color=INK2)
        S = T['sections']; end = T['end_ms'] / 1000
        for i, s in enumerate(S):
            a = s['start_ms'] / 1000; b = S[i + 1]['start_ms'] / 1000 if i + 1 < len(S) else end
            ax[2].add_patch(plt.Rectangle((a, 0.30), b - a, 0.55, facecolor=CLS[s['lclass']], edgecolor='white', lw=2))
            if s.get('alt'): ax[2].add_patch(plt.Rectangle((a, 0.12), b - a, 0.14, facecolor=CLS[s['alt']], edgecolor='white', lw=2))
            lab = s['label'] if (b - a) > dur * 0.035 else s['label'][:3]
            ax[2].text((a + b) / 2, 0.575, lab, ha='center', va='center', fontsize=9, color='#0b0b0b' if s['lclass'] == 'peak' else '#ffffff', clip_on=True)
            ax[2].text(a, 0.92, str(s['start_bar']), ha='left', va='bottom', fontsize=7.5, color=INK2)
            for k in range(3): ax[k].axvline(a, color=INK if not s['uncertain'] else INK2, lw=0.7, ls='-' if not s['uncertain'] else (0, (3, 3)), alpha=0.55)
            if s.get('must_hit'):
                ax[0].plot([a], [0.93], marker='v', color=INK, ms=9, clip_on=False)
        for e in T.get('events', []):
            ax[2].add_patch(plt.Rectangle((e['start_ms'] / 1000, 0.0), max((e['end_ms'] - e['start_ms']) / 1000, dur * 0.002), 0.09, facecolor='#bdbdbd', edgecolor=INK2, hatch='////', lw=0.5))
            ax[2].text(e['start_ms'] / 1000, -0.02, e['kind'], ha='left', va='top', fontsize=7, color=INK2)
        ax[2].set_ylim(-0.16, 1.08); ax[2].set_yticks([]); ax[2].set_ylabel('truth', color=INK2)
        ax[2].set_xlim(0, dur); ax[2].set_xlabel('seconds  (small numbers over the band: bar on the stored grid)', color=INK2)
        ax[2].set_xticks(np.arange(0, dur, 15))
        for a_ in ax:
            for sp in a_.spines.values(): sp.set_visible(False)
            a_.tick_params(colors=INK2, length=0)
        leg = [Patch(facecolor=CLS[k], label=k) for k in ('low', 'groove', 'build', 'peak')]
        leg += [plt.Line2D([], [], marker='v', color=INK, ls='', ms=8, label='entry the lights must hit'),
                plt.Line2D([], [], color=INK2, ls=(0, (3, 3)), lw=1, label='uncertain boundary'),
                Patch(facecolor='#f47230', label='thin band under a section: a second class that is as right')]
        fig.legend(handles=leg, loc='upper right', ncol=7, frameon=False, fontsize=8.5, bbox_to_anchor=(0.985, 0.955))
        fig.suptitle(f"{T['artist']} – {T['title']}    [{T['group']}, confidence {T['confidence']}, {T['grid']['bpm']:.0f} BPM]", x=0.012, ha='left', fontsize=12, color=INK, y=0.985)
        name = f"{T['id']} {T['artist']} - {T['title']}".replace('/', '_')[:80]
        fig.savefig(os.path.join(out, name + '.png'), dpi=110, facecolor='white', bbox_inches='tight'); plt.close(fig)
        print(name)


main()
