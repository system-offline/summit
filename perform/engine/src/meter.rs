//! [fidelity] Real-time meters for the fidelity ledger: BS.1770-4 true peak per channel (the four
//! decks, after their EQ/filter and before the fader, like a DJM channel meter) and on the master bus,
//! inter-sample overs, soft-clip ("limiter") engagement on the device output, samples over full
//! scale on the master (they clip in an integer recording), and master LUFS momentary / short-term.
//!
//! Real-time safe: fixed arrays, no allocation, no locks. Cost: 48 multiply-adds per channel per
//! sample (4 phases × 12 taps, vectorised across the phases), two biquads per master channel, and a
//! per-block summary. Decks that are empty or silent are skipped. Measured in `tests/fidelity.rs`.
//!
//! History is kept in one-second buckets (a ring of [`BUCKETS`]), so the ledger can say "over the last
//! 10 s / 60 s".

use crate::simd::V4;

/// ITU-R BS.1770-4 Annex 2 interpolation filter (4 phases × 12 taps; same table as
/// `summit_analysis::fidelity::BS1770_TP`, checked by a test).
pub const BS1770_TP: [[f32; 12]; 4] = [
    [0.0017089843750, 0.0109863281250, -0.0196533203125, 0.0332031250000, -0.0594482421875, 0.1373291015625, 0.9721679687500, -0.1022949218750, 0.0476074218750, -0.0266113281250, 0.0148925781250, -0.0083007812500],
    [-0.0291748046875, 0.0292968750000, -0.0517578125000, 0.0891113281250, -0.1665039062500, 0.4650878906250, 0.7797851562500, -0.2003173828125, 0.1015625000000, -0.0582275390625, 0.0330810546875, -0.0189208984375],
    [-0.0189208984375, 0.0330810546875, -0.0582275390625, 0.1015625000000, -0.2003173828125, 0.7797851562500, 0.4650878906250, -0.1665039062500, 0.0891113281250, -0.0517578125000, 0.0292968750000, -0.0291748046875],
    [-0.0083007812500, 0.0148925781250, -0.0266113281250, 0.0476074218750, -0.1022949218750, 0.9721679687500, 0.1373291015625, -0.0594482421875, 0.0332031250000, -0.0196533203125, 0.0109863281250, 0.0017089843750],
];

/// One-second buckets kept.
pub const BUCKETS: usize = 60;
/// Meter channels: decks 0..DECKS-1, then the master bus (slot `MASTER`, the last one).
pub const METERS: usize = crate::command::DECKS + 1;
pub const MASTER: usize = METERS - 1;

/// Coefficients laid out [tap][phase], reversed in time: y[p] = Σ_j K[j][p] · window[j] with the window
/// oldest → newest. The inner loop over 4 phases is one SIMD multiply-add per tap.
const fn kernel() -> [[f32; 4]; 12] {
    let mut k = [[0f32; 4]; 12];
    let mut j = 0;
    while j < 12 {
        let mut p = 0;
        while p < 4 {
            k[j][p] = BS1770_TP[p][11 - j];
            p += 1;
        }
        j += 1;
    }
    k
}
const K: [[f32; 4]; 12] = kernel();

/// Stereo BS.1770 true-peak interpolator.
#[derive(Clone, Copy)]
pub struct TruePeak {
    /// Doubled ring per channel: sample i is written at `pos` and `pos + 12`, so the last 12 samples
    /// are always the contiguous slice `[pos + 1, pos + 13)`.
    hist: [[f32; 24]; 2],
    pos: usize,
}

impl Default for TruePeak {
    fn default() -> Self {
        TruePeak { hist: [[0.0; 24]; 2], pos: 0 }
    }
}

