//! [fx] DSP parts for the effects: a stereo delay ring with cubic (Hermite) fractional reads,
//! linear ramps, one-pole filters, a feedback-delay-network reverb, a two-grain pitch shifter and
//! white noise. All preallocated; nothing here allocates after `new`.

use crate::simd::{deinterleave, transpose, V4};

/// Snap tiny values to zero in feedback paths (no denormals).
#[inline]
pub fn flush(x: f32) -> f32 {
    if x.abs() < 1e-20 {
        0.0
    } else {
        x
    }
}

/// 4-point, 3rd-order Hermite.
#[inline]
pub fn hermite(xm1: f32, x0: f32, x1: f32, x2: f32, t: f32) -> f32 {
    let c = (x1 - xm1) * 0.5;
    let v = x0 - x1;
    let w = c + v;
    let a = w + v + (x2 - x0) * 0.5;
    let b = w + a;
    ((a * t - b) * t + c) * t + x0
}

/// Stereo ring buffer, power-of-two length. `w` is the next write index (monotonic counter).
pub struct Ring {
    buf: crate::resident::Pinned, // [memory] stays in RAM: an effect may be unused for an hour, then needed at once
    mask: usize,
    pub w: u64,
    /// Frames written since `reset_valid` (reads further back than this return silence).
    pub valid: u64,
}

impl Ring {
    pub fn new(frames_pow2: usize) -> Ring {
        let n = frames_pow2.next_power_of_two();
        Ring { buf: crate::resident::Pinned::zeroed(2 * n), mask: n - 1, w: 0, valid: 0 }
    }
    pub fn len(&self) -> usize {
        self.mask + 1
    }
    pub fn is_empty(&self) -> bool {
        false
    }
    /// Forget the content (cheap: reads behind the new start are silent).
    #[inline]
    pub fn reset_valid(&mut self) {
        self.valid = 0;
    }
    #[inline]
    pub fn write(&mut self, l: f32, r: f32) {
        let i = (self.w as usize) & self.mask;
        self.buf[2 * i] = flush(l);
        self.buf[2 * i + 1] = flush(r);
        self.w += 1;
        if self.valid < self.len() as u64 {
            self.valid += 1;
        }
    }
    /// Sample at absolute index `a` (0 if not valid).
    #[inline]
    fn at(&self, a: i64, c: usize) -> f32 {
        let back = self.w as i64 - a;
        if back <= 0 || back > self.valid as i64 {
            return 0.0;
        }
        self.buf[2 * ((a as usize) & self.mask) + c]
    }
    /// Read `d` frames behind the write head (d ≥ 1; fractional, cubic).
    #[inline]
    pub fn tap(&self, d: f64) -> [f32; 2] {
        self.read_abs(self.w as f64 - d)
    }
    /// `tap`, with `x` (the live signal) standing in until the ring reaches back that far, then a 3 ms
    /// crossfade: a delay line that has just started doesn't cut in.
    #[inline]
    pub fn tap_or(&self, d: f64, x: [f32; 2]) -> [f32; 2] {
        const FADE: f64 = 144.0;
        let have = self.valid as f64 - d - 2.0;
        if have <= 0.0 {
            return x;
        }
        let y = self.tap(d);
        if have >= FADE {
            return y;
        }
        let g = smoothstep((have / FADE) as f32);
        [x[0] + (y[0] - x[0]) * g, x[1] + (y[1] - x[1]) * g]
    }
    /// Read at absolute (fractional) frame position `p`.
    #[inline]
    pub fn read_abs(&self, p: f64) -> [f32; 2] {
        let i = p.floor();
        let t = (p - i) as f32;
        let i = i as i64;
        let mut o = [0f32; 2];
        for (c, oc) in o.iter_mut().enumerate() {
            *oc = hermite(self.at(i - 1, c), self.at(i, c), self.at(i + 1, c), self.at(i + 2, c), t);
        }
        o
    }
    /// `read_abs` of one channel.
    #[inline]
    pub fn read_c(&self, p: f64, c: usize) -> f32 {
        let i = p.floor();
        let t = (p - i) as f32;
        let i = i as i64;
        hermite(self.at(i - 1, c), self.at(i, c), self.at(i + 1, c), self.at(i + 2, c), t)
    }
    /// Integer read at absolute index (no interpolation).
    #[inline]
    pub fn get(&self, a: i64) -> [f32; 2] {
        [self.at(a, 0), self.at(a, 1)]
    }
}

