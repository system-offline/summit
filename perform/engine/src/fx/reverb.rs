//! [fx] The reverb behind the Beat FX Reverb and the Color FX Space: a diffused, modulated
//! feedback delay network, written for a DJ's wash (big, behind the dry sound, no bass mud).
//!
//! The design, and where its parts come from (ideas only; the code is our own):
//! - **Diffusion before the tank**: three feed-forward steps of 8 unequal delays, a Hadamard mix
//!   and polarity flips. One click becomes 8 x 8 x 8 = 512 echoes inside ~55 ms, with no all-pass
//!   in sight, so no all-pass ring. (Geraint Luff, "Let's write a reverb",
//!   <https://signalsmith-audio.co.uk/writing/2021/lets-write-a-reverb/>)
//! - **The tank**: 8 delay lines (31 to 131 ms) through a Hadamard matrix (lossless, so the decay
//!   is only what the filters below make it). (Jot's FDN: J. O. Smith, "FDN Reverberation",
//!   <https://ccrma.stanford.edu/~jos/pasp/FDN_Reverberation.html>)
//! - **Decay by frequency**: each line has a low and a high shelf whose gains follow the line's
//!   length, so bass and treble each have their own decay time: the lows leave first (no mud),
//!   the highs die like air. (Jot's absorptive filters, same source.)
//! - **Slow modulation in the loop**: every line reads at a delay that drifts by a fraction of
//!   a millisecond, each at its own rate (0.13 to 0.71 Hz). The tank's resonances never stand still
//!   long enough to ring as metal; the pitch moves by under 2 cents. (Dattorro's plate "excursion",
//!   <https://ccrma.stanford.edu/~dattorro/EffectDesignPart1.pdf>; Sean Costello of Valhalla on
//!   modulation against metallic tails, valhalladsp.com "Reverbs: modulation and chorus".)
//! - **For a mixer**: a two-pole high-pass and a low-pass on the way in; the input into the tank
//!   scaled by the decay so a 1/4-beat room and a 16-beat hall sit at the same level on music;
//!   the first, diffused reflections also go straight out, so short settings are not late.
//!   Left and right go into alternate lines and come out of alternate lines: wide, and the mono
//!   sum has no dry path to comb against.
//!
//! [perf] Frames go through sixteen at a time on a fixed grid (every delay is longer than that), so
//! what comes out is the same whatever the block size. Nothing allocates after `new`.

use super::kit::flush;
use crate::simd::V4;

const N: usize = 8;
const STEPS: usize = 3;
const RUN: usize = 16;
/// Tank lines at 48 kHz (frames; spread unevenly, 31 to 131 ms: 0.6 s in all).
const TANK: [f32; N] = [1493.0, 1949.0, 2539.0, 3089.0, 3767.0, 4583.0, 5407.0, 6287.0];
/// The longest delay of each diffusion step (ms): each step twice the one before.
const STEP_MS: [f32; STEPS] = [8.0, 16.0, 32.0];
/// Drift of the modulated lines (frames at 48 kHz, peak) and their rates (Hz).
const DRIFT: f32 = 10.0;
const RATES: [f32; N] = [0.13, 0.71, 0.29, 0.47, 0.19, 0.61, 0.37, 0.53];
/// Level of the first reflections next to the tank.
const EARLY: f32 = 0.5;
/// Wet level: at full depth the tail stands about 4 dB under the music that made it.
const OUT: f32 = 0.75;

/// LEVEL/DEPTH (or how far the Space knob is turned) to the gains of the room and of the track under it: (wet, dry).
/// Up to the middle the track is left alone and the room comes up to 6 dB under it; above, the track gives way (9 dB
/// at the top) and the room rises to just over it. The sum stays within about 1.5 dB all the way.
#[inline]
pub fn takeover(d: f32) -> (f32, f32) {
    let up = (2.0 * d - 1.0).clamp(0.0, 1.0);
    let s = up * up * (3.0 - 2.0 * up);
    // (1.25: what the room steps back under a steady track, `clean::Wet`, so it stands where it stood.)
    (1.25 * if d <= 0.5 { 2.0 * d } else { 1.0 + 1.1 * up }, 1.0 - 0.645 * s)
}

