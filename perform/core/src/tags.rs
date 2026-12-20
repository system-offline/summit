//! [tagui] Tags: the catalogue (categories, tags, counts), per-track tags for the app, batch add/remove with exact
//! undo snapshots, tag management (create, rename, recolor, move, merge, delete/undelete). Tagging is the DJ's own:
//! nothing here guesses tags.
//!
//! Rules:
//! - User actions write `source 'user'`: an add is `confirmed`, a removal is `rejected` (an imported or legacy tag
//!   the user removed stays removed: the app only shows confirmed tags).
//! - Exclusive categories (Era, Edit): adding a tag rejects the track's other tags of that category.
//! - Every change returns the rows it touched as they were before and after (`RowState`), so the app's undo/redo
//!   restores them exactly (`restore`).
//! - Nothing here ever touches rekordbox.

use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::db::now_ms;
use crate::{Error, Result};

/// The default categories (and a few Beat tags), for a database that has none.
const DEFAULT_CATEGORIES: &[(&str, &str, bool)] = &[
    ("Genre", "Genre", false),
    ("Beat", "Beat", false),
    ("Feel", "Beat", false),
    ("Texture", "Sound", false),
    ("Mood", "Sound", false),
    ("Era", "Sound", true),
    ("Edit", "Sound", true),
    ("Vocals", "Components", false),
    ("Lead", "Components", false),
];
const DEFAULT_BEAT: &[&str] = &[
    "four-on-the-floor", "2-step", "breakbeat", "dnb breaks", "half-time", "trap beat", "dembow", "live backbeat", "no beat",
];

/// Seed the default categories when the database has none (a fresh install without a legacy import).
pub fn ensure_defaults(c: &Connection) -> Result<bool> {
    let n: i64 = c.query_row("SELECT COUNT(*) FROM tag_categories", [], |r| r.get(0))?;
    if n > 0 {
        return Ok(false);
    }
    for (i, (name, col, excl)) in DEFAULT_CATEGORIES.iter().enumerate() {
        c.execute(
            "INSERT INTO tag_categories (name, rb_column, position, exclusive) VALUES (?,?,?,?)",
            params![name, col, i as i64, excl],
        )?;
    }
    let beat: i64 = c.query_row("SELECT id FROM tag_categories WHERE name = 'Beat'", [], |r| r.get(0))?;
    for (i, t) in DEFAULT_BEAT.iter().enumerate() {
        c.execute("INSERT INTO tags (category_id, name, position) VALUES (?,?,?)", params![beat, t, i as i64])?;
    }
    Ok(true)
}

