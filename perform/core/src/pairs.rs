//! [library] "Mixes well with": pairs of tracks the DJ says blend well (A → B, directional).
//!
//! Only the DJ makes pairs. A transition found in set history becomes a `suggested` row that the app shows
//! as "Pair?" with Confirm / Dismiss; it is never a pair until confirmed. `dismissed` remembers the "no".
//! No harmonic or energy suggestions: Summit doesn't guess pairs from keys or tempo.

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::db::{new_uid, now_ms};
use crate::{Error, Result};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Pair {
    pub id: i64,
    pub uid: String,
    /// Track uids: A (playing) → B (coming in).
    pub from: String,
    pub to: String,
    pub status: String,
    pub source: String,
    pub note: Option<String>,
    pub exit_ms: Option<f64>,
    pub entry_ms: Option<f64>,
    pub exit_cue: Option<String>,
    pub entry_cue: Option<String>,
    pub evidence: Option<Value>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// What a create / edit sends (everything optional but the tracks).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PairIn {
    pub note: Option<String>,
    pub exit_ms: Option<f64>,
    pub entry_ms: Option<f64>,
    pub exit_cue: Option<String>,
    pub entry_cue: Option<String>,
    /// user (default) | perform | history
    pub source: Option<String>,
    /// Keep the original creation time (undo of a delete restores the pair as it was).
    pub created_at: Option<i64>,
}

const COLS: &str = "p.id, p.uid, a.uid, b.uid, p.status, p.source, p.note, p.exit_ms, p.entry_ms, p.exit_cue, p.entry_cue, p.evidence, p.created_at, p.updated_at";
const FROM: &str = "FROM pairs p JOIN tracks a ON a.id = p.from_track_id JOIN tracks b ON b.id = p.to_track_id";

fn row(r: &Row) -> rusqlite::Result<Pair> {
    Ok(Pair {
        id: r.get(0)?,
        uid: r.get(1)?,
        from: r.get(2)?,
        to: r.get(3)?,
        status: r.get(4)?,
        source: r.get(5)?,
        note: r.get(6)?,
        exit_ms: r.get(7)?,
        entry_ms: r.get(8)?,
        exit_cue: r.get(9)?,
        entry_cue: r.get(10)?,
        evidence: r.get::<_, Option<String>>(11)?.and_then(|s| serde_json::from_str(&s).ok()),
        created_at: r.get(12)?,
        updated_at: r.get(13)?,
    })
}

pub fn get(c: &Connection, id: i64) -> Result<Option<Pair>> {
    Ok(c.prepare_cached(&format!("SELECT {COLS} {FROM} WHERE p.id = ?"))?.query_row([id], row).optional()?)
}

/// Make (or confirm, or edit) the pair A → B. An existing row for the same direction is updated (a
/// suggestion or a dismissed one becomes confirmed); fields not sent keep their value.
pub fn put(c: &Connection, from: i64, to: i64, p: &PairIn) -> Result<Pair> {
    if from == to {
        return Err(Error::Msg("400: a track can't pair with itself".into()));
    }
    let now = now_ms();
    let source = p.source.as_deref().unwrap_or("user");
    let existing: Option<i64> = c
        .query_row("SELECT id FROM pairs WHERE from_track_id = ? AND to_track_id = ?", [from, to], |r| r.get(0))
        .optional()?;
    let id = match existing {
        Some(id) => {
            c.execute(
                "UPDATE pairs SET status = 'confirmed', note = COALESCE(?, note), exit_ms = COALESCE(?, exit_ms),
                 entry_ms = COALESCE(?, entry_ms), exit_cue = COALESCE(?, exit_cue), entry_cue = COALESCE(?, entry_cue),
                 updated_at = ? WHERE id = ?",
                params![p.note.as_deref().map(str::trim), p.exit_ms, p.entry_ms, p.exit_cue, p.entry_cue, now, id],
            )?;
            id
        }
        None => {
            c.execute(
                "INSERT INTO pairs (uid, from_track_id, to_track_id, status, source, note, exit_ms, entry_ms, exit_cue, entry_cue, created_at, updated_at)
                 VALUES (?,?,?,'confirmed',?,?,?,?,?,?,?,?)",
                params![new_uid(), from, to, source, p.note.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                        p.exit_ms, p.entry_ms, p.exit_cue, p.entry_cue, p.created_at.unwrap_or(now), now],
            )?;
            c.last_insert_rowid()
        }
    };
    get(c, id)?.ok_or_else(|| Error::Msg("pair vanished".into()))
}

/// Edit the note / cue references of a pair (null clears a field).
pub fn update(c: &Connection, id: i64, p: &Value) -> Result<Pair> {
    get(c, id)?.ok_or_else(|| Error::Msg("404: no such pair".into()))?;
    for k in ["note", "exit_ms", "entry_ms", "exit_cue", "entry_cue"] {
        if let Some(v) = p.get(k) {
            let v: rusqlite::types::Value = match v {
                Value::Null => rusqlite::types::Value::Null,
                Value::Number(n) => n.as_f64().map(Into::into).unwrap_or(rusqlite::types::Value::Null),
                Value::String(s) if s.trim().is_empty() => rusqlite::types::Value::Null,
                Value::String(s) => s.trim().to_string().into(),
                _ => return Err(Error::Msg(format!("400: {k}"))),
            };
            c.execute(&format!("UPDATE pairs SET {k} = ? WHERE id = ?"), params![v, id])?;
        }
    }
    c.execute("UPDATE pairs SET updated_at = ? WHERE id = ?", params![now_ms(), id])?;
    get(c, id)?.ok_or_else(|| Error::Msg("pair vanished".into()))
}

