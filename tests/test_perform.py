"""Summit: Perform's HTTP side (perform.py) against the stand-in engine (perform_fake.py): loading from Summit's
library, commands, state, waveform bytes, saved hot cues coming back on the next load, Stop audio, errors.
Scratch database and scratch files: never touches data/, the music library or rekordbox.

Run: uv run --with pytest pytest tests
"""

import asyncio
import json
import struct
import time
from urllib.parse import urlencode

import pytest

from summit import db, perform, server


class Client:
    """Just enough of an HTTP client to call the ASGI app in-process (no httpx needed)."""

    def __init__(self, app, client=("127.0.0.1", 50000)):
        self.app, self.client = app, client

    def request(self, method, path, body=None):
        path, _, query = path.partition("?")
        data = json.dumps(body).encode() if body is not None else b""
        headers = [(b"content-type", b"application/json")] if body is not None else []
        scope = {"type": "http", "asgi": {"version": "3.0"}, "http_version": "1.1", "method": method, "path": path,
                 "raw_path": path.encode(), "query_string": query.encode(), "headers": headers, "scheme": "http",
                 "server": ("127.0.0.1", 8766), "client": self.client, "root_path": ""}
        out = {"status": 0, "body": b""}

        async def run():
            sent, done = [False], asyncio.Event()

            async def receive():
                if sent[0]:
                    await done.wait()
                    return {"type": "http.disconnect"}
                sent[0] = True
                return {"type": "http.request", "body": data, "more_body": False}

            async def send(msg):
                if msg["type"] == "http.response.start":
                    out["status"] = msg["status"]
                elif msg["type"] == "http.response.body":
                    out["body"] += msg.get("body", b"")
                    if not msg.get("more_body"):
                        done.set()

            await self.app(scope, receive, send)
            done.set()

        asyncio.run(run())
        return out["status"], out["body"]

    def get(self, path):
        return self.request("GET", path)

    def post(self, path, body=None):
        return self.request("POST", path, body if body is not None else {})

    def json(self, method, path, body=None):
        status, raw = self.request(method, path, body if method != "GET" else None)
        assert status == 200, (status, raw)
        return json.loads(raw)


@pytest.fixture
def env(tmp_path, monkeypatch):
    monkeypatch.setenv("SUMMIT_PERFORM_FAKE", "1")
    monkeypatch.setattr(db, "DB_PATH", tmp_path / "summit.db")
    monkeypatch.setattr(db, "DATA", tmp_path)
    lib = server.Library()
    monkeypatch.setattr(server, "lib", lib)
    for i, bpm in (("a", 124.0), ("b", 128.0)):
        f = tmp_path / f"{i}.mp3"
        f.write_bytes(b"\0" * 1024)  # not real audio: the stand-in only checks it can open it
        lib.con.execute("INSERT INTO tracks(id, path, artist, title, duration, bpm, key, genre, missing) VALUES (?,?,?,?,?,?,?,?,0)",
                        (i, str(f), "Artist", i.upper(), 200, bpm, "8A", "House"))
    lib.con.execute("INSERT INTO tracks(id, path, artist, title, duration, missing) VALUES ('gone', '/nowhere/x.mp3', 'A', 'Gone', 200, 0)")
    lib.con.commit()
    lib.reload()
    perform.stop()
    yield Client(server.app)
    perform.stop()


def wait_ready(c, deck):
    for _ in range(100):
        s = c.json("GET", "/api/perform/state")
        if s["decks"][deck]["status"] == "error" or (s["decks"][deck]["status"] == "ready" and perform._saved[deck] is not None):
            return s  # decoded, and its saved cues restored
        time.sleep(0.05)
    raise AssertionError("deck never got ready")


def test_state_does_not_start_engine(env):
    s = env.json("GET", "/api/perform/state")
    assert s["engine"]["running"] is False and s["tracks"] == [None, None] and "decks" not in s
    s = env.json("POST", "/api/perform/engine")
    assert s["engine"]["running"] and s["engine"]["kind"] == "fake" and len(s["decks"]) == 2


