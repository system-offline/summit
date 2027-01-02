//! Small real-time DSP pieces: smoothing, state-variable filters, gain curves.

use std::f32::consts::{FRAC_PI_2, PI};

use crate::command::{CrossfaderCurve, FaderCurve};
use crate::simd::V4;

/// One-pole parameter smoother (~10 ms), per sample. No zipper noise.
#[derive(Clone, Copy, Debug)]
pub struct Smooth {
    pub value: f32,
    pub target: f32,
    coef: f32,
}

impl Smooth {
    pub fn new(v: f32, sample_rate: f32, ms: f32) -> Self {
        let coef = 1.0 - (-1.0 / (ms * 0.001 * sample_rate)).exp();
        Smooth { value: v, target: v, coef }
    }
    #[inline]
    pub fn set_time(&mut self, sample_rate: f32, ms: f32) {
        self.coef = 1.0 - (-1.0 / (ms * 0.001 * sample_rate)).exp();
    }
    #[inline]
    pub fn set(&mut self, t: f32) {
        self.target = t;
    }
    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f32 {
        let next = self.value + (self.target - self.value) * self.coef;
        // Snap once within −120 dB of the target, or as soon as f32 rounding stalls the step.
        if (next - self.value).abs() < f32::MIN_POSITIVE || (self.target - next).abs() < 1e-6 {
            self.value = self.target;
        } else {
            self.value = next;
        }
        self.value
    }
    /// [perf] The next `out.len()` values (exactly what `next` returns, one by one).
    #[inline]
    pub fn fill(&mut self, out: &mut [f32]) {
        if self.settled() {
            out.fill(self.value);
        } else {
            for o in out {
                *o = self.next();
            }
        }
    }
    #[inline]
    pub fn settled(&self) -> bool {
        self.value == self.target
    }
    /// [perf] `fill` for four smoothers at once, `[a, b, c, d]` a frame.
    #[inline]
    pub fn fill4(s: [&mut Smooth; 4], out: &mut [[f32; 4]]) {
        let mut v = V4::new([s[0].value, s[1].value, s[2].value, s[3].value]);
        if s.iter().all(|s| s.settled()) {
            out.fill(v.array());
            return;
        }
        let t = V4::new([s[0].target, s[1].target, s[2].target, s[3].target]);
        let k = V4::new([s[0].coef, s[1].coef, s[2].coef, s[3].coef]);
        let near = V4::splat(1e-6);
        let tiny = V4::splat(f32::MIN_POSITIVE);
        for o in out {
            let next = v + (t - v) * k;
            let snapped = V4::select_lt((next - v).abs(), tiny, t, next);
            v = V4::select_lt((t - snapped).abs(), near, t, snapped);
            *o = v.array();
        }
        let v = v.array();
        for (s, v) in s.into_iter().zip(v) {
            s.value = v;
        }
    }
}

/// Topology-preserving-transform state-variable filter (Cytomic/Zavalishin), stereo.
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
    pub(crate) ic1: [f32; 2],
    pub(crate) ic2: [f32; 2],
}

pub struct SvfOut {
    pub low: f32,
    pub band: f32,
    pub high: f32,
    k: f32,
}

impl SvfOut {
    /// low − k·band + high: the 2nd-order all-pass with the same cutoff and Q.
    #[inline]
    pub fn allpass(&self) -> f32 {
        self.low - self.k * self.band + self.high
    }
}

