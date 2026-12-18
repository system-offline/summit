//! Onset classes, melodic note onsets and dead-stop gaps (lighting building blocks 15, 18 and 20;
//! perform/LIGHTING_BLOCKS.md). Computed from the same STFT frames as `sections` (no extra FFT),
//! in one linear pass each: a few ms per track.
//!
//! - **hits** (Zoetrope Accents): onsets classified as `snare` (broadband, noisy transient whose
//!   mid/high rise beats the low band) or `stab` (harmonic mid/high onset with a short envelope).
//!   Kicks stay in `Analysis::kicks`.
//! - **rolls**: runs of ≥ 4 snare-class hits at ≥ 8th-note density.
//! - **notes** (Note Lights): onsets in harmonic, bass-light frames with a clear pitch class (the
//!   chroma bin that rose most).
//! - **gaps** (Freeze Frame): stretches ≥ ½ beat where the level falls > 20 dB under the level of
//!   the previous 2 bars and then comes back, never in the track's head or tail silence.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HitKind {
    Snare,
    Stab,
}

/// A classified non-kick onset (seconds).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub t: f64,
    pub kind: HitKind,
    /// 0..1 within the track.
    pub strength: f32,
}

/// A drum roll: ≥ 4 snare hits, each ≤ ~½ beat after the previous one.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Roll {
    pub start: f64,
    pub end: f64,
    pub count: u32,
}

/// A melodic onset: pitch class 0 = C … 11 = B, strength 0..1.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct NoteOnset {
    pub t: f64,
    pub pc: u8,
    pub s: f32,
}

/// A dead stop mid-track (seconds), `depth_db` below the preceding level.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    pub start: f64,
    pub end: f64,
    pub depth_db: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Events {
    pub hits: Vec<Hit>,
    pub rolls: Vec<Roll>,
    pub notes: Vec<NoteOnset>,
    pub gaps: Vec<Gap>,
}

/// Frame features handed over by `sections` (one entry per STFT hop).
pub struct FrameInput<'a> {
    /// Frames per second.
    pub rate: f64,
    /// Seconds to add to `frame / rate` to get the attack time of an onset found at that frame.
    pub lag: f64,
    pub low: &'a [f32],
    pub mid: &'a [f32],
    pub high: &'a [f32],
    pub total: &'a [f32],
    pub bands: &'a [[f32; 24]],
    pub chroma: &'a [[f32; 12]],
}

fn db(p: f32) -> f32 {
    10.0 * (p + 1e-10).log10()
}

/// Peak picking on an envelope: local maxima (±2 frames) above `floor` × max and `k` × the
/// local mean (±0.5 s), at least `gap_s` apart.
fn peaks(env: &[f32], rate: f64, floor: f32, k: f32, gap_s: f64) -> Vec<usize> {
    let n = env.len();
    let mx = env.iter().cloned().fold(0f32, f32::max).max(1e-9);
    let w = (rate * 0.5) as usize;
    let mut pre = vec![0f64; n + 1];
    for i in 0..n {
        pre[i + 1] = pre[i] + env[i] as f64;
    }
    let gap = (gap_s * rate).ceil() as usize;
    let mut out: Vec<usize> = Vec::new();
    for i in 2..n.saturating_sub(2) {
        let v = env[i];
        if v < floor * mx || v < env[i - 1] || v < env[i - 2] || v <= env[i + 1] || v < env[i + 2] {
            continue;
        }
        let a = i.saturating_sub(w);
        let b = (i + w + 1).min(n);
        let mean = ((pre[b] - pre[a]) / (b - a) as f64) as f32;
        if v < k * mean {
            continue;
        }
        if let Some(&l) = out.last() {
            if i - l < gap {
                continue;
            }
        }
        out.push(i);
    }
    out
}

/// Spectral flatness of bands `a..b` (geometric / arithmetic mean): 1 = noise, → 0 = tonal.
fn flatness(bands: &[f32; 24], a: usize, b: usize) -> f32 {
    // log-spaced bands (40 Hz .. 10 kHz): divide by the band width so white noise reads flat
    let r = (10000f32 / 40.0).ln() / 24.0;
    let n = (b - a) as f32;
    let mut lg = 0f32;
    let mut ar = 0f32;
    for (k, &x) in bands[a..b].iter().enumerate() {
        let x = x / ((a + k) as f32 * r).exp();
        lg += (x + 1e-20).ln();
        ar += x;
    }
    let g = (lg / n).exp();
    (g / (ar / n + 1e-20)).clamp(0.0, 1.0)
}