def test_load_play_commands_and_waveform(env):
    r = env.json("POST", "/api/perform/load", {"deck": 0, "id": "a"})
    assert r["bpm"] == 124.0 and r["key"] == "8A"
    s = wait_ready(env, 0)
    assert s["tracks"] == ["a", None] and s["decks"][0]["status"] == "ready" and s["decks"][0]["bpm"] == 124.0
    env.json("POST", "/api/perform/command", {"type": "play", "deck": 0})
    env.json("POST", "/api/perform/command", {"type": "pitch", "deck": 0, "value": 1.0})
    env.json("POST", "/api/perform/command", {"type": "crossfader", "value": 0.2})
    env.json("POST", "/api/perform/command", {"type": "headphone_mode", "mode": "split"})
    time.sleep(0.1)
    s = env.json("GET", "/api/perform/state")
    d = s["decks"][0]
    assert d["playing"] and d["position"] > 0 and abs(d["rate"] - 1.08) < 1e-9 and abs(d["effective_bpm"] - 133.92) < 1e-6
    assert s["crossfader"] == 0.2 and s["headphone_mode"] == "split" and isinstance(s["time"], float)
    status, raw = env.get("/api/perform/waveform/0")
    bps = struct.unpack("<I", raw[:4])[0]
    assert status == 200 and bps > 0 and (len(raw) - 4) % 3 == 0 and (len(raw) - 4) // 3 >= bps * 10


def test_bad_commands_are_400(env):
    assert env.post("/api/perform/command", {"type": "warp", "deck": 0})[0] == 400
    assert env.post("/api/perform/command", {"deck": 0})[0] == 400
    assert env.post("/api/perform/load", {"deck": 2, "id": "a"})[0] == 400
    assert env.post("/api/perform/load", {"deck": 0, "id": "nope"})[0] == 404
    status, raw = env.post("/api/perform/load", {"deck": 0, "id": "gone"})
    assert status == 404 and b"file not found" in raw


def test_hot_cues_saved_and_restored(env):
    env.json("POST", "/api/perform/load", {"deck": 1, "id": "b"})
    wait_ready(env, 1)
    cmd = lambda **c: env.json("POST", "/api/perform/command", {"deck": 1, **c})
    cmd(type="seek", seconds=32.0)
    cmd(type="hotcue", index=0, action="set")
    cmd(type="seek", seconds=64.0)
    cmd(type="hotcue", index=3, action="set")
    cmd(type="seek", seconds=16.0)
    cmd(type="cue", down=True)  # stopped away from the cue point: sets it
    cmd(type="cue", down=False)
    env.json("GET", "/api/perform/state")  # the poll writes what changed
    saved = env.json("GET", "/api/perform/cues/b")
    assert saved["cue_point"] == 16.0 and saved["hotcues"][0] == 32.0 and saved["hotcues"][3] == 64.0

    cmd(type="eject")
    assert env.json("GET", "/api/perform/state")["tracks"][1] is None
    env.json("POST", "/api/perform/load", {"deck": 0, "id": "b"})  # the other deck this time
    for _ in range(100):
        d = env.json("GET", "/api/perform/state")["decks"][0]
        if d["hotcues"][3] is not None:
            break
        time.sleep(0.05)
    assert d["hotcues"][0] == 32.0 and d["hotcues"][3] == 64.0 and d["cue_point"] == 16.0
    assert abs(d["position"] - 16.0) < 0.01 and not d["playing"]  # parked on the cue point


def test_stop_audio_drops_engine(env):
    env.json("POST", "/api/perform/load", {"deck": 0, "id": "a"})
    s = env.json("DELETE", "/api/perform/engine")
    assert s["engine"]["running"] is False and s["tracks"] == [None, None]
    status, raw = env.get("/api/perform/waveform/0")
    assert status == 200 and raw == b""


def test_midi_and_genres(env):
    m = env.json("GET", "/api/perform/midi")
    assert m["running"] is False
    m = env.json("POST", "/api/perform/midi/connect", {"name": None})
    assert m["running"] and m["connected"] is False and m["ports"] == []
    assert env.json("GET", "/api/perform/genres")["a"] == "House"


def test_only_this_mac(env):
    remote = Client(server.app, client=("192.168.1.20", 50000))
    assert remote.get("/api/perform/state")[0] == 403


