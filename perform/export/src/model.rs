//! What an export contains, read from summit_core: the chosen playlists (with their folders), their tracks, and
//! per track everything a Pioneer device or rekordbox needs. Positions here are still in Summit time; `prepare`
//! attaches each track's `Timing` (mp3.rs) and every writer converts with `Track::pio`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use summit_core::library::{self, Beatgrid, Cue};

use crate::mp3::{self, ReferenceGrid, Timing};

/// Which playlists to export. Folders include everything below them. Empty = every playlist marked `export`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Selection {
    pub playlists: Vec<i64>,
    /// Also export these tracks outside any playlist (rekordbox collection / stick "all tracks").
    pub tracks: Vec<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Node {
    pub id: i64,
    pub uid: String,
    pub parent_id: Option<i64>,
    pub folder: bool,
    pub name: String,
    pub tracks: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Segment {
    pub level: String,
    pub start_ms: f64,
    pub end_ms: f64,
    pub kind: Option<String>,
    pub energy: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Track {
    pub id: i64,
    pub uid: String,
    pub path: Option<PathBuf>,
    pub file_ok: bool,
    pub size: i64,
    pub mtime_ns: i64,
    pub content_hash: Option<String>,
    pub format: Option<String>,
    pub sample_rate: Option<i64>,
    pub bit_depth: Option<i64>,
    pub bitrate: Option<i64>,
    pub duration_ms: Option<i64>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album_artist: Option<String>,
    pub album: Option<String>,
    pub remixer: Option<String>,
    pub composer: Option<String>,
    pub genre: Option<String>,
    pub label: Option<String>,
    pub year: Option<i64>,
    pub track_no: Option<i64>,
    pub disc_no: Option<i64>,
    pub comment: Option<String>,
    pub grouping: Option<String>,
    pub key: Option<String>,
    pub bpm: Option<f64>,
    pub added_at: i64,
    pub artwork_id: Option<i64>,
    pub grid: Option<Beatgrid>,
    pub cues: Vec<Cue>,
    /// Summit's per-kind analysis status (kind → status), for the "why" view.
    pub analysis: BTreeMap<String, String>,
    pub timing: Option<Timing>,
}

impl Track {
    /// Summit ms → Pioneer ms.
    pub fn pio(&self, ms: f64) -> f64 {
        ms + self.timing.as_ref().map(|t| t.offset_ms).unwrap_or(0.0)
    }
    pub fn display_title(&self) -> String {
        self.title.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| {
            self.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        })
    }
    pub fn duration_s(&self) -> f64 {
        self.duration_ms.unwrap_or(0) as f64 / 1000.0
    }
}

/// Problems that make an exported track worse than it could be (the "why" view). `blocking` = not exported.
#[derive(Debug, Clone, Serialize)]
pub struct Issue {
    pub code: String,
    pub blocking: bool,
}

pub fn issues(t: &Track) -> Vec<Issue> {
    let mut v = vec![];
    let mut add = |c: &str, b: bool| v.push(Issue { code: c.into(), blocking: b });
    if t.path.is_none() {
        add("no_file", true);
    } else if !t.file_ok {
        add("file_missing", true);
    }
    if t.grid.is_none() {
        add("no_grid", false);
    } else if t.grid.as_ref().map(|g| g.source == "imported" && g.first_beat_ms <= 0.0).unwrap_or(false) {
        // Legacy imports carry a BPM but no first beat: the grid would be off-phase.
        add("grid_unanalyzed", false);
    }
    if t.key.is_none() {
        add("no_key", false);
    }
    if t.analysis.get("waveform").map(|s| s != "done").unwrap_or(true) {
        add("no_waveform", false);
    }
    if let Some(tm) = &t.timing {
        if tm.basis == "mp3_default" {
            add("mp3_offset_assumed", false);
        }
        if tm.basis == "mp3_unreadable" {
            add("mp3_unreadable", false);
        }
    }
    v
}

pub struct Library {
    pub nodes: Vec<Node>,
    pub tracks: Vec<Track>,
}

impl Library {
    pub fn track(&self, id: i64) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }
}

