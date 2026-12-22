//! Fused bar phase (which beats are downbeats): the neural tracker's downbeat votes, the audio
//! evidence of the DSP analyzer (`beats.rs`: section changes, kick on the one, clap on 2 & 4, where
//! the track starts) evaluated on SBT's own beat times, and continuity of the bar count.
//!
//! Not part of the Python prototype (`sbt.py` only votes the neural downbeats): applied as a last
//! step when [`super::Params::fuse_downbeats`] is set. Only bar positions change, never beat times.

use serde::Serialize;

use crate::beats::{self, BeatFeats};

/// Rate the audio is decimated to for the evidence (as the DSP analyzer's beat stage).
const RATE: f64 = 11025.0;

/// Per-beat evidence.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Evidence {
    pub change: Vec<f32>,
    pub lowon: Vec<f32>,
    pub midon: Vec<f32>,
    pub loud: Vec<f32>,
    /// A neural downbeat sits on this beat (within 100 ms).
    pub neural: Vec<bool>,
}

fn nearest(beats: &[f64], d: f64) -> usize {
    let k = beats.partition_point(|&b| b < d);
    if k == 0 {
        0
    } else if k >= beats.len() {
        beats.len() - 1
    } else if d - beats[k - 1] <= beats[k] - d {
        k - 1
    } else {
        k
    }
}

/// The evidence on `beats` (seconds) of `mono` at `sample_rate`; `cdb` the coarse downbeats.
pub fn evidence(mono: &[f32], sample_rate: u32, beats: &[f64], cdb: &[f64]) -> Evidence {
    let fs = sample_rate as f64;
    let d = (fs / RATE).round().max(1.0) as usize;
    let x = crate::dsp::decimate(mono, fs, d);
    let nov = beats::novelty(&x, fs / d as f64);
    let BeatFeats { change, lowon, midon, loud } = beats::beat_feats(&nov, beats);
    let mut neural = vec![false; beats.len()];
    if !beats.is_empty() {
        for &t in cdb {
            let i = nearest(beats, t);
            if (beats[i] - t).abs() < 0.1 {
                neural[i] = true;
            }
        }
    }
    Evidence { change, lowon, midon, loud, neural }
}

/// A stretch may leave the track's bar phase only when at least this many neural downbeats…
pub const MIN_VOTES: usize = 16;
/// …and this share of the stretch's neural downbeats name the new phase (and the audio score of
/// the stretch names it too). Also: the neural votes decide the track's phase alone when their
/// winner has this share; below it the audio score picks among the phases with [`CANDIDATE`].
pub const MAJORITY: f64 = 0.6;
/// Share of the neural votes a phase needs to be a candidate when the audio decides.
pub const CANDIDATE: f64 = 0.2;
/// Net neural downbeats a stretch must gain to be proposed as a phase change at all (the cost of
/// one change in the segmentation).
pub const CHANGE_COST: f64 = 8.0;
/// Fewer neural votes than this: the audio decides alone.
const FEW_VOTES: usize = 4;

/// A stretch whose neural downbeats named another bar phase than the track's.
#[derive(Clone, Debug, Serialize)]
pub struct Stretch {
    /// Time of its first beat (s) and its length in beats.
    pub t: f64,
    pub beats: usize,
    /// The phase its neural downbeats name (beat index mod beats-per-bar of a downbeat).
    pub phase: usize,
    pub votes: Vec<usize>,
    pub audio: Vec<f32>,
    /// It got its own phase (enough votes, a clear majority, and the audio agrees).
    pub accepted: bool,
}

/// Why the bar phase is what it is.
#[derive(Clone, Debug, Default, Serialize)]
pub struct FuseInfo {
    /// The track's phase: beats whose index mod beats-per-bar equals it are downbeats.
    pub phase: usize,
    /// "neural" (a clear majority of the neural downbeats) or "audio".
    pub by: &'static str,
    /// Neural downbeats per phase, and the audio score per phase, over the whole track.
    pub votes: Vec<usize>,
    pub audio: Vec<f32>,
    pub stretches: Vec<Stretch>,
    /// Tight segments that were given one phase although their stretches differed.
    pub unified: usize,
}

fn argmax_f32(v: &[f32]) -> usize {
    (0..v.len()).fold(0, |b, i| if v[i] > v[b] { i } else { b })
}

/// The audio score (`beats.rs`: its downbeat features and weights) of each phase over the beats
/// `a..z`; index = beat index mod `bpb` of the downbeats. `firsts`: with the features of where the
/// music starts (first loud beat, first kick), which only mean something from the track's start.
fn audio_scores(ev: &Evidence, a: usize, z: usize, bpb: usize, firsts: bool) -> Vec<f32> {
    let mut f = beats::position_feats(&ev.change[a..z], &ev.lowon[a..z], &ev.midon[a..z], &ev.loud[a..z], bpb);
    if !firsts {
        f.iter_mut().for_each(|r| [3, 5, 6, 7].iter().for_each(|&k| r[k] = 0.0));
    }
    (0..bpb).map(|q| beats::position_score(&f[(q + bpb - a % bpb) % bpb])).collect()
}

