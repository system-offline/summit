"""rekordbox library health: tracks whose file is missing (moved or renamed, e.g. by Music.app's "Keep Music Media
folder organized"), with the file they most likely are now; duplicate entries for one file; and Summit tracks
rekordbox doesn't have (they get no My Tags).

Reading goes through rbguard.snapshot(); fixing through rbguard.write() (a backup first, nothing while locked or
while rekordbox runs). A fix never deletes a rekordbox entry: a missing entry is pointed at its file (cues, playlists,
play count and history stay with it); where rekordbox already has a second entry for that file, the second one's
playlist memberships move to the first and it goes into the "Duplicates – remove" playlist, for Remove from
Collection in rekordbox. The same analysis (`_analyze`) decides both what the app shows and what a fix does.
"""

import os
import re
import time
import unicodedata
from collections import Counter, defaultdict

from . import rbguard

DUP_PLAYLIST = "Duplicates – remove"
DUR_TOLERANCE = 3  # seconds: a candidate file this far from rekordbox's length is a different track


def _nfc(s: str) -> str:
    return unicodedata.normalize("NFC", s or "")


def _same(path: str) -> str:
    """Two paths to one file compare equal: the Mac's disk ignores case (Music.app recapitalises folders)."""
    return _nfc(path).casefold()


def _key(name: str) -> tuple[str, str]:
    """A file name with the parts Music.app changes stripped: a leading track number, a trailing " 1"."""
    base, ext = os.path.splitext(_nfc(name).lower())
    base = re.sub(r"^\d{1,3}[\s.\-_]+", "", base)
    base = re.sub(r"\s+\d$", "", base).strip()
    return base, ext


def _keys(name: str) -> set:
    """Also without an "Artist - " prefix, which Music.app drops when the artist is in the artist tag."""
    base, ext = os.path.splitext(_nfc(name))
    keys = {_key(name)}
    if " - " in base:
        keys.add(_key(base.split(" - ", 1)[1] + ext))
    return keys


class Index:
    """Summit's library files, by name (exact and loosened), with their durations."""

    def __init__(self, files: list[tuple[str, float | None]]):
        self.dur = {}
        self.exact, self.loose = defaultdict(set), defaultdict(set)
        for path, dur in files:
            p = _nfc(path)
            self.dur[p] = dur
            name = p.rsplit("/", 1)[-1]
            self.exact[name.lower()].add(p)
            for k in _keys(name):
                self.loose[k].add(p)

    def candidates(self, old: str, length: float | None) -> list[str]:
        name = _nfc(old).rsplit("/", 1)[-1]
        found = {p for p in self.exact.get(name.lower(), set()) if _same(p) != _same(old)}
        if not found:
            found = set().union(*(self.loose.get(k, set()) for k in _keys(name)))
        found = {p for p in found if os.path.exists(p)}
        if length:
            found = {p for p in found if not self.dur.get(p) or abs(self.dur[p] - length) <= DUR_TOLERANCE}
        same_dir = os.path.dirname(old)
        return sorted(found, key=lambda p: ("[do not use]" in p.lower(), abs((self.dur.get(p) or length or 0) - (length or 0)),
                                            os.path.dirname(p) != same_dir, len(p)))


def _local(path: str | None) -> bool:
    return bool(path) and path.startswith("/")


