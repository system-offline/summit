//! Files on disk: names, checksums, unzipping, and the guard that keeps every folder Summit writes to away from
//! the music library.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::{Result, SourceError};
use crate::model::StagedFile;

pub const AUDIO_EXT: [&str; 11] = ["mp3", "wav", "aif", "aiff", "flac", "m4a", "aac", "ogg", "opus", "wma", "alac"];
const ART_EXT: [&str; 4] = ["jpg", "jpeg", "png", "gif"];
/// Names browsers use while a download is still being written.
const TEMP_EXT: [&str; 5] = ["crdownload", "download", "part", "partial", "tmp"];

pub fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn is_audio(p: &Path) -> bool {
    AUDIO_EXT.contains(&ext(p).as_str())
}

pub fn is_zip(p: &Path) -> bool {
    ext(p) == "zip"
}

pub fn is_temp(p: &Path) -> bool {
    TEMP_EXT.contains(&ext(p).as_str()) || p.file_name().map(|n| n.to_string_lossy().starts_with('.')).unwrap_or(true)
}

pub fn role(p: &Path) -> &'static str {
    let e = ext(p);
    if AUDIO_EXT.contains(&e.as_str()) {
        "audio"
    } else if ART_EXT.contains(&e.as_str()) {
        "artwork"
    } else {
        "other"
    }
}

/// A folder Summit may create and write in? Never the music library, Apple Music's folders, or rekordbox's.
pub fn check_folder(p: &Path) -> Result<()> {
    if !p.is_absolute() {
        return Err(SourceError::Other("the folder must be a full path".into()));
    }
    let low = p.to_string_lossy().to_lowercase();
    let home = std::env::var("HOME").unwrap_or_default().to_lowercase();
    let bad = low.contains("/music/music")
        || low.contains("/music/itunes")
        || low.contains("automatically add to")
        || low.contains(".musiclibrary")
        || low.contains("/pioneer")
        || low.contains("rekordbox")
        || (!home.is_empty() && (low == format!("{home}/music") || low.starts_with(&format!("{home}/music/"))));
    if bad {
        return Err(SourceError::Other("that folder belongs to the music library: Summit never writes there".into()));
    }
    Ok(())
}

/// A file name that is safe everywhere: no separators, control characters or leading dots; NFC; ≤ 180 bytes.
pub fn safe_name(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let mut out: String = s
        .nfc()
        .map(|c| match c {
            '/' | '\\' | ':' => '-',
            '\0'..='\u{1f}' | '\u{7f}' => ' ',
            '<' | '>' | '"' | '|' | '?' | '*' => '_',
            c => c,
        })
        .collect();
    out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let out = out.trim_matches(|c: char| c == '.' || c == ' ').to_string();
    let mut cut = out;
    while cut.len() > 180 {
        cut.pop();
    }
    if cut.is_empty() {
        "untitled".into()
    } else {
        cut
    }
}

/// `safe_name` for "name.ext", keeping the extension when shortening.
pub fn safe_file_name(name: &str) -> String {
    let (stem, e) = match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i - 1 <= 8 && name[i + 1..].chars().all(|c| c.is_ascii_alphanumeric()) && i + 1 < name.len() => (&name[..i], name[i + 1..].to_lowercase()),
        _ => return safe_name(name),
    };
    let mut stem = safe_name(stem);
    while stem.len() + e.len() + 1 > 180 {
        stem.pop();
    }
    format!("{stem}.{e}")
}

pub fn sha256_file(p: &Path) -> Result<(String, u64)> {
    let mut f = fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((h.finalize().iter().map(|b| format!("{b:02x}")).collect(), n))
}