impl Svf {
    pub fn new(cutoff: f32, q: f32, sample_rate: f32) -> Self {
        let mut s = Svf::default();
        s.set(cutoff, q, sample_rate);
        s
    }
    pub fn set(&mut self, cutoff: f32, q: f32, sample_rate: f32) {
        let fc = cutoff.clamp(5.0, sample_rate * 0.49);
        let g = (PI * fc / sample_rate).tan();
        let k = 1.0 / q;
        self.k = k;
        self.a1 = 1.0 / (1.0 + g * (g + k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }
    /// Pre-warped gain for a cutoff: tan(π·fc/sr).
    pub fn g_for(cutoff: f32, sample_rate: f32) -> f32 {
        (PI * cutoff.clamp(5.0, sample_rate * 0.49) / sample_rate).tan()
    }
    /// Cheap per-sample retune (keeps Q): for smooth cutoff sweeps.
    #[inline]
    pub fn set_g(&mut self, g: f32) {
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }
    pub fn reset(&mut self) {
        self.ic1 = [0.0; 2];
        self.ic2 = [0.0; 2];
    }
    /// [uifix] At rest: its state has decayed below −300 dB (then cleared to exactly zero, so zero in gives exactly
    /// zero out and a silent block can skip the filter).
    #[inline]
    pub fn settle_quiet(&mut self) -> bool {
        const TINY: f32 = 1e-15;
        if self.ic1.iter().chain(self.ic2.iter()).all(|v| v.abs() < TINY) {
            self.reset();
            true
        } else {
            false
        }
    }
    #[inline]
    pub fn tick(&mut self, ch: usize, v0: f32) -> SvfOut {
        let v3 = v0 - self.ic2[ch];
        let v1 = self.a1 * self.ic1[ch] + self.a2 * v3;
        let v2 = self.ic2[ch] + self.a2 * self.ic1[ch] + self.a3 * v3;
        let next1 = 2.0 * v1 - self.ic1[ch];
        let next2 = 2.0 * v2 - self.ic2[ch];
        if next1.is_finite() && next2.is_finite() {
            self.ic1[ch] = next1;
            self.ic2[ch] = next2;
            SvfOut { low: v2, band: v1, high: v0 - self.k * v1 - v2, k: self.k }
        } else {
            self.ic1[ch] = 0.0;
            self.ic2[ch] = 0.0;
            SvfOut { low: 0.0, band: 0.0, high: 0.0, k: self.k }
        }
    }
}

/// 3-band isolator EQ from two Linkwitz-Riley (LR4) crossovers. low = LP4(220 Hz) passed through
/// the 2.8 kHz crossover's all-pass so all three bands stay in phase; mid and high split the rest
/// at 2.8 kHz. The bands sum to an all-pass of the input (flat magnitude), each band can be killed
/// (LR4 = 24 dB/octave), and the deck bypasses the whole thing while all knobs are flat.
#[derive(Clone, Copy, Debug)]
pub struct Isolator {
    x1: Svf,
    x1_lo: Svf,
    x1_hi: Svf,
    x2: Svf,
    x2_lo: Svf,
    x2_hi: Svf,
    ap2: Svf,
}

pub const EQ_LOW_HZ: f32 = 220.0;
pub const EQ_HIGH_HZ: f32 = 2800.0;
/// The low crossover in isolator mode. A kill is for taking a bassline out: with the EQ's 220 Hz the top of the
/// kick and the bass were still there (120 Hz only 22 dB down, measured); at 290 Hz it is 31 dB down (150 Hz: 23), and a mid kill still reaches 35 dB at 800 Hz.
/// Higher rather than steeper: the same four filters, so the bands still add up to the untouched sound's all-pass
/// (no hole, no bump, nothing more to compute), and about 300 Hz is where rotary isolators part bass from mids.
pub const ISO_LOW_HZ: f32 = 290.0;
const BUTTERWORTH_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;

impl Isolator {
    /// [uifix] Every crossover at rest (see `Svf::settle_quiet`).
    pub fn settle_quiet(&mut self) -> bool {
        [&mut self.x1, &mut self.x1_lo, &mut self.x1_hi, &mut self.x2, &mut self.x2_lo, &mut self.x2_hi, &mut self.ap2]
            .into_iter()
            .all(|f| f.settle_quiet())
    }
    pub fn new(sample_rate: f32) -> Self {
        let a = Svf::new(EQ_LOW_HZ, BUTTERWORTH_Q, sample_rate);
        let b = Svf::new(EQ_HIGH_HZ, BUTTERWORTH_Q, sample_rate);
        Isolator { x1: a, x1_lo: a, x1_hi: a, x2: b, x2_lo: b, x2_hi: b, ap2: b }
    }
    /// Move the low crossover (EQ mode: `EQ_LOW_HZ`, isolator mode: `ISO_LOW_HZ`). The filters keep their state.
    pub fn set_low(&mut self, hz: f32, sample_rate: f32) {
        for f in [&mut self.x1, &mut self.x1_lo, &mut self.x1_hi] {
            f.set(hz, BUTTERWORTH_Q, sample_rate);
        }
    }
    pub fn reset(&mut self) {
        for f in [
            &mut self.x1,
            &mut self.x1_lo,
            &mut self.x1_hi,
            &mut self.x2,
            &mut self.x2_lo,
            &mut self.x2_hi,
            &mut self.ap2,
        ] {
            f.reset();
        }
    }
    /// Split one sample into (low, mid, high).
    #[inline]
    pub fn split(&mut self, ch: usize, x: f32) -> (f32, f32, f32) {
        let s1 = self.x1.tick(ch, x);
        let low4 = self.x1_lo.tick(ch, s1.low).low;
        let rest = self.x1_hi.tick(ch, s1.high).high;
        let low = self.ap2.tick(ch, low4).allpass();
        let s2 = self.x2.tick(ch, rest);
        let mid = self.x2_lo.tick(ch, s2.low).low;
        let high = self.x2_hi.tick(ch, s2.high).high;
        (low, mid, high)
    }
    /// Split interleaved stereo buffer `x` into phase-aligned `(low, mid, high)` buffers.
    pub fn split_aligned<'a>(
        &mut self,
        x: &[f32],
        low: &'a mut [f32],
        mid: &'a mut [f32],
        high: &'a mut [f32],
    ) -> crate::dsp_safety::AlignedBands<'a> {
        let len = x.len().min(low.len()).min(mid.len()).min(high.len()) & !1;
        for f in 0..(len / 2) {
            for c in 0..2 {
                let (l, m, h) = self.split(c, x[2 * f + c]);
                low[2 * f + c] = l;
                mid[2 * f + c] = m;
                high[2 * f + c] = h;
            }
        }
        crate::dsp_safety::AlignedBands {
            low: &low[..len],
            mid: &mid[..len],
            high: &high[..len],
        }
    }
    /// Split one channel sample into `(wet, bypass)` using the same all-pass sum on both paths
    /// so `wet + bypass` has zero comb notch for any `split` in `[0, 1]`.
    #[inline]
    pub fn split_frame_aligned(&mut self, ch: usize, x: f32, g: [f32; 3], split: f32) -> (f32, f32) {
        let (l, m, h) = self.split(ch, x);
        crate::dsp_safety::AlignedBands::split_wet_bypass(l, m, h, g, split)
    }
}