impl TruePeak {
    /// Push one stereo frame; returns the largest |oversampled value| of the four phases, both channels.
    #[inline(always)]
    pub fn push(&mut self, l: f32, r: f32) -> f32 {
        self.pos = if self.pos == 11 { 0 } else { self.pos + 1 };
        let p = self.pos;
        let mut m = 0f32;
        for (c, x) in [l, r].into_iter().enumerate() {
            let h = &mut self.hist[c];
            h[p] = x;
            h[p + 12] = x;
            let w = &h[p + 1..p + 13];
            let mut acc = [0f32; 4];
            for j in 0..12 {
                let s = w[j];
                for q in 0..4 {
                    acc[q] += K[j][q] * s;
                }
            }
            for a in acc {
                m = m.max(a.abs());
            }
        }
        m
    }

    pub fn clear(&mut self) {
        *self = TruePeak::default();
    }
}

/// One second of one meter.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bucket {
    /// True peak, linear.
    pub tp: f32,
    /// Inter-sample overs (rising edges above 0 dBTP).
    pub overs: u32,
}

#[derive(Clone, Copy)]
struct Chan {
    /// The last 11 input samples per channel (the filter's history), oldest first.
    hist: [[f32; 11]; 2],
    over: bool,
    cur: Bucket,
    ring: [Bucket; BUCKETS],
    /// Silent last block (history cleared): skip until sound comes back.
    quiet: bool,
}

impl Default for Chan {
    fn default() -> Self {
        Chan { hist: [[0.0; 11]; 2], over: false, cur: Bucket::default(), ring: [Bucket::default(); BUCKETS], quiet: true }
    }
}

/// Block scratch for the true-peak filter: one channel's history + block, and the per-frame peak.
struct Scratch {
    x: Box<[f32]>,
    peak: Box<[f32]>,
}

impl Scratch {
    fn new() -> Scratch {
        let n = crate::core::MAX_BLOCK;
        Scratch { x: vec![0.0; n + 11].into_boxed_slice(), peak: vec![0.0; n].into_boxed_slice() }
    }
}

/// The most the oversampled signal can exceed the samples by (the largest Σ|tap| of a phase is 2.02).
const TP_WORST: f32 = 2.03;

/// |oversampled| maximum per frame of one channel into `peak[..n]` (max-ed with what is there).
/// [perf] Eight frames at a time, all taps of a phase in registers.
#[inline]
fn tp_block(s: &mut Scratch, n: usize) {
    let mut i = 0;
    while i + 8 <= n {
        let x: &[f32; 19] = s.x[i..].first_chunk().unwrap();
        let pk: &mut [f32; 8] = s.peak[i..].first_chunk_mut().unwrap();
        let mut m = [V4::load(&pk[..]), V4::load(&pk[4..])];
        for p in 0..4 {
            let mut y = [V4::splat(0.0); 2];
            for j in 0..12 {
                let k = V4::splat(K[j][p]);
                y[0] = y[0] + k * V4::load(&x[j..]);
                y[1] = y[1] + k * V4::load(&x[j + 4..]);
            }
            m = [m[0].max(y[0].abs()), m[1].max(y[1].abs())];
        }
        m[0].store(&mut pk[..]);
        m[1].store(&mut pk[4..]);
        i += 8;
    }
    for i in i..n {
        for p in 0..4 {
            let y = (0..12).fold(0f32, |y, j| y + K[j][p] * s.x[i + j]);
            s.peak[i] = s.peak[i].max(y.abs());
        }
    }
}

/// Master-only counters per second.
#[derive(Clone, Copy, Debug, Default)]
pub struct MasterBucket {
    /// Output frames where the soft clip engaged (|x| > 0.9 into `soft_clip`) and how many times it started.
    pub limited_frames: u32,
    pub limiter_events: u32,
    /// Master-bus samples above full scale (rising edges): clipped in a 16/24-bit recording.
    pub clip_events: u32,
    /// The most the limiter turned the master down (1 - gain).
    pub reduction: f32,
}

/// K-weighting biquad (direct form I, f32).
#[derive(Clone, Copy, Default)]
struct Bq {
    b: [f32; 3],
    a: [f32; 2],
    x: [[f32; 2]; 2],
    y: [[f32; 2]; 2],
}

