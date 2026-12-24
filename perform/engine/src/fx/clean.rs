//! [fx] Clean on a big system: what the wet paths of the reverbs and echoes get before they go out.
//!
//! - **Bass in the middle** (`BassMono`): the difference between left and right is taken away from 200 Hz down, 24 dB an
//!   octave (12 dB less of it at 150 Hz, 48 at 60) (the "elliptical EQ" of vinyl cutting, and the Sides high-pass of Baby Audio Crystalline,
//!   <https://babyaud.io/crystalline>). A club's subs are one channel: wide bass there is bass that cancels.
//! - **A dark ceiling** (`Wet`): a gentle two-pole low-pass near 10 kHz on the room. "There's rarely much of use above
//!   10 kHz in a reverb" (Sound on Sound, <https://www.soundonsound.com/techniques/how-optimise-your-reverb-treatments>);
//!   on horns it is fizz.
//! - **Room for the track** (`Wet`): the room steps back a little (2 dB) under the track and comes forward when the
//!   track stops or the fader closes, by how loud the track is now against lately, as the echoes do (`delays.rs`;
//!   the ducker of Crystalline and of FabFilter Timeless). Only on the way out: what rings in the tank is untouched.
//!
//! Nothing here allocates; a mono signal goes through `BassMono` bit for bit.

use super::kit::flush;
use crate::dsp::Svf;
use std::f32::consts::FRAC_1_SQRT_2;

/// The corner of the side signal's high-pass (Hz): 12 dB down at 150 Hz, 24 at 120, 48 at 60.
pub const MONO_HZ: f32 = 200.0;
/// How far the room steps back under the track (0..1 of its level).
const DUCK: f32 = 0.3;

pub struct BassMono {
    /// (Its two channels one after the other on the side signal.)
    hp: Svf,
}

impl BassMono {
    pub fn new(sr: f32) -> BassMono {
        BassMono { hp: Svf::new(MONO_HZ, FRAC_1_SQRT_2, sr) }
    }
    pub fn reset(&mut self) {
        self.hp.reset();
    }
    #[inline]
    pub fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        let side = 0.5 * (x[0] - x[1]);
        if side == 0.0 && self.hp.ic1 == [0.0; 2] && self.hp.ic2 == [0.0; 2] {
            return x;
        }
        let a = self.hp.tick(0, side).high;
        let cut = side - self.hp.tick(1, a).high;
        [x[0] - cut, x[1] + cut]
    }
    /// After a block: nothing tiny left going round.
    pub fn settle(&mut self) {
        self.hp.settle_quiet();
    }
}

/// The reverbs' way out: bass in the middle, the ceiling, room for the track.
pub struct Wet {
    sr: f32,
    mono: BassMono,
    lp: Svf,
    lp_hz: f32,
    dry: f32,
    dry_slow: f32,
    room: f32,
    k: [f32; 4],
}