/// Mono ring for the reverb lines.
pub struct Line {
    buf: crate::resident::Pinned,
    mask: usize,
    w: usize,
}

impl Line {
    pub fn new(n: usize) -> Line {
        let n = n.next_power_of_two();
        Line { buf: crate::resident::Pinned::zeroed(n), mask: n - 1, w: 0 }
    }
    #[inline]
    pub fn read(&self, d: usize) -> f32 {
        self.buf[(self.w.wrapping_sub(d)) & self.mask]
    }
    #[inline]
    pub fn push(&mut self, x: f32) {
        self.buf[self.w & self.mask] = flush(x);
        self.w = self.w.wrapping_add(1);
    }
    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }
    /// [perf] What `read(d)` returns over the next `REV_RUN` frames, as long as `d` is at least that.
    #[inline(always)]
    fn read_run(&self, d: usize) -> [f32; REV_RUN] {
        let at = self.w.wrapping_sub(d) & self.mask;
        match self.buf[at..].first_chunk() {
            Some(c) => *c,
            None => std::array::from_fn(|i| self.buf[(at + i) & self.mask]),
        }
    }
    /// [perf] `push` for a run of frames.
    #[inline(always)]
    fn push_run(&mut self, x: &[f32; REV_RUN]) {
        let at = self.w & self.mask;
        self.w = self.w.wrapping_add(REV_RUN);
        match self.buf[at..].first_chunk_mut() {
            Some(c) => *c = *x,
            None => x.iter().enumerate().for_each(|(i, x)| self.buf[(at + i) & self.mask] = *x),
        }
    }
}

/// Frames the reverb runs at once (shorter than its shortest line at any rate the engine runs at).
pub const REV_RUN: usize = 16;

/// Linear ramp 0..1 towards a target at a fixed rate (click-free on/off).
#[derive(Clone, Copy, Debug)]
pub struct Ramp {
    pub v: f32,
    pub target: f32,
    step: f32,
}

impl Ramp {
    pub fn new(sr: f32, ms: f32) -> Ramp {
        Ramp { v: 0.0, target: 0.0, step: 1.0 / (ms * 0.001 * sr).max(1.0) }
    }
    #[inline]
    pub fn next(&mut self) -> f32 {
        if self.v < self.target {
            self.v = (self.v + self.step).min(self.target);
        } else if self.v > self.target {
            self.v = (self.v - self.step).max(self.target);
        }
        self.v
    }
    #[inline]
    pub fn settled(&self) -> bool {
        self.v == self.target
    }
}

/// One-pole low-pass / high-pass, stereo.
#[derive(Clone, Copy, Debug, Default)]
pub struct OnePole {
    a: f32,
    z: [f32; 2],
}

impl OnePole {
    pub fn new(fc: f32, sr: f32) -> OnePole {
        let mut o = OnePole::default();
        o.set(fc, sr);
        o
    }
    pub fn set(&mut self, fc: f32, sr: f32) {
        self.a = 1.0 - (-2.0 * std::f32::consts::PI * fc.clamp(1.0, sr * 0.45) / sr).exp();
    }
    #[inline]
    pub fn lp(&mut self, c: usize, x: f32) -> f32 {
        self.z[c] = flush(self.z[c] + self.a * (x - self.z[c]));
        self.z[c]
    }
    #[inline]
    pub fn hp(&mut self, c: usize, x: f32) -> f32 {
        x - self.lp(c, x)
    }
    pub fn reset(&mut self) {
        self.z = [0.0; 2];
    }
}

/// tanh, near enough (Padé), for inside feedback loops: repeats get warmer and can't run away.
#[inline]
pub fn warm(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// A slow sine, one step a frame (a tape's wow).
#[derive(Clone, Copy, Debug)]
pub struct Wow {
    s: f32,
    c: f32,
    k: f32,
}

impl Wow {
    pub fn new(hz: f32, sr: f32) -> Wow {
        Wow { s: 0.0, c: 1.0, k: 2.0 * std::f32::consts::PI * hz / sr }
    }
    #[inline]
    pub fn next(&mut self) -> f32 {
        // (The coupled form: it neither grows nor dies.)
        self.s += self.k * self.c;
        self.c -= self.k * self.s;
        self.s
    }
}

/// xorshift32 white noise in −1..1.
#[derive(Clone, Copy, Debug)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Rng {
        Rng(seed.max(1))
    }
    #[inline]
    pub fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