impl Bq {
    #[inline(always)]
    fn tick(&mut self, c: usize, x: f32) -> f32 {
        let y = self.b[0] * x + self.b[1] * self.x[c][0] + self.b[2] * self.x[c][1] - self.a[0] * self.y[c][0] - self.a[1] * self.y[c][1];
        self.x[c] = [x, self.x[c][0]];
        self.y[c] = [y, self.y[c][0]];
        y
    }
}

/// [perf] `Bq` with both channels in one step (the first two lanes).
struct Bq2 {
    b: [V4; 3],
    a: [V4; 2],
    x: [V4; 2],
    y: [V4; 2],
}

impl Bq2 {
    fn new(q: &Bq) -> Bq2 {
        let st = |s: &[[f32; 2]; 2], k: usize| V4::pair([s[0][k], s[1][k]]);
        Bq2 { b: q.b.map(V4::splat), a: q.a.map(V4::splat), x: [st(&q.x, 0), st(&q.x, 1)], y: [st(&q.y, 0), st(&q.y, 1)] }
    }
    #[inline(always)]
    fn tick(&mut self, x: V4) -> V4 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1] - self.a[0] * self.y[0] - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
    fn keep(&self, q: &mut Bq) {
        for k in 0..2 {
            ([q.x[0][k], q.x[1][k]], [q.y[0][k], q.y[1][k]]) = (self.x[k].low2(), self.y[k].low2());
        }
    }
}

/// BS.1770 K-weighting for any rate (the analog prototypes, as libebur128 / summit_analysis::loudness).
fn k_weighting(fs: f64) -> (Bq, Bq) {
    let pi = std::f64::consts::PI;
    let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = (pi * f0 / fs).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Bq {
        b: [((vh + vb * k / q + k * k) / a0) as f32, (2.0 * (k * k - vh) / a0) as f32, ((vh - vb * k / q + k * k) / a0) as f32],
        a: [(2.0 * (k * k - 1.0) / a0) as f32, ((1.0 - k / q + k * k) / a0) as f32],
        ..Default::default()
    };
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = (pi * f0 / fs).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Bq { b: [1.0, -2.0, 1.0], a: [(2.0 * (k * k - 1.0) / a0) as f32, ((1.0 - k / q + k * k) / a0) as f32], ..Default::default() };
    (shelf, hp)
}

/// Stereo K-weighting (BS.1770), for loudness off the audio thread (the recording report).
pub struct KWeight {
    a: Bq,
    b: Bq,
}

impl KWeight {
    pub fn new(sample_rate: u32) -> KWeight {
        let (a, b) = k_weighting(sample_rate as f64);
        KWeight { a, b }
    }
    /// K-weighted energy of one stereo frame (sum of both channels' squares).
    #[inline]
    pub fn energy(&mut self, l: f32, r: f32) -> f32 {
        let yl = self.b.tick(0, self.a.tick(0, l));
        let yr = self.b.tick(1, self.a.tick(1, r));
        yl * yl + yr * yr
    }
}

/// What the UI and the ledger read (part of the `Snapshot`; plain data).
#[derive(Clone, Copy, Debug)]
pub struct MeterSnap {
    /// True peak, dBTP, over the last 10 s and 60 s (−∞ shown as −200), decks 0..3 then master.
    pub tp_10s: [f32; METERS],
    pub tp_60s: [f32; METERS],
    /// Inter-sample overs in the last 60 s.
    pub overs_60s: [u32; METERS],
    /// Seconds since the last master over (∞ = none in the last minute).
    pub master_last_over_s: f32,
    pub limiter_events_60s: u32,
    pub limited_ms_60s: f32,
    /// The limiter's gain reduction, dB (0 = untouched): now (the last 1-2 s) and the most in 60 s.
    pub gr_db: f32,
    pub gr_db_60s: f32,
    pub clip_events_60s: u32,
    /// Master loudness: momentary (400 ms) and short-term (3 s), LUFS (−200 = silence).
    pub lufs_m: f32,
    pub lufs_s: f32,
    /// Sample peak now, falling back with a 50 ms time constant (channel meters).
    pub level: [f32; METERS],
    /// The meters ran (false: turned off for a measurement).
    pub on: bool,
}

