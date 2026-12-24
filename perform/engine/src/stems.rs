//! Stems on a deck: play a track as vocals / drums / bass / inst with per-stem mute, solo and
//! level (rekordbox 7 / XDJ-AZ STEMS). See perform/STEMS.md.
//!
//! - A `StemSet` holds three separated stems (vocals, drums, bass) at the engine rate, the same
//!   length as the deck's track. The fourth, **inst**, is never stored: it is the mix minus the
//!   other three, so the four always sum to the original exactly.
//! - The deck mixes the stems **at the source**, before varispeed / keylock / loops, as
//!   `out = g_inst·mix + Σ (g_k − g_inst)·stem_k`. One read head, one stretcher: the stems can't
//!   drift apart, and scratch, vinyl ramps, keylock and loops apply to all of them identically.
//!   With every gain at 1 the coefficients of the stems are 0 and the deck plays the mix itself
//!   (the old bit-exact path), so switching between the mix and stems is seamless by construction.
//! - Gains ramp linearly over `STEM_FADE_MS` per change (click-free mute/solo).
//! - Real-time rules: the audio thread only reads. A `StemSet` arrives through the core's queue
//!   (`Msg::Stems`) and a non-real-time keeper (`keep` / `sweep_keep`) holds a reference to every
//!   attached set, so the audio thread never frees one.

use std::sync::{Arc, Mutex};

use crate::interp::{self, SincTable};

/// Stem order everywhere (commands, state, UI, XDJ-AZ pads): vocals, drums, bass, inst.
pub const STEM_NAMES: [&str; 4] = ["vocals", "drums", "bass", "inst"];
pub const VOCALS: usize = 0;
pub const DRUMS: usize = 1;
pub const BASS: usize = 2;
pub const INST: usize = 3;
/// Mute/solo/level ramps.
pub const STEM_FADE_MS: f64 = 12.0;

/// Separated stems for one track, at the engine rate. Interleaved stereo i16 (memory: half of
/// f32; 16-bit is also what the cache stores), times `unit` to get back to the track's scale.
pub struct StemSet {
    /// vocals, drums, bass.
    pub data: [Vec<i16>; 3],
    pub frames: usize,
    pub sample_rate: u32,
    /// Multiply a stored sample by this for its float value.
    pub unit: f32,
    /// What it was built from (the track's path), for the "why" view.
    pub label: String,
}

impl StemSet {
    /// Build from float stems (interleaved stereo, all the same length) at `sample_rate`.
    pub fn from_f32(stems: [&[f32]; 3], sample_rate: u32, label: &str) -> StemSet {
        let peak = stems.iter().flat_map(|s| s.iter()).fold(0f32, |m, &x| m.max(x.abs()));
        let unit = if peak > 0.999 { peak / 32767.0 } else { 1.0 / 32768.0 };
        let q = |s: &[f32]| s.iter().map(|&x| (x / unit).round().clamp(-32768.0, 32767.0) as i16).collect::<Vec<_>>();
        let frames = stems.iter().map(|s| s.len() / 2).min().unwrap_or(0);
        StemSet { data: [q(stems[0]), q(stems[1]), q(stems[2])], frames, sample_rate, unit, label: label.into() }
    }

    pub fn bytes(&self) -> usize {
        self.data.iter().map(|d| d.len() * 2).sum()
    }
}

/// Per-deck stems state as the UI sees it (copied into the snapshot).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StemsSnap {
    /// A stem set is attached to the loaded track.
    pub ready: bool,
    /// Stems are audible (any stem off or not at full level, or still ramping).
    pub active: bool,
    pub on: [bool; 4],
    pub level: [f32; 4],
}

impl Default for StemsSnap {
    fn default() -> Self {
        StemsSnap { ready: false, active: false, on: [true; 4], level: [1.0; 4] }
    }
}

/// What a stem command does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StemAction {
    /// Flip mute (XDJ-AZ pad / rekordbox ACTIVE STEM in MUTE mode).
    Toggle,
    On,
    Off,
    /// Only this stem on; solo again on the soloed stem brings all back.
    Solo,
    /// Every stem on at full level: the plain mix.
    Reset,
}

/// Deck-side stems: the attached set, mute/level targets and the ramping gains.
pub struct DeckStems {
    pub set: Option<Arc<StemSet>>,
    pub on: [bool; 4],
    pub level: [f32; 4],
    cur: [f32; 4],
    step: f32,
    /// Mixed source frames for priming the keylock stretcher (preallocated).
    prime: Vec<f32>,
}

impl DeckStems {
    pub fn new(sample_rate: u32, prime_frames: usize) -> DeckStems {
        DeckStems {
            set: None,
            on: [true; 4],
            level: [1.0; 4],
            cur: [1.0; 4],
            step: (1.0 / (STEM_FADE_MS * 0.001 * sample_rate as f64)) as f32,
            prime: vec![0.0; 2 * prime_frames.max(1)],
        }
    }

