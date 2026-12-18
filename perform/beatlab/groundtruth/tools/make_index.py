#!/usr/bin/env python3
"""Write ../index.json and print the markdown table of the truth set (for RESEARCH.md §4.4)."""
import json, os, glob
here = os.path.dirname(os.path.abspath(__file__))
rows, idx = [], []
for f in sorted(glob.glob(os.path.join(here, "..", "truth", "*.json"))):
    t = json.load(open(f))
    B = t["beats"]
    n = len(B)
    on = [b for b in B if b["onset"] is not None]
    tr = [b for b in on if b["conf"] >= 0.8 and (b["sigma_ms"] or 9) <= 0.3]
    res = sorted(abs(b["onset"] - b["pulse"]) * 1000 for b in tr)
    med = res[len(res) // 2] if res else None
    st = t.get("stats", {})
    e = {"id": t["id"], "kind": t["kind"], "file": "truth/" + os.path.basename(f), "core_id": t.get("core_id"), "artist": t.get("artist"),
         "title": t.get("title"), "path": t.get("path"), "codec": t["audio"].get("codec"), "bpm_median": t["bpm_median"], "beats": n,
         "onsets": len(on), "trusted": len(tr), "tempo_kind": t.get("tempo_kind", "exact (synthetic)"), "evidence": t.get("evidence", "exact"),
         "median_abs_onset_minus_pulse_ms": None if med is None else round(med, 3)}
    idx.append(e)
    c = t.get("candidates", {})
    sm = st.get("stem_minus_mix_ms") or {}
    rows.append(f"| {t['id']} | {(t.get('artist') or 'synthetic')[:18]} – {(t.get('title') or t['id'])[:26]} | {t['audio'].get('codec')} | {t['bpm_median']:.2f} | {n} | {len(on)} | {len(tr)} | "
                f"{'' if med is None else f'{med:.2f}'} | {e['tempo_kind'].split(' ')[0]} | {e['evidence']} | {c.get('rekordbox_bpm', '')} / {c.get('summit_auto_bpm', '')} | {c.get('agree_seed_vs_rekordbox', '')} | {sm.get('median', '')} / {sm.get('mad', '')} |")
json.dump(idx, open(os.path.join(here, "..", "index.json"), "w"), indent=1)
print("| id | track | codec | BPM (median) | beats | onsets | trusted | median abs(onset − pulse) ms, trusted | tempo | evidence | rekordbox / current-analyzer BPM | share of beats rekordbox's grid is within 60 ms of | stem − mix ms (median / MAD) |")
print("|---|---|---|--:|--:|--:|--:|--:|---|---|---|--:|---|")
print("\n".join(rows))
