"""Summit: Perform on the Mac: the engine's lifecycle and its HTTP face (/api/perform/*) for the Perform page.

The real engine is the Rust module `summit_perform` (perform/DESIGN.md); until it's built (or with
SUMMIT_PERFORM_FAKE=1) a pure-Python stand-in with the same API runs instead (perform_fake.py), and the page says so.
The engine is made on first use and kept for the life of the server; "Stop audio" drops it (the sound card is let go).

Controller → sound never passes through here: MIDI goes straight into the engine. This module only loads tracks
(path, BPM from Summit's library), forwards the page's commands, and keeps each track's cue point and hot cues in
Summit's database (table perform_cues), restoring them when the track is loaded again.
"""

import json
import os
import threading
import time

from fastapi import APIRouter, Body, Depends, HTTPException, Request
from fastapi.responses import Response

from .sync.api import LOCAL, RELAYED

_lock = threading.RLock()
_engine = None
_info = {"kind": None, "error": None, "started": None}
_tracks: list[str | None] = [None, None]  # Summit track id on each deck
_saved: list = [None, None]  # (track id, cue_point, hotcues) last written for each deck; None while restoring
_restoring = [0, 0]  # load counter per deck; a restore thread gives up when it changes
_loads = [0, 0]


def _local(request: Request) -> None:
    """The engine plays on this Mac's sound card: only the app on this Mac drives it."""
    host = request.client.host if request.client else ""
    if host not in LOCAL or any(h in request.headers for h in RELAYED):
        raise HTTPException(403, "Perform is only available in the Summit app on this Mac.")
    origin = request.headers.get("origin")
    if request.method != "GET" and origin and origin.split("://", 1)[-1].split(":")[0] not in LOCAL:
        raise HTTPException(403, "forbidden")


router = APIRouter(prefix="/api/perform", dependencies=[Depends(_local)])


def _lib():
    from . import server

    if server.lib is None:
        raise HTTPException(503, "library not loaded yet")
    return server.lib


# ---- engine lifecycle ----
def _make():
    if os.environ.get("SUMMIT_PERFORM_FAKE") != "1":
        try:
            import summit_perform
        except ImportError:
            pass
        else:
            # SUMMIT_PERFORM_OUTPUT=null: no sound card (tests, test servers); otherwise the default output device
            return summit_perform.Engine(output=os.environ.get("SUMMIT_PERFORM_OUTPUT") or None), "real"
    from .perform_fake import Engine

    return Engine(), "fake"


def engine(create: bool = True):
    """The engine, made on first use (None if create is False and there's none). An engine that can't start (no
    output device) raises 503 and its message shows on the page."""
    global _engine
    with _lock:
        if _engine is None and create:
            try:
                _engine, kind = _make()
            except Exception as e:
                _info.update(kind=None, error=f"audio engine failed to start: {e}")
                raise HTTPException(503, _info["error"])
            _info.update(kind=kind, error=None, started=time.time())
            threading.Thread(target=_keep_cues, args=(_engine,), daemon=True).start()
            # The real engine watches for a DJControl port by itself (and reconnects when it comes back).
        return _engine


def _keep_cues(eng) -> None:
    """Cues set on the controller are saved even while no page is polling (window closed, another page open)."""
    while _engine is eng:
        try:
            _sync_cues(json.loads(eng.state()))
        except Exception as e:
            print("perform: cue sync:", e)
        time.sleep(1.0)


def stop() -> None:
    global _engine
    with _lock:
        _engine = None
        _info.update(kind=None, started=None)
        for d in (0, 1):
            _tracks[d] = None
            _saved[d] = None
            _restoring[d] += 1


# ---- saved cues (Summit's database, not rekordbox's) ----
def _ensure(con) -> None:
    con.execute("CREATE TABLE IF NOT EXISTS perform_cues (track_id TEXT PRIMARY KEY, cue_point REAL, hotcues TEXT, updated_at REAL)")


def saved_cues(track_id: str) -> tuple[float | None, list]:
    lib = _lib()
    with lib.lock:
        _ensure(lib.con)
        r = lib.con.execute("SELECT cue_point, hotcues FROM perform_cues WHERE track_id=?", (track_id,)).fetchone()
    if not r:
        return None, [None] * 8
    hc = (json.loads(r[1] or "[]") + [None] * 8)[:8]
    return r[0], hc


def _save(track_id: str, cue_point: float | None, hotcues: list) -> None:
    lib = _lib()
    with lib.lock:
        _ensure(lib.con)
        lib.con.execute("INSERT OR REPLACE INTO perform_cues VALUES (?,?,?,?)", (track_id, cue_point, json.dumps(hotcues), time.time()))
        lib.con.commit()


