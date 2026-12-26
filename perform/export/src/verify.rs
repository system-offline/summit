//! Read an export back with readers that don't share code with the writers, and compare with what was meant:
//!
//! - `export.pdb`: `rekordcrate` (MPL) walks every page and row (structure), `rekordbox-pdb` (MIT) gives the fields
//!   (titles, paths, tempo, key, rating/colour = 0, ANLZ path) and the playlist tree.
//! - ANLZ: `rekordcrate` parses DAT/EXT/2EX; beat count, first beat time, cue counts, detail length are compared.
//! - `exportLibrary.db`: decrypted (sqlcipher.rs) and checked with SQLite (`integrity_check`, contents, cues,
//!   playlists).
//! - audio: every file present at its path with the source's size.
//! - rekordbox XML: parsed with `rekordcrate::xml` (serde schema) and our reader; tracks, TEMPOs, marks, playlists,
//!   no Rating/Colour.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use binrw::BinRead;
use serde::Serialize;

use crate::grid;
use crate::model::Library;
use crate::usb::{Manifest, UsbOptions};

#[derive(Debug, Clone, Default, Serialize)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct VerifyReport {
    pub ok: bool,
    pub checks: Vec<Check>,
    /// Per-track problems (uid → messages), for the "why" view.
    pub tracks: HashMap<String, Vec<String>>,
}

impl VerifyReport {
    fn add(&mut self, name: &str, ok: bool, detail: impl Into<String>) {
        self.checks.push(Check { name: name.into(), ok, detail: detail.into() });
    }
    fn track(&mut self, uid: &str, msg: String) {
        self.tracks.entry(uid.to_string()).or_default().push(msg);
    }
    fn finish(mut self) -> Self {
        self.ok = self.checks.iter().all(|c| c.ok) && self.tracks.is_empty();
        self
    }
}

fn rekordcrate_pdb_rows(path: &Path) -> Result<HashMap<String, usize>, String> {
    use rekordcrate::pdb::{Header, Row};
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let header = Header::read(&mut f).map_err(|e| e.to_string())?;
    let mut counts: HashMap<String, usize> = HashMap::new();
    for table in &header.tables {
        let pages = header
            .read_pages(&mut f, binrw::Endian::NATIVE, (&table.first_page, &table.last_page))
            .map_err(|e| format!("{:?}: {e}", table.page_type))?;
        for page in pages {
            for rg in &page.row_groups {
                for row in rg.present_rows() {
                    let k = match row {
                        Row::Track(_) => "track",
                        Row::PlaylistTreeNode(_) => "playlist_tree",
                        Row::PlaylistEntry(_) => "playlist_entry",
                        Row::Artist(_) => "artist",
                        Row::Album(_) => "album",
                        Row::Genre(_) => "genre",
                        Row::Key(_) => "key",
                        Row::Label(_) => "label",
                        Row::Artwork(_) => "artwork",
                        Row::Color(_) => "color",
                        _ => "other",
                    };
                    *counts.entry(k.into()).or_default() += 1;
                }
            }
        }
    }
    Ok(counts)
}

/// rekordcrate 0.3.0 reads a cue point's type as 0, but rekordbox writes 1 (Deep Symmetry: "1 for a simple
/// position, 2 for a loop"; rbox-anlz agrees). Map 1 → 0 in PCPT/PCP2 entries of the copy it reads.
fn rekordcrate_compat(mut b: Vec<u8>) -> Vec<u8> {
    let mut i = 0;
    while i + 0x20 <= b.len() {
        match &b[i..i + 4] {
            b"PCPT" if b[i + 0x1c] == 1 => b[i + 0x1c] = 0,
            b"PCP2" if b[i + 0x10] == 1 => b[i + 0x10] = 0,
            _ => {}
        }
        i += 1;
    }
    b
}

