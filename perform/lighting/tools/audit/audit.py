#!/usr/bin/env python3
"""Lighting audit: render a song's generated show to stills, clips and metrics.

  audit.py song <audio> [--bpm 138] [--offset-ms 0] [--params P.json] [--out DIR] [--no-clips]
  audit.py song --uid <track uid>  ...            (path + bpm read-only from the library DB)
  audit.py batch [--list songs.tsv] [--out DIR] [--no-clips] [--jobs 3]

Per song, DIR/<slug>/ gets: colorscript.png (whole song, one row per fixture), contact.png (stage frames
half a beat apart per key section), clip_*.mp4 (with audio, for humans), metrics.json, report.md, and the
raw strip (strip.rgb + meta.json + show.json from the `song_strip` example).
Stdlib only; ffmpeg converts PPM -> PNG and encodes the clips.
"""
import argparse, colorsys, json, math, os, re, sqlite3, subprocess, sys
from concurrent.futures import ProcessPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
PERFORM = os.path.normpath(os.path.join(HERE, "..", "..", ".."))
FFMPEG = "/opt/homebrew/bin/ffmpeg" if os.path.exists("/opt/homebrew/bin/ffmpeg") else "ffmpeg"
DB = os.path.expanduser("~/summit/data/summit-core.db")
VENUE = os.path.expanduser("~/summit/data/lighting/venues/MAIN__pixel_bars_.json")
MUSIC = "/Users/wlauer/Music/Music/Media.localized/Music/"
DEFAULT_SONGS = [
    ("Fine Day Anthem", MUSIC + "Skrillex, Boys Noize & Opus III/Unknown Album/Fine Day Anthem (Clean Extended) (Variant 1).mp3", 138),
    ("Still Here", MUSIC + "Skrillex, Porter Robinson, Bibi Bourelly/Quest For Fire/15 Still Here (with the ones that I came with) (with the ones that I came with).aiff", 130),
    ("Jump N Shout", MUSIC + "Basement Jaxx/Jump N' Shout (Gorgon City Remix)/01 Jump N' Shout (Gorgon City Extended Mix).aiff", 132),
    ("Around the World", MUSIC + "Daft Punk/Unknown Album/Around the World (Westend Edit).wav", 128),
    ("Eyes Cut Deeper", MUSIC + "Inez, Subtronics/Eyes Cut Deeper (Remixes)/06 Eyes Cut Deeper (Remixes) (VIRX Remix).mp3", 145),
]

LIT, DARK = 40, 20          # max channel (0..255, colour x intensity) for "lit" / "dark"
HUE_NAMES = ["red", "orange", "yellow", "lime", "green", "spring", "cyan", "azure", "blue", "violet", "magenta", "rose"]
KIND_COL = {"intro": (70, 70, 90), "verse": (60, 110, 160), "chorus": (60, 150, 130), "build": (210, 150, 40),
            "drop": (220, 50, 70), "break": (110, 80, 170), "bridge": (110, 110, 60), "outro": (70, 70, 90), "other": (90, 90, 90)}
ABBR = {"intro": "I", "verse": "V", "chorus": "C", "build": "BU", "drop": "D", "break": "BR", "bridge": "BG", "outro": "O", "other": "X"}
LIFT = [int(round(255 * (i / 255) ** 0.68)) for i in range(256)]   # display gamma lift (dim levels stay visible)

