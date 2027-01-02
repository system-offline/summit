//! The master's look-ahead true-peak limiter (and the headphone cue's), and automatic gain.
//!
//! The published method (ITU-R BS.1770 true peak; G. Luff, "Designing a straightforward limiter",
//! 2022), written for this engine: the 4x oversampled peak of both channels asks for a gain; the
//! lowest request over the look-ahead is held, released, then averaged over the look-ahead, so the
//! gain glides down and arrives exactly with the peak. The audio is delayed to match.
//!
//! Release follows the programme: a lone peak is let go in ~60 ms; under sustained limiting a slow
//! average of the reduction takes over, so the level settles instead of breathing with every kick.
//! What counts as sustained is how much of the last ~20 ms asked for reduction (`dense`): a click or a
//! snare's first millisecond asks for a few percent of that time and never reaches the slow average;
//! a bass note or a kick's body asks for a third of it or more and is held as before. Before, every
//! peak fed the slow average, so short peaks on each beat (a dynamic record pushed up, a key-locked
//! master) kept the whole mix 1 to 4 dB down for seconds.
//! The method is the textbook two-time-constant ("automatic") release of analogue bus compressors, as
//! described in Giannoulis, Massberg and Reiss, "Digital dynamic range compressor design", JAES 2012,
//! with the slow stage fed by the duty cycle of the detector; nothing here is taken from a patent.
//!
//! Limit of the method: full-band white noise driven 12 dB over reaches -0.21 dBTP (measured), 0.8 dB past
//! the ceiling, as a 4x detector reads the very top octave low. Never full scale: the last clamp still
//! holds every sample. Music, 6 dB over, stays under -1.1 dBTP.
//!
//! Below the ceiling the output is the input, bit for bit, `delay()` frames later. Real-time safe:
//! everything preallocated, no locks, constant work per frame.

use crate::core::MAX_BLOCK;
use crate::simd::V4;

/// Peaks stay under this (dBTP); the detector aims `MARGIN_DB` lower for what 4x sampling misses.
pub const CEILING_DB: f32 = -1.0;
const MARGIN_DB: f32 = 0.2;
/// Gain glide before a peak.
const ATTACK_S: f64 = 0.0015;
const FAST_S: f64 = 0.06;
const MEDIUM_S: f64 = 0.4;
const SLOW_S: f64 = 2.0;
const HOLD_S: f64 = 3.0;
/// The share of the last `DENSE_S` that asked for reduction: under `DENSE_LO` a peak is let go fast and
/// leaves nothing behind, over `DENSE_HI` it is held as sustained (measured: a 1.5 ms click 0.07, a kick's
/// 55 Hz body 0.3 and more, a bass note 2 dB over 0.4).
const DENSE_S: f64 = 0.02;
const DENSE_LO: f32 = 0.03;
const DENSE_HI: f32 = 0.12;
/// Detector: 4x, `TAPS`-tap windowed sinc per phase, looking at the gap `TAPS / 2` samples back.
const TAPS: usize = 32;
/// Frames the gain rests at its lowest on either side of the peak.
const REST: usize = 4;

pub struct Limiter {
    pub on: bool,
    ceiling: f32,
    delay: usize,
    window: usize,
    /// Audio: `delay` frames of history, then the block.
    audio: Vec<f32>,
    /// Detector input per channel: `TAPS - 1` samples of history, then the block.
    det: [Vec<f32>; 2],
    kernel: [[f32; TAPS]; 3],
    /// The most the oversampled signal can exceed the samples by.
    worst: f32,
    peak: Vec<f32>,
    /// Held minimum: a queue of (frame, reduction), decreasing.
    q: Vec<(u64, f32)>,
    q_head: usize,
    q_len: usize,
    now: u64,
    fast: f32,
    medium: f32,
    slow: f32,
    top: f32,
    k: [f32; 4],
    /// How much of the last `DENSE_S` asked for reduction (0..1).
    dense: f32,
    k_dense: f32,
    boxes: [BoxAvg; 2],
    /// Frames since anything was asked of the limiter; idle once the averages have run out.
    calm: usize,
    idle: bool,
    silent: bool,
}