pub fn verify_usb(root: &Path, lib: &Library, manifest: &Manifest, opts: &UsbOptions) -> VerifyReport {
    let mut r = VerifyReport::default();
    let exported: Vec<&crate::model::Track> = lib.tracks.iter().filter(|t| manifest.tracks.contains_key(&t.uid)).collect();
    let n = exported.len();
    let playlists: Vec<&crate::model::Node> = lib.nodes.iter().collect();

    // ---- audio
    let mut missing = 0;
    for t in &exported {
        let m = &manifest.tracks[&t.uid];
        let p = root.join(m.usb_path.trim_start_matches('/'));
        match std::fs::metadata(&p) {
            Ok(md) if md.len() == m.size => {}
            Ok(md) => {
                missing += 1;
                r.track(&t.uid, format!("audio size {} ≠ source {}", md.len(), m.size));
            }
            Err(_) => {
                missing += 1;
                r.track(&t.uid, format!("audio missing at {}", m.usb_path));
            }
        }
    }
    r.add("audio", missing == 0, format!("{} of {n} files present with the source size", n - missing));

    // ---- export.pdb
    let pdb = root.join("PIONEER/rekordbox/export.pdb");
    if opts.device_library {
        match rekordcrate_pdb_rows(&pdb) {
            Ok(c) => {
                let tracks = c.get("track").copied().unwrap_or(0);
                let tree = c.get("playlist_tree").copied().unwrap_or(0);
                r.add(
                    "export.pdb (rekordcrate)",
                    tracks == n && tree == playlists.len(),
                    format!("every page parsed; {tracks} tracks (want {n}), {tree} playlist nodes (want {}), {} entries", playlists.len(), c.get("playlist_entry").copied().unwrap_or(0)),
                );
            }
            Err(e) => r.add("export.pdb (rekordcrate)", false, e),
        }
        match rekordbox_pdb::Database::from_file(&pdb) {
            Ok(db) => {
                let keys: HashMap<u32, String> = db.keys.iter().map(|k| (k.id, k.name.clone())).collect();
                let by_path: HashMap<&str, &rekordbox_pdb::Track> = db.tracks.iter().map(|t| (t.file_path(), t)).collect();
                let mut bad = 0;
                for t in &exported {
                    let m = &manifest.tracks[&t.uid];
                    let Some(row) = by_path.get(m.usb_path.as_str()) else {
                        bad += 1;
                        r.track(&t.uid, "not in export.pdb".into());
                        continue;
                    };
                    let mut errs = vec![];
                    if row.title() != t.display_title() {
                        errs.push(format!("title {:?}", row.title()));
                    }
                    if (row.tempo as i64 - (t.bpm.unwrap_or(0.0) * 100.0).round() as i64).abs() > 0 {
                        errs.push(format!("tempo {}", row.tempo));
                    }
                    let want_key = t.key.as_deref().and_then(crate::keys::camelot_to_name).unwrap_or("");
                    if keys.get(&row.key_id).map(|s| s.as_str()).unwrap_or("") != want_key {
                        errs.push(format!("key {:?}", keys.get(&row.key_id)));
                    }
                    if row.rating != 0 || row.color_id != 0 {
                        errs.push("rating/colour written".into());
                    }
                    if row.analyze_path() != format!("{}/ANLZ0000.DAT", m.anlz_dir) {
                        errs.push(format!("analyze path {}", row.analyze_path()));
                    }
                    if row.file_size as u64 != m.size {
                        errs.push(format!("size {}", row.file_size));
                    }
                    if !errs.is_empty() {
                        bad += 1;
                        r.track(&t.uid, format!("export.pdb: {}", errs.join(", ")));
                    }
                }
                // Playlist tree and entries in order.
                let mut pl_bad = 0;
                let tids: HashMap<u32, &str> = db.tracks.iter().map(|t| (t.id, t.file_path())).collect();
                for node in playlists.iter().filter(|n| !n.folder) {
                    let Some(pn) = db.playlist_tree.iter().find(|p| p.name == node.name && !p.is_folder) else {
                        pl_bad += 1;
                        continue;
                    };
                    let mut entries: Vec<&rekordbox_pdb::PlaylistEntry> = db.playlist_entries.iter().filter(|e| e.playlist_id == pn.id).collect();
                    entries.sort_by_key(|e| e.entry_index);
                    let got: Vec<&str> = entries.iter().filter_map(|e| tids.get(&e.track_id).copied()).collect();
                    let mut seen = HashSet::new();
                    let want: Vec<&str> = node
                        .tracks
                        .iter()
                        .filter_map(|id| exported.iter().find(|t| t.id == *id))
                        .map(|t| manifest.tracks[&t.uid].usb_path.as_str())
                        .filter(|p| seen.insert(*p))
                        .collect();
                    if got != want {
                        pl_bad += 1;
                    }
                }
                r.add("export.pdb fields (rekordbox-pdb)", bad == 0, format!("{} tracks match (title, tempo, key, size, ANLZ path, no rating/colour); {bad} differ", n - bad));
                r.add("export.pdb playlists (rekordbox-pdb)", pl_bad == 0, format!("{} playlists in order; {pl_bad} differ", playlists.iter().filter(|n| !n.folder).count() - pl_bad));
            }
            Err(e) => r.add("export.pdb fields (rekordbox-pdb)", false, e.to_string()),
        }
        let ext = root.join("PIONEER/rekordbox/exportExt.pdb");
        r.add("exportExt.pdb", rekordbox_pdb::ExtDatabase::from_file(&ext).is_ok(), "parsed");
    }

    // ---- ANLZ
    let mut anlz_bad = 0;
    for t in &exported {
        let m = &manifest.tracks[&t.uid];
        let dir = root.join(m.anlz_dir.trim_start_matches('/'));
        let mut errs = vec![];
        let mut parsed = HashMap::new();
        for ext in ["DAT", "EXT", "2EX"] {
            let p = dir.join(format!("ANLZ0000.{ext}"));
            match std::fs::read(&p)
                .map_err(|e| e.to_string())
                .and_then(|b| rekordcrate::anlz::ANLZ::read(&mut std::io::Cursor::new(rekordcrate_compat(b))).map_err(|e| e.to_string()))
            {
                Ok(a) => {
                    parsed.insert(ext, a);
                }
                Err(e) => errs.push(format!("{ext}: {e}")),
            }
        }
        if let Some(dat) = parsed.get("DAT") {
            use rekordcrate::anlz::Content;
            let off = t.timing.as_ref().map(|x| x.offset_ms).unwrap_or(0.0);
            let dur = t.duration_ms.unwrap_or(0) as f64 + off.max(0.0);
            let want = t.grid.as_ref().map(|g| grid::beats(g, off, dur)).unwrap_or_default();
            let mut hot = 0;
            let mut mem = 0;
            let mut path_ok = false;
            for s in &dat.sections {
                match &s.content {
                    Content::BeatGrid(g) => {
                        if g.beats.len() != want.len() {
                            errs.push(format!("{} beats, want {}", g.beats.len(), want.len()));
                        } else if let (Some(a), Some(b)) = (g.beats.first(), want.first()) {
                            if (a.time as f64 - b.ms).abs() > 0.51 || a.beat_number as u8 != b.beat_in_bar {
                                errs.push(format!("first beat {} ms/{} want {:.1}/{}", a.time, a.beat_number, b.ms, b.beat_in_bar));
                            }
                        }
                    }
                    Content::CueList(c) => {
                        if c.list_type == rekordcrate::anlz::CueListType::HotCues {
                            hot = c.cues.len()
                        } else {
                            mem = c.cues.len()
                        }
                    }
                    Content::Path(p) => path_ok = p.path.to_string() == m.usb_path,
                    _ => {}
                }
            }
            let want_hot = t.cues.iter().filter(|c| c.kind == "hot").count();
            if hot != want_hot || mem != t.cues.len() - want_hot {
                errs.push(format!("cues {hot}/{mem}, want {want_hot}/{}", t.cues.len() - want_hot));
            }
            if !path_ok {
                errs.push("PPTH path differs".into());
            }
            if t.grid.is_some() && !dat.sections.iter().any(|s| matches!(s.content, Content::BeatGrid(_))) {
                errs.push("no beat grid".into());
            }
        }
        if let Some(ext) = parsed.get("EXT") {
            use rekordcrate::anlz::Content;
            let want = (((t.duration_ms.unwrap_or(0) as f64) + t.timing.as_ref().map(|x| x.offset_ms).unwrap_or(0.0).max(0.0)) / 1000.0 * 150.0).ceil() as usize;
            for s in &ext.sections {
                if let Content::WaveformDetail(w) = &s.content {
                    if (w.data.len() as i64 - want.max(1) as i64).abs() > 1 {
                        errs.push(format!("PWV3 {} entries, want {want}", w.data.len()));
                    }
                }
            }
        }
        if !errs.is_empty() {
            anlz_bad += 1;
            r.track(&t.uid, format!("ANLZ: {}", errs.join("; ")));
        }
    }
    r.add("ANLZ (rekordcrate)", anlz_bad == 0, format!("{} of {n} tracks: DAT/EXT/2EX parse, beats, first beat, cues, path, detail length", n - anlz_bad));

    // ---- what the players' format can't hold
    let twice: Vec<&str> = playlists
        .iter()
        .filter(|n| n.tracks.iter().collect::<HashSet<_>>().len() < n.tracks.len())
        .map(|n| n.name.as_str())
        .collect();
    if !twice.is_empty() {
        r.add("songs in a playlist more than once", true, format!("listed once on the stick, the players' library can't repeat a song: {}", twice.join(", ")));
    }

    // ---- OneLibrary
    if opts.one_library {
        let scratch = crate::usb::unique_scratch("verify");
        match crate::onelib::open_decrypted(&root.join("PIONEER/rekordbox/exportLibrary.db"), &scratch) {
            Ok(c) => {
                let mut ic: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap_or_else(|e| e.to_string());
                let fk = c.prepare("PRAGMA foreign_key_check").and_then(|mut s| s.query_map([], |_| Ok(())).map(|r| r.count())).unwrap_or(usize::MAX);
                if fk != 0 {
                    ic = format!("{ic}, {fk} foreign-key violations");
                }
                let count = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap_or(-1) };
                let contents = count("SELECT COUNT(*) FROM content");
                let pls = count("SELECT COUNT(*) FROM playlist");
                let cues = count("SELECT COUNT(*) FROM cue");
                let want_cues: usize = exported.iter().map(|t| t.cues.len()).sum();
                let rated = count("SELECT COUNT(*) FROM content WHERE COALESCE(rating,0) != 0 OR color_id IS NOT NULL");
                let mut bad = 0;
                for t in &exported {
                    let m = &manifest.tracks[&t.uid];
                    let row: Option<(String, i64, String)> = c
                        .query_row(
                            "SELECT title, bpmx100, analysisDataFilePath FROM content WHERE path = ?",
                            [&m.usb_path],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                        )
                        .ok();
                    match row {
                        Some((title, bpm, anlz)) if title == t.display_title() && bpm == (t.bpm.unwrap_or(0.0) * 100.0).round() as i64 && anlz == format!("{}/ANLZ0000.DAT", m.anlz_dir) => {}
                        other => {
                            bad += 1;
                            r.track(&t.uid, format!("exportLibrary.db row {:?}", other));
                        }
                    }
                }
                r.add(
                    "exportLibrary.db (SQLCipher → SQLite)",
                    ic == "ok" && contents == n as i64 && pls == playlists.len() as i64 && cues == want_cues as i64 && rated == 0 && bad == 0,
                    format!("integrity + foreign keys {ic}; {contents} contents (want {n}), {pls} playlists (want {}), {cues} cues (want {want_cues}), {bad} rows differ, rating/colour rows {rated}", playlists.len()),
                );
            }
            Err(e) => r.add("exportLibrary.db (SQLCipher → SQLite)", false, e),
        }
        let _ = std::fs::remove_dir_all(&scratch);
    }
    r.finish()
}

