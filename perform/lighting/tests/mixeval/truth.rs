//! What should happen, derived from the audio model (scene.rs), not from labels:
//!
//! * **Who leads.** Among the main decks, the one that dominates the room: dominance is the
//!   band amplitudes weighted 0.7 / 0.2 / 0.1 (low / mid / high), so the deck that owns the
//!   bass leads. A deck is the clear leader when its dominance is ≥ 1.6 × every other main
//!   deck's (and audible at all). Anything else is "free": the policy may keep either. Clear
//!   stretches shorter than 4 beats (fader chops, a kill flicked for a beat) are free too, and
//!   each clear stretch gives one beat of grace at both ends.
//! * **Handovers.** Each change of clear leader is one handover; the free span between the two
//!   stretches (often zero wide: a bass swap on the one) is when it may happen.
//! * **Drive.** `r` = the most present show in the room: max over decks of presence × show
//!   intensity, where presence = (mixer gain on the deck's content)^0.6. The policy's drive
//!   Σ weight × show intensity must stay above 0.8 × (the lowest `r` within ±1 beat) and below
//!   1.25 × (the highest `r` within ±1 beat) + 0.1.
//! * **Presence** per deck (±1 beat windows) for the leak and layer rules.

#[allow(unused_imports)]
use super::scene::*;
use super::*;

/// Dominance weights per band (who owns the mix: mostly who owns the bass).
pub const DOM_W: [f64; 3] = [0.7, 0.2, 0.1];
/// A clear leader is this many times more dominant than any other main deck…
pub const CLEAR_RATIO: f64 = 1.6;
/// …and at least this dominant in absolute terms.
pub const CLEAR_MIN: f64 = 0.05;
/// Clear stretches shorter than this (beats) don't count.
pub const MIN_CLEAR_BEATS: f64 = 4.0;
/// Grace at each end of a clear stretch, and the half-width of the drive windows (beats).
pub const TOL_BEATS: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handover {
    pub from: usize,
    pub to: usize,
    /// Frames: the old leader stops being clear at `f0`, the new one is clear from `f1`.
    pub f0: usize,
    pub f1: usize,
}

pub struct Truth {
    /// Clear leader per frame before grace (None = free).
    pub clear: Vec<Option<usize>>,
    /// The leader a policy is held to (after grace; None = free).
    pub leader: Vec<Option<usize>>,
    pub handovers: Vec<Handover>,
    /// Dominance per deck (0 for layer decks).
    pub dominance: Vec<[f64; DECKS]>,
    /// The room's drive, and its min / max within ±1 beat.
    pub r: Vec<f64>,
    pub r_min: Vec<f64>,
    pub r_max: Vec<f64>,
    /// Presence per deck: now, and min / max within ±1 beat.
    pub audib: Vec<[f64; DECKS]>,
    pub audib_min: Vec<[f64; DECKS]>,
    pub audib_max: Vec<[f64; DECKS]>,
    /// Frames per beat.
    pub fpb: f64,
}

fn window(v: &[f64], w: usize, max: bool) -> Vec<f64> {
    (0..v.len())
        .map(|i| {
            let s = &v[i.saturating_sub(w)..(i + w + 1).min(v.len())];
            if max {
                s.iter().cloned().fold(f64::MIN, f64::max)
            } else {
                s.iter().cloned().fold(f64::MAX, f64::min)
            }
        })
        .collect()
}

/// Runs of equal values: (start, end exclusive, value).
pub fn runs<T: PartialEq + Copy>(v: &[T]) -> Vec<(usize, usize, T)> {
    let mut out = Vec::new();
    let mut s = 0;
    for i in 1..=v.len() {
        if i == v.len() || v[i] != v[s] {
            out.push((s, i, v[s]));
            s = i;
        }
    }
    out
}