/// Run all three detectors. `beats` / `period` from the refined grid (seconds).
pub fn detect(fr: &FrameInput, beats: &[f64], period: f64) -> Events {
    let n = fr.low.len().min(fr.mid.len()).min(fr.high.len()).min(fr.total.len()).min(fr.bands.len()).min(fr.chroma.len());
    let mut ev = Events::default();
    if n < 16 || !(period > 0.0) {
        return ev;
    }
    let rate = fr.rate;
    let t_of = |f: usize| f as f64 / rate + fr.lag;
    let (ld, md, hd, td): (Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>) =
        ((0..n).map(|f| db(fr.low[f])).collect(), (0..n).map(|f| db(fr.mid[f])).collect(), (0..n).map(|f| db(fr.high[f])).collect(), (0..n).map(|f| db(fr.total[f])).collect());
    // audible range: frames within 45 dB of the loudest
    let top = {
        let mut v: Vec<f32> = td.iter().step_by(4).cloned().collect();
        v.sort_by(|a, b| a.total_cmp(b));
        v.get(v.len() * 98 / 100).cloned().unwrap_or(-20.0)
    };
    let audible = |f: usize| td[f] > top - 45.0;
    // rises are measured above a floor 60 dB under the loudest frames (silence → sound isn't +100 dB)
    let floor = top - 60.0;
    let (ld, md, hd): (Vec<f32>, Vec<f32>, Vec<f32>) =
        (ld.iter().map(|v| v.max(floor)).collect(), md.iter().map(|v| v.max(floor)).collect(), hd.iter().map(|v| v.max(floor)).collect());
    let rise = |v: &[f32], f: usize| -> f32 {
        let prev = v[f.saturating_sub(1)].max(v[f.saturating_sub(2)]);
        (v[f] - prev).max(0.0)
    };

    // ---- hits: mid/high rise envelope ----
    let env: Vec<f32> = (0..n).map(|f| if audible(f) { rise(&md, f) + rise(&hd, f) } else { 0.0 }).collect();
    let cand = peaks(&env, rate, 0.12, 1.6, 0.06);
    let env_max = cand.iter().map(|&f| env[f]).fold(0f32, f32::max).max(1e-6);
    for &f in &cand {
        let (rl, rm, rh) = (rise(&ld, f), rise(&md, f), rise(&hd, f));
        let fl = flatness(&fr.bands[f], 8, 24);
        let ch = &fr.chroma[f.min(n - 1)];
        let csum: f32 = ch.iter().sum::<f32>() + 1e-9;
        let peaky = ch.iter().cloned().fold(0f32, f32::max) / csum;
        // envelope: mid level ~140 ms later relative to the peak frame
        let later = (f + (0.14 * rate).round() as usize).min(n - 1);
        let short = md[later] < md[f] - 5.0;
        let strength = env[f] / env_max;
        let _ = rl;
        if rh > 4.0 && rh > 0.6 * rm && fl > 0.3 {
            ev.hits.push(Hit { t: t_of(f), kind: HitKind::Snare, strength });
        } else if rm > 6.0 && peaky > 0.16 && fl < 0.25 && short && rl < 0.5 * rm && strength > 0.2 {
            ev.hits.push(Hit { t: t_of(f), kind: HitKind::Stab, strength });
        }
    }
    // ---- rolls ----
    {
        let snares: Vec<f64> = ev.hits.iter().filter(|h| h.kind == HitKind::Snare).map(|h| h.t).collect();
        let max_gap = 0.55 * period;
        let mut i = 0;
        while i < snares.len() {
            let mut j = i;
            while j + 1 < snares.len() && snares[j + 1] - snares[j] <= max_gap {
                j += 1;
            }
            if j - i + 1 >= 4 {
                ev.rolls.push(Roll { start: snares[i], end: snares[j], count: (j - i + 1) as u32 });
            }
            i = j + 1;
        }
    }

    // ---- notes: harmonic, bass-light onsets with a clear pitch class ----
    {
        // tonal onset envelope: positive chroma change, weighted by mid-band rise
        let mut tenv = vec![0f32; n];
        for f in 2..n {
            if !audible(f) {
                continue;
            }
            let (a, b) = (&fr.chroma[f - 2], &fr.chroma[f]);
            let sa: f32 = a.iter().sum::<f32>() + 1e-9;
            let sb: f32 = b.iter().sum::<f32>() + 1e-9;
            let mut d = 0f32;
            for k in 0..12 {
                d += (b[k] / sb - a[k] / sa).max(0.0);
            }
            tenv[f] = d * (1.0 + 0.2 * rise(&md, f));
        }
        for f in peaks(&tenv, rate, 0.15, 1.5, 0.09) {
            let g = (f + 1).min(n - 1);
            let fl = flatness(&fr.bands[g], 6, 22);
            let ch = &fr.chroma[g];
            let sum: f32 = ch.iter().sum::<f32>() + 1e-9;
            let prev = &fr.chroma[f.saturating_sub(3)];
            let psum: f32 = prev.iter().sum::<f32>() + 1e-9;
            let (mut best, mut bv) = (0usize, f32::MIN);
            for k in 0..12 {
                let v = ch[k] / sum - 0.5 * prev[k] / psum;
                if v > bv {
                    bv = v;
                    best = k;
                }
            }
            let clarity = ch[best] / sum;
            // bass-light: the low band well under the mid band
            let bass_light = ld[g] < md[g] - 3.0;
            if fl < 0.3 && clarity > 0.2 && bass_light {
                ev.notes.push(NoteOnset { t: t_of(f), pc: best as u8, s: (tenv[f] / 1.5).clamp(0.05, 1.0) });
            }
        }
    }

    // ---- gaps: dead stops ----
    {
        let first = (0..n).find(|&f| audible(f)).unwrap_or(n);
        let last = (0..n).rev().find(|&f| audible(f)).unwrap_or(0);
        // reference: mean power of the previous 8 beats (per beat, from the frames)
        let nb = beats.len();
        let mut beat_db = vec![-100f32; nb];
        for i in 0..nb {
            let a = ((beats[i] - fr.lag) * rate).max(0.0) as usize;
            let b = (((beats[i] + period - fr.lag) * rate).max(0.0) as usize).min(n);
            if b > a {
                beat_db[i] = db(fr.total[a..b].iter().sum::<f32>() / (b - a) as f32);
            }
        }
        let ref_at = |t: f64| -> f32 {
            let bi = ((t - beats.first().copied().unwrap_or(0.0)) / period).floor() as i64;
            let a = (bi - 8).max(0) as usize;
            let b = (bi.max(0) as usize).min(nb);
            if b <= a {
                return -100.0;
            }
            // the louder half of those beats (a gap earlier in the window doesn't lower the bar)
            let mut v: Vec<f32> = beat_db[a..b].to_vec();
            v.sort_by(|x, y| y.total_cmp(x));
            let k = v.len().div_ceil(2);
            v[..k].iter().sum::<f32>() / k as f32
        };
        let min_len = ((0.5 * period - 0.03) * rate).max(2.0) as usize;
        let head = first + (2.0 * 4.0 * period * rate) as usize; // not in the first 2 bars of music
        let mut f = head;
        while f < last {
            let r = ref_at(t_of(f));
            if r < -60.0 || td[f] > r - 20.0 {
                f += 1;
                continue;
            }
            let s = f;
            while f < last && td[f] < r - 20.0 {
                f += 1;
            }
            let len = f - s;
            // returns: within 0.3 s the level is back within 10 dB
            let back = (f..(f + (0.3 * rate) as usize).min(n)).any(|g| td[g] > r - 10.0);
            // out of pattern: the same span one bar (or two) earlier was not quiet, so sparse
            // rhythms (a hat per beat, stabs) aren't stops
            let bar = (4.0 * period * rate) as usize;
            let was_loud = |k: usize| -> bool {
                if s < k * bar {
                    return false;
                }
                let (a, b) = (s - k * bar, f - k * bar);
                // at most a quarter of those frames were quiet
                td[a..b].iter().filter(|&&v| v < r - 20.0).count() * 4 <= b - a
            };
            // and the music resumes at its level: the bar after the stop is about as loud as before
            let resumes = {
                let b = (f + bar).min(n);
                b > f && db(fr.total[f..b].iter().sum::<f32>() / (b - f) as f32) > r - 6.0
            };
            if len >= min_len && back && f < last && was_loud(1) && was_loud(2) && resumes {
                let depth = r - td[s..f].iter().cloned().fold(f32::MIN, f32::max);
                ev.gaps.push(Gap { start: t_of(s), end: t_of(f), depth_db: depth });
            }
        }
    }
    ev
}

