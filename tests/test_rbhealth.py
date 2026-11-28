"""rbhealth on a scratch copy of rekordbox's library, broken on purpose: renamed files are found again, a missing
entry whose file already has a second entry merges into it, an existing duplicate is collected, cues survive, and a
second fix changes nothing. Never touches the real library (the copy lives in tmp_path). Skipped without rekordbox.

Run: uv run --with pytest pytest tests
"""

import os
import shutil
from collections import Counter
from pathlib import Path

import pytest

from summit import rbguard, rbhealth


def _real_db():
    try:
        return rbguard.db_path()
    except Exception:
        return None


@pytest.fixture
def copy(tmp_path, monkeypatch):
    src = _real_db()
    if not src or not src.exists():
        pytest.skip("no rekordbox library on this machine")
    lib = tmp_path / "rb"
    lib.mkdir()
    for f in list(src.parent.glob(src.name + "*")) + [src.parent / "masterPlaylists6.xml"]:
        if f.exists():
            shutil.copy2(f, lib / f.name)
    db = lib / src.name
    monkeypatch.setattr(rbguard, "db_path", lambda: db)
    monkeypatch.setattr(rbguard, "BACKUPS", tmp_path / "backups")
    monkeypatch.setattr(rbguard, "LOCK_FILE", tmp_path / "lock.json")
    monkeypatch.setattr(rbguard, "LOG_FILE", tmp_path / "log.jsonl")
    monkeypatch.setattr(rbguard, "running", lambda: False)
    import pyrekordbox.masterdb.database as pdb

    monkeypatch.setattr(pdb, "get_rekordbox_pid", lambda: 0)  # the copy may be written while rekordbox runs
    rbguard.set_locked(False)  # the scratch lock only (LOCK_FILE is in tmp_path)
    return db


def _open(db):
    return rbguard._open(db)


def test_fix_on_a_broken_copy(copy):
    M = rbguard.models()
    d = _open(copy)
    rows = [c for c in d.query(M.DjmdContent) if c.FolderPath and c.FolderPath.startswith("/") and os.path.exists(c.FolderPath)
            and c.Length]
    by_path = Counter(c.FolderPath for c in rows)
    rows = [c for c in rows if by_path[c.FolderPath] == 1]
    assert len(rows) > 10
    files = [(c.FolderPath, float(c.Length)) for c in rows]
    renamed, a, b, c_dup, a2 = rows[:3], rows[3], rows[4], rows[5], rows[6]
    truth = {str(c.ID): c.FolderPath for c in renamed}
    for c in renamed:  # what Music.app does: another folder, and the file had an "Artist - " prefix
        name = c.FolderPath.rsplit("/", 1)[1]
        c.FolderPath = f"/nonexistent/Unknown Artist/Unknown Album/Someone - {name}"
    # b's file went missing; the file it is now (a's path, same length) already has entry a
    b.FolderPath, b.Length = "/nonexistent/old/" + a.FolderPath.rsplit("/", 1)[1], a.Length
    c_dup.FolderPath = a2.FolderPath  # two entries for one file
    cues_before = d.query(M.DjmdCue).count()
    A, B, C, A2 = (str(x.ID) for x in (a, b, c_dup, a2))
    a_path, a2_path = rows[3].FolderPath, a2.FolderPath
    d.commit()
    d.close()

    with rbguard.snapshot() as s:
        plan = rbhealth._analyze(s, rbhealth.Index(files))
    acts = {m["id"]: m for m in plan["missing"]}
    for i, p in truth.items():
        assert acts[i]["action"] == "relocate" and acts[i]["new"] == p
    assert acts[B]["action"] == "merge" and acts[B]["other"]["id"] == A
    assert any(dd["path"] == a2_path for dd in plan["duplicates"])

    res = rbhealth.fix(files)
    assert res["relocated"] >= 3 and res["merged"] >= 1 and res["duplicates_collected"] >= 1, res
    assert (rbguard.BACKUPS / res["backup"]).exists()

    d = _open(copy)
    now = {str(c.ID): c for c in d.query(M.DjmdContent)}
    for i, p in truth.items():
        assert now[i].FolderPath == p
    assert now[B].FolderPath == a_path
    pl = next(p for p in d.get_playlist() if p.Name == rbhealth.DUP_PLAYLIST)
    queued = {str(s.ContentID) for s in d.query(M.DjmdSongPlaylist).filter(M.DjmdSongPlaylist.PlaylistID == pl.ID)}
    assert A in queued and B not in queued
    assert len(queued & {C, A2}) == 1  # exactly one of the pair is queued, never both
    assert d.query(M.DjmdCue).count() == cues_before
    d.close()

    rbguard.set_locked(False)  # the scratch lock again (write() re-locks only with once=True; it stays open here)
    again = rbhealth.fix(files)
    assert again.get("unchanged"), again  # nothing left to do, and nothing queued twice


def test_locked_fix_is_a_noop(copy):
    rbguard.set_locked(True)
    assert rbhealth.fix([]).get("noop")


def test_name_keys():
    k = rbhealth._keys
    assert k("Diplo - Bubble Up (Clean Extended).mp3") & k("Bubble Up (Clean Extended).mp3")
    assert k("Bulletproof.mp3") & k("01 Bulletproof.mp3")
    assert k("Lavender Haze.mp3") & k("Lavender Haze 1.mp3")
    assert not (k("Bubble Up.mp3") & k("Bubble Up.wav"))


def test_paths_match_ignoring_case():
    """Music.app recapitalises folders (deadmau5 → Deadmau5); rekordbox keeps the old spelling of the same file."""
    from summit import rbsync, rekordbox

    a, b = "/Users/x/Music/deadmau5/01 Arguru.m4a", "/Users/x/Music/Deadmau5/01 Arguru.m4a"
    assert rbhealth._same(a) == rbhealth._same(b)
    assert rekordbox.norm(a) == rekordbox.norm(b) == rbsync.norm(b)
    assert rekordbox.norm("/x/Beyoncé.mp3") == rekordbox.norm("/x/Beyoncé.mp3")  # NFD vs NFC
