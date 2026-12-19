//! [dropsync] What the library knows about a track's drops and deck grid, for the lighting sync
//! check and drop anchors (`lighting.sync_refs`; perform/DROPSYNC.md). Read only.
//!
//! Per uid: `{"grid": {source, bpm, first_beat_ms, dynamic, hash} | null, "analysis_drops": [ms],
//! "cues": [{ms, name, slot, source}]}` = `perform_lighting::dropsync::SyncRef`.
//! - grid = the track's active beat grid (what a deck plays); `hash` identifies it (source, tempo,
//!   first beat, markers), so a show can tell whether the grid it was made against is still the one.
//! - analysis_drops = stored `segments` rows, level `section`, kind `drop` (start ms).
//! - cues = cues named "Drop…" (auto cues name them so), and the user's own hot cue D.

use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};

use crate::Result;

fn fnv(parts: &[&[u8]]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for p in parts {
        for b in *p {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

pub fn sync_refs(c: &Connection, uids: &[String]) -> Result<Value> {
    let mut out = Map::new();
    for uid in uids {
        let Some(id) = crate::library::track_id_by_uid(c, uid)? else { continue };
        let grid: Option<Value> = c
            .query_row(
                "SELECT source, bpm, first_beat_ms, markers FROM beatgrids WHERE track_id = ? AND is_active = 1",
                [id],
                |r| {
                    let (source, bpm, first, markers): (String, f64, f64, Option<Vec<u8>>) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
                    let m = markers.unwrap_or_default();
                    let hash = fnv(&[source.as_bytes(), &bpm.to_bits().to_le_bytes(), &first.to_bits().to_le_bytes(), &m]);
                    Ok(json!({"source": source, "bpm": bpm, "first_beat_ms": first, "dynamic": m.len() > 16, "hash": hash}))
                },
            )
            .ok();
        let mut st = c.prepare_cached("SELECT start_ms FROM segments WHERE track_id = ? AND level = 'section' AND kind = 'drop' ORDER BY start_ms")?;
        let drops: Vec<f64> = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let mut st = c.prepare_cached(
            "SELECT start_ms, COALESCE(name, ''), slot, source FROM cues
             WHERE track_id = ? AND end_ms IS NULL AND (name LIKE 'Drop%' OR (kind = 'hot' AND slot = 3 AND source = 'user'))
             ORDER BY start_ms",
        )?;
        let cues: Vec<Value> = st
            .query_map(params![id], |r| {
                Ok(json!({"ms": r.get::<_, f64>(0)?, "name": r.get::<_, String>(1)?, "slot": r.get::<_, Option<i64>>(2)?, "source": r.get::<_, String>(3)?}))
            })?
            .collect::<rusqlite::Result<_>>()?;
        out.insert(uid.clone(), json!({"grid": grid, "analysis_drops": drops, "cues": cues}));
    }
    Ok(Value::Object(out))
}
