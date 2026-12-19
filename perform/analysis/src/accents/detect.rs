//! The band-energy detectors: dead stops, bass drop-outs, impacts, risers and reverse swells,
//! crashes, the last hit of a snare roll, sub drops and stutters. All work on `Feat` (one STFT
//! pass) and the beat grid, in linear passes.

use super::feat::{percentile, to_db, Feat};
use super::{Beats, Ev};

/// A sharp onset shows in a frame as soon as the window's leading edge reaches it, ~21 ms before
/// the frame's centre (measured on synthetic hits): added to energy-onset times.
const ONSET_LAG: f64 = 0.021;

/// Per-frame dB series the detectors share.
pub struct Series {
    pub tot: Vec<f32>,
    /// sub + low (< 250 Hz)
    pub low: Vec<f32>,
    pub mid: Vec<f32>,
    /// high + air (> 2 kHz)
    pub hi: Vec<f32>,
    pub air: Vec<f32>,
    /// Loud-part reference levels of the track (95th percentile, dB).
    pub tot95: f32,
    pub low95: f32,
    pub hi95: f32,
    /// Quarter-beat blocks: first block's position (in quarter beats from beat 0) and frame ranges.
    pub q0: i64,
    pub blocks: Vec<(usize, usize)>,
}

impl Series {
    pub fn new(f: &Feat, beats: &Beats<'_>) -> Series {
        let n = f.n;
        let tot: Vec<f32> = f.total.iter().map(|&p| to_db(p)).collect();
        let low: Vec<f32> = (0..n).map(|i| to_db(f.band[0][i] + f.band[1][i])).collect();
        let mid: Vec<f32> = f.band[2].iter().map(|&p| to_db(p)).collect();
        let hi: Vec<f32> = (0..n).map(|i| to_db(f.band[3][i] + f.band[4][i])).collect();
        let air: Vec<f32> = f.band[4].iter().map(|&p| to_db(p)).collect();
        let dur = if n > 0 { f.t(n - 1) } else { 0.0 };
        let q0 = (beats.pos(0.0) * 4.0).floor() as i64;
        let q1 = (beats.pos(dur) * 4.0).ceil() as i64;
        let mut blocks = Vec::with_capacity((q1 - q0).max(0) as usize);
        for q in q0..q1 {
            let a = f.frame_at(beats.time(q as f64 / 4.0).max(0.0));
            let b = f.frame_at(beats.time((q + 1) as f64 / 4.0).max(0.0)).max(a + 1).min(n);
            blocks.push((a.min(n.saturating_sub(1)), b));
        }
        Series { tot95: percentile(&tot, 0.95), low95: percentile(&low, 0.95), hi95: percentile(&hi, 0.95), tot, low, mid, hi, air, q0, blocks }
    }
    /// Per-block percentile of a series.
    pub fn block_pct(&self, s: &[f32], p: f32) -> Vec<f32> {
        self.blocks.iter().map(|&(a, b)| if a < b && b <= s.len() { percentile(&s[a..b], p) } else { -120.0 }).collect()
    }
    /// Block index holding frame `i`.
    pub fn block_of(&self, i: usize) -> usize {
        self.blocks.partition_point(|&(_, b)| b <= i).min(self.blocks.len().saturating_sub(1))
    }
}

fn mean(s: &[f32]) -> f32 {
    if s.is_empty() {
        -120.0
    } else {
        s.iter().sum::<f32>() / s.len() as f32
    }
}

/// Mean power (dB) of a dB series over [a, b) frames.
fn mean_pow_db(s: &[f32], a: usize, b: usize) -> f32 {
    let (a, b) = (a.min(s.len()), b.min(s.len()));
    if a >= b {
        return -120.0;
    }
    let p: f32 = s[a..b].iter().map(|&d| 10f32.powf(d / 10.0)).sum::<f32>() / (b - a) as f32;
    to_db(p)
}

