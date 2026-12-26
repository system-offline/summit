//! Live-lighting agent: which decks the lights follow, either Summit's own decks (the engine) or the
//! Pro DJ Link players (`controllers::prodjlink_deck_source`, crate perform_prodjlink).
//!
//! Set with `pe_light_command {"type":"source","name":"engine"|"prodjlink"}` (kept across
//! enable/disable, applies without restarting the lighting system: output, live state and editors
//! stay). Status: `pe_light_call("source.status")`.
//!
//! Pro DJ Link chosen but its listener isn't running (the app was restarted, the listener was
//! stopped): the lights follow Summit's own decks until it runs (`following` in the status), so a rig
//! never stays dark for a setting. The choice is kept.
//!
//! In Pro DJ Link mode the source loads each deck's show itself: the Summit track matched to the
//! player (`prodjlink.set_match`) → `shows/<id>.json`, read on a loader thread, handed to the render
//! thread through `DeckSource::take_show` with the player's load generation. Only players that report
//! an absolute playhead (CDJ-3000) can position a track-timed show; the others (beat clock only)
//! and unmatched tracks get the autoloop, and the status says why. A match holds for the track it was
//! made for (`DeckAssign::holds_for`): the next one on that player has none. A show saved later is picked
//! up (`perform_lighting::show::saves`). Switching back to Summit's decks restores the shows last loaded
//! with `pe_light_load_track` (if those tracks are still loaded).
//! In engine mode a frame costs two relaxed atomic operations.

use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use perform_lighting::show::Show;
use perform_lighting::{DeckSource, MixInput, DECKS};
use perform_prodjlink::{LinkDeckSource, Shared};
use serde::Serialize;

pub const SOURCE_ENGINE: u8 = 0;
pub const SOURCE_PRODJLINK: u8 = 1;