pub fn delete(c: &Connection, id: i64) -> Result<Option<Pair>> {
    let p = get(c, id)?;
    c.execute("DELETE FROM pairs WHERE id = ?", [id])?;
    Ok(p)
}

/// A suggestion: confirm (it becomes a pair) or dismiss (it won't be suggested again).
pub fn set_status(c: &Connection, id: i64, status: &str) -> Result<Pair> {
    if !matches!(status, "confirmed" | "dismissed" | "suggested") {
        return Err(Error::Msg(format!("400: status {status}")));
    }
    let n = c.execute("UPDATE pairs SET status = ?, updated_at = ? WHERE id = ?", params![status, now_ms(), id])?;
    if n == 0 {
        return Err(Error::Msg("404: no such pair".into()));
    }
    get(c, id)?.ok_or_else(|| Error::Msg("pair vanished".into()))
}

/// Every confirmed pair (the app keeps them all: a few hundred at most, for row markers and the deck header).
pub fn confirmed(c: &Connection) -> Result<Vec<Pair>> {
    Ok(c.prepare_cached(&format!("SELECT {COLS} {FROM} WHERE p.status = 'confirmed' ORDER BY p.updated_at DESC"))?
        .query_map([], row)?
        .collect::<rusqlite::Result<_>>()?)
}

/// Pending suggestions, newest first.
pub fn suggestions(c: &Connection) -> Result<Vec<Pair>> {
    Ok(c.prepare_cached(&format!(
        "SELECT {COLS} {FROM} WHERE p.status = 'suggested' AND a.hidden = 0 AND b.hidden = 0 ORDER BY p.updated_at DESC"
    ))?
    .query_map([], row)?
    .collect::<rusqlite::Result<_>>()?)
}

/// A track's pairs, both directions (confirmed only).
pub fn for_track(c: &Connection, track: i64) -> Result<Vec<Pair>> {
    Ok(c.prepare_cached(&format!(
        "SELECT {COLS} {FROM} WHERE p.status = 'confirmed' AND (p.from_track_id = ?1 OR p.to_track_id = ?1) ORDER BY p.updated_at DESC"
    ))?
    .query_map([track], row)?
    .collect::<rusqlite::Result<_>>()?)
}

/// Look through recorded sets for transitions (deck plays where B started while A was still heard) and add
/// each new one as a suggestion. Existing pairs, suggestions and dismissed rows are left alone.
/// Returns how many suggestions were added.
pub fn suggest_from_history(c: &Connection) -> Result<usize> {
    struct P {
        track: i64,
        at: i64,
        secs: Option<f64>,
        set: Option<i64>,
        deck: Option<i64>,
    }
    let plays: Vec<P> = c
        .prepare_cached("SELECT track_id, at, secs, set_id, deck FROM plays WHERE context = 'deck' ORDER BY at, id")?
        .query_map([], |r| Ok(P { track: r.get(0)?, at: r.get(1)?, secs: r.get(2)?, set: r.get(3)?, deck: r.get(4)? }))?
        .collect::<rusqlite::Result<_>>()?;
    let mut added = 0;
    for w in plays.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        if a.track == b.track || a.set != b.set {
            continue;
        }
        if let (Some(x), Some(y)) = (a.deck, b.deck) {
            if x == y {
                continue; // the same deck: a track change, not a blend
            }
        }
        let gap = b.at - a.at;
        let a_end = a.secs.map(|s| a.at + (s * 1000.0) as i64);
        let blended = match a_end {
            Some(end) => b.at < end && gap >= 10_000,
            None => (10_000..=12 * 60_000).contains(&gap),
        };
        if !blended {
            continue;
        }
        let exists: bool = c.query_row(
            "SELECT EXISTS (SELECT 1 FROM pairs WHERE from_track_id = ? AND to_track_id = ?)",
            [a.track, b.track],
            |r| r.get(0),
        )?;
        if exists {
            continue;
        }
        let set_name: Option<String> = match a.set {
            Some(s) => c.query_row("SELECT name FROM sets WHERE id = ?", [s], |r| r.get(0)).optional()?.flatten(),
            None => None,
        };
        let ev = json!({
            "set": a.set, "set_name": set_name, "a_at": a.at, "b_at": b.at,
            "overlap_s": a_end.map(|e| ((e - b.at) as f64 / 1000.0).round()),
            "a_deck": a.deck, "b_deck": b.deck,
        });
        let now = now_ms();
        c.execute(
            "INSERT INTO pairs (uid, from_track_id, to_track_id, status, source, entry_ms, exit_ms, evidence, created_at, updated_at)
             VALUES (?,?,?,'suggested','history',NULL,NULL,?,?,?)",
            params![new_uid(), a.track, b.track, ev.to_string(), now, now],
        )?;
        added += 1;
    }
    Ok(added)
}