fn smooth01(x: f32, lo: f32, hi: f32) -> f32 {
    ((x - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// A run of frames under a threshold.
#[derive(Clone, Copy, Debug)]
pub struct Gap {
    pub a: usize,
    pub b: usize,
    pub depth: f32,
}

/// Dead stops: the level falls ≥ 20 dB under the level of the previous two bars for ≥ 0.4 beat
/// (and ≥ 120 ms), then the music comes back. `silence_gap`.
pub fn gaps(f: &Feat, s: &Series, beats: &Beats<'_>, out: &mut Vec<Ev>) -> Vec<Gap> {
    let n = f.n;
    let period = beats.period();
    let nb = s.blocks.len();
    if nb < 40 {
        return vec![];
    }
    // reference: upper quartile of the previous 32 quarter-beat block levels (2 bars), per block, so a
    // passage that keeps stopping still has a level to fall from
    let bm = s.block_pct(&s.tot, 0.6);
    let mut refl = vec![-120f32; nb];
    for q in 0..nb {
        let a = q.saturating_sub(32);
        if q - a >= 4 {
            refl[q] = percentile(&bm[a..q], 0.75);
        }
    }
    let min_len = f.frames((0.4 * period).max(0.12));
    let max_len = f.frames(8.5 * period);
    let mut found = vec![];
    let mut i = 0;
    while i < n {
        let q = s.block_of(i);
        let r = refl[q];
        // music must have been on (within 14 dB of the track's loud level)
        if r < s.tot95 - 14.0 || s.tot[i] > r - 20.0 {
            i += 1;
            continue;
        }
        // extend while under the reference frozen at the gap's start
        let a = i;
        let mut b = i;
        let mut depth = 0f32;
        while b < n && s.tot[b] <= r - 17.0 {
            depth = depth.max(r - s.tot[b]);
            b += 1;
        }
        let len = b - a;
        let warm = s.block_of(a) >= 16;
        // a sparse groove has its own silences between hits, so a gap must replace something: the same
        // stretch one or two bars earlier was ≥ 15 dB louder
        let bar = f.frames(beats.bpb as f64 * period);
        let here = mean_pow_db(&s.tot, a, b);
        let was = |k: usize| if a >= k * bar { mean_pow_db(&s.tot, a - k * bar, b - k * bar) } else { -200.0 };
        let replaces = was(1).max(was(2)) - here >= 15.0;
        if warm && replaces && len >= min_len && len <= max_len && b < n {
            // the music comes back: the next beat is within 12 dB of the reference
            let back = mean_pow_db(&s.tot, b, b + f.frames(period));
            if back >= r - 12.0 {
                // start = where the level left the reference (walk back to −12 dB)
                let mut st = a;
                while st > 0 && s.tot[st - 1] < r - 12.0 && a - st < f.frames(0.15) {
                    st -= 1;
                }
                let t = f.t(st);
                let dur = f.t(b) - t;
                out.push(Ev {
                    t,
                    dur,
                    kind: "silence_gap",
                    strength: (0.4 + 0.6 * smooth01(dur as f32 / period as f32, 0.4, 2.0)) * smooth01(depth, 20.0, 40.0).max(0.5),
                    conf: (0.55 + 0.45 * smooth01(depth, 20.0, 35.0)).min(1.0),
                    band: "mid",
                    pc: None,
                    lead: None,
                    tmpl: None,
                    group: None,
                });
                found.push(Gap { a: st, b, depth });
            }
        }
        i = b.max(i + 1);
    }
    found
}

/// Bass drop-outs: the low band (< 250 Hz) falls ≥ 15 dB under its level of the previous two bars
/// for 1–8 beats while the rest keeps playing, then the bass returns. `bass_dropout` at the cut.
pub fn bass_dropouts(f: &Feat, s: &Series, beats: &Beats<'_>, gaps: &[Gap], out: &mut Vec<Ev>) {
    let nb = s.blocks.len();
    if nb < 48 {
        return;
    }
    let period = beats.period();
    // per-beat-ish: block 70th percentile of the low band (kicks make it spiky) and of mid+high
    let lowb = s.block_pct(&s.low, 0.9);
    let restb: Vec<f32> = {
        let rest: Vec<f32> = (0..f.n).map(|i| to_db(f.band[2][i] + f.band[3][i] + f.band[4][i])).collect();
        s.block_pct(&rest, 0.6)
    };
    // beat-level max of the low blocks (4 blocks), so a kick anywhere in the beat counts
    let beat_low = |q: usize| lowb[q..(q + 4).min(nb)].iter().cloned().fold(-120f32, f32::max);
    let mut q = 32;
    while q + 8 < nb {
        let refl = percentile(&lowb[q - 32..q], 0.75);
        let refr = percentile(&restb[q - 32..q], 0.5);
        if refl < s.low95 - 10.0 || beat_low(q) > refl - 15.0 {
            q += 1;
            continue;
        }
        // length in blocks
        let mut e = q;
        while e < nb && lowb[e] <= refl - 12.0 {
            e += 1;
        }
        let len = e - q;
        let rest_now = percentile(&restb[q..e.min(nb)], 0.5);
        let returns = e + 4 <= nb && beat_low(e) >= refl - 8.0;
        let (fa, fb) = (s.blocks[q].0, s.blocks[(e - 1).min(nb - 1)].1);
        let in_gap = gaps.iter().any(|g| g.a < fb && fa < g.b && (g.b - g.a) * 2 > fb - fa);
        if len >= 4 && len <= 34 && returns && rest_now >= refr - 9.0 && !in_gap {
            let t = f.t(fa);
            out.push(Ev {
                t,
                dur: f.t(fb.min(f.n - 1)) - t,
                kind: "bass_dropout",
                strength: 0.4 + 0.6 * smooth01(len as f32 / 4.0, 1.0, 4.0),
                conf: 0.5 + 0.5 * smooth01(refl - percentile(&lowb[q..e], 0.5), 15.0, 30.0),
                band: "low",
                pc: None,
                lead: None,
                tmpl: None,
                group: None,
            });
        }
        let _ = period;
        q = e.max(q + 1);
    }
}

/// Peaks of a series: local maxima over ±w frames that reach `floor`.
fn peaks(v: &[f32], w: usize, floor: f32) -> Vec<usize> {
    let n = v.len();
    let mut out = vec![];
    let mut i = w;
    while i + w < n {
        let x = v[i];
        if x >= floor && (i - w..=i + w).all(|j| v[j] <= x) {
            out.push(i);
            i += w;
        }
        i += 1;
    }
    out
}

/// Impacts: a sharp broadband onset after which the track is ≥ 6 dB louder than in the two beats
/// before it, in the low band too, or the low band alone comes in ≥ 10 dB up (the hit of a drop, a
/// boom in a breakdown, the bass coming back). `impact`.
pub fn impacts(f: &Feat, s: &Series, beats: &Beats<'_>, gaps: &[Gap], not_in: &[(f64, f64)], out: &mut Vec<Ev>) {
    let period = beats.period();
    let floor = percentile(&f.flux, 0.97).max(1.0);
    let w = f.frames(0.06);
    let (b1, b2) = (f.frames(period), f.frames(2.0 * period));
    let guard = f.frames(0.07);
    let mut cand: Vec<(usize, f32, f32)> = vec![];
    for i in peaks(&f.flux, w, floor) {
        if i < b2 + guard || i + b1 >= f.n || not_in.iter().any(|&(a, b)| f.t(i) + ONSET_LAG > a && f.t(i) + ONSET_LAG < b) {
            continue;
        }
        // after a gap the "before" is the gap itself: measure against it
        let post = mean_pow_db(&s.tot, i, i + b1);
        let pre = mean_pow_db(&s.tot, i - b2 - guard, i - guard);
        let post_low = mean_pow_db(&s.low, i, i + b1);
        let pre_low = mean_pow_db(&s.low, i - b2 - guard, i - guard);
        let jump = post - pre;
        let jump_low = post_low - pre_low;
        let after_gap = gaps.iter().any(|g| i + guard >= g.b && i <= g.b + f.frames(0.25 * period));
        if std::env::var("ACC_DEBUG").is_ok() {
            eprintln!("impact? {:.3}s flux {:.0}/{:.0} jump {:.1} low {:.1} post {:.1}/{:.1} postlow {:.1}/{:.1}", f.t(i), f.flux[i], floor, jump, jump_low, post, s.tot95, post_low, s.low95);
        }
        if post < s.tot95 - 9.0 || post_low < s.low95 - 12.0 {
            continue;
        }
        if (jump >= 6.0 && jump_low >= 6.0) || (jump_low >= 10.0 && jump >= 1.5) || (after_gap && jump >= 4.0) {
            cand.push((i, jump, jump_low));
        }
    }
    // keep the strongest within 2 beats
    cand.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    let mut kept: Vec<(usize, f32, f32)> = vec![];
    for c in cand {
        if kept.iter().all(|k| k.0.abs_diff(c.0) > b2) {
            kept.push(c);
        }
    }
    for (i, jump, jump_low) in kept {
        // onset = steepest rise of the total level around the flux peak
        let a = i.saturating_sub(3);
        let on = (a..(i + 2).min(f.n - 1)).max_by(|&x, &y| (s.tot[x + 1] - s.tot[x]).partial_cmp(&(s.tot[y + 1] - s.tot[y])).unwrap()).unwrap_or(i);
        // decay: until the level is 9 dB under the post level (capped at 4 beats)
        let lvl = mean_pow_db(&s.tot, i, i + b1);
        let mut e = i + b1;
        while e < f.n && e < i + 4 * b1 && s.tot[e] > lvl - 9.0 {
            e += 1;
        }
        out.push(Ev {
            t: f.t(on) + ONSET_LAG,
            dur: f.t(e.min(f.n - 1)) - f.t(on),
            kind: "impact",
            strength: smooth01(jump.max(0.6 * jump_low), 4.0, 18.0).max(0.3),
            conf: (0.45 + 0.35 * smooth01(jump.max(0.6 * jump_low), 6.0, 14.0) + 0.2 * smooth01(jump_low, 6.0, 16.0)).min(1.0),
            band: "low",
            pc: None,
            lead: None,
            tmpl: None,
            group: None,
        });
    }
}

/// Least-squares slope (per step) and correlation of `y`.
fn fit(y: &[f32]) -> (f32, f32) {
    let n = y.len() as f32;
    let mx = (n - 1.0) / 2.0;
    let my = y.iter().sum::<f32>() / n;
    let (mut sxy, mut sxx, mut syy) = (0f32, 0f32, 0f32);
    for (i, &v) in y.iter().enumerate() {
        let dx = i as f32 - mx;
        sxy += dx * (v - my);
        sxx += dx * dx;
        syy += (v - my) * (v - my);
    }
    (sxy / sxx.max(1e-9), sxy / (sxx * syy).sqrt().max(1e-9))
}

/// Risers and reverse swells: the floor of the > 2 kHz band (30th percentile per quarter beat, so
/// hats on top don't matter) climbs steadily and then falls away. A climb of ≥ 4 beats is a
/// `riser_peak`, a shorter one a `reverse_swell`; both are marked where they land, with `lead`.
pub fn swells(f: &Feat, s: &Series, beats: &Beats<'_>, out: &mut Vec<Ev>) {
    let nb = s.blocks.len();
    if nb < 24 {
        return;
    }
    let v = s.block_pct(&s.hi, 0.3);
    let lens: [usize; 4] = [128, 64, 32, 16]; // quarter beats: 32 … 4 beats
    let mut found: Vec<(usize, usize, f32, f32)> = vec![]; // (end block, len, rise dB, r)
    for e in 4..nb.saturating_sub(2) {
        // the landing: the floor falls ≥ 6 dB right after, and the top was loud enough to see
        let after = v[e + 1].max(v[(e + 2).min(nb - 1)]);
        if v[e] < s.hi95 - 30.0 || after > v[e] - 6.0 {
            continue;
        }
        for &l in &lens {
            if e + 1 < l {
                continue;
            }
            let y = &v[e + 1 - l..=e];
            let (slope, r) = fit(y);
            let rise = slope * (l - 1) as f32;
            // steady climb: rise ≥ 9 dB (short) … 12 dB (long), strongly correlated, ending at its top
            let need = 12.0;
            let top = y.iter().cloned().fold(-200f32, f32::max);
            if rise >= need && r >= 0.88 && v[e] >= top - 3.0 {
                found.push((e, l, rise, r));
                break;
            }
        }
    }
    // one per landing neighbourhood: prefer the longest climb
    found.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.partial_cmp(&a.2).unwrap()));
    let mut kept: Vec<(usize, usize, f32, f32)> = vec![];
    for c in found {
        if kept.iter().all(|k| k.0.abs_diff(c.0) > 4 && !(c.0 < k.0 && c.0 + k.1 > k.0)) {
            kept.push(c);
        }
    }
    let mut long_lands: Vec<f64> = vec![];
    for (e, l, rise, r) in kept {
        // landing time: the frame after block e where the band falls away (first frame 6 dB under the block's floor)
        let (a, b) = s.blocks[e];
        let end = s.blocks[(e + 2).min(nb - 1)].1.min(f.n);
        let mut land = b;
        for i in a.max(1)..end {
            if s.hi[i] < v[e] - 6.0 && s.hi[(i + 1).min(f.n - 1)] < v[e] - 6.0 {
                land = i;
                break;
            }
        }
        // snap to the grid line when it is within a 16th (risers land on beats)
        let t_raw = f.t(land.min(f.n - 1));
        let pos = beats.pos(t_raw);
        let t = if (pos - pos.round()).abs() < 0.25 { beats.time(pos.round()) } else { t_raw };
        let lead = t - f.t(s.blocks[e + 1 - l].0);
        long_lands.push(t);
        out.push(Ev {
            t,
            dur: 0.0,
            kind: "riser_peak",
            strength: smooth01(rise, 8.0, 30.0).max(0.3),
            conf: (0.4 + 0.4 * smooth01(r, 0.88, 0.98) + 0.2 * smooth01(rise, 10.0, 24.0)).min(1.0),
            band: "high",
            pc: None,
            lead: Some(lead.max(0.0)),
            tmpl: None,
            group: None,
        });
    }
    // ---- reverse swells, at frame resolution: a smooth climb of 0.5–4 beats (no hit inside it:
    // no frame-to-frame jump > 5 dB) of ≥ 12 dB that is cut off within ~35 ms
    let n = f.n;
    let period = beats.period();
    // lightly smoothed band level
    let hs: Vec<f32> = (0..n).map(|i| (s.hi[i.saturating_sub(1)] + s.hi[i] + s.hi[(i + 1).min(n - 1)]) / 3.0).collect();
    let (min_l, max_l) = (f.frames(0.5 * period), f.frames(4.0 * period));
    let hold = f.frames(0.08);
    let mut last = 0usize;
    let mut e = min_l + 2;
    while e + hold + 3 < n {
        // the cut: 3 frames later the band is ≥ 9 dB down and stays down
        let top = hs[e];
        if top < s.hi95 - 20.0 || hs[e + 3] > top - 9.0 || (e + 3..e + 3 + hold).any(|j| hs[j] > top - 7.0) || e < last + min_l {
            e += 1;
            continue;
        }
        // walk back while the climb stays smooth and rising
        let mut a = e;
        while a > 1 && e - a < max_l && hs[a - 1] <= hs[a] + 1.5 && hs[a] - hs[a - 1] <= 5.0 {
            a -= 1;
        }
        let l = e - a;
        if l >= min_l {
            let (slope, r) = fit(&hs[a..=e]);
            let rise = slope * l as f32;
            if rise >= 12.0 && r >= 0.9 {
                let t_raw = f.t(e + 1);
                let pos = beats.pos(t_raw);
                let t = if (pos - pos.round()).abs() < 0.2 { beats.time(pos.round()) } else { t_raw };
                if long_lands.iter().all(|&x| (x - t).abs() > period) {
                    out.push(Ev {
                        t,
                        dur: 0.0,
                        kind: "reverse_swell",
                        strength: smooth01(rise, 10.0, 30.0).max(0.3),
                        conf: (0.45 + 0.3 * smooth01(r, 0.9, 0.98) + 0.25 * smooth01(rise, 12.0, 24.0)).min(1.0),
                        band: "high",
                        pc: None,
                        lead: Some(l as f64 / f.rate),
                        tmpl: None,
                        group: None,
                    });
                    last = e;
                }
            }
        }
        e += 1;
    }
}

/// Crashes: a noise burst above 6 kHz that jumps ≥ 9 dB over the last beat's level and then rings
/// out slowly (its floor is still up a beat later, lower again after two beats). `crash`.
pub fn crashes(f: &Feat, s: &Series, beats: &Beats<'_>, out: &mut Vec<Ev>) {
    let period = beats.period();
    let n = f.n;
    let (hb, b1, b2) = (f.frames(0.5 * period), f.frames(period), f.frames(2.0 * period));
    // air-band rise per frame
    let d: Vec<f32> = (0..n).map(|i| if i >= 2 { (s.air[i] - s.air[i - 2]).max(0.0) } else { 0.0 }).collect();
    let mut last = 0usize;
    for i in peaks(&d, f.frames(0.05), 6.0) {
        if i < b1 || i + b2 + hb >= n || s.air[(i + 1).min(n - 1)] < percentile(&s.air, 0.95) - 6.0 {
            continue;
        }
        let pk = s.air[i..i + 4].iter().cloned().fold(-200f32, f32::max);
        let pre = percentile(&s.air[i - b1..i - 1], 0.8);
        // a crash marks a beat (an off-beat burst of air that rings is an open hat)
        let ph = beats.beat_phase(f.t(i) + ONSET_LAG).1;
        let on_beat = ph <= 0.15 || ph >= 0.85;
        // ring: the *floor* of the air band (20th percentile, so later hats don't count) around +½ beat and +2 beats
        let ring_half = percentile(&s.air[i + hb - hb / 4..i + hb + hb / 4], 0.2);
        let ring_two = percentile(&s.air[i + b2 - hb / 2..i + b2 + hb / 2], 0.2);
        let floor_pre = percentile(&s.air[i - b1..i - 1], 0.2);
        let ring_one = percentile(&s.air[i + b1 - hb / 4..i + b1 + hb / 4], 0.2);
        if pk - pre >= 5.0 && ring_half >= pk - 12.0 && ring_half >= floor_pre + 10.0 && ring_one >= floor_pre + 6.0 && ring_one >= pk - 18.0 && ring_two <= ring_half - 3.0 && i > last + b1 && on_beat {
            // decay time: until 15 dB under the peak
            let mut e = i;
            while e < n && e < i + 8 * b1 && percentile(&s.air[e..(e + hb / 2).min(n)], 0.2) > pk - 18.0 {
                e += hb / 2;
            }
            out.push(Ev {
                t: f.t(i.saturating_sub(1)) + ONSET_LAG,
                dur: f.t(e.min(n - 1)) - f.t(i),
                kind: "crash",
                strength: smooth01(pk - (percentile(&s.air, 0.95) - 6.0), 0.0, 12.0).max(0.3),
                conf: (0.45 + 0.3 * smooth01(ring_half - floor_pre, 10.0, 22.0) + 0.25 * smooth01(pk - pre, 5.0, 14.0)).min(1.0),
                band: "air",
                pc: None,
                lead: None,
                tmpl: None,
                group: None,
            });
            last = i;
        }
    }
}

/// Snare rolls: a run of drum hits a 16th apart or closer (or accelerating to that), ≥ 8 hits,
/// denser than the bars before it, that stops. `snare_roll_end` marks the last hit; `lead` = the
/// roll's length. `drum_flux` = onset novelty of the drums (the drums stem's when prepared).
pub fn rolls(f: &Feat, s: &Series, drum_flux: &[f32], beats: &Beats<'_>, out: &mut Vec<Ev>) {
    let period = beats.period();
    let n = f.n;
    // a hit = the drum power rises ≥ 2.5 dB in a frame (and ≥ 0.3 × the track's big hits)
    let floor = (0.3 * percentile(drum_flux, 0.99)).max(2.5);
    let on = peaks(drum_flux, f.frames(0.035).max(1), floor);
    if on.len() < 16 {
        return;
    }
    let max_ioi = f.frames(0.29 * period); // a 16th + slack
    let mut i = 0;
    while i + 1 < on.len() {
        // a run of close onsets
        let mut j = i;
        while j + 1 < on.len() && on[j + 1] - on[j] <= max_ioi {
            j += 1;
        }
        // a kick that lands right after the roll is not its last hit: drop trailing hits whose
        // low-band rise is far above the roll's own
        let low_rise = |o: usize| s.low[(o + 2).min(n - 1)] - s.low[o.saturating_sub(2)];
        let run_end = j;
        if j > i + 4 {
            let mut lr: Vec<f32> = (i..j).map(|k| low_rise(on[k])).collect();
            lr.sort_by(|x, y| x.partial_cmp(y).unwrap());
            let med = lr[lr.len() / 2];
            while j > i + 4 && low_rise(on[j]) > med + 10.0 {
                j -= 1;
            }
        }
        let count = j - i + 1;
        let (a, b) = (on[i], on[j]);
        let len_beats = (b - a) as f64 / f.rate / period;
        if count >= 8 && (1.5..=17.0).contains(&len_beats) {
            // regular spacing (a roll is machine-even or evenly accelerating), not a busy drum fill
            let ioi: Vec<f32> = on[i..=j].windows(2).map(|w| (w[1] - w[0]) as f32).collect();
            let m = mean(&ioi);
            let dev = ioi.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>() / (ioi.len() - 1).max(1) as f32 / m.max(1e-6);
            // nothing this dense in the 4 beats before the run or the 2 beats after it
            let dens = |x: usize, y: usize| on.iter().filter(|&&o| o >= x && o < y).count() as f64 / ((y - x) as f64 / f.rate / period).max(1e-6);
            let d_run = count as f64 / len_beats.max(1e-6);
            let pre = dens(a.saturating_sub(f.frames(4.0 * period)), a.saturating_sub(1));
            let post = dens((b + max_ioi).min(n), (b + max_ioi + f.frames(2.0 * period)).min(n));
            // the hits are loud in the roll (not a ghost hat pattern)
            let lvl = on[i..=j].iter().map(|&o| drum_flux[o]).sum::<f32>() / count as f32;
            if std::env::var("ACC_DEBUG").is_ok() {
                eprintln!("roll? {:.3}-{:.3} n {count} beats {len_beats:.1} dev {dev:.2} d {d_run:.1} pre {pre:.1} post {post:.1} lvl {lvl:.1} floor {floor:.1}", f.t(a), f.t(b));
            }
            // a roll runs into a beat: its last hit, or one more step after it, is on the grid (a busy
            // hat pattern stops anywhere)
            let land = beats.beat_phase(f.t(b) + ONSET_LAG + m as f64 / f.rate).1;
            let last = beats.beat_phase(f.t(b) + ONSET_LAG).1;
            let lands = land <= 0.2 || land >= 0.8 || last <= 0.12 || last >= 0.88;
            // … and it is a build, not the groove with busy hats: the kick is out under its last two
            // beats (low end ≥ 8 dB under the track's loud level), or the music stops dead after it
            // (nothing as dense, and ≥ 6 dB quieter over the next beat)
            let tail = b.saturating_sub(f.frames(2.0 * period)).max(a);
            let kick_out = percentile(&s.low[tail..=b], 0.9) <= s.low95 - 8.0;
            let after = (b + max_ioi).min(n - 1);
            let after_end = (after + f.frames(period)).min(n);
            let stops = post <= 0.25 * d_run && after < after_end && mean(&s.tot[after..after_end]) <= mean(&s.tot[tail..=b]) - 6.0;
            if dev <= 0.45 && lands && post <= 0.6 * d_run && (kick_out || stops) {
                out.push(Ev {
                    t: f.t(b) + ONSET_LAG,
                    dur: 0.0,
                    kind: "snare_roll_end",
                    strength: smooth01(len_beats as f32, 1.5, 8.0).max(0.4),
                    conf: (0.45 + 0.3 * smooth01(0.45 - dev, 0.0, 0.35) + 0.25 * smooth01((d_run / post.max(0.5)) as f32, 1.6, 4.0)).min(1.0),
                    band: "mid",
                    pc: None,
                    lead: Some((b - a) as f64 / f.rate),
                    tmpl: None,
                    group: None,
                });
            }
        }
        i = run_end + 1;
    }
}

/// Drum onset novelty from the mix: the rise (dB) of the 200 Hz – 8 kHz power from one frame to
/// the next. (Total power, not per-band flux: steady noise — a riser, a crash tail — must not look
/// like a run of hits.)
pub fn drum_flux_from_mix(f: &Feat) -> Vec<f32> {
    let p: Vec<f32> = f.logb.iter().map(|l| l[7..23].iter().sum::<f32>()).collect();
    let peak = p.iter().cloned().fold(1e-12f32, f32::max);
    let fl = peak * 1e-5;
    let mut out = vec![0f32; f.n];
    for i in 1..f.n {
        out[i] = (10.0 * (p[i].max(fl) / p[i - 1].max(fl)).log10()).max(0.0);
    }
    out
}

/// Sub drops: the strongest partial under 200 Hz glides down by ≥ a fifth over 0.5–4 s
/// (a kick's own pitch sweep is over in < 0.1 s). `sub_drop` at the start of the glide.
pub fn sub_drops(f: &Feat, beats: &Beats<'_>, out: &mut Vec<Ev>) {
    let n = f.n;
    let p95 = percentile(&f.sub_pow, 0.95).max(1e-12);
    let thr = p95 * 0.03;
    let min_len = f.frames(0.50);
    let max_len = f.frames(4.0);
    let mut i = 1;
    let mut last_end = 0usize;
    while i < n {
        if f.sub_pow[i] < thr || f.sub_hz[i] <= 0.0 {
            i += 1;
            continue;
        }
        // follow a smooth downward track: each frame ≤ +0.6 % and ≥ −6 % of the previous one
        let a = i;
        let mut b = i;
        let mut flat = 0;
        while b + 1 < n && f.sub_pow[b + 1] >= thr && f.sub_hz[b + 1] > 0.0 {
            let r = f.sub_hz[b + 1] / f.sub_hz[b];
            if !(0.94..=1.006).contains(&r) {
                break;
            }
            // allow short plateaus (FFT bin steps), not long ones
            if r > 0.9985 {
                flat += 1;
                if flat > f.frames(0.12) {
                    break;
                }
            } else {
                flat = 0;
            }
            b += 1;
        }
        let b = b.saturating_sub(flat);
        let len = b.saturating_sub(a);
        if len >= min_len && len <= max_len && a > last_end {
            let (h0, h1) = (f.sub_hz[a], f.sub_hz[b]);
            let ratio = h0 / h1.max(1.0);
            // monotone enough: the track's mid-point sits between the ends
            let hm = f.sub_hz[(a + b) / 2];
            if ratio >= 1.5 && hm < h0 * 0.97 && hm > h1 * 1.03 && h0 <= 190.0 {
                let pw = mean(&f.sub_pow[a..=b]);
                out.push(Ev {
                    t: f.t(a),
                    dur: f.t(b) - f.t(a),
                    kind: "sub_drop",
                    strength: (0.3 + 0.7 * smooth01(to_db(pw) - to_db(p95), -15.0, 0.0)).min(1.0),
                    conf: (0.4 + 0.3 * smooth01(ratio, 1.5, 2.2) + 0.3 * smooth01(len as f32 / f.rate as f32, 0.5, 1.2)).min(1.0),
                    band: "sub",
                    pc: None,
                    lead: None,
                    tmpl: None,
                    group: None,
                });
                last_end = b;
            }
        }
        let _ = beats;
        i = b.max(i) + 1;
    }
}

/// Stutters (beat repeats): the same slice of the whole mix, a half / third / quarter / eighth of a
/// beat long and with its low end, repeated ≥ 4 times in a row where the bar before did not do
/// that. `stutter` at the first slice, `dur` = the stuttered stretch.
pub fn stutters(f: &Feat, s: &Series, beats: &Beats<'_>, out: &mut Vec<Ev>) {
    let n = f.n;
    let period = beats.period();
    if n < 200 {
        return;
    }
    // per-frame unit vectors of the third-octave spectrum in dB over a floor
    let lmax = f.logb.iter().flat_map(|l| l.iter().cloned()).fold(1e-12f32, f32::max);
    let fl = lmax * 1e-5;
    let vecs: Vec<[f32; 24]> = f
        .logb
        .iter()
        .map(|l| {
            let mut v = [0f32; 24];
            let mut nrm = 0f32;
            for j in 0..24 {
                v[j] = 10.0 * (l[j].max(fl) / fl).log10();
                nrm += v[j] * v[j];
            }
            let nrm = nrm.sqrt().max(1e-6);
            for x in v.iter_mut() {
                *x /= nrm;
            }
            v
        })
        .collect();
    let dist = |a: usize, b: usize| -> f32 {
        let (x, y) = (&vecs[a], &vecs[b]);
        let mut d = 0f32;
        for j in 0..24 {
            d += (x[j] - y[j]) * (x[j] - y[j]);
        }
        d
    };
    let mut found: Vec<(usize, usize, f32, f64)> = vec![]; // (start, end, score, slice beats)
    for &frac in &[0.5f64, 1.0 / 3.0, 0.25, 0.125] {
        let lag = (frac * period * f.rate).round() as usize;
        if lag < 4 {
            continue;
        }
        // self-distance at the lag, and at the beat (the groove's own period) for contrast
        let mut i = lag + 1;
        while i + lag < n {
            // a slice must repeat: mean distance to one lag back over a whole slice
            // (the lag is rarely a whole number of frames: take the nearest of lag−1, lag, lag+1 per frame)
            let slice_d = |at: usize| -> f32 {
                (0..lag).map(|k| dist(at + k, at + k - lag).min(dist(at + k, at + k + 1 - lag)).min(dist(at + k, at + k - lag - 1))).sum::<f32>() / lag as f32
            };
            if std::env::var("ACC_DEBUG").is_ok() && i % 5 == 0 {
                eprintln!("stut lag {lag} t {:.3} d {:.4}", f.t(i), slice_d(i));
            }
            if i + lag >= n || slice_d(i) > 0.02 {
                i += (lag / 4).max(1);
                continue;
            }
            // extend slice by slice
            let a = i - lag;
            let mut b = i + lag;
            while b + lag < n && slice_d(b) <= 0.03 {
                b += lag;
            }
            let reps = (b - a) / lag;
            // each slice has an attack (not a held note) and real level, with body under 2 kHz
            let lvl = mean_pow_db(&s.tot, a, b);
            let modulated = (0..reps).all(|r| {
                let (x, y) = (a + r * lag, a + (r + 1) * lag);
                let mx = s.tot[x..y].iter().cloned().fold(-200f32, f32::max);
                let mn = s.tot[x..y].iter().cloned().fold(200f32, f32::min);
                mx - mn >= 6.0
            });
            let body = mean_pow_db(&s.low, a, b).max(mean_pow_db(&s.mid, a, b)) >= mean_pow_db(&s.hi, a, b) - 3.0;
            let low_on = mean_pow_db(&s.low, a, b) >= s.low95 - 10.0;
            if reps >= 4 && modulated && body && low_on && lvl >= s.tot95 - 12.0 {
                // new: the stretch before the stutter does not repeat at this lag
                let pre_a = a.saturating_sub(4 * lag).max(lag + 1);
                let pre: f32 = if a > pre_a + lag { (pre_a..a).step_by(lag).map(slice_d).sum::<f32>() / ((a - pre_a) / lag).max(1) as f32 } else { 1.0 };
                if pre > 0.1 && (b - a) as f64 / f.rate <= 8.5 * period {
                    let score = reps as f32;
                    found.push((a, b, score, frac));
                }
            }
            i = b.max(i + 1);
        }
    }
    found.sort_by(|x, y| y.2.partial_cmp(&x.2).unwrap());
    let mut kept: Vec<(usize, usize, f32, f64)> = vec![];
    for c in found {
        if kept.iter().all(|k| c.1 <= k.0 || c.0 >= k.1) {
            kept.push(c);
        }
    }
    for (a, b, score, frac) in kept {
        out.push(Ev {
            t: f.t(a),
            dur: (b - a) as f64 / f.rate,
            kind: "stutter",
            strength: smooth01(score, 3.0, 12.0).max(0.4),
            conf: (0.45 + 0.4 * smooth01(score, 4.0, 10.0) + if frac <= 0.25 { 0.15 } else { 0.0 }).min(1.0),
            band: "mid",
            pc: None,
            lead: None,
            tmpl: None,
            group: None,
        });
    }
}