struct BoxAvg {
    v: Vec<f32>,
    i: usize,
    sum: f64,
}

impl BoxAvg {
    fn new(n: usize) -> BoxAvg {
        BoxAvg { v: vec![0.0; n], i: 0, sum: 0.0 }
    }
    #[inline(always)]
    fn tick(&mut self, x: f32) -> f32 {
        self.sum += x as f64 - self.v[self.i] as f64;
        self.v[self.i] = x;
        self.i += 1;
        if self.i == self.v.len() {
            self.i = 0;
        }
        (self.sum / self.v.len() as f64) as f32
    }
    fn clear(&mut self) {
        self.v.fill(0.0);
        self.sum = 0.0;
    }
}

fn db(x: f32) -> f32 {
    10f32.powf(x / 20.0)
}

impl Limiter {
    pub fn new(sr: u32) -> Limiter {
        let b = ((ATTACK_S * sr as f64 / 2.0).round() as usize).max(8);
        let delay = 2 * b + TAPS / 2 - 1 + REST;
        let window = delay - (TAPS / 2 - 1) + REST;
        let mut kernel = [[0f32; TAPS]; 3];
        for (p, row) in kernel.iter_mut().enumerate() {
            let at = (TAPS / 2 - 1) as f64 + (p + 1) as f64 / 4.0;
            let mut sum = 0.0;
            for (j, h) in row.iter_mut().enumerate() {
                let x = j as f64 - at;
                let s = (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x);
                let w = (std::f64::consts::PI * x / (TAPS + 1) as f64).cos(); // (gentle: flat to the top of the band)
                *h = (s * w) as f32;
                sum += s * w;
            }
            row.iter_mut().for_each(|h| *h /= sum as f32);
        }
        let worst = kernel.iter().map(|r| r.iter().map(|h| h.abs()).sum::<f32>()).fold(1.0, f32::max);
        let k = |s: f64| (-1.0 / (s * sr as f64)).exp() as f32;
        Limiter {
            on: true,
            ceiling: db(CEILING_DB - MARGIN_DB),
            delay,
            window,
            audio: vec![0.0; 2 * (delay + MAX_BLOCK)],
            det: std::array::from_fn(|_| vec![0.0; TAPS - 1 + MAX_BLOCK]),
            kernel,
            worst,
            peak: vec![0.0; MAX_BLOCK],
            q: vec![(0, 0.0); window + 1],
            q_head: 0,
            q_len: 0,
            now: 0,
            fast: 0.0,
            medium: 0.0,
            slow: 0.0,
            top: 0.0,
            k: [k(FAST_S), k(MEDIUM_S), k(SLOW_S), k(HOLD_S)],
            dense: 0.0,
            k_dense: k(DENSE_S),
            boxes: [BoxAvg::new(b), BoxAvg::new(b)],
            calm: 0,
            idle: true,
            silent: true,
        }
    }

    /// Frames the audio comes out later than it went in (whether limiting, idle or off).
    pub fn delay(&self) -> usize {
        self.delay
    }

    /// Forget everything (the output was silent or rerouted).
    pub fn reset(&mut self) {
        self.audio.fill(0.0);
        self.det.iter_mut().for_each(|d| d.fill(0.0));
        self.rest();
        self.silent = true;
    }

    fn rest(&mut self) {
        (self.fast, self.medium, self.slow, self.top, self.dense) = (0.0, 0.0, 0.0, 0.0, 0.0);
        self.boxes.iter_mut().for_each(|b| b.clear());
        self.q_len = 0;
        self.calm = 0;
        self.idle = true;
    }

