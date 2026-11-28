"""Loudness (EBU R128) per track: integrated loudness (LUFS), true peak (dBTP) and loudness range (LU), measured by
ffmpeg from the original file. The files are only read, never changed.

Why: rekordbox's Auto Gain is applied inside rekordbox; standalone players reading a USB export (the XDJ-AZ, CDJs)
play each file at its own level, so a quiet master lands quiet. Tools › Loudness shows which tracks sit far from the
library's typical level and by how much to trim them (Track info shows it per track).
"""

import os
import re
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from statistics import median

from . import db
from .media import FFMPEG

OUTLIER_DB = 3.0  # this far from the library median is worth a trim
LIST_N = 40  # quietest / loudest shown in Tools

_I = re.compile(r"^\s*I:\s+(-?[\d.]+|-inf) LUFS", re.M)
_LRA = re.compile(r"^\s*LRA:\s+(-?[\d.]+) LU", re.M)
_PEAK = re.compile(r"^\s*Peak:\s+(-?[\d.]+|-inf) dBFS", re.M)


def ensure(con) -> None:
    if not con.execute("SELECT 1 FROM sqlite_master WHERE name='loudness'").fetchone():
        con.execute("CREATE TABLE loudness (track_id TEXT PRIMARY KEY, lufs REAL, peak REAL, lra REAL, mtime REAL, at REAL, error TEXT)")
        con.commit()


def measure(path: str) -> dict:
    """{'lufs', 'peak', 'lra'} for one file (about 1 s per track); raises on a file ffmpeg can't read."""
    p = subprocess.run([FFMPEG, "-hide_banner", "-nostats", "-nostdin", "-i", path, "-map", "0:a:0",
                        "-filter:a", "ebur128=peak=true", "-f", "null", "-"], capture_output=True, text=True, timeout=600)
    tail = p.stderr[-3000:]  # the summary is the last thing ebur128 prints
    i, lra, pk = _I.search(tail), _LRA.search(tail), _PEAK.search(tail)
    if p.returncode or not i:
        raise RuntimeError((p.stderr.strip().splitlines() or ["ffmpeg failed"])[-1][:200])
    num = lambda m: None if m is None or m[1] == "-inf" else float(m[1])
    return {"lufs": num(i), "peak": num(pk), "lra": num(lra)}


def todo(con) -> list[tuple[str, str, float]]:
    ensure(con)
    have = {r[0]: r[1] for r in con.execute("SELECT track_id, mtime FROM loudness")}
    return [(r[0], r[1], r[2]) for r in con.execute("SELECT id, path, mtime FROM tracks WHERE missing=0 ORDER BY id")
            if have.get(r[0]) != r[2]]  # new, or the file changed since it was measured


def run(con, log=print, workers: int | None = None) -> None:
    """Measure every track not measured yet (or changed since). Low CPU priority; stopping is safe."""
    try:
        os.nice(10)
    except OSError:
        pass
    items = todo(con)
    log(f"loudness: {len(items)} tracks")
    workers = workers or max(2, (os.cpu_count() or 4) // 2)

    def one(item):
        tid, path, mtime = item
        try:
            return tid, mtime, measure(path), None
        except Exception as e:
            return tid, mtime, {"lufs": None, "peak": None, "lra": None}, str(e)

    with ThreadPoolExecutor(workers) as ex:
        for n, (tid, mtime, m, err) in enumerate(ex.map(one, items), 1):
            con.execute("INSERT OR REPLACE INTO loudness VALUES (?,?,?,?,?,?,?)", (tid, m["lufs"], m["peak"], m["lra"], mtime, time.time(), err))
            if err:
                log(f"  failed {tid}: {err}")
            if n % 20 == 0 or n == len(items):
                con.commit()
                log(f"  {n}/{len(items)}")
    con.commit()


def _rows(con) -> list[dict]:
    ensure(con)
    return [dict(r) for r in con.execute(
        "SELECT l.track_id AS id, l.lufs, l.peak, l.lra, t.artist, t.title FROM loudness l JOIN tracks t ON t.id=l.track_id "
        "WHERE t.missing=0 AND l.lufs IS NOT NULL")]


def reference(con) -> float | None:
    """The library's typical level: the median integrated loudness."""
    vals = [r["lufs"] for r in _rows(con)]
    return round(median(vals), 1) if vals else None


def info(con) -> dict:
    """Tools › Loudness: coverage, the median, a histogram, and the tracks furthest from the median."""
    ensure(con)
    total = con.execute("SELECT COUNT(*) FROM tracks WHERE missing=0").fetchone()[0]
    rows = _rows(con)
    failed = con.execute("SELECT COUNT(*) FROM loudness l JOIN tracks t ON t.id=l.track_id WHERE t.missing=0 AND l.error IS NOT NULL").fetchone()[0]
    ref = round(median([r["lufs"] for r in rows]), 1) if rows else None
    out = {"total": total, "measured": len(rows), "failed": failed, "pending": len(todo(con)), "median": ref, "outlier_db": OUTLIER_DB}
    if ref is None:
        return out | {"hist": [], "quiet": [], "loud": [], "n_quiet": 0, "n_loud": 0}
    for r in rows:
        r["trim"] = round(ref - r["lufs"], 1)  # dB to add (negative: turn down) to sit at the median
        r["clips"] = r["peak"] is not None and r["trim"] > 0 and r["peak"] + r["trim"] > 0  # boosting would pass 0 dBTP
    lo = min(int(r["lufs"] // 1) for r in rows)
    hi = max(int(r["lufs"] // 1) for r in rows)
    lo, hi = max(lo, -30), min(hi, 0)
    hist = [[b, sum(1 for r in rows if (max(lo, min(hi, int(r["lufs"] // 1)))) == b)] for b in range(lo, hi + 1)]
    quiet = sorted((r for r in rows if r["trim"] >= OUTLIER_DB), key=lambda r: -r["trim"])
    loud = sorted((r for r in rows if r["trim"] <= -OUTLIER_DB), key=lambda r: r["trim"])
    return out | {"hist": hist, "n_quiet": len(quiet), "n_loud": len(loud), "quiet": quiet[:LIST_N], "loud": loud[:LIST_N]}


def outlier_ids(con, which: str) -> list[str]:
    """Every track at least OUTLIER_DB below ('quiet') or above ('loud') the median, furthest first."""
    rows, ref = _rows(con), reference(con)
    if ref is None:
        return []
    sign = 1 if which == "quiet" else -1
    picked = [r for r in rows if sign * (ref - r["lufs"]) >= OUTLIER_DB]
    return [r["id"] for r in sorted(picked, key=lambda r: sign * r["lufs"])]


def track(con, track_id: str) -> dict | None:
    ensure(con)
    r = con.execute("SELECT lufs, peak, lra, error FROM loudness WHERE track_id=?", (track_id,)).fetchone()
    if not r:
        return None
    ref = reference(con)
    d = dict(r) | {"median": ref}
    if r["lufs"] is not None and ref is not None:
        d["trim"] = round(ref - r["lufs"], 1)
    return d