def _round(v):
    return None if v is None else round(float(v), 3)


def _sync_cues(state: dict) -> None:
    """Write a deck's cue point / hot cues when they changed (from the page or the controller)."""
    for d, D in enumerate(state.get("decks", [])[:2]):
        tid = _tracks[d]
        if not tid or _saved[d] is None or _saved[d][0] != tid or D.get("status") != "ready":
            continue
        cur = (tid, _round(D.get("cue_point")), [_round(h) for h in (D.get("hotcues") or [None] * 8)])
        if cur != _saved[d]:
            _saved[d] = cur
            try:
                _save(*cur)
            except Exception as e:
                print("perform: saving cues failed:", e)


def _restore(eng, deck: int, track_id: str, token: int) -> None:
    """Once the deck has decoded the track: put back its hot cues (seek, set) and its cue point, and park there."""
    cue, hot = saved_cues(track_id)
    for _ in range(600):  # up to a minute of decoding
        if _restoring[deck] != token:
            return
        D = json.loads(eng.state())["decks"][deck]
        if D["status"] == "error":
            return
        if D["status"] == "ready":
            break
        time.sleep(0.1)
    else:
        return
    with _lock:
        if _restoring[deck] != token:
            return
        cmd = lambda **c: eng.command(json.dumps({"deck": deck, **c}))
        restored = not D["playing"]
        try:
            if restored:  # restoring moves the playhead: not while it's already playing
                for i, at in enumerate(hot):
                    if at is not None:
                        cmd(type="hotcue", index=i, action="set", seconds=at)
                if cue is not None and abs(cue - (D.get("cue_point") or 0.0)) > 0.01:
                    cmd(type="seek", seconds=cue)
                    cmd(type="cue", down=True)  # stopped away from the cue point: sets it here
                    cmd(type="cue", down=False)
                cmd(type="seek", seconds=cue or 0.0)
        except Exception as e:
            print("perform: restoring cues failed:", e)
    # From here the poll writes changes. Baseline: what's in the database, once the engine shows it (commands reach
    # the audio thread asynchronously); a cue changed meanwhile then differs and is written.
    want = (track_id, _round(cue) if cue is not None else None, [_round(h) for h in hot])
    for _ in range(20 if restored else 1):
        D = json.loads(eng.state())["decks"][deck]
        now = (track_id, _round(D.get("cue_point")), [_round(h) for h in (D.get("hotcues") or [None] * 8)])
        if all(h is None or h == n for h, n in zip(want[2], now[2])) and (cue is None or now[1] == want[1]):
            break
        time.sleep(0.05)
    with _lock:
        if _restoring[deck] == token:
            _saved[deck] = now if not restored else want if cue is not None else (track_id, now[1], want[2])


# ---- endpoints ----
@router.get("/state")
def state():
    """Engine state (DESIGN.md) plus: engine {running, kind real|fake, error} and tracks [id|None ×2]. Never starts
    the engine (the page polls this ~25×/s)."""
    eng = engine(create=False)
    head = {"engine": {"running": eng is not None, **_info}, "tracks": list(_tracks)}
    if eng is None:
        return head
    try:
        s = json.loads(eng.state())
    except Exception as e:
        return head | {"engine": head["engine"] | {"error": f"engine state failed: {e}"}}
    _sync_cues(s)
    return s | head


@router.post("/engine")
def start():
    engine()
    return state()


@router.delete("/engine")
def drop():
    stop()
    return state()


@router.post("/command")
def command(cmd: dict = Body(...)):
    """One command, straight to the engine (the same JSON the controller's map produces)."""
    eng = engine()
    if not isinstance(cmd.get("type"), str):
        raise HTTPException(400, "command needs a type")
    try:
        eng.command(json.dumps(cmd))
    except (ValueError, KeyError, TypeError) as e:
        raise HTTPException(400, f"{cmd.get('type')}: {e}")
    if cmd["type"] == "eject" and cmd.get("deck") in (0, 1):
        with _lock:
            _tracks[cmd["deck"]], _saved[cmd["deck"]] = None, None
            _restoring[cmd["deck"]] += 1
    return {"ok": True}