/// [perf] Four SVF channels in one step: two stereo filters side by side.
pub(crate) struct Svf2 {
    a1: V4,
    a2: V4,
    a3: V4,
    pub(crate) k: V4,
    ic1: V4,
    ic2: V4,
    /// The last band output (the DJ filter damps its resonance by it).
    pub(crate) band: V4,
}

impl Svf2 {
    #[inline(always)]
    pub(crate) fn load(a: &Svf, b: &Svf) -> Svf2 {
        let two = |x: f32, y: f32| V4::new([x, x, y, y]);
        let st = |x: [f32; 2], y: [f32; 2]| V4::new([x[0], x[1], y[0], y[1]]);
        Svf2 { a1: two(a.a1, b.a1), a2: two(a.a2, b.a2), a3: two(a.a3, b.a3), k: two(a.k, b.k), ic1: st(a.ic1, b.ic1), ic2: st(a.ic2, b.ic2), band: st(a.ic1, b.ic1) }
    }
    #[inline(always)]
    pub(crate) fn state(&self) -> [([f32; 2], [f32; 2]); 2] {
        let (p, q) = (self.ic1.array(), self.ic2.array());
        [([p[0], p[1]], [q[0], q[1]]), ([p[2], p[3]], [q[2], q[3]])]
    }
    /// `Svf::set_g` for both, `g` per lane.
    #[inline(always)]
    pub(crate) fn set_g(&mut self, g: V4) {
        let one = V4::splat(1.0);
        self.a1 = one / (one + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }
    /// `Svf::tick` on all four: (low, band).
    #[inline(always)]
    pub(crate) fn tick(&mut self, v0: V4) -> (V4, V4) {
        let v3 = v0 - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = (v1 + v1) - self.ic1;
        self.ic2 = (v2 + v2) - self.ic2;
        (v2, v1)
    }
    #[inline(always)]
    pub(crate) fn high(&self, v0: V4, low: V4, band: V4) -> V4 {
        v0 - self.k * band - low
    }
}

/// Longest block `EqFilter::run` takes.
pub const EQ_BLOCK: usize = 64;

/// [perf] The channel's EQ on one block (interleaved stereo, at most `EQ_BLOCK` frames; `eq`: low, mid, high gain and
/// how much of the EQ, per frame). Both channels and two filters at a time; sample for sample what `Isolator::split`
/// gives. It always runs, so it is warm when a knob moves.
pub fn isolator_eq(iso: &mut Isolator, x: &mut [f32], eq: &[[f32; 4]; EQ_BLOCK]) {
    let m = x.len() / 2;
    debug_assert!(m <= EQ_BLOCK);
    let mut s1 = Svf2::load(&iso.x1, &iso.x1);
    let mut s2 = Svf2::load(&iso.x1_lo, &iso.x1_hi);
    let mut s3 = Svf2::load(&iso.ap2, &iso.x2);
    let mut s4 = Svf2::load(&iso.x2_lo, &iso.x2_hi);
    let one = V4::splat(1.0);
    for (f, fr) in x.chunks_exact_mut(2).enumerate().take(EQ_BLOCK) {
        let v = V4::pair([fr[0], fr[1]]);
        let (low, band) = s1.tick(v);
        let split = low.lo_hi(s1.high(v, low, band));
        let (low, band) = s2.tick(split);
        let a = low.lo_hi(s2.high(split, low, band)); // low4 | rest
        let (low, band) = s3.tick(a);
        let high = s3.high(a, low, band);
        let bass = low - s3.k * band + high; // (the all-pass, in the first two lanes)
        let split = low.hi_hi(high);
        let (low, band) = s4.tick(split);
        let mids = low;
        let tops = s4.high(split, low, band);
        let [gl, gm, gh, em] = eq[f];
        if em != 0.0 {
            let tops = tops.hi_hi(tops);
            let wet = bass * V4::splat(gl) + mids * V4::splat(gm) + tops * V4::splat(gh);
            let em = V4::splat(em);
            fr.copy_from_slice(&(v * (one - em) + wet * em).low2());
        }
    }
    (iso.x1.ic1, iso.x1.ic2) = s1.state()[0];
    [(iso.x1_lo.ic1, iso.x1_lo.ic2), (iso.x1_hi.ic1, iso.x1_hi.ic2)] = s2.state();
    [(iso.ap2.ic1, iso.ap2.ic2), (iso.x2.ic1, iso.x2.ic2)] = s3.state();
    [(iso.x2_lo.ic1, iso.x2_lo.ic2), (iso.x2_hi.ic1, iso.x2_hi.ic2)] = s4.state();
    let finite = [iso.x1, iso.x1_lo, iso.x1_hi, iso.x2, iso.x2_lo, iso.x2_hi, iso.ap2]
        .iter()
        .all(|s| s.ic1.iter().chain(&s.ic2).all(|v| v.is_finite()));
    if !finite {
        iso.reset();
    }
}

/// [r41] The DJ channel EQ's corners, after the DJM club mixers' three-band EQ (their spec sheets quote the range,
/// −26 dB to +6 dB, at 70 Hz, 1 kHz and 13 kHz on the DJM-800/900NXS and at 20 Hz, 1 kHz and 20 kHz on the
/// 900NXS2: where the shelves have arrived, not their corners). A low shelf and a high shelf of 12 dB/octave
/// (Butterworth) whose half-way points are 180 Hz and 5 kHz, and a wide bell at 1 kHz (Q 0.7). Measured at 48 kHz,
/// all the way down: LOW −24.4 dB at 70 Hz, −3 dB at 380 Hz, nothing above 1 kHz; MID −26.0 dB at 1 kHz, −3 dB at
/// 150 Hz and 6.2 kHz; HI −3 dB at 2.4 kHz, −25.4 dB at 13 kHz. All three down: 12.4 to 26.2 dB down everywhere,
/// never silence.
pub const DJ_EQ_LOW_HZ: f32 = 180.0;
pub const DJ_EQ_MID_HZ: f32 = 1000.0;
pub const DJ_EQ_HIGH_HZ: f32 = 5000.0;
pub const DJ_EQ_SHELF_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
pub const DJ_EQ_MID_Q: f32 = 0.7;

/// [r41] The mixer's EQ mode: low shelf → mid bell → high shelf, one TPT state-variable filter each (stable while
/// its gain moves). A band at 0 dB is exactly the input (its mix-in terms are exactly zero), so all knobs flat is
/// bit-exact without a bypass, and the filters stay warm for the moment a knob moves.
#[derive(Clone, Copy, Debug)]
pub struct DjEq {
    /// tan(π·fc/sr) of the low shelf, the bell and the high shelf.
    g0: [f32; 3],
    /// Linear gain floor (`10^(EQ_FLOOR_DB / 20)`), hoisted out of the per-sample path.
    floor: f32,
    ic1: [[f32; 2]; 3],
    ic2: [[f32; 2]; 3],
}

/// One band's filter for one gain: a1, a2, a3 (the SVF) and m0, m1, m2 (out = m0·in + m1·band + m2·low).
type DjEqCoef = [f32; 6];

impl DjEq {
    pub fn new(sample_rate: f32) -> Self {
        DjEq {
            g0: [DJ_EQ_LOW_HZ, DJ_EQ_MID_HZ, DJ_EQ_HIGH_HZ].map(|hz| Svf::g_for(hz, sample_rate)),
            floor: 10f32.powf(EQ_FLOOR_DB / 20.0),
            ic1: [[0.0; 2]; 3],
            ic2: [[0.0; 2]; 3],
        }
    }
    pub fn reset(&mut self) {
        self.ic1 = [[0.0; 2]; 3];
        self.ic2 = [[0.0; 2]; 3];
    }
    /// At rest (see `Svf::settle_quiet`).
    #[inline]
    pub fn settle_quiet(&mut self) -> bool {
        const TINY: f32 = 1e-15;
        if self.ic1.iter().chain(self.ic2.iter()).flatten().all(|v| v.abs() < TINY) {
            self.reset();
            true
        } else {
            false
        }
    }
    /// The three filters for the three knobs' gains (linear; held within the EQ's range).
    #[inline(always)]
    fn coefs(&self, gains: [f32; 3]) -> [DjEqCoef; 3] {
        let svf = |g: f32, k: f32| {
            let a1 = 1.0 / (1.0 + g * (g + k));
            let a2 = g * a1;
            [a1, a2, g * a2]
        };
        let ks = 1.0 / DJ_EQ_SHELF_Q;
        std::array::from_fn(|b| {
            let gain = gains[b].clamp(self.floor, 2.0);
            let a = gain.sqrt();
            let (g, k, m) = match b {
                0 => (self.g0[0] / a.sqrt(), ks, [1.0, ks * (a - 1.0), gain - 1.0]),
                1 => {
                    let k = 1.0 / (DJ_EQ_MID_Q * a);
                    (self.g0[1], k, [1.0, k * (gain - 1.0), 0.0])
                }
                _ => (self.g0[2] * a.sqrt(), ks, [gain, ks * (1.0 - a) * a, 1.0 - gain]),
            };
            let [a1, a2, a3] = svf(g, k);
            [a1, a2, a3, m[0], m[1], m[2]]
        })
    }
}

/// [r41] The channel's DJ EQ on one block (interleaved stereo, at most `EQ_BLOCK` frames; `eq`: low, mid and high
/// gain per frame, as for `isolator_eq`; the fourth lane is not needed, flat is exact). While a knob moves the
/// filters follow its smoothed gain sample by sample (no zipper noise); at rest they are worked out once a block.
pub fn dj_eq(q: &mut DjEq, x: &mut [f32], eq: &[[f32; 4]; EQ_BLOCK]) {
    let m = x.len() / 2;
    debug_assert!(m <= EQ_BLOCK);
    if m == 0 {
        return;
    }
    let gains = |f: usize| [eq[f][0], eq[f][1], eq[f][2]];
    let still = gains(0) == gains(m - 1);
    let mut c = q.coefs(gains(0));
    let mut ic1 = q.ic1.map(V4::pair);
    let mut ic2 = q.ic2.map(V4::pair);
    for (f, fr) in x.chunks_exact_mut(2).enumerate().take(EQ_BLOCK) {
        if !still {
            c = q.coefs(gains(f));
        }
        let mut v = V4::pair([fr[0], fr[1]]);
        for b in 0..3 {
            let [a1, a2, a3, m0, m1, m2] = c[b].map(V4::splat);
            let v3 = v - ic2[b];
            let v1 = a1 * ic1[b] + a2 * v3;
            let v2 = ic2[b] + a2 * ic1[b] + a3 * v3;
            ic1[b] = (v1 + v1) - ic1[b];
            ic2[b] = (v2 + v2) - ic2[b];
            v = m0 * v + m1 * v1 + m2 * v2;
        }
        fr.copy_from_slice(&v.low2());
    }
    q.ic1 = ic1.map(|v| v.low2());
    q.ic2 = ic2.map(|v| v.low2());
    if !q.ic1.iter().chain(&q.ic2).flatten().all(|v| v.is_finite()) {
        q.reset();
    }
}

/// EQ knob (0 kill, 0.5 flat, 1 = +6 dB) → linear gain.
pub fn eq_gain(v: f64) -> f32 {
    let v = v.clamp(0.0, 1.0) as f32;
    if v <= 0.5 {
        let x = v * 2.0;
        x * x
    } else {
        10f32.powf(6.0 * (v - 0.5) * 2.0 / 20.0)
    }
}

/// [r37] How far an EQ knob cuts in EQ mode (XDJ-AZ, DJM: −26 dB), where the band still comes through a little.
/// [r41] In EQ mode the gain is that of a shelf or a bell (`DjEq`), in isolator mode of a whole band.
pub const EQ_FLOOR_DB: f32 = -26.0;

/// The EQ knob's gain in either of the mixer's two modes: isolator (all the way down is silence) or EQ.
pub fn eq_gain_in(v: f64, isolator: bool) -> f32 {
    if isolator || v >= 0.5 {
        eq_gain(v)
    } else {
        10f32.powf(EQ_FLOOR_DB * (1.0 - 2.0 * v.clamp(0.0, 1.0) as f32) / 20.0)
    }
}

/// Fader / volume knob (0..1) → linear gain (audio taper `v²`, 1 = unity).
pub fn fader_gain(v: f64) -> f32 {
    let v = v.clamp(0.0, 1.0) as f32;
    v * v
}

/// Channel volume fader (0..1) → linear gain for the selected curve.
#[inline]
pub fn channel_fader_gain(v: f64, curve: FaderCurve) -> f32 {
    let v = v.clamp(0.0, 1.0) as f32;
    match curve {
        FaderCurve::Fast => v.powf(0.7),
        FaderCurve::Linear => v,
        FaderCurve::Smooth => v * v,
    }
}

/// Crossfader (0 = A, 1 = B) → (gain A, gain B) using the default dipless cosine curve.
pub fn crossfader_gains(x: f64) -> (f32, f32) {
    crossfader_gains_with(x, CrossfaderCurve::Constant, 0.02, false, false)
}

/// Crossfader (0 = A, 1 = B) → (gain A, gain B) with selectable curve, cut lag, reverse (hamster), and disable (thru).
#[inline]
pub fn crossfader_gains_with(x: f64, curve: CrossfaderCurve, cut_lag: f64, reverse: bool, disable: bool) -> (f32, f32) {
    if disable {
        return (1.0, 1.0);
    }
    let mut t = x.clamp(0.0, 1.0) as f32;
    if reverse {
        t = 1.0 - t;
    }
    match curve {
        CrossfaderCurve::Constant => {
            let fade = |d: f32| if d >= 0.5 { 0.0 } else { (d * PI).cos().max(0.0) };
            let a = if t <= 0.5 { 1.0 } else { fade(t - 0.5) };
            let b = if t >= 0.5 { 1.0 } else { fade(0.5 - t) };
            (a, b)
        }
        CrossfaderCurve::Smooth => {
            let a = if t <= 0.0 {
                1.0
            } else if t >= 1.0 {
                0.0
            } else {
                (t * FRAC_PI_2).cos().max(0.0)
            };
            let b = if t <= 0.0 {
                0.0
            } else if t >= 1.0 {
                1.0
            } else {
                (t * FRAC_PI_2).sin().max(0.0)
            };
            (a, b)
        }
        CrossfaderCurve::Sharp => {
            let lag = (cut_lag as f32).clamp(0.005, 0.15);
            const RAMP: f32 = 0.03;
            let open = |pos: f32| {
                if pos <= lag {
                    0.0
                } else if pos >= lag + RAMP {
                    1.0
                } else {
                    let u = (pos - lag) / RAMP;
                    0.5 - 0.5 * (u * PI).cos()
                }
            };
            (open(1.0 - t), open(t))
        }
    }
}

/// Constant-power cue/master gains `(g_cue, g_master)` for `cue_mix` in 0..1:
/// `cos(m·π/2)` / `sin(m·π/2)` — 0 dB power dip for uncorrelated sources, −3.01 dB max single-bus dip at 0.5,
/// exact (1, 0) at 0 and (0, 1) at 1.
#[inline]
pub fn cue_mix_gains(cue_mix: f32) -> (f32, f32) {
    let m = cue_mix.clamp(0.0, 1.0);
    if m <= 0.0 {
        (1.0, 0.0)
    } else if m >= 1.0 {
        (0.0, 1.0)
    } else {
        let a = m * FRAC_PI_2;
        (a.cos().max(0.0), a.sin().max(0.0))
    }
}

/// Headphone mix of master and cue for one frame (constant-power law in both Blend and Split Mono).
/// - Blend: `cos(m·π/2)·cue + sin(m·π/2)·master`
/// - Split Mono: left = `cos(m·π/2)·mono(cue)`, right = `sin(m·π/2)·mono(master)`
#[inline]
pub fn headphone_mix(split: bool, cue_mix: f32, master: [f32; 2], cue: [f32; 2]) -> [f32; 2] {
    let (gc, gm) = cue_mix_gains(cue_mix);
    if split {
        let c = gc * 0.5 * (cue[0] + cue[1]);
        let m = gm * 0.5 * (master[0] + master[1]);
        [c, m]
    } else {
        [gc * cue[0] + gm * master[0], gc * cue[1] + gm * master[1]]
    }
}

/// TRIM knob bounds matching DJM / DDJ-FLX10 silkscreen: `−∞` (<= −60 dB) to `+9 dB`, `0 dB` at 12 o'clock (0.5).
pub const TRIM_MAX_DB: f64 = 9.0;
pub const TRIM_MUTE_DB: f64 = -60.0;
pub const TRIM_FADE_DB: f64 = -48.0;

/// TRIM knob travel (0..1) → dB:
/// - `0.5..=1.0`: linear `0..+9 dB`
/// - `0.1..0.5`: linear `−36..0 dB`
/// - `0.0..0.1`: steep taper `−60..−36 dB` (`−60 dB` mutes cleanly to 0 linear gain)
#[inline]
pub fn trim_from_knob(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v >= 0.5 {
        (v - 0.5) * 2.0 * TRIM_MAX_DB
    } else if v >= 0.1 {
        -36.0 * (0.5 - v) / 0.4
    } else {
        -36.0 - 24.0 * (0.1 - v) / 0.1
    }
}

/// Inverse of [`trim_from_knob`]: trim dB → knob travel (0..1).
#[inline]
pub fn trim_to_knob(db: f64) -> f64 {
    if !db.is_finite() && db.is_sign_negative() || db <= TRIM_MUTE_DB {
        0.0
    } else if db >= 0.0 {
        (0.5 + db / (2.0 * TRIM_MAX_DB)).clamp(0.5, 1.0)
    } else if db >= -36.0 {
        (0.5 + (db / 36.0) * 0.4).clamp(0.1, 0.5)
    } else {
        (0.1 * (1.0 - (-36.0 - db) / 24.0)).clamp(0.0, 0.1)
    }
}

/// Linear channel gain from automatic gain + trim dB, with a smooth fade to exact 0.0 between −48 and −60 dB.
#[inline]
pub fn trim_gain(auto_db: f64, trim_db: f64) -> f32 {
    if trim_db <= TRIM_MUTE_DB || (!trim_db.is_finite() && trim_db.is_sign_negative()) {
        return 0.0;
    }
    let lin = 10f64.powf((auto_db + trim_db) / 20.0) as f32;
    if trim_db < TRIM_FADE_DB {
        let fade = ((trim_db - TRIM_MUTE_DB) / (TRIM_FADE_DB - TRIM_MUTE_DB)).clamp(0.0, 1.0) as f32;
        lin * fade
    } else {
        lin
    }
}

/// Soft clip: transparent below 0.9, smooth knee to ±1. Non-finite inputs return 0.0.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let a = x.abs();
    if a <= 0.9 {
        x
    } else {
        let over = (a - 0.9) / 0.1;
        let y = 0.9 + 0.1 * (over / (1.0 + over));
        y.copysign(x)
    }
}

