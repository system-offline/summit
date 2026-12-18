//! Phone audio and cover art (was src/summit/media.py, streaming.py):
//! - high: lossless files (AIFF, WAV, FLAC, ALAC) as 256k AAC under `cache/stream`; MP3 and lossy AAC as they are;
//! - low: everything as 128k AAC under `cache/stream128`, unless the file is already that small.
//!
//! Copies are made ahead of time (the "phone copies" job, low priority) and on demand. The cache names and
//! freshness rule (copy at least as new as the file) are the Python service's, so its copies are reused. Cover
//! art: square JPEGs under `cache/art/<uid>_<size>.jpg`. Library files are only ever read.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use serde_json::{json, Value};
use summit_core::Db;

use crate::phone::TrackFile;
use crate::transcode;

pub const LOW_KBPS: f64 = 128.0;
pub const LOSSY_KBPS: f64 = 400.0;
pub const OFFLINE_MB: i64 = 6144;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Q {
    High,
    Low,
}

impl Q {
    pub fn parse(s: &str) -> Q {
        if s == "low" {
            Q::Low
        } else {
            Q::High
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Q::High => "high",
            Q::Low => "low",
        }
    }
}

pub fn mime(format: &str) -> &'static str {
    match format {
        "aiff" | "aif" => "audio/aiff",
        "m4a" => "audio/mp4",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        _ => "application/octet-stream",
    }
}

fn kbps(t: &TrackFile) -> f64 {
    if t.duration_s > 0.0 {
        t.size as f64 * 8.0 / t.duration_s / 1000.0
    } else {
        9999.0
    }
}

pub fn needs_transcode(t: &TrackFile, q: Q) -> bool {
    let f = t.format.as_str();
    match q {
        Q::Low => !((f == "mp3" || f == "m4a") && kbps(t) <= LOW_KBPS + 32.0),
        Q::High => match f {
            "mp3" => false,
            "m4a" if t.duration_s > 0.0 => kbps(t) > LOSSY_KBPS,
            _ => true,
        },
    }
}

fn mtime(p: &Path) -> Option<f64> {
    let m = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(m.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64())
}

/// One job's state in the shape the Mac's `JobState` reads: {running, stage, progress, code, stopped, log}.
#[derive(Default)]
pub struct Job {
    pub state: Mutex<JobInner>,
    pub stop: AtomicBool,
}

#[derive(Default, Clone)]
pub struct JobInner {
    pub running: bool,
    pub stage: Option<String>,
    pub progress: Option<(usize, usize)>,
    pub code: Option<i32>,
    pub stopped: bool,
    pub log: VecDeque<String>,
}

impl Job {
    pub fn json(&self) -> Value {
        let s = self.state.lock().unwrap();
        json!({"running": s.running, "stage": s.stage, "progress": s.progress.map(|(a, b)| json!([a, b])),
               "code": s.code, "stopped": s.stopped, "log": s.log.iter().collect::<Vec<_>>()})
    }
    pub fn log(&self, line: impl Into<String>) {
        let mut s = self.state.lock().unwrap();
        s.log.push_back(line.into());
        while s.log.len() > 8 {
            s.log.pop_front();
        }
    }
}

pub struct Media {
    pub cache: PathBuf,
    db: Arc<Db>,
    locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    prefetch: Arc<(Mutex<VecDeque<(TrackFile, Q)>>, Condvar)>,
    pub copies: Arc<Job>,
    closed: Arc<AtomicBool>,
}

impl Media {
    pub fn new(db: Arc<Db>, cache: PathBuf) -> Arc<Media> {
        let m = Arc::new(Media {
            cache,
            db,
            locks: Mutex::new(HashMap::new()),
            prefetch: Arc::new((Mutex::new(VecDeque::new()), Condvar::new())),
            copies: Arc::new(Job::default()),
            closed: Arc::new(AtomicBool::new(false)),
        });
        let weak = Arc::downgrade(&m);
        let (pf, closed) = (m.prefetch.clone(), m.closed.clone());
        std::thread::Builder::new()
            .name("summit-prefetch".into())
            .spawn(move || {
                crate::sys::background_thread();
                loop {
                    let item = {
                        let mut q = pf.0.lock().unwrap();
                        while q.is_empty() && !closed.load(Ordering::Relaxed) {
                            q = pf.1.wait(q).unwrap();
                        }
                        if closed.load(Ordering::Relaxed) {
                            return;
                        }
                        q.pop_front()
                    };
                    let Some(m) = weak.upgrade() else { return };
                    if let Some((t, q)) = item {
                        let _ = m.stream_file(&t, q);
                    }
                }
            })
            .ok();
        m
    }

