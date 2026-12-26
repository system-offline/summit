//! [library] Smart playlists: a tree of rules (AND / OR groups, NOT on any node) compiled to one SQL query.
//!
//! Stored in `playlists.smart` (kind = 'smart') as `{"v": 1, "root": <node>}`. A node is a group
//! `{"op": "and"|"or", "not"?: bool, "rules": [node, …]}` or a rule `{"field": "…", "not"?: bool, …}`:
//!
//! | field | parameters | matches |
//! |---|---|---|
//! | `tag` | `value` "Category:Name" (or `tag_id`) | a confirmed tag, or any tag under it (Deep House under House) |
//! | `genre` `artist` `title` `album` `label` `comment` | `op` contains / is, `value` | the text field |
//! | `bpm` `year` `plays` | `min`, `max` (either) | the range, inclusive |
//! | `key` | `values` ["8A", …] | one of the keys (Camelot) |
//! | `added` | `days` | added in the last n days |
//! | `last_played` | `days`, or `never: true` | played in the last n days / never played |
//! | `played_tonight` | `hours` (default 12) | played (not previewed) in the last n hours |
//! | `liked` `has_stems` `has_show` `lossless` `in_pair` | — | the flag (`in_pair` with `value` = a track uid: paired with that track, either way) |
//! | `file_type` | `values` ["mp3", "aiff", …] | the file's format |
//!
//! Summit has no star rating (rekordbox's stars are off limits); `liked` is the only rating-like rule.
//! Empty groups match everything (a new smart playlist starts as the whole library).

use std::collections::HashSet;
use std::path::PathBuf;

use rusqlite::types::Value as Sql;
use rusqlite::Connection;
use serde_json::{json, Value};

use crate::{Error, Result};

/// What a rule evaluation depends on besides the database.
#[derive(Clone, Debug)]
pub struct Ctx {
    pub now_ms: i64,
    /// The stems cache (`SUMMIT_STEMS_CACHE`, else `~/summit/data/cache/stems`).
    pub stems_dir: Option<PathBuf>,
}

impl Default for Ctx {
    fn default() -> Self {
        let stems_dir = std::env::var_os("SUMMIT_STEMS_CACHE")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("summit/data/cache/stems")));
        Ctx { now_ms: crate::db::now_ms(), stems_dir }
    }
}

pub const FIELDS: &[&str] = &[
    "tag", "genre", "artist", "title", "album", "label", "comment", "bpm", "year", "plays", "key", "added",
    "last_played", "played_tonight", "liked", "has_stems", "has_show", "lossless", "in_pair", "file_type",
];

/// The rule tree of a stored smart value: `{"v":1,"root":…}` or a bare node.
pub fn root(smart: &Value) -> &Value {
    smart.get("root").unwrap_or(smart)
}

struct Compiler<'a> {
    c: &'a Connection,
    ctx: &'a Ctx,
    args: Vec<Sql>,
    stems: Option<String>,
}

fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(|x| x.as_f64().or_else(|| x.as_str().and_then(|s| s.trim().parse().ok())))
}

fn strs(v: &Value, k: &str) -> Vec<String> {
    v.get(k)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default()
}

const LOSSLESS: &str = "(lower(f.format) IN ('aif','aiff','wav','flac','alac') OR (lower(f.format) IN ('m4a','mp4') AND (lower(COALESCE(f.codec,'')) = 'alac' OR f.bitrate >= 500)))";

