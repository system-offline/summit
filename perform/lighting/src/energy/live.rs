//! [energy] The renderer's side: the global level (High / Low) and the crossfade between a deck's
//! two variants.
//!
//! The decks always hold their shows as loaded (the High): every way a show reaches a deck (the
//! app, the timeline editor, Pro DJ Link) stays as it is. This layer sits behind the deck's
//! evaluation: at High it does nothing; at Low it evaluates the show's Low variant and blends the
//! deck's looks and pixel cells towards it. A change of level moves each deck's mix over
//! [`FADE_BEATS`] beats of its own tempo: a crossfade of the two variants, never a jump or a dark
//! frame. A deck whose Low is not there yet (found on a worker thread: a file read, or softening
//! the High) is dimmed towards the Low's level meanwhile.

use std::sync::{Arc, Mutex};

use super::{Energy, EnergyLevel};
use crate::pixels::render::EnergyPx;
use crate::pixels::RenderPx;
use crate::render::PreparedShow;
use crate::show::Look;
use crate::venue::Venue;

/// Beats a change of level takes.
pub const FADE_BEATS: f64 = 2.0;

/// What the level is doing, for the UI (`Status::energy`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnergyStatus {
    /// The level asked for.
    pub level: EnergyLevel,
    /// Per deck: 0 = its High … 1 = its Low; and where its Low came from ("" = none in use,
    /// "stored", "generated", "derived", "pending").
    pub mix: Vec<f32>,
    pub source: Vec<&'static str>,
}

#[derive(Default)]
struct Slot {
    source: &'static str,
    /// The (High) show this slot's Low belongs to; held so its address stays unique.
    high: Option<Arc<PreparedShow>>,
    low: Option<Arc<PreparedShow>>,
    /// `low` is the previous show's (same track, edited): in use until the new one arrives.
    stale: bool,
    pending: Option<Arc<Mutex<Option<(PreparedShow, &'static str)>>>>,
    /// 0 = High … 1 = Low.
    mix: f32,
    last: Option<f64>,
    px: EnergyPx,
}

pub struct EnergyLive {
    /// The level asked for (the global switch).
    pub target: EnergyLevel,
    /// Find a deck's Low inline instead of on a worker thread (tests, offline tools).
    pub inline: bool,
    slots: Vec<Slot>,
    looks: Vec<Look>,
    /// The softened autoloop, by name.
    autoloop: Option<(String, PreparedShow)>,
}

impl Default for EnergyLive {
    fn default() -> Self {
        EnergyLive { target: EnergyLevel::High, inline: false, slots: vec![], looks: vec![], autoloop: None }
    }
}

fn find(high: &Arc<PreparedShow>, venue: &Venue) -> (PreparedShow, &'static str) {
    let (low, src) = super::store::low_for(&high.compiled.show);
    let src = match src {
        super::store::LowSource::Itself | super::store::LowSource::Stored => "stored",
        super::store::LowSource::Generated => "generated",
        super::store::LowSource::Derived => "derived",
    };
    (PreparedShow::new(low, venue), src)
}

impl EnergyLive {
    /// Deck `i`'s mix (0 = High … 1 = Low), for the status.
    pub fn mix(&self, i: usize) -> f32 {
        self.slots.get(i).map(|s| s.mix).unwrap_or(if self.target.is_high() { 0.0 } else { 1.0 })
    }

    fn slot(&mut self, i: usize) -> &mut Slot {
        if self.slots.len() <= i {
            let want = if self.target.is_high() { 0.0 } else { 1.0 };
            self.slots.resize_with(i + 1, || Slot { mix: want, ..Default::default() });
        }
        &mut self.slots[i]
    }

    fn step(slot: &mut Slot, want: f32, now: f64, bpm: f64) {
        // a deck that was not evaluated for a while (silent in the mix) comes back at the level
        if slot.last.is_some_and(|t| now - t > 0.25 || now < t) {
            slot.mix = want;
        }
        let dt = slot.last.map(|t| (now - t).clamp(0.0, 0.25)).unwrap_or(0.0);
        slot.last = Some(now);
        if slot.mix != want {
            let bpm = if bpm > 0.0 { bpm } else { 120.0 };
            let d = (dt * bpm / 60.0 / FADE_BEATS) as f32;
            slot.mix = if slot.mix < want { (slot.mix + d).min(want) } else { (slot.mix - d).max(want) };
        }
    }