/// After the mix, four of its outputs change places, so that no line gets back the very sum that is sent out.
/// The Hadamard mix gives its first output the plain sum of all lines, and its second the sum of the even ones less
/// the odd ones: left as they were, line 0 (31 ms) was a copy of the whole left output and line 1 (41 ms) of the
/// right one, a third as loud: a comb on the tail, measured as a repeat of 0.30 at 31 ms where noise has 0.04
/// (`tests/tank_measure.rs`). With the left output = the even lines, the right = the odd ones with every other one
/// turned over, the sums the left is made of now go into odd lines and those of the right into even ones. Still a
/// lossless mix (a permutation of one), and no work.
#[inline]
fn cross(o: &mut [[f32; RUN]; N]) {
    let (a, b, c, d) = (o[0], o[1], o[2], o[3]);
    (o[1], o[3], o[0], o[2]) = (a, b, c, d);
}

#[derive(Clone, Copy, Default)]
struct Dl {
    off: usize,
    mask: usize,
    len: usize,
}

/// What the loop's filters run at for one decay setting.
#[derive(Clone, Copy, PartialEq)]
struct Coef {
    /// Gain of a pass through each line (mids).
    g: [f32; N],
    /// How much of the lows a pass takes away.
    kl: [f32; N],
    /// Gain of the highs next to the mids.
    h: [f32; N],
    /// High shelf's corner (one-pole coefficient).
    ah: f32,
    /// Input gain into the tank.
    norm: f32,
}

pub struct Reverb {
    buf: crate::resident::Pinned,
    diff: [[Dl; N]; STEPS],
    flip: [[f32; N]; STEPS],
    tank: [Dl; N],
    /// Frames written so far (every line's write head).
    w: usize,
    sr: f32,
    cur: Coef,
    to: Coef,
    rt60: f32,
    tone: f32,
    al: f32,
    lo: [f32; N],
    hi: [f32; N],
    /// The modulated lines' phases and steps (a full turn = 2^32).
    ph: [u32; N],
    inc: [u32; N],
    drift: f32,
    norm: f32,
    norm_a: f32,
    /// Input filters: two high-pass poles and a low-pass, per channel.
    hp_a: f32,
    lp_a: f32,
    hp_hz: f32,
    lp_hz: f32,
    fz: [[f32; 3]; 2],
    /// Something went in since the last `clear`.
    used: bool,
    /// Freeze: the tank goes round without loss and nothing new comes in. `hold` is how far that is in (0..1).
    frozen: bool,
    hold: f32,
    hold_step: f32,
}

fn pole(fc: f32, sr: f32) -> f32 {
    1.0 - (-2.0 * std::f32::consts::PI * fc.clamp(1.0, sr * 0.45) / sr).exp()
}