def _analyze(db, index: Index) -> dict:
    """What's wrong and what a fix would do, from an open rekordbox library (a snapshot, or the live one in a write)."""
    M = rbguard.models()
    contents = db.query(M.DjmdContent).all()
    cues = Counter(str(c.ContentID) for c in db.query(M.DjmdCue.ContentID))
    pls = Counter(str(s.ContentID) for s in db.query(M.DjmdSongPlaylist.ContentID))
    dup_pl = next((p for p in db.query(M.DjmdPlaylist).filter(M.DjmdPlaylist.Name == DUP_PLAYLIST)), None)
    in_dup = {str(s.ContentID) for s in db.query(M.DjmdSongPlaylist).filter(M.DjmdSongPlaylist.PlaylistID == dup_pl.ID)} if dup_pl else set()

    def info(c) -> dict:
        i = str(c.ID)
        return {"id": i, "title": c.Title or "", "artist": (c.Artist.Name if c.Artist else "") or "", "path": c.FolderPath,
                "cues": cues[i], "playlists": pls[i], "plays": int(c.DJPlayCount or 0), "added": str(c.created_at or "")[:10],
                "in_dup_playlist": i in in_dup}

    def keeper_first(group: list) -> list:
        """The entry with the most of your work stays. One already in the duplicates playlist is never the keeper:
        it's queued for removal, and picking it would queue the other one too."""
        return sorted(group, key=lambda c: (str(c.ID) in in_dup, -cues[str(c.ID)], -pls[str(c.ID)], -int(c.DJPlayCount or 0),
                                            str(c.created_at or "")))

    by_path = defaultdict(list)
    for c in contents:
        if _local(c.FolderPath):
            by_path[_same(c.FolderPath)].append(c)
    missing, claimed = [], set()
    for c in contents:
        if not _local(c.FolderPath) or os.path.exists(c.FolderPath):
            continue
        cands = index.candidates(c.FolderPath, float(c.Length) if c.Length else None)
        row = info(c) | {"candidates": cands[:4], "action": None, "new": None, "other": None}
        if not cands:
            row["reason"] = "not found in the Music library"
        else:
            new = cands[0]
            others = [o for o in by_path.get(_same(new), []) if str(o.ID) != str(c.ID)]
            if _same(new) in claimed:
                row["reason"] = "another missing entry matches the same file"
            else:
                claimed.add(_same(new))
                row |= {"new": new, "action": "merge" if others else "relocate",
                        "reason": ("rekordbox already has an entry for this file: it joins this one" if others else "moved or renamed")
                        + (f" · {len(cands)} possible files, closest picked" if len(cands) > 1 else "")}
                if others:
                    row["other"] = info(others[0])
        missing.append(row)
    dups = []
    for group in by_path.values():
        if len(group) > 1 and os.path.exists(group[0].FolderPath):
            g = keeper_first(group)
            dups.append({"path": g[0].FolderPath, "keep": info(g[0]), "extra": [info(c) for c in g[1:]],
                         "warn": "every entry for this file is in the duplicates playlist: keep one" if str(g[0].ID) in in_dup else None})
    return {"total": len(contents), "streaming": sum(1 for c in contents if c.FolderPath and not _local(c.FolderPath)),
            "missing": missing, "duplicates": dups, "paths": set(by_path), "dup_playlist": len(in_dup)}


def scan(files: list[tuple[str, float | None]], summit_tracks: list[dict]) -> dict:
    """The app's view. summit_tracks: [{id, path, artist, title}] from Summit's library, to list what rekordbox lacks."""
    with rbguard.snapshot() as db:
        res = _analyze(db, Index(files))
    paths = res.pop("paths")
    absent = [t for t in summit_tracks if _same(t["path"]) not in paths]
    res["not_in_rb"] = len(absent)
    res["not_in_rb_list"] = [{k: t[k] for k in ("id", "artist", "title")} for t in absent[:300]]
    res["fixable"] = sum(1 for m in res["missing"] if m["action"]) + sum(1 for d in res["duplicates"] for e in d["extra"] if not e["in_dup_playlist"])
    res["at"] = time.time()
    return res


def fix(files: list[tuple[str, float | None]], ids: list[str] | None = None) -> dict:
    """Apply what scan proposes (only for these rekordbox entry ids, if given), in one guarded write."""
    index = Index(files)
    want = set(ids) if ids else None
    return rbguard.write("fix missing files and duplicates", lambda db: _apply(db, index, want))


def _apply(db, index: Index, want: set | None) -> dict:
    M = rbguard.models()
    plan = _analyze(db, index)
    rows = {str(c.ID): c for c in db.query(M.DjmdContent)}
    stats = {"relocated": 0, "merged": 0, "duplicates_collected": 0, "playlist_entries_moved": 0}
    collect = []

    def take_over(keep, extra) -> None:
        """extra's playlist memberships move to keep; extra goes into the duplicates playlist."""
        have = {s.PlaylistID for s in db.query(M.DjmdSongPlaylist).filter(M.DjmdSongPlaylist.ContentID == keep.ID)}
        for s in db.query(M.DjmdSongPlaylist).filter(M.DjmdSongPlaylist.ContentID == extra.ID).all():
            if s.PlaylistID not in have:
                s.ContentID = keep.ID
                have.add(s.PlaylistID)
                stats["playlist_entries_moved"] += 1
        collect.append(extra)

    for m in plan["missing"]:
        if not m["action"] or (want is not None and m["id"] not in want):
            continue
        c = rows[m["id"]]
        c.FolderPath, c.FileNameL = m["new"], m["new"].rsplit("/", 1)[-1]
        if m["action"] == "merge":
            take_over(c, rows[m["other"]["id"]])
            stats["merged"] += 1
        else:
            stats["relocated"] += 1
    for d in plan["duplicates"]:
        if d["warn"]:
            continue
        for e in d["extra"]:
            if e["in_dup_playlist"] or (want is not None and e["id"] not in want):
                continue
            take_over(rows[d["keep"]["id"]], rows[e["id"]])
            stats["duplicates_collected"] += 1
    if collect:
        pl = next((p for p in db.get_playlist() if p.Name == DUP_PLAYLIST), None) or db.create_playlist(DUP_PLAYLIST)
        have = {str(s.ContentID) for s in db.query(M.DjmdSongPlaylist).filter(M.DjmdSongPlaylist.PlaylistID == pl.ID)}
        for c in collect:
            if str(c.ID) not in have:
                db.add_to_playlist(pl, c)
    changed = any(stats.values())
    return stats if changed else {**stats, "unchanged": True}
