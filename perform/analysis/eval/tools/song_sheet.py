"""Research tool: the evidence sheet (sheet.py) with the extra rows a verse-chorus song needs. Never run by the app.
  python song_sheet.py FEAT_DIR ID [--zoom BAR0 BAR1]
Adds to sheet.py's rows:
  W  repetition cluster of the vocal stem's spectrum per bar ('-' = no voice): the same letters = the same sung line
  K  'x' = a crash-like hit on beat 1 (the > 6 kHz band on beat 1 is >= 5 dB over the bar's other beats and over the
     bar before), 'o' = a hole: the bar's last beat is >= 9 dB under the bar (a stop / pickup gap)
  F  drum fill: the drum stem's last two beats differ from the bar's first two more than usual (digit, 9 = most)
  phase: on which beat of the stored bar the big steps of level / bass / drums fall (beat 1 should win)
  rep:   stripes of the self-similarity (chroma + timbre): bars a-b return at c-d (>= 6 bars, mean similarity)
"""
import sys, json, numpy as np
sys.path.insert(0, __file__.rsplit('/', 1)[0])
import sheet as S


def extra(fd, tid):
    F = np.load(f'{fd}/{tid}.npz'); n = len(F['beats']); st = S.bars_of(F); nb = len(st)
    has = 'vocals' in F
    db = lambda v: 10 * np.log10(np.maximum(v, 1e-12))
    # phase of the big steps
    ph = np.zeros(4); bib = F['bib']
    for v in (F['full'], F['bass'] if has else F['bands'][:, 0], F['drums'] if has else F['flux'] ** 2):
        d = db(v); d = np.maximum(d, np.percentile(d, 99) - 36)
        for k in range(4, n - 4):
            stp = d[k:k + 4].mean() - d[k - 4:k].mean()
            # the step is sharpest on its own beat: count it once, where the one-beat difference is largest
            if stp >= 5 and d[k] - d[k - 1] >= 3 and d[k] - d[k - 1] >= max(d[k + 1] - d[k], d[k - 1] - d[k - 2]):
                ph[bib[k] - 1] += 1
    tail = ['phase (big steps up on beat 1/2/3/4): ' + ' '.join(str(int(x)) for x in ph)]
    rows = []
    if has:
        vd = S.digits(S.bar_agg(F['vocals'], st, n), 24)
        w = S.cluster(S.barvec(F, st, 'vmel', n), 0.45)
        rows.append(('W ', ''.join(c if d not in '.012' else '-' for c, d in zip(w, vd))))
    hi = db(F['bands'][:, 4]); full = db(F['full']); k = []
    for j in range(nb):
        a = st[j]; e = st[j + 1] if j + 1 < nb else n
        c = ' '
        if e - a >= 3:
            prev = hi[max(0, a - 4):a].mean() if a > 0 else hi[a] - 20
            if hi[a] - hi[a + 1:e].mean() >= 5 and hi[a] - prev >= 5: c = 'x'
            if full[e - 1] - full[a:e - 1].mean() <= -9: c = 'o'
        k.append(c)
    rows.append(('K ', ''.join(k)))
    if has:
        d = db(F['drums']); d = np.maximum(d, np.percentile(d, 99) - 30); f = np.zeros(nb)
        for j in range(nb):
            a = st[j]; e = st[j + 1] if j + 1 < nb else n
            if e - a == 4: f[j] = abs(d[a + 2:e].mean() - d[a:a + 2].mean())
        base = np.median(f) + 1e-6
        rows.append(('F ', ''.join(str(int(np.clip((x - base) * 1.5, 0, 9))) if x > base else '0' for x in f)))
    # repetition stripes
    X = np.hstack([S.barvec(F, st, 'chroma', n), 0.7 * S.barvec(F, st, 'mel', n)])
    X = (X - X.mean(0)) / (X.std(0) + 1e-6); Xn = X / (np.linalg.norm(X, axis=1, keepdims=True) + 1e-9); Sm = Xn @ Xn.T
    thr = np.percentile(Sm[np.triu_indices(nb, 4)], 88); out = []
    for lag in range(4, nb - 6):
        dg = np.array([Sm[i, i + lag] for i in range(nb - lag)])
        sm = np.convolve(dg, np.ones(4) / 4, mode='same'); i = 0
        while i < len(sm):
            if sm[i] > thr:
                j = i
                while j + 1 < len(sm) and sm[j + 1] > thr: j += 1
                if j - i + 1 >= 6: out.append((i, j + 1, i + lag, j + 1 + lag, float(dg[i:j + 1].mean())))
                i = j + 1
            else: i += 1
    out.sort(key=lambda r: (-(r[1] - r[0]) * r[4]))
    tail.append('rep: ' + '  '.join(f'{a}-{b}~{c}-{d}({s:.2f})' for a, b, c, d, s in sorted(out[:28])))
    if has:
        # vocal entries / exits: runs of >= 2 bars without / with a voice
        act = np.array([c not in '.012' for c in vd]); ev = []
        for j in range(1, nb):
            if act[j] and not act[max(0, j - 2):j].any(): ev.append(f'{j}:V in')
            if not act[j] and act[j - 1] and not act[j:j + 2].any(): ev.append(f'{j}:V out')
        tail.append('vocal: ' + '  '.join(ev))
    return rows, nb, tail


if __name__ == '__main__':
    fd, tid = sys.argv[1], sys.argv[2]
    if '--zoom' in sys.argv:
        i = sys.argv.index('--zoom'); S.sheet(fd, tid, (int(sys.argv[i + 1]), int(sys.argv[i + 2])))
    else:
        # sheet.py's rows, regrouped: 48 bars a line, a space every 8 bars, the extra rows under them
        import io, contextlib
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf): S.sheet(fd, tid)
        base = {}; head = []; foot = []
        for line in buf.getvalue().splitlines():
            if line.startswith('##'): head.append(line)
            elif line.startswith('edges'): foot.append(line)
            elif line[:2] in ('L ', 'B ', 'D ', 'V ', 'H ', 'N ', 'R ', 'C '): base[line[:2]] = base.get(line[:2], '') + line[2:]
        rows, nb, tail = extra(fd, tid)
        allrows = [(k, base[k]) for k in ('L ', 'B ', 'D ', 'V ', 'H ', 'N ', 'R ') if k in base] + rows + ([('C ', base['C '])] if base.get('C ', '').strip() else [])
        print('\n'.join(head)); Wd = 48
        grp = lambda r: ' '.join(r[i:i + 8] for i in range(0, len(r), 8))
        for a in range(0, nb, Wd):
            print('  ' + ' '.join(f'{j:<8d}' for j in range(a, min(a + Wd, nb), 8)))
            for k, r in allrows: print(k + grp(r[a:a + Wd]))
        print('\n'.join(foot + tail))