/// Load the selection. A smart playlist exports as what its rules match now.
pub fn load(c: &Connection, sel: &Selection) -> summit_core::Result<Library> {
    let all = library::playlists(c)?;
    let by_id: HashMap<i64, &library::PlaylistNode> = all.iter().map(|n| (n.id, n)).collect();
    let mut chosen: BTreeSet<i64> = BTreeSet::new();
    if sel.playlists.is_empty() && sel.tracks.is_empty() {
        let mut st = c.prepare("SELECT id FROM playlists WHERE export = 1")?;
        for id in st.query_map([], |r| r.get::<_, i64>(0))? {
            chosen.insert(id?);
        }
    } else {
        // A chosen folder brings its subtree.
        for &id in &sel.playlists {
            chosen.insert(id);
        }
        let mut changed = true;
        while changed {
            changed = false;
            for n in &all {
                if let Some(p) = n.parent_id {
                    if chosen.contains(&p) && chosen.insert(n.id) {
                        changed = true;
                    }
                }
            }
        }
    }
    // Ancestors keep the tree's shape.
    let mut with_parents = chosen.clone();
    for &id in &chosen {
        let mut cur = by_id.get(&id).and_then(|n| n.parent_id);
        while let Some(p) = cur {
            with_parents.insert(p);
            cur = by_id.get(&p).and_then(|n| n.parent_id);
        }
    }
    let mut nodes = vec![];
    let mut track_ids: Vec<i64> = vec![];
    let mut seen = BTreeSet::new();
    for n in &all {
        if !with_parents.contains(&n.id) {
            continue;
        }
        let folder = n.kind == "folder";
        let tracks = if folder || !chosen.contains(&n.id) {
            vec![]
        } else if n.kind == "smart" {
            // Songs whose file is missing right now still match: they are what an export must leave on the stick.
            let rules = n.smart.clone().unwrap_or_default();
            summit_core::smart::evaluate_with_missing(c, &rules, &summit_core::smart::Ctx::default())?
        } else {
            library::playlist_track_ids(c, n.id)?
        };
        for &t in &tracks {
            if seen.insert(t) {
                track_ids.push(t);
            }
        }
        nodes.push(Node { id: n.id, uid: n.uid.clone(), parent_id: n.parent_id, folder, name: n.name.clone(), tracks });
    }
    for &t in &sel.tracks {
        if seen.insert(t) {
            track_ids.push(t);
        }
    }
    let mut tracks = Vec::with_capacity(track_ids.len());
    for id in track_ids {
        if let Some(t) = load_track(c, id)? {
            tracks.push(t);
        }
    }
    // Drop tracks that vanished from playlists' lists (deleted rows).
    let have: BTreeSet<i64> = tracks.iter().map(|t| t.id).collect();
    for n in &mut nodes {
        n.tracks.retain(|t| have.contains(t));
    }
    Ok(Library { nodes, tracks })
}

pub fn load_track(c: &Connection, id: i64) -> summit_core::Result<Option<Track>> {
    let t = c
        .query_row(
            "SELECT t.id, t.uid, f.path, f.status, f.size, f.mtime_ns, f.content_hash, f.format, f.sample_rate, f.bit_depth, f.bitrate,
                    COALESCE(t.duration_ms, f.duration_ms), t.title, t.artist, t.album_artist, t.album, t.remixer, t.composer, t.genre, t.label,
                    t.year, t.track_no, t.disc_no, t.comment, t.grouping, t.key, t.bpm, t.added_at, t.artwork_id
             FROM tracks t LEFT JOIN files f ON f.id = t.file_id WHERE t.id = ?",
            [id],
            |r| {
                let path: Option<String> = r.get(2)?;
                let status: Option<String> = r.get(3)?;
                Ok(Track {
                    id: r.get(0)?,
                    uid: r.get(1)?,
                    file_ok: status.as_deref() == Some("ok") && path.as_deref().map(|p| Path::new(p).is_file()).unwrap_or(false),
                    path: path.map(PathBuf::from),
                    size: r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                    mtime_ns: r.get::<_, Option<i64>>(5)?.unwrap_or(0),
                    content_hash: r.get(6)?,
                    format: r.get(7)?,
                    sample_rate: r.get(8)?,
                    bit_depth: r.get(9)?,
                    bitrate: r.get(10)?,
                    duration_ms: r.get(11)?,
                    title: r.get(12)?,
                    artist: r.get(13)?,
                    album_artist: r.get(14)?,
                    album: r.get(15)?,
                    remixer: r.get(16)?,
                    composer: r.get(17)?,
                    genre: r.get(18)?,
                    label: r.get(19)?,
                    year: r.get(20)?,
                    track_no: r.get(21)?,
                    disc_no: r.get(22)?,
                    comment: r.get(23)?,
                    grouping: r.get(24)?,
                    key: r.get(25)?,
                    bpm: r.get(26)?,
                    added_at: r.get(27)?,
                    artwork_id: r.get(28)?,
                    ..Default::default()
                })
            },
        )
        .optional()?;
    let Some(mut t) = t else { return Ok(None) };
    t.grid = export_grid(library::grids(c, id)?);
    t.cues = library::cues(c, id)?;
    let mut st = c.prepare_cached("SELECT kind, status FROM analysis_state WHERE track_id = ?")?;
    for kv in st.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (k, s) = kv?;
        t.analysis.insert(k, s);
    }
    if !t.analysis.contains_key("waveform") {
        let has: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM waveforms WHERE track_id = ? AND resolution = 'detail')", [id], |r| r.get(0))?;
        if has {
            t.analysis.insert("waveform".into(), "done".into());
        }
    }
    Ok(Some(t))
}