impl Default for MeterSnap {
    fn default() -> Self {
        MeterSnap {
            tp_10s: [-200.0; METERS],
            tp_60s: [-200.0; METERS],
            overs_60s: [0; METERS],
            master_last_over_s: f32::INFINITY,
            limiter_events_60s: 0,
            limited_ms_60s: 0.0,
            gr_db: 0.0,
            gr_db_60s: 0.0,
            clip_events_60s: 0,
            lufs_m: -200.0,
            lufs_s: -200.0,
            level: [0.0; METERS],
            on: false,
        }
    }
}

fn dbf(x: f32) -> f32 {
    if x <= 1e-10 {
        -200.0
    } else {
        20.0 * x.log10()
    }
}

/// All meters, owned by the `Core` (audio thread).
pub struct Meters {
    sr: f32,
    pub on: bool,
    ch: [Chan; METERS],
    level: [f32; METERS],
    scratch: Scratch,
    /// Ring index of the current bucket and frames into it.
    idx: usize,
    in_bucket: u32,
    per_bucket: u32,
    filled: usize,
    m_cur: MasterBucket,
    m_ring: [MasterBucket; BUCKETS],
    limiting: bool,
    reducing: bool,
    clipping: bool,
    frames_since_over: u64,
    /// [perf] Over the finished buckets of the window (recomputed when a second ends, not on every
    /// snapshot): per meter (peak of the last 9, peak of the last 59, overs), and the master's sums.
    past: [(f32, f32, u32); METERS],
    m_past: MasterBucket,
    // LUFS: 100 ms sub-blocks of K-weighted energy
    k1: Bq,
    k2: Bq,
    sub_acc: f64,
    sub_n: u32,
    sub_len: u32,
    sub: [f64; 30],
    sub_i: usize,
    sub_filled: usize,
}

impl Meters {
    pub fn new(sample_rate: u32) -> Meters {
        let (k1, k2) = k_weighting(sample_rate as f64);
        Meters {
            sr: sample_rate as f32,
            on: true,
            ch: [Chan::default(); METERS],
            level: [0.0; METERS],
            scratch: Scratch::new(),
            idx: 0,
            in_bucket: 0,
            per_bucket: sample_rate.max(1),
            filled: 0,
            m_cur: MasterBucket::default(),
            m_ring: [MasterBucket::default(); BUCKETS],
            limiting: false,
            reducing: false,
            clipping: false,
            frames_since_over: u64::MAX / 2,
            past: [(0.0, 0.0, 0); METERS],
            m_past: MasterBucket::default(),
            k1,
            k2,
            sub_acc: 0.0,
            sub_n: 0,
            sub_len: (sample_rate / 10).max(1),
            sub: [0.0; 30],
            sub_i: 0,
            sub_filled: 0,
        }
    }

