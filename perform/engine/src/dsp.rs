//! Small real-time DSP pieces: smoothing, state-variable filters, gain curves.

use std::f32::consts::PI;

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
    pub fn set(&mut self, t: f32) {
        self.target = t;
    }
    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f32 {
        self.value += (self.target - self.value) * self.coef;
        // Snap once within −80 dB of the target (f32 steps would otherwise stall short of it).
        if (self.target - self.value).abs() < 1e-4 {
            self.value = self.target;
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
}

/// Topology-preserving-transform state-variable filter (Cytomic/Zavalishin), stereo.
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
    ic1: [f32; 2],
    ic2: [f32; 2],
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
        self.ic1[ch] = 2.0 * v1 - self.ic1[ch];
        self.ic2[ch] = 2.0 * v2 - self.ic2[ch];
        SvfOut { low: v2, band: v1, high: v0 - self.k * v1 - v2, k: self.k }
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

/// Fader / volume knob (0..1) → linear gain (audio taper, 1 = unity).
pub fn fader_gain(v: f64) -> f32 {
    let v = v.clamp(0.0, 1.0) as f32;
    v * v
}

/// Crossfader (0 = A, 1 = B) → (gain A, gain B). Full on both in the middle ("dipless"),
/// a smooth cosine fade out over the far half of the travel.
pub fn crossfader_gains(x: f64) -> (f32, f32) {
    let x = x.clamp(0.0, 1.0) as f32;
    let fade = |d: f32| if d >= 0.5 { 0.0 } else { (d * PI).cos().max(0.0) };
    let a = if x <= 0.5 { 1.0 } else { fade(x - 0.5) };
    let b = if x >= 0.5 { 1.0 } else { fade(0.5 - x) };
    (a, b)
}

/// Headphone mix of master and cue for one frame.
/// blend: (1−m)·cue + m·master; split: left = mono cue, right = mono master.
#[inline]
pub fn headphone_mix(split: bool, cue_mix: f32, master: [f32; 2], cue: [f32; 2]) -> [f32; 2] {
    if split {
        let c = 0.5 * (cue[0] + cue[1]);
        let m = 0.5 * (master[0] + master[1]);
        [c, m]
    } else {
        let m = cue_mix.clamp(0.0, 1.0);
        [(1.0 - m) * cue[0] + m * master[0], (1.0 - m) * cue[1] + m * master[1]]
    }
}

/// Soft clip: transparent below 0.9, smooth knee to ±1.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.9 {
        x
    } else {
        let over = (a - 0.9) / 0.1;
        let y = 0.9 + 0.1 * (over / (1.0 + over));
        y.copysign(x)
    }
}

/// Filter knob → (low-pass cutoff, high-pass cutoff, lp wet, hp wet).
pub const FILTER_DEAD: f64 = 0.02;
pub fn filter_params(v: f64) -> (f32, f32, f32, f32) {
    let d = v.clamp(0.0, 1.0) - 0.5;
    if d < -FILTER_DEAD {
        let a = ((-d - FILTER_DEAD) / (0.5 - FILTER_DEAD)) as f32; // 0..1
        let fc = 18000.0 * (60.0f32 / 18000.0).powf(a);
        (fc, 20.0, 1.0, 0.0)
    } else if d > FILTER_DEAD {
        let a = ((d - FILTER_DEAD) / (0.5 - FILTER_DEAD)) as f32;
        let fc = 20.0 * (9000.0f32 / 20.0).powf(a);
        (18000.0, fc, 0.0, 1.0)
    } else {
        (18000.0, 20.0, 0.0, 0.0)
    }
}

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
