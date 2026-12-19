"""Accent Lab: run the detector on library tracks (read-only DB query for path + analysed grid).
usage: run.py <out_dir> <track_id>...        (prints the summary; writes <id>.json)"""
import sys, os, sqlite3, subprocess
out = sys.argv[1]; os.makedirs(out, exist_ok=True)
db = sqlite3.connect(f"file:{os.path.expanduser('~/summit/data/summit-core.db')}?mode=ro", uri=True)
exe = os.path.join(os.path.dirname(__file__), "../target/release/examples/accents_lab")
for tid in sys.argv[2:]:
    r = db.execute("select t.artist, t.title, f.path from tracks t join files f on f.id=t.file_id where t.id=?", (tid,)).fetchone()
    g = db.execute("select bpm, first_beat_ms from beatgrids where track_id=? order by (source='user' and is_active) desc, source='analyzed' desc limit 1", (tid,)).fetchone()
    if not r or not g: print(tid, "missing"); continue
    print(f"== {tid} {r[0]} - {r[1]}  [{g[0]:.2f} bpm, first {g[1]:.1f} ms]", flush=True)
    env = dict(os.environ)
    if os.environ.get("QUIET"): env.pop("ALL", None)
    p = subprocess.run([exe, "run", r[2], str(g[0]), str(g[1] / 1000), os.path.join(out, f"{tid}.json")], capture_output=True, text=True, env=env)
    lines = p.stderr.splitlines()
    print("\n".join(lines if not os.environ.get("QUIET") else lines[:1]), flush=True)