    /// One channel (deck `m` < DECKS, or [`MASTER`]) for a block of interleaved stereo. Blocks are the
    /// same length for every meter; call [`Meters::master_block_mode`] and then [`Meters::advance`] after.
    /// Returns `true` if any sample reached full scale (`>= 1.0`) or any 4× true-peak exceeded 0 dBTP (`> 1.0`).
    #[inline]
    pub fn feed(&mut self, m: usize, x: &[f32]) -> bool {
        if !self.on {
            return false;
        }
        let c = &mut self.ch[m];
        let n = (x.len() / 2).min(crate::core::MAX_BLOCK);
        // The samples themselves count too (the filter's phase 0 is not the identity).
        let sp = crate::simd::peak(x);
        self.level[m] = self.level[m].max(sp);
        if sp == 0.0 {
            if !c.quiet {
                c.hist = [[0.0; 11]; 2];
                c.over = false;
                c.quiet = true;
            }
            return false;
        }
        c.quiet = false;
        // [perf] Too quiet for a new peak, whatever lies between the samples: only the history moves on.
        let before = crate::simd::peak(c.hist.as_flattened());
        let bound = sp.max(before) * TP_WORST;
        if bound <= 1.0 && bound <= c.cur.tp && n >= 11 {
            for (i, f) in x[2 * (n - 11)..2 * n].chunks_exact(2).enumerate() {
                (c.hist[0][i], c.hist[1][i]) = (f[0], f[1]);
            }
            c.over = false;
            return false;
        }
        let s = &mut self.scratch;
        s.peak[..n].fill(0.0);
        for ch in 0..2 {
            s.x[..11].copy_from_slice(&c.hist[ch]);
            for (y, f) in s.x[11..11 + n].iter_mut().zip(x.chunks_exact(2)) {
                *y = f[ch];
            }
            c.hist[ch].copy_from_slice(&s.x[n..n + 11]);
            tp_block(s, n);
        }
        let top = crate::simd::peak(&s.peak[..n]);
        // [perf] (frame by frame only when something is over)
        if top > 1.0 {
            let mut over = c.over;
            for &t in &s.peak[..n] {
                let o = t > 1.0;
                if o && !over {
                    c.cur.overs += 1;
                }
                over = o;
            }
            c.over = over;
        } else {
            c.over = false;
        }
        c.cur.tp = c.cur.tp.max(top).max(sp);
        top > 1.0 || sp >= 1.0
    }

    /// The limiter's lowest gain in this block.
    pub fn limiter(&mut self, gain: f32) {
        self.reducing = gain < 0.998;
        self.m_cur.reduction = self.m_cur.reduction.max(1.0 - gain);
    }

    /// [perf] `master_frame` for a block: the master bus and what goes into the soft clip, interleaved.
    pub fn master_block(&mut self, master: &[f32], pre: &[f32]) {
        self.master_block_mode(master, pre, true);
    }

    /// Like `master_block`, with `soft_clip` indicating whether the output soft-clip knee at 0.9 is active.
    pub fn master_block_mode(&mut self, master: &[f32], pre: &[f32], soft_clip: bool) {
        if !self.on {
            return;
        }
        let quiet = !self.reducing && (!soft_clip || crate::simd::peak(pre) <= 0.9) && crate::simd::peak(master) <= 1.0;
        if !quiet {
            for (m, p) in master.chunks_exact(2).zip(pre.chunks_exact(2)) {
                self.watch_mode([m[0], m[1]], [p[0], p[1]], soft_clip);
            }
        } else {
            (self.clipping, self.limiting) = (false, false);
        }
        // The loudness filters, both channels side by side, up to the end of a sub-block at a time.
        let mut m = master;
        while !m.is_empty() {
            let (now, rest) = m.split_at(m.len().min(2 * (self.sub_len - self.sub_n) as usize));
            let (mut k1, mut k2) = (Bq2::new(&self.k1), Bq2::new(&self.k2));
            for f in now.chunks_exact(2) {
                let y = k2.tick(k1.tick(V4::pair([f[0], f[1]])));
                let [l, r] = (y * y).low2();
                self.sub_acc += (l + r) as f64;
            }
            k1.keep(&mut self.k1);
            k2.keep(&mut self.k2);
            self.sub_n += (now.len() / 2) as u32;
            self.sub_done();
            m = rest;
        }
    }

    /// Master-only, per frame: the master bus (pre soft clip) and the value going into `soft_clip`.
    #[inline(always)]
    pub fn master_frame(&mut self, master: [f32; 2], pre_clip: [f32; 2]) {
        if !self.on {
            return;
        }
        self.watch(master, pre_clip);
        let mut e = 0f32;
        for (c, v) in master.into_iter().enumerate() {
            let y = self.k2.tick(c, self.k1.tick(c, v));
            e += y * y;
        }
        self.sub_acc += e as f64;
        self.sub_n += 1;
        self.sub_done();
    }