fn votes_in(ev: &Evidence, a: usize, z: usize, bpb: usize) -> Vec<usize> {
    let mut v = vec![0usize; bpb];
    for i in a..z {
        if ev.neural[i] {
            v[i % bpb] += 1;
        }
    }
    v
}

/// The most likely phase per beat from the neural downbeats alone, where a change of phase costs
/// [`CHANGE_COST`] votes (Viterbi). A new phase starts on its first voted downbeat.
fn neural_path(neural: &[bool], bpb: usize) -> Vec<usize> {
    let n = neural.len();
    let mut sc = vec![0f64; bpb];
    let mut back = vec![0u8; n * bpb];
    for i in 0..n {
        if i > 0 {
            let b = (0..bpb).fold(0, |b, p| if sc[p] > sc[b] { p } else { b });
            let sw = sc[b] - CHANGE_COST;
            for p in 0..bpb {
                if p != b && sw >= sc[p] {
                    sc[p] = sw;
                    back[i * bpb + p] = b as u8;
                } else {
                    back[i * bpb + p] = p as u8;
                }
            }
        }
        if neural[i] {
            sc[i % bpb] += 1.0;
        }
    }
    let mut p = (0..bpb).fold(0, |b, q| if sc[q] > sc[b] { q } else { b });
    let mut out = vec![0usize; n];
    for i in (0..n).rev() {
        out[i] = p;
        if i > 0 {
            p = back[i * bpb + p] as usize;
        }
    }
    out
}

/// An audio score this much above the chosen phase's contradicts it.
const AGAINST: f32 = 0.5;

impl FuseInfo {
    /// Which beat starts the bar was a close call, worth a check by ear: the tracker's votes were split, or the
    /// audio prefers another beat clearly, or the other half of the bar at all (the likeliest mix-up). It changes
    /// nothing in the grid: neither side is right often enough to overrule the other.
    pub fn doubtful(&self) -> bool {
        let (v, a, p) = (&self.votes, &self.audio, self.phase);
        if v.len() != a.len() || p >= a.len() {
            return true;
        }
        let total: usize = v.iter().sum();
        let best_other = (0..a.len()).filter(|&q| q != p).map(|q| a[q]).fold(f32::MIN, f32::max);
        (v[p] as f64) < MAJORITY * total as f64 || best_other >= a[p] + AGAINST || (a.len() == 4 && a[(p + 2) % 4] > a[p])
    }
}