/// Where `name` can go in `dir` without clobbering a different file: the plain name when free or when the file
/// there is this very content (`sha`), else "name (2).ext", "name (3).ext"…
pub fn free_path(dir: &Path, name: &str, sha: Option<&str>) -> Result<(PathBuf, bool)> {
    let p0 = Path::new(name);
    let (stem, e) = (p0.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), ext(p0));
    for i in 1..1000 {
        let candidate = if i == 1 { dir.join(name) } else if e.is_empty() { dir.join(format!("{stem} ({i})")) } else { dir.join(format!("{stem} ({i}).{e}")) };
        if !candidate.exists() {
            return Ok((candidate, false));
        }
        if let Some(sha) = sha {
            if candidate.is_file() && sha256_file(&candidate)?.0 == sha {
                return Ok((candidate, true));
            }
        }
    }
    Err(SourceError::Io("too many files with the same name".into()))
}

/// Move within a volume, copy + remove across volumes.
pub fn move_file(from: &Path, to: &Path) -> Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    fs::copy(from, to)?;
    fs::remove_file(from)?;
    Ok(())
}

/// Put a finished file into `dir` under `name`, idempotently. `keep_source`: copy instead of move.
pub fn place(src: &Path, dir: &Path, name: &str, keep_source: bool) -> Result<StagedFile> {
    fs::create_dir_all(dir)?;
    let (sha, bytes) = sha256_file(src)?;
    let (dest, same) = free_path(dir, &safe_file_name(name), Some(&sha))?;
    if same {
        if !keep_source {
            let _ = fs::remove_file(src);
        }
    } else if keep_source {
        fs::copy(src, &dest)?;
    } else {
        move_file(src, &dest)?;
    }
    Ok(staged(&dest, bytes, sha))
}

fn staged(path: &Path, bytes: u64, sha256: String) -> StagedFile {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let (track_number, title) = split_track_number(&stem);
    let is_audio = role(path) == "audio";
    StagedFile { path: path.to_string_lossy().into_owned(), bytes, sha256, track_number: track_number.filter(|_| is_audio), title: Some(title).filter(|_| is_audio), role: role(path).into() }
}

/// "Artist - Album - 03 Title" / "03 Title" / "03. Title" → (3, "Title").
pub fn split_track_number(stem: &str) -> (Option<u32>, String) {
    let last = stem.rsplit(" - ").next().unwrap_or(stem).trim();
    let digits: String = last.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() && digits.len() <= 3 {
        let rest = last[digits.len()..].trim_start_matches(['.', '-', ' ', '_']).trim();
        if !rest.is_empty() {
            return (digits.parse().ok(), rest.to_string());
        }
    }
    (None, last.to_string())
}