    /// Clipping and limiting, one frame.
    #[inline(always)]
    fn watch(&mut self, master: [f32; 2], pre_clip: [f32; 2]) {
        self.watch_mode(master, pre_clip, true);
    }

    #[inline(always)]
    fn watch_mode(&mut self, master: [f32; 2], pre_clip: [f32; 2], soft_clip: bool) {
        let over = master[0].abs() > 1.0 || master[1].abs() > 1.0;
        if over && !self.clipping {
            self.m_cur.clip_events += 1;
        }
        self.clipping = over;
        let lim = self.reducing || (soft_clip && (pre_clip[0].abs() > 0.9 || pre_clip[1].abs() > 0.9));
        if lim {
            self.m_cur.limited_frames += 1;
            if !self.limiting {
                self.m_cur.limiter_events += 1;
            }
        }
        self.limiting = lim;
    }

    /// A 100 ms loudness sub-block that is full goes into the ring.
    #[inline(always)]
    fn sub_done(&mut self) {
        if self.sub_n >= self.sub_len {
            self.sub[self.sub_i] = self.sub_acc / self.sub_n as f64;
            self.sub_i = (self.sub_i + 1) % 30;
            self.sub_filled = (self.sub_filled + 1).min(30);
            self.sub_acc = 0.0;
            self.sub_n = 0;
        }
    }

    /// End of a block of `n` frames: roll the second buckets.
    #[inline]
    pub fn advance(&mut self, n: usize) {
        if !self.on {
            return;
        }
        let fall = 1.0 - (n as f32 / (0.05 * self.sr)).min(1.0);
        for l in self.level.iter_mut() {
            *l = if *l < 1e-5 { 0.0 } else { *l * fall };
        }
        if self.ch[MASTER].cur.overs > 0 || self.ch[MASTER].over {
            self.frames_since_over = 0;
        } else {
            self.frames_since_over = self.frames_since_over.saturating_add(n as u64);
        }
        self.in_bucket += n as u32;
        if self.in_bucket >= self.per_bucket {
            self.in_bucket -= self.per_bucket;
            for c in self.ch.iter_mut() {
                c.ring[self.idx] = c.cur;
                c.cur = Bucket::default();
            }
            self.m_ring[self.idx] = self.m_cur;
            self.m_cur = MasterBucket::default();
            self.idx = (self.idx + 1) % BUCKETS;
            self.filled = (self.filled + 1).min(BUCKETS);
            self.roll_past();
        }
    }

    fn roll_past(&mut self) {
        let recent = |k: usize| (self.idx + BUCKETS - 1 - k) % BUCKETS; // k-th most recent finished bucket
        let n = self.filled.min(BUCKETS - 1);
        for (p, c) in self.past.iter_mut().zip(&self.ch) {
            *p = (0.0, 0.0, 0);
            for k in 0..n {
                let b = c.ring[recent(k)];
                if k < 9 {
                    p.0 = p.0.max(b.tp);
                }
                p.1 = p.1.max(b.tp);
                p.2 += b.overs;
            }
        }
        self.m_past = MasterBucket::default();
        for k in 0..n {
            let b = self.m_ring[recent(k)];
            self.m_past.limited_frames += b.limited_frames;
            self.m_past.limiter_events += b.limiter_events;
            self.m_past.clip_events += b.clip_events;
            self.m_past.reduction = self.m_past.reduction.max(b.reduction);
        }
    }

