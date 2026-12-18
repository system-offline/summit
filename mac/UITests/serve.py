"""Test server for Perform screenshots: scratch copy of the DB, no LAN listener / transcodes / model warm-up."""
import os, sys
from pathlib import Path
# SUMMIT_PERFORM_FAKE=1 in the environment for the stand-in engine
HERE = Path(__file__).resolve().parent
from summit import db, lan, clap_text, streaming, server, export
db.DB_PATH = HERE / "summit.db"
db.DATA = HERE   # migration backups go to scratch, never ~/summit/data/backups
export.EXPORTS = HERE / "exports"   # never the real data/exports
lan.start = lambda app: None
clap_text.warm = lambda: None
streaming.apply = lambda: None
server.stream_job.start = lambda *a, **k: None
_payload = server.Library.payload
def _patched(self, lite=False):  # harness only: the working tree's index.html still reads d.tags (pre-existing WIP)
    d = _payload(self, lite); d.setdefault("tags", []); d.setdefault("scores", {})
    for t in d["tracks"]: t.setdefault("confirmed", []); t.setdefault("rejected", [])
    return d
server.Library.payload = _patched
from fastapi.responses import HTMLResponse
@server.app.get("/__shot")
def shot(mode: str = "perform", help: int = 0):
    return HTMLResponse(f"""<script>localStorage.setItem('summit.mode','{mode}');localStorage.setItem('summit.help','{'1' if help else ''}');
localStorage.removeItem('summit.perform.audioOff');location.replace('/');</script>""")
import uvicorn
uvicorn.run(server.app, host="127.0.0.1", port=int(sys.argv[1] if len(sys.argv) > 1 else 8820), log_level="warning")