/// Phrases and sections, in time order.
pub fn segments(c: &Connection, id: i64) -> summit_core::Result<Vec<Segment>> {
    let mut st = c.prepare_cached("SELECT level, start_ms, end_ms, kind, energy FROM segments WHERE track_id = ? ORDER BY start_ms, level")?;
    let v = st
        .query_map(params![id], |r| Ok(Segment { level: r.get(0)?, start_ms: r.get(1)?, end_ms: r.get(2)?, kind: r.get(3)?, energy: r.get(4)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(v)
}

/// The 3-band detail waveform (bins per second, interleaved low/mid/high u8) in Summit time.
pub fn waveform_detail(c: &Connection, id: i64) -> summit_core::Result<Option<(f64, Vec<u8>)>> {
    Ok(library::waveform(c, id, "detail")?.filter(|(f, _, d)| f == "rgb3band_u8" && !d.is_empty()).map(|(_, b, d)| (b, d)))
}

/// The grid to export: the one Summit's decks play ([`library::played_grid`]).
pub fn export_grid(gs: Vec<Beatgrid>) -> Option<Beatgrid> {
    library::played_grid(&gs).map(|p| p.grid)
}

/// Attach each track's timing. `reference`: rekordbox grids by lower-cased absolute path.
pub fn prepare(lib: &mut Library, reference: &HashMap<String, ReferenceGrid>, adjust_mp3_ms: f64) {
    for t in &mut lib.tracks {
        let Some(p) = t.path.clone() else { continue };
        if !t.file_ok {
            continue;
        }
        let rf = reference.get(&path_key(&p)).copied();
        let sg = t.grid.as_ref().map(|g| (g.first_beat_ms, g.bpm));
        t.timing = Some(mp3::timing(&p, t.format.as_deref(), sg, rf, adjust_mp3_ms));
    }
}

/// The timing of a song whose own file is missing, measured on a copy of it.
pub fn time_from(t: &mut Track, copy: &Path, reference: &HashMap<String, ReferenceGrid>, adjust_mp3_ms: f64) {
    let rf = t.path.as_ref().and_then(|p| reference.get(&path_key(p)).copied());
    let sg = t.grid.as_ref().map(|g| (g.first_beat_ms, g.bpm));
    t.timing = Some(mp3::timing(copy, t.format.as_deref(), sg, rf, adjust_mp3_ms));
}

pub fn path_key(p: &Path) -> String {
    use unicode_normalization::UnicodeNormalization;
    p.to_string_lossy().nfc().collect::<String>().to_lowercase()
}

/// A digest of everything a track's exported files depend on (metadata, grid, cues, timing, analysis versions):
/// a changed digest means its ANLZ/database rows are rewritten.
pub fn digest(c: &Connection, t: &Track) -> String {
    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    let mut v = serde_json::to_value(t).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("analysis");
        o.remove("file_ok");
    }
    h.update(v.to_string().as_bytes());
    let vers: String = c
        .query_row(
            "SELECT COALESCE(group_concat(resolution || ':' || COALESCE(analyzer_version,0) || ':' || length(data), ','), '')
             FROM waveforms WHERE track_id = ?",
            [t.id],
            |r| r.get(0),
        )
        .unwrap_or_default();
    h.update(vers.as_bytes());
    let segs: String = c
        .query_row("SELECT COALESCE(group_concat(start_ms || kind, ','), '') FROM segments WHERE track_id = ?", [t.id], |r| r.get(0))
        .unwrap_or_default();
    h.update(segs.as_bytes());
    let d = h.finalize();
    d.iter().take(10).map(|b| format!("{b:02x}")).collect()
}
