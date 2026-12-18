"""A stand-in for the Rust engine (`summit_perform`, perform/DESIGN.md): same API, no sound.

Used by Summit: Perform when the real module isn't built (or SUMMIT_PERFORM_FAKE=1, the tests). Positions run on a
clock, commands change the same state the real engine reports, the waveform is made up from the file name (so the UI
can be built and checked without audio). It opens library files only to read their duration (mutagen, read only).
"""

import hashlib
import json
import math
import os
import threading
import time

BINS = 60  # waveform bins per second
RANGES = (8, 16, 50)


def _deck() -> dict:
    return {"path": None, "status": "empty", "error": None, "duration": 0.0, "position": 0.0, "playing": False,
            "bpm": None, "rate": 1.0, "effective_bpm": None, "keylock": True, "pitch_range": 8, "pitch": 0.0,
            "volume": 0.8, "eq": {"low": 0.5, "mid": 0.5, "high": 0.5}, "filter": 0.5, "pfl": False, "cue_point": 0.0,
            "hotcues": [None] * 8, "loop": None, "beat_offset": None,
            "synced": False, "scratching": False, "load_ms": None}


def _duration(path: str) -> float:
    try:
        import mutagen

        f = mutagen.File(path)  # reads the header only
        if f is not None and f.info and f.info.length:
            return float(f.info.length)
    except Exception:
        pass
    return 300.0


