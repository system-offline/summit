//! Single-authority gain and smoother bank for `Core`.
//!
//! `GainBank::advance(&mut self, n)` steps every mixer/channel/cue/crossfader smoother EXACTLY
//! ONCE per block and returns a `BlockGains<'_>` that borrows `&self` immutably, so attempting
//! to advance smoothers a second time within the same render block is rejected at compile time.

use crate::command::{CrossfaderCurve, FaderCurve, XfSide, DECKS};
use crate::core::MAX_BLOCK;
use crate::dsp::{channel_fader_gain, crossfader_gains_with, fader_gain, Smooth};

/// Immutable view of per-frame gains for the current render block.
pub(crate) struct BlockGains<'a> {
    n: usize,
    gbuf: &'a [f32],
    pbuf: &'a [f32],
    mpar: &'a [f32],
    pub headroom_active: bool,
    pub master_cue_active: bool,
    pub xf_assign: &'a [XfSide; DECKS],
}

impl<'a> BlockGains<'a> {
    #[inline]
    pub fn ch(&self, d: usize) -> &'a [f32] {
        &self.gbuf[d * MAX_BLOCK..d * MAX_BLOCK + self.n]
    }
    #[inline]
    pub fn pfl(&self, d: usize) -> &'a [f32] {
        &self.pbuf[d * MAX_BLOCK..d * MAX_BLOCK + self.n]
    }
    #[inline]
    pub fn master(&self) -> &'a [f32] {
        &self.mpar[..self.n]
    }
    #[inline]
    pub fn hp(&self) -> &'a [f32] {
        &self.mpar[MAX_BLOCK..MAX_BLOCK + self.n]
    }
    #[inline]
    pub fn cue_mix(&self) -> &'a [f32] {
        &self.mpar[2 * MAX_BLOCK..2 * MAX_BLOCK + self.n]
    }
    #[inline]
    pub fn split(&self) -> &'a [f32] {
        &self.mpar[3 * MAX_BLOCK..3 * MAX_BLOCK + self.n]
    }
    #[inline]
    pub fn headroom(&self) -> &'a [f32] {
        &self.mpar[4 * MAX_BLOCK..4 * MAX_BLOCK + self.n]
    }
    #[inline]
    pub fn master_cue(&self) -> &'a [f32] {
        &self.mpar[5 * MAX_BLOCK..5 * MAX_BLOCK + self.n]
    }
}

pub(crate) struct GainBank {
    pub xf_s: [Smooth; 2],
    pub xf_on: [[Smooth; 3]; DECKS],
    pub xf_assign: [XfSide; DECKS],
    pub master_s: Smooth,
    pub hp_s: Smooth,
    pub cue_mix_s: Smooth,
    pub split_s: Smooth,
    pub headroom_s: Smooth,
    pub master_cue_s: Smooth,
    pub vol_s: [Smooth; DECKS],
    pub pfl_s: [Smooth; DECKS],
    gbuf: Vec<f32>,
    pbuf: Vec<f32>,
    mpar: Vec<f32>,
    xa: Vec<f32>,
    xb: Vec<f32>,
}