/// Unzip a release into `dir` (flat: Bandcamp zips have no folders). Entry names are reduced to their file name,
/// so nothing can land outside `dir`. Re-running over the same content rewrites nothing.
pub fn unzip(zip_path: &Path, dir: &Path) -> Result<Vec<StagedFile>> {
    const MAX_ENTRIES: usize = 2000;
    const MAX_BYTES: u64 = 16 << 30;
    let f = fs::File::open(zip_path)?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| SourceError::Io(format!("not a usable zip ({e})")))?;
    if z.len() > MAX_ENTRIES {
        return Err(SourceError::Io("the zip has too many files".into()));
    }
    fs::create_dir_all(dir)?;
    let tmp_dir = dir.join(".unzipping");
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir)?;
    let mut out = Vec::new();
    let mut total = 0u64;
    let run = (|| -> Result<()> {
        for i in 0..z.len() {
            let mut e = z.by_index(i).map_err(|e| SourceError::Io(format!("bad zip entry ({e})")))?;
            if e.is_dir() {
                continue;
            }
            let Some(name) = e.enclosed_name().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())) else {
                continue;
            };
            if name.starts_with('.') || name == "Thumbs.db" {
                continue;
            }
            let tmp = tmp_dir.join(format!("{i}.tmp"));
            let mut w = fs::File::create(&tmp)?;
            let mut buf = vec![0u8; 1 << 20];
            loop {
                let k = e.read(&mut buf).map_err(|e| SourceError::Io(format!("the zip is damaged ({e})")))?;
                if k == 0 {
                    break;
                }
                total += k as u64;
                if total > MAX_BYTES {
                    return Err(SourceError::Io("the zip unpacks to more than 16 GB".into()));
                }
                w.write_all(&buf[..k])?;
            }
            w.sync_all().ok();
            drop(w);
            out.push(place(&tmp, dir, &name, false)?);
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp_dir);
    run?;
    if !out.iter().any(|f| f.role == "audio") {
        return Err(SourceError::Io("the zip has no audio files in it".into()));
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// The file name a server suggests: `Content-Disposition: attachment; filename*=UTF-8''…` or `filename="…"`.
pub fn disposition_name(header: &str) -> Option<String> {
    let mut plain = None;
    for part in header.split(';').map(str::trim) {
        if let Some(v) = part.strip_prefix("filename*=") {
            let v = v.trim_matches('"');
            let enc = v.splitn(3, '\'').nth(2).unwrap_or(v);
            let name = percent_encoding::percent_decode_str(enc).decode_utf8_lossy().into_owned();
            if !name.is_empty() {
                return Some(name);
            }
        } else if let Some(v) = part.strip_prefix("filename=") {
            plain = Some(v.trim_matches('"').to_string()).filter(|x| !x.is_empty());
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(safe_name("AC/DC: Back\\in <Black>?"), "AC-DC- Back-in _Black__");
        assert_eq!(safe_name("  ..hidden  "), "hidden");
        assert_eq!(safe_name("../../etc/passwd"), "-..-etc-passwd");
        assert_eq!(safe_file_name("a/b.m4a"), "a-b.m4a");
        assert_eq!(safe_name(""), "untitled");
        assert!(safe_file_name(&format!("{}.flac", "é".repeat(200))).len() <= 180);
        assert_eq!(split_track_number("Mira - Night Works - 03 Glass"), (Some(3), "Glass".into()));
        assert_eq!(split_track_number("03. Glass"), (Some(3), "Glass".into()));
        assert_eq!(split_track_number("1999"), (None, "1999".into()));
        assert_eq!(disposition_name("attachment; filename=\"x.zip\"; filename*=UTF-8''Mira%20-%20N%C3%A9on.zip").as_deref(), Some("Mira - Néon.zip"));
        assert_eq!(disposition_name("attachment; filename=\"plain.m4a\"").as_deref(), Some("plain.m4a"));
    }

    #[test]
    fn library_folders_are_refused() {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/Users/x".into());
        for bad in [
            format!("{home}/Music/Music/Media.localized/Automatically Add to Music.localized"),
            format!("{home}/Music/iTunes"),
            format!("{home}/Music/staging"),
            format!("{home}/Library/Pioneer/rekordbox"),
            "relative/path".to_string(),
        ] {
            assert!(check_folder(Path::new(&bad)).is_err(), "{bad}");
        }
        assert!(check_folder(Path::new(&format!("{home}/Downloads/Summit Inbox"))).is_ok());
    }

    #[test]
    fn place_is_idempotent_and_never_clobbers() {
        let d = tempfile::tempdir().unwrap();
        let stage = d.path().join("stage");
        let a = d.path().join("a.tmp");
        fs::write(&a, b"one").unwrap();
        let f1 = place(&a, &stage, "Track.m4a", false).unwrap();
        assert!(f1.path.ends_with("stage/Track.m4a") && !a.exists());
        fs::write(&a, b"one").unwrap();
        let f2 = place(&a, &stage, "Track.m4a", false).unwrap();
        assert_eq!(f1, f2, "same content lands on the same file");
        fs::write(&a, b"two").unwrap();
        let f3 = place(&a, &stage, "Track.m4a", true).unwrap();
        assert!(f3.path.ends_with("Track (2).m4a") && a.exists(), "different content gets its own name; keep_source copies");
        assert_eq!(fs::read_dir(&stage).unwrap().count(), 2);
    }
}
