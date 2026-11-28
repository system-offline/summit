"""rekordbox's side of the library: its track info, read from a collection export (rekordbox: File → Export Collection
in xml format).

What rekordbox 7 does with summit.xml (tested by exporting its collection before and after an import): for a track
already in the collection it asks "load information in the tag of the library being imported?". Yes copies the XML's
track fields over its own, and resets the ones that are missing (rating, play count). So the export writes rekordbox's
own attributes for every track it knows, and Summit's tags only for tracks it doesn't. It never writes POSITION_MARK or
TEMPO, so rekordbox keeps its own cues and grids.
"""

import json
import time
import unicodedata
import xml.etree.ElementTree as ET
from pathlib import Path
from urllib.parse import unquote

DEFAULT_PATH = Path.home() / "Documents/rekordbox.xml"


def norm(path: str) -> str:
    """A path as a matching key: NFC, and case-folded, since the Mac's disk ignores case. Music.app recapitalises
    folders (deadmau5 → Deadmau5) while rekordbox keeps the old spelling, which still opens the same file."""
    return unicodedata.normalize("NFC", path).casefold()


def path_of(location: str) -> str:
    return norm(unquote(location.removeprefix("file://localhost")))


# ---- settings ----
def get(con, key: str, default=None):
    r = con.execute("SELECT val FROM rb_meta WHERE key=?", (key,)).fetchone()
    return json.loads(r[0]) if r else default


def put(con, key: str, val) -> None:
    con.execute("INSERT OR REPLACE INTO rb_meta VALUES (?,?)", (key, json.dumps(val)))


# ---- import ----
SKIP_FOLDERS = {"summit"}  # Summit's own export (export.py), if it was dragged into rekordbox: already Summit's


def import_collection(con, path: str | None = None) -> dict:
    """Read a rekordbox collection export: every track's attributes, matched to Summit's by file path, and its
    playlists (folders kept as a path), stored read-only in rb_meta "playlists" for the Playlists page."""
    src = Path(path or get(con, "path") or DEFAULT_PATH).expanduser()
    if not src.exists():
        raise FileNotFoundError(f"{src} not found: in rekordbox, File → Export Collection in xml format")
    by_path = {norm(r[0]): r[1] for r in con.execute("SELECT path, id FROM tracks WHERE missing=0")}
    rows, total, by_key = [], 0, {}
    playlists, stack, in_pl = [], [], False  # stack: the folder NODEs we're inside (the root NODE included)
    for ev, el in ET.iterparse(src, events=("start", "end")):
        if el.tag == "PLAYLISTS":
            in_pl = ev == "start"
        elif el.tag == "NODE" and in_pl:
            if ev == "start":
                stack.append(el)
                continue
            stack.pop()
            if el.get("Type") == "1":  # a playlist: its tracks by collection TrackID (KeyType 0) or Location (1)
                folders = [n.get("Name") for n in stack[1:]]  # without the ROOT node
                if not (folders and folders[0].lower() in SKIP_FOLDERS):
                    loc = el.get("KeyType") == "1"
                    keys = [t.get("Key") for t in el.findall("TRACK")]
                    paths = [path_of(k) if loc else by_key.get(k) for k in keys]
                    playlists.append({"name": el.get("Name") or "", "folders": folders, "total": len(keys),
                                      "ids": [by_path[p] for p in paths if p in by_path]})
            el.clear()
        elif el.tag == "TRACK" and ev == "end" and el.get("Location") is not None:
            total += 1
            p = path_of(el.get("Location"))
            by_key[el.get("TrackID")] = p
            tid = by_path.get(p)
            if tid:
                rows.append((tid, json.dumps(dict(el.attrib))))
            el.clear()
    con.execute("DELETE FROM rb_tracks")
    con.executemany("INSERT OR REPLACE INTO rb_tracks VALUES (?,?)", rows)
    put(con, "playlists", playlists)
    put(con, "path", str(src))
    put(con, "mtime", src.stat().st_mtime)
    put(con, "imported", time.time())
    con.commit()
    return {"path": str(src), "tracks": total, "matched": len(rows), "playlists": len(playlists)}


def playlists(con) -> list[dict]:
    """rekordbox's playlists from the last import: [{name, folders, total, ids}] (ids: Summit tracks only)."""
    return get(con, "playlists", []) or []


_dates: dict = {"key": None, "by_path": {}}


def dates_added(con) -> dict[str, float]:
    """{normalised file path: rekordbox's DateAdded as a timestamp} from the collection export (read only, cached
    until the file changes). Empty if there's no export."""
    import datetime
    import xml.etree.ElementTree as ET

    src = Path(get(con, "path") or DEFAULT_PATH).expanduser()
    try:
        key = (str(src), src.stat().st_mtime)
    except OSError:
        return {}
    if _dates["key"] != key:
        out = {}
        for _, el in ET.iterparse(src):
            if el.tag == "TRACK" and el.get("Location") and el.get("DateAdded"):
                try:
                    out[path_of(el.get("Location"))] = datetime.datetime.strptime(el.get("DateAdded"), "%Y-%m-%d").timestamp()
                except ValueError:
                    pass
            el.clear()
        _dates.update(key=key, by_path=out)
    return _dates["by_path"]


def stale(con) -> bool:
    """The export file changed since it was imported."""
    p = get(con, "path")
    return bool(p) and Path(p).exists() and Path(p).stat().st_mtime != get(con, "mtime")


def status(con) -> dict:
    p = get(con, "path") or str(DEFAULT_PATH)
    exists = Path(p).exists()
    return {"path": p, "exists": exists, "exported": Path(p).stat().st_mtime if exists else None,
            "imported": get(con, "imported"), "stale": stale(con),
            "matched": con.execute("SELECT COUNT(*) FROM rb_tracks").fetchone()[0], "playlists": len(playlists(con))}