    /// Summaries, for every published snapshot.
    pub fn snap(&self) -> MeterSnap {
        let mut s = MeterSnap { on: self.on, level: self.level, ..Default::default() };
        if !self.on {
            return s;
        }
        for (m, (c, p)) in self.ch.iter().zip(&self.past).enumerate() {
            s.tp_10s[m] = dbf(p.0.max(c.cur.tp));
            s.tp_60s[m] = dbf(p.1.max(c.cur.tp));
            s.overs_60s[m] = p.2 + c.cur.overs;
        }
        let mut mb = self.m_cur;
        mb.limited_frames += self.m_past.limited_frames;
        mb.limiter_events += self.m_past.limiter_events;
        mb.clip_events += self.m_past.clip_events;
        let gr = |r: f32| if r <= 0.0 { 0.0 } else { -20.0 * (1.0 - r).max(1e-5).log10() };
        s.gr_db = gr(mb.reduction.max(self.m_ring[(self.idx + BUCKETS - 1) % BUCKETS].reduction));
        s.gr_db_60s = gr(mb.reduction.max(self.m_past.reduction));
        s.limiter_events_60s = mb.limiter_events;
        s.limited_ms_60s = mb.limited_frames as f32 * 1000.0 / self.sr;
        s.clip_events_60s = mb.clip_events;
        s.master_last_over_s = if self.frames_since_over > (self.sr as u64) * BUCKETS as u64 { f32::INFINITY } else { self.frames_since_over as f32 / self.sr };
        let lufs = |n: usize| -> f32 {
            if self.sub_filled < n {
                return -200.0;
            }
            let mut p = 0f64;
            for k in 0..n {
                p += self.sub[(self.sub_i + 30 - 1 - k) % 30];
            }
            let p = p / n as f64;
            if p <= 1e-20 {
                -200.0
            } else {
                (-0.691 + 10.0 * p.log10()) as f32
            }
        };
        s.lufs_m = lufs(4);
        s.lufs_s = lufs(30);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(sr: f32, f: f32, ph: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n).flat_map(|i| {
            let v = amp * (2.0 * std::f32::consts::PI * f * i as f32 / sr + ph).sin();
            [v, v]
        }).collect()
    }

    #[test]
    fn true_peak_inter_sample_test() {
        // EBU Tech 3341-style: fs/4 at 45° has sample peaks 3.01 dB under its true peak.
        let mut m = Meters::new(48_000);
        let x = sine(48_000.0, 12_000.0, std::f32::consts::FRAC_PI_4, 0.5, 48_000);
        for b in x.chunks(512) {
            m.feed(MASTER, b);
            m.advance(b.len() / 2);
        }
        let s = m.snap();
        assert!((s.tp_10s[MASTER] - -6.02).abs() < 0.25, "{}", s.tp_10s[MASTER]);
        // +1 dBTP: overs, though no sample is over 0 dBFS
        let mut m = Meters::new(48_000);
        let a = 10f32.powf(1.0 / 20.0);
        let x = sine(48_000.0, 12_000.0, std::f32::consts::FRAC_PI_4, a, 4_800);
        assert!(x.iter().all(|v| v.abs() < 0.8));
        m.feed(MASTER, &x);
        m.advance(4_800);
        let s = m.snap();
        assert!((s.tp_60s[MASTER] - 1.0).abs() < 0.25, "{}", s.tp_60s[MASTER]);
        assert!(s.overs_60s[MASTER] >= 1);
        assert!(s.master_last_over_s < 1.0);
    }

    #[test]
    fn channel_level_follows_the_signal() {
        let mut m = Meters::new(48_000);
        m.feed(1, &sine(48_000.0, 440.0, 0.0, 0.5, 512));
        m.advance(512);
        let s = m.snap();
        assert!(s.level[1] > 0.35 && s.level[1] <= 0.5, "{}", s.level[1]);
        assert_eq!(s.level[0], 0.0, "another channel");
        for _ in 0..100 {
            m.advance(512); // silence: about a second
        }
        assert_eq!(m.snap().level[1], 0.0, "it falls back");
    }

