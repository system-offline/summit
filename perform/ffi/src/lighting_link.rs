//! Live-lighting agent: which decks the lights follow, either Summit's own decks (the engine) or the
//! Pro DJ Link players (`controllers::prodjlink_deck_source`, crate perform_prodjlink).
//!
//! Set with `pe_light_command {"type":"source","name":"engine"|"prodjlink"}` (kept across
//! enable/disable, applies without restarting the lighting system: output, live state and editors
//! stay). Status: `pe_light_call("source.status")`.
//!
//! In Pro DJ Link mode the source loads each deck's show itself: the Summit track matched to the
//! player (`prodjlink.set_match`) → `shows/<id>.json`, read on a loader thread, handed to the render
//! thread through `DeckSource::take_show` with the player's load generation. Only players that report
//! an absolute playhead (CDJ-3000) can position a track-timed show; the others (beat clock only)
//! and unmatched tracks get the autoloop, and the status says why. Switching back to Summit's
//! decks restores the shows last loaded with `pe_light_load_track` (if those tracks are still loaded).
//! Zero cost in engine mode: one relaxed atomic load per frame.

use std::sync::atomic::{AtomicU8, Ordering};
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
    /// Why there is (no) show: "show", "no match", "no show for this track", "beats only", "no player".
    pub why: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct FollowStatus {
    pub source: String,
    /// Pro DJ Link listener running (or simulated).
    pub link_running: bool,
    pub decks: [LinkDeckStatus; DECKS],
}

/// Shared between the FFI (setting, status, saved engine loads) and the source in the render thread.
#[derive(Default)]
pub struct Follow {
    pub mode: Arc<AtomicU8>,
    pub status: Arc<Mutex<FollowStatus>>,
    /// Last `pe_light_load_track` per Summit deck: (track id, engine load generation).
    pub engine_loads: [Option<(String, u64)>; DECKS],
}

impl Follow {
    pub fn status_json(&self) -> serde_json::Value {
        let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let m = self.mode.load(Ordering::Relaxed);
        s.source = source_name(m).into();
        if m != SOURCE_PRODJLINK {
            s.link_running = crate::controllers::prodjlink_shared().is_some();
        }
        serde_json::to_value(s).unwrap()
    }
}

type Key = (Option<u8>, Option<String>, u64, bool);

/// The lighting deck source: the engine, or the Pro DJ Link players, switchable live.
pub struct FollowSource<E: DeckSource> {
    engine: E,
    mode: Arc<AtomicU8>,
    status: Arc<Mutex<FollowStatus>>,
    /// Override of where the link comes from (tests); None = the running listener.
    fixed: Option<Arc<Shared>>,
    link: Option<(Arc<Shared>, LinkDeckSource)>,
    next_try: f64,
    last_mode: u8,
    keys: [Option<Key>; DECKS],
    tx: Sender<(usize, Option<Show>, u64)>,
    rx: Receiver<(usize, Option<Show>, u64)>,
}

impl<E: DeckSource> FollowSource<E> {
    pub fn new(engine: E, f: &Follow) -> Self {
        let (tx, rx) = channel();
        FollowSource { engine, mode: f.mode.clone(), status: f.status.clone(), fixed: None, link: None, next_try: f64::NEG_INFINITY, last_mode: SOURCE_ENGINE, keys: Default::default(), tx, rx }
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
                let abs = player.and_then(|n| link.players.get(&n)).map(|p| p.position_at_time(now).is_some()).unwrap_or(false);
                let gen = input.decks[i].load_gen;
                let same = self.keys[i].as_ref().is_some_and(|k| k.0 == player && k.1.as_deref() == assign[i].track_id.as_deref() && k.2 == gen && k.3 == abs);
                if !same {
                    changed[i] = Some((player, assign[i].track_id.clone(), gen, abs));
                }
            }
        }
        for (i, key) in changed.into_iter().enumerate() {
            let Some(key) = key else { continue };
            self.keys[i] = Some(key.clone());
            let (player, track, gen, abs) = key;
            let mut st = LinkDeckStatus { player, track_id: track.clone(), absolute: abs, ..Default::default() };
            st.why = match (&player, &track) {
                (None, _) => "no player".into(),
                (_, None) => "no match".into(),
                (_, Some(id)) if !Show::path_for(id).exists() => "no show for this track".into(),
                _ if !abs => "beats only".into(),
                _ => "show".into(),
            };
            st.show = st.why == "show";
            if st.show {
                let id = track.unwrap();
                let tx = self.tx.clone();
                // disk read off the render thread
                let _ = std::thread::Builder::new().name("lighting-link-load".into()).spawn(move || {
                    let _ = tx.send((i, Show::load(&id).ok(), gen));
                });
            } else {
                let _ = self.tx.send((i, None, gen));
            }
            let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner());
            s.link_running = true;
            s.decks[i] = st;
        }
    }
}

impl<E: DeckSource> DeckSource for FollowSource<E> {
    fn read(&mut self) -> MixInput {
        let mode = self.mode.load(Ordering::Relaxed);
        if mode != self.last_mode {
            self.last_mode = mode;
            self.keys = Default::default();
            while self.rx.try_recv().is_ok() {}
            let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner());
            s.decks = Default::default();
            s.link_running = false;
        }
        if mode != SOURCE_PRODJLINK {
            return self.engine.read();
        }
        let now = self.engine.now();
        if !self.ensure_link(now) {
            let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner());
            if s.link_running {
                s.link_running = false;
                s.decks = Default::default();
            }
            // decks unloaded: dark, nothing to follow
            return MixInput { decks: [perform_lighting::DeckInput { loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() }; DECKS], crossfader: 0.5, published_at: 0.0 };
        }
        let input = self.link.as_mut().unwrap().1.read();
        self.follow_link(&input);
        input
    }

    /// Always the host clock (fades and overrides keep time across a source switch; link
    /// positions are computed against the listener's own clock inside `read`).
    fn now(&mut self) -> f64 {
        self.engine.now()
    }

    fn take_show(&mut self) -> Option<(usize, Option<Show>, u64)> {
        if self.last_mode != SOURCE_PRODJLINK {
            return None;
        }
        self.rx.try_recv().ok()
    }
}