    /// Stop the prefetch thread and any phone-copies job (the server is going off).
    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        self.prefetch.1.notify_all();
        self.copies.stop.store(true, Ordering::Relaxed);
    }

    fn lock(&self, key: &str) -> Arc<Mutex<()>> {
        self.locks.lock().unwrap().entry(key.to_string()).or_default().clone()
    }

    pub fn cached_path(&self, t: &TrackFile, q: Q) -> PathBuf {
        self.cache.join(if q == Q::Low { "stream128" } else { "stream" }).join(format!("{}.m4a", t.uid))
    }

    pub fn is_ready(&self, t: &TrackFile, q: Q) -> bool {
        !needs_transcode(t, q) || mtime(&self.cached_path(t, q)).is_some_and(|m| m >= t.mtime_s.floor())
    }

    /// (file, media type) for this track in quality q, converting it now if needed.
    pub fn stream_file(&self, t: &TrackFile, q: Q) -> Result<(PathBuf, &'static str), String> {
        if !needs_transcode(t, q) {
            return Ok((PathBuf::from(&t.path), mime(&t.format)));
        }
        let out = self.cached_path(t, q);
        let l = self.lock(&format!("{}:{}", q.name(), t.uid));
        let _g = l.lock().unwrap();
        if !self.is_ready(t, q) {
            let dir = out.parent().unwrap();
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            let tmp = dir.join(format!(".{}.{}.part.m4a", t.uid, std::process::id()));
            let r = transcode::to_aac(Path::new(&t.path), &tmp, if q == Q::Low { 128 } else { 256 })
                .and_then(|_| std::fs::rename(&tmp, &out).map_err(|e| e.to_string()));
            if r.is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
            r?;
        }
        Ok((out, "audio/mp4"))
    }

    pub fn prefetch(&self, items: Vec<TrackFile>, q: Q) {
        let mut pq = self.prefetch.0.lock().unwrap();
        for t in items {
            if !pq.iter().any(|(x, k)| x.uid == t.uid && *k == q) && !self.is_ready(&t, q) {
                pq.push_back((t, q));
            }
        }
        self.prefetch.1.notify_one();
    }

    /// Per quality: tracks that can be sent right away, out of all present ones.
    pub fn coverage(&self, tracks: &[TrackFile]) -> Value {
        let mut o = serde_json::Map::new();
        for q in [Q::High, Q::Low] {
            let ready = tracks.iter().filter(|t| self.is_ready(t, q)).count();
            o.insert(q.name().into(), json!({"ready": ready, "total": tracks.len()}));
        }
        Value::Object(o)
    }

    /// The phone's offline set: the most recently added tracks whose 128k copies fit in the budget, newest first.
    pub fn offline_set(&self, tracks: &[TrackFile], budget_mb: i64) -> Value {
        let mut ts: Vec<&TrackFile> = tracks.iter().collect();
        ts.sort_by(|a, b| b.added_s.partial_cmp(&a.added_s).unwrap_or(std::cmp::Ordering::Equal));
        let budget = budget_mb as u64 * 1024 * 1024;
        let (mut used, mut out) = (0u64, vec![]);
        let mut oldest = Value::Null;
        for t in ts {
            let p = if needs_transcode(t, Q::Low) { self.cached_path(t, Q::Low) } else { PathBuf::from(&t.path) };
            let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            if size == 0 {
                continue;
            }
            if used + size > budget {
                break;
            }
            used += size;
            oldest = json!(t.added_s);
            out.push(json!({"id": t.uid, "bytes": size}));
        }
        json!({"budget_mb": budget_mb, "bytes": used, "tracks": out, "oldest_added": oldest})
    }

    /// Make every track's phone copies (low first: it's what cellular plays), on `workers` background threads.
    pub fn start_copies(self: &Arc<Self>, workers: usize) -> Value {
        {
            let mut s = self.copies.state.lock().unwrap();
            if s.running {
                drop(s);
                return self.copies.json();
            }
            *s = JobInner { running: true, stage: Some("stream".into()), ..Default::default() };
        }
        self.copies.stop.store(false, Ordering::Relaxed);
        let m = self.clone();
        std::thread::spawn(move || {
            let tracks = m.db.read(crate::phone::track_files).unwrap_or_default();
            let todo: Vec<(TrackFile, Q)> = [Q::Low, Q::High]
                .into_iter()
                .flat_map(|q| tracks.iter().filter(move |_| true).map(move |t| (t.clone(), q)))
                .filter(|(t, q)| !m.is_ready(t, *q))
                .collect();
            let total = todo.len();
            m.copies.log(format!("transcode: {total} tracks"));
            m.copies.state.lock().unwrap().progress = Some((0, total));
            let queue = Arc::new(Mutex::new(VecDeque::from(todo)));
            let done = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let hs: Vec<_> = (0..workers.max(1))
                .map(|_| {
                    let (m, queue, done) = (m.clone(), queue.clone(), done.clone());
                    std::thread::spawn(move || {
                        crate::sys::background_thread();
                        loop {
                            if m.copies.stop.load(Ordering::Relaxed) {
                                return;
                            }
                            let Some((t, q)) = queue.lock().unwrap().pop_front() else { return };
                            if let Err(e) = m.stream_file(&t, q) {
                                m.copies.log(format!("  failed {} ({}): {e}", t.path, q.name()));
                            }
                            let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                            m.copies.state.lock().unwrap().progress = Some((d, total));
                        }
                    })
                })
                .collect();
            for h in hs {
                let _ = h.join();
            }
            let stopped = m.copies.stop.load(Ordering::Relaxed);
            let mut s = m.copies.state.lock().unwrap();
            s.running = false;
            s.stopped = stopped;
            s.code = Some(0);
        });
        self.copies.json()
    }

    pub fn stop_copies(&self) -> Value {
        self.copies.stop.store(true, Ordering::Relaxed);
        self.copies.json()
    }

    /// A square JPEG of the track's cover art, `size` px (16–1024), cached. None: no art.
    pub fn art_file(&self, t: &TrackFile, size: u32) -> Option<PathBuf> {
        let size = size.clamp(16, 1024);
        let dir = self.cache.join("art");
        let out = dir.join(format!("{}_{size}.jpg", t.uid));
        if out.exists() {
            return Some(out);
        }
        let l = self.lock(&format!("art:{}", t.uid));
        let _g = l.lock().unwrap();
        if out.exists() {
            return Some(out);
        }
        // The core's artwork row when the scanner has found it, else the file's own front cover (read only).
        let from_core = t.artwork_id.and_then(|aid| summit_core::scan::artwork_bytes(&self.db, aid).ok().flatten());
        let (bytes, _mime) = match from_core {
            Some(b) => b,
            None => summit_core::media::read_file(Path::new(&t.path), true).ok()?.picture?,
        };
        let jpg = square_jpeg(&bytes, size)?;
        std::fs::create_dir_all(&dir).ok()?;
        let tmp = dir.join(format!(".{}_{size}.{}.tmp", t.uid, std::process::id()));
        std::fs::write(&tmp, jpg).ok()?;
        std::fs::rename(&tmp, &out).ok()?;
        Some(out)
    }
}