def _waveform(path: str, duration: float, bpm: float | None) -> bytes:
    """Made-up but music-shaped: kicks on the beat, sections every 32 bars, a breakdown in the middle."""
    seed = int.from_bytes(hashlib.sha1(path.encode()).digest()[:4], "little")
    n = max(1, int(duration * BINS))
    beat = 60.0 / (bpm or 124.0)
    out = bytearray(BINS.to_bytes(4, "little"))
    for i in range(n):
        t = i / BINS
        ph = (t % beat) / beat
        bar = int(t / (beat * 4))
        sec = (bar // 32 + seed) % 4
        env = min(1.0, t / 8.0, max(0.0, duration - t) / 8.0)
        brk = 0.35 if 0.42 < t / max(duration, 1) < 0.52 else 1.0
        kick = math.exp(-ph * 9) * brk
        hat = 0.5 + 0.5 * math.sin((t * 37 + seed) * 2.1) * math.sin(t * 3.3)
        low = 255 * env * (0.25 + 0.75 * kick)
        mid = 255 * env * (0.3 + 0.12 * sec + 0.2 * math.sin(t * 0.7 + seed)) * (1.15 if brk < 1 else 1)
        high = 255 * env * (0.15 + 0.35 * hat * (ph > 0.45)) * (0.6 + 0.1 * sec)
        out += bytes(max(0, min(255, int(v))) for v in (low, mid, high))
    return bytes(out)


class Engine:
    """Same methods as summit_perform.Engine."""

    fake = True

    def __init__(self):
        self.lock = threading.RLock()
        self.decks = [_deck(), _deck()]
        self.at = [time.monotonic()] * 2  # clock at which decks[d]["position"] was true
        self.waves = [b"", b""]
        self.preview = [False, False]
        self.mix = {"crossfader": 0.5, "master_volume": 0.8, "headphone_volume": 0.8, "cue_mix": 0.5, "headphone_mode": "blend"}
        self.midi = {"connected": False, "port": None, "shift": False, "vinyl": True, "recent": []}
        self.seq = 0
        self.loads = [0, 0]

    # ---- clock ----
    def _now(self) -> float:
        return time.monotonic()

    def _advance(self, d: int) -> None:
        """Bring decks[d].position up to now."""
        D, now = self.decks[d], self._now()
        if D["playing"] and D["status"] == "ready":
            p = D["position"] + (now - self.at[d]) * D["rate"]
            lp = D["loop"]
            if lp and p >= lp["end"] > lp["start"]:
                p = lp["start"] + (p - lp["start"]) % (lp["end"] - lp["start"])
            if p >= D["duration"]:
                p, D["playing"] = D["duration"], False
            D["position"] = p
        self.at[d] = now

    def _rate(self, d: int) -> None:
        D = self.decks[d]
        D["rate"] = 1 + D["pitch"] * D["pitch_range"] / 100
        D["effective_bpm"] = D["bpm"] * D["rate"] if D["bpm"] else None

    # ---- API ----
    def load(self, deck: int, path: str, bpm: float | None = None) -> None:
        with self.lock:
            self._advance(deck)
            keep = {k: self.decks[deck][k] for k in ("volume", "eq", "filter", "pfl", "keylock", "pitch_range", "pitch")}
            D = self.decks[deck] = _deck() | keep | {"path": path, "status": "loading", "bpm": bpm}
            self._rate(deck)
            self.waves[deck] = b""
            self.loads[deck] += 1
            token = self.loads[deck]

        def work():
            time.sleep(0.25)
            if not os.path.isfile(path):
                err, dur, wave = f"can't open {os.path.basename(path)}: file not found", 0.0, b""
            elif not os.access(path, os.R_OK):
                err, dur, wave = f"can't read {os.path.basename(path)}", 0.0, b""
            else:
                dur = _duration(path)
                err, wave = None, _waveform(path, dur, bpm)
            with self.lock:
                if self.loads[deck] != token:
                    return  # another track was loaded meanwhile
                D.update(status="error" if err else "ready", error=err, duration=dur, beat_offset=0.0 if bpm and not err else None)
                self.waves[deck] = wave
                self.at[deck] = self._now()
                self.seq += 1

        threading.Thread(target=work, daemon=True).start()

    def command(self, raw: str) -> None:
        c = json.loads(raw)
        t = c.get("type")
        with self.lock:
            self.seq += 1
            d = c.get("deck")
            if d is not None:
                if d not in (0, 1):
                    raise ValueError(f"deck must be 0 or 1, got {d!r}")
                self._advance(d)
                D = self.decks[d]
            clamp = lambda v, a=0.0, b=1.0: max(a, min(b, float(v)))
            if t in ("play", "pause", "toggle_play"):
                if D["status"] != "ready":
                    return
                D["playing"] = t == "play" or (t == "toggle_play" and not D["playing"])
                self.preview[d] = False
            elif t == "cue":
                if D["status"] != "ready":
                    return
                if c.get("down"):
                    if D["playing"]:
                        D["playing"], D["position"] = False, D["cue_point"]
                    elif abs(D["position"] - D["cue_point"]) < 0.02:
                        D["playing"], self.preview[d] = True, True
                    else:
                        D["cue_point"] = D["position"]
                elif self.preview[d]:
                    D["playing"], D["position"], self.preview[d] = False, D["cue_point"], False
            elif t == "seek":
                D["position"] = clamp(c["seconds"], 0, D["duration"])
            elif t == "jog":
                step = {"scratch": 0.02, "nudge": 0.004, "seek": 0.5}.get(c.get("mode", "nudge"), 0.004)
                D["position"] = clamp(D["position"] + float(c["delta"]) * step, 0, D["duration"])
            elif t == "jog_touch":
                pass
            elif t == "pitch":
                D["pitch"], D["synced"] = clamp(c["value"], -1, 1), False
                self._rate(d)
            elif t == "pitch_range":
                if int(c["percent"]) not in RANGES:
                    raise ValueError("percent must be 8, 16 or 50")
                D["pitch_range"] = int(c["percent"])
                self._rate(d)
            elif t == "keylock":
                D["keylock"] = bool(c["on"])
            elif t == "sync":
                O = self.decks[1 - d]
                if D["bpm"] and O["effective_bpm"]:
                    D["pitch"] = clamp((O["effective_bpm"] / D["bpm"] - 1) * 100 / D["pitch_range"], -1, 1)
                    D["synced"] = True
                    self._rate(d)
            elif t == "volume":
                D["volume"] = clamp(c["value"])
            elif t == "eq":
                if c["band"] not in ("low", "mid", "high"):
                    raise ValueError("band must be low, mid or high")
                D["eq"][c["band"]] = clamp(c["value"])
            elif t == "filter":
                D["filter"] = clamp(c["value"])
            elif t == "pfl":
                D["pfl"] = bool(c["on"])
            elif t in ("crossfader", "master_volume", "headphone_volume", "cue_mix"):
                self.mix[t] = clamp(c["value"])
            elif t == "headphone_mode":
                if c["mode"] not in ("blend", "split"):
                    raise ValueError("mode must be blend or split")
                self.mix["headphone_mode"] = c["mode"]
            elif t == "hotcue":
                i, act = int(c["index"]), c["action"]
                if not 0 <= i < 8:
                    raise ValueError("index must be 0..7")
                if act == "set" or (act == "trigger" and D["hotcues"][i] is None):
                    D["hotcues"][i] = clamp(c["seconds"], 0, D["duration"]) if act == "set" and c.get("seconds") is not None else D["position"]
                elif act == "trigger":
                    D["position"], D["playing"] = D["hotcues"][i], True
                elif act == "clear":
                    D["hotcues"][i] = None
                else:
                    raise ValueError("action must be set, trigger or clear")
            elif t == "loop":
                beats = float(c["beats"])
                if beats <= 0 or not D["bpm"]:
                    D["loop"] = None
                else:
                    D["loop"] = {"start": D["position"], "end": min(D["duration"], D["position"] + beats * 60 / D["bpm"]), "beats": beats}
            elif t == "eject":
                self.decks[d] = _deck() | {k: D[k] for k in ("volume", "eq", "filter", "pfl", "keylock", "pitch_range", "pitch")}
                self.waves[d] = b""
                self.loads[d] += 1
            else:
                raise ValueError(f"unknown command type {t!r}")

    def _levels(self) -> dict:
        m, q = 0.0, 0.0
        x = self.mix["crossfader"]
        for d, D in enumerate(self.decks):
            if not (D["playing"] and self.waves[d]):
                continue
            i = 4 + 3 * int(D["position"] * BINS)
            w = self.waves[d][i:i + 3]
            a = (max(w) / 255 if len(w) == 3 else 0) * D["volume"] * (0.5 + D["eq"]["low"]) / 1.5
            xf = min(1.0, 2 * (1 - x)) if d == 0 else min(1.0, 2 * x)
            m = max(m, a * xf * self.mix["master_volume"])
            if D["pfl"]:
                q = max(q, a)
        return {"master": [round(m, 3), round(m * 0.97, 3)], "cue": [round(q, 3), round(q * 0.97, 3)]}

    def state(self) -> str:
        with self.lock:
            for d in (0, 1):
                self._advance(d)
            return json.dumps({"sample_rate": 48000, "decks": self.decks, **self.mix, "levels": self._levels(),
                               "midi": self.midi, "output": {"device": None, "buffer_frames": None, "error": None, "load": 0.0, "load_max": 0.0},
                               "seq": self.seq, "time": self._now(), "fake": True})

    def waveform(self, deck: int) -> bytes:
        return self.waves[deck]

    def midi_ports(self) -> list[str]:
        return []

    def connect_midi(self, name: str | None = None) -> bool:
        return False  # no MIDI without the real engine