# ---------------------------------------------------------------- tiny raster + 5x7 font
_F = {
 'A': "01110 10001 10001 11111 10001 10001 10001", 'B': "11110 10001 10001 11110 10001 10001 11110",
 'C': "01110 10001 10000 10000 10000 10001 01110", 'D': "11110 10001 10001 10001 10001 10001 11110",
 'E': "11111 10000 10000 11110 10000 10000 11111", 'F': "11111 10000 10000 11110 10000 10000 10000",
 'G': "01110 10001 10000 10111 10001 10001 01111", 'H': "10001 10001 10001 11111 10001 10001 10001",
 'I': "01110 00100 00100 00100 00100 00100 01110", 'J': "00111 00010 00010 00010 00010 10010 01100",
 'K': "10001 10010 10100 11000 10100 10010 10001", 'L': "10000 10000 10000 10000 10000 10000 11111",
 'M': "10001 11011 10101 10101 10001 10001 10001", 'N': "10001 10001 11001 10101 10011 10001 10001",
 'O': "01110 10001 10001 10001 10001 10001 01110", 'P': "11110 10001 10001 11110 10000 10000 10000",
 'Q': "01110 10001 10001 10001 10101 10010 01101", 'R': "11110 10001 10001 11110 10100 10010 10001",
 'S': "01111 10000 10000 01110 00001 00001 11110", 'T': "11111 00100 00100 00100 00100 00100 00100",
 'U': "10001 10001 10001 10001 10001 10001 01110", 'V': "10001 10001 10001 10001 10001 01010 00100",
 'W': "10001 10001 10001 10101 10101 10101 01010", 'X': "10001 10001 01010 00100 01010 10001 10001",
 'Y': "10001 10001 01010 00100 00100 00100 00100", 'Z': "11111 00001 00010 00100 01000 10000 11111",
 '0': "01110 10001 10011 10101 11001 10001 01110", '1': "00100 01100 00100 00100 00100 00100 01110",
 '2': "01110 10001 00001 00010 00100 01000 11111", '3': "11111 00010 00100 00010 00001 10001 01110",
 '4': "00010 00110 01010 10010 11111 00010 00010", '5': "11111 10000 11110 00001 00001 10001 01110",
 '6': "00110 01000 10000 11110 10001 10001 01110", '7': "11111 00001 00010 00100 01000 01000 01000",
 '8': "01110 10001 10001 01110 10001 10001 01110", '9': "01110 10001 10001 01111 00001 00010 01100",
 ' ': "00000 00000 00000 00000 00000 00000 00000", ':': "00000 01100 01100 00000 01100 01100 00000",
 '.': "00000 00000 00000 00000 00000 01100 01100", '-': "00000 00000 00000 11111 00000 00000 00000",
 '>': "01000 00100 00010 00001 00010 00100 01000", '/': "00001 00010 00010 00100 01000 01000 10000",
 '(': "00010 00100 01000 01000 01000 00100 00010", ')': "01000 00100 00010 00010 00010 00100 01000",
 '%': "11000 11001 00010 00100 01000 10011 00011", '+': "00000 00100 00100 11111 00100 00100 00000",
 '=': "00000 00000 11111 00000 11111 00000 00000", '#': "01010 01010 11111 01010 11111 01010 01010",
 ',': "00000 00000 00000 00000 01100 00100 01000", "'": "00100 00100 01000 00000 00000 00000 00000",
 '_': "00000 00000 00000 00000 00000 00000 11111", '&': "01100 10010 10100 01000 10101 10010 01101",
 '?': "01110 10001 00001 00010 00100 00000 00100", 'x': "00000 00000 10001 01010 00100 01010 10001",
}
FONT = {k: [int(r, 2) for r in v.split()] for k, v in _F.items()}


class Img:
    def __init__(self, w, h, bg=(8, 8, 10)):
        self.w, self.h = w, h
        self.buf = bytearray(bytes(bg) * (w * h))

    def rect(self, x, y, w, h, c):
        x0, y0, x1, y1 = max(0, x), max(0, y), min(self.w, x + w), min(self.h, y + h)
        if x1 <= x0 or y1 <= y0:
            return
        row = bytes(c) * (x1 - x0)
        for yy in range(y0, y1):
            o = (yy * self.w + x0) * 3
            self.buf[o:o + len(row)] = row

    def text(self, x, y, s, c=(220, 220, 225), sc=2):
        for ch in s:
            g = FONT.get(ch if ch == 'x' else ch.upper(), FONT['?'])
            for r, bits in enumerate(g):
                for b in range(5):
                    if bits & (16 >> b):
                        self.rect(x + b * sc, y + r * sc, sc, sc, c)
            x += 6 * sc
        return x

    def blit(self, other, x, y):
        for yy in range(other.h):
            if 0 <= y + yy < self.h:
                o = ((y + yy) * self.w + x) * 3
                self.buf[o:o + other.w * 3] = other.buf[yy * other.w * 3:(yy + 1) * other.w * 3]

    def save_png(self, path):
        ppm = path + ".ppm"
        with open(ppm, "wb") as f:
            f.write(b"P6 %d %d 255\n" % (self.w, self.h))
            f.write(self.buf)
        subprocess.run([FFMPEG, "-y", "-loglevel", "error", "-i", ppm, path], check=True)
        os.remove(ppm)


def text_w(s, sc=2):
    return len(s) * 6 * sc