    /// Limit `x` (interleaved stereo, at most `MAX_BLOCK` frames) in place, `delay()` frames later.
    /// Returns the lowest gain applied (1 = untouched).
    pub fn process(&mut self, x: &mut [f32]) -> f32 {
        let n = (x.len() / 2).min(MAX_BLOCK);
        let max = crate::simd::peak(&x[..2 * n]);
        if max == 0.0 && self.silent && self.idle {
            return 1.0; // (Not before it has let go: held through the silence, its gain sat on the next track's start.)
        }
        for c in 0..2 {
            for (y, f) in self.det[c][TAPS - 1..].iter_mut().zip(x[..2 * n].chunks_exact(2)) {
                *y = f[c];
            }
        }
        let d = 2 * self.delay;
        self.audio[d..d + 2 * n].copy_from_slice(&x[..2 * n]);
        x[..2 * n].copy_from_slice(&self.audio[..2 * n]);
        self.audio.copy_within(2 * n..2 * n + d, 0);

        // Nothing near the ceiling, in the history either: no need to look between the samples.
        let near = self.det.iter().fold(0f32, |m, v| m.max(crate::simd::peak(&v[..TAPS - 1 + n])));
        let asks = self.on && near * self.worst > self.ceiling;
        self.silent = max == 0.0 && self.audio[..d].iter().all(|v| *v == 0.0);
        let mut low = 1f32;
        if asks {
            self.peaks(n);
        }
        if asks && self.peak[..n].iter().any(|&p| p > self.ceiling) {
            self.idle = false;
        }
        if !self.idle {
            for i in 0..n {
                let want = if asks && self.peak[i] > self.ceiling { 1.0 - self.ceiling / self.peak[i] } else { 0.0 };
                if want > 0.0 {
                    // (the gain may have come to rest earlier in this very block)
                    self.idle = false;
                }
                let g = 1.0 - self.reduction(want);
                low = low.min(g);
                x[2 * i] *= g;
                x[2 * i + 1] *= g;
            }
        }
        for c in 0..2 {
            self.det[c].copy_within(n..n + TAPS - 1, 0);
        }
        low
    }

    /// `peak[i]`: the highest of both channels between samples `TAPS / 2` and `TAPS / 2 - 1` back.
    fn peaks(&mut self, n: usize) {
        for i in 0..n {
            let mut m = 0f32;
            for c in 0..2 {
                m = m.max(self.det[c][i + TAPS / 2 - 1].abs()).max(self.det[c][i + TAPS / 2].abs());
            }
            self.peak[i] = m;
        }
        for c in 0..2 {
            let det = &self.det[c][..n + TAPS - 1];
            for row in &self.kernel {
                // [perf] Eight frames at a time, all taps in registers.
                let mut i = 0;
                while i + 8 <= n {
                    let Some(x): Option<&[f32; TAPS + 7]> = det[i..].first_chunk() else { break };
                    let mut y = [V4::splat(0.0); 2];
                    for (j, h) in row.iter().enumerate() {
                        let h = V4::splat(*h);
                        y[0] = y[0] + h * V4::load(&x[j..]);
                        y[1] = y[1] + h * V4::load(&x[j + 4..]);
                    }
                    let p = &mut self.peak[i..i + 8];
                    V4::load(p).max(y[0].abs()).store(p);
                    let p = &mut p[4..];
                    V4::load(p).max(y[1].abs()).store(p);
                    i += 8;
                }
                for i in i..n {
                    let y = row.iter().zip(&det[i..]).fold(0f32, |y, (h, x)| y + h * x);
                    self.peak[i] = self.peak[i].max(y.abs());
                }
            }
        }
    }