impl Reverb {
    pub fn new(sr: f32) -> Reverb {
        let k = sr / 48000.0;
        let mut seed = 0x2545_F491u32;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32
        };
        let drift = DRIFT * k;
        let mut off = 0usize;
        let mut place = |len: usize, room: usize| {
            let size = (len + room + RUN + 4).next_power_of_two();
            let d = Dl { off, mask: size - 1, len };
            off += size;
            d
        };
        let mut diff = [[Dl::default(); N]; STEPS];
        let mut flip = [[1.0; N]; STEPS];
        for s in 0..STEPS {
            let range = STEP_MS[s] * 0.001 * sr;
            for c in 0..N {
                // Each channel a slot of its own in the upper three quarters of the range, the slots in a different
                // order every step: no two channels (and no two steps) the same delay.
                let slot = (c * (3 + 2 * s) + s) % N;
                let len = range * (0.25 + 0.75 * (slot as f32 + rnd()) / N as f32);
                diff[s][c] = place((len as usize).max(RUN + 1), 0);
                flip[s][c] = if rnd() < 0.5 { -1.0 } else { 1.0 };
            }
        }
        let tank: [Dl; N] = std::array::from_fn(|i| place(((TANK[i] * k) as usize).max(2 * RUN), drift as usize + 2));
        let inc = RATES.map(|hz| (hz as f64 / sr as f64 * 4294967296.0) as u32);
        let none = Coef { g: [0.0; N], kl: [0.0; N], h: [1.0; N], ah: 1.0, norm: 1.0 };
        let mut r = Reverb {
            buf: crate::resident::Pinned::zeroed(off),
            diff,
            flip,
            tank,
            w: 0,
            sr,
            cur: none,
            to: none,
            rt60: 0.0,
            tone: 9.0,
            al: pole(250.0, sr),
            lo: [0.0; N],
            hi: [0.0; N],
            ph: std::array::from_fn(|i| (i as u32).wrapping_mul(0x5F37_59DF)),
            inc,
            drift,
            norm: 1.0,
            norm_a: pole(8.0, sr),
            hp_a: 0.0,
            lp_a: 1.0,
            hp_hz: 0.0,
            lp_hz: 0.0,
            fz: [[0.0; 3]; 2],
            used: false,
            frozen: false,
            hold: 0.0,
            hold_step: 1.0 / (0.03 * sr),
        };
        r.set(2.0, 0.0);
        r.set_input(200.0, 20000.0);
        r.cur = r.to;
        r.norm = r.to.norm;
        r
    }

    /// Decay time of the mids (s, to -60 dB) and the tone of the room: -1 dark (the highs die at a
    /// third of that, the lows ring as long), 0 as made, 1 airy (the highs ring on, the lows go at half).
    pub fn set(&mut self, rt60: f32, tone: f32) {
        let rt60 = if rt60.is_finite() { rt60.clamp(0.2, 20.0) } else { 2.0 };
        let tone = if tone.is_finite() { tone.clamp(-1.0, 1.0) } else { 0.0 };
        if (rt60 - self.rt60).abs() < 1e-3 && (tone - self.tone).abs() < 1e-3 {
            return;
        }
        self.rt60 = rt60;
        self.tone = tone;
        let hf = 0.5 + 0.24 * tone; // the highs' decay next to the mids'
        let lf = (0.75 - 0.3 * tone).min(1.0); // the lows'
        let mut mean = 0.0;
        for i in 0..N {
            let passes = self.tank[i].len as f32 / (rt60 * self.sr);
            mean += passes / N as f32;
            let g = (-6.9078 * passes).exp();
            self.to.g[i] = g;
            self.to.h[i] = (-6.9078 * passes * (1.0 / hf - 1.0)).exp();
            self.to.kl[i] = 1.0 - (-6.9078 * passes * (1.0 / lf - 1.0)).exp();
        }
        self.to.ah = pole(5000.0 * 2f32.powf(0.9 * tone), self.sr);
        // What stands in the tank on steady music goes as 1 / (1 - g²): take that out on the way in.
        // (A little less than all of it: the first reflections don't grow with the decay.)
        self.to.norm = (1.0 - (-13.8155 * mean).exp()).sqrt() * (rt60 * 0.5).powf(0.09);
    }

    /// The filters on the way in: a two-pole high-pass (keeps the bass out) and a low-pass.
    pub fn set_input(&mut self, hp_hz: f32, lp_hz: f32) {
        if hp_hz != self.hp_hz && hp_hz.is_finite() {
            self.hp_hz = hp_hz;
            self.hp_a = pole(hp_hz, self.sr);
        }
        if lp_hz != self.lp_hz && lp_hz.is_finite() {
            self.lp_hz = lp_hz;
            self.lp_a = pole(lp_hz, self.sr);
        }
    }

    /// Freeze: what is in the tank now rings on at the level it has, as long as this is held, and nothing new gets in.
    /// The loop then runs without its filters and reads its lines at whole, fixed delays (an interpolated, drifting
    /// read loses a little treble on every pass: over a minute the pad would go dull and die). What is heard is
    /// still read at the drifting delays, outside the loop, so the pad keeps a slow movement and costs nothing in
    /// level. Let go: the filters come back and it decays as any tail.
    /// How far a freeze is in (0..1).
    pub fn held(&self) -> f32 {
        self.hold
    }
    pub fn set_freeze(&mut self, on: bool) {
        self.frozen = on;
    }
    pub fn frozen(&self) -> bool {
        self.frozen
    }

    pub fn clear(&mut self) {
        self.frozen = false;
        self.hold = 0.0;
        // [perf] A quarter of a megabyte: only when something went in.
        if !std::mem::take(&mut self.used) {
            return;
        }
        self.buf.fill(0.0);
        self.lo = [0.0; N];
        self.hi = [0.0; N];
        self.fz = [[0.0; 3]; 2];
        self.cur = self.to;
        self.norm = self.to.norm;
    }

    /// Interleaved stereo in, the wet signal out, in place. Any length.
    pub fn process(&mut self, buf: &mut [f32]) {
        self.used = true;
        let mut rest = &mut buf[..];
        while rest.len() >= 2 {
            // (Up to the next line of the grid of sixteen: the same result whatever the blocks.)
            let n = (RUN - self.w % RUN).min(rest.len() / 2);
            let (now, later) = rest.split_at_mut(2 * n);
            self.run(now, n);
            rest = later;
        }
    }

    /// The loop's filters glide to a new setting (a jump there would click in a loud tail).
    #[inline]
    fn glide(&mut self) {
        let to = if self.frozen { Coef { g: [1.0; N], kl: [0.0; N], h: [1.0; N], ..self.to } } else { self.to };
        if self.cur == to {
            return;
        }
        let mut far = 0f32;
        let mut go = |c: &mut f32, t: f32| {
            let d = t - *c;
            far = far.max(d.abs());
            *c += d * 0.04;
        };
        for i in 0..N {
            go(&mut self.cur.g[i], to.g[i]);
            go(&mut self.cur.kl[i], to.kl[i]);
            go(&mut self.cur.h[i], to.h[i]);
        }
        go(&mut self.cur.ah, to.ah);
        self.cur.norm = to.norm;
        if far < 1e-6 {
            self.cur = to;
        }
    }

    #[inline(always)]
    fn read_run(&self, d: Dl, back: usize) -> [f32; RUN] {
        let at = self.w.wrapping_sub(back) & d.mask;
        let line = &self.buf[d.off..d.off + d.mask + 1];
        match line[at..].first_chunk() {
            Some(c) => *c,
            None => std::array::from_fn(|i| line[(at + i) & d.mask]),
        }
    }

    #[inline(always)]
    fn push_run(&mut self, d: Dl, x: &[f32; RUN], n: usize) {
        let at = self.w & d.mask;
        let line = &mut self.buf[d.off..d.off + d.mask + 1];
        if at + n <= line.len() {
            line[at..at + n].copy_from_slice(&x[..n]);
        } else {
            x[..n].iter().enumerate().for_each(|(i, x)| line[(at + i) & d.mask] = *x);
        }
    }

    /// Up to sixteen frames, starting on the grid or inside one of its runs.
    fn run(&mut self, io: &mut [f32], n: usize) {
        if self.w % RUN == 0 {
            self.glide();
        }
        // On the way in: bass out, tone, and the tank's share by the decay.
        let mut ch = [[0f32; RUN]; N];
        let mut norm = [0f32; RUN];
        let (mut xl, mut xr) = ([0f32; RUN], [0f32; RUN]);
        let holding = self.frozen || self.hold > 0.0;
        let mut hold = [0f32; RUN];
        for (i, f) in io.chunks_exact(2).enumerate() {
            let mut y = [0f32; 2];
            for c in 0..2 {
                let x = if f[c].abs() < 64.0 { f[c] } else { 0.0 }; // (and not a NaN)
                let z = &mut self.fz[c];
                z[0] = flush(z[0] + self.hp_a * (x - z[0]));
                let x = x - z[0];
                z[1] = flush(z[1] + self.hp_a * (x - z[1]));
                let x = x - z[1];
                z[2] = flush(z[2] + self.lp_a * (x - z[2]));
                y[c] = z[2];
            }
            if holding {
                self.hold = (self.hold + if self.frozen { self.hold_step } else { -self.hold_step }).clamp(0.0, 1.0);
                hold[i] = self.hold * self.hold * (3.0 - 2.0 * self.hold);
                // (The way in shuts in a third of the time.)
                let shut = (3.0 * self.hold).min(1.0);
                let open = 1.0 - shut * shut * (3.0 - 2.0 * shut);
                y = [y[0] * open, y[1] * open];
            }
            (xl[i], xr[i]) = (y[0], y[1]);
            self.norm += self.norm_a * (self.cur.norm - self.norm);
            norm[i] = self.norm;
        }
        for c in 0..N {
            ch[c] = if c % 2 == 0 { xl } else { xr };
        }
        // Diffusion: delay every channel by its own time, mix them all, flip some.
        let scale = 1.0 / (N as f32).sqrt();
        for s in 0..STEPS {
            for c in 0..N {
                let d = self.diff[s][c];
                let out = self.read_run(d, d.len);
                self.push_run(d, &ch[c], n);
                ch[c] = out;
            }
            hadamard(&mut ch);
            for c in 0..N {
                let g = scale * self.flip[s][c];
                ch[c].iter_mut().for_each(|x| *x *= g);
            }
        }
        // Out of the tank: every line at a slowly drifting delay.
        let mut o = [[0f32; RUN]; N];
        for c in 0..N {
            let d = self.tank[c];
            let (m, line) = (c, &self.buf[d.off..d.off + d.mask + 1]);
            // [perf] Where and how far between two frames, all sixteen at once (plain arithmetic the compiler
            // vectorises); then the reads. (Frames past `n` read older, valid memory and are not used.)
            let (mut at, mut t) = ([0usize; RUN], [0f32; RUN]);
            let (ph, inc, len, drift, w) = (self.ph[m], self.inc[m], d.len as f32, self.drift * 4.0, self.w);
            for i in 0..RUN {
                let p = ph.wrapping_add(inc.wrapping_mul(i as u32)) as i32 as f32 * (1.0 / 2147483648.0);
                let back = len + drift * (p * (1.0 - p.abs()));
                let whole = back as u32;
                t[i] = back - whole as f32;
                at[i] = (w + i).wrapping_sub(whole as usize) & d.mask;
            }
            for i in 0..RUN {
                let (a, b) = (line[at[i]], line[at[i].wrapping_sub(1) & d.mask]);
                o[c][i] = a + (b - a) * t[i];
            }
            self.ph[m] = self.ph[m].wrapping_add(self.inc[m].wrapping_mul(n as u32));
        }
        // Out: the tank on alternate lines left and right, and the first reflections beside it.
        let g = OUT * 0.5;
        for (i, f) in io.chunks_exact_mut(2).enumerate() {
            let l = o[0][i] + o[2][i] + o[4][i] + o[6][i] + EARLY * (ch[0][i] + ch[2][i] + ch[4][i] + ch[6][i]);
            // (Lines 3 and 7 turned over: see `cross` below.)
            let r = o[1][i] - o[3][i] + o[5][i] - o[7][i] + EARLY * (ch[1][i] + ch[3][i] + ch[5][i] + ch[7][i]);
            (f[0], f[1]) = (flush(l * g), flush(r * g));
        }
        // Frozen: what goes round is read at each line's own whole length.
        if holding {
            for c in 0..N {
                let d = self.tank[c];
                let fixed = self.read_run(d, d.len);
                for i in 0..n {
                    o[c][i] += (fixed[i] - o[c][i]) * hold[i];
                }
            }
        }
        // Around: mix, decay by frequency, and what came in on top.
        hadamard(&mut o);
        cross(&mut o);
        let c = self.cur;
        let (al, ah) = (V4::splat(self.al), V4::splat(c.ah));
        for k in 0..2 {
            let q = 4 * k;
            let (g, kl, h) = (V4::load(&c.g[q..]), V4::load(&c.kl[q..]), V4::load(&c.h[q..]));
            let g = g * V4::splat(scale);
            let (mut lo, mut hi) = (V4::load(&self.lo[q..]), V4::load(&self.hi[q..]));
            for i in 0..n {
                let v = V4::new([o[q][i], o[q + 1][i], o[q + 2][i], o[q + 3][i]]) * g;
                lo = (lo + al * (v - lo)).flush();
                let v = v - kl * lo;
                hi = (hi + ah * (v - hi)).flush();
                let v = hi + h * (v - hi);
                let x = V4::new([ch[q][i], ch[q + 1][i], ch[q + 2][i], ch[q + 3][i]]) * V4::splat(norm[i]);
                let y = (v + x).flush().array();
                (o[q][i], o[q + 1][i], o[q + 2][i], o[q + 3][i]) = (y[0], y[1], y[2], y[3]);
            }
            lo.store(&mut self.lo[q..]);
            hi.store(&mut self.hi[q..]);
        }
        for c in 0..N {
            self.push_run(self.tank[c], &o[c], n);
        }
        self.w = self.w.wrapping_add(n);
    }
}