def mmss(t):
    return "%d:%02d" % (int(t) // 60, int(t) % 60)


# ---------------------------------------------------------------- data
class Song:
    def __init__(self, d, name=None):
        self.dir = d
        self.name = name or os.path.basename(d)
        self.meta = json.load(open(os.path.join(d, "meta.json")))
        self.fps = self.meta["fps"]
        self.n = self.meta["samples"]
        self.fx = self.meta["fixtures"]
        self.rgb = open(os.path.join(d, "strip.rgb"), "rb").read()
        self.sections = self.meta["sections"]
        self.bpm = self.meta["bpm"]
        self.beat = 60.0 / self.bpm
        self.off = self.meta["beat_offset_s"]
        wed = sorted([i for i, f in enumerate(self.fx) if f["kind"] != "bar"], key=lambda i: self.fx[i]["x"])
        bars = sorted([i for i, f in enumerate(self.fx) if f["kind"] == "bar"], key=lambda i: self.fx[i]["x"])
        self.wedges, self.bars = wed, bars
        self.order = wed + bars                      # display order: wedges L->R, then bars L->R
        self.outer = [wed[0], wed[-1]] if len(wed) >= 2 else []
        # label sections: DROP 1, DROP 2 ...
        cnt = {}
        for s in self.sections:
            cnt[s["kind"]] = cnt.get(s["kind"], 0) + 1
            s["label"] = "%s %d" % (s["kind"].upper(), cnt[s["kind"]])

    def px(self, f, k):
        o = (f * self.n + k) * 3
        return self.rgb[o], self.rgb[o + 1], self.rgb[o + 2]

    def frame(self, t):
        k = min(self.n - 1, max(0, int(round(t * self.fps))))
        return [self.px(f, k) for f in range(len(self.fx))]

    def peak(self, t, dur):
        """Per fixture, its brightest sample in [t, t + dur): short flashes and chase steps stay visible."""
        k0 = min(self.n - 1, max(0, int(round(t * self.fps))))
        k1 = min(self.n, max(k0 + 1, int(round((t + dur) * self.fps))))
        return [max((self.px(f, k) for k in range(k0, k1)), key=sum) for f in range(len(self.fx))]

    def k(self, t):
        return min(self.n, max(0, int(round(t * self.fps))))

    def snap_beat(self, t):
        return self.off + round((t - self.off) / self.beat) * self.beat


def hue_bin(c):
    """None if dark/unlit, 'w' if white-ish, else 0..11 (30 deg bins centred on red)."""
    m = max(c)
    if m < LIT:
        return None
    h, s, v = colorsys.rgb_to_hsv(c[0] / 255, c[1] / 255, c[2] / 255)
    if s < 0.25:
        return "w"
    return int(((h * 360 + 15) % 360) // 30)


# ---------------------------------------------------------------- stage drawing
class Stage:
    """Precomputed weight masks for a W x H stage drawing (wedge cones from the floor, hanging bars)."""

    def __init__(self, song, W, H):
        self.W, self.H = W, H
        xs = [f["x"] for f in song.fx]
        lo, hi = min(xs), max(xs)
        span = max(hi - lo, 1e-6)
        bg = Img(W, H)
        bg.rect(int(W * .06), int(H * .13), int(W * .88), max(1, H // 70), (28, 28, 34))   # truss
        bg.rect(int(W * .06), int(H * .83), int(W * .88), max(1, H // 120), (24, 24, 30))  # floor
        self.bg = bytes(bg.buf)
        self.masks, self.cores = [], []
        for i, f in enumerate(song.fx):
            cx = int(W * .09 + (f["x"] - lo) / span * W * .82)
            m, core = {}, []
            if f["kind"] == "bar":
                y0, y1 = int(H * .16), int(H * .69)
                hw = max(2, W // 40)
                for y in range(y0 - 2, y1 + 2):
                    for dx in range(-hw, hw + 1):
                        w = (max(0.0, 1 - abs(dx) / (hw + 1)) ** 2) * 0.28
                        if w > 0.01 and 0 <= cx + dx < W:
                            m[(y * W + cx + dx) * 3] = w
                bw = max(1, W // 240)
                seg = max(3, (y1 - y0) // 16)
                for y in range(y0, y1):
                    if (y - y0) % seg < seg * 0.75:
                        for x in range(cx - bw, cx + bw + 1):
                            core.append((y * W + x) * 3)
            else:
                yf, yt = int(H * .81), int(H * .26)
                for y in range(yt, yf):
                    t = (yf - y) / (yf - yt)
                    hw = W * (0.012 + t * 0.053)
                    att = ((1 - t * 0.72) ** 1.4) * 0.95
                    for x in range(int(cx - hw), int(cx + hw) + 1):
                        if 0 <= x < W:
                            e = 1 - ((x - cx) / max(hw, 1)) ** 2
                            if e > 0:
                                m[(y * W + x) * 3] = m.get((y * W + x) * 3, 0) + att * e
                hw = max(2, W // 80)
                for y in range(int(H * .80), int(H * .835)):
                    for x in range(cx - hw, cx + hw + 1):
                        core.append((y * W + x) * 3)
            self.masks.append([(o, int(w * 256)) for o, w in m.items() if w > 0.004])
            self.cores.append(core)

    def render(self, cols):
        buf = bytearray(self.bg)
        for i, c in enumerate(cols):
            r, g, b = LIFT[c[0]], LIFT[c[1]], LIFT[c[2]]
            if r + g + b > 6:
                for o, w in self.masks[i]:
                    buf[o] = min(255, buf[o] + (r * w >> 8))
                    buf[o + 1] = min(255, buf[o + 1] + (g * w >> 8))
                    buf[o + 2] = min(255, buf[o + 2] + (b * w >> 8))
        for i, c in enumerate(cols):
            col = bytes((max(22, LIFT[c[0]]), max(22, LIFT[c[1]]), max(26, LIFT[c[2]])))
            for o in self.cores[i]:
                buf[o:o + 3] = col
        img = Img(self.W, self.H)
        img.buf = buf
        return img


# ---------------------------------------------------------------- artifacts
def colorscript(song, path):
    dur = song.n / song.fps
    PW = int(min(2400, max(1200, dur * 6)))
    LM, TOP, RH, GAP = 64, 64, 18, 8
    rows = song.order
    plot_h = len(song.wedges) * RH + GAP + len(song.bars) * RH
    LV = 50  # rig level plot
    H = TOP + plot_h + 12 + LV + 40
    img = Img(LM + PW + 16, H, (14, 14, 18))
    title = "%s  %.0f BPM  %s" % (song.name, song.bpm, mmss(dur))
    img.text(LM, 6, title, (235, 235, 240), 2)
    nfx = len(song.fx)
    # per column mean colour per fixture + rig mean/peak level
    lvl_mean, lvl_peak = [], []
    ys = {}
    y = TOP
    for j, f in enumerate(rows):
        if j == len(song.wedges):
            y += GAP
        ys[f] = y
        y += RH
    for j, f in enumerate(rows):
        lab = ("W%d" % (j + 1)) if j < len(song.wedges) else ("B%d" % (j - len(song.wedges) + 1))
        img.text(8, ys[f] + 2, lab, (160, 160, 170), 2)
    for x in range(PW):
        k0 = int(x * song.n / PW)
        k1 = max(k0 + 1, int((x + 1) * song.n / PW))
        cnt = k1 - k0
        tot = [0.0] * cnt
        for f in rows:
            sr = sg = sb = 0
            for k in range(k0, k1):
                r, g, b = song.px(f, k)
                sr += r; sg += g; sb += b
                tot[k - k0] += max(r, g, b) / 255 / nfx
            img.rect(LM + x, ys[f], 1, RH - 2, (LIFT[sr // cnt], LIFT[sg // cnt], LIFT[sb // cnt]))
        lvl_mean.append(sum(tot) / cnt)
        lvl_peak.append(max(tot))
    ly = TOP + plot_h + 12
    img.rect(LM, ly, PW, LV, (22, 22, 28))
    img.text(4, ly + 4, "LVL", (160, 160, 170), 2)
    for x in range(PW):
        hp = int(lvl_peak[x] * LV); hm = int(lvl_mean[x] * LV)
        img.rect(LM + x, ly + LV - hp, 1, hp, (90, 90, 110))
        img.rect(LM + x, ly + LV - hm, 1, hm, (220, 220, 230))
    # sections band + boundaries
    for s in song.sections:
        x0 = LM + int(s["start"] / dur * PW)
        x1 = LM + int(min(s["end"], dur) / dur * PW)
        img.rect(x0, 30, x1 - x0, 26, KIND_COL.get(s["kind"], (90, 90, 90)))
        img.rect(x0, 30, 2, TOP - 30 + plot_h + 12 + LV, (240, 240, 245))
        lab = s["label"]
        if text_w(lab) > x1 - x0 - 6:
            lab = ABBR.get(s["kind"], "X") + lab.split()[-1]
        if text_w(lab) <= x1 - x0 - 4:
            img.text(x0 + 4, 36, lab, (255, 255, 255), 2)
    # time ticks
    for t in range(0, int(dur) + 1, 30):
        x = LM + int(t / dur * PW)
        img.rect(x, H - 34, 1, 8, (150, 150, 160))
        img.text(x + 3, H - 30, mmss(t), (150, 150, 160), 2)
    img.save_png(path)


def pick_sections(song):
    """Intro, first verse/chorus, every build, drop and break, outro (max 12 rows)."""
    out, seen = [], set()
    for s in song.sections:
        k = s["kind"]
        if k in ("build", "drop", "break", "chorus") or (k in ("intro", "outro", "verse", "chorus", "bridge", "other") and k not in seen):
            out.append(s)
            seen.add(k)
    if song.sections and song.sections[-1] not in out:
        out.append(song.sections[-1])
    return out[:12]


def frame_times(song, s, n=12):
    """Half-beat grid: builds end at the drop, drops start on it, others centred in the section."""
    hb = song.beat / 2
    if s["kind"] == "build":
        t0 = song.snap_beat(s["end"]) - n * hb
    elif s["kind"] == "drop":
        t0 = song.snap_beat(s["start"])
    else:
        t0 = song.snap_beat((s["start"] + s["end"]) / 2 - n * hb / 2)
    return [t0 + i * hb for i in range(n)]


def contact(song, path, n=12):
    secs = pick_sections(song)
    TW, TH, G, LM = 208, 117, 4, 170
    st = Stage(song, TW, TH)
    RH = TH + 22
    img = Img(LM + n * (TW + G) + 8, 40 + len(secs) * RH, (14, 14, 18))
    img.text(8, 8, "%s - each tile = brightest state in a half beat. builds end at the drop, drops start on it" % song.name, (235, 235, 240), 2)
    for r, s in enumerate(secs):
        y = 40 + r * RH
        img.rect(0, y, 8, TH, KIND_COL.get(s["kind"], (90, 90, 90)))
        img.text(14, y + 10, s["label"], (240, 240, 245), 2)
        img.text(14, y + 32, mmss(s["start"]) + "-" + mmss(s["end"]), (160, 160, 170), 2)
        img.text(14, y + 54, "%d BARS" % s["bars"], (160, 160, 170), 2)
        for i, t in enumerate(frame_times(song, s, n)):
            x = LM + i * (TW + G)
            img.blit(st.render(song.peak(t, song.beat / 2)), x, y)
            lab = ("%d" % (i // 2 + 1)) if i % 2 == 0 else "+"
            if s["kind"] == "build":
                lab = ("-%d" % ((n - i + 1) // 2)) if (n - i) % 2 == 0 else "+"
            img.text(x + 2, y + TH + 4, lab, (130, 130, 140), 2)
    img.save_png(path)


def clip(song, audio, t0, t1, label, path, W=320, H=180, fps=25):
    t0 = max(0.0, t0)
    t1 = min(song.n / song.fps, t1)
    st = Stage(song, W, H)
    cmd = [FFMPEG, "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", "%dx%d" % (W, H), "-r", str(fps),
           "-i", "pipe:0", "-ss", "%.3f" % t0, "-t", "%.3f" % (t1 - t0), "-i", audio,
           "-vf", "scale=640:360:flags=bilinear", "-c:v", "libx264", "-preset", "fast", "-crf", "20", "-pix_fmt", "yuv420p",
           "-c:a", "aac", "-b:a", "128k", "-shortest", path]
    p = subprocess.Popen(cmd, stdin=subprocess.PIPE)
    t = t0
    while t < t1:
        img = st.render(song.frame(t))
        sec = next((s for s in song.sections if s["start"] <= t < s["end"]), None)
        img.text(4, 4, "%s %s" % (sec["label"] if sec else "", mmss(t)), (200, 200, 210), 1)
        p.stdin.write(img.buf)
        t += 1.0 / fps
    p.stdin.close()
    if p.wait() != 0:
        raise RuntimeError("ffmpeg failed for " + path)


# ---------------------------------------------------------------- metrics
def section_metrics(song, a, b):
    k0, k1 = song.k(a), song.k(b)
    n = max(1, k1 - k0)
    nfx = len(song.fx)
    hues, dark, lit_outer, bars_lit, tot, dim_white = {}, 0, 0, 0, 0.0, 0
    levels, patterns, sym = [], {}, []
    prev_pat, changes = None, 0
    for k in range(k0, k1):
        cols = [song.px(f, k) for f in range(nfx)]
        mx = [max(c) for c in cols]
        lv = sum(mx) / 255 / nfx
        levels.append(lv)
        tot += lv
        dark += sum(1 for m in mx if m < DARK)
        lit_outer += sum(1 for f in song.outer if mx[f] >= LIT)
        bars_lit += sum(1 for f in song.bars if mx[f] >= LIT)
        pat = []
        for f in range(nfx):
            hb = hue_bin(cols[f])
            pat.append(hb)
            if hb == "w" and mx[f] < 90:
                dim_white += 1
            if isinstance(hb, int):
                hues[hb] = hues.get(hb, 0) + 1
        pat = tuple(pat)
        patterns[pat] = patterns.get(pat, 0) + 1
        if prev_pat is not None and pat != prev_pat:
            changes += 1
        prev_pat = pat
        w = song.wedges
        if any(mx[f] >= LIT for f in w):
            sym.append(1 - sum(abs(mx[w[i]] - mx[w[-1 - i]]) for i in range(len(w) // 2)) / 255 / (len(w) // 2))
    colored = sum(hues.values()) or 1
    main_hues = sorted([h for h, c in hues.items() if c / colored >= 0.05], key=lambda h: -hues[h])
    # adjacent 30-degree bins (amber = orange + red) are one colour: count circular runs
    sig = set(main_hues)
    clusters = sum(1 for h in sig if (h - 1) % 12 not in sig) if len(sig) < 12 else 1
    flashes = sum(1 for i in range(1, len(levels)) if levels[i] - levels[i - 1] > 0.5)
    minutes = n / song.fps / 60
    beats = n / song.fps / song.beat
    return {
        "hues": clusters, "hue_bins": len(main_hues), "hue_names": [HUE_NAMES[h] for h in main_hues],
        "dim_white_share": round(dim_white / (n * nfx), 3),
        "hue_hist": {HUE_NAMES[h]: round(c / colored, 3) for h, c in sorted(hues.items(), key=lambda x: -x[1])},
        "dark_share": round(dark / (n * nfx), 3), "mean_level": round(tot / n, 3),
        "flashes_per_min": round(flashes / max(minutes, 1e-6), 1),
        "outer_lit_share": round(lit_outer / (n * max(1, len(song.outer))), 3),
        "bars_lit_share": round(bars_lit / (n * max(1, len(song.bars))), 3),
        "looks": sum(1 for c in patterns.values() if c / n >= 0.01),
        "look_changes_per_beat": round(changes / max(beats, 1e-6), 2),
        "symmetry": round(sum(sym) / len(sym), 3) if sym else None,
        "_levels": levels, "_patterns": None,
    }


def dominant_hue(song, a, b):
    m = section_metrics(song, a, b)
    return (m["hue_names"] or [None])[0]


def compare(song, sa, sb, align="start", beats=16):
    """Similarity of two sections over `beats` beats aligned at their start (drops) or end (builds)."""
    L = beats * song.beat
    L = min(L, sa["end"] - sa["start"], sb["end"] - sb["start"])
    if align == "start":
        a0, b0 = sa["start"], sb["start"]
    else:
        a0, b0 = sa["end"] - L, sb["end"] - L
    n = int(L * song.fps)
    if n < 10:
        return None
    ka, kb = song.k(a0), song.k(b0)
    nfx = len(song.fx)
    same, la, lb, ha, hb = 0, [], [], {}, {}
    for i in range(min(n, song.n - ka, song.n - kb)):
        pa = [hue_bin(song.px(f, ka + i)) for f in range(nfx)]
        pb = [hue_bin(song.px(f, kb + i)) for f in range(nfx)]
        same += pa == pb
        la.append(sum(max(song.px(f, ka + i)) for f in range(nfx)))
        lb.append(sum(max(song.px(f, kb + i)) for f in range(nfx)))
        for p, h in ((pa, ha), (pb, hb)):
            for x in p:
                if x is not None:
                    h[x] = h.get(x, 0) + 1
    n = len(la)
    keys = set(ha) | set(hb)
    dot = sum(ha.get(k, 0) * hb.get(k, 0) for k in keys)
    na = math.sqrt(sum(v * v for v in ha.values())); nb = math.sqrt(sum(v * v for v in hb.values()))
    pal = dot / (na * nb) if na and nb else 0.0
    ma, mb = sum(la) / n, sum(lb) / n
    va = sum((x - ma) ** 2 for x in la); vb = sum((x - mb) ** 2 for x in lb)
    corr = sum((x - ma) * (y - mb) for x, y in zip(la, lb)) / math.sqrt(va * vb) if va and vb else (1.0 if va == vb else 0.0)
    pm = same / n
    return {"pattern_match": round(pm, 3), "palette_cos": round(pal, 3), "level_corr": round(corr, 3),
            "repetition": round(0.5 * pm + 0.25 * pal + 0.25 * max(0.0, corr), 3)}


def metrics(song):
    out = {"bpm": song.bpm, "duration_s": round(song.n / song.fps, 1), "sections": []}
    for i, s in enumerate(song.sections):
        m = section_metrics(song, s["start"], s["end"])
        m.pop("_levels"); m.pop("_patterns")
        row = {"label": s["label"], "kind": s["kind"], "start": round(s["start"], 2), "end": round(s["end"], 2), "bars": s["bars"], **m}
        if s["kind"] == "drop" and i > 0:
            p = song.sections[i - 1]
            pm = section_metrics(song, p["start"], p["end"])
            row["prev_kind"] = p["kind"]
            row["drop_vs_prev_level"] = round(m["mean_level"] / pm["mean_level"], 2) if pm["mean_level"] > 0 else None
            pre = dominant_hue(song, max(p["start"], s["start"] - 4 * song.beat), s["start"])
            post = dominant_hue(song, s["start"], min(s["end"], s["start"] + 4 * song.beat))
            row["hue_at_drop"] = [pre, post]
            if pre and post:
                d = abs(HUE_NAMES.index(pre) - HUE_NAMES.index(post)) * 30
                row["hue_jump_deg"] = min(d, 360 - d)
        out["sections"].append(row)
    whole = section_metrics(song, 0, song.n / song.fps)
    out["song"] = {"hues": whole["hues"], "dim_white_share": whole["dim_white_share"], "hue_names": whole["hue_names"], "hue_hist": whole["hue_hist"],
                   "dark_share": whole["dark_share"], "mean_level": whole["mean_level"],
                   "outer_lit_share": whole["outer_lit_share"], "looks": whole["looks"]}
    drops = [s for s in song.sections if s["kind"] == "drop"]
    builds = [s for s in song.sections if s["kind"] == "build"]
    out["drop_repetition"] = [dict(pair="%s vs %s" % (drops[0]["label"], d["label"]), **(compare(song, drops[0], d) or {})) for d in drops[1:]]
    out["build_repetition"] = [dict(pair="%s vs %s" % (builds[0]["label"], b["label"]), **(compare(song, builds[0], b, "end") or {})) for b in builds[1:]]
    out["flags"] = flags(out)
    return out


def flags(m):
    """Heuristic failure-mode detectors (thresholds are first guesses: refine via feedback-log.md)."""
    f = []
    secs = m["sections"]
    for s in secs:
        L = s["label"]
        if s["kind"] not in ("drop",) and s["outer_lit_share"] > 0.6 and s["end"] - s["start"] > 8:
            f.append("%s: outer wedges lit %.0f%% of the time (stuck on?)" % (L, 100 * s["outer_lit_share"]))
        if s["hues"] > 2:
            f.append("%s: %d hues (%s) - breaks 1 main + 1 secondary" % (L, s["hues"], ", ".join(s["hue_names"])))
        if s["kind"] == "drop":
            if s["bars_lit_share"] < 0.2:
                f.append("%s: bars dark %.0f%% of the drop" % (L, 100 * (1 - s["bars_lit_share"])))
            if s["dark_share"] < 0.3 and s["mean_level"] > 0.5:
                f.append("%s: wash/mud - only %.0f%% dark fixture-time at level %.2f" % (L, 100 * s["dark_share"], s["mean_level"]))
            if (s.get("drop_vs_prev_level") or 9) < 1.2:
                f.append("%s: weak impact - level only %.2fx the %s" % (L, s["drop_vs_prev_level"], s.get("prev_kind")))
            if (s.get("hue_jump_deg") or 0) >= 90:
                f.append("%s: hue jump at drop %s -> %s" % (L, *s["hue_at_drop"]))
            if s["hues"] == 0:
                f.append("%s: colourless drop (0 hues - whites only?)" % L)
            if s["look_changes_per_beat"] < 0.5 and s["end"] - s["start"] > 8:
                f.append("%s: low motion/frozen drop - %.2f look changes per beat" % (L, s["look_changes_per_beat"]))
        if s["dim_white_share"] > 0.15 and s["end"] - s["start"] > 8:
            f.append("%s: dim white held on %.0f%% of fixture-time (grey wash)" % (L, 100 * s["dim_white_share"]))
        if s["look_changes_per_beat"] > 6:
            f.append("%s: busy - %.1f look changes per beat" % (L, s["look_changes_per_beat"]))
    for r in m["drop_repetition"]:
        if r.get("repetition", 0) > 0.8:
            f.append("%s: drops near-identical (repetition %.2f)" % (r["pair"], r["repetition"]))
    for r in m["build_repetition"]:
        if r.get("repetition", 0) > 0.8:
            f.append("%s: builds near-identical (repetition %.2f)" % (r["pair"], r["repetition"]))
    if m["song"]["hues"] > 3:
        f.append("song: %d hues overall (%s)" % (m["song"]["hues"], ", ".join(m["song"]["hue_names"])))
    return f


def report_md(name, m):
    L = ["# %s - lighting audit" % name, "",
         "%.0f BPM, %s. Song palette: %s (%d hues). Dark fixture-time %.0f%%, outer wedges lit %.0f%%." % (
             m["bpm"], mmss(m["duration_s"]), ", ".join(m["song"]["hue_names"]), m["song"]["hues"],
             100 * m["song"]["dark_share"], 100 * m["song"]["outer_lit_share"]), "",
         "Artifacts: `colorscript.png` (whole song), `contact.png` (key sections), `clip_*.mp4` (audio), `metrics.json`.", "",
         "| section | time | hues | dark | level | flash/min | outer | bars | dim white | looks | chg/beat | sym | drop/prev |",
         "|---|---|---|---|---|---|---|---|---|---|---|---|---|"]
    for s in m["sections"]:
        L.append("| %s | %s-%s | %d %s | %.0f%% | %.2f | %.0f | %.0f%% | %.0f%% | %.0f%% | %d | %.1f | %s | %s |" % (
            s["label"], mmss(s["start"]), mmss(s["end"]), s["hues"], "/".join(s["hue_names"]), 100 * s["dark_share"], s["mean_level"],
            s["flashes_per_min"], 100 * s["outer_lit_share"], 100 * s["bars_lit_share"], 100 * s["dim_white_share"], s["looks"], s["look_changes_per_beat"],
            "-" if s["symmetry"] is None else "%.2f" % s["symmetry"], s.get("drop_vs_prev_level", "") or ""))
    L += ["", "Repetition (0 = different, 1 = identical):", ""]
    for r in m["drop_repetition"] + m["build_repetition"]:
        L.append("- %s: %.2f (pattern %.2f, palette %.2f, level corr %.2f)" % (r["pair"], r.get("repetition", 0), r.get("pattern_match", 0), r.get("palette_cos", 0), r.get("level_corr", 0)))
    L += ["", "## Auto flags", ""] + (["- " + x for x in m["flags"]] or ["- none"]) + [""]
    return "\n".join(L)


# ---------------------------------------------------------------- driver
def find_bin():
    for d in (os.environ.get("CARGO_TARGET_DIR"), os.path.join(PERFORM, "target")):
        if d and os.path.exists(os.path.join(d, "release", "examples", "song_strip")):
            return os.path.join(d, "release", "examples", "song_strip")
    heavy = os.path.expanduser("~/summit-wt/.bin/heavy")
    cmd = ([heavy] if os.path.exists(heavy) else []) + ["cargo", "build", "--release", "-p", "perform_lighting", "--example", "song_strip"]
    subprocess.run(cmd, cwd=PERFORM, check=True)
    return find_bin()


def slug(s):
    return re.sub(r"[^A-Za-z0-9]+", "_", s).strip("_")[:60]


def lookup_uid(uid):
    con = sqlite3.connect("file:%s?mode=ro" % DB, uri=True)
    r = con.execute("select t.title, f.path, t.bpm, coalesce(b.first_beat_ms, 0) from tracks t join files f on f.id = t.file_id "
                    "left join beatgrids b on b.track_id = t.id and b.is_active = 1 where t.uid = ?", (uid,)).fetchone()
    if not r:
        sys.exit("no track with uid " + uid)
    return r


def audit_song(name, audio, bpm, off_ms, out_root, params=None, clips=True, venue=VENUE):
    d = os.path.join(out_root, slug(name))
    cmd = [find_bin(), audio, str(bpm), str(off_ms), "--venue", venue, "--out", d]
    if params:
        cmd += ["--params", params]
    subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL)
    song = Song(d, name)
    colorscript(song, os.path.join(d, "colorscript.png"))
    contact(song, os.path.join(d, "contact.png"))
    m = metrics(song)
    m["name"], m["audio"], m["params"] = name, audio, params or "club"
    json.dump(m, open(os.path.join(d, "metrics.json"), "w"), indent=1)
    open(os.path.join(d, "report.md"), "w").write(report_md(name, m))
    if clips:
        secs = song.sections
        peaks = [s for s in secs if s["kind"] == "drop"] or [s for s in secs if s["kind"] == "chorus"] or sorted(secs, key=lambda s: -s["energy"])[:2]
        for s in peaks[:3]:
            clip(song, audio, s["start"] - 16, s["start"] + 10, s["label"], os.path.join(d, "clip_%s.mp4" % slug(s["label"]).lower()))
        mid = next((s for s in secs if s["kind"] in ("verse", "chorus")), None) or next((s for s in secs if s["kind"] not in ("drop", "build")), None)
        if mid:
            c = (mid["start"] + mid["end"]) / 2
            clip(song, audio, c - 10, c + 10, mid["label"], os.path.join(d, "clip_mid_%s.mp4" % slug(mid["label"]).lower()))
    print("done", name, "->", d, flush=True)
    return name, d, m


def _job(a):
    return audit_song(*a)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("song")
    s.add_argument("audio", nargs="?")
    s.add_argument("--uid"); s.add_argument("--bpm", type=float, default=0); s.add_argument("--offset-ms", type=float, default=0)
    s.add_argument("--name"); s.add_argument("--params"); s.add_argument("--venue", default=VENUE)
    s.add_argument("--out", default="lighting-audit"); s.add_argument("--no-clips", action="store_true")
    b = sub.add_parser("batch")
    b.add_argument("--list", help="TSV: name<TAB>audio path<TAB>bpm (default: the 5 reference songs)")
    b.add_argument("--params"); b.add_argument("--venue", default=VENUE)
    b.add_argument("--out", default="lighting-audit"); b.add_argument("--no-clips", action="store_true"); b.add_argument("--jobs", type=int, default=3)
    a = ap.parse_args()
    if a.cmd == "song":
        if a.uid:
            title, path, bpm, off = lookup_uid(a.uid)
            a.audio, a.bpm, a.offset_ms, a.name = path, a.bpm or bpm or 0, a.offset_ms or off, a.name or title
        if not a.audio:
            sys.exit("need an audio path or --uid")
        _, d, m = audit_song(a.name or os.path.splitext(os.path.basename(a.audio))[0], a.audio, a.bpm, a.offset_ms, a.out, a.params, not a.no_clips, a.venue)
        print("\n".join(m["flags"]))
        return
    songs = DEFAULT_SONGS
    if a.list:
        songs = [tuple(l.rstrip("\n").split("\t")[:3]) for l in open(a.list) if l.strip() and not l.startswith("#")]
    find_bin()
    jobs = [(n, p, bpm, 0, a.out, a.params, not a.no_clips, a.venue) for n, p, bpm in songs]
    with ProcessPoolExecutor(max_workers=a.jobs) as ex:
        res = list(ex.map(_job, jobs))
    L = ["# Lighting audit batch", "", "params: %s" % (a.params or "club"), "",
         "| song | hues (song) | dark | outer lit | drops | drop repetition | build repetition | flags | |",
         "|---|---|---|---|---|---|---|---|---|"]
    for name, d, m in res:
        rel = os.path.relpath(d, a.out)
        dr = ", ".join("%.2f" % r.get("repetition", 0) for r in m["drop_repetition"]) or "-"
        br = ", ".join("%.2f" % r.get("repetition", 0) for r in m["build_repetition"]) or "-"
        nd = sum(1 for s in m["sections"] if s["kind"] == "drop")
        L.append("| %s | %d %s | %.0f%% | %.0f%% | %d | %s | %s | %d | [report](%s/report.md) [colorscript](%s/colorscript.png) [contact](%s/contact.png) |" % (
            name, m["song"]["hues"], "/".join(m["song"]["hue_names"]), 100 * m["song"]["dark_share"], 100 * m["song"]["outer_lit_share"],
            nd, dr, br, len(m["flags"]), rel, rel, rel))
    L += ["", "## Flags", ""]
    for name, d, m in res:
        L += ["### " + name, ""] + (["- " + x for x in m["flags"]] or ["- none"]) + [""]
    idx = os.path.join(a.out, "index.md")
    open(idx, "w").write("\n".join(L))
    print("index:", idx)


if __name__ == "__main__":
    main()