    #[inline]
    fn reduction(&mut self, want: f32) -> f32 {
        let cap = self.q.len();
        // Held: the largest reduction asked for in the last `window` frames.
        while self.q_len > 0 && self.q[(self.q_head + self.q_len - 1) % cap].1 <= want {
            self.q_len -= 1;
        }
        if want > 0.0 {
            self.q[(self.q_head + self.q_len) % cap] = (self.now, want);
            self.q_len += 1;
        }
        while self.q_len > 0 && self.q[self.q_head].0 + self.window as u64 <= self.now {
            self.q_head = (self.q_head + 1) % cap;
            self.q_len -= 1;
        }
        self.now += 1;
        let held = if self.q_len > 0 { self.q[self.q_head].1 } else { 0.0 };
        self.fast = held.max(self.fast * self.k[0]);
        let asked = if want > 0.0 { 1.0 } else { 0.0 };
        self.dense = asked + (self.dense - asked) * self.k_dense;
        // Only what keeps asking reaches the slow stages.
        let w = ((self.dense - DENSE_LO) / (DENSE_HI - DENSE_LO)).clamp(0.0, 1.0);
        let body = self.fast * w;
        self.medium = body.max(self.medium * self.k[1]);
        self.slow = self.medium + (self.slow - self.medium) * self.k[2];
        self.top = body.max(self.top * self.k[3]);
        let r = self.fast.max((1.5 * self.slow).min(self.top));
        let r = if r < 1e-5 && held == 0.0 { 0.0 } else { r };
        if r == 0.0 {
            self.calm += 1;
            if self.calm > 2 * self.window {
                self.rest();
                return 0.0;
            }
        } else {
            self.calm = 0;
        }
        let y = self.boxes[0].tick(r);
        self.boxes[1].tick(y)
    }
}

/// Loudness every track is brought to at load. The middle of this library's dance music is around
/// -8.5 LUFS with its peaks 9 to 10 dB higher: two such tracks at -11 stay near the ceiling with the
/// master at its default, so the limiter rarely has work.
pub const TARGET_LUFS: f64 = -11.0;
const MAX_CUT_DB: f64 = 12.0;
const MAX_BOOST_DB: f64 = 6.0;

/// How far a boost may push a track's own peaks past the ceiling, for the limiter to take (dB).
///
/// A track needs this only when its peaks stand more than 10 dB over its loudness (records from before
/// the loudness war, live and acoustic music): few, short peaks, which the limiter lets go of quickly.
/// Measured on nine such tracks (peak 12 to 16 dB over loudness; fidelity/sound_audit.py `boost`): 4 dB
/// over gives 1.7 to 3.5 dB of real loudness (the more dynamic the track, the more), the limiter rests
/// 0.2 to 2.3 dB down, moves 1.0 to 1.8 dB with the music, and what it adds stays 38 to 44 dB under the
/// music. Past 4 dB the limiter takes most of it back (6 dB over: +0.2 to +0.6 dB more, added sound
/// up to 35 dB under), so that is the cap.
pub const BOOST_OVER_DB: f64 = 4.0;

fn boost_parts(lufs: Option<f64>, true_peak_db: Option<f64>) -> (f64, f64) {
    let Some(l) = lufs.filter(|l| l.is_finite() && (-50.0..=6.0).contains(l)) else { return (0.0, 0.0) };
    let want = (TARGET_LUFS - l).clamp(-MAX_CUT_DB, MAX_BOOST_DB);
    // No boost at all when the peak isn't known.
    let Some(p) = true_peak_db.filter(|p| p.is_finite()) else { return (want.min(0.0), 0.0) };
    let room = (CEILING_DB as f64 - p).max(0.0);
    let safe = want.min(room);
    (safe, (want - safe).clamp(0.0, BOOST_OVER_DB))
}

/// Gain (dB) for a track of this loudness and true peak, with nothing behind it to catch peaks: never
/// boosted past the ceiling, 0 when the loudness isn't known, and no boost when the peak isn't.
pub fn auto_gain_db(lufs: Option<f64>, true_peak_db: Option<f64>) -> f64 {
    boost_parts(lufs, true_peak_db).0
}

/// The boost on top of `auto_gain_db` that a dynamic track gets when the master limiter is in the path
/// and on (dB, 0..`BOOST_OVER_DB`): its peaks go that far over the ceiling and the limiter takes them.
pub fn auto_gain_over_db(lufs: Option<f64>, true_peak_db: Option<f64>) -> f64 {
    boost_parts(lufs, true_peak_db).1
}