/// Verify a rekordbox XML we wrote against the library it came from.
pub fn verify_xml(text: &str, lib: &Library) -> VerifyReport {
    let mut r = VerifyReport::default();
    match quick_xml::de::from_str::<rekordcrate::xml::Document>(text) {
        Ok(_) => r.add("schema (rekordcrate::xml)", true, "parsed"),
        Err(e) => r.add("schema (rekordcrate::xml)", false, e.to_string()),
    }
    let doc = match crate::xml::read(text) {
        Ok(d) => d,
        Err(e) => {
            r.add("parse", false, e);
            return r.finish();
        }
    };
    let want: Vec<&crate::model::Track> = lib.tracks.iter().filter(|t| t.path.is_some()).collect();
    let by_loc: HashMap<String, &crate::xml::XTrack> = doc.tracks.iter().map(|t| (t.location.clone(), t)).collect();
    let mut bad = 0;
    for t in &want {
        let loc = crate::xml::location(t.path.as_ref().unwrap());
        let Some(x) = by_loc.get(&loc) else {
            bad += 1;
            r.track(&t.uid, "not in XML".into());
            continue;
        };
        let mut errs = vec![];
        if x.has_rating || x.has_colour {
            errs.push("Rating/Colour written".to_string());
        }
        if x.name != t.display_title() {
            errs.push(format!("name {:?}", x.name));
        }
        let off = t.timing.as_ref().map(|x| x.offset_ms).unwrap_or(0.0);
        let secs = t.grid.as_ref().map(|g| grid::sections(g, off)).unwrap_or_default();
        if x.tempos.len() != secs.len() {
            errs.push(format!("{} TEMPO, want {}", x.tempos.len(), secs.len()));
        } else if let (Some(a), Some(b)) = (x.tempos.first(), secs.first()) {
            if (a.0 * 1000.0 - b.ms).abs() > 0.6 || (a.1 - b.bpm).abs() > 0.006 || a.2 != b.beat_in_bar as i64 {
                errs.push(format!("TEMPO {:?} want ({:.3}, {:.2}, {})", a, b.ms / 1000.0, b.bpm, b.beat_in_bar));
            }
        }
        if x.marks.len() != t.cues.len() {
            errs.push(format!("{} marks, want {}", x.marks.len(), t.cues.len()));
        }
        if x.tonality != t.key.as_deref().and_then(crate::keys::camelot_to_name).unwrap_or("") {
            errs.push(format!("key {:?}", x.tonality));
        }
        if !errs.is_empty() {
            bad += 1;
            r.track(&t.uid, errs.join(", "));
        }
    }
    r.add("tracks", bad == 0 && doc.tracks.len() == want.len(), format!("{} of {} tracks match (name, TEMPO, marks, key, no Rating/Colour)", want.len() - bad, want.len()));
    let want_pl = lib.nodes.iter().filter(|n| !n.folder).count();
    r.add("playlists", doc.playlists.len() == want_pl, format!("{} playlists (want {want_pl})", doc.playlists.len()));
    r.finish()
}