impl GainBank {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate as f32;
        let (xa, xb) = crossfader_gains_with(0.5, CrossfaderCurve::Constant, 0.02, false, false);
        Self {
            xf_s: [Smooth::new(xa, sr, 8.0), Smooth::new(xb, sr, 8.0)],
            xf_on: std::array::from_fn(|d| {
                std::array::from_fn(|s| Smooth::new((s == if d % 2 == 0 { 0 } else { 2 }) as u8 as f32, sr, 4.0))
            }),
            xf_assign: std::array::from_fn(|d| if d % 2 == 0 { XfSide::A } else { XfSide::B }),
            master_s: Smooth::new(fader_gain(0.8), sr, 8.0),
            hp_s: Smooth::new(fader_gain(0.8), sr, 8.0),
            cue_mix_s: Smooth::new(0.5, sr, 8.0),
            split_s: Smooth::new(0.0, sr, 10.0),
            headroom_s: Smooth::new(1.0, sr, 8.0),
            master_cue_s: Smooth::new(0.0, sr, 8.0),
            vol_s: std::array::from_fn(|_| Smooth::new(fader_gain(1.0), sr, 8.0)),
            pfl_s: std::array::from_fn(|_| Smooth::new(0.0, sr, 8.0)),
            gbuf: vec![0.0; DECKS * MAX_BLOCK],
            pbuf: vec![0.0; DECKS * MAX_BLOCK],
            mpar: vec![0.0; 6 * MAX_BLOCK],
            xa: vec![0.0; MAX_BLOCK],
            xb: vec![0.0; MAX_BLOCK],
        }
    }

    #[inline]
    pub fn last_ch_gain(&self, d: usize) -> f32 {
        self.gbuf[d * MAX_BLOCK]
    }

    #[inline]
    pub fn set_volume(&mut self, d: usize, v: f64, curve: FaderCurve) {
        self.vol_s[d].set(channel_fader_gain(v, curve));
    }

    #[inline]
    pub fn set_pfl(&mut self, d: usize, on: bool) {
        self.pfl_s[d].set(if on { 1.0 } else { 0.0 });
    }

    #[inline]
    pub fn set_xf_assign(&mut self, d: usize, side: XfSide) {
        self.xf_assign[d] = side;
        let to = [XfSide::A, XfSide::Thru, XfSide::B].map(|s| (s == side) as u8 as f32);
        self.xf_on[d].iter_mut().zip(to).for_each(|(s, to)| s.set(to));
    }

    #[inline]
    pub fn set_crossfader(&mut self, value: f64, curve: CrossfaderCurve, cut_lag: f64, reverse: bool, disable: bool) {
        let (a, b) = crossfader_gains_with(value, curve, cut_lag, reverse, disable);
        self.xf_s[0].set(a);
        self.xf_s[1].set(b);
    }

    #[inline]
    pub fn set_xf_time(&mut self, sr: f32, ms: f32) {
        self.xf_s[0].set_time(sr, ms);
        self.xf_s[1].set_time(sr, ms);
    }

    /// Step all smoothers once for a block of `n` frames and return an immutable view borrowing `&self`.
    pub fn advance(&mut self, n: usize) -> BlockGains<'_> {
        let mb = MAX_BLOCK;
        debug_assert!(n <= mb);
        self.xf_s[0].fill(&mut self.xa[..n]);
        self.xf_s[1].fill(&mut self.xb[..n]);
        for d in 0..DECKS {
            let g = &mut self.gbuf[d * mb..d * mb + n];
            self.vol_s[d].fill(g);
            self.pfl_s[d].fill(&mut self.pbuf[d * mb..d * mb + n]);
            if self.xf_on[d].iter().any(|s| !s.settled()) {
                for ((g, a), b) in g.iter_mut().zip(&self.xa[..n]).zip(&self.xb[..n]) {
                    let [wa, wt, wb] = &mut self.xf_on[d];
                    *g *= wa.next() * a + wt.next() + wb.next() * b;
                }
                continue;
            }
            let x: &[f32] = match self.xf_assign[d] {
                XfSide::A => &self.xa[..n],
                XfSide::Thru => continue,
                XfSide::B => &self.xb[..n],
            };
            for (g, x) in g.iter_mut().zip(x) {
                *g *= x;
            }
        }
        // Capture activity before advancing so the final block of a ramp finishing at 1.0/0.0 still applies.
        let headroom_active = !self.headroom_s.settled() || self.headroom_s.value != 1.0;
        let master_cue_active = !self.master_cue_s.settled() || self.master_cue_s.value > 0.0;
        for (k, s) in [
            &mut self.master_s,
            &mut self.hp_s,
            &mut self.cue_mix_s,
            &mut self.split_s,
            &mut self.headroom_s,
            &mut self.master_cue_s,
        ]
        .into_iter()
        .enumerate()
        {
            s.fill(&mut self.mpar[k * mb..k * mb + n]);
        }
        BlockGains {
            n,
            gbuf: &self.gbuf,
            pbuf: &self.pbuf,
            mpar: &self.mpar,
            headroom_active,
            master_cue_active,
            xf_assign: &self.xf_assign,
        }
    }
}