/// 128 BPM test track: 8 bars of kick + snare on 2/4 (with a 4-beat snare roll at the end),
/// then a 2-beat dead stop, 8 more bars of kick+snare, then 8 bars of sparse sine notes (no
/// kick) climbing C D E G A, then 4 bars of kick.
#[doc(hidden)]
pub fn events_test_track() -> (Vec<f32>, f64, f64, Vec<f64>, Vec<(f64, u8)>) {
    const SR: u32 = 22050;
    let bpm = 128.0;
    let p = 60.0 / bpm;
    let off = 0.5;
    let total_beats = 4 * (8 + 8 + 8 + 4) + 2;
    let n = ((off + total_beats as f64 * p + 1.0) * SR as f64) as usize;
    let mut x = vec![0f32; n];
    let mut rng = 777u32;
    let mut noise = || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        (rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    };
    let add = |t0: f64, len: f64, f: &mut dyn FnMut(f64) -> f32, x: &mut Vec<f32>| {
        let a = (t0 * SR as f64) as usize;
        let b = (((t0 + len) * SR as f64) as usize).min(x.len());
        for i in a..b {
            x[i] += f((i - a) as f64 / SR as f64);
        }
    };
    let kick = |t: f64| (0.8 * (2.0 * std::f64::consts::PI * (50.0 + 90.0 * (-t * 30.0).exp()) * t).sin() * (-t * 14.0).exp()) as f32;
    let mut snares = vec![];
    let mut notes = vec![];
    let gap_beat = 32usize; // beats 32, 33 silent
    let mut beat_t = |b: usize| off + b as f64 * p + if b >= gap_beat { 2.0 * p } else { 0.0 };
    // groove A (beats 0..32) and B (34..66 in time = beat index 32..64 shifted)
    for b in 0..64usize {
        let t = beat_t(b);
        add(t, 0.3, &mut |s| kick(s), &mut x);
        // sustained bass under the groove (stops in the dead stop with everything else)
        add(t, p, &mut |s| (0.15 * (2.0 * std::f64::consts::PI * 55.0 * s).sin()) as f32, &mut x);
        let in_roll = (28..32).contains(&b);
        if b % 2 == 1 || in_roll {
            let subs = if in_roll { 2 } else { 1 };
            for k in 0..subs {
                let ts = t + k as f64 * p / 2.0;
                let mut nz = |s: f64| 0.5 * noise() * (-s as f32 * 25.0).exp();
                add(ts, 0.2, &mut nz, &mut x);
                snares.push(ts);
            }
        }
    }
    // notes section: beats 64..96, one note every 2 beats, no kick
    let pcs = [(261.63, 0u8), (293.66, 2), (329.63, 4), (392.0, 7), (440.0, 9)];
    for (i, b) in (64..96usize).step_by(2).enumerate() {
        let (hz, pc) = pcs[i % pcs.len()];
        let t = beat_t(b);
        add(t, 0.6, &mut |s| (0.35 * (2.0 * std::f64::consts::PI * hz * s).sin() * (-s * 5.0).exp()) as f32, &mut x);
        notes.push((t, pc));
    }
    for b in 96..112usize {
        add(beat_t(b), 0.3, &mut |s| kick(s), &mut x);
    }
    let mut st = vec![0f32; n * 2];
    for i in 0..n {
        st[2 * i] = x[i];
        st[2 * i + 1] = x[i];
    }
    let _ = &mut beat_t;
    (st, bpm, off, snares, notes)
}