pub fn source_name(m: u8) -> &'static str {
    if m == SOURCE_PRODJLINK {
        "prodjlink"
    } else {
        "engine"
    }
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct LinkDeckStatus {
    pub player: Option<u8>,
    pub track_id: Option<String>,
    /// A show is loaded for the matched track.
    pub show: bool,
    /// The player reports an absolute playhead (a show can be positioned).
    pub absolute: bool,
    /// Why there is (no) show: "show", "no match", "no show for this track", "show can't be read",
    /// "beats only", "no player".
    pub why: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct FollowStatus {
    pub source: String,
    /// What they follow right now: "engine" also while Pro DJ Link is chosen but not running.
    pub following: String,
    /// Pro DJ Link listener running (or simulated).
    pub link_running: bool,
    pub decks: [LinkDeckStatus; DECKS],
}

/// Last `pe_light_load_track` per Summit deck: (track id, engine load generation).
pub type EngineLoads = Arc<Mutex<[Option<(String, u64)>; DECKS]>>;

/// Shared between the FFI (setting, status, saved engine loads) and the source in the render thread.
#[derive(Default)]
pub struct Follow {
    pub mode: Arc<AtomicU8>,
    pub status: Arc<Mutex<FollowStatus>>,
    /// The source the render thread reads now (`mode`, or the engine while the link isn't running).
    pub following: Arc<AtomicU8>,
    pub engine_loads: EngineLoads,
}

impl Follow {
    pub fn status_json(&self) -> serde_json::Value {
        let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let m = self.mode.load(Ordering::Relaxed);
        s.source = source_name(m).into();
        s.following = source_name(self.following.load(Ordering::Relaxed)).into();
        if m != SOURCE_PRODJLINK {
            s.link_running = crate::controllers::prodjlink_shared().is_some();
        }
        serde_json::to_value(s).unwrap()
    }
}

type Key = (Option<u8>, Option<String>, u64, bool);

/// What the loader threads share with the source: the newest request per deck (an older load that finishes
/// late is dropped) and the show file each deck got (a save of another track's show changes nothing).
#[derive(Default)]
struct Loads {
    ticket: [AtomicU64; DECKS],
    file: Mutex<[Option<(String, std::time::SystemTime)>; DECKS]>,
}

/// The lighting deck source: the engine, or the Pro DJ Link players, switchable live.
pub struct FollowSource<E: DeckSource> {
    engine: E,
    mode: Arc<AtomicU8>,
    status: Arc<Mutex<FollowStatus>>,
    following: Arc<AtomicU8>,
    engine_loads: EngineLoads,
    loads: Arc<Loads>,
    /// `show::saves()` the decks' shows were last checked at.
    saves: u64,
    /// Override of where the link comes from (tests); None = the running listener.
    fixed: Option<Arc<Shared>>,
    link: Option<(Arc<Shared>, LinkDeckSource)>,
    next_try: f64,
    /// The source read last frame.
    last: u8,
    keys: [Option<Key>; DECKS],
    tx: Sender<(usize, Option<Show>, u64)>,
    rx: Receiver<(usize, Option<Show>, u64)>,
}

impl<E: DeckSource> FollowSource<E> {
    pub fn new(engine: E, f: &Follow) -> Self {
        let (tx, rx) = channel();
        f.following.store(SOURCE_ENGINE, Ordering::Relaxed);
        FollowSource {
            engine,
            mode: f.mode.clone(),
            status: f.status.clone(),
            following: f.following.clone(),
            engine_loads: f.engine_loads.clone(),
            loads: Default::default(),
            saves: 0,
            fixed: None,
            link: None,
            next_try: f64::NEG_INFINITY,
            last: SOURCE_ENGINE,
            keys: Default::default(),
            tx,
            rx,
        }
    }

    /// Follow this listener state instead of the running listener (tests, simulation).
    pub fn with_link(mut self, shared: Arc<Shared>) -> Self {
        self.fixed = Some(shared);
        self
    }

    fn ensure_link(&mut self, now: f64) -> bool {
        if let Some((sh, _)) = &self.link {
            if !sh.stop.load(Ordering::Relaxed) {
                return true;
            }
            self.link = None;
            self.keys = Default::default();
        }
        if now < self.next_try {
            return false;
        }
        self.next_try = now + 1.0;
        let sh = self.fixed.clone().or_else(crate::controllers::prodjlink_shared);
        if let Some(sh) = sh {
            if !sh.stop.load(Ordering::Relaxed) {
                self.link = Some((sh.clone(), LinkDeckSource::new(sh)));
                return true;
            }
        }
        false
    }

    fn follow_link(&mut self, input: &MixInput) {
        // [perf] Runs on the render thread every frame: no waiting on the listener / UI (try_lock; nothing changes
        // this frame if either lock is held) and no allocation unless a deck's key really changed.
        let Some((sh, _)) = &self.link else { return };
        let now = sh.now();
        let mut changed: [Option<Key>; DECKS] = Default::default();
        {
            let Ok(assign) = sh.decks.try_lock() else { return };
            let Ok(link) = sh.link.try_lock() else { return };
            let mut auto = link.players.keys().copied().filter(|n| !assign.iter().any(|d| d.player == Some(*n)));
            for i in 0..DECKS.min(assign.len()) {
                let player = assign[i].player.or_else(|| auto.next());
                let p = player.and_then(|n| link.players.get(&n));
                let abs = p.is_some_and(|p| p.position_at_time(now).is_some());
                // the match is about the track it was made for, not whatever the player loads next
                let track = assign[i].track_id.as_ref().filter(|_| p.is_none_or(|p| assign[i].holds_for(p.number, p.track_gen)));
                let gen = input.decks[i].load_gen;
                let same = self.keys[i].as_ref().is_some_and(|k| k.0 == player && k.1.as_ref() == track && k.2 == gen && k.3 == abs);
                if !same {
                    changed[i] = Some((player, track.cloned(), gen, abs));
                }
            }
        }
        // a show was saved or removed: decks whose own file changed get it (checked off this thread)
        let saves = perform_lighting::show::saves();
        let saved = std::mem::replace(&mut self.saves, saves) != saves;
        for (i, key) in changed.into_iter().enumerate() {
            let fresh = key.is_some();
            if fresh {
                self.keys[i] = key;
            } else if !saved || self.keys[i].as_ref().is_none_or(|k| k.1.is_none()) {
                continue;
            }
            let key = self.keys[i].clone().unwrap();
            let ticket = self.loads.ticket[i].fetch_add(1, Ordering::Relaxed) + 1;
            let (tx, status, loads) = (self.tx.clone(), self.status.clone(), self.loads.clone());
            // disk reads off the render thread
            let _ = std::thread::Builder::new().name("lighting-link-load".into()).spawn(move || load(i, key, fresh, ticket, &loads, &status, &tx));
        }
    }

    /// Another source from this frame on: nothing of the old one stays on the decks.
    fn switch(&mut self, to: u8, input: &MixInput) {
        self.last = to;
        self.following.store(to, Ordering::Relaxed);
        self.keys = Default::default();
        for t in &self.loads.ticket {
            t.fetch_add(1, Ordering::Relaxed);
        }
        while self.rx.try_recv().is_ok() {}
        for i in 0..DECKS {
            let _ = self.tx.send((i, None, 0));
        }
        {
            let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner());
            s.decks = Default::default();
            s.link_running = to == SOURCE_PRODJLINK;
        }
        if to == SOURCE_ENGINE {
            // Summit's decks again: the shows of the tracks still on them
            let gens = input.decks.map(|d| d.load_gen);
            let (tx, engine_loads, loads) = (self.tx.clone(), self.engine_loads.clone(), self.loads.clone());
            let tickets: [u64; DECKS] = std::array::from_fn(|i| loads.ticket[i].load(Ordering::Relaxed));
            let _ = std::thread::Builder::new().name("lighting-link-load".into()).spawn(move || {
                let want = engine_loads.lock().unwrap_or_else(|e| e.into_inner()).clone();
                for (i, w) in want.into_iter().enumerate() {
                    let Some((id, gen)) = w.filter(|w| w.1 == gens[i]) else { continue };
                    let Some(show) = Show::load(&id).ok().filter(|s| !s.is_blank()) else { continue };
                    if loads.ticket[i].load(Ordering::Relaxed) == tickets[i] {
                        let _ = tx.send((i, Some(show), gen));
                    }
                }
            });
        }
    }
}