const FDN_N: usize = 8;
/// Line lengths at 48 kHz (mutually prime, 30–58 ms), scaled to the engine rate.
const FDN_LEN: [usize; FDN_N] = [1433, 1601, 1867, 2053, 2251, 2399, 2617, 2797];
const DIFF_LEN: [usize; 4] = [142, 107, 379, 277];

/// 8-line feedback delay network with a Hadamard matrix, input diffusion and damping in the loop.
pub struct Reverb {
    lines: [Line; FDN_N],
    len: [usize; FDN_N],
    gain: [f32; FDN_N],
    damp: [f32; FDN_N],
    z: [f32; FDN_N],
    diff: [Line; 4],
    dlen: [usize; 4],
    sr: f32,
    rt60: f32,
    hf: f32,
    /// Something went in since the last `clear`.
    used: bool,
}

impl Reverb {
    pub fn new(sr: f32) -> Reverb {
        let k = sr / 48000.0;
        let len: [usize; FDN_N] = std::array::from_fn(|i| ((FDN_LEN[i] as f32 * k) as usize).max(16));
        let dlen: [usize; 4] = std::array::from_fn(|i| ((DIFF_LEN[i] as f32 * k) as usize).max(4));
        let mut r = Reverb {
            lines: std::array::from_fn(|i| Line::new(len[i] + 2)),
            len,
            gain: [0.0; FDN_N],
            damp: [0.0; FDN_N],
            z: [0.0; FDN_N],
            diff: std::array::from_fn(|i| Line::new(dlen[i] + 2)),
            dlen,
            sr,
            rt60: 0.0,
            hf: 0.0,
            used: false,
        };
        r.set(2.0, 0.35);
        r
    }
    /// Decay time (s, −60 dB) and high-frequency damping (0..1).
    pub fn set(&mut self, rt60: f32, hf: f32) {
        let rt60 = rt60.clamp(0.2, 20.0);
        if (rt60 - self.rt60).abs() < 1e-3 && (hf - self.hf).abs() < 1e-3 {
            return;
        }
        self.rt60 = rt60;
        self.hf = hf;
        for i in 0..FDN_N {
            self.gain[i] = 10f32.powf(-3.0 * self.len[i] as f32 / (rt60 * self.sr));
            self.damp[i] = hf.clamp(0.0, 0.95);
        }
    }
    pub fn clear(&mut self) {
        // [perf] ~100 KB a reverb: a change of effect on every channel at once was all memset.
        if !std::mem::take(&mut self.used) {
            return;
        }
        for l in self.lines.iter_mut().chain(self.diff.iter_mut()) {
            l.clear();
        }
        self.z = [0.0; FDN_N];
    }
    /// [perf] Hadamard mix, decay gain, in-loop damping and write-back of the 8 lines. NEON on
    /// aarch64: the 8 lines as two float32x4 (the compiler left the scalar loops unvectorized);
    /// the same operations in the same order (no FMA), so bit-identical to the scalar path.
    #[inline]
    fn feedback(&mut self, o: &[f32; FDN_N], x: f32, s: f32) {
        let mut z = [0f32; FDN_N];
        #[cfg(target_arch = "aarch64")]
        unsafe {
            use std::arch::aarch64::*;
            // SAFETY: fixed 8-float arrays; NEON is baseline on aarch64.
            let mut a = vld1q_f32(o.as_ptr());
            let mut b = vld1q_f32(o.as_ptr().add(4));
            // step 1: [y0+y1, y0-y1, y2+y3, y2-y3]
            #[inline(always)]
            unsafe fn s1(v: float32x4_t) -> float32x4_t {
                let e = vuzp1q_f32(v, v); // y0 y2 y0 y2
                let o = vuzp2q_f32(v, v); // y1 y3 y1 y3
                vzip1q_f32(vaddq_f32(e, o), vsubq_f32(e, o))
            }
            // step 2: [y0+y2, y1+y3, y0-y2, y1-y3]
            #[inline(always)]
            unsafe fn s2(v: float32x4_t) -> float32x4_t {
                let (lo, hi) = (vget_low_f32(v), vget_high_f32(v));
                vcombine_f32(vadd_f32(lo, hi), vsub_f32(lo, hi))
            }
            a = s2(s1(a));
            b = s2(s1(b));
            let (ha, hb) = (vaddq_f32(a, b), vsubq_f32(a, b)); // step 4
            let norm = vdupq_n_f32(1.0 / (FDN_N as f32).sqrt());
            let tiny = vdupq_n_f32(1e-20);
            let mut out = [vdupq_n_f32(0.0); 2];
            for (k, h) in [ha, hb].into_iter().enumerate() {
                let g = vld1q_f32(self.gain.as_ptr().add(4 * k));
                let d = vld1q_f32(self.damp.as_ptr().add(4 * k));
                let zp = vld1q_f32(self.z.as_ptr().add(4 * k));
                let fb = vmulq_f32(vmulq_f32(h, norm), g);
                let one_d = vsubq_f32(vdupq_n_f32(1.0), d);
                let v = vaddq_f32(vmulq_f32(fb, one_d), vmulq_f32(zp, d));
                let keep = vcgeq_f32(vabsq_f32(v), tiny); // flush(): |v| < 1e-20 → 0
                out[k] = vbslq_f32(keep, v, vdupq_n_f32(0.0));
            }
            vst1q_f32(z.as_mut_ptr(), out[0]);
            vst1q_f32(z.as_mut_ptr().add(4), out[1]);
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            let mut h = *o;
            let mut step = 1;
            while step < FDN_N {
                let mut i = 0;
                while i < FDN_N {
                    for j in i..i + step {
                        let (a, b) = (h[j], h[j + step]);
                        h[j] = a + b;
                        h[j + step] = a - b;
                    }
                    i += 2 * step;
                }
                step *= 2;
            }
            let norm = 1.0 / (FDN_N as f32).sqrt();
            for i in 0..FDN_N {
                let fb = h[i] * norm * self.gain[i];
                let d = self.damp[i];
                z[i] = flush(fb * (1.0 - d) + self.z[i] * d);
            }
        }
        self.z = z;
        for i in 0..FDN_N {
            let inp = if i % 2 == 0 { x } else { s * if i % 4 == 1 { 1.0 } else { -1.0 } };
            self.lines[i].push(z[i] + inp * 0.35);
        }
    }