#[cfg(test)]
mod tests {
    use crate::sections::analyse_pcm;

    const SR: u32 = 22050;

    #[test]
    fn snares_rolls_notes_and_gaps() {
        let (pcm, bpm, off, snares, notes) = super::events_test_track();
        let a = analyse_pcm(&pcm, SR, bpm, off);
        let p = 60.0 / bpm;
        // snares: most found, as snare class
        let found = snares.iter().filter(|&&t| a.hits.iter().any(|h| h.kind == super::HitKind::Snare && (h.t - t).abs() < 0.05)).count();
        assert!(found as f64 >= 0.8 * snares.len() as f64, "snares {found}/{} hits {:?}", snares.len(), &a.hits[..a.hits.len().min(10)]);
        // kicks aren't snares: no snare hit on an even (kick-only) beat of groove A
        let false_snares = a.hits.iter().filter(|h| h.kind == super::HitKind::Snare && h.t < off + 27.0 * p && {
            let b = (h.t - off) / p;
            (b - b.round()).abs() < 0.1 && (b.round() as i64) % 2 == 0
        }).count();
        assert!(false_snares <= 1, "kicks classified as snares: {false_snares}");
        // the roll at beats 28..32
        let roll_t = off + 28.0 * p;
        assert!(a.rolls.iter().any(|r| (r.start - roll_t).abs() < 0.3 && r.count >= 4), "rolls {:?}", a.rolls);
        // the dead stop at beats 32..34
        let gap_t = off + 32.0 * p;
        assert!(a.gaps.iter().any(|g| (g.start - gap_t).abs() < 0.6 && g.end - g.start > 0.5 * p), "gaps {:?}", a.gaps);
        assert!(a.gaps.len() <= 2, "spurious gaps {:?}", a.gaps);
        // notes: most found with the right pitch class
        let right = notes.iter().filter(|&&(t, pc)| a.notes.iter().any(|n| (n.t - t).abs() < 0.08 && n.pc == pc)).count();
        assert!(right as f64 >= 0.7 * notes.len() as f64, "notes {right}/{} got {:?}", notes.len(), a.notes);
        // notes only in the melodic part (not on drums)
        let stray = a.notes.iter().filter(|n| n.t < off + 66.0 * p - 0.1).count();
        assert!(stray <= 4, "notes on drums: {stray}");
    }

