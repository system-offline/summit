//! [downloads] The delta: every item of the followed lists in the group the page shows it under, with the
//! library match (and why) where there is one.

use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;

use super::matching::{self, ArtistWhy, Candidate, DurationWhy, Index, Match, Meta, VersionWhy, Why};
use super::store::{self, Source};
use crate::Result;

/// Groups, in the order the page lists them.
pub const GROUPS: &[&str] = &["staged", "syncing", "handed", "ready", "needs_you", "unavailable", "to_buy", "have", "ignored"];

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub id: i64,
    pub service: String,
    pub ext_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub label: Option<String>,
    pub duration_ms: Option<i64>,
    pub url: Option<String>,
    pub art_url: Option<String>,
    pub availability: String,
    pub format: Option<String>,
    /// staged | syncing | handed | ready | needs_you | unavailable | to_buy | have | ignored
    pub group: &'static str,
    pub sources: Vec<i64>,
    /// The download queue's id for it (an album's tracks share one).
    pub job: Option<String>,
    /// Where the DJ gets it when Summit can't: the download gate, the store the artist links, the cart.
    pub link: Option<Value>,
    pub carted: Option<Value>,
    pub stage: Option<String>,
    pub stage_error: Option<String>,
    pub staged_path: Option<String>,
    pub edit: Option<Value>,
    /// The Summit playlists it will be added to: the cleanup's choice, else the lists' mirror playlists.
    pub playlists: Vec<String>,
    /// The library track it is (group "have"), or the best weaker candidate (a hint; other groups).
    #[serde(rename = "match")]
    pub matched: Option<Match>,
    /// Other library tracks worth a look: weaker candidates and other versions of the same song.
    pub others: Vec<Match>,
    /// It became a library track through Summit's own hand-off.
    pub imported: bool,
    pub first_seen_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceOut {
    #[serde(flatten)]
    pub source: Source,
    /// group → how many of this list's items are in it
    pub counts: BTreeMap<&'static str, usize>,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Delta {
    pub sources: Vec<SourceOut>,
    pub items: Vec<Item>,
    /// group → how many (each item once, however many lists have it)
    pub counts: BTreeMap<&'static str, usize>,
    pub library_tracks: usize,
    pub ms: f64,
}