    /// [perf] `tick` for the `REV_RUN` interleaved frames in `buf`, in place: every line is longer than the
    /// run, so what comes out of them is all there already, and the frames go side by side. The same
    /// operations in the same order for every sample.
    pub fn run(&mut self, buf: &mut [f32; 2 * REV_RUN]) {
        const Q: usize = REV_RUN / 4;
        self.used = true;
        if self.dlen.iter().any(|&d| d < REV_RUN) {
            for f in buf.chunks_exact_mut(2) {
                f.copy_from_slice(&self.tick(f[0], f[1]));
            }
            return;
        }
        let quad = |x: &[f32; REV_RUN]| -> [V4; Q] { std::array::from_fn(|q| V4::load(&x[4 * q..])) };
        let flat = |x: &[V4; Q]| {
            let mut o = [0f32; REV_RUN];
            x.iter().zip(o.chunks_exact_mut(4)).for_each(|(v, o)| v.store(o));
            o
        };
        let half = V4::splat(0.5);
        let (mut x, mut s) = ([half; Q], [half; Q]);
        for q in 0..Q {
            let (a, b) = (V4::load(&buf[8 * q..]), V4::load(&buf[8 * q + 4..]));
            let [l, r] = deinterleave(a, b);
            x[q] = half * (l + r);
            s[q] = half * (l - r);
        }
        let g = V4::splat(0.6);
        for i in 0..4 {
            let x = if i < 2 { &mut x } else { &mut s };
            let d = quad(&self.diff[i].read_run(self.dlen[i]));
            let mut v = [half; Q];
            for q in 0..Q {
                v[q] = x[q] + g * d[q];
                x[q] = d[q] - g * v[q];
                v[q] = v[q].flush();
            }
            self.diff[i].push_run(&flat(&v));
        }
        let o: [[V4; Q]; FDN_N] = std::array::from_fn(|i| quad(&self.lines[i].read_run(self.len[i])));
        // Hadamard, decay gain and the first half of the damping, frames side by side.
        let norm = V4::splat(1.0 / (FDN_N as f32).sqrt());
        let mut p = [[half; FDN_N]; Q];
        for q in 0..Q {
            let mut h: [V4; FDN_N] = std::array::from_fn(|i| o[i][q]);
            for step in [1, 2, 4] {
                for i in 0..FDN_N {
                    if i & step == 0 {
                        (h[i], h[i + step]) = (h[i] + h[i + step], h[i] - h[i + step]);
                    }
                }
            }
            for i in 0..FDN_N {
                p[q][i] = h[i] * norm * V4::splat(self.gain[i]) * V4::splat(1.0 - self.damp[i]);
            }
        }
        // The damping's memory runs frame by frame: lines side by side.
        let mut z = [V4::load(&self.z), V4::load(&self.z[4..])];
        let d = [V4::load(&self.damp), V4::load(&self.damp[4..])];
        for p in p.iter_mut() {
            for k in 0..2 {
                let mut t = transpose([p[4 * k], p[4 * k + 1], p[4 * k + 2], p[4 * k + 3]]);
                for t in t.iter_mut() {
                    z[k] = (*t + z[k] * d[k]).flush();
                    *t = z[k];
                }
                p[4 * k..4 * k + 4].copy_from_slice(&transpose(t));
            }
        }
        z[0].store(&mut self.z);
        z[1].store(&mut self.z[4..]);
        let g = V4::splat(0.35);
        for i in 0..FDN_N {
            let sign = V4::splat(if i % 4 == 1 { 1.0 } else { -1.0 });
            let v: [V4; Q] = std::array::from_fn(|q| (p[q][i] + if i % 2 == 0 { x[q] } else { s[q] * sign } * g).flush());
            self.lines[i].push_run(&flat(&v));
        }
        let (quarter, g) = (V4::splat(0.25), V4::splat(0.6));
        for q in 0..Q {
            let o = |i: usize| o[i][q];
            let lo = half * (o(0) + o(2) + o(4) + o(6)) - quarter * (o(1) - o(5));
            let ro = half * (o(1) + o(3) + o(5) + o(7)) + quarter * (o(0) - o(4));
            let (l, r) = ((lo * g).flush(), (ro * g).flush());
            l.zip_lo(r).store(&mut buf[8 * q..]);
            l.zip_hi(r).store(&mut buf[8 * q + 4..]);
        }
    }