    fn target(&self, k: usize) -> f32 {
        if self.on[k] {
            self.level[k]
        } else {
            0.0
        }
    }

    /// [fx] Mute / solo several stems as one (bits: vocals, drums, bass, inst), e.g. "INST" on
    /// 3-part controllers = bass + inst.
    pub fn command_part(&mut self, mask: u8, action: StemAction) {
        let inm = |k: usize| mask & (1 << k) != 0;
        let any = (0..4).any(|k| inm(k) && self.on[k]);
        match action {
            StemAction::Toggle => (0..4).filter(|&k| inm(k)).for_each(|k| self.on[k] = !any),
            StemAction::On | StemAction::Off => (0..4).filter(|&k| inm(k)).for_each(|k| self.on[k] = action == StemAction::On),
            StemAction::Solo => {
                let soloed = (0..4).all(|k| self.on[k] == inm(k));
                for k in 0..4 {
                    self.on[k] = soloed || inm(k);
                }
            }
            StemAction::Reset => self.command(0, StemAction::Reset, None),
        }
    }

    /// Stems change the sound: a set is attached and some gain isn't (or isn't heading to) 1.
    #[inline]
    pub fn active(&self) -> bool {
        self.set.is_some() && (0..4).any(|k| self.cur[k] != 1.0 || self.target(k) != 1.0)
    }

    /// A new track: drop the set (the keeper frees it) and go back to the plain mix.
    pub fn detach(&mut self) {
        self.set = None;
        self.reset_gains();
    }

    pub fn attach(&mut self, set: Arc<StemSet>) {
        if self.set.is_none() {
            // What was heard until now is the whole mix: a mute or solo chosen before the stems were there comes in from
            // it, over the usual ramp. (A step in level in the middle of the music.)
            self.cur = [1.0; 4];
        }
        self.set = Some(set);
    }

    /// Instant double: the same stems, mutes and levels as `src`, at once. (The keeper holds the
    /// set, so neither deck's reference is ever the last one.)
    pub fn copy_from(&mut self, src: &DeckStems) {
        self.set = src.set.clone();
        self.on = src.on;
        self.level = src.level;
        self.cur = src.cur;
    }

    fn reset_gains(&mut self) {
        self.on = [true; 4];
        self.level = [1.0; 4];
        self.cur = [1.0; 4];
    }

    pub fn command(&mut self, stem: usize, action: StemAction, level: Option<f64>) {
        if stem < 4 {
            if let Some(l) = level {
                self.level[stem] = l.clamp(0.0, 1.0) as f32;
            }
        }
        match action {
            StemAction::Toggle if stem < 4 => self.on[stem] = !self.on[stem],
            StemAction::On if stem < 4 => self.on[stem] = true,
            StemAction::Off if stem < 4 => self.on[stem] = false,
            StemAction::Solo if stem < 4 => {
                let soloed = (0..4).all(|k| self.on[k] == (k == stem));
                for k in 0..4 {
                    self.on[k] = soloed || k == stem;
                }
            }
            StemAction::Reset => {
                self.on = [true; 4];
                self.level = [1.0; 4];
            }
            _ => {}
        }
    }

    /// The deck is silent: gains go straight to their targets (no ramp needed).
    #[inline]
    pub fn settle(&mut self) {
        for k in 0..4 {
            self.cur[k] = self.target(k);
        }
    }

    /// Advance the gain ramps by one frame; returns the mix coefficients
    /// `[c_mix, c_vocals, c_drums, c_bass]`.
    #[inline]
    pub fn advance(&mut self) -> [f32; 4] {
        for k in 0..4 {
            let t = self.target(k);
            let c = self.cur[k];
            if c != t {
                self.cur[k] = if c < t { (c + self.step).min(t) } else { (c - self.step).max(t) };
            }
        }
        self.coefs()
    }

    /// [perf] The gain ramps as `advance` will run them `frames` from now, if no command comes: for working ahead.
    pub fn gains_ahead(&self, frames: usize) -> GainsAhead {
        let mut g = GainsAhead { cur: self.cur, target: std::array::from_fn(|k| self.target(k)), step: self.step };
        for _ in 0..frames {
            if g.cur == g.target {
                break;
            }
            g.advance();
        }
        g
    }

    /// [fx] Current (ramping) gains per stem: vocals, drums, bass, inst.
    #[inline]
    pub fn gains(&self) -> [f32; 4] {
        self.cur
    }

    #[inline]
    pub fn coefs(&self) -> [f32; 4] {
        let gi = self.cur[INST];
        [gi, self.cur[VOCALS] - gi, self.cur[DRUMS] - gi, self.cur[BASS] - gi]
    }

