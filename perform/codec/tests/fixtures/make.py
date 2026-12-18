#!/usr/bin/env python3
"""Regenerate the codec test fixtures: synthetic signals only (never library files).

Sources are generated here (tones, a click train at known frames, and for 24-bit a component
below the 16-bit LSB, so truncation shows), then encoded with Apple's afconvert (ALAC, AAC-LC,
HE-AAC, HE-AAC v2) and lame (MP3 with and without the LAME/Xing header), and ffmpeg (AAC with an edit list).

    python3 perform/codec/tests/fixtures/make.py
"""
import math, os, struct, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
SECS = 2.0
CLICKS = [11025, 33075, 55125, 77175]  # frames at 44.1k (scaled for other rates)


def signal(rate, ch, bits):
    n = int(SECS * rate)
    out = []
    seed = 12345
    for i in range(n):
        t = i / rate
        l = 0.25 * math.sin(2 * math.pi * 440 * t) + 0.1 * math.sin(2 * math.pi * 3000 * t)
        r = 0.25 * math.sin(2 * math.pi * 660 * t + 0.3) + 0.08 * math.sin(2 * math.pi * 7000 * t)
        for c in CLICKS:
            k = i - c * rate // 44100
            if 0 <= k < 48:
                env = math.sin(math.pi * k / 48)
                l += 0.6 * env * math.sin(2 * math.pi * 2500 * k / rate)
                r += 0.6 * env * math.sin(2 * math.pi * 2500 * k / rate)
        if bits == 24:
            # deterministic LSB-level detail below 16 bits
            seed = (seed * 1103515245 + 12345) & 0x7FFFFFFF
            l += ((seed >> 8) % 255 - 127) / 2 ** 23
            r += ((seed >> 16) % 255 - 127) / 2 ** 23
        out.append(l if ch == 1 else (l, r))
    return out


def write_wav(path, rate, ch, bits, frames):
    scale = 2 ** (bits - 1)
    data = bytearray()
    for f in frames:
        for v in ((f,) if ch == 1 else f):
            q = max(-scale, min(scale - 1, int(round(v * scale))))
            data += q.to_bytes(bits // 8, "little", signed=True)
    with open(path, "wb") as o:
        o.write(b"RIFF" + struct.pack("<I", 36 + len(data)) + b"WAVE")
        o.write(b"fmt " + struct.pack("<IHHIIHH", 16, 1, ch, rate, rate * ch * bits // 8, ch * bits // 8, bits))
        o.write(b"data" + struct.pack("<I", len(data)) + data)


def run(*a):
    subprocess.run(a, check=True, cwd=HERE)


def main():
    os.chdir(HERE)
    srcs = {
        "src_44k_16.wav": (44100, 2, 16),
        "src_44k_24.wav": (44100, 2, 24),
        "src_48k_24.wav": (48000, 2, 24),
        "src_96k_24.wav": (96000, 2, 24),
        "src_22k_16.wav": (22050, 2, 16),
        "src_44k_mono.wav": (44100, 1, 16),
    }
    for name, (rate, ch, bits) in srcs.items():
        write_wav(name, rate, ch, bits, signal(rate, ch, bits))
    af = lambda src, dst, *fmt: run("afconvert", "-f", "m4af", *fmt, src, dst)
    af("src_44k_16.wav", "alac16_44k.m4a", "-d", "alac")
    af("src_44k_24.wav", "alac24_44k.m4a", "-d", "alac")
    af("src_48k_24.wav", "alac24_48k.m4a", "-d", "alac")
    af("src_96k_24.wav", "alac24_96k.m4a", "-d", "alac")
    af("src_44k_mono.wav", "alac_mono.m4a", "-d", "alac")
    af("src_44k_16.wav", "aac_44k.m4a", "-d", "aac", "-b", "256000")
    af("src_48k_24.wav", "aac_48k.m4a", "-d", "aac", "-b", "256000")
    af("src_22k_16.wav", "aac_22k.m4a", "-d", "aac", "-b", "96000")
    af("src_44k_mono.wav", "aac_mono.m4a", "-d", "aac", "-b", "128000")
    af("src_44k_16.wav", "heaac_44k.m4a", "-d", "aach", "-b", "64000")
    af("src_44k_16.wav", "heaac2_44k.m4a", "-d", "aacp", "-b", "32000")
    run("afconvert", "-f", "AIFF", "-d", "BEI24", "src_44k_24.wav", "pcm24.aiff")
    # ffmpeg's AAC: gapless via an edit list (media_time 1024) instead of iTunSMPB, moov at the end
    run("ffmpeg", "-v", "error", "-y", "-i", "src_44k_16.wav", "-c:a", "aac", "-b:a", "192k", "aac_elst.m4a")
    run("lame", "--quiet", "-b", "256", "src_44k_16.wav", "lame.mp3")
    run("lame", "--quiet", "-t", "-b", "256", "src_44k_16.wav", "notag.mp3")
    # big sources aren't needed by the tests (they compare against Apple's decode of the encoded
    # file or against the PCM fixtures): keep only the 16/24-bit 44.1k and mono sources
    for name in srcs:
        if name not in ("src_44k_16.wav", "src_44k_24.wav", "src_44k_mono.wav", "src_48k_24.wav"):
            os.remove(name)


if __name__ == "__main__":
    sys.exit(main())