/// Lowest low-pass cutoff (Hz) and highest high-pass cutoff (Hz) of the DJ filter.
pub const LP_MIN_HZ: f32 = 22.0;
pub const HP_MAX_HZ: f32 = 15000.0;

/// Knob travel from the centre (0..1) → cutoff. The high-pass takes its time through the bass and low mids.
pub fn low_pass_hz(a: f32) -> f32 {
    18000.0 * (LP_MIN_HZ / 18000.0).powf(a)
}
pub fn high_pass_hz(a: f32) -> f32 {
    20.0 * (HP_MAX_HZ / 20.0).powf(a.powf(1.3))
}
/// Half the width of the filter knob's dead zone around the centre.
pub const FILTER_DEAD: f64 = 0.02;

/// 4-point, 3rd-order Hermite interpolation.
#[inline]
pub fn hermite(xm1: f32, x0: f32, x1: f32, x2: f32, t: f32) -> f32 {
    let c = (x1 - xm1) * 0.5;
    let v = x0 - x1;
    let w = c + v;
    let a = w + v + (x2 - x0) * 0.5;
    let b = w + a;
    ((a * t - b) * t + c) * t + x0
}

#[cfg(test)]
mod quiet_tests {
    use super::*;

    /// [uifix] After a burst, a filter fed silence comes to rest (so a paused deck stops costing CPU), and once at
    /// rest, zeros in give exactly zeros out (skipping it changes nothing).
    #[test]
    fn filters_come_to_rest_on_silence() {
        let sr = 48_000.0;
        let mut iso = Isolator::new(sr);
        let mut lp = Svf::new(800.0, 0.9, sr);
        for i in 0..4800 {
            let x = ((i as f32) * 0.05).sin();
            for c in 0..2 {
                iso.split(c, x);
                lp.tick(c, x);
            }
        }
        assert!(!lp.settle_quiet(), "still ringing right after the burst");
        let mut rest_at = None;
        for i in 0..(sr as usize * 3) {
            for c in 0..2 {
                iso.split(c, 0.0);
                lp.tick(c, 0.0);
            }
            if i % 256 == 0 && iso.settle_quiet() && lp.settle_quiet() {
                rest_at = Some(i);
                break;
            }
        }
        let at = rest_at.expect("filters never came to rest within 3 s of silence");
        assert!(at < sr as usize * 2, "took {at} samples to come to rest");
        for c in 0..2 {
            let (l, m, h) = iso.split(c, 0.0);
            assert_eq!((l, m, h), (0.0, 0.0, 0.0));
            let o = lp.tick(c, 0.0);
            assert_eq!((o.low, o.band, o.high), (0.0, 0.0, 0.0));
        }
    }
}