    pub fn snap(&self) -> StemsSnap {
        StemsSnap { ready: self.set.is_some(), active: self.active(), on: self.on, level: self.level }
    }

    /// The priming buffer, for `frames` frames the caller fills.
    pub fn scratch(&mut self, frames: usize) -> &mut [f32] {
        let n = 2 * frames.min(self.prime.len() / 2);
        &mut self.prime[..n]
    }

    /// Fill the stretcher's priming buffer with mixed frames `start..end` (current gains) and
    /// return it. Real-time safe (preallocated; clipped to its capacity from the end).
    pub fn prime_buf(&mut self, mix: &[f32], start: usize, end: usize) -> &[f32] {
        let cap = self.prime.len() / 2;
        let start = start.max(end.saturating_sub(cap));
        let co = self.coefs();
        let set = self.set.clone();
        for (j, i) in (start..end).enumerate() {
            let y = match &set {
                Some(s) => frame(mix, s, &co, i),
                None => [mix[2 * i], mix[2 * i + 1]],
            };
            self.prime[2 * j] = y[0];
            self.prime[2 * j + 1] = y[1];
        }
        &self.prime[..2 * (end - start)]
    }
}

/// See `DeckStems::gains_ahead`.
pub struct GainsAhead {
    cur: [f32; 4],
    target: [f32; 4],
    step: f32,
}

impl GainsAhead {
    /// As `DeckStems::advance`.
    #[inline]
    pub fn advance(&mut self) -> [f32; 4] {
        for k in 0..4 {
            let (t, c) = (self.target[k], self.cur[k]);
            if c != t {
                self.cur[k] = if c < t { (c + self.step).min(t) } else { (c - self.step).max(t) };
            }
        }
        let gi = self.cur[INST];
        [gi, self.cur[VOCALS] - gi, self.cur[DRUMS] - gi, self.cur[BASS] - gi]
    }
}

/// One mixed frame at integer index `i` (caller checks `i < frames`).
#[inline]
pub fn frame(mix: &[f32], set: &StemSet, co: &[f32; 4], i: usize) -> [f32; 2] {
    let (mut l, mut r) = (co[0] * mix[2 * i], co[0] * mix[2 * i + 1]);
    if i < set.frames {
        for k in 0..3 {
            let c = co[k + 1];
            if c != 0.0 {
                let d = &set.data[k];
                let cu = c * set.unit;
                l += cu * d[2 * i] as f32;
                r += cu * d[2 * i + 1] as f32;
            }
        }
    }
    [l, r]
}

/// Band-limited varispeed read (as `interp::read`) of the stem mix at `pos`.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn read(
    table: &SincTable,
    mix: &[f32],
    set: &StemSet,
    co: &[f32; 4],
    frames: usize,
    pos: f64,
    speed: f64,
    w: &mut [f32],
) -> [f32; 2] {
    interp::read_with(table, frames, pos, speed, w, |lo, wv| {
        let src = &mix[2 * lo..2 * (lo + wv.len())];
        let (mut l, mut r) = (0f32, 0f32);
        for (fr, &wj) in src.chunks_exact(2).zip(wv) {
            l += fr[0] * wj;
            r += fr[1] * wj;
        }
        let (mut l, mut r) = (l * co[0], r * co[0]);
        let n = wv.len().min(set.frames.saturating_sub(lo));
        for k in 0..3 {
            let c = co[k + 1];
            if c == 0.0 || n == 0 {
                continue;
            }
            let d = &set.data[k][2 * lo..2 * (lo + n)];
            let (mut sl, mut sr) = (0f32, 0f32);
            for (fr, &wj) in d.chunks_exact(2).zip(&wv[..n]) {
                sl += fr[0] as f32 * wj;
                sr += fr[1] as f32 * wj;
            }
            let cu = c * set.unit;
            l += sl * cu;
            r += sr * cu;
        }
        [l, r]
    })
}

// ------------------------------------------------------------------ [fx] stem lanes

/// The four raw sources at integer frame `i`: mix, vocals, drums, bass (stereo, float scale).
#[inline]
pub fn frame_raw(mix: &[f32], set: &StemSet, i: usize) -> [[f32; 2]; 4] {
    let mut o = [[mix[2 * i], mix[2 * i + 1]], [0.0; 2], [0.0; 2], [0.0; 2]];
    if i < set.frames {
        for k in 0..3 {
            let d = &set.data[k];
            o[k + 1] = [d[2 * i] as f32 * set.unit, d[2 * i + 1] as f32 * set.unit];
        }
    }
    o
}

