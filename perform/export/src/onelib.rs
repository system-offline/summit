//! OneLibrary (Device Library Plus): `PIONEER/rekordbox/exportLibrary.db`, the only library the XDJ-AZ reads
//! (also CDJ-3000X, OPUS-QUAD, OMNIS-DUO). A SQLCipher 4 database with rekordbox's schema (from rbox-onelib),
//! built here as plain SQLite with 80 reserved bytes per page and then encrypted by `sqlcipher.rs`.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{params, Connection};

use crate::keys;
use crate::model::Node;
use crate::sqlcipher;
use crate::usb::Planned;

const SCHEMA: &str = include_str!("onelib_schema.sql");

fn s(o: &Option<String>) -> Option<String> {
    o.clone().filter(|x| !x.is_empty())
}

/// Lowercased, accents kept: what rekordbox puts in `*ForSearch`.
fn search(s: &str) -> String {
    s.to_lowercase()
}

/// Build the plain database at `plain_path` (overwritten).
pub fn build_plain(plain_path: &Path, date: &str, name: &str, plan: &[Planned], nodes: &[Node], ids: &HashMap<i64, i64>) -> Result<(), String> {
    let _ = std::fs::remove_file(plain_path);
    let c = Connection::open(plain_path).map_err(|e| e.to_string())?;
    // Page size 4096 and 80 reserved bytes per page (SQLCipher's IV + HMAC), before any table exists.
    c.execute_batch("PRAGMA foreign_keys = ON; PRAGMA page_size = 4096; PRAGMA journal_mode = DELETE;").map_err(|e| e.to_string())?;
    unsafe {
        let mut n: i32 = sqlcipher::RESERVE as i32;
        let db = c.handle();
        let main = c"main";
        let rc = rusqlite::ffi::sqlite3_file_control(db, main.as_ptr(), rusqlite::ffi::SQLITE_FCNTL_RESERVE_BYTES, &mut n as *mut i32 as *mut _);
        if rc != 0 {
            return Err(format!("reserve bytes: sqlite rc {rc}"));
        }
    }
    let err = |e: rusqlite::Error| e.to_string();
    c.execute_batch("BEGIN").map_err(err)?;
    c.execute_batch(SCHEMA).map_err(err)?;
    c.execute(
        "INSERT INTO property (deviceName, dbVersion, numberOfContents, createdDate, backGroundColorType, myTagMasterDBID) VALUES (?,?,?,?,?,?)",
        params![name, 1000, plan.len() as i64, date, 0, 1],
    )
    .map_err(err)?;

    let mut interned: HashMap<(&str, String), i64> = HashMap::new();
    let mut intern = |c: &Connection, table: &'static str, name: Option<String>| -> Result<Option<i64>, String> {
        let Some(n) = name else { return Ok(None) };
        if let Some(&id) = interned.get(&(table, n.clone())) {
            return Ok(Some(id));
        }
        let id = interned.iter().filter(|((t, _), _)| *t == table).count() as i64 + 1;
        let sql = match table {
            "artist" => "INSERT INTO artist (artist_id, name, nameForSearch) VALUES (?1, ?2, ?3)",
            "genre" => "INSERT INTO genre (genre_id, name) VALUES (?1, ?2)",
            "label" => "INSERT INTO label (label_id, name) VALUES (?1, ?2)",
            "key" => "INSERT INTO key (key_id, name) VALUES (?1, ?2)",
            _ => unreachable!(),
        };
        if table == "artist" {
            c.execute(sql, params![id, n, search(&n)]).map_err(|e| e.to_string())?;
        } else {
            c.execute(sql, params![id, n]).map_err(|e| e.to_string())?;
        }
        interned.insert((table, n), id);
        Ok(Some(id))
    };
    let mut albums: HashMap<(String, Option<i64>), i64> = HashMap::new();
    let mut images: HashMap<String, i64> = HashMap::new();

    for p in plan {
        let t = p.track;
        let Some(&cid) = ids.get(&t.id) else { continue };
        let artist = intern(&c, "artist", s(&t.artist))?;
        let remixer = intern(&c, "artist", s(&t.remixer))?;
        let composer = intern(&c, "artist", s(&t.composer))?;
        let album_artist = intern(&c, "artist", s(&t.album_artist))?;
        let genre = intern(&c, "genre", s(&t.genre))?;
        let label = intern(&c, "label", s(&t.label))?;
        let key = intern(&c, "key", t.key.as_deref().and_then(keys::camelot_to_name).map(String::from))?;
        let image = match &p.artwork {
            Some(a) => Some(match images.get(a) {
                Some(&i) => i,
                None => {
                    let i = images.len() as i64 + 1;
                    c.execute("INSERT INTO image (image_id, path) VALUES (?, ?)", params![i, a]).map_err(err)?;
                    images.insert(a.clone(), i);
                    i
                }
            }),
            None => None,
        };
        let album = match s(&t.album) {
            Some(a) => Some(match albums.get(&(a.clone(), album_artist)) {
                Some(&i) => i,
                None => {
                    let i = albums.len() as i64 + 1;
                    c.execute(
                        "INSERT INTO album (album_id, name, artist_id, image_id, isComplation, nameForSearch) VALUES (?,?,?,?,0,?)",
                        params![i, a, album_artist, image, search(&a)],
                    )
                    .map_err(err)?;
                    albums.insert((a, album_artist), i);
                    i
                }
            }),
            None => None,
        };
        let title = t.display_title();
        let analysed = if p.has_structure { 121 } else { 105 };
        c.execute(
            "INSERT INTO content (content_id, title, titleForSearch, subtitle, bpmx100, length, trackNo, discNo, artist_id_artist, artist_id_remixer,
               artist_id_originalArtist, artist_id_composer, artist_id_lyricist, album_id, genre_id, label_id, key_id, color_id, image_id, djComment, rating,
               releaseYear, releaseDate, dateCreated, dateAdded, path, fileName, fileSize, fileType, bitrate, bitDepth, samplingRate, isrc,
               isHotCueAutoLoadOn, isKuvoDeliverStatusOn, kuvoDeliveryComment, masterDbId, masterContentId, analysisDataFilePath, analysedBits,
               contentLink, hasModified, cueUpdateCount, analysisDataUpdateCount, informationUpdateCount)
             VALUES (?1,?2,?3,'',?4,?5,?6,?7,?8,?9,NULL,?10,NULL,?11,?12,?13,?14,NULL,?15,?16,0,?17,'',?18,?19,?20,?21,?22,?23,?24,?25,?26,'',
               1,0,'',?27,?28,?29,?30,0,0,0,0,0)",
            params![
                cid,
                title,
                search(&title),
                (t.bpm.unwrap_or(0.0) * 100.0).round() as i64,
                (t.duration_ms.unwrap_or(0) as f64 / 1000.0).round() as i64,
                t.track_no.unwrap_or(0),
                t.disc_no.unwrap_or(0),
                artist,
                remixer,
                composer,
                album,
                genre,
                label,
                key,
                image,
                t.comment.clone().unwrap_or_default(),
                t.year.unwrap_or(0),
                crate::xml::date(t.added_at),
                crate::xml::date(t.added_at),
                p.usb_path,
                p.usb_path.rsplit('/').next().unwrap_or(""),
                p.size as i64,
                crate::pdb::file_type(t.format.as_deref(), &p.usb_path),
                t.bitrate.unwrap_or(0),
                t.bit_depth.unwrap_or(16),
                t.sample_rate.unwrap_or(44100),
                0x5355_4d54i64,
                t.id,
                format!("{}/ANLZ0000.DAT", p.anlz_dir),
                analysed,
            ],
        )
        .map_err(err)?;
        // Cues (also in the ANLZ files).
        for q in &t.cues {
            let start = t.pio(q.start_ms).max(0.0);
            let end = q.end_ms.map(|e| t.pio(e).max(0.0));
            let kind = if q.kind == "hot" { q.slot.unwrap_or(0).clamp(0, 7) + 1 } else { 0 };
            c.execute(
                "INSERT INTO cue (content_id, kind, colorTableIndex, cueComment, isActiveLoop, beatLoopNumerator, beatLoopDenominator,
                   inUsec, outUsec, in150FramePerSec, out150FramePerSec, inMpegFrameNumber, outMpegFrameNumber, inMpegAbs, outMpegAbs,
                   inDecodingStartFramePosition, outDecodingStartFramePosition, inFileOffsetInBlock, outFileOffsetInBlock,
                   inNumberOfSampleInBlock, outNumberOfSampleInBlock)
                 VALUES (?,?,0,?,0,0,0,?,?,?,?,0,0,0,0,0,0,0,0,0,0)",
                params![
                    cid,
                    kind,
                    q.name.clone().unwrap_or_default(),
                    (start * 1000.0).round() as i64,
                    end.map(|e| (e * 1000.0).round() as i64).unwrap_or(-1),
                    (start * 0.15).round() as i64,
                    end.map(|e| (e * 0.15).round() as i64).unwrap_or(-1),
                ],
            )
            .map_err(err)?;
        }
    }

    // Playlists: attribute 0 = playlist, 1 = folder; root parent 0; sequenceNo among siblings.
    let mut pid: HashMap<i64, i64> = HashMap::new();
    let mut seqs: HashMap<i64, i64> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        let id = i as i64 + 1;
        let parent = n.parent_id.and_then(|p| pid.get(&p).copied()).unwrap_or(0);
        let seq = {
            let s = seqs.entry(parent).or_insert(0);
            *s += 1;
            *s
        };
        c.execute(
            "INSERT INTO playlist (playlist_id, sequenceNo, name, image_id, attribute, playlist_id_parent) VALUES (?,?,?,NULL,?,?)",
            params![id, seq, n.name, if n.folder { 1 } else { 0 }, parent],
        )
        .map_err(err)?;
        pid.insert(n.id, id);
        if !n.folder {
            let mut k = 0;
            let mut seen = std::collections::HashSet::new();
            for t in &n.tracks {
                if let Some(&cid) = ids.get(t) {
                    if seen.insert(cid) {
                        k += 1;
                        c.execute("INSERT INTO playlist_content (playlist_id, content_id, sequenceNo) VALUES (?,?,?)", params![id, cid, k])
                            .map_err(err)?;
                    }
                }
            }
        }
    }
    c.execute_batch("COMMIT; VACUUM;").map_err(err)?;
    drop(c);
    Ok(())
}

/// Build and encrypt `exportLibrary.db` into `dir`.
pub fn write(dir: &Path, scratch: &Path, date: &str, name: &str, plan: &[Planned], nodes: &[Node], ids: &HashMap<i64, i64>) -> Result<(), String> {
    let plain = scratch.join("exportLibrary.plain.db");
    build_plain(&plain, date, name, plan, nodes, ids)?;
    let bytes = std::fs::read(&plain).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&plain);
    let enc = sqlcipher::encrypt(&bytes, &sqlcipher::onelibrary_key())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join("exportLibrary.db.tmp");
    std::fs::write(&tmp, enc).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join("exportLibrary.db")).map_err(|e| e.to_string())?;
    Ok(())
}

/// Decrypt `exportLibrary.db` into `scratch` and open it read-only (verification).
pub fn open_decrypted(path: &Path, scratch: &Path) -> Result<Connection, String> {
    let enc = std::fs::read(path).map_err(|e| e.to_string())?;
    let plain = sqlcipher::decrypt(&enc, &sqlcipher::onelibrary_key())?;
    let p = scratch.join("exportLibrary.verify.db");
    std::fs::write(&p, plain).map_err(|e| e.to_string())?;
    Connection::open_with_flags(&p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| e.to_string())
}