@router.post("/load")
def load(body: dict = Body(...)):
    """Load a Summit track onto a deck: {deck: 0|1, id}. BPM is rekordbox's where it has one (as in the rest of the
    app), else Summit's; the saved cue point and hot cues come back once the track is decoded."""
    deck, tid = body.get("deck"), body.get("id")
    if deck not in (0, 1):
        raise HTTPException(400, "deck must be 0 or 1")
    lib = _lib()
    with lib.lock:
        r = lib.rows.get(tid)
        rb = lib.rb.get(tid, {}).get("bpm")
    if not r:
        raise HTTPException(404, f"no track {tid!r}")
    path = r["path"]
    if r["missing"] or not os.path.isfile(path):
        raise HTTPException(404, f"file not found: {path}")
    bpm = float(rb or r["bpm"] or 0) or None
    eng = engine()
    with _lock:
        _restoring[deck] += 1
        token = _restoring[deck]
        _tracks[deck], _saved[deck] = tid, None
        try:
            eng.load(deck, path, bpm)
        except Exception as e:
            _tracks[deck] = None
            raise HTTPException(500, f"load failed: {e}")
    threading.Thread(target=_restore, args=(eng, deck, tid, token), daemon=True).start()
    return {"ok": True, "deck": deck, "id": tid, "bpm": bpm, "key": r["key"], "path": path}


@router.get("/waveform/{deck}")
def waveform(deck: int):
    """u32 LE bins per second, then (low, mid, high) u8 per bin for the whole track; empty until decoded."""
    if deck not in (0, 1):
        raise HTTPException(400, "deck must be 0 or 1")
    eng = engine(create=False)
    data = bytes(eng.waveform(deck)) if eng is not None else b""
    return Response(data, media_type="application/octet-stream", headers={"Cache-Control": "no-store"})


@router.get("/cues/{track_id}")
def cues(track_id: str):
    cue, hot = saved_cues(track_id)
    return {"cue_point": cue, "hotcues": hot}


@router.put("/cues/{track_id}")
def put_cues(track_id: str, body: dict = Body(...)):
    """Save a track's cue point and 8 hot cues ({cue_point: s|null, hotcues: [s|null ×≤8]}): the native Mac app runs
    the engine in-process and writes them here whenever they change. Summit's database only, never rekordbox's."""
    lib = _lib()
    with lib.lock:
        known = track_id in lib.rows
    if not known:
        raise HTTPException(404, f"no track {track_id!r}")
    hot = body.get("hotcues", [None] * 8)
    if not isinstance(hot, list) or len(hot) > 8:
        raise HTTPException(400, "hotcues must be a list of up to 8 times (seconds or null)")
    cue = body.get("cue_point")
    try:
        cue = _round(cue) if cue is not None else None
        hot = [_round(h) if h is not None else None for h in hot] + [None] * (8 - len(hot))
    except (TypeError, ValueError):
        raise HTTPException(400, "cue_point and hotcues must be numbers (seconds) or null")
    if any(v is not None and (v != v or v < 0) for v in [cue, *hot]):
        raise HTTPException(400, "cue times must be zero or more seconds")
    _save(track_id, cue, hot)
    return {"cue_point": cue, "hotcues": hot}


@router.get("/track/{track_id}")
def track(track_id: str):
    """What the native app needs to load a track into its in-process engine: the file path (read-only), the BPM
    (rekordbox's where it has one, as /load does), the key, whether the file is there, and the saved cues."""
    lib = _lib()
    with lib.lock:
        r = lib.rows.get(track_id)
        rb = lib.rb.get(track_id, {}).get("bpm")
    if not r:
        raise HTTPException(404, f"no track {track_id!r}")
    path = r["path"]
    cue, hot = saved_cues(track_id)
    return {"id": track_id, "path": path, "exists": not r["missing"] and os.path.isfile(path),
            "bpm": float(rb or r["bpm"] or 0) or None, "key": r["key"], "cue_point": cue, "hotcues": hot}


@router.get("/midi")
def midi():
    eng = engine(create=False)
    if eng is None:
        return {"running": False, "ports": [], "connected": False, "port": None}
    try:
        ports = list(eng.midi_ports())
    except Exception as e:
        return {"running": True, "ports": [], "error": str(e)}
    m = json.loads(eng.state()).get("midi", {})
    return {"running": True, "ports": ports, "connected": bool(m.get("connected")), "port": m.get("port")}


@router.post("/midi/connect")
def midi_connect(body: dict = Body(default={})):
    """{name}: a port from /midi, or null for the first DJControl."""
    eng = engine()
    try:
        ok = eng.connect_midi(body.get("name"))
    except Exception as e:
        raise HTTPException(400, f"couldn't connect: {e}")
    return midi() | {"ok": bool(ok)}


@router.get("/genres")
def genres():
    """Genre per track id for the browser's Genre column: rekordbox's Genre (from the collection export Summit keeps), else
    the file's genre tag."""
    lib = _lib()
    with lib.lock:
        out = {i: r["genre"] for i, r in lib.rows.items() if r.get("genre")}
        for r in lib.con.execute("SELECT track_id, attrs FROM rb_tracks"):
            g = json.loads(r[1]).get("Genre")
            if g:
                out[r[0]] = g
    return out