/// The fused bar position (1..=bpb) of every beat.
///
/// 1. The track's phase: the neural downbeats' winner when it has [`MAJORITY`] of the votes;
///    otherwise the audio score picks among the phases with [`CANDIDATE`] of the votes (all
///    phases when there are hardly any votes).
/// 2. Continuity: every beat counts on from that phase, except stretches where the neural
///    downbeats name another phase for long enough to pay [`CHANGE_COST`] (`neural_path`), with at
///    least [`MIN_VOTES`] votes, [`MAJORITY`] of them, and the audio score of the stretch naming
///    the same phase (a stretch starts on its own first downbeat, so the where-the-music-starts
///    features are left out of its score unless it starts the track).
/// 3. A tight (constant-tempo) segment has one phase: the one most of its beats got.
///
/// `src[i]` is the tight segment beat i lies on, or negative. `bpb` beats per bar (3..=7).
pub fn fuse(ev: &Evidence, t: &[f64], src: &[i64], bpb: usize) -> (Vec<i64>, FuseInfo) {
    let n = ev.neural.len();
    let bpb = bpb.max(1);
    let mut info = FuseInfo { by: "neural", ..Default::default() };
    if n == 0 {
        return (vec![], info);
    }
    let decide = |v: &[usize], a: usize, z: usize| -> (usize, &'static str, Vec<f32>) {
        let total: usize = v.iter().sum();
        let audio = audio_scores(ev, a, z, bpb, a == 0);
        let p = (0..bpb).fold(0, |b, q| if v[q] > v[b] { q } else { b });
        if total >= FEW_VOTES && v[p] as f64 >= MAJORITY * total as f64 {
            return (p, "neural", audio);
        }
        let mut best: Option<usize> = None;
        for q in 0..bpb {
            if total >= FEW_VOTES && (v[q] as f64) < CANDIDATE * total as f64 {
                continue;
            }
            if best.map_or(true, |b| audio[q] > audio[b]) {
                best = Some(q);
            }
        }
        (best.unwrap_or(p), "audio", audio)
    };
    let votes = votes_in(ev, 0, n, bpb);
    let (g, by, audio) = decide(&votes, 0, n);
    info.phase = g;
    info.by = by;
    info.votes = votes;
    info.audio = audio;
    let path = neural_path(&ev.neural, bpb);
    let mut phase = vec![g; n];
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j < n && path[j] == path[i] {
            j += 1;
        }
        let q = path[i];
        if q != g {
            let v = votes_in(ev, i, j, bpb);
            let total: usize = v.iter().sum();
            let audio = audio_scores(ev, i, j, bpb, i == 0);
            let accepted = total >= MIN_VOTES && v[q] as f64 >= MAJORITY * total as f64 && argmax_f32(&audio) == q;
            if accepted {
                phase[i..j].iter_mut().for_each(|p| *p = q);
            }
            info.stretches.push(Stretch { t: t.get(i).copied().unwrap_or(0.0), beats: j - i, phase: q, votes: v, audio, accepted });
        }
        i = j;
    }
    // one phase per tight segment
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j < n && src.get(j) == src.get(i) {
            j += 1;
        }
        if src.get(i).is_some_and(|&s| s >= 0) && phase[i..j].iter().any(|&p| p != phase[i]) {
            let mut c = vec![0usize; bpb];
            phase[i..j].iter().for_each(|&p| c[p] += 1);
            let top = (0..bpb).fold(0, |b, q| if c[q] > c[b] { q } else { b });
            phase[i..j].iter_mut().for_each(|p| *p = top);
            info.unified += 1;
        }
        i = j;
    }
    let in_bar = (0..n).map(|i| ((i + bpb - phase[i]) % bpb) as i64 + 1).collect();
    (in_bar, info)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Evidence of `n` beats in 4/4 with flat audio, neural downbeats on the given beats.
    fn flat(n: usize, neural: impl Fn(usize) -> bool) -> Evidence {
        Evidence { change: vec![0.0; n], lowon: vec![1.0; n], midon: vec![0.0; n], loud: vec![-20.0; n], neural: (0..n).map(neural).collect() }
    }

    fn times(n: usize) -> Vec<f64> {
        (0..n).map(|i| 0.5 * i as f64).collect()
    }

    fn phases(in_bar: &[i64]) -> Vec<usize> {
        // index of the phase per beat: (i - (in_bar - 1)) mod 4
        in_bar.iter().enumerate().map(|(i, &b)| (i + 4 - (b as usize - 1)) % 4).collect()
    }

    #[test]
    fn clear_neural_majority_decides() {
        let n = 200;
        let ev = flat(n, |i| i % 4 == 1);
        let (ib, info) = fuse(&ev, &times(n), &vec![-1; n], 4);
        assert_eq!(info.phase, 1);
        assert_eq!(info.by, "neural");
        assert_eq!(&ib[..6], &[4, 1, 2, 3, 4, 1]);
        assert!(info.stretches.is_empty());
    }

    #[test]
    fn audio_breaks_a_half_bar_tie() {
        // the tracker marks every half bar: phases 0 and 2 get the same votes; the kick is on 2
        let n = 200;
        let mut ev = flat(n, |i| i % 2 == 0);
        for i in 0..n {
            ev.lowon[i] = if i % 4 == 2 { 2.0 } else { 0.5 };
        }
        let (ib, info) = fuse(&ev, &times(n), &vec![-1; n], 4);
        assert_eq!(info.by, "audio");
        assert_eq!(info.phase, 2);
        assert!(phases(&ib).iter().all(|&p| p == 2));
    }

    #[test]
    fn a_close_call_on_beat_one_is_doubtful() {
        let info = |phase: usize, votes: [usize; 4], audio: [f32; 4]| FuseInfo { phase, votes: votes.to_vec(), audio: audio.to_vec(), ..Default::default() };
        assert!(!info(0, [96, 0, 0, 0], [4.47, 0.44, 1.22, 1.23]).doubtful(), "votes and audio agree");
        assert!(info(0, [61, 12, 17, 67], [3.44, 1.39, 1.37, 1.50]).doubtful(), "split votes");
        assert!(info(2, [17, 5, 159, 0], [3.21, 1.24, 1.15, 2.48]).doubtful(), "every vote on 3, the audio on 1");
        assert!(info(1, [1, 109, 1, 3], [2.11, 2.33, 0.71, 2.43]).doubtful(), "the audio leans to the other half");
        assert!(FuseInfo::default().doubtful(), "nothing known");
    }

    #[test]
    fn audio_alone_without_neural_downbeats_and_not_outside_candidates() {
        let n = 120;
        let mut ev = flat(n, |_| false);
        for i in 0..n {
            ev.lowon[i] = if i % 4 == 3 { 2.0 } else { 0.5 };
        }
        let (_, info) = fuse(&ev, &times(n), &vec![-1; n], 4);
        assert_eq!((info.phase, info.by), (3, "audio"));
        // with neural votes split between 0 and 2, phase 3 is not a candidate however strong its kick
        ev.neural = (0..n).map(|i| i % 2 == 0).collect();
        let (_, info) = fuse(&ev, &times(n), &vec![-1; n], 4);
        assert!(info.phase == 0 || info.phase == 2);
    }

    #[test]
    fn short_neural_flip_is_ignored() {
        // 10 bars of another phase in the middle: fewer than MIN_VOTES
        let n = 400;
        let ev = flat(n, |i| if (200..240).contains(&i) { i % 4 == 2 } else { i % 4 == 0 });
        let (ib, info) = fuse(&ev, &times(n), &vec![-1; n], 4);
        assert!(phases(&ib).iter().all(|&p| p == 0));
        assert!(info.stretches.iter().all(|s| !s.accepted));
    }

    #[test]
    fn long_flip_needs_the_audio_too() {
        // 30 bars of phase 1 after 70 bars of phase 0 (a dropped beat at beat 280)
        let n = 400;
        let neural = |i: usize| if i >= 281 { i % 4 == 1 } else { i % 4 == 0 };
        // flat audio: the stretch's audio score does not name phase 1 -> one phase
        let ev = flat(n, neural);
        let (ib, info) = fuse(&ev, &times(n), &vec![-1; n], 4);
        assert!(phases(&ib).iter().all(|&p| p == 0));
        assert_eq!(info.stretches.len(), 1);
        assert!(!info.stretches[0].accepted);
        // the kick moves with it -> the stretch gets its phase, starting on its first downbeat
        let mut ev = flat(n, neural);
        for i in 0..n {
            ev.lowon[i] = if neural(i) { 2.0 } else { 0.5 };
        }
        let (ib, info) = fuse(&ev, &times(n), &vec![-1; n], 4);
        let ph = phases(&ib);
        assert!(info.stretches[0].accepted);
        assert_eq!(info.stretches[0].t, 0.5 * 281.0);
        assert!(ph[..281].iter().all(|&p| p == 0) && ph[281..].iter().all(|&p| p == 1));
        assert_eq!(&ib[277..283], &[2, 3, 4, 1, 1, 2]);
        // …unless it all lies on one tight segment: one phase, the majority's
        let (ib, info) = fuse(&ev, &times(n), &vec![0; n], 4);
        assert!(phases(&ib).iter().all(|&p| p == 0));
        assert_eq!(info.unified, 1);
        // two tight segments meeting there keep their own phases
        let src: Vec<i64> = (0..n).map(|i| if i < 281 { 0 } else { 1 }).collect();
        let (ib, info) = fuse(&ev, &times(n), &src, 4);
        assert_eq!(info.unified, 0);
        assert_eq!(phases(&ib)[300], 1);
    }

    #[test]
    fn three_four_and_degenerate() {
        let n = 90;
        let ev = flat(n, |i| i % 3 == 2);
        let (ib, info) = fuse(&ev, &times(n), &vec![-1; n], 3);
        assert_eq!(info.phase, 2);
        assert_eq!(&ib[..5], &[2, 3, 1, 2, 3]);
        assert!(ib.iter().all(|&b| (1..=3).contains(&b)));
        let (ib, _) = fuse(&Evidence::default(), &[], &[], 4);
        assert!(ib.is_empty());
        let ev = flat(3, |_| false);
        let (ib, _) = fuse(&ev, &times(3), &[-1; 3], 4);
        assert_eq!(ib.len(), 3);
    }

    #[test]
    fn evidence_on_clicks() {
        // a kick every beat, a louder low thump on every 4th from beat 2: lowon marks them
        let sr = 22050u32;
        let n = 64;
        let mut x = vec![0f32; sr as usize * 34];
        let beats: Vec<f64> = (0..n).map(|i| 1.0 + 0.5 * i as f64).collect();
        for (i, &t) in beats.iter().enumerate() {
            let s = (t * sr as f64) as usize;
            let amp = if i % 4 == 2 { 0.9 } else { 0.15 };
            for k in 0..2000 {
                let env = (-(k as f32) / 500.0).exp();
                x[s + k] += amp * env * (2.0 * std::f32::consts::PI * 60.0 * k as f32 / sr as f32).sin();
            }
        }
        let ev = evidence(&x, sr, &beats, &[beats[2] + 0.01, beats[6] - 0.02, 500.0]);
        assert_eq!(ev.neural.iter().filter(|&&v| v).count(), 2);
        assert!(ev.neural[2] && ev.neural[6]);
        let (_, info) = fuse(&ev, &beats, &vec![-1; n], 4);
        assert_eq!(info.phase, 2, "{:?}", info);
    }
}
