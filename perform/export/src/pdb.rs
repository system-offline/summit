//! Device Library: `PIONEER/rekordbox/export.pdb` (+ `exportExt.pdb`) for CDJ-3000, CDJ-2000NXS2, XDJ-XZ/RX3 and
//! older players, written with `rbox-devlib` (DeviceSQL pages). The whole database is rebuilt each export (a few
//! hundred ms for thousands of tracks); audio and ANLZ files are what is incremental.

use std::collections::HashMap;
use std::path::Path;

use rbox_devlib::models::*;
use rbox_devlib::{DeviceLibrary, LibraryCreateOptions};

use crate::keys;
use crate::model::Node;
use crate::usb::Planned;

pub fn file_type(format: Option<&str>, usb_path: &str) -> i32 {
    let ext = format.map(|s| s.to_ascii_lowercase()).unwrap_or_else(|| usb_path.rsplit('.').next().unwrap_or("").to_ascii_lowercase());
    match ext.as_str() {
        "mp3" => 1,
        "m4a" | "aac" | "mp4" | "alac" => 4,
        "flac" => 5,
        "wav" => 11,
        "aif" | "aiff" => 12,
        _ => 0,
    }
}

fn s(o: &Option<String>) -> String {
    o.clone().unwrap_or_default()
}

/// Write export.pdb and exportExt.pdb into `dir` (`…/PIONEER/rekordbox`), replacing old ones.
/// Returns the export track id for each Summit track id.
pub fn write(dir: &Path, date: &str, name: &str, plan: &[Planned], nodes: &[Node]) -> rbox_devlib::Result<HashMap<i64, i64>> {
    std::fs::create_dir_all(dir)?;
    for f in ["export.pdb", "exportExt.pdb"] {
        let p = dir.join(f);
        if p.exists() {
            std::fs::remove_file(&p)?;
        }
    }
    let mut lib = DeviceLibrary::create(dir, &LibraryCreateOptions::new(date, name, 1))?;
    let mut artists: HashMap<String, i64> = HashMap::new();
    let mut albums: HashMap<(String, i64), i64> = HashMap::new();
    let mut genres: HashMap<String, i64> = HashMap::new();
    let mut labels: HashMap<String, i64> = HashMap::new();
    let mut keyids: HashMap<String, i64> = HashMap::new();
    let mut ids = HashMap::new();

    macro_rules! intern {
        ($map:expr, $name:expr, $create:expr) => {{
            let n: String = $name;
            if n.is_empty() {
                0
            } else if let Some(&id) = $map.get(&n) {
                id
            } else {
                let id = $create(&mut lib, n.clone())?;
                $map.insert(n, id);
                id
            }
        }};
    }

    for p in plan {
        let t = p.track;
        let artist_id = intern!(artists, s(&t.artist), |l: &mut DeviceLibrary, n: String| l.create_artist(n).map(|a| a.id));
        let remixer_id = intern!(artists, s(&t.remixer), |l: &mut DeviceLibrary, n: String| l.create_artist(n).map(|a| a.id));
        let composer_id = intern!(artists, s(&t.composer), |l: &mut DeviceLibrary, n: String| l.create_artist(n).map(|a| a.id));
        let album_artist = intern!(artists, s(&t.album_artist), |l: &mut DeviceLibrary, n: String| l.create_artist(n).map(|a| a.id));
        let album_id = {
            let n = s(&t.album);
            if n.is_empty() {
                0
            } else if let Some(&id) = albums.get(&(n.clone(), album_artist)) {
                id
            } else {
                let id = lib.create_album(n.clone(), Some(album_artist).filter(|&a| a != 0))?.id;
                albums.insert((n, album_artist), id);
                id
            }
        };
        let genre_id = intern!(genres, s(&t.genre), |l: &mut DeviceLibrary, n: String| l.create_genre(n).map(|a| a.id));
        let label_id = intern!(labels, s(&t.label), |l: &mut DeviceLibrary, n: String| l.create_label(n).map(|a| a.id));
        let key_name = t.key.as_deref().and_then(keys::camelot_to_name).unwrap_or("").to_string();
        let key_id = {
            if key_name.is_empty() {
                0
            } else if let Some(&id) = keyids.get(&key_name) {
                id
            } else {
                let next = keyids.len() as i64 + 1;
                let id = lib.create_key(key_name.clone(), next)?.id;
                keyids.insert(key_name, id);
                id
            }
        };
        let artwork_id = match &p.artwork {
            Some(a) => lib.create_artwork(a.clone())?.id,
            None => 0,
        };
        let mut c = NewDevContent::new(p.usb_path.clone());
        c.artist_id = artist_id;
        c.remixer_id = remixer_id;
        c.composer_id = composer_id;
        c.album_id = album_id;
        c.genre_id = genre_id;
        c.label_id = label_id;
        c.key_id = key_id;
        c.artwork_id = artwork_id;
        c.master_content_id = t.id;
        c.master_db_id = 0x5355_4d54; // "SUMT"
        c.sample_rate = t.sample_rate.unwrap_or(44100);
        c.file_size = p.size as i64;
        c.bitrate = t.bitrate.unwrap_or(0);
        c.bpmx100 = (t.bpm.unwrap_or(0.0) * 100.0).round() as i64;
        c.length = (t.duration_ms.unwrap_or(0) as f64 / 1000.0).round() as i32;
        c.track_no = t.track_no.unwrap_or(0);
        c.disc_no = t.disc_no.unwrap_or(0) as i32;
        c.release_year = t.year.unwrap_or(0) as i32;
        c.bit_depth = t.bit_depth.unwrap_or(16) as i32;
        c.color_id = 0; // never write colour
        c.rating = 0; // never write stars
        c.file_type = file_type(t.format.as_deref(), &p.usb_path);
        c.title = t.display_title();
        c.comment = s(&t.comment);
        c.hot_cue_auto_load = "ON".into();
        c.date_added = crate::xml::date(t.added_at);
        c.analysis_date = date.into();
        c.analysis_path = format!("{}/ANLZ0000.DAT", p.anlz_dir);
        let row = lib.insert_content(c)?;
        ids.insert(t.id, row.id);
    }

    // Playlist tree, preserving order (seq = position among siblings).
    let mut pid: HashMap<i64, i64> = HashMap::new();
    for n in nodes {
        let parent = n.parent_id.and_then(|p| pid.get(&p).copied()).unwrap_or(0);
        let row = if n.folder {
            lib.create_playlist_folder(n.name.clone(), Some(parent), None)?
        } else {
            lib.create_playlist(n.name.clone(), Some(parent), None)?
        };
        pid.insert(n.id, row.id);
        if !n.folder {
            let mut seen = std::collections::HashSet::new();
            for t in &n.tracks {
                if let Some(&cid) = ids.get(t) {
                    if seen.insert(cid) {
                        lib.create_playlist_content(row.id, cid, None)?;
                    }
                }
            }
        }
    }
    lib.save()?;
    Ok(ids)
}