/// The library prepared for matching: every track whose file is there (a missing file is not "have").
pub fn library_index(c: &Connection) -> Result<Index> {
    let mut st = c.prepare_cached(
        "SELECT t.id, t.uid, COALESCE(t.title, ''), COALESCE(t.artist, ''), t.remixer, COALESCE(t.duration_ms, f.duration_ms),
                json_extract(f.file_tags, '$.isrc')
         FROM tracks t JOIN files f ON f.id = t.file_id WHERE f.status = 'ok' AND t.hidden = 0",
    )?;
    let v = st
        .query_map([], |r| {
            Ok(Candidate::new(
                r.get(0)?,
                r.get(1)?,
                Meta { title: r.get(2)?, artist: r.get(3)?, remixer: r.get(4)?, duration_ms: r.get(5)?, isrc: r.get(6)? },
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Index::new(v))
}

fn certain(user: bool, remote_ms: Option<i64>, local_ms: Option<i64>) -> Why {
    Why {
        confidence: 1.0,
        strong: true,
        isrc: false,
        title: "exact",
        artist: ArtistWhy::Same,
        duration: DurationWhy::Unknown,
        version: VersionWhy::Same,
        remote_ms,
        local_ms,
        user,
    }
}

pub fn delta(c: &Connection) -> Result<Delta> {
    let t0 = std::time::Instant::now();
    let sources = store::sources(c)?;
    let enabled: HashSet<i64> = sources.iter().filter(|s| s.enabled).map(|s| s.id).collect();
    let by_id: HashMap<i64, &Source> = sources.iter().map(|s| (s.id, s)).collect();
    let index = library_index(c)?;
    let by_uid: HashMap<&str, usize> = index.tracks.iter().enumerate().map(|(i, t)| (t.uid.as_str(), i)).collect();
    let by_tid: HashMap<i64, usize> = index.tracks.iter().enumerate().map(|(i, t)| (t.id, i)).collect();

    let mut membership: HashMap<i64, Vec<i64>> = HashMap::new();
    {
        let mut st = c.prepare_cached("SELECT item_id, source_id FROM dl_item_sources ORDER BY source_id")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (item, src) = row?;
            membership.entry(item).or_default().push(src);
        }
    }
    let mut verdicts: HashMap<i64, Vec<(String, bool)>> = HashMap::new();
    {
        let mut st = c.prepare_cached("SELECT item_id, track_uid, verdict = 'same' FROM dl_verdicts")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)))?;
        for row in rows {
            let (item, uid, same) = row?;
            verdicts.entry(item).or_default().push((uid, same));
        }
    }

    let mut st = c.prepare_cached(
        "SELECT id, service, ext_id, title, artist, album, label, duration_ms, isrc, url, art_url, availability, format, remote, ignored, carted,
                stage, stage_error, staged_path, edit, track_id, first_seen_at
         FROM dl_items ORDER BY first_seen_at DESC, id DESC",
    )?;
    let mut rows = st.query([])?;
    let mut items: Vec<Item> = Vec::new();
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let stage: Option<String> = r.get(16)?;
        let srcs: Vec<i64> = membership.get(&id).map(|v| v.iter().copied().filter(|s| enabled.contains(s)).collect()).unwrap_or_default();
        // Not in any followed list any more: only shown while it is on its way into the library.
        if srcs.is_empty() && !matches!(stage.as_deref(), Some("queued" | "downloading" | "staged" | "handed" | "failed")) {
            continue;
        }
        let meta = Meta { title: r.get(3)?, artist: r.get(4)?, remixer: None, duration_ms: r.get(7)?, isrc: r.get(8)? };
        let availability: String = r.get(11)?;
        let ignored: bool = r.get(14)?;
        let remote: Option<Value> = r.get::<_, Option<String>>(13)?.and_then(|s| serde_json::from_str(&s).ok());
        let edit: Option<Value> = r.get::<_, Option<String>>(19)?.and_then(|s| serde_json::from_str(&s).ok());
        let track_id: Option<i64> = r.get(20)?;

        let vs = verdicts.get(&id);
        let rejected: HashSet<&str> = vs.map(|v| v.iter().filter(|x| !x.1).map(|x| x.0.as_str()).collect()).unwrap_or_default();
        let mut found: Vec<Match> = index.find(&meta).into_iter().filter(|m| !rejected.contains(m.track_uid.as_str())).collect();
        let mut matched: Option<Match> = None;
        let mut imported = false;
        let pinned = track_id.and_then(|t| by_tid.get(&t)).map(|i| (*i, false)).or_else(|| {
            vs.and_then(|v| v.iter().find(|x| x.1)).and_then(|x| by_uid.get(x.0.as_str())).map(|i| (*i, true))
        });
        if let Some((i, user)) = pinned {
            let t = &index.tracks[i];
            imported = !user;
            let mut why = found.iter().find(|m| m.track_id == t.id).map(|m| m.why.clone()).unwrap_or_else(|| certain(user, meta.duration_ms, t.meta.duration_ms));
            why.user = user;
            why.strong = true;
            why.confidence = 1.0;
            found.retain(|m| m.track_id != t.id);
            matched = Some(Match { track_id: t.id, track_uid: t.uid.clone(), title: t.meta.title.clone(), artist: t.meta.artist.clone(), why });
        } else if found.first().map(|m| m.why.strong).unwrap_or(false) {
            matched = Some(found.remove(0));
        }
        let have = matched.is_some();
        if !have && found.first().map(|m| m.why.confidence >= matching::HINT).unwrap_or(false) {
            matched = Some(found.remove(0)); // a hint: shown next to the row, the group is unchanged
        }
        found.truncate(3);

        let group: &'static str = match stage.as_deref() {
            Some("staged") => "staged",
            Some("queued" | "downloading" | "failed") => "syncing",
            Some("handed") => "handed",
            _ if have => "have",
            _ if ignored => "ignored",
            _ => match availability.as_str() {
                "ready" => "ready",
                "needs_you" => "needs_you",
                "to_buy" => "to_buy",
                _ => "unavailable",
            },
        };
        let playlists: Vec<String> = match edit.as_ref().and_then(|e| e.get("playlists")).and_then(Value::as_array) {
            Some(a) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
            None => {
                let mut v: Vec<String> = srcs.iter().filter_map(|s| by_id.get(s)).map(|s| s.playlist_name.clone()).filter(|n| !n.is_empty()).collect();
                v.dedup();
                v
            }
        };
        let link = remote.as_ref().and_then(|v| v.get("track")).and_then(|t| t.get("availability")).filter(|a| a.get("url").is_some()).cloned();
        items.push(Item {
            id,
            service: r.get(1)?,
            ext_id: r.get(2)?,
            title: meta.title,
            artist: meta.artist,
            album: r.get(5)?,
            label: r.get(6)?,
            duration_ms: meta.duration_ms,
            url: r.get(9)?,
            art_url: r.get(10)?,
            availability,
            format: r.get(12)?,
            group,
            sources: srcs,
            job: remote.as_ref().and_then(|v| v.get("job")).and_then(Value::as_str).map(String::from),
            link,
            carted: r.get::<_, Option<String>>(15)?.and_then(|s| serde_json::from_str(&s).ok()),
            stage,
            stage_error: r.get(17)?,
            staged_path: r.get(18)?,
            edit,
            playlists,
            matched,
            others: found,
            imported,
            first_seen_at: r.get(21)?,
        });
    }

    let mut counts: BTreeMap<&'static str, usize> = GROUPS.iter().map(|g| (*g, 0)).collect();
    let mut per: HashMap<i64, BTreeMap<&'static str, usize>> = HashMap::new();
    for it in &items {
        *counts.entry(it.group).or_default() += 1;
        for s in &it.sources {
            *per.entry(*s).or_default().entry(it.group).or_default() += 1;
        }
    }
    let library_tracks = index.tracks.len();
    let sources = sources
        .into_iter()
        .map(|s| {
            let counts = per.remove(&s.id).unwrap_or_default();
            SourceOut { total: counts.values().sum(), counts, source: s }
        })
        .collect();
    Ok(Delta { sources, items, counts, library_tracks, ms: (t0.elapsed().as_secs_f64() * 1e5).round() / 100.0 })
}