    /// One stereo frame in, wet stereo out.
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> [f32; 2] {
        self.used = true;
        // Input diffusion (Schroeder all-passes, g = 0.6) on the mono sum and side.
        let mut x = 0.5 * (l + r);
        for i in 0..2 {
            let d = self.diff[i].read(self.dlen[i]);
            let v = x + 0.6 * d;
            self.diff[i].push(v);
            x = d - 0.6 * v;
        }
        let mut s = 0.5 * (l - r);
        for i in 2..4 {
            let d = self.diff[i].read(self.dlen[i]);
            let v = s + 0.6 * d;
            self.diff[i].push(v);
            s = d - 0.6 * v;
        }
        let mut o = [0f32; FDN_N];
        for i in 0..FDN_N {
            o[i] = self.lines[i].read(self.len[i]);
        }
        self.feedback(&o, x, s);
        let lo = 0.5 * (o[0] + o[2] + o[4] + o[6]) - 0.25 * (o[1] - o[5]);
        let ro = 0.5 * (o[1] + o[3] + o[5] + o[7]) + 0.25 * (o[0] - o[4]);
        [flush(lo * 0.6), flush(ro * 0.6)]
    }
}

/// Two-grain (Hann cross-faded) delay-line pitch shifter on its own ring, stereo.
pub struct Shifter {
    ring: Ring,
    phase: f64,
    win: f64,
}

impl Shifter {
    pub fn new(sr: f32) -> Shifter {
        let win = (0.046 * sr as f64).round().max(64.0);
        Shifter { ring: Ring::new((win as usize) * 2 + 16), phase: 0.0, win }
    }
    pub fn reset(&mut self) {
        self.ring.reset_valid();
        self.phase = 0.0;
    }
    /// Push one frame, return it shifted by `ratio` (2^(semitones/12)).
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32, ratio: f64) -> [f32; 2] {
        self.ring.write(l, r);
        self.phase = (self.phase + (1.0 - ratio) / self.win).rem_euclid(1.0);
        let p2 = (self.phase + 0.5).rem_euclid(1.0);
        let a = self.ring.tap_or(2.0 + self.phase * self.win, [l, r]);
        let b = self.ring.tap_or(2.0 + p2 * self.win, [l, r]);
        let ga = sin_pi_sq(self.phase) as f32;
        let gb = 1.0 - ga;
        [a[0] * ga + b[0] * gb, a[1] * ga + b[1] * gb]
    }
}