/// [perf] Flush-to-zero for the render: denormal floats (< 1.2e-38, −758 dBFS) become 0 in every
/// float op on this thread while a render runs (arm64 FPCR.FZ; x86 MXCSR FTZ|DAZ), so a reverb or
/// filter tail decaying into silence never hits slow subnormal paths (and the C++ stretcher
/// running inside the render inherits it). Saved and restored around the render: the caller's
/// thread is left as it was.
pub mod ftz {
    /// Set FZ; returns the previous control word for `leave`.
    #[inline]
    pub fn enter() -> u64 {
        #[cfg(target_arch = "aarch64")]
        unsafe {
            let v: u64;
            std::arch::asm!("mrs {}, fpcr", out(reg) v, options(nomem, nostack, preserves_flags));
            let n = v | (1 << 24);
            if n != v {
                std::arch::asm!("msr fpcr, {}", in(reg) n, options(nomem, nostack, preserves_flags));
            }
            v
        }
        #[cfg(target_arch = "x86_64")]
        unsafe {
            let mut v: u32 = 0;
            std::arch::asm!("stmxcsr [{}]", in(reg) &mut v, options(nostack, preserves_flags));
            let n = v | 0x8040;
            if n != v {
                std::arch::asm!("ldmxcsr [{}]", in(reg) &n, options(nostack, preserves_flags));
            }
            v as u64
        }
        #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
        0
    }

    /// Restore the control word `enter` returned.
    #[inline]
    pub fn leave(prev: u64) {
        #[cfg(target_arch = "aarch64")]
        unsafe {
            std::arch::asm!("msr fpcr, {}", in(reg) prev, options(nomem, nostack, preserves_flags));
        }
        #[cfg(target_arch = "x86_64")]
        unsafe {
            let v = prev as u32;
            std::arch::asm!("ldmxcsr [{}]", in(reg) &v, options(nostack, preserves_flags));
        }
        #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
        let _ = prev;
    }

    /// Whether flush-to-zero is on for this thread now (tests).
    pub fn is_on() -> bool {
        #[cfg(target_arch = "aarch64")]
        unsafe {
            let v: u64;
            std::arch::asm!("mrs {}, fpcr", out(reg) v, options(nomem, nostack, preserves_flags));
            v & (1 << 24) != 0
        }
        #[cfg(target_arch = "x86_64")]
        unsafe {
            let mut v: u32 = 0;
            std::arch::asm!("stmxcsr [{}]", in(reg) &mut v, options(nostack, preserves_flags));
            v & 0x8040 == 0x8040
        }
        #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
        false
    }
}
