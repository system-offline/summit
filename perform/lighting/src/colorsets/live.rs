//! [colorsets] The renderer's side: the active theme picks which prepared variant each deck plays.
//!
//! In front of a deck's evaluation, [`ThemeLive::pick`] swaps the deck's show for its variant in
//! the active theme (a pointer: the variants are prepared off the render thread), so playing a
//! theme costs nothing per frame: the deck evaluates one show, as it always did. With no colour
//! set active it compares one length and returns.
//!
//! A change of theme crossfades: the deck keeps playing the variant it has until the new one is
//! ready (file read or recolour on a short-lived worker), then [`ThemeLive::fade`] blends the old
//! variant out over [`FADE_BEATS`] beats (2 bars) of the deck's tempo: one extra evaluation per deck
//! for those two bars only. The energy layer gets each variant's own Low ([`crate::energy::live::EnergyLive::provide`]).

use std::sync::{Arc, Mutex};

use super::{ColorSet, ColorTheme};
use crate::pixels::render::EnergyPx;
use crate::pixels::RenderPx;
use crate::render::PreparedShow;
use crate::show::Look;
use crate::venue::Venue;

/// Beats a change of theme takes (2 bars).
pub const FADE_BEATS: f64 = 8.0;

/// The night's theme (resolved from the sets file off the render thread).
#[derive(Clone, Debug, PartialEq)]
pub struct Active {
    pub set: ColorSet,
    pub theme: ColorTheme,
    pub key: String,
}

impl Active {
    pub fn new(set: ColorSet, theme: ColorTheme) -> Active {
        let key = theme.key();
        Active { set, theme, key }
    }
}

/// For the UI (`Status::theme`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThemeStatus {
    pub set: String,
    pub theme: String,
    /// Per deck: where its variant came from ("" none, "stored", "generated", "derived",
    /// "pending") and how far the last change has faded in (1 = done).
    pub source: Vec<&'static str>,
    pub fade: Vec<f32>,
}

