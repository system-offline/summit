//! The hub: the three services, what was read from them (a cache, on disk, no secrets), the download queue and
//! the inbox watcher.
//!
//! State is one JSON file (`<data>/sources/state.json`, written atomically). Jobs are keyed by the remote item's
//! id, so asking twice is one job, and a finished job stays as a ledger entry: re-running never downloads or
//! duplicates anything.
//!
//! Only what the user is entitled to is fetched: Bandcamp purchases. Everything else becomes a "needs you" job
//! with a link, and the file the user then saves is picked up from the inbox.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::bandcamp::Bandcamp;
use crate::beatport::Beatport;
use crate::error::{redact_url, Result, SourceError};
use crate::files;
use crate::http::{Http, Pace, Polite};
use crate::matching;
use crate::model::*;
use crate::now_ms;
use crate::secrets::SecretStore;
use crate::service::{Ctx, Resolved, Source};
use crate::soundcloud::Soundcloud;

const MAX_ATTEMPTS: u32 = 5;
/// A file must fit a waiting job at least this well to be claimed without asking.
const CLAIM_SCORE: f32 = 0.72;
/// A file's size must have been still for this long before it is touched.
const SETTLE_MS: i64 = 2500;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub staging: Option<String>,
    pub inbox: Option<String>,
    pub also_watch: Option<Vec<String>>,
    /// The format Bandcamp purchases are fetched in.
    pub bandcamp_format: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { staging: None, inbox: None, also_watch: None, bandcamp_format: "alac".into() }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    settings: Settings,
    #[serde(default)]
    collections: Vec<Collection>,
    #[serde(default)]
    selected: BTreeSet<String>,
    #[serde(default)]
    tracks: BTreeMap<String, RemoteTrack>,
    #[serde(default)]
    jobs: BTreeMap<String, Job>,
    /// Items the user dismissed ("not for my library").
    #[serde(default)]
    hidden: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RefreshStatus {
    pub running: bool,
    /// The list being read right now.
    pub current: Option<String>,
    pub done: u32,
    pub total: u32,
    pub started_at_ms: Option<i64>,
    pub finished_at_ms: Option<i64>,
    /// One entry per list that could not be read.
    pub errors: Vec<RefreshError>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RefreshError {
    /// The list's id.
    pub collection: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FindError {
    pub service: Service,
    pub code: String,
    pub message: String,
}

/// A link that runs a search in the user's browser.
#[derive(Debug, Clone, Serialize)]
pub struct SearchLink {
    pub service: Service,
    pub url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FindResult {
    pub query: FindQuery,
    /// Best first.
    pub matches: Vec<StoreMatch>,
    pub links: Vec<SearchLink>,
    /// Stores that could not be searched.
    pub errors: Vec<FindError>,
}

pub struct Config {
    /// `<data>/sources`: state, partial downloads, and (by default) the staging folder.
    pub dir: PathBuf,
    /// Default inbox (the app: `~/Downloads/Summit Inbox`).
    pub inbox: PathBuf,
    /// Default extra folders to watch (the app: `~/Downloads`).
    pub also_watch: Vec<PathBuf>,
    pub pace: Pace,
    /// Run the queue and the inbox watcher on a background thread. Off in tests, which step with `run_pending`.
    pub background: bool,
    /// [downloads] May the queue fetch Bandcamp purchases itself? The app says no (user decision 2026-12-19:
    /// "manual zip"): a purchase then becomes a "needs you" job that opens the item's page, and the zip the user
    /// saves is picked up from the inbox. The downloader stays for the crate's own tests.
    pub bandcamp_automatic: bool,
}

impl Config {
    /// Everything under one folder: tests and the mock mode.
    pub fn in_dir(dir: &Path) -> Config {
        Config { dir: dir.to_path_buf(), inbox: dir.join("inbox"), also_watch: Vec::new(), pace: Pace::none(), background: false, bandcamp_automatic: true }
    }

    /// The app's layout.
    pub fn for_app(data_dir: &Path) -> Config {
        let dir = data_dir.join("sources");
        match std::env::var("HOME").ok().filter(|h| !h.is_empty()) {
            Some(home) => {
                let dl = PathBuf::from(home).join("Downloads");
                Config { inbox: dl.join("Summit Inbox"), also_watch: vec![dl], dir, pace: Pace::default(), background: true, bandcamp_automatic: false }
            }
            None => Config { inbox: dir.join("inbox"), also_watch: Vec::new(), dir, pace: Pace::default(), background: true, bandcamp_automatic: false },
        }
    }
}

struct Inner {
    cfg: Config,
    state: Mutex<State>,
    http: Arc<Polite>,
    secrets: Arc<dyn SecretStore>,
    pub soundcloud: Soundcloud,
    pub bandcamp: Bandcamp,
    beatport: Beatport,
    cancel: Mutex<HashMap<String, Arc<AtomicBool>>>,
    refresh: Mutex<RefreshStatus>,
    wake: (Mutex<bool>, Condvar),
    shutdown: AtomicBool,
    worker_on: AtomicBool,
    /// Sizes seen at the last inbox scan: a file is only touched once its size has stopped changing.
    seen_sizes: Mutex<HashMap<PathBuf, (u64, i64)>>,
}

#[derive(Clone)]
pub struct Hub {
    inner: Arc<Inner>,
}

fn job_event(j: &mut Job, what: impl Into<String>) {
    let now = now_ms();
    j.updated_at_ms = now;
    j.log.push(JobEvent { at_ms: now, what: what.into() });
    if j.log.len() > 40 {
        j.log.remove(0);
    }
}

fn mtime_ms(p: &Path) -> i64 {
    fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl Hub {
    pub fn new(cfg: Config, http: Arc<dyn Http>, secrets: Arc<dyn SecretStore>) -> Hub {
        let polite = Arc::new(Polite::new(http, cfg.pace.clone()));
        let cx = Ctx { http: polite.clone(), secrets: secrets.clone() };
        let state = Self::load_state(&cfg.dir);
        let hub = Hub {
            inner: Arc::new(Inner {
                soundcloud: Soundcloud::new(cx.clone()),
                bandcamp: Bandcamp::new(cx),
                beatport: Beatport::new(),
                cfg,
                state: Mutex::new(state),
                http: polite,
                secrets,
                cancel: Mutex::new(HashMap::new()),
                refresh: Mutex::new(RefreshStatus::default()),
                wake: (Mutex::new(false), Condvar::new()),
                shutdown: AtomicBool::new(false),
                worker_on: AtomicBool::new(false),
                seen_sizes: Mutex::new(HashMap::new()),
            }),
        };
        // A job that was mid-download when the app quit goes back in line; its partial file is resumed.
        {
            let mut st = hub.inner.state.lock().unwrap();
            let mut touched = false;
            for j in st.jobs.values_mut().filter(|j| j.state == JobState::Running) {
                j.state = JobState::Queued;
                job_event(j, "The app quit mid-download; picking it up again");
                touched = true;
            }
            if touched {
                hub.save(&st);
            }
        }
        hub
    }

    fn load_state(dir: &Path) -> State {
        match fs::read(dir.join("state.json")) {
            Ok(b) => match serde_json::from_slice(&b) {
                Ok(s) => s,
                Err(_) => {
                    // Unreadable: keep it aside rather than lose a ledger silently, and start clean.
                    let _ = fs::rename(dir.join("state.json"), dir.join(format!("state.broken-{}.json", now_ms())));
                    State::default()
                }
            },
            Err(_) => State::default(),
        }
    }

    fn save(&self, st: &State) {
        let dir = &self.inner.cfg.dir;
        if fs::create_dir_all(dir).is_err() {
            return;
        }
        let tmp = dir.join("state.json.tmp");
        if let Ok(b) = serde_json::to_vec(st) {
            if fs::write(&tmp, b).is_ok() {
                let _ = fs::rename(&tmp, dir.join("state.json"));
            }
        }
    }

    pub fn soundcloud(&self) -> &Soundcloud {
        &self.inner.soundcloud
    }

    pub fn bandcamp(&self) -> &Bandcamp {
        &self.inner.bandcamp
    }

    pub fn source(&self, s: Service) -> &dyn Source {
        match s {
            Service::Soundcloud => &self.inner.soundcloud,
            Service::Bandcamp => &self.inner.bandcamp,
            Service::Beatport => &self.inner.beatport,
        }
    }

    pub fn secrets_kind(&self) -> &'static str {
        self.inner.secrets.kind()
    }

    pub fn transport_kind(&self) -> &'static str {
        self.inner.http.inner_kind()
    }

    // ---- folders -------------------------------------------------------------------------------------------------

    pub fn folders(&self) -> Folders {
        let st = self.inner.state.lock().unwrap();
        self.folders_of(&st)
    }

    fn folders_of(&self, st: &State) -> Folders {
        let cfg = &self.inner.cfg;
        Folders {
            staging: st.settings.staging.clone().unwrap_or_else(|| cfg.dir.join("staging").to_string_lossy().into_owned()),
            inbox: st.settings.inbox.clone().unwrap_or_else(|| cfg.inbox.to_string_lossy().into_owned()),
            also_watch: st.settings.also_watch.clone().unwrap_or_else(|| cfg.also_watch.iter().map(|p| p.to_string_lossy().into_owned()).collect()),
        }
    }

    /// Change folders. `None` leaves one as it is; an empty string goes back to the default.
    pub fn set_folders(&self, staging: Option<String>, inbox: Option<String>, also_watch: Option<Vec<String>>) -> Result<Folders> {
        for p in staging.iter().chain(inbox.iter()).filter(|p| !p.is_empty()) {
            files::check_folder(Path::new(p))?;
        }
        let mut st = self.inner.state.lock().unwrap();
        if let Some(s) = staging {
            st.settings.staging = Some(s).filter(|s| !s.is_empty());
        }
        if let Some(s) = inbox {
            st.settings.inbox = Some(s).filter(|s| !s.is_empty());
        }
        if let Some(w) = also_watch {
            st.settings.also_watch = Some(w.into_iter().filter(|p| Path::new(p).is_absolute()).collect());
        }
        self.save(&st);
        Ok(self.folders_of(&st))
    }

    pub fn settings(&self) -> Settings {
        self.inner.state.lock().unwrap().settings.clone()
    }

    pub fn set_bandcamp_format(&self, format: &str) -> Result<()> {
        if !crate::bandcamp::FORMATS.contains(&format) {
            return Err(SourceError::Unsupported(format!("Bandcamp has no format called {format}")));
        }
        let mut st = self.inner.state.lock().unwrap();
        st.settings.bandcamp_format = format.to_string();
        self.save(&st);
        Ok(())
    }

    // ---- accounts ------------------------------------------------------------------------------------------------

    pub fn accounts(&self, verify: bool) -> Vec<Account> {
        Service::ALL.iter().map(|s| self.source(*s).account(verify)).collect()
    }

    /// Sign out and forget what was read from that service (SoundCloud's terms ask for that; it is right for the
    /// others too). Finished jobs stay: they are files the user has.
    pub fn sign_out(&self, s: Service, forget_app: bool) -> Result<()> {
        if s == Service::Soundcloud && forget_app {
            self.inner.soundcloud.forget_app()?;
        } else {
            self.source(s).sign_out()?;
        }
        let mut st = self.inner.state.lock().unwrap();
        st.collections.retain(|c| c.service != s);
        let keep: BTreeSet<String> = st.jobs.keys().cloned().collect();
        st.tracks.retain(|id, t| t.service != s || keep.contains(id));
        self.save(&st);
        Ok(())
    }

    // ---- reading -------------------------------------------------------------------------------------------------

    /// The lists the user could follow. `fetch`: ask the services (else the cached answer).
    pub fn collections(&self, service: Option<Service>, fetch: bool) -> Result<Vec<Collection>> {
        if fetch {
            for s in Service::ALL.into_iter().filter(|s| service.map(|x| x == *s).unwrap_or(true)) {
                let listed = match self.source(s).collections() {
                    Ok(l) => l,
                    // Asking for everything skips services that are not connected; asking for one says why.
                    Err(SourceError::NotConnected(_)) | Err(SourceError::NeedsSetup(..)) if service.is_none() => continue,
                    Err(e) => return Err(e),
                };
                let mut st = self.inner.state.lock().unwrap();
                let old: HashMap<String, Option<i64>> = st.collections.iter().map(|c| (c.id.clone(), c.refreshed_at_ms)).collect();
                st.collections.retain(|c| c.service != s);
                for mut c in listed {
                    c.refreshed_at_ms = old.get(&c.id).copied().flatten();
                    st.collections.push(c);
                }
                self.save(&st);
            }
        }
        let st = self.inner.state.lock().unwrap();
        Ok(st
            .collections
            .iter()
            .filter(|c| service.map(|x| x == c.service).unwrap_or(true))
            .cloned()
            .map(|mut c| {
                c.selected = st.selected.contains(&c.id);
                c
            })
            .collect())
    }

    pub fn select(&self, id: &str, selected: bool) -> Result<()> {
        let mut st = self.inner.state.lock().unwrap();
        if selected {
            if !st.collections.iter().any(|c| c.id == id) {
                return Err(SourceError::Other(format!("unknown list {id}")));
            }
            st.selected.insert(id.to_string());
        } else {
            st.selected.remove(id);
            // Its tracks leave with it, unless another followed list or a job holds them.
            let jobs: BTreeSet<String> = st.jobs.keys().cloned().collect();
            st.tracks.retain(|tid, t| {
                t.collections.retain(|c| c != id);
                !t.collections.is_empty() || jobs.contains(tid)
            });
        }
        self.save(&st);
        Ok(())
    }

    pub fn refresh_status(&self) -> RefreshStatus {
        self.inner.refresh.lock().unwrap().clone()
    }

    /// Read the followed lists (or the given ones) now. One at a time; a second call while one runs returns the
    /// running status.
    pub fn refresh(&self, only: Option<Vec<String>>) -> RefreshStatus {
        let ids: Vec<String> = {
            let st = self.inner.state.lock().unwrap();
            match only {
                Some(v) => v,
                None => st.selected.iter().cloned().collect(),
            }
        };
        {
            let mut r = self.inner.refresh.lock().unwrap();
            if r.running {
                return r.clone();
            }
            *r = RefreshStatus { running: true, total: ids.len() as u32, started_at_ms: Some(now_ms()), ..Default::default() };
        }
        for id in ids {
            self.inner.refresh.lock().unwrap().current = Some(id.clone());
            let service = id.split(':').next().and_then(Service::parse);
            let got = match service {
                Some(s) => self.source(s).tracks(&id),
                None => Err(SourceError::Other(format!("unknown list {id}"))),
            };
            match got {
                Ok(tracks) => {
                    let mut st = self.inner.state.lock().unwrap();
                    let now: BTreeSet<String> = tracks.iter().map(|t| t.id.clone()).collect();
                    let jobs: BTreeSet<String> = st.jobs.keys().cloned().collect();
                    // Gone from the list: drop the membership, and the track when nothing else holds it.
                    st.tracks.retain(|tid, t| {
                        if !now.contains(tid) {
                            t.collections.retain(|c| *c != id);
                        }
                        !t.collections.is_empty() || jobs.contains(tid) || now.contains(tid)
                    });
                    for mut t in tracks {
                        let mut member: Vec<String> = st.tracks.get(&t.id).map(|o| o.collections.clone()).unwrap_or_default();
                        if !member.contains(&id) {
                            member.push(id.clone());
                        }
                        // A purchase beats a wishlist entry for the same item.
                        if let Some(old) = st.tracks.get(&t.id) {
                            if old.availability.is_direct() && !t.availability.is_direct() {
                                t.availability = old.availability.clone();
                                t.added_at = old.added_at.clone().or(t.added_at);
                            }
                        }
                        t.collections = member;
                        st.tracks.insert(t.id.clone(), t);
                    }
                    let n = now.len() as u32;
                    if let Some(c) = st.collections.iter_mut().find(|c| c.id == id) {
                        c.refreshed_at_ms = Some(now_ms());
                        c.track_count = Some(n);
                    }
                    self.save(&st);
                }
                Err(e) => {
                    self.inner.refresh.lock().unwrap().errors.push(RefreshError { collection: id.clone(), code: e.code().into(), message: e.to_string() });
                }
            }
            self.inner.refresh.lock().unwrap().done += 1;
        }
        let mut r = self.inner.refresh.lock().unwrap();
        r.running = false;
        r.current = None;
        r.finished_at_ms = Some(now_ms());
        r.clone()
    }

    /// `refresh` on its own thread; poll `refresh_status`.
    pub fn refresh_in_background(&self, only: Option<Vec<String>>) {
        if self.inner.refresh.lock().unwrap().running {
            return;
        }
        let hub = self.clone();
        std::thread::Builder::new().name("summit-sources-refresh".into()).spawn(move || drop(hub.refresh(only))).ok();
    }

    /// Cached tracks, newest first, optionally of one list / service.
    pub fn tracks(&self, collection: Option<&str>, service: Option<Service>, include_hidden: bool) -> Vec<TrackRow> {
        let st = self.inner.state.lock().unwrap();
        let mut rows: Vec<TrackRow> = st
            .tracks
            .values()
            .filter(|t| collection.map(|c| t.collections.iter().any(|x| x == c)).unwrap_or(true))
            .filter(|t| service.map(|s| t.service == s).unwrap_or(true))
            .filter(|t| include_hidden || !st.hidden.contains(&t.id))
            .map(|t| TrackRow { hidden: st.hidden.contains(&t.id), job_state: st.jobs.get(&t.id).map(|j| j.state), match_key: matching::key(&t.artist, &t.title, t.mix_name.as_deref()), track: t.clone() })
            .collect();
        rows.sort_by(|a, b| b.track.added_at.cmp(&a.track.added_at).then_with(|| a.track.id.cmp(&b.track.id)));
        rows
    }

    pub fn track(&self, id: &str) -> Option<RemoteTrack> {
        let st = self.inner.state.lock().unwrap();
        st.tracks.get(id).cloned().or_else(|| st.jobs.get(id).map(|j| j.track.clone()))
    }

    pub fn hide(&self, ids: &[String], hidden: bool) {
        let mut st = self.inner.state.lock().unwrap();
        for id in ids {
            if hidden {
                st.hidden.insert(id.clone());
            } else {
                st.hidden.remove(id);
            }
        }
        self.save(&st);
    }

    // ---- the queue -----------------------------------------------------------------------------------------------

    /// Queue items. Idempotent: an item that is queued, running, waiting for the user, done or imported is left as
    /// it is (unless `force`, or its files are gone); a failed or cancelled one is tried again.
    pub fn enqueue(&self, ids: &[String], force: bool) -> Result<Vec<Job>> {
        let mut out = Vec::new();
        {
            let mut st = self.inner.state.lock().unwrap();
            for id in ids {
                let Some(track) = st.tracks.get(id).cloned().or_else(|| st.jobs.get(id).map(|j| j.track.clone())) else {
                    return Err(SourceError::Other(format!("unknown item {id}")));
                };
                let format = match track.service {
                    Service::Bandcamp => st.settings.bandcamp_format.clone(),
                    _ => "original".to_string(),
                };
                let now = now_ms();
                let fresh = |track: RemoteTrack| Job { id: track.id.clone(), track, format: format.clone(), state: JobState::Queued, needs_you: None, bytes_done: 0, bytes_total: None, files: Vec::new(), error: None, error_code: None, attempts: 0, not_before_ms: None, log: Vec::new(), created_at_ms: now, updated_at_ms: now };
                let job = match st.jobs.get_mut(id) {
                    Some(j) => {
                        let files_gone = j.state == JobState::Done && (j.files.is_empty() || j.files.iter().any(|f| !Path::new(&f.path).exists()));
                        let again = force || files_gone || matches!(j.state, JobState::Failed | JobState::Cancelled);
                        if again {
                            j.track = track;
                            j.format = format.clone();
                            j.state = JobState::Queued;
                            j.needs_you = None;
                            j.error = None;
                            j.error_code = None;
                            j.attempts = 0;
                            j.not_before_ms = None;
                            j.bytes_done = 0;
                            job_event(j, if files_gone { "Its files were gone: queued again" } else { "Queued again" });
                        }
                        j.clone()
                    }
                    None => {
                        let mut j = fresh(track);
                        job_event(&mut j, "Queued");
                        st.jobs.insert(id.clone(), j.clone());
                        j
                    }
                };
                out.push(job);
            }
            self.save(&st);
        }
        self.wake();
        Ok(out)
    }

    pub fn jobs(&self) -> Vec<Job> {
        let st = self.inner.state.lock().unwrap();
        let mut v: Vec<Job> = st.jobs.values().cloned().collect();
        for j in v.iter_mut().filter(|j| j.state == JobState::Running) {
            // The app's transport writes the file itself: read progress off the partial file.
            if let Ok(m) = fs::metadata(self.part_path(&j.id, &j.format)) {
                j.bytes_done = j.bytes_done.max(m.len());
            }
        }
        v.sort_by(|a, b| b.updated_at_ms.cmp(&a.updated_at_ms).then_with(|| a.id.cmp(&b.id)));
        v
    }

    pub fn job(&self, id: &str) -> Option<Job> {
        self.inner.state.lock().unwrap().jobs.get(id).cloned()
    }

    pub fn cancel(&self, ids: &[String]) {
        for id in ids {
            if let Some(c) = self.inner.cancel.lock().unwrap().get(id) {
                c.store(true, Ordering::Relaxed);
            }
        }
        let mut st = self.inner.state.lock().unwrap();
        for id in ids {
            if let Some(j) = st.jobs.get_mut(id) {
                if matches!(j.state, JobState::Queued | JobState::NeedsYou) {
                    j.state = JobState::Cancelled;
                    j.needs_you = None;
                    job_event(j, "Cancelled");
                }
            }
        }
        self.save(&st);
    }

    /// The user opened a "needs you" link from the app: remember when, so the file that arrives next is theirs.
    pub fn opened(&self, id: &str) {
        let mut st = self.inner.state.lock().unwrap();
        if let Some(j) = st.jobs.get_mut(id) {
            if let Some(n) = j.needs_you.as_mut() {
                n.opened_at_ms = Some(now_ms());
                job_event(j, "Opened in the browser");
            }
        }
        self.save(&st);
        drop(st);
        self.wake();
    }

    /// The app handed the files on (to Apple Music): keep the job as a ledger entry.
    pub fn mark_imported(&self, ids: &[String]) {
        let mut st = self.inner.state.lock().unwrap();
        for id in ids {
            if let Some(j) = st.jobs.get_mut(id) {
                if j.state == JobState::Done {
                    j.state = JobState::Imported;
                    job_event(j, "Imported into the library");
                }
            }
        }
        self.save(&st);
    }

    /// Clean up: forget jobs, and (`delete_files`) delete what they left in the staging folder. Only files inside
    /// the staging folder are ever deleted.
    pub fn remove_jobs(&self, ids: &[String], delete_files: bool) -> Result<u32> {
        self.cancel(ids);
        let mut st = self.inner.state.lock().unwrap();
        let staging = PathBuf::from(self.folders_of(&st).staging);
        let mut removed = 0;
        for id in ids {
            let Some(j) = st.jobs.get(id) else { continue };
            if j.state == JobState::Running {
                continue;
            }
            if delete_files {
                let mut dirs = BTreeSet::new();
                for f in &j.files {
                    let p = Path::new(&f.path);
                    if inside(p, &staging) && p.is_file() {
                        fs::remove_file(p)?;
                        if let Some(d) = p.parent() {
                            dirs.insert(d.to_path_buf());
                        }
                    }
                }
                for d in dirs {
                    // Only when empty, and never the staging folder itself or a service folder.
                    if inside(&d, &staging) && d.parent().and_then(|p| p.parent()) == Some(staging.as_path()) {
                        let _ = fs::remove_dir(&d);
                    }
                }
            }
            let _ = fs::remove_file(self.part_path(id, &j.format));
            let _ = fs::remove_file(self.total_path(id, &j.format));
            st.jobs.remove(id);
            removed += 1;
        }
        self.save(&st);
        Ok(removed)
    }

    /// The partial file of a job. The format is part of the name: a half-fetched ALAC is no start for a FLAC.
    fn part_path(&self, id: &str, format: &str) -> PathBuf {
        self.inner.cfg.dir.join("partial").join(format!("{}.{}.part", files::safe_name(id), files::safe_name(format)))
    }

    fn total_path(&self, id: &str, format: &str) -> PathBuf {
        self.inner.cfg.dir.join("partial").join(format!("{}.{}.total", files::safe_name(id), files::safe_name(format)))
    }

    fn wake(&self) {
        let (m, cv) = &self.inner.wake;
        *m.lock().unwrap() = true;
        cv.notify_all();
        self.ensure_worker();
    }

    /// Start the background worker (downloads + inbox). The app calls this at launch when there is unfinished
    /// work; queueing starts it too. Tests use `run_pending` instead.
    pub fn ensure_worker(&self) {
        if !self.inner.cfg.background {
            // Tests: no thread, the caller steps the queue.
            return;
        }
        if self.inner.worker_on.swap(true, Ordering::SeqCst) {
            return;
        }
        let weak = Arc::downgrade(&self.inner);
        std::thread::Builder::new()
            .name("summit-sources".into())
            .spawn(move || loop {
                let Some(inner) = weak.upgrade() else { return };
                let hub = Hub { inner };
                if hub.inner.shutdown.load(Ordering::Relaxed) {
                    hub.inner.worker_on.store(false, Ordering::SeqCst);
                    return;
                }
                let worked = hub.step();
                let waiting = hub.has_waiting();
                let (m, cv) = &hub.inner.wake;
                let mut woken = m.lock().unwrap();
                if !worked && !*woken {
                    // Idle: sleep until woken; with "needs you" items, look at the inbox every 2 s.
                    let nap = if waiting { Duration::from_secs(2) } else { Duration::from_secs(30) };
                    woken = cv.wait_timeout(woken, nap).unwrap().0;
                }
                *woken = false;
            })
            .ok();
    }

    pub fn shutdown(&self) {
        self.inner.shutdown.store(true, Ordering::Relaxed);
        self.inner.http.stop.store(true, Ordering::Relaxed);
        for c in self.inner.cancel.lock().unwrap().values() {
            c.store(true, Ordering::Relaxed);
        }
        let (m, cv) = &self.inner.wake;
        *m.lock().unwrap() = true;
        cv.notify_all();
    }

    pub fn worker_running(&self) -> bool {
        self.inner.worker_on.load(Ordering::Relaxed)
    }

    fn has_waiting(&self) -> bool {
        self.inner.state.lock().unwrap().jobs.values().any(|j| matches!(j.state, JobState::NeedsYou | JobState::Queued))
    }

    /// Do everything that can be done right now: every runnable job, then one inbox scan. Tests and the mock mode.
    pub fn run_pending(&self) {
        while self.step_job() {}
        self.scan_inbox();
    }

    /// One unit of work for the worker thread. True when something was done.
    fn step(&self) -> bool {
        let ran = self.step_job();
        let claimed = self.scan_inbox();
        ran || claimed > 0
    }

    fn step_job(&self) -> bool {
        let next = {
            let mut st = self.inner.state.lock().unwrap();
            let now = now_ms();
            let id = st.jobs.values().filter(|j| j.state == JobState::Queued && j.not_before_ms.map(|t| t <= now).unwrap_or(true)).min_by_key(|j| (j.attempts, j.created_at_ms, j.id.clone())).map(|j| j.id.clone());
            if let Some(id) = &id {
                let j = st.jobs.get_mut(id).unwrap();
                j.state = JobState::Running;
                j.attempts += 1;
                j.error = None;
                j.error_code = None;
                job_event(j, "Started");
                self.save(&st);
            }
            id
        };
        let Some(id) = next else { return false };
        let cancel = Arc::new(AtomicBool::new(false));
        self.inner.cancel.lock().unwrap().insert(id.clone(), cancel.clone());
        let result = self.run_job(&id, &cancel);
        self.inner.cancel.lock().unwrap().remove(&id);
        let mut st = self.inner.state.lock().unwrap();
        let inbox = self.folders_of(&st).inbox;
        if let Some(j) = st.jobs.get_mut(&id) {
            match result {
                Ok(Outcome::Files(f)) => {
                    j.bytes_done = f.iter().map(|x| x.bytes).sum();
                    j.bytes_total = Some(j.bytes_done);
                    let n = f.iter().filter(|x| x.role == "audio").count();
                    j.files = f;
                    j.state = JobState::Done;
                    job_event(j, format!("Done: {n} audio file{} in the staging folder", if n == 1 { "" } else { "s" }));
                }
                Ok(Outcome::NeedsYou { url, reason }) => {
                    j.state = JobState::NeedsYou;
                    job_event(j, format!("Needs you: {reason}"));
                    j.needs_you = Some(NeedsYou { url, reason, save_to: inbox.clone(), opened_at_ms: None });
                    let _ = fs::create_dir_all(&inbox);
                }
                Err(SourceError::Cancelled) => {
                    j.state = JobState::Cancelled;
                    job_event(j, "Cancelled");
                }
                Err(e) if e.is_transient() && j.attempts < MAX_ATTEMPTS => {
                    let wait_s = match &e {
                        SourceError::RateLimited { retry_after_s, .. } => (*retry_after_s).clamp(5, 3600),
                        _ => 15u64 << j.attempts.min(5),
                    };
                    j.state = JobState::Queued;
                    j.not_before_ms = Some(now_ms() + wait_s as i64 * 1000);
                    j.error = Some(e.to_string());
                    j.error_code = Some(e.code().into());
                    job_event(j, format!("{e}. Trying again in {wait_s} s"));
                }
                Err(e) => {
                    j.state = JobState::Failed;
                    j.error = Some(e.to_string());
                    j.error_code = Some(e.code().into());
                    job_event(j, format!("Failed: {e}"));
                }
            }
        }
        self.save(&st);
        true
    }

    fn run_job(&self, id: &str, cancel: &AtomicBool) -> Result<Outcome> {
        let (track, format, staging) = {
            let st = self.inner.state.lock().unwrap();
            let j = st.jobs.get(id).ok_or_else(|| SourceError::Other("job is gone".into()))?;
            (j.track.clone(), j.format.clone(), PathBuf::from(self.folders_of(&st).staging))
        };
        files::check_folder(&staging)?;
        // [downloads] Manual zip: nothing is requested from Bandcamp; the user downloads on the item's own page.
        if track.service == Service::Bandcamp && track.availability.is_direct() && !self.inner.cfg.bandcamp_automatic {
            return Ok(Outcome::NeedsYou {
                url: track.permalink_url.clone(),
                reason: "You bought this on Bandcamp. On its page click “download”, choose the format, and save the file".into(),
            });
        }
        let src = self.source(track.service);
        let (mut request, archive, approx) = match src.resolve(&track, &format)? {
            Resolved::NeedsYou { url, reason } => return Ok(Outcome::NeedsYou { url, reason }),
            Resolved::File { request, archive, approx_bytes } => (request, archive, approx_bytes),
        };
        if let Some(a) = approx {
            self.set_progress(id, None, Some(a));
        }
        let part = self.part_path(id, &format);
        let total_file = self.total_path(id, &format);
        fs::create_dir_all(part.parent().unwrap())?;
        let mut restarts = 0;
        let mut page_retries = 0;
        let fetched = loop {
            let have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            let known_total: Option<u64> = fs::read_to_string(&total_file).ok().and_then(|t| t.trim().parse().ok());
            // Resume what is there. The whole length (when known) is checked against the answer below, so a
            // different file is noticed; album zips are CRC-checked when unpacked as well.
            let resume = have > 0 && known_total.map(|t| have < t).unwrap_or(true);
            if have > 0 && known_total == Some(have) {
                break None; // complete from an earlier run
            }
            if !resume && have > 0 {
                let _ = fs::remove_file(&part);
            }
            let mut req = request.clone();
            if resume {
                req = req.header("Range", format!("bytes={have}-"));
            }
            let base = if resume { have } else { 0 };
            let mut wrote_total = false;
            let hub = self.clone();
            let total_path = total_file.clone();
            let got = self.inner.http.download(&req, &part, cancel, &mut |n, len| {
                if !wrote_total {
                    // 206 while resuming: the length is of the rest. Record the whole once, on a fresh start.
                    if let (false, Some(l)) = (resume, len) {
                        let _ = fs::write(&total_path, l.to_string());
                    }
                    wrote_total = true;
                }
                hub.set_progress(id, Some(base + n), len.map(|l| base + l));
            })?;
            let is_page = got.header("content-type").map(|c| c.to_lowercase().starts_with("text/html")).unwrap_or(false);
            match got.status {
                200 | 206 if !is_page => {
                    if resume && got.status == 206 {
                        // "bytes a-b/total": the total must be the one we started with.
                        let total = got.header("content-range").and_then(|r| r.rsplit('/').next()).and_then(|t| t.trim().parse::<u64>().ok());
                        if total.is_some() && known_total.is_some() && total != known_total && restarts < 2 {
                            restarts += 1;
                            let _ = fs::remove_file(&part);
                            let _ = fs::remove_file(&total_file);
                            continue;
                        }
                        if let (Some(t), None) = (total, known_total) {
                            let _ = fs::write(&total_file, t.to_string());
                        }
                    }
                    if got.status == 200 {
                        // The transport may not have reported a length (the app's): record it now.
                        if let Some(l) = got.header("content-length").and_then(|v| v.trim().parse::<u64>().ok()) {
                            let _ = fs::write(&total_file, l.to_string());
                        }
                    }
                    break Some(got);
                }
                416 if restarts < 2 => {
                    restarts += 1;
                    let _ = fs::remove_file(&part);
                    let _ = fs::remove_file(&total_file);
                }
                200 | 206 | 202 if page_retries < 3 => {
                    // A page instead of the file: the service may still be preparing it.
                    page_retries += 1;
                    match src.retry_download(&request)? {
                        Some(next) => request = next,
                        None => return Err(SourceError::NotAvailable(format!("{} sent a page instead of the file. The link may have expired; try again", track.service.display()))),
                    }
                }
                200 | 206 | 202 => return Err(SourceError::NotAvailable(format!("{} kept sending a page instead of the file. Try again later", track.service.display()))),
                401 | 403 => return Err(SourceError::NotAvailable(format!("{} refused the download ({}). It may have been withdrawn, or the sign-in expired", track.service.display(), got.status))),
                st => return Err(SourceError::Http { status: st, at: redact_url(&request.url) }),
            }
        };
        // Whole?
        let size = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        let expect: Option<u64> = fs::read_to_string(&total_file).ok().and_then(|t| t.trim().parse().ok());
        if size == 0 {
            return Err(SourceError::Network("the download came back empty".into()));
        }
        if let Some(e) = expect {
            if size < e {
                return Err(SourceError::Network(format!("the download stopped early ({size} of {e} bytes)")));
            }
            if size > e {
                let _ = fs::remove_file(&part);
                let _ = fs::remove_file(&total_file);
                return Err(SourceError::Network("the download did not match its announced size".into()));
            }
        }
        let suggested = fetched.as_ref().and_then(|f| f.header("content-disposition")).and_then(files::disposition_name);
        let magic_zip = {
            use std::io::Read;
            let mut b = [0u8; 4];
            fs::File::open(&part).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b == b"PK\x03\x04"
        };
        let label = files::safe_name(&format!("{} - {}", track.artist, track.raw_title_or_title()));
        let service_dir = staging.join(track.service.as_str());
        let files = if magic_zip && (archive || suggested.as_deref().map(|n| n.to_lowercase().ends_with(".zip")).unwrap_or(true)) {
            match files::unzip(&part, &service_dir.join(&label)) {
                Ok(f) => {
                    let _ = fs::remove_file(&part);
                    f
                }
                Err(e) => {
                    // A damaged archive is not worth resuming.
                    let _ = fs::remove_file(&part);
                    let _ = fs::remove_file(&total_file);
                    return Err(SourceError::Network(e.to_string()));
                }
            }
        } else {
            let name = suggested.unwrap_or_else(|| format!("{label}.{}", guess_ext(&part, &format)));
            vec![files::place(&part, &service_dir, &name, false)?]
        };
        let _ = fs::remove_file(&total_file);
        Ok(Outcome::Files(files))
    }

    fn set_progress(&self, id: &str, done: Option<u64>, total: Option<u64>) {
        if let Ok(mut st) = self.inner.state.lock() {
            if let Some(j) = st.jobs.get_mut(id) {
                if let Some(d) = done {
                    j.bytes_done = d;
                }
                if total.is_some() {
                    j.bytes_total = total;
                }
            }
        }
    }

    // ---- the inbox -----------------------------------------------------------------------------------------------

    /// Audio / zip files sitting in the inbox that no waiting job claimed, with the best guess for each.
    pub fn inbox_files(&self) -> Vec<InboxFile> {
        let st = self.inner.state.lock().unwrap();
        let inbox = PathBuf::from(self.folders_of(&st).inbox);
        let waiting: Vec<&Job> = st.jobs.values().filter(|j| j.state == JobState::NeedsYou).collect();
        let mut out = Vec::new();
        for p in list_candidates(&inbox) {
            let guess = best_job(&p, &waiting, false).map(|(id, score, _)| InboxGuess { job_id: id, score });
            out.push(InboxFile { name: p.file_name().unwrap().to_string_lossy().into_owned(), bytes: fs::metadata(&p).map(|m| m.len()).unwrap_or(0), modified_at_ms: mtime_ms(&p), path: p.to_string_lossy().into_owned(), guess });
        }
        out.sort_by(|a, b| b.modified_at_ms.cmp(&a.modified_at_ms));
        out
    }

    /// Look at the inbox (and the extra watched folders) once; give files that clearly belong to a waiting job to
    /// that job. Returns how many jobs were completed.
    pub fn scan_inbox(&self) -> usize {
        let (folders, waiting): (Folders, Vec<Job>) = {
            let st = self.inner.state.lock().unwrap();
            (self.folders_of(&st), st.jobs.values().filter(|j| j.state == JobState::NeedsYou).cloned().collect())
        };
        if waiting.is_empty() {
            return 0;
        }
        let inbox = PathBuf::from(&folders.inbox);
        let mut claimed = 0;
        let mut taken: BTreeSet<String> = BTreeSet::new();
        let mut places: Vec<(PathBuf, bool)> = list_candidates(&inbox).into_iter().map(|p| (p, true)).collect();
        // Elsewhere (e.g. ~/Downloads): only files that arrived after the user opened a link from Summit.
        let earliest_open = waiting.iter().filter_map(|j| j.needs_you.as_ref().and_then(|n| n.opened_at_ms)).min();
        if let Some(since) = earliest_open {
            for w in &folders.also_watch {
                let w = PathBuf::from(w);
                if w == inbox {
                    continue;
                }
                places.extend(list_candidates(&w).into_iter().filter(|p| mtime_ms(p) >= since).map(|p| (p, false)));
            }
        }
        for (path, in_inbox) in places {
            if !self.settled(&path) {
                continue;
            }
            let open: Vec<&Job> = waiting.iter().filter(|j| !taken.contains(&j.id)).collect();
            let Some((job_id, score, runner_up)) = best_job(&path, &open, !in_inbox) else { continue };
            // Outside the inbox be stricter: those are not Summit's files.
            let need = if in_inbox { CLAIM_SCORE } else { CLAIM_SCORE + 0.08 };
            if score < need || runner_up > score - 0.08 {
                continue;
            }
            if self.claim(&path, &job_id, !in_inbox, score).is_ok() {
                taken.insert(job_id);
                claimed += 1;
            }
        }
        claimed
    }

    /// Size unchanged since the previous look, and not touched for a moment: the browser is done writing.
    fn settled(&self, p: &Path) -> bool {
        let Ok(m) = fs::metadata(p) else { return false };
        let now = now_ms();
        let mut seen = self.inner.seen_sizes.lock().unwrap();
        if seen.len() > 5000 {
            seen.clear();
        }
        let quick = self.inner.cfg.pace.default_gap.is_zero();
        let prev = seen.insert(p.to_path_buf(), (m.len(), now));
        let still = match prev {
            Some((size, at)) => size == m.len() && (quick || now - at >= 500),
            None => quick,
        };
        m.len() > 0 && still && (quick || now - mtime_ms(p) >= SETTLE_MS)
    }

    /// The user says: this inbox file is that job's.
    pub fn assign(&self, path: &str, job_id: &str) -> Result<Job> {
        let p = PathBuf::from(path);
        let folders = self.folders();
        let allowed = std::iter::once(&folders.inbox).chain(folders.also_watch.iter()).any(|d| inside(&p, Path::new(d)));
        if !allowed || !p.is_file() {
            return Err(SourceError::Other("that file is not in the inbox".into()));
        }
        let in_inbox = inside(&p, Path::new(&folders.inbox));
        self.claim(&p, job_id, !in_inbox, 1.0)?;
        self.job(job_id).ok_or_else(|| SourceError::Other("job is gone".into()))
    }

    fn claim(&self, path: &Path, job_id: &str, keep_source: bool, score: f32) -> Result<()> {
        let (track, staging) = {
            let st = self.inner.state.lock().unwrap();
            let j = st.jobs.get(job_id).ok_or_else(|| SourceError::Other(format!("unknown job {job_id}")))?;
            if !matches!(j.state, JobState::NeedsYou | JobState::Failed | JobState::Cancelled | JobState::Queued) {
                return Err(SourceError::Other("that item already has its file".into()));
            }
            (j.track.clone(), PathBuf::from(self.folders_of(&st).staging))
        };
        files::check_folder(&staging)?;
        let service_dir = staging.join(track.service.as_str());
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let staged = if files::is_zip(path) {
            let label = files::safe_name(&format!("{} - {}", track.artist, track.raw_title_or_title()));
            let f = files::unzip(path, &service_dir.join(label))?;
            if !keep_source {
                let _ = fs::remove_file(path);
            }
            f
        } else {
            vec![files::place(path, &service_dir, &name, keep_source)?]
        };
        let mut st = self.inner.state.lock().unwrap();
        if let Some(j) = st.jobs.get_mut(job_id) {
            j.bytes_done = staged.iter().map(|f| f.bytes).sum();
            j.bytes_total = Some(j.bytes_done);
            j.files = staged;
            j.state = JobState::Done;
            j.needs_you = None;
            j.error = None;
            j.error_code = None;
            let how = if score >= 1.0 { "you chose it".to_string() } else { format!("name match {:.0}%", score * 100.0) };
            job_event(j, format!("Picked up “{name}” ({how}{})", if keep_source { ", copied" } else { "" }));
        }
        self.save(&st);
        Ok(())
    }

    // ---- find & save for purchase ----------------------------------------------------------------------------------

    /// Look for a track in the stores: Bandcamp results ranked, plus search links for the browser.
    pub fn find(&self, q: &FindQuery, stores: &[Service]) -> FindResult {
        let mut matches = Vec::new();
        let mut links = Vec::new();
        let mut errors = Vec::new();
        for s in stores {
            let src = self.source(*s);
            if let Some(url) = src.search_url(q) {
                links.push(SearchLink { service: *s, url });
            }
            match src.search(q) {
                Ok(found) => matches.extend(found),
                Err(e) => errors.push(FindError { service: *s, code: e.code().into(), message: e.to_string() }),
            }
        }
        FindResult { query: q.clone(), matches: matching::rank(q, matches), links, errors }
    }

    pub fn save_for_purchase(&self, m: &StoreMatch) -> Result<CartOutcome> {
        self.source(m.service).save_for_purchase(m)
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
    }
}

enum Outcome {
    Files(Vec<StagedFile>),
    NeedsYou { url: String, reason: String },
}

/// A cached track with what the app needs next to it.
#[derive(Debug, Clone, Serialize)]
pub struct TrackRow {
    #[serde(flatten)]
    pub track: RemoteTrack,
    pub hidden: bool,
    pub job_state: Option<JobState>,
    /// `matching::key(artist, title, mix)`: compare with the same key of a library track for the delta.
    pub match_key: String,
}

impl RemoteTrack {
    fn raw_title_or_title(&self) -> &str {
        if self.kind == ItemKind::Album || self.raw_title.is_empty() {
            &self.title
        } else {
            &self.raw_title
        }
    }
}

fn inside(p: &Path, dir: &Path) -> bool {
    // No ".." tricks: compare resolved paths when they exist, plain ones otherwise.
    let rp = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let rd = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    rp != rd && rp.starts_with(&rd) && !p.components().any(|c| matches!(c, std::path::Component::ParentDir))
}

/// Audio and zip files directly in a folder (not in subfolders), skipping browser temp files.
fn list_candidates(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_file() && !files::is_temp(p) && (files::is_audio(p) || files::is_zip(p))).collect();
    v.sort();
    v
}

/// The waiting job a file fits best: (job id, score, runner-up score).
fn best_job(path: &Path, waiting: &[&Job], must_be_after_open: bool) -> Option<(String, f32, f32)> {
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let modified = mtime_ms(path);
    let recently_opened: Vec<&&Job> = waiting.iter().filter(|j| j.needs_you.as_ref().and_then(|n| n.opened_at_ms).map(|o| modified >= o && modified - o < 30 * 60_000).unwrap_or(false)).collect();
    let mut scored: Vec<(String, f32)> = waiting
        .iter()
        .filter_map(|j| {
            let opened = j.needs_you.as_ref().and_then(|n| n.opened_at_ms);
            if must_be_after_open && opened.map(|o| modified < o).unwrap_or(true) {
                return None;
            }
            let t = &j.track;
            let mut s = matching::filename_score(&stem, &t.artist, &t.title, t.mix_name.as_deref()).max(matching::filename_score(&stem, t.uploader.as_deref().unwrap_or(""), &t.raw_title, None) * 0.95);
            // Saved right after the user opened exactly this one link: very likely it, whatever it is called.
            let after_open = opened.map(|o| modified >= o && modified - o < 30 * 60_000).unwrap_or(false);
            if after_open {
                s += 0.12;
                if recently_opened.len() == 1 {
                    s = s.max(0.6);
                }
            }
            Some((j.id.clone(), s.min(1.0)))
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let best = scored.first()?.clone();
    let runner = scored.get(1).map(|x| x.1).unwrap_or(0.0);
    Some((best.0, best.1, runner))
}

fn guess_ext(p: &Path, format: &str) -> &'static str {
    use std::io::Read;
    let mut b = [0u8; 12];
    let _ = fs::File::open(p).and_then(|mut f| f.read(&mut b));
    match &b {
        x if x.starts_with(b"fLaC") => "flac",
        x if x.starts_with(b"RIFF") => "wav",
        x if x.starts_with(b"FORM") => "aiff",
        x if x.starts_with(b"OggS") => "ogg",
        x if x.starts_with(b"ID3") || (x[0] == 0xff && x[1] & 0xe0 == 0xe0) => "mp3",
        x if &x[4..8] == b"ftyp" => "m4a",
        _ => match format {
            "alac" | "aac-hi" => "m4a",
            "flac" => "flac",
            "wav" => "wav",
            "aiff-lossless" => "aiff",
            "vorbis" => "ogg",
            _ => "mp3",
        },
    }
}
