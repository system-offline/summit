#!/usr/bin/env python3
"""rekordbox / CDJ timeline -> Summit's gapless timeline (rules from summit_codec::foreign, Codec agent
2026-12-18): Pioneer never trims encoder delay. AAC: + priming (trim_start, 2112 frames). MP3: + Summit's
trim (529 + LAME delay, or 529 without a header) + one MPEG frame when there is a Xing/Info frame (assumed;
the class is not certain from headers). PCM / ALAC / FLAC: 0. Files are opened read-only.

    python rb_offset.py SELECTION.json     adds rb_offset_ms / rb_offset_basis per track, then patches
                                           ../truth/core*.json: rekordbox_offset_ms, bar_pos, agreement
"""
import json, os, sys
import numpy as np
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from seed import grid_beats, agreement
from annotate import seed_beats


def mp3_offset(path):
    with open(path, "rb") as f:
        b = f.read(512 * 1024)
    pos = 0
    while b[pos:pos + 3] == b"ID3":
        h = b[pos:pos + 10]
        size = ((h[6] & 0x7F) << 21) | ((h[7] & 0x7F) << 14) | ((h[8] & 0x7F) << 7) | (h[9] & 0x7F)
        pos += 10 + size + (10 if h[5] & 0x10 else 0)
    if pos > len(b) - 4096:  # big ID3 (artwork): read past it
        with open(path, "rb") as f:
            f.seek(pos)
            b = f.read(64 * 1024)
        pos = 0
    i = pos
    while i + 4 <= len(b):
        h = int.from_bytes(b[i:i + 4], "big")
        ver, layer = (h >> 19) & 3, (h >> 17) & 3
        if (h >> 21) & 0x7FF == 0x7FF and ver != 1 and layer == 1 and (h >> 12) & 15 not in (0, 15) and (h >> 10) & 3 != 3:
            mpeg1, mono = ver == 3, (h >> 6) & 3 == 3
            side = {(True, False): 32, (True, True): 17, (False, False): 17, (False, True): 9}[(mpeg1, mono)]
            at = i + 4 + side
            tag = b[at:at + 4] in (b"Xing", b"Info")
            fs = 1152 if mpeg1 else 576
            delay = None
            if tag and b[at + 120:at + 124] in (b"LAME", b"Lavc", b"Lavf") or (tag and b[at + 120:at + 121].isalpha()):
                d = b[at + 141:at + 144]
                if len(d) == 3:
                    delay = (d[0] << 4) | (d[1] >> 4)
            frames = 529 + (delay or 0) + (fs if tag else 0)
            basis = f"mp3 untrimmed: 529 + {'LAME delay ' + str(delay) if delay is not None else 'no encoder delay in header'}" + (f" + Info frame {fs} (assumed)" if tag else "")
            return frames, basis
        i += 1
    return 529, "mp3 untrimmed: 529 (no frame header found)"


if __name__ == "__main__":
    here = os.path.dirname(os.path.abspath(__file__))
    sel = json.load(open(sys.argv[1]))
    for s in sel:
        sr = s["audio"]["sample_rate"]
        codec = s["audio"]["codec"]
        if codec == "mp3":
            fr, basis = mp3_offset(s["path"])
        elif codec.startswith("aac") or codec.startswith("he-aac"):
            fr, basis = s["audio"]["trim_start"], "aac priming"
        else:
            fr, basis = 0, "same timeline"
        s["rb_offset_ms"], s["rb_offset_basis"] = round(fr * 1000.0 / sr, 3), basis
        p = os.path.join(here, "..", "truth", f"core{s['core_id']}.json")
        if not os.path.exists(p):
            continue
        t = json.load(open(p))
        dur = t["audio"]["frames"] / sr
        off = s["rb_offset_ms"] / 1000.0
        rbt = [[x[0] - off, x[1], x[2]] for x in s["rb_tempos"]]   # rekordbox grid in Summit's timeline
        rbb, rbp = seed_beats({"tempos": rbt}, dur)
        seed = np.array([b["dbg"]["seed"] for b in t["beats"]])
        a, _ = agreement(seed, rbb)
        on = np.array([b["onset"] for b in t["beats"] if b["onset"] is not None and b["conf"] >= 0.8])
        j = np.clip(np.searchsorted(rbb, on), 1, len(rbb) - 1)
        d = np.where(np.abs(on - rbb[j - 1]) < np.abs(on - rbb[j]), on - rbb[j - 1], on - rbb[j]) * 1000
        for b, st in zip(t["beats"], seed):
            k = int(np.argmin(np.abs(rbb - st)))
            b["bar_pos"] = int(rbp[k]) if abs(rbb[k] - st) < 0.06 else 0
        t["rekordbox_offset_ms"] = s["rb_offset_ms"]
        t["rekordbox_offset_basis"] = basis
        t["candidates"]["agree_seed_vs_rekordbox"] = round(a, 3)
        t["candidates"]["trusted_onset_minus_rekordbox_ms"] = {"median": round(float(np.median(d)), 2), "p10": round(float(np.percentile(d, 10)), 1), "p90": round(float(np.percentile(d, 90)), 1)} if len(d) else None
        t["candidate_disagreements"] = [x for x in t.get("candidate_disagreements", []) if x["vs"] != "rekordbox"]
        json.dump(t, open(p, "w"), indent=1)
        print(f"core{s['core_id']:<5} {codec:5} rb offset {s['rb_offset_ms']:7.3f} ms ({basis}) | agree {a:.3f} | trusted onset - rb: {t['candidates']['trusted_onset_minus_rekordbox_ms']}")
    json.dump(sel, open(sys.argv[1], "w"), indent=1)