# ---- the real engine (summit_perform), silent: no sound card ----
def _wav(path, seconds=20.0, rate=44100, bpm=120.0):
    """A click track with a hum under it: real audio for the decoder, made here (never a library file)."""
    import math
    import wave

    frames = bytearray()
    beat = 60.0 / bpm
    for n in range(int(seconds * rate)):
        t = n / rate
        ph = t % beat
        v = 0.3 * math.sin(2 * math.pi * 55 * t) + (0.6 * math.sin(2 * math.pi * 1000 * t) * math.exp(-ph * 40))
        s = int(max(-1, min(1, v)) * 32000)
        frames += s.to_bytes(2, "little", signed=True) * 2
    with wave.open(str(path), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(bytes(frames))


@pytest.fixture
def real(env, tmp_path, monkeypatch):
    pytest.importorskip("summit_perform")
    monkeypatch.delenv("SUMMIT_PERFORM_FAKE")
    monkeypatch.setenv("SUMMIT_PERFORM_OUTPUT", "null")
    from summit import server as srv

    f = tmp_path / "click.wav"
    _wav(f)
    srv.lib.con.execute("INSERT INTO tracks(id, path, artist, title, duration, bpm, key, missing) VALUES ('w', ?, 'Me', 'Click', 20, 120, '8A', 0)", (str(f),))
    srv.lib.con.commit()
    srv.lib.reload()
    perform.stop()
    yield env
    perform.stop()


def test_real_engine_load_waveform_and_cues(real):
    s = real.json("POST", "/api/perform/engine")
    assert s["engine"]["kind"] == "real" and s["output"]["device"] == "null"
    real.json("POST", "/api/perform/load", {"deck": 0, "id": "w"})
    s = wait_ready(real, 0)
    d = s["decks"][0]
    assert d["status"] == "ready" and abs(d["duration"] - 20) < 0.1 and d["bpm"] == 120
    status, raw = real.get("/api/perform/waveform/0")
    bps = struct.unpack("<I", raw[:4])[0]
    bins = (len(raw) - 4) // 3
    assert bps > 0 and abs(bins - 20 * bps) <= 2 and max(raw[4:]) > 50  # real peaks, not silence
    cmd = lambda **c: real.json("POST", "/api/perform/command", {"deck": 0, **c})
    cmd(type="hotcue", index=2, action="set", seconds=4.0)
    cmd(type="seek", seconds=8.0)
    time.sleep(0.05)
    cmd(type="cue", down=True)
    cmd(type="cue", down=False)
    time.sleep(0.05)
    real.json("GET", "/api/perform/state")
    saved = real.json("GET", "/api/perform/cues/w")
    assert abs(saved["hotcues"][2] - 4.0) < 0.01 and abs(saved["cue_point"] - 8.0) < 0.05
    cmd(type="eject")
    real.json("POST", "/api/perform/load", {"deck": 1, "id": "w"})
    wait_ready(real, 1)
    for _ in range(40):
        d = real.json("GET", "/api/perform/state")["decks"][1]
        if d["hotcues"][2] is not None and abs(d["position"] - 8.0) < 0.05:
            break
        time.sleep(0.05)
    assert abs(d["hotcues"][2] - 4.0) < 0.01 and abs(d["cue_point"] - 8.0) < 0.05 and not d["playing"]
    assert real.post("/api/perform/command", {"type": "eq", "deck": 0, "band": "bass", "value": 1})[0] == 400


def test_put_cues_and_track_info(env):
    """The native Mac app saves cues itself (PUT) and resolves path + BPM + saved cues before loading (GET track)."""
    r = env.json("PUT", "/api/perform/cues/a", {"cue_point": 12.34567, "hotcues": [1.0, None, 30.5]})
    assert r == {"cue_point": 12.346, "hotcues": [1.0, None, 30.5] + [None] * 5}
    assert env.json("GET", "/api/perform/cues/a") == r
    t = env.json("GET", "/api/perform/track/a")
    assert t["exists"] and t["path"].endswith("a.mp3") and t["bpm"] == 124.0 and t["key"] == "8A"
    assert t["cue_point"] == 12.346 and t["hotcues"][2] == 30.5
    env.json("PUT", "/api/perform/cues/a", {"cue_point": None, "hotcues": [None] * 8})
    assert env.json("GET", "/api/perform/cues/a") == {"cue_point": None, "hotcues": [None] * 8}
    assert env.json("GET", "/api/perform/track/gone")["exists"] is False
    assert env.request("PUT", "/api/perform/cues/nope", {"cue_point": 1.0})[0] == 404
    assert env.request("PUT", "/api/perform/cues/a", {"hotcues": [1.0] * 9})[0] == 400
    assert env.request("PUT", "/api/perform/cues/a", {"cue_point": "x"})[0] == 400
    assert env.request("PUT", "/api/perform/cues/a", {"cue_point": -1})[0] == 400
    assert env.get("/api/perform/track/nope")[0] == 404
    remote = Client(server.app, client=("192.168.1.20", 50000))
    assert remote.request("PUT", "/api/perform/cues/a", {"cue_point": 1.0})[0] == 403