/// Band-limited varispeed read of the four raw sources at `pos` (one kernel for all four).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn read_raw(table: &SincTable, mix: &[f32], set: &StemSet, frames: usize, pos: f64, speed: f64, w: &mut [f32]) -> [[f32; 2]; 4] {
    let mut o = [[0f32; 2]; 4];
    let Some((lo, skip, n, norm)) = interp::kernel(table, frames, pos, speed, w) else { return o };
    let wv = &w[skip..skip + n];
    let src = &mix[2 * lo..2 * (lo + n)];
    let (mut l, mut r) = (0f32, 0f32);
    for (fr, &wj) in src.chunks_exact(2).zip(wv) {
        l += fr[0] * wj;
        r += fr[1] * wj;
    }
    o[0] = [l * norm, r * norm];
    let ns = n.min(set.frames.saturating_sub(lo));
    if ns > 0 {
        for k in 0..3 {
            let d = &set.data[k][2 * lo..2 * (lo + ns)];
            let (mut sl, mut sr) = (0f32, 0f32);
            for (fr, &wj) in d.chunks_exact(2).zip(&wv[..ns]) {
                sl += fr[0] as f32 * wj;
                sr += fr[1] as f32 * wj;
            }
            let k2 = set.unit * norm;
            o[k + 1] = [sl * k2, sr * k2];
        }
    }
    o
}

/// Mix the raw sources with coefficients `[c_mix, c_vocals, c_drums, c_bass]`.
#[inline]
pub fn combine(co: &[f32; 4], raw: &[[f32; 2]; 4]) -> [f32; 2] {
    let mut y = [0f32; 2];
    for k in 0..4 {
        if co[k] != 0.0 {
            y[0] += co[k] * raw[k][0];
            y[1] += co[k] * raw[k][1];
        }
    }
    y
}

/// Coefficients (on the raw sources) of the stems in `mask` (bits: vocals, drums, bass, inst) at
/// gains `g`. Inst = mix − vocals − drums − bass.
#[inline]
pub fn target_coefs(mask: u8, g: &[f32; 4]) -> [f32; 4] {
    let mut c = [0f32; 4];
    for k in 0..3 {
        if mask & (1 << k) != 0 {
            c[k + 1] += g[k];
        }
    }
    if mask & 8 != 0 {
        c[0] += g[INST];
        for ck in c.iter_mut().skip(1) {
            *ck -= g[INST];
        }
    }
    c
}

// ------------------------------------------------------------------ keeper (non-real-time)

static KEEP: Mutex<Vec<Arc<StemSet>>> = Mutex::new(Vec::new());

/// Hold a reference to a set that is about to go to the audio thread, so the audio thread never
/// drops the last one.
pub fn keep(set: &Arc<StemSet>) {
    if let Ok(mut k) = KEEP.lock() {
        if k.iter().any(|s| Arc::ptr_eq(s, set)) {
            return; // (held twice, a set would never look unused)
        }
        k.push(set.clone());
    }
}

/// Free sets nobody else holds any more (call off the audio thread; the engine's housekeeping
/// thread does, every 15 ms).
pub fn sweep_keep() {
    let dead: Vec<Arc<StemSet>> = match KEEP.try_lock() {
        Ok(mut k) => {
            let mut dead = Vec::new();
            let mut i = 0;
            while i < k.len() {
                if Arc::strong_count(&k[i]) == 1 {
                    dead.push(k.swap_remove(i));
                } else {
                    i += 1;
                }
            }
            dead
        }
        Err(_) => return,
    };
    drop(dead); // outside the lock
}

/// Sets currently held (attached to a deck or on their way): count and bytes.
pub fn kept() -> (usize, usize) {
    KEEP.lock().map(|k| (k.len(), k.iter().map(|s| s.bytes()).sum())).unwrap_or((0, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_kept_twice_is_still_freed() {
        let set = Arc::new(StemSet::from_f32([&[0.0; 4], &[0.0; 4], &[0.0; 4]], 48000, "twice"));
        let weak = Arc::downgrade(&set);
        keep(&set);
        keep(&set);
        drop(set);
        sweep_keep();
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn coefficients_reduce_to_the_mix() {
        let mut d = DeckStems::new(48000, 16);
        assert_eq!(d.advance(), [1.0, 0.0, 0.0, 0.0]);
        d.set = Some(Arc::new(StemSet::from_f32([&[0.0; 4], &[0.0; 4], &[0.0; 4]], 48000, "t")));
        assert!(!d.active());
        d.command(VOCALS, StemAction::Toggle, None);
        assert!(d.active());
        for _ in 0..48000 {
            d.advance();
        }
        assert_eq!(d.coefs(), [1.0, -1.0, 0.0, 0.0]);
        d.command(DRUMS, StemAction::Solo, None);
        assert_eq!(d.on, [false, true, false, false]);
        d.command(DRUMS, StemAction::Solo, None);
        assert_eq!(d.on, [true; 4]);
    }
}