type Pair = (Arc<PreparedShow>, Arc<PreparedShow>);
type Cell = Arc<Mutex<Option<(PreparedShow, PreparedShow, &'static str)>>>;

#[derive(Default)]
struct Slot {
    /// The deck's own show (pointer identity).
    src: Option<Arc<PreparedShow>>,
    /// The theme key of `cur` ("" = the show's own colours).
    key: String,
    cur: Option<Pair>,
    source: &'static str,
    pending: Option<(String, Cell)>,
    /// What is fading out (None inside = the show's own colours) and its Low.
    prev: Option<(Option<Arc<PreparedShow>>, Option<Arc<PreparedShow>>)>,
    fade: f32,
    last: Option<f64>,
    px: EnergyPx,
}

#[derive(Default)]
pub struct ThemeLive {
    pub target: Option<Arc<Active>>,
    /// Make variants inline instead of on a worker (tests, offline tools).
    pub inline: bool,
    slots: Vec<Slot>,
    looks: Vec<Look>,
    /// [perf] prepared shows let go on the render thread (a finished crossfade's old variants, a
    /// replaced deck show): the lighting system frees them on a reader thread. Bounded: when full
    /// (nobody reads), they are freed here.
    pub retired: Vec<Arc<PreparedShow>>,
    /// [perf] One worker makes the variants for the whole night (started at the first theme, ends with this): no
    /// thread start or venue copy on the render thread per click. Its venue is the one it was started with
    /// (`rebind` on a venue change drops it).
    worker: Option<std::sync::mpsc::SyncSender<Job>>,
}

type Job = (Arc<PreparedShow>, Arc<Active>, Cell);

fn start_worker(venue: Venue) -> Option<std::sync::mpsc::SyncSender<Job>> {
    let (tx, rx) = std::sync::mpsc::sync_channel::<Job>(32);
    std::thread::Builder::new()
        .name("summit-lighting-theme".into())
        .spawn(move || {
            for (show, a, cell) in rx {
                let r = make(&show, &a, &venue);
                *cell.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            }
        })
        .ok()?;
    Some(tx)
}

fn make(src: &Arc<PreparedShow>, a: &Active, venue: &Venue) -> (PreparedShow, PreparedShow, &'static str) {
    let (hi, lo, s) = super::store::variants_for(&src.compiled.show, &a.set, &a.theme, Some(venue));
    (PreparedShow::new(hi, venue), PreparedShow::new(lo, venue), s.id())
}

impl ThemeLive {
    /// [perf] Let go of a prepared show without freeing it on this (render) thread when it is the
    /// last reference; see `retired`.
    pub fn retire(&mut self, s: Arc<PreparedShow>) {
        if self.retired.capacity() == 0 {
            self.retired.reserve_exact(32); // once, on the first retire
        }
        if Arc::strong_count(&s) == 1 && self.retired.len() < self.retired.capacity() {
            self.retired.push(s);
        }
    }

    fn retire_prev(&mut self, prev: Option<(Option<Arc<PreparedShow>>, Option<Arc<PreparedShow>>)>) {
        if let Some((a, b)) = prev {
            for s in [a, b].into_iter().flatten() {
                self.retire(s);
            }
        }
    }

    /// Before deck `i` is evaluated: the show it should play (None = its own show). Call it for
    /// every loaded deck, playing or not (a deck about to come in has its variant ready). Only
    /// pointer compares unless a variant has just arrived.
    pub fn pick(&mut self, i: usize, show: &Arc<PreparedShow>, venue: &Venue) -> Option<Pair> {
        if self.target.is_none() && self.slots.is_empty() {
            return None; // no colour set: nothing, ever
        }
        if self.retired.capacity() == 0 {
            self.retired.reserve_exact(32); // [perf] once, when a colour set first comes into play
        }
        let want: Option<Arc<Active>> = self.target.clone();
        let want_key = want.as_ref().map(|a| a.key.as_str()).unwrap_or("");
        let inline = self.inline;
        if self.slots.len() <= i {
            self.slots.resize_with(i + 1, Slot::default);
        }
        let mut dead = None;
        let worker = &mut self.worker;
        let slot = &mut self.slots[i];
        if !slot.src.as_ref().is_some_and(|s| Arc::ptr_eq(s, show)) {
            let same_track = slot.src.as_ref().is_some_and(|s| s.compiled.show.meta.track_id == show.compiled.show.meta.track_id);
            slot.src = Some(show.clone());
            slot.pending = None;
            if !same_track {
                // another track: it starts in the theme (nothing to fade from)
                slot.cur = None;
                slot.key.clear();
                slot.source = "";
                slot.prev = None;
                slot.fade = 1.0;
                slot.last = None;
            } else {
                slot.key = "\u{0}stale".into(); // the edited show's variant is made again (and faded to)
            }
        }
        // chosen and taken back before it was ready: it must not arrive now
        if slot.pending.as_ref().is_some_and(|(k, _)| k != want_key) {
            slot.pending = None;
            if slot.source == "pending" {
                slot.source = "";
            }
        }
        if slot.key != want_key && !slot.pending.as_ref().is_some_and(|(k, _)| k == want_key) {
            match &want {
                None => {
                    // back to the shows' own colours: at once (the show is right here)
                    let old = slot.cur.take();
                    slot.prev = Some((old.as_ref().map(|p| p.0.clone()), old.map(|p| p.1)));
                    slot.fade = if slot.prev.as_ref().is_some_and(|p| p.0.is_some()) { 0.0 } else { 1.0 };
                    slot.key.clear();
                    slot.source = "";
                    slot.pending = None;
                }
                Some(a) => {
                    let cell: Cell = Arc::new(Mutex::new(None));
                    let mut sent = true;
                    if inline {
                        *cell.lock().unwrap_or_else(|e| e.into_inner()) = Some(make(show, a, venue));
                    } else {
                        // [perf] the night's worker (started once); a full queue (32 waiting) tries again next frame
                        if worker.is_none() {
                            *worker = start_worker(venue.clone());
                        }
                        let job = (show.clone(), a.clone(), cell.clone());
                        sent = worker.as_ref().is_some_and(|w| w.try_send(job).is_ok());
                    }
                    if sent {
                        slot.pending = Some((a.key.clone(), cell));
                        if slot.cur.is_none() && slot.source.is_empty() {
                            slot.source = "pending";
                        }
                    }
                }
            }
        }
        if let Some((k, cell)) = &slot.pending {
            if let Some((hi, lo, src)) = cell.try_lock().ok().and_then(|mut g| g.take()) {
                let fresh = slot.cur.is_none() && slot.prev.is_none() && slot.last.is_none();
                let old = slot.cur.take();
                dead = slot.prev.replace((old.as_ref().map(|p| p.0.clone()), old.map(|p| p.1)));
                slot.cur = Some((Arc::new(hi), Arc::new(lo)));
                slot.key = k.clone();
                slot.source = src;
                slot.pending = None;
                slot.fade = if fresh { 1.0 } else { 0.0 };
                slot.px = EnergyPx::default();
            }
        }
        if want.is_none() && slot.cur.is_none() && slot.fade >= 1.0 && slot.pending.is_none() {
            // idle again: drop the slots so the no-set path is free
            if self.slots.iter().all(|s| s.cur.is_none() && s.fade >= 1.0 && s.pending.is_none()) {
                let mut slots = std::mem::take(&mut self.slots);
                for s in slots.iter_mut() {
                    let prev = s.prev.take();
                    self.retire_prev(prev);
                }
                self.retire_prev(dead);
                return None;
            }
        }
        self.retire_prev(dead);
        self.slots[i].cur.clone()
    }

    /// After deck `i` was evaluated (and its energy blended): while a change of theme is fading,
    /// blend the old variant out. `low` = the deck plays its Low (the old variant's Low fades out).
    #[allow(clippy::too_many_arguments)]
    pub fn fade(&mut self, i: usize, t_ms: f64, beat: f64, mask: crate::blocks::LayerMask, bpm: f64, now: f64, low: bool, looks: &mut [Look], px: &mut RenderPx) {
        let Some(slot) = self.slots.get_mut(i) else { return };
        // a deck that was out of the mix for a while comes back in the theme
        if slot.last.is_some_and(|t| now - t > 0.25 || now < t) {
            slot.fade = 1.0;
        }
        let dt = slot.last.map(|t| (now - t).clamp(0.0, 0.25)).unwrap_or(0.0);
        slot.last = Some(now);
        if slot.fade >= 1.0 {
            let prev = slot.prev.take();
            self.retire_prev(prev);
            return;
        }
        let bpm = if bpm > 0.0 { bpm } else { 120.0 };
        slot.fade = (slot.fade + (dt * bpm / 60.0 / FADE_BEATS) as f32).min(1.0);
        let Some((hi, lo)) = slot.prev.clone() else { return };
        let old = match (low, lo, hi) {
            (true, Some(l), _) => l,
            (_, _, Some(h)) => h,
            _ => match &slot.src {
                Some(s) => s.clone(), // the show's own colours (its Low is the energy layer's: close enough for 2 bars)
                None => return,
            },
        };
        if self.looks.len() != looks.len() {
            self.looks = vec![Look::DARK; looks.len()];
        }
        let k = 1.0 - slot.fade;
        px.energy_blend(i, &old, t_ms, beat, mask, looks, &mut self.looks, k, &mut slot.px);
    }

    pub fn status_into(&self, st: &mut ThemeStatus) {
        // [perf] in place: no allocation per frame
        st.set.clear();
        st.theme.clear();
        if let Some(a) = &self.target {
            st.set.push_str(&a.set.id);
            st.theme.push_str(&a.theme.id);
        }
        st.source.clear();
        st.fade.clear();
        for s in &self.slots {
            st.source.push(s.source);
            st.fade.push(s.fade);
        }
    }

    /// The venue changed: the variants playing are put on the new rig at once (never the shows' own colours in
    /// between), and made again for it off this thread. Allocates, like the rest of a venue change.
    pub fn rebind(&mut self, venue: &Venue) {
        self.worker = None; // [perf] made against the old venue: the next theme starts one on the new venue
        self.looks.clear();
        let on = |s: &Arc<PreparedShow>| Arc::new(PreparedShow::new(s.compiled.show.clone(), venue));
        for slot in &mut self.slots {
            slot.cur = slot.cur.as_ref().map(|(hi, lo)| (on(hi), on(lo)));
            slot.prev = None;
            slot.fade = 1.0;
            slot.pending = None;
            slot.px = EnergyPx::default();
        }
    }
}