pub fn truth(r: &Rendered) -> Truth {
    let n = r.frames.len();
    let fpb = 60.0 / r.bpm * FPS;
    let tol = (TOL_BEATS * fpb).round() as usize;
    let mut dominance = vec![[0.0; DECKS]; n];
    let mut clear = vec![None; n];
    let mut room = vec![0.0; n];
    let mut audib = vec![[0.0; DECKS]; n];
    for f in 0..n {
        let (mut top, mut s1, mut s2) = (None, 0.0, 0.0);
        for d in 0..DECKS {
            let a = &r.audio[f][d];
            audib[f][d] = a.audib;
            room[f] = f64::max(room[f], a.audib * a.energy);
            if r.roles[d] != Role::Main {
                continue;
            }
            let s: f64 = (0..3).map(|b| DOM_W[b] * a.band[b]).sum();
            dominance[f][d] = s;
            if s > s1 {
                s2 = s1;
                s1 = s;
                top = Some(d);
            } else if s > s2 {
                s2 = s;
            }
        }
        if s1 >= CLEAR_MIN && s1 >= CLEAR_RATIO * s2 {
            clear[f] = top;
        }
    }
    // short clear stretches are free
    for (a, b, v) in runs(&clear.clone()) {
        if v.is_some() && ((b - a) as f64) < MIN_CLEAR_BEATS * fpb {
            clear[a..b].fill(None);
        }
    }
    // handovers and grace
    let mut leader = clear.clone();
    let mut handovers = Vec::new();
    let mut prev: Option<(usize, usize)> = None; // (deck, end)
    for (a, b, v) in runs(&clear) {
        let Some(d) = v else { continue };
        if let Some((pd, pe)) = prev {
            if pd != d {
                handovers.push(Handover { from: pd, to: d, f0: pe, f1: a });
            }
        }
        prev = Some((d, b));
        if a > 0 {
            leader[a..(a + tol).min(b)].fill(None);
        }
        if b < n {
            leader[b.saturating_sub(tol).max(a)..b].fill(None);
        }
    }
    let col = |v: &Vec<[f64; DECKS]>, d: usize| v.iter().map(|x| x[d]).collect::<Vec<_>>();
    let mut audib_min = vec![[0.0; DECKS]; n];
    let mut audib_max = vec![[0.0; DECKS]; n];
    for d in 0..DECKS {
        let c = col(&audib, d);
        for (f, (lo, hi)) in window(&c, tol, false).into_iter().zip(window(&c, tol, true)).enumerate() {
            audib_min[f][d] = lo;
            audib_max[f][d] = hi;
        }
    }
    Truth { clear, leader, handovers, dominance, r_min: window(&room, tol, false), r_max: window(&room, tol, true), r: room, audib, audib_min, audib_max, fpb }
}

/// A policy that reads the truth (and the future): the proof that the properties can all be
/// met at once. Not a candidate: it needs the audio and is not causal.
pub fn oracle(r: &Rendered, t: &Truth) -> Vec<MixOut> {
    let n = r.frames.len();
    let mut lead: Option<usize> = t.clear.iter().flatten().next().copied();
    let mut out = Vec::with_capacity(n);
    for f in 0..n {
        if let Some(d) = t.clear[f] {
            lead = Some(d);
        }
        let present = |d: usize| t.audib_max[f][d] >= 0.02;
        // a lead that has left the room gives way to whoever is there
        if lead.map(|d| !present(d) || r.roles[d] == Role::Layer).unwrap_or(true) {
            let best = (0..DECKS).filter(|&d| r.roles[d] == Role::Main && present(d)).max_by(|&a, &b| t.dominance[f][a].total_cmp(&t.dominance[f][b]));
            if best.is_some() {
                lead = best;
            } else {
                // no main deck in the room: whoever is (a loop carrying a bridge), or nobody
                lead = (0..DECKS).filter(|&d| present(d)).max_by(|&a, &b| (t.audib[f][a] * r.audio[f][a].energy).total_cmp(&(t.audib[f][b] * r.audio[f][b].energy)));
            }
        }
        let main_present = (0..DECKS).any(|d| r.roles[d] == Role::Main && t.audib_min[f][d] > 0.1);
        let mut o = MixOut { lead, ..Default::default() };
        let mut need = t.r[f];
        let mut order: Vec<usize> = (0..DECKS).filter(|&d| t.audib[f][d] > 0.02 && r.audio[f][d].energy > 0.0).collect();
        order.sort_by(|&a, &b| {
            let key = |d: usize| (Some(d) != lead, -(t.audib[f][d] * r.audio[f][d].energy));
            key(a).partial_cmp(&key(b)).unwrap()
        });
        for d in order {
            let e = r.audio[f][d].energy;
            let cap = if r.roles[d] == Role::Layer && main_present { 0.3 } else { 1.0 };
            let w = (need / e).clamp(0.0, cap);
            o.weights[d] = w as f32;
            need -= w * e;
            if r.roles[d] == Role::Layer {
                o.accents[d] = t.audib[f][d] as f32;
            }
        }
        out.push(o);
    }
    out
}