/// Centre-crop to a square, scale to `size`, JPEG quality 82 (what `sips` made for the Python service).
pub fn square_jpeg(bytes: &[u8], size: u32) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    let side = w.min(h);
    let sq = img.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    let out = if side > size { sq.resize_exact(size, size, image::imageops::FilterType::CatmullRom) } else { sq };
    let rgb = out.to_rgb8();
    let mut buf = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 82);
    enc.encode_image(&rgb).ok()?;
    Some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(format: &str, size: u64, dur: f64) -> TrackFile {
        TrackFile {
            id: 1,
            uid: "u".into(),
            path: "/x".into(),
            format: format.into(),
            size,
            duration_s: dur,
            mtime_s: 0.0,
            artwork_id: None,
            added_s: 0.0,
            artist: String::new(),
            title: String::new(),
            present: true,
        }
    }

    #[test]
    fn transcode_rules_match_python() {
        // 320k mp3: as is for high, converted for low
        let mp3 = t("mp3", 320_000 / 8 * 200, 200.0);
        assert!(!needs_transcode(&mp3, Q::High));
        assert!(needs_transcode(&mp3, Q::Low));
        // 128k mp3: as is for both
        let small = t("mp3", 128_000 / 8 * 200, 200.0);
        assert!(!needs_transcode(&small, Q::Low));
        // ALAC-sized m4a (1000k): converted; 256k AAC: as is for high
        assert!(needs_transcode(&t("m4a", 1_000_000 / 8 * 200, 200.0), Q::High));
        assert!(!needs_transcode(&t("m4a", 256_000 / 8 * 200, 200.0), Q::High));
        assert!(needs_transcode(&t("aiff", 1, 200.0), Q::High));
        assert!(needs_transcode(&t("wav", 1, 200.0), Q::Low));
    }

    #[test]
    fn square_art() {
        let img = image::RgbImage::from_pixel(300, 200, image::Rgb([200, 10, 10]));
        let mut png = vec![];
        image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let j = square_jpeg(&png, 64).unwrap();
        let back = image::load_from_memory(&j).unwrap();
        assert_eq!((back.width(), back.height()), (64, 64));
    }
}