/// [perf] sin²(π·φ) for φ in [0, 1] without a libm call: sin(πφ) = cos(π·u), u = φ − ½ in
/// [−½, ½], by its Taylor series in w = (πu)² through w⁶ (Horner). Max error of sin(πφ) is the
/// first dropped term, (π/2)¹⁴/14! < 6.5e-9 (below f32 resolution of the gain it feeds); tested
/// against libm in `sin_pi_sq_error_bound`.
#[inline]
pub fn sin_pi_sq(phi: f64) -> f64 {
    let u = phi - 0.5;
    let w = std::f64::consts::PI * std::f64::consts::PI * u * u;
    let c = 1.0
        + w * (-1.0 / 2.0
            + w * (1.0 / 24.0 + w * (-1.0 / 720.0 + w * (1.0 / 40320.0 + w * (-1.0 / 3628800.0 + w * (1.0 / 479001600.0))))));
    c * c
}

#[cfg(test)]
mod approx_tests {
    #[test]
    fn sin_pi_sq_error_bound() {
        let mut worst = 0f64;
        for i in 0..=1_000_000 {
            let p = i as f64 / 1e6;
            let want = (std::f64::consts::PI * p).sin().powi(2);
            worst = worst.max((super::sin_pi_sq(p) - want).abs());
        }
        assert!(worst < 1.3e-8, "sin²(πφ) max error {worst:e}");
    }
}

/// Raised-cosine shaped value of a linear 0..1 position.
#[inline]
pub fn smoothstep(x: f32) -> f32 {
    // [perf] (the ends exactly, without the cosine: a control at rest sits there)
    if x >= 1.0 {
        return 1.0;
    }
    if x <= 0.0 {
        return 0.0;
    }
    0.5 - 0.5 * (std::f32::consts::PI * x).cos()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_reads_back() {
        let mut r = Ring::new(1024);
        for i in 0..100 {
            r.write(i as f32, -(i as f32));
        }
        assert_eq!(r.tap(1.0), [99.0, -99.0]);
        assert_eq!(r.tap(10.0), [90.0, -90.0]);
        assert!((r.tap(10.5)[0] - 89.5).abs() < 1e-4);
        // Older than what was written: silence.
        assert_eq!(r.tap(500.0), [0.0, 0.0]);
        r.reset_valid();
        assert_eq!(r.tap(1.0), [0.0, 0.0]);
    }

    /// Runs of frames give what frame by frame gives, bit for bit.
    #[test]
    fn reverb_runs_are_identical() {
        for sr in [22_050.0, 44_100.0, 48_000.0, 96_000.0] {
            let (mut a, mut b) = (Reverb::new(sr), Reverb::new(sr));
            let mut rng = Rng::new(7);
            for k in 0..2000 {
                for v in [&mut a, &mut b] {
                    v.set(0.5 + (k % 40) as f32 * 0.1, if k % 300 < 100 { 0.1 } else { 0.75 });
                }
                if k % 7 == 3 {
                    // (off the run's own boundaries too)
                    assert_eq!(a.tick(0.1, 0.2), b.tick(0.1, 0.2));
                }
                let x: [f32; 2 * REV_RUN] = std::array::from_fn(|_| if k < 1000 { rng.next() } else { 0.0 });
                let mut y = x;
                a.run(&mut y);
                for (x, y) in x.chunks(2).zip(y.chunks(2)) {
                    assert_eq!(b.tick(x[0], x[1]).map(f32::to_bits), [y[0].to_bits(), y[1].to_bits()], "{sr} Hz, run {k}");
                }
            }
        }
    }

    #[test]
    fn reverb_decays() {
        let mut v = Reverb::new(48000.0);
        v.set(1.0, 0.3);
        let mut e0 = 0f32;
        for i in 0..48000 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            let y = v.tick(x, x);
            if i < 4800 {
                e0 = e0.max(y[0].abs());
            }
        }
        let mut late = 0f32;
        for _ in 0..4800 {
            late = late.max(v.tick(0.0, 0.0)[0].abs());
        }
        assert!(e0 > 0.01 && late < e0 * 0.01, "{e0} {late}");
    }
}