/// The 8 x 8 Hadamard mix (not scaled), sixteen frames side by side.
#[inline(always)]
fn hadamard(x: &mut [[f32; RUN]; N]) {
    for step in [1, 2, 4] {
        for j in 0..N {
            if j & step == 0 {
                for i in 0..RUN {
                    let (a, b) = (x[j][i], x[j + step][i]);
                    x[j][i] = a + b;
                    x[j + step][i] = a - b;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fx::kit::Rng;

    fn impulse(sr: f32, rt: f32, tone: f32, secs: f32) -> Vec<f32> {
        let mut v = Reverb::new(sr);
        v.set(rt, tone);
        v.clear();
        v.used = true;
        let mut y = vec![0f32; 2 * (secs * sr) as usize];
        y[0] = 1.0;
        y[1] = 1.0;
        v.process(&mut y);
        y
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    /// The decay is what was asked for, at every rate.
    #[test]
    fn decays_as_set() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            for rt in [0.5f32, 2.0, 6.0] {
                let y = impulse(sr, rt, 0.0, rt * 0.9);
                let at = |t: f32| {
                    let i = 2 * (t * sr) as usize;
                    20.0 * rms(&y[i..i + 2 * (0.1 * rt * sr) as usize]).log10()
                };
                // From 0.3 to 0.7 of the time: 0.4 of the 60 dB (mostly mids; the lows and highs go sooner).
                let drop = at(0.3 * rt) - at(0.7 * rt);
                assert!((22.0..34.0).contains(&drop), "{sr} Hz, {rt} s: {drop:.1} dB over 0.4 of it");
            }
        }
    }

    /// The same whatever the block sizes.
    #[test]
    fn blocks_do_not_matter() {
        let (mut a, mut b) = (Reverb::new(48000.0), Reverb::new(48000.0));
        let mut rng = Rng::new(5);
        let x: Vec<f32> = (0..2 * 20000).map(|_| rng.next() * 0.5).collect();
        let (mut ya, mut yb) = (x.clone(), x.clone());
        a.process(&mut ya);
        let mut at = 0;
        let mut k = 0;
        while at < yb.len() {
            let n = (2 * [1, 7, 16, 33, 64, 5, 480, 2048][k % 8]).min(yb.len() - at);
            b.process(&mut yb[at..at + n]);
            at += n;
            k += 1;
        }
        assert!(ya.iter().zip(&yb).all(|(a, b)| a.to_bits() == b.to_bits()));
    }

    /// A click becomes a dense cloud at once: 50 ms in, no 2 ms stretch of the tail is empty, and no
    /// single echo stands far out of it (a thin reverb is a string of separate echoes there).
    #[test]
    fn dense_from_the_start() {
        let y = impulse(48000.0, 3.0, 0.0, 0.4);
        let l: Vec<f32> = y.chunks(2).map(|f| f[0]).collect();
        let part = &l[2400..12000];
        let all = rms(part);
        let quiet = part.chunks(96).filter(|c| rms(c) < 0.15 * all).count();
        let at: Vec<usize> = part.chunks(96).enumerate().filter(|(_, c)| rms(c) < 0.15 * all).map(|(i, _)| 50 + 2 * i).collect();
        assert!(quiet == 0, "{quiet} empty 2 ms stretches, at {at:?} ms");
        let crest = part.iter().fold(0f32, |m, v| m.max(v.abs())) / all;
        assert!(crest < 8.0, "crest {crest:.1}");
    }

    /// Fades to true silence, and nothing ever runs away or turns NaN at the extremes.
    #[test]
    fn silent_in_the_end_and_tame() {
        let mut v = Reverb::new(48000.0);
        let mut rng = Rng::new(9);
        let mut peak = 0f32;
        for k in 0..400 {
            v.set([0.2, 20.0, f32::NAN, 3.0][k % 4], [-1.0, 1.0, 0.0][k % 3]);
            v.set_input([20.0, 4000.0][k % 2], [300.0, 20000.0][k % 2]);
            let mut b: Vec<f32> = (0..960).map(|i| if k == 77 && i == 5 { f32::NAN } else { rng.next() }).collect();
            v.process(&mut b);
            assert!(b.iter().all(|x| x.is_finite()));
            peak = b.iter().fold(peak, |m, x| m.max(x.abs()));
        }
        assert!(peak < 4.0, "peak {peak}");
        v.set(0.5, 0.0);
        let mut b = vec![0f32; 2 * 48000 * 12];
        v.process(&mut b);
        assert!(b[b.len() - 9600..].iter().all(|x| *x == 0.0), "not silent after 12 s of a 0.5 s room");
    }

    /// Wide, and still there in mono: left and right of the tail are nearly unrelated, and the mono
    /// sum keeps the level (no cancelling).
    #[test]
    fn wide_and_mono_safe() {
        let mut v = Reverb::new(48000.0);
        let mut rng = Rng::new(3);
        let mut b: Vec<f32> = (0..2 * 96000).flat_map(|_| [rng.next(); 1]).collect();
        for f in b.chunks_mut(2) {
            f[1] = f[0]; // a mono source
        }
        v.process(&mut b);
        let t = &b[2 * 24000..];
        let (mut ll, mut rr, mut lr) = (0f64, 0f64, 0f64);
        for f in t.chunks(2) {
            ll += (f[0] * f[0]) as f64;
            rr += (f[1] * f[1]) as f64;
            lr += (f[0] * f[1]) as f64;
        }
        let corr = lr / (ll * rr).sqrt();
        assert!(corr.abs() < 0.25, "left/right correlation {corr:.2}");
        let mono = 10.0 * ((ll + rr + 2.0 * lr) / 2.0 / (ll + rr)).log10();
        assert!(mono > -4.0, "mono sum {mono:.1} dB next to stereo (unrelated sides give -3)");
        assert!((10.0 * (ll / rr).log10()).abs() < 1.0, "left and right levels differ");
    }

    /// On steady sound the wet level is the same from a quarter-beat room to a long hall (within 1.5 dB).
    #[test]
    fn level_steady_across_decays() {
        let mut rng = Rng::new(11);
        let noise: Vec<f32> = (0..2 * 48000 * 14).map(|_| rng.next() * 0.25).collect();
        let lv: Vec<f32> = [0.3f32, 1.0, 4.0]
            .iter()
            .map(|rt| {
                let mut v = Reverb::new(48000.0);
                v.set(*rt, 0.0);
                let mut y = noise.clone();
                v.process(&mut y);
                20.0 * rms(&y[y.len() - 2 * 48000 * 2..]).log10()
            })
            .collect();
        let (lo, hi) = (lv.iter().cloned().fold(f32::MAX, f32::min), lv.iter().cloned().fold(f32::MIN, f32::max));
        assert!(hi - lo < 1.5, "{lv:?} dB");
    }

    /// Numbers for the report (not a pass/fail): `cargo test ... --lib fx::reverb::tests::report -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn report() {
        use crate::fx::kit::Reverb as Old;
        let sr = 48000.0f32;
        let old_ir = |rt: f32, secs: f32| {
            let mut v = Old::new(sr);
            v.set(rt, 0.35);
            let mut y = vec![0f32; 2 * (secs * sr) as usize];
            for (i, f) in y.chunks_mut(2).enumerate() {
                let x = if i == 0 { 1.0 } else { 0.0 };
                f.copy_from_slice(&v.tick(x, x));
            }
            y
        };
        let left = |y: &[f32]| y.chunks(2).map(|f| f[0]).collect::<Vec<f32>>();
        // Echo density (Abel & Huang): share of samples outside one sigma, next to a Gaussian's (1 = fully dense).
        let density = |l: &[f32], t0: f32| {
            let w = &l[(t0 * sr) as usize..(t0 * sr) as usize + 960];
            let s = rms(w);
            w.iter().filter(|v| v.abs() > s).count() as f32 / 960.0 / 0.3173
        };
        // How peaky the tail's spectrum is: 400..600 Hz in 0.25 Hz steps over 1..4 s of a 6 s decay.
        let peaky = |l: &[f32], f0: f32| {
            let seg = &l[48000..4 * 48000];
            let mut p = vec![];
            for k in 0..800 {
                let w = 2.0 * std::f64::consts::PI * (f0 as f64 + 0.25 * k as f64) / sr as f64;
                let (mut re, mut im) = (0f64, 0f64);
                for (i, v) in seg.iter().enumerate() {
                    let win = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / seg.len() as f64).cos();
                    re += *v as f64 * win * (w * i as f64).cos();
                    im += *v as f64 * win * (w * i as f64).sin();
                }
                p.push(re * re + im * im);
            }
            let mean = p.iter().sum::<f64>() / 800.0;
            let geo = (p.iter().map(|v| v.ln()).sum::<f64>() / 800.0).exp();
            let max = p.iter().cloned().fold(0.0, f64::max);
            (10.0 * (max / mean).log10(), 10.0 * (geo / mean).log10())
        };
        for (name, ir) in [("old", left(&old_ir(6.0, 4.1))), ("new", left(&impulse(sr, 6.0, 0.0, 4.1)))] {
            let d: Vec<String> = [0.01, 0.03, 0.06, 0.1, 0.2, 0.4].iter().map(|t| format!("{:.2}", density(&ir, *t))).collect();
            println!("{name}: echo density at 10/30/60/100/200/400 ms: {}", d.join(" "));
            for f0 in [400.0, 2000.0] {
                let (pk, flat) = peaky(&ir, f0);
                println!("{name}: tail spectrum {f0}..+200 Hz: highest peak {pk:.1} dB over the mean, flatness {flat:.1} dB (noise: about 8 and -2.5)");
            }
        }
        // Level on steady noise by decay time, and the first 100 ms of it.
        let mut rng = Rng::new(11);
        let noise: Vec<f32> = (0..2 * 48000 * 30).map(|_| rng.next() * 0.25).collect();
        let dry = rms(&noise);
        for rt in [0.3f32, 0.47, 0.94, 1.9, 3.75, 7.5, 12.0] {
            let mut o = Old::new(sr);
            o.set(rt.max(0.4), 0.35);
            let mut hp = crate::fx::kit::OnePole::new(170.0, sr);
            let mut yo = noise.clone();
            for f in yo.chunks_mut(2) {
                let w = o.tick(hp.hp(0, f[0]), hp.hp(1, f[1]));
                f.copy_from_slice(&w);
            }
            let mut v = Reverb::new(sr);
            v.set(rt, 0.0);
            let mut yn = noise.clone();
            v.process(&mut yn);
            let db = |y: &[f32]| 20.0 * (rms(&y[y.len() - 2 * 48000 * 4..]) / dry).log10();
            let early = |y: &[f32]| 20.0 * (rms(&y[..9600]) / dry).log10();
            println!("rt {rt:5.2} s: steady wet level old {:6.1} dB, new {:6.1} dB; first 100 ms old {:6.1}, new {:6.1}", db(&yo), db(&yn), early(&yo), early(&yn));
        }
        // A steady 1 kHz tone through it: how far the pitch is smeared (width of the line at -20 dB).
        // Cost.
        for (name, f) in [("old", 0), ("new", 1)] {
            let (mut o, mut v) = (Old::new(sr), Reverb::new(sr));
            let mut best = f64::MAX;
            for _ in 0..7 {
                let mut b: Vec<f32> = noise[..2 * 48000].to_vec();
                let t = std::time::Instant::now();
                if f == 0 {
                    for c in b.chunks_exact_mut(32) {
                        o.run(c.try_into().unwrap());
                    }
                } else {
                    for c in b.chunks_mut(2 * 256) {
                        v.process(c);
                    }
                }
                best = best.min(t.elapsed().as_secs_f64());
                std::hint::black_box(&b);
            }
            println!("{name}: {:.1} ns/frame = {:.3} % of a core at 48 kHz", best * 1e9 / 48000.0, best * 100.0);
        }
    }
}
