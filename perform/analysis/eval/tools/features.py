"""Research tool (not run time): per-beat evidence for hand-labelling sections.
Reads audio READ-ONLY through ffmpeg pipes; stems from a scratch stems cache; grid + cues from a scratch DB copy.
  python features.py CORE_DB_COPY STEMS_CACHE RB_JSONL OUT_DIR ID...
Writes OUT_DIR/<id>.npz (per-beat features) and OUT_DIR/<id>.json (meta: grid, bars, cues).
"""
import sys, os, json, sqlite3, struct, subprocess, glob
import numpy as np

SR = 22050; N = 2048; HOP = 512

def decode(path, sr=SR):
    p = subprocess.run(['ffmpeg', '-v', 'error', '-i', path, '-map', '0:a:0', '-ac', '1', '-ar', str(sr), '-f', 'f32le', '-'],
                       stdout=subprocess.PIPE, check=True)
    return np.frombuffer(p.stdout, dtype=np.float32)

def stft_pow(x):
    n = 1 + (len(x) - N) // HOP if len(x) >= N else 0
    w = np.hanning(N).astype(np.float32)
    idx = np.arange(N)[None, :] + HOP * np.arange(n)[:, None]
    return (np.abs(np.fft.rfft(x[idx] * w, axis=1)) ** 2).astype(np.float32)

def mel_fb(nb=24, fmin=40, fmax=10000):
    f = np.fft.rfftfreq(N, 1 / SR)
    mel = lambda h: 2595 * np.log10(1 + h / 700); inv = lambda m: 700 * (10 ** (m / 2595) - 1)
    pts = inv(np.linspace(mel(fmin), mel(fmax), nb + 2))
    fb = np.zeros((nb, len(f)), np.float32)
    for i in range(nb):
        a, b, c = pts[i:i + 3]
        fb[i] = np.clip(np.minimum((f - a) / (b - a), (c - f) / (c - b)), 0, None)
    return fb

def chroma_fb():
    f = np.fft.rfftfreq(N, 1 / SR); fb = np.zeros((12, len(f)), np.float32)
    ok = (f > 60) & (f < 4000)
    pc = np.round(12 * np.log2(np.maximum(f, 1) / 440.0) + 69).astype(int) % 12
    for k in np.where(ok)[0]: fb[pc[k], k] = 1
    return fb

def grid_beats(bpm, first_ms, markers, dur):
    """-> (beat times s, beat_in_bar 1..4)."""
    if not markers:
        per = 60.0 / bpm; t0 = first_ms / 1000.0
        k0 = -int(np.floor(t0 / per + 1e-6))
        k = np.arange(k0, int((dur - t0) / per) + 1)
        return t0 + k * per, (k % 4) + 1
    ms = [struct.unpack('<dfBBH', markers[i:i + 16]) for i in range(0, len(markers), 16)]
    T = []; B = []
    for i, (pos, b, bib, fl, _) in enumerate(ms):
        per = 60.0 / b; t = pos / 1000.0; end = ms[i + 1][0] / 1000.0 if i + 1 < len(ms) else dur
        if i == 0:
            k = int(np.floor(t / per + 1e-6))
            for j in range(k, 0, -1): T.append(t - j * per); B.append((bib - 1 - j) % 4 + 1)
        j = 0
        while t + j * per < end - per * 0.5 or (j == 0):
            T.append(t + j * per); B.append((bib - 1 + j) % 4 + 1); j += 1
            if t + j * per >= end - per * 0.5: break
    return np.array(T), np.array(B)

def per_beat(frames_t, vals, beats):
    edges = np.concatenate([beats, [beats[-1] + (beats[-1] - beats[-2])]])
    idx = np.searchsorted(frames_t, edges)
    out = np.zeros((len(beats),) + vals.shape[1:], np.float32)
    for i in range(len(beats)):
        a, b = idx[i], max(idx[i + 1], idx[i] + 1)
        if a < len(vals): out[i] = vals[a:b].mean(axis=0)
    return out