/// Categories and tags (with how many tracks have each, confirmed).
pub fn catalog(c: &Connection) -> Result<Value> {
    let mut st = c.prepare_cached("SELECT id, name, rb_column, position, exclusive FROM tag_categories ORDER BY position, id")?;
    let cats: Vec<Value> = st
        .query_map([], |r| {
            Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "column": r.get::<_, String>(2)?,
                      "position": r.get::<_, i64>(3)?, "exclusive": r.get::<_, bool>(4)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut st = c.prepare_cached(
        "SELECT t.id, t.category_id, t.name, t.parent_id, t.color, t.position,
                (SELECT COUNT(*) FROM track_tags x JOIN tracks k ON k.id = x.track_id
                  WHERE x.tag_id = t.id AND x.status = 'confirmed' AND k.hidden = 0)
         FROM tags t JOIN tag_categories c ON c.id = t.category_id ORDER BY c.position, t.position, t.id",
    )?;
    let tags: Vec<Value> = st
        .query_map([], |r| {
            let id: i64 = r.get(0)?;
            let parent: Option<i64> = r.get(3)?;
            Ok(json!({"id": id, "category": r.get::<_, i64>(1)?, "name": r.get::<_, String>(2)?,
                      "parent": parent.filter(|p| *p != id), "color": r.get::<_, Option<String>>(4)?,
                      "position": r.get::<_, i64>(5)?, "count": r.get::<_, i64>(6)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(json!({"categories": cats, "tags": tags}))
}

/// Every visible track's confirmed tags: `{uid: [tag ids]}`.
pub fn track_map(c: &Connection) -> Result<Value> {
    let mut st = c.prepare_cached(
        "SELECT k.uid, x.tag_id FROM track_tags x JOIN tracks k ON k.id = x.track_id
         WHERE k.hidden = 0 AND x.status = 'confirmed' ORDER BY k.id, x.tag_id",
    )?;
    let mut confirmed: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        confirmed.entry(r.get(0)?).or_default().push(r.get(1)?);
    }
    Ok(json!({"confirmed": confirmed}))
}

/// A track_tags row as it is (None = no row).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RowState {
    pub uid: String,
    pub tag: i64,
    pub row: Option<Row>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Row {
    pub status: String,
    pub source: String,
    pub weight: Option<f64>,
    pub updated_at: i64,
}

fn read_row(c: &Connection, track: i64, tag: i64) -> Result<Option<Row>> {
    Ok(c
        .query_row(
            "SELECT status, source, weight, updated_at FROM track_tags WHERE track_id = ? AND tag_id = ?",
            params![track, tag],
            |r| Ok(Row { status: r.get(0)?, source: r.get(1)?, weight: r.get(2)?, updated_at: r.get(3)? }),
        )
        .optional()?)
}

/// Put a row exactly in this state (DELETE + INSERT, so the user-wins trigger never blocks an undo).
fn write_row(c: &Connection, track: i64, tag: i64, row: Option<&Row>) -> Result<()> {
    c.execute("DELETE FROM track_tags WHERE track_id = ? AND tag_id = ?", params![track, tag])?;
    if let Some(r) = row {
        c.execute(
            "INSERT INTO track_tags (track_id, tag_id, status, source, weight, updated_at) VALUES (?,?,?,?,?,?)",
            params![track, tag, r.status, r.source, r.weight, r.updated_at],
        )?;
    }
    Ok(())
}

fn uid_ids(c: &Connection, uids: &[String]) -> Result<Vec<(String, i64)>> {
    let mut st = c.prepare_cached("SELECT id FROM tracks WHERE uid = ?")?;
    let mut out = Vec::with_capacity(uids.len());
    let mut seen = HashSet::new();
    for u in uids {
        if !seen.insert(u.clone()) {
            continue;
        }
        if let Some(id) = st.query_row([u], |r| r.get::<_, i64>(0)).optional()? {
            out.push((u.clone(), id));
        }
    }
    Ok(out)
}

fn tag_exists(c: &Connection, tag: i64) -> Result<Option<(i64, bool)>> {
    Ok(c
        .query_row(
            "SELECT t.category_id, c.exclusive FROM tags t JOIN tag_categories c ON c.id = t.category_id WHERE t.id = ?",
            [tag],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// What a batch did: rows before and after (for undo / redo) and how many tracks actually changed.
#[derive(Debug, Serialize)]
pub struct Applied {
    pub before: Vec<RowState>,
    pub after: Vec<RowState>,
    pub changed: usize,
}

/// Add `add` to and remove `remove` from every track in `uids`, as the user.
pub fn apply(c: &Connection, uids: &[String], add: &[i64], remove: &[i64]) -> Result<Applied> {
    let tracks = uid_ids(c, uids)?;
    let now = now_ms();
    let mut touched: HashMap<(i64, i64), (String, Option<Row>)> = HashMap::new();
    let mut order: Vec<(i64, i64)> = Vec::new();
    let mut changed_tracks: HashSet<i64> = HashSet::new();
    let mut set = |c: &Connection, uid: &str, track: i64, tag: i64, status: &str| -> Result<()> {
        let cur = read_row(c, track, tag)?;
        if cur.as_ref().map(|r| r.status.as_str() == status && r.source == "user").unwrap_or(false) {
            return Ok(());
        }
        // Removing a tag the track doesn't have: nothing to do (no rejected row out of nowhere).
        if status == "rejected" && cur.as_ref().map(|r| r.status == "rejected").unwrap_or(true) {
            return Ok(());
        }
        if !touched.contains_key(&(track, tag)) {
            touched.insert((track, tag), (uid.to_string(), cur.clone()));
            order.push((track, tag));
        }
        let weight = cur.as_ref().and_then(|r| r.weight);
        write_row(c, track, tag, Some(&Row { status: status.into(), source: "user".into(), weight, updated_at: now }))?;
        changed_tracks.insert(track);
        Ok(())
    };
    for &tag in add {
        let Some((cat, exclusive)) = tag_exists(c, tag)? else { return Err(Error::Msg(format!("400: no tag {tag}"))) };
        let others: Vec<i64> = if exclusive {
            let mut st = c.prepare_cached("SELECT id FROM tags WHERE category_id = ? AND id <> ?")?;
            let v = st.query_map(params![cat, tag], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            v
        } else {
            Vec::new()
        };
        for (uid, track) in &tracks {
            for &o in &others {
                set(c, uid, *track, o, "rejected")?;
            }
            set(c, uid, *track, tag, "confirmed")?;
        }
    }
    for &tag in remove {
        if tag_exists(c, tag)?.is_none() {
            return Err(Error::Msg(format!("400: no tag {tag}")));
        }
        for (uid, track) in &tracks {
            set(c, uid, *track, tag, "rejected")?;
        }
    }
    let mut before = Vec::with_capacity(order.len());
    let mut after = Vec::with_capacity(order.len());
    for k in &order {
        let (uid, row) = touched.remove(k).unwrap();
        after.push(RowState { uid: uid.clone(), tag: k.1, row: read_row(c, k.0, k.1)? });
        before.push(RowState { uid, tag: k.1, row });
    }
    Ok(Applied { before, after, changed: changed_tracks.len() })
}

/// Put rows back exactly as given (undo / redo of `apply`, `merge`).
pub fn restore(c: &Connection, rows: &[RowState]) -> Result<usize> {
    let mut n = 0;
    for s in rows {
        let Some(track) = crate::library::track_id_by_uid(c, &s.uid)? else { continue };
        if tag_exists(c, s.tag)?.is_none() {
            continue;
        }
        write_row(c, track, s.tag, s.row.as_ref())?;
        n += 1;
    }
    Ok(n)
}

fn category_id(c: &Connection, p: &Value) -> Result<i64> {
    if let Some(id) = p.get("category").and_then(Value::as_i64) {
        return Ok(id);
    }
    let name = p.get("category").and_then(Value::as_str).ok_or_else(|| Error::Msg("400: category".into()))?;
    if let Some(id) = c
        .query_row("SELECT id FROM tag_categories WHERE name = ? COLLATE NOCASE", [name], |r| r.get(0))
        .optional()?
    {
        return Ok(id);
    }
    let pos: i64 = c.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM tag_categories", [], |r| r.get(0))?;
    c.execute("INSERT INTO tag_categories (name, rb_column, position) VALUES (?, 'Sound', ?)", params![name.trim(), pos])?;
    Ok(c.last_insert_rowid())
}

fn clean_name(p: &Value) -> Result<String> {
    let n = p.get("name").and_then(Value::as_str).map(str::trim).unwrap_or("");
    if n.is_empty() {
        return Err(Error::Msg("400: a tag needs a name".into()));
    }
    Ok(n.to_string())
}

fn same_name(c: &Connection, cat: i64, name: &str, except: i64) -> Result<Option<i64>> {
    Ok(c
        .query_row(
            "SELECT id FROM tags WHERE category_id = ? AND name = ? COLLATE NOCASE AND id <> ?",
            params![cat, name, except],
            |r| r.get(0),
        )
        .optional()?)
}

/// {category (id or name), name, color?} → {id, created}. An existing tag of that name is returned, not duplicated.
pub fn create(c: &Connection, p: &Value) -> Result<Value> {
    let cat = category_id(c, p)?;
    let name = clean_name(p)?;
    if let Some(id) = same_name(c, cat, &name, -1)? {
        return Ok(json!({"id": id, "created": false}));
    }
    let pos: i64 = c.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM tags WHERE category_id = ?", [cat], |r| r.get(0))?;
    c.execute(
        "INSERT INTO tags (category_id, name, color, position) VALUES (?,?,?,?)",
        params![cat, name, p.get("color").and_then(Value::as_str), pos],
    )?;
    Ok(json!({"id": c.last_insert_rowid(), "created": true}))
}

/// {id, name?, color? ("" clears), category?} → the tag as it was before (for undo).
pub fn update(c: &Connection, p: &Value) -> Result<Value> {
    let id = p.get("id").and_then(Value::as_i64).ok_or_else(|| Error::Msg("400: id".into()))?;
    let (old_cat, old_name, old_color, old_pos): (i64, String, Option<String>, i64) = c
        .query_row("SELECT category_id, name, color, position FROM tags WHERE id = ?", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?
        .ok_or_else(|| Error::Msg("404: no such tag".into()))?;
    let cat = if p.get("category").map(|v| !v.is_null()).unwrap_or(false) { category_id(c, p)? } else { old_cat };
    let name = if p.get("name").is_some() { clean_name(p)? } else { old_name.clone() };
    if same_name(c, cat, &name, id)?.is_some() {
        return Err(Error::Msg(format!("400: there's already a tag called “{name}” there: merge them instead")));
    }
    let color = match p.get("color") {
        Some(Value::String(s)) if s.is_empty() => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Null) => None,
        _ => old_color.clone(),
    };
    let pos = match p.get("position").and_then(Value::as_i64) {
        Some(x) => x,
        None if cat != old_cat => c.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM tags WHERE category_id = ?", [cat], |r| r.get(0))?,
        None => old_pos,
    };
    c.execute(
        "UPDATE tags SET category_id = ?, name = ?, color = ?, position = ?, parent_id = CASE WHEN ? THEN parent_id ELSE NULL END WHERE id = ?",
        params![cat, name, color, pos, cat == old_cat, id],
    )?;
    Ok(json!({"id": id, "category": old_cat, "name": old_name, "color": old_color.unwrap_or_default(), "position": old_pos}))
}

/// A deleted tag, enough to put it back with the same id.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagSnapshot {
    pub id: i64,
    pub category: i64,
    pub name: String,
    pub parent: Option<i64>,
    pub prompt: Option<String>,
    pub color: Option<String>,
    pub position: i64,
    pub children: Vec<i64>,
    pub rows: Vec<RowState>,
}

pub fn delete(c: &Connection, id: i64) -> Result<TagSnapshot> {
    let snap = c
        .query_row("SELECT category_id, name, parent_id, prompt, color, position FROM tags WHERE id = ?", [id], |r| {
            Ok(TagSnapshot {
                id,
                category: r.get(0)?,
                name: r.get(1)?,
                parent: r.get(2)?,
                prompt: r.get(3)?,
                color: r.get(4)?,
                position: r.get(5)?,
                children: Vec::new(),
                rows: Vec::new(),
            })
        })
        .optional()?
        .ok_or_else(|| Error::Msg("404: no such tag".into()))?;
    let mut snap = snap;
    let mut st = c.prepare_cached("SELECT id FROM tags WHERE parent_id = ? AND id <> ?")?;
    snap.children = st.query_map(params![id, id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut st = c.prepare_cached(
        "SELECT k.uid, x.status, x.source, x.weight, x.updated_at FROM track_tags x JOIN tracks k ON k.id = x.track_id WHERE x.tag_id = ?",
    )?;
    snap.rows = st
        .query_map([id], |r| {
            Ok(RowState {
                uid: r.get(0)?,
                tag: id,
                row: Some(Row { status: r.get(1)?, source: r.get(2)?, weight: r.get(3)?, updated_at: r.get(4)? }),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    c.execute("DELETE FROM tags WHERE id = ?", [id])?;
    Ok(snap)
}

pub fn undelete(c: &Connection, s: &TagSnapshot) -> Result<()> {
    c.execute(
        "INSERT INTO tags (id, category_id, name, parent_id, prompt, color, position) VALUES (?,?,?,?,?,?,?)",
        params![s.id, s.category, s.name, s.parent.filter(|p| *p != s.id), s.prompt, s.color, s.position],
    )?;
    if s.parent == Some(s.id) {
        c.execute("UPDATE tags SET parent_id = id WHERE id = ?", [s.id])?;
    }
    for ch in &s.children {
        c.execute("UPDATE tags SET parent_id = ? WHERE id = ?", params![s.id, ch])?;
    }
    restore(c, &s.rows)?;
    Ok(())
}

/// Merge `from` into `into`: every track with `from` gets `into` (a confirmed or rejected decision on either wins
/// over a suggestion; confirmed wins over rejected), then `from` is deleted. Returns what undo needs.
pub fn merge(c: &Connection, from: i64, into: i64) -> Result<Value> {
    if from == into {
        return Err(Error::Msg("400: a tag can't merge into itself".into()));
    }
    if tag_exists(c, into)?.is_none() {
        return Err(Error::Msg("404: no such tag".into()));
    }
    let rank = |s: &str| match s {
        "confirmed" => 3,
        "rejected" => 2,
        _ => 1,
    };
    let snap = delete(c, from)?;
    let mut before = Vec::new();
    for s in &snap.rows {
        let Some(track) = crate::library::track_id_by_uid(c, &s.uid)? else { continue };
        let cur = read_row(c, track, into)?;
        let new = s.row.clone().unwrap();
        let better = cur.as_ref().map(|r| rank(&new.status) > rank(&r.status)).unwrap_or(true);
        if better {
            before.push(RowState { uid: s.uid.clone(), tag: into, row: cur });
            write_row(c, track, into, Some(&new))?;
        }
    }
    Ok(json!({"deleted": snap, "before": before}))
}

/// Undo a merge: put `into`'s rows back, then the merged tag.
pub fn unmerge(c: &Connection, p: &Value) -> Result<()> {
    let before: Vec<RowState> = serde_json::from_value(p.get("before").cloned().unwrap_or(json!([])))?;
    let snap: TagSnapshot = serde_json::from_value(p.get("deleted").cloned().unwrap_or(Value::Null))?;
    restore(c, &before)?;
    undelete(c, &snap)
}

/// The JSON methods (`tags.*`).
pub fn call(core: &crate::Core, method: &str, p: &Value) -> Result<Value> {
    let db = &core.db;
    let strs = |k: &str| -> Vec<String> {
        p.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
    };
    let ints = |k: &str| -> Vec<i64> {
        p.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default()
    };
    let id = || p.get("id").and_then(Value::as_i64).ok_or_else(|| Error::Msg("400: id".into()));
    Ok(match method {
        "tags.catalog" => {
            let empty: i64 = db.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM tag_categories", [], |r| r.get(0))?))?;
            if empty == 0 {
                db.write(|c| ensure_defaults(c))?;
            }
            db.read(catalog)?
        }
        "tags.tracks" => db.read(track_map)?,
        "tags.apply" => json!(db.write(|c| apply(c, &strs("uids"), &ints("add"), &ints("remove")))?),
        "tags.restore" => {
            let rows: Vec<RowState> = serde_json::from_value(p.get("rows").cloned().unwrap_or(json!([])))?;
            json!(db.write(|c| restore(c, &rows))?)
        }
        "tags.create" => db.write(|c| create(c, p))?,
        "tags.update" => db.write(|c| update(c, p))?,
        "tags.delete" => {
            let id = id()?;
            json!(db.write(|c| delete(c, id))?)
        }
        "tags.undelete" => {
            let s: TagSnapshot = serde_json::from_value(p.clone())?;
            db.write(|c| undelete(c, &s))?;
            json!(true)
        }
        "tags.merge" => {
            let from = p.get("from").and_then(Value::as_i64).ok_or_else(|| Error::Msg("400: from".into()))?;
            let into = p.get("into").and_then(Value::as_i64).ok_or_else(|| Error::Msg("400: into".into()))?;
            db.write(|c| merge(c, from, into))?
        }
        "tags.unmerge" => {
            db.write(|c| unmerge(c, p))?;
            json!(true)
        }
        other => return Err(Error::Msg(format!("unknown method {other}"))),
    })
}

pub const METHODS: &[&str] = &[
    "tags.catalog",
    "tags.tracks",
    "tags.apply",
    "tags.restore",
    "tags.create",
    "tags.update",
    "tags.delete",
    "tags.undelete",
    "tags.merge",
    "tags.unmerge",
];
