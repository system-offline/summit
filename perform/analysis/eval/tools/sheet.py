"""Research tool: a compact per-bar "evidence sheet" (text) for hand-labelling; `--zoom A B` prints per-beat rows.
  python sheet.py FEAT_DIR ID [--zoom BAR0 BAR1]
Rows (one char per bar; digits = 3 dB steps below the track's own max of that row, 9 = loudest, '.' = silent):
  L mix loudness  B bass (stem, else <150 Hz)  D drums stem (else flux)  V vocal stem  H >6 kHz
  N novelty of the mix (bar features, 4-bar checkerboard)  R repetition cluster of mix chroma+timbre
  W repetition cluster of the vocal stem's spectrum ('-' = no vocal)  C user's cues (hints only)
"""
import sys, json, numpy as np

def digits(p, floor=27.0, step=3.0):
    db = 10 * np.log10(np.maximum(p, 1e-12)); db -= np.percentile(db, 99)
    return ''.join('.' if d < -floor - 3 else str(int(np.clip(9 + d / step + 0.5, 0, 9))) for d in db)

def bars_of(F):
    b = np.where(F['bib'] == 1)[0]
    return b

def bar_agg(v, starts, n):
    ends = list(starts[1:]) + [n]
    return np.array([v[a:e].mean(axis=0) if e > a else v[min(a, n - 1)] for a, e in zip(starts, ends)])

def cluster(X, thr):
    """greedy leader clustering on cosine similarity -> letters"""
    X = (X - X.mean(0)) / (X.std(0) + 1e-6)
    Xn = X / (np.linalg.norm(X, axis=1, keepdims=True) + 1e-9); cents = []; lab = []
    for v in Xn:
        if cents:
            s = [float(v @ (c / (np.linalg.norm(c) + 1e-9))) for c in cents]; k = int(np.argmax(s))
            if s[k] >= thr: cents[k] = cents[k] + v; lab.append(k); continue
        cents.append(v.copy()); lab.append(len(cents) - 1)
    al = 'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ'
    return ''.join(al[k % len(al)] for k in lab)

def barvec(F, starts, key, n):
    """per-bar vector: the 4 beats' vectors concatenated (keeps the progression inside the bar)"""
    v = np.log1p(F[key] / (np.median(F[key][F[key] > 0]) + 1e-12)); out = []
    for s in starts:
        seg = [v[min(s + k, n - 1)] for k in range(4)]; out.append(np.concatenate(seg))
    return np.array(out)

def novelty(X, k=4):
    Xn = X / (np.linalg.norm(X, axis=1, keepdims=True) + 1e-9); S = Xn @ Xn.T; n = len(X); out = np.zeros(n)
    for i in range(n):
        a, b = max(0, i - k), min(n, i + k)
        if i - a < 1 or b - i < 1: continue
        out[i] = (S[a:i, a:i].mean() + S[i:b, i:b].mean()) / 2 - S[a:i, i:b].mean()
    return out

def sheet(fd, tid, zoom=None):
    F = np.load(f'{fd}/{tid}.npz'); M = json.load(open(f'{fd}/{tid}.json')); n = len(F['beats'])
    st = bars_of(F); nb = len(st); bt = F['beats']
    has = 'vocals' in F
    low = F['bass'] if has else F['bands'][:, 0]
    if zoom:
        a, b = zoom
        print('bar beat   time    L  B  D  V  H')
        for j in range(a, min(b, nb)):
            for k in range(st[j], st[j + 1] if j + 1 < nb else n):
                d = lambda v: 10 * np.log10(max(v[k], 1e-12) / np.percentile(v, 99))
                print(f'{j:3d} {k - st[j] + 1}  {bt[k]:8.3f} {d(F["full"]):5.0f} {d(low):5.0f} {d(F["drums"]) if has else 0:5.0f} {d(F["vocals"]) if has else 0:5.0f} {d(F["bands"][:, 4]):5.0f}')
        return
    g = M['grid']
    print(f"## {tid} {M['artist']} - {M['title']} [{M['genre']}] {M['duration_ms'] / 1000:.1f}s  grid {g['source']} {g['bpm']:.2f} bpm first {g['first_downbeat_ms']:.0f} ms{' DYNAMIC' if g['dynamic'] else ''} (imported bpm {g['imported_bpm']}) bars {nb} bar0 at {bt[st[0]]:.2f}s {'stems' if has else 'NO STEMS'}")
    ruler = ''.join(str((j // 10) % 10) if j % 10 == 0 else ('|' if j % 8 == 0 else ' ') for j in range(nb))
    rows = [('  ', ruler), ('L ', digits(bar_agg(F['full'], st, n), 27, 2.0)), ('B ', digits(bar_agg(low, st, n)))]
    rows.append(('D ', digits(bar_agg(F['drums'] if has else F['flux'] ** 2, st, n))))
    if has:
        vb = bar_agg(F['vocals'], st, n); vd = digits(vb, 24); rows.append(('V ', vd))
    rows.append(('H ', digits(bar_agg(F['bands'][:, 4], st, n))))
    X = np.hstack([barvec(F, st, 'chroma', n), 0.7 * barvec(F, st, 'mel', n)])
    nv = novelty(X); rows.append(('N ', ''.join(str(int(np.clip(9 * v / (nv.max() + 1e-9), 0, 9))) for v in nv)))
    rows.append(('R ', cluster(X, 0.45)))
    if has:
        w = cluster(barvec(F, st, 'vmel', n), 0.45); rows.append(('W ', ''.join(c if d not in '.012' else '-' for c, d in zip(w, vd))))
    c = [' '] * nb
    for q in M['cues']:
        j = int(np.argmin(np.abs(bt[st] - q['ms'] / 1000))); c[j] = q['slot'] if abs(bt[st[j]] - q['ms'] / 1000) < 0.25 else q['slot'].lower() if q['slot'] != 'm' else '*'
    rows.append(('C ', ''.join(c)))
    # edges: bars where a row steps by >= 6 dB (2 bars after vs 2 bars before), strongest bar of each run
    def edges(v, name, thr=6.0):
        db = 10 * np.log10(np.maximum(bar_agg(v, st, n), 1e-12)); db = np.maximum(db, np.percentile(db, 99) - 36)
        d = np.zeros(nb)
        for j in range(1, nb - 1): d[j] = db[j:j + 2].mean() - db[max(0, j - 2):j].mean()
        out = {}
        for j in range(1, nb - 1):
            if abs(d[j]) >= thr and abs(d[j]) >= abs(d[j - 1]) and abs(d[j]) >= abs(d[j + 1]): out[j] = name + ('+' if d[j] > 0 else '-')
        return out
    E = {}
    for v, name in ((F['full'], 'L'), (low, 'B')) + (((F['drums'], 'D'), (F['vocals'], 'V')) if has else ()):
        for j, t in edges(v, name).items(): E.setdefault(j, []).append(t)
    W = 64
    for a in range(0, nb, W):
        print('  ' + ''.join(f'{j:<8d}' for j in range(a, min(a + W, nb), 8)))
        for k, r in rows[1:]:
            if k.strip() == 'W': continue
            print(k + r[a:a + W])
    print('edges: ' + '  '.join(f"{j}:{''.join(t)}" for j, t in sorted(E.items())))

if __name__ == '__main__':
    z = None
    if '--zoom' in sys.argv:
        i = sys.argv.index('--zoom'); z = (int(sys.argv[i + 1]), int(sys.argv[i + 2]))
    sheet(sys.argv[1], sys.argv[2], z)