    /// After deck `i`'s show was evaluated into `looks` (and the deck's cells in `px`) at show time
    /// `t_ms` / beat `beat`: blend towards its Low by the deck's mix. Nothing at High.
    #[allow(clippy::too_many_arguments)]
    pub fn deck_show(&mut self, i: usize, show: &Arc<PreparedShow>, venue: &Venue, t_ms: f64, beat: f64, mask: crate::blocks::LayerMask, bpm: f64, now: f64, looks: &mut [Look], px: &mut RenderPx) {
        let want = if self.target.is_high() { 0.0 } else { 1.0 };
        let inline = self.inline;
        // (the deck's show is tracked at High too: a change of level fades from what was playing)
        let slot = self.slot(i);
        if !slot.high.as_ref().is_some_and(|h| Arc::ptr_eq(h, show)) {
            let same_track = slot.low.is_some() && slot.high.as_ref().is_some_and(|h| h.compiled.show.meta.track_id == show.compiled.show.meta.track_id);
            slot.high = Some(show.clone());
            slot.pending = None;
            if same_track {
                slot.stale = true;
            } else {
                // another track: it starts at the level, there is nothing to fade from
                slot.low = None;
                slot.source = "";
                slot.stale = false;
                slot.mix = want;
                slot.px = EnergyPx::default();
            }
        }
        Self::step(slot, want, now, bpm);
        if slot.mix <= 0.0 {
            return;
        }
        if show.compiled.show.energy.is_some() {
            return; // a Low show was put on the deck itself
        }
        if slot.low.is_none() || slot.stale {
            if inline {
                let (ps, src) = find(show, venue);
                slot.low = Some(Arc::new(ps));
                slot.source = src;
                slot.stale = false;
                slot.px = EnergyPx::default();
            } else if let Some(p) = &slot.pending {
                if let Some((ps, src)) = p.try_lock().ok().and_then(|mut g| g.take()) {
                    slot.low = Some(Arc::new(ps));
                    slot.source = src;
                    slot.stale = false;
                    slot.pending = None;
                    slot.px = EnergyPx::default();
                }
            } else {
                let cell = Arc::new(Mutex::new(None));
                slot.pending = Some(cell.clone());
                if slot.low.is_none() {
                    slot.source = "pending";
                }
                let (high, v) = (show.clone(), venue.clone());
                let _ = std::thread::Builder::new().name("summit-lighting-energy".into()).spawn(move || {
                    let ps = find(&high, &v);
                    *cell.lock().unwrap_or_else(|e| e.into_inner()) = Some(ps);
                });
            }
        }
        let mix = slot.mix;
        match slot.low.clone() {
            Some(low) => {
                if self.looks.len() != looks.len() {
                    self.looks = vec![Look::DARK; looks.len()];
                }
                let slot = &mut self.slots[i];
                px.energy_blend(i, &low, t_ms, beat, mask, looks, &mut self.looks, mix, &mut slot.px);
            }
            None => px.energy_scale(i, looks, 1.0 - mix * (1.0 - Energy::LOW.level * 0.8)),
        }
    }

    /// [colorsets] Deck `i` plays `high`, a themed variant whose Low is `low` (made with it): use
    /// that Low instead of looking for one. Pointer compares only once in place.
    pub fn provide(&mut self, i: usize, high: &Arc<PreparedShow>, low: &Arc<PreparedShow>) {
        let want = if self.target.is_high() { 0.0 } else { 1.0 };
        let slot = self.slot(i);
        if slot.high.as_ref().is_some_and(|h| Arc::ptr_eq(h, high)) && slot.low.as_ref().is_some_and(|l| Arc::ptr_eq(l, low)) {
            return;
        }
        let same_track = slot.high.as_ref().is_some_and(|h| h.compiled.show.meta.track_id == high.compiled.show.meta.track_id);
        slot.high = Some(high.clone());
        slot.low = Some(low.clone());
        slot.stale = false;
        slot.pending = None;
        slot.source = if low.compiled.show.energy.as_ref().is_some_and(|e| e.derived) { "derived" } else { "stored" };
        slot.px = EnergyPx::default();
        if !same_track {
            slot.mix = want;
        }
    }

    /// After deck `i`'s autoloop `key` (its name, and its theme) was evaluated from `src` (no show
    /// on the deck): blend towards the softened loop by the deck's mix. Nothing at High.
    #[allow(clippy::too_many_arguments)]
    pub fn deck_autoloop(&mut self, i: usize, name: &str, src: &crate::show::Show, venue: &Venue, t_ms: f64, beat: f64, mask: crate::blocks::LayerMask, bpm: f64, now: f64, looks: &mut [Look], px: &mut RenderPx) {
        let want = if self.target.is_high() { 0.0 } else { 1.0 };
        let slot = self.slot(i);
        if slot.high.is_some() {
            // the deck's show went away
            slot.high = None;
            slot.low = None;
            slot.source = "";
            slot.pending = None;
            slot.stale = false;
            slot.mix = want;
        }
        Self::step(slot, want, now, bpm);
        let mix = slot.mix;
        if mix <= 0.0 {
            return;
        }
        if !self.autoloop.as_ref().is_some_and(|(n, _)| n == name) {
            let low = super::soften::derive(src);
            self.autoloop = Some((name.to_string(), PreparedShow::new(low, venue)));
            for s in self.slots.iter_mut() {
                s.px = EnergyPx::default();
            }
        }
        if self.looks.len() != looks.len() {
            self.looks = vec![Look::DARK; looks.len()];
        }
        let Some((_, low)) = &self.autoloop else { return };
        px.energy_blend(i, low, t_ms, beat, mask, looks, &mut self.looks, mix, &mut self.slots[i].px);
    }

    pub fn status_into(&self, st: &mut EnergyStatus) {
        st.level = self.target;
        st.mix.clear();
        st.source.clear();
        for s in &self.slots {
            st.mix.push(s.mix);
            st.source.push(s.source);
        }
    }

    /// The venue changed: everything prepared against the old one goes.
    pub fn reset(&mut self) {
        self.slots.clear();
        self.autoloop = None;
        self.looks.clear();
    }
}
