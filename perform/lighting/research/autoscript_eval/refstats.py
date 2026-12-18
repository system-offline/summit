"""Rough colour discipline of the reference photos (stdlib only): per image, hue families
(30° sectors + white) with ≥ 5 % of the lit pixels, white share of lit pixels, dark share.
Usage: refstats.py <refs dir> <bmp scratch dir>"""
import os, sys, struct, subprocess, colorsys, statistics as st, collections, json
refs, tmp = sys.argv[1], sys.argv[2]
def bmp(path):
    b = open(path, 'rb').read()
    off, = struct.unpack_from('<I', b, 10); w, h = struct.unpack_from('<ii', b, 18); bpp, = struct.unpack_from('<H', b, 28)
    step = bpp // 8; row = (w * step + 3) & ~3; px = []
    for y in range(abs(h)):
        o = off + y * row
        for x in range(w):
            B, G, R = b[o + x*step], b[o + x*step + 1], b[o + x*step + 2]
            px.append((R, G, B))
    return px
res = collections.defaultdict(list)
for d in sorted(os.listdir(refs)):
    p = os.path.join(refs, d)
    if not os.path.isdir(p): continue
    for f in sorted(os.listdir(p)):
        if not f.lower().endswith(('.jpg', '.jpeg', '.png', '.webp')): continue
        out = os.path.join(tmp, f + '.bmp')
        if not os.path.exists(out):
            subprocess.run(['sips', '-s', 'format', 'bmp', '-Z', '96', os.path.join(p, f), '--out', out], capture_output=True)
        if not os.path.exists(out): continue
        try: px = bmp(out)
        except Exception: continue
        fam = collections.Counter(); lit = dark = white = 0
        for r, g, b in px:
            h, s, v = colorsys.rgb_to_hsv(r/255, g/255, b/255)
            if v < 0.12: dark += 1
            if v < 0.25: continue
            lit += 1
            if s < 0.3: fam[12] += 1; white += 1
            else: fam[int(h*12 + 0.5) % 12] += 1
        if lit < 20: continue
        res[d].append(dict(hues=sum(1 for k, n in fam.items() if n/lit >= 0.05), chroma=sum(1 for k, n in fam.items() if k != 12 and n/lit >= 0.05),
                           white=white/lit, dark=dark/len(px)))
allr = [x for v in res.values() for x in v]
print(f"{'source':32s} {'n':>3s} {'hues/look':>9s} {'chroma':>6s} {'white':>6s} {'dark':>5s}")
for d, v in res.items():
    print(f"{d:32s} {len(v):3d} {st.median(x['hues'] for x in v):9.1f} {st.median(x['chroma'] for x in v):6.1f} {st.median(x['white'] for x in v):6.2f} {st.median(x['dark'] for x in v):5.2f}")
print(f"{'ALL (median per image)':32s} {len(allr):3d} {st.median(x['hues'] for x in allr):9.1f} {st.median(x['chroma'] for x in allr):6.1f} {st.median(x['white'] for x in allr):6.2f} {st.median(x['dark'] for x in allr):5.2f}")