    #[test]
    fn synth_track_has_no_gaps() {
        let (pcm, bpm, off) = crate::sections::synth_track(SR);
        let a = analyse_pcm(&pcm, SR, bpm, off);
        assert!(a.gaps.is_empty(), "{:?}", a.gaps);
    }

    /// Cost of `detect` on a 6-minute track's frames (noise; ~43 frames/s): `cargo test -p summit_analysis --release events_cost -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn events_cost() {
        let rate = 22050.0 / 512.0;
        let n = (360.0 * rate) as usize;
        let mut x = 12345u32;
        let mut r = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x % 1000) as f32 / 1000.0
        };
        let (low, mid, high, total): (Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>) =
            ((0..n).map(|_| -40.0 + 30.0 * r()).collect(), (0..n).map(|_| -40.0 + 30.0 * r()).collect(), (0..n).map(|_| -40.0 + 30.0 * r()).collect(), (0..n).map(|_| -30.0 + 20.0 * r()).collect());
        let bands: Vec<[f32; 24]> = (0..n).map(|_| std::array::from_fn(|_| r())).collect();
        let chroma: Vec<[f32; 12]> = (0..n).map(|_| std::array::from_fn(|_| r())).collect();
        let period = 60.0 / 124.0;
        let beats: Vec<f64> = (0..(360.0 / period) as usize).map(|k| 0.1 + k as f64 * period).collect();
        let fr = super::FrameInput { rate, lag: 0.02, low: &low, mid: &mid, high: &high, total: &total, bands: &bands, chroma: &chroma };
        let t = std::time::Instant::now();
        let ev = super::detect(&fr, &beats, period);
        eprintln!("events::detect on {n} frames: {:.2} ms ({} hits, {} notes, {} gaps)", t.elapsed().as_secs_f64() * 1e3, ev.hits.len(), ev.notes.len(), ev.gaps.len());
    }
}