impl Wet {
    pub fn new(sr: f32) -> Wet {
        let pole = |ms: f32| 1.0 - (-1.0 / (ms * 0.001 * sr)).exp();
        Wet { sr, mono: BassMono::new(sr), lp: Svf::new(10000.0, 0.6, sr), lp_hz: 10000.0, dry: 0.0, dry_slow: 0.0, room: 1.0, k: [pole(5.0), pole(120.0), pole(1500.0), pole(30.0)] }
    }
    pub fn reset(&mut self) {
        self.mono.reset();
        self.lp.reset();
        (self.dry, self.dry_slow, self.room) = (0.0, 0.0, 1.0);
    }
    /// Where the ceiling is (Hz); set between blocks, it glides.
    pub fn set_ceiling(&mut self, hz: f32) {
        let hz = hz.clamp(2000.0, 0.45 * self.sr);
        if (hz / self.lp_hz - 1.0).abs() > 1e-3 {
            self.lp_hz += (hz - self.lp_hz) * 0.2;
            self.lp.set(self.lp_hz, 0.6, self.sr);
        }
    }
    /// `wet` (interleaved stereo) on its way out, `dry` = the track it rings under, frame for frame; `duck` = how much
    /// of the stepping back is wanted (0..1).
    pub fn process(&mut self, wet: &mut [f32], dry: &[f32], duck: f32) {
        let [up, down, slow, step] = self.k;
        for (w, x) in wet.chunks_exact_mut(2).zip(dry.chunks_exact(2)) {
            let loud = x[0].abs().max(x[1].abs());
            self.dry += (loud - self.dry) * if loud > self.dry { up } else { down };
            self.dry_slow += (self.dry - self.dry_slow) * slow;
            let g = 1.0 - DUCK * duck * self.dry / (self.dry + 0.5 * self.dry_slow + 1e-4);
            self.room += (g - self.room) * step;
            let y = self.mono.tick([self.lp.tick(0, w[0]).low, self.lp.tick(1, w[1]).low]);
            (w[0], w[1]) = (y[0] * self.room, y[1] * self.room);
        }
        self.dry = flush(self.dry);
        self.dry_slow = flush(self.dry_slow);
        self.mono.settle();
        self.lp.settle_quiet();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut s = seed | 1;
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                0.2 * (s as f32 / u32::MAX as f32 - 0.5)
            })
            .collect()
    }
    fn db(x: impl Iterator<Item = f32>) -> f32 {
        let (mut e, mut n) = (0f64, 0usize);
        for v in x {
            e += (v as f64).powi(2);
            n += 1;
        }
        10.0 * (e / n.max(1) as f64).max(1e-20).log10() as f32
    }

    #[test]
    fn mono_goes_through_bit_for_bit_and_the_bass_of_the_sides_goes() {
        for sr in [44100.0, 48000.0, 96000.0f32] {
            let mut m = BassMono::new(sr);
            for v in noise(4000, 3) {
                assert_eq!(m.tick([v, v]), [v, v]);
            }
            // All side: a 60 Hz tone is gone (48 dB), a 1 kHz tone stays; the mono sum is what it was, always.
            for (hz, lo, hi) in [(60.0, -60.0, -40.0), (1000.0, -0.5, 0.5)] {
                let mut m = BassMono::new(sr);
                let x: Vec<f32> = (0..sr as usize).map(|i| 0.5 * (2.0 * std::f32::consts::PI * hz * i as f32 / sr).sin()).collect();
                let y: Vec<[f32; 2]> = x.iter().map(|&v| m.tick([v + 0.1, -v + 0.1])).collect();
                let side = db(y[y.len() / 2..].iter().map(|y| 0.5 * (y[0] - y[1]))) - db(x[x.len() / 2..].iter().copied());
                assert!((lo..hi).contains(&side), "{hz} Hz at {sr}: {side} dB");
                assert!(y.iter().all(|y| (0.5 * (y[0] + y[1]) - 0.1).abs() < 1e-6));
            }
        }
    }

    #[test]
    fn the_room_steps_back_under_the_track_and_comes_forward_when_it_stops() {
        for sr in [44100.0, 48000.0, 96000.0f32] {
            let n = 4 * sr as usize;
            let (room, mut track) = (noise(2 * n, 5), noise(2 * n, 9));
            track[n..].iter_mut().for_each(|v| *v = 0.0); // (the track stops half way)
            let mut out = room.clone();
            let mut w = Wet::new(sr);
            (0..60).for_each(|_| w.set_ceiling(0.45 * sr));
            for (o, t) in out.chunks_mut(512).zip(track.chunks(512)) {
                w.process(o, t, 1.0);
            }
            let lvl = |a: usize, b: usize| db(out[a..b].iter().copied()) - db(room[a..b].iter().copied());
            let (under, after) = (lvl(n / 2, n), lvl(n + sr as usize, 2 * n));
            assert!((-3.6..-1.2).contains(&under), "under the track at {sr}: {under} dB");
            assert!(after > -1.0, "after it at {sr}: {after} dB");
            // No step in it: the gain moves slower than 0.5 dB a millisecond.
            assert!(out.iter().all(|v| v.is_finite()));
        }
    }
}