/// Find and read the show for one deck's matched track (loader thread). `fresh` = the deck's track or player
/// changed; otherwise only a changed file is handed over.
fn load(i: usize, key: Key, fresh: bool, ticket: u64, loads: &Loads, status: &Mutex<FollowStatus>, tx: &Sender<(usize, Option<Show>, u64)>) {
    let (player, track, gen, abs) = key;
    let file = track.as_ref().and_then(|id| Some((id.clone(), std::fs::metadata(Show::path_for(id)).ok()?.modified().ok()?)));
    let mut show = None;
    let why = match (&player, &track) {
        (None, _) => "no player",
        (_, None) => "no match",
        _ if file.is_none() => "no show for this track",
        _ if !abs => "beats only",
        (_, Some(id)) => {
            if !fresh && loads.file.lock().unwrap_or_else(|e| e.into_inner())[i] == file {
                return;
            }
            match Show::load(id) {
                Ok(s) if s.is_blank() => "no show for this track",
                Ok(s) => {
                    show = Some(s);
                    "show"
                }
                Err(_) => "show can't be read",
            }
        }
    };
    let mut f = loads.file.lock().unwrap_or_else(|e| e.into_inner());
    if loads.ticket[i].load(Ordering::Relaxed) != ticket {
        return; // the deck moved on while this was read
    }
    f[i] = file.filter(|_| show.is_some());
    let st = LinkDeckStatus { player, track_id: track, absolute: abs, show: show.is_some(), why: why.into() };
    let _ = tx.send((i, show, gen));
    status.lock().unwrap_or_else(|e| e.into_inner()).decks[i] = st;
}

impl<E: DeckSource> DeckSource for FollowSource<E> {
    fn read(&mut self) -> MixInput {
        let link = self.mode.load(Ordering::Relaxed) == SOURCE_PRODJLINK && {
            let now = self.engine.now();
            self.ensure_link(now)
        };
        let input = if link { self.link.as_mut().unwrap().1.read() } else { self.engine.read() };
        let source = if link { SOURCE_PRODJLINK } else { SOURCE_ENGINE };
        if source != self.last {
            self.switch(source, &input);
        }
        if link {
            self.follow_link(&input);
        }
        input
    }

    /// Always the host clock (fades and overrides keep time across a source switch; link
    /// positions are computed against the listener's own clock inside `read`).
    fn now(&mut self) -> f64 {
        self.engine.now()
    }

    fn take_show(&mut self) -> Option<(usize, Option<Show>, u64)> {
        self.rx.try_recv().ok()
    }
}