    #[test]
    fn lufs_of_a_997hz_sine() {
        // BS.1770: a 0 dBFS 997 Hz sine in both channels reads −0.691 + 10·log10(2 × 0.5) + K gain at
        // 1 kHz (≈ +0.69 dB) ≈ 0.0 LUFS; at −20 dBFS: −20 LUFS (±0.1, EBU Tech 3341 case 1 tolerance).
        let mut m = Meters::new(48_000);
        let x = sine(48_000.0, 997.0, 0.0, 0.1, 48_000 * 4);
        for f in x.chunks(2) {
            m.master_frame([f[0], f[1]], [f[0], f[1]]);
        }
        let s = m.snap();
        assert!((s.lufs_s - -20.0).abs() < 0.1, "{}", s.lufs_s);
        assert!((s.lufs_m - -20.0).abs() < 0.1, "{}", s.lufs_m);
    }

    /// The shortcuts of `feed` and `master_block` give what a plain reading of the filters gives.
    #[test]
    fn blocks_read_as_frame_by_frame() {
        let worst = (0..4).map(|p| BS1770_TP[p].iter().map(|k| k.abs()).sum::<f32>()).fold(0f32, f32::max);
        assert!(worst * 1.001 < TP_WORST, "{worst}");
        let mut rng = crate::fx::kit::Rng::new(3);
        let (mut a, mut b) = (Meters::new(48_000), Meters::new(48_000));
        let mut tp = TruePeak::default();
        let (mut top, mut overs, mut over) = (0f32, 0u32, false);
        for k in 0..400usize {
            let n = [64, 128, 333, 5][k % 4];
            let amp = [0.02, 0.3, 0.9, 1.2, 0.1][(k / 9) % 5];
            let x: Vec<f32> = (0..2 * n).map(|_| rng.next() * amp).collect();
            a.feed(0, &x);
            for f in x.chunks(2) {
                let t = tp.push(f[0], f[1]);
                overs += (t > 1.0 && !over) as u32;
                over = t > 1.0;
                top = top.max(t).max(f[0].abs()).max(f[1].abs());
            }
            assert_eq!((a.ch[0].cur.tp.to_bits(), a.ch[0].cur.overs, a.ch[0].over), (top.to_bits(), overs, over), "block {k}");
            let pre: Vec<f32> = x.iter().map(|v| v * 0.8).collect();
            let mut b_frames = |m: &mut Meters| x.chunks(2).zip(pre.chunks(2)).for_each(|(m_, p)| m.master_frame([m_[0], m_[1]], [p[0], p[1]]));
            b_frames(&mut b);
            a.master_block(&x, &pre);
            let (p, q) = (a.m_cur, b.m_cur);
            assert_eq!((p.limited_frames, p.limiter_events, p.clip_events), (q.limited_frames, q.limiter_events, q.clip_events), "block {k}");
            assert_eq!((a.sub_acc.to_bits(), a.sub_n, a.sub.map(f64::to_bits)), (b.sub_acc.to_bits(), b.sub_n, b.sub.map(f64::to_bits)), "block {k}");
        }
    }

    #[test]
    fn limiter_and_clip_events() {
        let mut m = Meters::new(48_000);
        for i in 0..4800 {
            let v = if (i / 480) % 2 == 1 { 1.2 } else { 0.1 };
            m.master_frame([v, v], [v, v]);
        }
        m.advance(4800);
        let s = m.snap();
        assert_eq!(s.limiter_events_60s, 5);
        assert_eq!(s.clip_events_60s, 5);
        assert!((s.limited_ms_60s - 50.0).abs() < 0.1);
    }

    #[test]
    fn buckets_age_out() {
        let mut m = Meters::new(1000);
        let loud = sine(1000.0, 50.0, 0.0, 1.0, 1000);
        m.feed(0, &loud);
        m.advance(1000);
        assert!(m.snap().tp_10s[0] > -0.5);
        let quiet = sine(1000.0, 50.0, 0.0, 0.01, 1000);
        for _ in 0..10 {
            m.feed(0, &quiet);
            m.advance(1000);
        }
        let s = m.snap();
        assert!(s.tp_10s[0] < -30.0, "{}", s.tp_10s[0]);
        assert!(s.tp_60s[0] > -0.5);
    }
}