impl Compiler<'_> {
    fn arg(&mut self, v: impl Into<Sql>) -> &'static str {
        self.args.push(v.into());
        "?"
    }

    fn node(&mut self, n: &Value) -> Result<String> {
        let not = n.get("not").and_then(Value::as_bool).unwrap_or(false);
        let e = if let Some(op) = n.get("op").and_then(Value::as_str).filter(|_| n.get("rules").is_some()) {
            let parts = n
                .get("rules")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(|r| self.node(r)).collect::<Result<Vec<_>>>())
                .transpose()?
                .unwrap_or_default();
            let j = match op {
                "and" | "all" => " AND ",
                "or" | "any" => " OR ",
                o => return Err(Error::Msg(format!("400: unknown group op {o}"))),
            };
            if parts.is_empty() {
                "1".into()
            } else {
                format!("({})", parts.join(j))
            }
        } else {
            self.leaf(n)?
        };
        // NOT on a NULL comparison must still be a definite answer.
        Ok(if not { format!("(NOT COALESCE({e}, 0))") } else { e })
    }

    fn range(&mut self, col: &str, n: &Value) -> String {
        let mut p = vec![];
        if let Some(lo) = num(n, "min") {
            p.push(format!("{col} >= {}", self.arg(lo)));
        }
        if let Some(hi) = num(n, "max") {
            p.push(format!("{col} <= {}", self.arg(hi)));
        }
        if p.is_empty() {
            format!("{col} IS NOT NULL")
        } else {
            format!("({})", p.join(" AND "))
        }
    }

    fn text(&mut self, col: &str, n: &Value) -> String {
        let v = n.get("value").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if v.is_empty() {
            return format!("COALESCE({col}, '') <> ''");
        }
        match n.get("op").and_then(Value::as_str).unwrap_or("contains") {
            "is" => format!("{col} = {} COLLATE NOCASE", self.arg(v)),
            _ => format!("instr(lower(COALESCE({col}, '')), lower({})) > 0", self.arg(v)),
        }
    }

    fn list(&mut self, col: &str, vals: Vec<String>) -> String {
        if vals.is_empty() {
            return "0".into();
        }
        let ph: Vec<&str> = vals.into_iter().map(|v| self.arg(v)).collect();
        format!("{col} IN ({})", ph.join(","))
    }

    fn tag_ids(&self, n: &Value) -> Result<Vec<i64>> {
        let start: Vec<i64> = if let Some(id) = n.get("tag_id").and_then(Value::as_i64) {
            vec![id]
        } else {
            let v = n.get("value").and_then(Value::as_str).unwrap_or("");
            let (cat, name) = v.split_once(':').map(|(a, b)| (Some(a.trim()), b.trim())).unwrap_or((None, v.trim()));
            let mut st = self.c.prepare_cached(
                "SELECT t.id FROM tags t JOIN tag_categories c ON c.id = t.category_id
                 WHERE t.name = ?1 COLLATE NOCASE AND (?2 IS NULL OR c.name = ?2 COLLATE NOCASE)",
            )?;
            let ids = st.query_map(rusqlite::params![name, cat], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
            ids
        };
        if start.is_empty() {
            return Ok(vec![]);
        }
        // The tag and everything under it.
        let list = start.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        let mut st = self.c.prepare(&format!(
            "WITH RECURSIVE sub(id) AS (SELECT id FROM tags WHERE id IN ({list})
             UNION SELECT t.id FROM tags t JOIN sub ON t.parent_id = sub.id) SELECT id FROM sub"
        ))?;
        let ids = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
        Ok(ids)
    }

    fn leaf(&mut self, n: &Value) -> Result<String> {
        let field = n.get("field").and_then(Value::as_str).unwrap_or("");
        let day = 86_400_000f64;
        Ok(match field {
            // An unfinished rule (no tag / key / type picked yet) doesn't narrow anything.
            "tag" if n.get("value").and_then(Value::as_str).unwrap_or("").trim().is_empty() && n.get("tag_id").is_none() => "1".into(),
            "key" | "file_type" if strs(n, "values").is_empty() => "1".into(),
            "tag" => {
                let ids = self.tag_ids(n)?;
                if ids.is_empty() {
                    "0".into()
                } else {
                    let l = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
                    format!("EXISTS (SELECT 1 FROM track_tags tt WHERE tt.track_id = t.id AND tt.status = 'confirmed' AND tt.tag_id IN ({l}))")
                }
            }
            "genre" | "artist" | "title" | "album" | "label" | "comment" => self.text(&format!("t.{field}"), n),
            "bpm" => {
                // [swlib] Lists show whole BPM: whole bounds compare what is shown (127.98 is 128), exact ones the tempo.
                let whole = ["min", "max"].iter().filter_map(|k| num(n, k)).all(|x| x.fract() == 0.0);
                self.range(if whole { "ROUND(t.bpm)" } else { "t.bpm" }, n)
            }
            "year" => self.range("t.year", n),
            "plays" => {
                let col = "(SELECT COUNT(*) FROM plays p WHERE p.track_id = t.id AND p.context <> 'preview')";
                self.range(col, n)
            }
            "key" => {
                let keys = strs(n, "values").into_iter().map(|k| k.to_uppercase()).collect();
                self.list("upper(t.key)", keys)
            }
            "file_type" => {
                let mut v: Vec<String> = strs(n, "values").into_iter().map(|k| k.to_lowercase()).collect();
                if v.iter().any(|x| x == "aiff") {
                    v.push("aif".into());
                }
                self.list("lower(f.format)", v)
            }
            "added" => {
                let days = num(n, "days").unwrap_or(30.0);
                let since = self.ctx.now_ms - (days * day) as i64;
                format!("t.added_at >= {}", self.arg(since))
            }
            "last_played" => {
                if n.get("never").and_then(Value::as_bool).unwrap_or(false) {
                    "NOT EXISTS (SELECT 1 FROM plays p WHERE p.track_id = t.id AND p.context <> 'preview')".into()
                } else {
                    let days = num(n, "days").unwrap_or(30.0);
                    let since = self.ctx.now_ms - (days * day) as i64;
                    format!("EXISTS (SELECT 1 FROM plays p WHERE p.track_id = t.id AND p.context <> 'preview' AND p.at >= {})", self.arg(since))
                }
            }
            "played_tonight" => {
                let hours = num(n, "hours").unwrap_or(12.0);
                let since = self.ctx.now_ms - (hours * 3_600_000.0) as i64;
                format!("EXISTS (SELECT 1 FROM plays p WHERE p.track_id = t.id AND p.context <> 'preview' AND p.at >= {})", self.arg(since))
            }
            "liked" => "EXISTS (SELECT 1 FROM likes l WHERE l.track_id = t.id)".into(),
            "has_show" => "EXISTS (SELECT 1 FROM shows s WHERE s.track_id = t.id AND s.is_active = 1)".into(),
            "lossless" => LOSSLESS.into(),
            "has_stems" => {
                if self.stems.is_none() {
                    self.stems = Some(json!(stems_tracks(self.c, self.ctx)?).to_string());
                }
                let s = self.stems.clone().unwrap();
                format!("t.id IN (SELECT value FROM json_each({}))", self.arg(s))
            }
            "in_pair" => match n.get("value").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                None => "(EXISTS (SELECT 1 FROM pairs pr WHERE pr.status = 'confirmed' AND (pr.from_track_id = t.id OR pr.to_track_id = t.id)))".into(),
                Some(uid) => {
                    let other = crate::library::track_id_by_uid(self.c, uid)?.unwrap_or(-1);
                    let a = self.arg(other);
                    let b = self.arg(other);
                    format!(
                        "t.id IN (SELECT to_track_id FROM pairs WHERE status = 'confirmed' AND from_track_id = {a}
                                  UNION SELECT from_track_id FROM pairs WHERE status = 'confirmed' AND to_track_id = {b})"
                    )
                }
            },
            "" => return Err(Error::Msg("400: a rule needs a field".into())),
            f => return Err(Error::Msg(format!("400: unknown rule field {f}"))),
        })
    }
}

