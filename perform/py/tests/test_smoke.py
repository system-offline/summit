"""Smoke test for the summit_perform PyO3 module. Run from ~/summit:

    uv run --with pytest pytest perform/py/tests -q

Uses a null audio output (no sound) and opens library files read-only.
"""
import json
import struct
import subprocess
import time
from pathlib import Path

import pytest
import summit_perform

LIBRARY = Path.home() / "Music/Music/Media.localized"


def first_file(ext: str) -> str | None:
    if not LIBRARY.is_dir():
        return None
    out = subprocess.run(["find", str(LIBRARY), "-iname", f"*.{ext}", "-print", "-quit"],
                         capture_output=True, text=True).stdout.strip()
    return out or None


@pytest.fixture
def engine():
    e = summit_perform.Engine(output="null", midi=False)
    yield e
    del e


def state(e):
    return json.loads(e.state())


def wait_ready(e, deck, timeout=60):
    t0 = time.time()
    while time.time() - t0 < timeout:
        d = state(e)["decks"][deck]
        if d["status"] in ("ready", "error"):
            return d
        time.sleep(0.02)
    raise TimeoutError


def test_initial_state_shape(engine):
    s = state(engine)
    assert s["sample_rate"] == 48000
    assert len(s["decks"]) == 2
    d = s["decks"][0]
    for k in ["path", "status", "error", "duration", "position", "playing", "bpm", "rate", "effective_bpm",
              "keylock", "pitch_range", "volume", "eq", "filter", "pfl", "cue_point", "hotcues", "loop",
              "beat_offset"]:
        assert k in d, k
    assert d["status"] == "empty"
    assert d["hotcues"] == [None] * 8
    for k in ["crossfader", "master_volume", "headphone_volume", "cue_mix", "headphone_mode", "levels", "midi",
              "seq", "time"]:
        assert k in s, k
    assert set(s["midi"]) >= {"connected", "port", "recent"}


def test_command_round_trip(engine):
    cmds = [
        {"type": "crossfader", "value": 0.25},
        {"type": "master_volume", "value": 0.7},
        {"type": "headphone_volume", "value": 0.6},
        {"type": "cue_mix", "value": 0.1},
        {"type": "headphone_mode", "mode": "split"},
        {"type": "volume", "deck": 1, "value": 0.4},
        {"type": "eq", "deck": 0, "band": "mid", "value": 0.2},
        {"type": "filter", "deck": 1, "value": 0.8},
        {"type": "pfl", "deck": 0, "on": True},
        {"type": "keylock", "deck": 1, "on": True},
        {"type": "pitch_range", "deck": 0, "percent": 16},
        {"type": "pitch", "deck": 0, "value": 0.5},
    ]
    for c in cmds:
        engine.command(json.dumps(c))
    time.sleep(0.1)
    s = state(engine)
    assert s["crossfader"] == 0.25
    assert s["master_volume"] == 0.7
    assert s["headphone_volume"] == 0.6
    assert s["cue_mix"] == 0.1
    assert s["headphone_mode"] == "split"
    assert s["decks"][1]["volume"] == 0.4
    assert s["decks"][0]["eq"] == {"low": 0.5, "mid": 0.2, "high": 0.5}
    assert s["decks"][1]["filter"] == 0.8
    assert s["decks"][0]["pfl"] is True
    assert s["decks"][1]["keylock"] is True
    assert s["decks"][0]["pitch_range"] == 16
    assert abs(s["decks"][0]["rate"] - 1.08) < 1e-9
    with pytest.raises(ValueError):
        engine.command('{"type": "play", "deck": 2}')
    with pytest.raises(ValueError):
        engine.command('{"type": "nope"}')
    with pytest.raises(ValueError):
        engine.command("not json")


def test_midi_in_shows_why(engine):
    engine.midi_in(bytes([0xB0, 0x00, 0x00]))  # crossfader hard left
    time.sleep(0.05)
    s = state(engine)
    assert s["crossfader"] == 0.0
    last = s["midi"]["recent"][-1]
    assert last["bytes"] == "B0 00 00"
    assert last["command"] == {"type": "crossfader", "value": 0.0}


@pytest.mark.skipif(first_file("mp3") is None, reason="no music library")
def test_load_play_waveform(engine):
    path = first_file("mp3")
    engine.load(0, path, 124.0)
    d = wait_ready(engine, 0)
    assert d["status"] == "ready", d["error"]
    assert d["duration"] > 0
    assert d["bpm"] == 124.0
    assert 0 <= d["beat_offset"] < 60 / 124
    engine.command('{"type": "play", "deck": 0}')
    time.sleep(0.3)
    d = state(engine)["decks"][0]
    assert d["playing"] and d["position"] > 0.1
    w = engine.waveform(0)
    (bps,) = struct.unpack("<I", w[:4])
    assert bps == 150
    assert (len(w) - 4) % 3 == 0
    assert abs((len(w) - 4) / 3 / 150 - d["duration"]) < 0.1
    engine.command('{"type": "hotcue", "deck": 0, "index": 2, "action": "set", "seconds": 12.5}')
    time.sleep(0.05)
    assert state(engine)["decks"][0]["hotcues"][2] == 12.5
    engine.command('{"type": "eject", "deck": 0}')
    time.sleep(0.05)
    assert state(engine)["decks"][0]["status"] == "empty"