def main():
    dbp, stems, rbp, out = sys.argv[1:5]; ids = [int(x) for x in sys.argv[5:]]
    db = sqlite3.connect(dbp)
    rb = {}
    if os.path.exists(rbp):
        for l in open(rbp):
            j = json.loads(l); rb[j['path']] = j
    stem_by_path = {}
    for m in glob.glob(os.path.join(stems, '*/meta.json')):
        stem_by_path[json.load(open(m))['path']] = os.path.dirname(m)
    over = json.load(open(os.path.join(out, 'grid_overrides.json'))) if os.path.exists(os.path.join(out, 'grid_overrides.json')) else {}
    mel = mel_fb(); chf = chroma_fb(); f = np.fft.rfftfreq(N, 1 / SR)
    for tid in ids:
        uid, title, artist, genre, path = db.execute("select t.uid,t.title,t.artist,t.genre,f.path from tracks t join files f on f.id=t.file_id where t.id=?", (tid,)).fetchone()
        g = db.execute("select bpm,first_beat_ms,markers,static_bpm,static_first_beat_ms from beatgrids where track_id=? and source in ('user','analyzed') order by source='user' desc", (tid,)).fetchone()
        imp = db.execute("select bpm from beatgrids where track_id=? and source='imported'", (tid,)).fetchone()
        x = decode(path); dur = len(x) / SR
        bpm, first, markers = g[0], g[1], g[2]
        src = 'analyzed'
        if str(tid) in over:
            bpm, first, markers, src = over[str(tid)]['bpm'], over[str(tid)]['first_downbeat_ms'], None, 'truth-override'
        beats, bib = grid_beats(bpm, first, markers, dur)
        keep = (beats >= -0.05) & (beats < dur - 0.05); beats, bib = np.maximum(beats[keep], 0.0), bib[keep]
        P = stft_pow(x); ft = (np.arange(len(P)) * HOP + N / 2) / SR
        bands = [(0, 150), (150, 500), (500, 2000), (2000, 6000), (6000, 11025)]
        bp = np.stack([P[:, (f >= a) & (f < b)].sum(1) for a, b in bands], 1)
        full = P.sum(1, keepdims=True)
        lm = np.log1p(1e3 * (P @ mel.T)); flux = np.clip(np.diff(lm, axis=0, prepend=lm[:1]), 0, None).sum(1, keepdims=True)
        ch = P @ chf.T
        feat = dict(beats=beats, bib=bib, full=per_beat(ft, full, beats)[:, 0], bands=per_beat(ft, bp, beats),
                    mel=per_beat(ft, P @ mel.T, beats), chroma=per_beat(ft, ch, beats), flux=per_beat(ft, flux, beats)[:, 0])
        sd = stem_by_path.get(path)
        if sd:
            for s in ('vocals', 'drums', 'bass'):
                y = decode(os.path.join(sd, s + '.flac'))
                Ps = stft_pow(y); fts = (np.arange(len(Ps)) * HOP + N / 2) / SR
                feat[s] = per_beat(fts, Ps.sum(1, keepdims=True), beats)[:, 0]
                if s == 'vocals':
                    feat['vmel'] = per_beat(fts, Ps @ mel.T, beats)
        cues = []
        if path in rb:
            cues = [dict(slot=('ABCDEFGH'[c['num']] if c['num'] >= 0 else 'm'), ms=c['start'] * 1000, name=c['name']) for c in rb[path]['cues']]
        dbc = db.execute("select kind,slot,start_ms,name,source from cues where track_id=? and source in ('user','imported')", (tid,)).fetchall()
        for k, sl, ms_, nm, so in dbc:
            cues.append(dict(slot=('ABCDEFGH'[sl] if sl is not None else k[0]), ms=ms_, name=nm or '', src=so))
        np.savez_compressed(os.path.join(out, f'{tid}.npz'), **feat)
        json.dump(dict(id=tid, uid=uid, title=title, artist=artist, genre=genre, path=path, duration_ms=dur * 1000,
                       grid=dict(source=src, bpm=bpm, first_downbeat_ms=first, dynamic=bool(markers), imported_bpm=imp[0] if imp else None, analysed_bpm=g[0], analysed_first_ms=g[1]),
                       stems=bool(sd), cues=cues), open(os.path.join(out, f'{tid}.json'), 'w'), indent=1)
        print(tid, title, round(dur, 1), len(beats), 'beats', 'stems' if sd else 'NO STEMS', flush=True)
main()