/// Track ids whose stems are in the cache (perform_stems' key: FNV-1a 64 of "path|size|mtime_ns", a
/// directory with meta.json once separation finished).
pub fn stems_tracks(c: &Connection, ctx: &Ctx) -> Result<Vec<i64>> {
    let Some(dir) = ctx.stems_dir.as_ref() else { return Ok(vec![]) };
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok(vec![]) };
    let done: HashSet<String> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join("meta.json").is_file())
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .collect();
    if done.is_empty() {
        return Ok(vec![]);
    }
    let mut st = c.prepare_cached("SELECT t.id, f.path, f.size, f.mtime_ns FROM tracks t JOIN files f ON f.id = t.file_id")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)))?;
    let mut out = vec![];
    for r in rows {
        let (id, path, size, mt) = r?;
        if done.contains(&stems_key(&path, size, mt)) {
            out.push(id);
        }
    }
    Ok(out)
}

pub fn stems_key(path: &str, size: i64, mtime_ns: i64) -> String {
    let s = format!("{path}|{size}|{mtime_ns}");
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// The WHERE expression of a rule tree and its arguments.
pub fn compile(c: &Connection, node: &Value, ctx: &Ctx) -> Result<(String, Vec<Sql>)> {
    let mut k = Compiler { c, ctx, args: vec![], stems: None };
    let e = k.node(root(node))?;
    Ok((e, k.args))
}

/// The tracks a rule tree matches (visible, file present), newest first.
pub fn evaluate(c: &Connection, smart: &Value, ctx: &Ctx) -> Result<Vec<i64>> {
    evaluate_files(c, smart, ctx, "f.status = 'ok'")
}

/// Same, with the songs whose file is missing or unreadable right now: what an export must not take off a stick.
pub fn evaluate_with_missing(c: &Connection, smart: &Value, ctx: &Ctx) -> Result<Vec<i64>> {
    evaluate_files(c, smart, ctx, "f.status IN ('ok', 'missing', 'unreadable')")
}

fn evaluate_files(c: &Connection, smart: &Value, ctx: &Ctx, files: &str) -> Result<Vec<i64>> {
    let (e, args) = compile(c, smart, ctx)?;
    let limit = smart.get("limit").and_then(Value::as_i64).filter(|l| *l > 0);
    let sql = format!(
        "SELECT t.id FROM tracks t JOIN files f ON f.id = t.file_id WHERE t.hidden = 0 AND {files} AND {e}
         ORDER BY t.added_at DESC, t.id{}",
        limit.map(|l| format!(" LIMIT {l}")).unwrap_or_default()
    );
    let mut st = c.prepare_cached(&sql)?;
    let ids = st.query_map(rusqlite::params_from_iter(args), |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
    Ok(ids)
}

/// Same, as uids.
pub fn evaluate_uids(c: &Connection, smart: &Value, ctx: &Ctx) -> Result<Vec<String>> {
    let (e, args) = compile(c, smart, ctx)?;
    let limit = smart.get("limit").and_then(Value::as_i64).filter(|l| *l > 0);
    let sql = format!(
        "SELECT t.uid FROM tracks t JOIN files f ON f.id = t.file_id WHERE t.hidden = 0 AND f.status = 'ok' AND {e}
         ORDER BY t.added_at DESC, t.id{}",
        limit.map(|l| format!(" LIMIT {l}")).unwrap_or_default()
    );
    let mut st = c.prepare_cached(&sql)?;
    let ids = st.query_map(rusqlite::params_from_iter(args), |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(ids)
}

/// The "why" view: for one track, whether each node of the tree matches, in tree order (depth-first, the
/// group first, then its rules), so the editor can put ✓ / ✗ next to every line.
pub fn explain(c: &Connection, smart: &Value, track: i64, ctx: &Ctx) -> Result<Vec<bool>> {
    fn walk(c: &Connection, n: &Value, track: i64, ctx: &Ctx, out: &mut Vec<bool>) -> Result<()> {
        let (e, mut args) = compile(c, n, ctx)?;
        args.push(track.into());
        let hit: bool = c
            .query_row(
                &format!("SELECT EXISTS (SELECT 1 FROM tracks t JOIN files f ON f.id = t.file_id WHERE {e} AND t.id = ?)"),
                rusqlite::params_from_iter(args),
                |r| r.get(0),
            )?;
        out.push(hit);
        if n.get("op").is_some() {
            for r in n.get("rules").and_then(Value::as_array).into_iter().flatten() {
                walk(c, r, track, ctx, out)?;
            }
        }
        Ok(())
    }
    let mut out = vec![];
    walk(c, root(smart), track, ctx, &mut out)?;
    Ok(out)
}

/// What the rule editor offers: tag categories with their tags (in the taxonomy's order, Energy isn't one),
/// the keys and file types in the library, and the year / BPM span.
pub fn fields(c: &Connection) -> Result<Value> {
    let mut cats = vec![];
    let mut st = c.prepare_cached("SELECT id, name, rb_column FROM tag_categories ORDER BY position, id")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, name, col) in rows {
        let mut ts = c.prepare_cached(
            "SELECT t.name, p.name, (SELECT COUNT(*) FROM track_tags x WHERE x.tag_id = t.id AND x.status = 'confirmed')
             FROM tags t LEFT JOIN tags p ON p.id = t.parent_id WHERE t.category_id = ? ORDER BY t.position, t.name",
        )?;
        let tags: Vec<Value> = ts
            .query_map([id], |r| Ok(json!({"name": r.get::<_, String>(0)?, "parent": r.get::<_, Option<String>>(1)?, "count": r.get::<_, i64>(2)?})))?
            .collect::<rusqlite::Result<_>>()?;
        cats.push(json!({"name": name, "column": col, "tags": tags}));
    }
    let keys: Vec<String> = c
        .prepare_cached("SELECT DISTINCT upper(key) FROM tracks WHERE key IS NOT NULL AND key <> '' ORDER BY CAST(key AS INTEGER), key")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let types: Vec<Value> = c
        .prepare_cached("SELECT lower(format), COUNT(*) FROM files WHERE status = 'ok' AND format IS NOT NULL GROUP BY 1 ORDER BY 2 DESC")?
        .query_map([], |r| Ok(json!({"name": r.get::<_, String>(0)?, "count": r.get::<_, i64>(1)?})))?
        .collect::<rusqlite::Result<_>>()?;
    let (ymin, ymax, bmin, bmax): (Option<i64>, Option<i64>, Option<f64>, Option<f64>) = c.query_row(
        "SELECT MIN(NULLIF(year, 0)), MAX(year), MIN(NULLIF(bpm, 0)), MAX(bpm) FROM tracks WHERE hidden = 0",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    Ok(json!({"categories": cats, "keys": keys, "types": types, "year": [ymin, ymax], "bpm": [bmin, bmax], "fields": FIELDS}))
}

/// Check a rule tree compiles (unknown fields / ops are refused at the write, not at the next read).
pub fn validate(c: &Connection, smart: &Value) -> Result<()> {
    compile(c, smart, &Ctx { now_ms: 0, stems_dir: None }).map(|_| ())
}
