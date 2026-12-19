//! Accent markers (perform/ACCENTS.md): song-specific moments worth a light cue that are not the
//! beat — off-beat synth stabs, impacts, dead stops, the last hit of a snare roll, sub drops,
//! stutters, a recurring signature sound — found from the audio alone (stems sharpen it when they
//! are prepared), with each accent's position on the beat grid and a recurring-motif group id.
//!
//! ```ignore
//! let acc = accents::analyse(&accents::Input { pcm, beats: &beats, downbeat: 0, beats_per_bar: 4, sections: &[], stems: None, grid: info });
//! ```

pub mod detect;
pub mod feat;
pub mod group;
pub mod stab;
pub mod synth; // a test track with known accents

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::PcmView;

/// Bumped whenever results change (stored as the blob's analyzer version).
pub const ACCENTS_VERSION: u32 = 1;
/// `analysis_blobs.kind` and the analyzer's kind.
pub const ACCENTS_KIND: &str = "accents";
/// |phase| beyond this from a beat = off-beat.
pub const OFFBEAT_TOL: f32 = 0.12;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct GridInfo {
    pub bpm: f64,
    pub first_beat_ms: f64,
    pub beats_per_bar: u32,
    /// "active" | "estimated"
    pub source: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Accent {
    pub t_ms: f64,
    pub dur_ms: f64,
    pub kind: String,
    pub strength: f32,
    pub confidence: f32,
    pub beat_phase: f32,
    pub offbeat: bool,
    pub beat: f64,
    pub band: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_class: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub section_idx: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_ms: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SignatureGroup {
    pub group: String,
    pub kind: String,
    pub count: usize,
    pub label: String,
    pub offbeat_share: f32,
    pub band: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_class: Option<u8>,
    pub phases: Vec<f32>,
    pub bar_pattern: String,
    pub first_ms: f64,
    pub confidence: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Summary {
    pub signature: Vec<SignatureGroup>,
    pub counts: BTreeMap<String, usize>,
    pub line: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Accents {
    pub version: u32,
    pub duration_ms: f64,
    pub grid: GridInfo,
    pub stems_used: bool,
    pub elapsed_ms: f64,
    pub accents: Vec<Accent>,
    pub summary: Summary,
}

/// Prepared stems on the track's timeline (any rate / channel count).
pub struct Stems<'a> {
    pub vocals: PcmView<'a>,
    pub drums: PcmView<'a>,
    pub bass: PcmView<'a>,
}

pub struct Input<'a> {
    pub pcm: PcmView<'a>,
    /// Beat times in seconds, ascending (the active grid's beats; may be dynamic).
    pub beats: &'a [f64],
    /// Index into `beats` of a downbeat.
    pub downbeat: usize,
    pub beats_per_bar: u32,
    /// Section (start, end) in seconds, ascending.
    pub sections: &'a [(f64, f64)],
    pub stems: Option<Stems<'a>>,
    pub grid: GridInfo,
}

/// An accent before grid / section fields are derived.
#[derive(Clone, Debug)]
pub struct Ev {
    pub t: f64,
    pub dur: f64,
    pub kind: &'static str,
    pub strength: f32,
    pub conf: f32,
    pub band: &'static str,
    pub pc: Option<u8>,
    pub lead: Option<f64>,
    pub tmpl: Option<Vec<f32>>,
    pub group: Option<usize>,
}

pub fn band_of(hz: f32) -> &'static str {
    let e = feat::BAND_EDGES;
    if hz < e[0] {
        "sub"
    } else if hz < e[1] {
        "low"
    } else if hz < e[2] {
        "mid"
    } else if hz < e[3] {
        "high"
    } else {
        "air"
    }
}

/// The beat grid as the detectors and the phase fields use it.
#[derive(Clone, Debug)]
pub struct Beats<'a> {
    pub t: &'a [f64],
    pub downbeat: usize,
    pub bpb: usize,
}

impl Beats<'_> {
    /// Median beat period, seconds (0.5 when there is no grid).
    pub fn period(&self) -> f64 {
        if self.t.len() < 2 {
            return 0.5;
        }
        let mut d: Vec<f64> = self.t.windows(2).map(|w| w[1] - w[0]).collect();
        d.sort_by(|a, b| a.partial_cmp(b).unwrap());
        d[d.len() / 2].max(0.1)
    }
    /// Fractional beat position of `t`, in beats from `t[0]` (extrapolated outside the grid).
    pub fn pos(&self, t: f64) -> f64 {
        let b = self.t;
        if b.len() < 2 {
            return t / 0.5;
        }
        let n = b.len();
        if t <= b[0] {
            return (t - b[0]) / (b[1] - b[0]);
        }
        if t >= b[n - 1] {
            return (n - 1) as f64 + (t - b[n - 1]) / (b[n - 1] - b[n - 2]);
        }
        let i = b.partition_point(|&x| x <= t) - 1;
        i as f64 + (t - b[i]) / (b[i + 1] - b[i])
    }
    /// Time of a fractional beat position.
    pub fn time(&self, pos: f64) -> f64 {
        let b = self.t;
        if b.len() < 2 {
            return pos * 0.5;
        }
        let n = b.len();
        if pos <= 0.0 {
            return b[0] + pos * (b[1] - b[0]);
        }
        if pos >= (n - 1) as f64 {
            return b[n - 1] + (pos - (n - 1) as f64) * (b[n - 1] - b[n - 2]);
        }
        let i = pos.floor() as usize;
        b[i] + (pos - i as f64) * (b[i + 1] - b[i])
    }
    /// (beat index from the first downbeat, phase 0..1).
    pub fn beat_phase(&self, t: f64) -> (f64, f32) {
        let p = self.pos(t);
        let ph = p - p.floor();
        (p - self.downbeat as f64, ph as f32)
    }
}

/// Fill the grid- and section-dependent fields of every accent (also used on read, so a grid edit
/// never leaves them stale).
pub fn derive(accents: &mut [Accent], beats: &Beats<'_>, sections: &[(f64, f64)]) {
    for a in accents.iter_mut() {
        let t = a.t_ms / 1000.0;
        let (beat, ph) = beats.beat_phase(t);
        a.beat = (beat * 1000.0).round() / 1000.0;
        a.beat_phase = (ph * 1000.0).round() / 1000.0;
        a.offbeat = ph.min(1.0 - ph) > OFFBEAT_TOL;
        a.section_idx = sections.iter().position(|s| t >= s.0 - 1e-6 && t < s.1).map(|i| i as i32).unwrap_or(-1);
    }
}

/// Per-frame helpers from prepared stems, on the mix's frame clock.
struct StemFrames {
    /// Vocal share of the 250 Hz – 6 kHz power, 0..1.
    vocal_share: Vec<f32>,
    /// Onset novelty of the drums stem.
    drum_flux: Vec<f32>,
}

fn stem_frames(st: &Stems<'_>, f: &feat::Feat) -> Option<StemFrames> {
    let pw = |p: &PcmView<'_>, lo: f32, hi: f32| -> Option<Vec<f32>> {
        let (m, sr) = feat::downmix(p.samples, p.channels.max(1) as usize, p.sample_rate);
        // the stems must be on the mix's clock (same rate after the downmix, about the same length)
        if (sr - f.sr).abs() > 1.0 {
            return None;
        }
        let mut v = feat::frame_power(&m, lo, hi, sr);
        if (v.len() as i64 - f.n as i64).abs() > (2.0 * f.rate) as i64 {
            return None;
        }
        v.resize(f.n, 0.0);
        Some(v)
    };
    let voc = pw(&st.vocals, 250.0, 6000.0)?;
    let drm = pw(&st.drums, 200.0, 8000.0)?;
    let vocal_share = (0..f.n).map(|i| (voc[i] / (f.band[2][i] + f.band[3][i]).max(1e-12)).clamp(0.0, 1.0)).collect();
    let peak = drm.iter().cloned().fold(1e-12f32, f32::max);
    let floor = peak * 1e-5;
    let mut drum_flux = vec![0f32; f.n];
    for i in 1..f.n {
        drum_flux[i] = (10.0 * (drm[i].max(floor) / drm[i - 1].max(floor)).log10()).max(0.0);
    }
    Some(StemFrames { vocal_share, drum_flux })
}

fn sm(x: f32, lo: f32, hi: f32) -> f32 {
    ((x - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// Classify the tonal onsets: `synth_stab` (sharp, short), `chord_hit` (sharp, held), `vocal_chop`
/// (the vocal stem carries it; needs stems).
fn tonal_events(f: &feat::Feat, cands: &[stab::Tonal], period: f64, stems: Option<&StemFrames>, evs: &mut Vec<Ev>) {
    for c in cands {
        if c.partials < 2 || c.prominence < 14.0 || c.level_db < 30.0 || (c.prominence < 20.0 && c.level_db < 35.0) {
            continue;
        }
        let sharp = c.attack_frames <= 3.6;
        let vshare = stems.map(|s| {
            let a = f.frame_at(c.t);
            let b = (a + f.frames(c.dur.clamp(0.06, 0.4))).min(f.n);
            let v: f32 = s.vocal_share[a..b].iter().sum::<f32>() / (b - a).max(1) as f32;
            v
        });
        let mut conf = 0.35 + 0.5 * sm(c.prominence, 14.0, 28.0) + 0.15 * sm(c.level_db, 30.0, 48.0);
        if c.cover > 0.5 {
            conf *= 0.75; // a drum hit lands with it
        }
        let kind = match vshare {
            Some(v) if v >= 0.5 => {
                if c.dur > 1.5 * period {
                    continue; // a sung line, not a chop
                }
                conf = (conf * (0.7 + 0.3 * sm(v, 0.5, 0.8))).min(1.0);
                "vocal_chop"
            }
            _ => {
                if !sharp {
                    // soft attacks are sung or bowed notes: only very clear, short ones stay
                    if (c.prominence < 24.0 && !(c.prominence >= 20.0 && c.attack_frames <= 5.0)) || c.dur > 0.45 || c.attack_frames > 7.0 {
                        continue;
                    }
                    conf *= 0.6;
                }
                if vshare.is_some() {
                    conf = (conf + 0.1).min(1.0); // the stems say it is not a voice
                }
                if c.dur > (0.9 * period).max(0.45) {
                    "chord_hit"
                } else {
                    "synth_stab"
                }
            }
        };
        evs.push(Ev {
            t: c.t,
            dur: c.dur,
            kind,
            strength: sm(c.level_db, 28.0, 58.0).max(0.1),
            conf: conf.min(1.0),
            band: band_of(c.centroid_hz),
            pc: c.pc,
            lead: None,
            tmpl: Some(c.tmpl.clone()),
            group: None,
        });
    }
}

/// A running melody is not a row of accents: where tonal hits come thicker than ~1.5 a beat over
/// four beats, their confidence is scaled down (to 0.25× from 9 in four beats) and the weak ones go.
fn thin_runs(evs: &mut Vec<Ev>, period: f64) {
    let ts: Vec<f64> = evs.iter().map(|e| e.t).collect();
    let w = 2.0 * period;
    for e in evs.iter_mut() {
        let d = ts.iter().filter(|&&t| (t - e.t).abs() <= w).count() as f32;
        e.conf *= 1.0 - 0.75 * sm(d, 5.0, 9.0);
        // a hit with air around it is more of an accent than one inside a phrase
        let near = ts.iter().map(|&t| (t - e.t).abs()).filter(|&g| g > 1e-6).fold(f64::MAX, f64::min);
        e.conf *= 0.8 + 0.2 * sm((near / period) as f32, 0.3, 1.0);
    }
    evs.retain(|e| e.conf >= 0.35);
}

/// Part of the groove is not an accent: an impact, drop-out, dead stop, crash, swell or sub drop
/// that comes round at the same place in the bar in at least four of the eight bars around it (every
/// bar, or every other bar for a stretch) is the pattern itself, and goes. Stabs are exempt: their
/// pattern is the point, and the motif groups describe it.
fn drop_groove(evs: &mut Vec<Ev>, beats: &Beats<'_>) {
    const KINDS: [&str; 7] = ["impact", "bass_dropout", "silence_gap", "crash", "reverse_swell", "sub_drop", "snare_roll_end"];
    let bar = beats.bpb as f64;
    let pos: Vec<f64> = evs.iter().map(|e| beats.pos(e.t)).collect();
    let mut keep = vec![true; evs.len()];
    for i in 0..evs.len() {
        if !KINDS.contains(&evs[i].kind) {
            continue;
        }
        let mut hits = 0;
        for k in [-4i32, -3, -2, -1, 1, 2, 3, 4] {
            let want = pos[i] + k as f64 * bar;
            if (0..evs.len()).any(|j| evs[j].kind == evs[i].kind && (pos[j] - want).abs() <= 0.2) {
                hits += 1;
            }
        }
        // … and so is a rest that comes round every beat (the space between the hits of a sparse beat)
        let mut each_beat = 0;
        if evs[i].kind == "silence_gap" {
            for k in [-3i32, -2, -1, 1, 2, 3] {
                let want = pos[i] + k as f64;
                if (0..evs.len()).any(|j| evs[j].kind == "silence_gap" && (pos[j] - want).abs() <= 0.2) {
                    each_beat += 1;
                }
            }
        }
        keep[i] = hits < 4 && each_beat < 2;
    }
    let mut it = keep.into_iter();
    evs.retain(|_| it.next().unwrap());
}

pub fn analyse(inp: &Input<'_>) -> Accents {
    let t0 = std::time::Instant::now();
    let (mono, sr) = feat::downmix(inp.pcm.samples, inp.pcm.channels.max(1) as usize, inp.pcm.sample_rate);
    let f = feat::features(&mono, sr);
    drop(mono);
    let beats = Beats { t: inp.beats, downbeat: inp.downbeat, bpb: inp.beats_per_bar.max(1) as usize };
    let mut evs: Vec<Ev> = vec![];
    if f.n < 100 {
        return finish(inp, &beats, evs, false, t0);
    }
    let period = beats.period();
    let stems = inp.stems.as_ref().and_then(|s| stem_frames(s, &f));
    let rise = stab::rise(&f);
    let cands = stab::candidates(&f, &rise);
    tonal_events(&f, &cands, period, stems.as_ref(), &mut evs);
    thin_runs(&mut evs, period);
    let s = detect::Series::new(&f, &beats);
    let gaps = detect::gaps(&f, &s, &beats, &mut evs);
    detect::bass_dropouts(&f, &s, &beats, &gaps, &mut evs);
    detect::swells(&f, &s, &beats, &mut evs);
    detect::crashes(&f, &s, &beats, &mut evs);
    let mix_flux;
    let drum_flux: &[f32] = match &stems {
        Some(st) => &st.drum_flux,
        None => {
            mix_flux = detect::drum_flux_from_mix(&f);
            &mix_flux
        }
    };
    // stutters first: a stuttered slice is also a run of even hits, but a roll has no low end
    let st_at = evs.len();
    detect::stutters(&f, &s, &beats, &mut evs);
    let stut: Vec<(f64, f64)> = evs[st_at..].iter().map(|e| (e.t, e.t + e.dur)).collect();
    let roll_at = evs.len();
    detect::rolls(&f, &s, drum_flux, &beats, &mut evs);
    let mut k = roll_at;
    while k < evs.len() {
        let (a, b) = (evs[k].t - evs[k].lead.unwrap_or(0.0), evs[k].t);
        if stut.iter().any(|r| a < r.1 && r.0 < b) {
            evs.remove(k);
        } else {
            k += 1;
        }
    }
    let sub_at = evs.len();
    detect::sub_drops(&f, &beats, &mut evs);
    // no impact inside a roll or a stutter, or where a sub drop starts (that is the same boom)
    let mut not_in: Vec<(f64, f64)> = evs[roll_at..sub_at].iter().map(|e| (e.t - e.lead.unwrap_or(0.0), e.t - 0.03)).collect();
    not_in.extend(stut.iter().map(|&(a, b)| (a + 0.05, b)));
    not_in.extend(evs[sub_at..].iter().map(|e| (e.t - 0.12, e.t + 0.12)));
    detect::impacts(&f, &s, &beats, &gaps, &not_in, &mut evs);
    drop_groove(&mut evs, &beats);
    evs.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap());
    finish(inp, &beats, evs, stems.is_some(), t0)
}

fn finish(inp: &Input<'_>, beats: &Beats<'_>, mut evs: Vec<Ev>, stems_used: bool, t0: std::time::Instant) -> Accents {
    // ---- motif groups over everything that carries a template
    let idx: Vec<usize> = (0..evs.len()).filter(|&i| evs[i].tmpl.is_some()).collect();
    let items: Vec<(&[f32], f32)> = idx.iter().map(|&i| (evs[i].tmpl.as_deref().unwrap(), evs[i].strength * evs[i].conf)).collect();
    let assign = group::cluster(&items, 0.82);
    let mut sizes: BTreeMap<usize, usize> = BTreeMap::new();
    for &c in &assign {
        *sizes.entry(c).or_default() += 1;
    }
    let mut order: Vec<(usize, usize)> = sizes.into_iter().filter(|&(_, n)| n >= 4).collect();
    order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let rank: BTreeMap<usize, usize> = order.iter().enumerate().map(|(r, &(c, _))| (c, r)).collect();
    drop(items);
    for (j, &i) in idx.iter().enumerate() {
        evs[i].group = rank.get(&assign[j]).copied();
    }
    // The same slot in the bar with a similar (not identical) sound joins the group: a stab that
    // follows the chords is still the track's stab. Slot = 16th step in the bar; similarity ≥ 0.6
    // to the group's mean template.
    let steps = 4 * beats.bpb as i64;
    let step_of = |t: f64| (((beats.pos(t) - beats.downbeat as f64) * 4.0).round() as i64).rem_euclid(steps) as usize;
    let ng = order.len();
    if ng > 0 {
        let dim = idx.first().map(|&i| evs[i].tmpl.as_ref().unwrap().len()).unwrap_or(0);
        let mut cent = vec![vec![0f32; dim]; ng];
        let mut hist = vec![vec![0usize; steps as usize]; ng];
        let mut size = vec![0usize; ng];
        for &i in &idx {
            if let Some(g) = evs[i].group {
                for (c, v) in cent[g].iter_mut().zip(evs[i].tmpl.as_ref().unwrap()) {
                    *c += *v;
                }
                hist[g][step_of(evs[i].t)] += 1;
                size[g] += 1;
            }
        }
        for c in cent.iter_mut() {
            let n = c.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
            c.iter_mut().for_each(|v| *v /= n);
        }
        for &i in &idx {
            if evs[i].group.is_some() {
                continue;
            }
            let st = step_of(evs[i].t);
            let t = evs[i].tmpl.as_ref().unwrap();
            let best = (0..ng)
                .filter(|&g| hist[g][st] * 4 >= size[g])
                .map(|g| {
                    let cos = cent[g].iter().zip(t).map(|(a, b)| a * b).sum::<f32>();
                    // where the group lives on one slot (≥ 70 % of it), a hit on that slot under a
                    // louder lead still counts: the bar is 0.35 instead of 0.6
                    (g, if hist[g][st] * 10 >= size[g] * 7 && cos >= 0.35 { cos.max(0.6) } else { cos })
                })
                .fold((usize::MAX, 0.6f32), |a, b| if b.1 >= a.1 { b } else { a });
            if best.0 != usize::MAX {
                evs[i].group = Some(best.0);
            }
        }
    }
    // rank the groups by summed confidence (so "A" is the track's clearest recurring sound)
    {
        let mut score: BTreeMap<usize, f32> = BTreeMap::new();
        for e in evs.iter() {
            if let Some(g) = e.group {
                *score.entry(g).or_default() += e.conf;
            }
        }
        let mut o: Vec<(usize, f32)> = score.into_iter().collect();
        o.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
        let remap: BTreeMap<usize, usize> = o.iter().enumerate().map(|(r, &(g, _))| (g, r)).collect();
        for e in evs.iter_mut() {
            e.group = e.group.and_then(|g| remap.get(&g).copied());
        }
    }
    let mut accents: Vec<Accent> = evs
        .iter()
        .map(|e| Accent {
            t_ms: (e.t * 10000.0).round() / 10.0,
            dur_ms: (e.dur * 1000.0).round(),
            kind: e.kind.to_string(),
            strength: (e.strength * 1000.0).round() / 1000.0,
            confidence: (e.conf * 1000.0).round() / 1000.0,
            band: e.band.to_string(),
            pitch_class: e.pc,
            group: e.group.map(group::letter),
            lead_ms: e.lead.map(|l| (l * 1000.0).round()),
            ..Default::default()
        })
        .collect();
    derive(&mut accents, beats, inp.sections);
    let summary = summarise(&accents, beats.bpb);
    Accents {
        version: ACCENTS_VERSION,
        duration_ms: inp.pcm.duration() * 1000.0,
        grid: inp.grid.clone(),
        stems_used,
        elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
        accents,
        summary,
    }
}

/// English label of a kind (the app localises by id).
pub fn kind_label(kind: &str) -> &str {
    taxonomy().iter().find(|k| k.kind == kind).map(|k| k.label).unwrap_or(kind)
}

pub struct KindInfo {
    pub kind: &'static str,
    pub label: &'static str,
    pub label_ja: &'static str,
    pub color: &'static str,
    pub implemented: bool,
    /// How a light designer would use it.
    pub light: &'static str,
}

pub fn taxonomy() -> &'static [KindInfo] {
    const fn k(kind: &'static str, label: &'static str, label_ja: &'static str, color: &'static str, implemented: bool, light: &'static str) -> KindInfo {
        KindInfo { kind, label, label_ja, color, implemented, light }
    }
    static T: &[KindInfo] = &[
        k("synth_stab", "synth stab", "シンセスタブ", "#00D8FF", true, "flash or colour pop on the hit; one fixture per repeat; the pixel bar blinks the group's bar pattern"),
        k("chord_hit", "chord hit", "コードヒット", "#4D9BFF", true, "colour change that holds for the chord's length, fading with it"),
        k("vocal_chop", "vocal chop", "ボーカルチョップ", "#FF7AC8", true, "single-fixture ping in the vocal colour; chase one step per chop"),
        k("silence_gap", "dead stop", "無音ブレイク", "#FFFFFF", true, "blackout for exactly the gap, then everything back on the return"),
        k("bass_dropout", "bass drop-out", "ベース抜き", "#C8A27A", true, "kill the low-end wash / floor pars for the cut, keep the tops moving"),
        k("impact", "impact", "インパクト", "#FF3B30", true, "full-rig white hit with a fast decay over the accent's length; strobe burst when strength is high"),
        k("riser_peak", "riser peak", "ライザー頂点", "#FFD60A", true, "ramp dimmer / tilt / strobe rate over the lead-in and release on the peak"),
        k("reverse_swell", "reverse swell", "リバーススウェル", "#B48CFF", true, "fast fade-up into the landing, snap off on it (a reversed flash)"),
        k("crash", "crash", "クラッシュ", "#FFB3A7", true, "white bloom on the bar that decays with the cymbal; pixel bar sparkle fading out"),
        k("snare_roll_end", "snare roll end", "スネアロール終点", "#7CFF4F", true, "strobe accelerating through the roll (lead-in), hard cut or blinder on the last hit"),
        k("sub_drop", "sub drop", "サブドロップ", "#FF8A00", true, "tilt or pixel sweep downward for the glide; deep colour fading to black"),
        k("stutter", "stutter", "スタッター", "#1DE9B6", true, "freeze the look and strobe it at the slice rate for the stuttered stretch"),
        k("piano_stab", "piano stab", "ピアノスタブ", "#6FB7FF", false, "warm-white pops on alternating fixtures, house style"),
        k("guitar_stab", "guitar chord stab", "ギタースタブ", "#F5A25D", false, "amber hit on the front truss"),
        k("brass_stab", "brass stab", "ブラススタブ", "#FFC83D", false, "gold flash from the sides, quick decay"),
        k("orch_hit", "orchestral hit", "オーケストラヒット", "#E0483E", false, "full-rig colour slam, slower decay than an impact"),
        k("bass_stab", "bass stab / 808 hit", "ベーススタブ", "#D96B00", false, "floor fixtures thump in a deep colour"),
        k("bass_slide", "808 slide", "808スライド", "#FF6A3D", false, "colour glide or pan sweep following the pitch"),
        k("vocal_shout", "vocal shout / ad-lib", "シャウト", "#FF5FA2", false, "audience blinder or a centre-fixture pop"),
        k("vocal_entry", "vocal entry", "ボーカル入り", "#FF9BD6", false, "key light / front wash comes up for the phrase"),
        k("call_response", "call and response", "コール＆レスポンス", "#C77DFF", false, "left rig answers right rig, phrase by phrase"),
        k("drum_fill", "drum fill hit", "フィル", "#9BE564", false, "chase one step per fill hit across the rig"),
        k("perc_motif", "percussion motif (cowbell, clap, pew)", "パーカッションモチーフ", "#B8E986", false, "one dedicated fixture pings on every repeat of the motif"),
        k("downlifter", "downlifter", "ダウンリフター", "#8E7CFF", false, "dim and tilt down through the fall"),
        k("laser_zap", "laser / zap FX", "レーザーFX", "#E040FB", false, "single moving-head flick or a one-shot pixel streak"),
        k("tape_stop", "tape stop / pitch-down", "テープストップ", "#A0522D", false, "slow every movement and fade to black with the pitch"),
        k("scratch", "scratch", "スクラッチ", "#F0E68C", false, "quick left-right wipe following the scratch"),
        k("filter_open", "filter sweep opening", "フィルター開放", "#64B5F6", false, "saturation and brightness follow the cutoff as it opens"),
        k("noise_burst", "white-noise burst", "ノイズバースト", "#DADADA", false, "short white strobe burst"),
        k("drop_hit", "drop downbeat", "ドロップ頭", "#FF1744", false, "the whole show changes look on this beat"),
        k("key_change", "key change", "転調", "#00BFA5", false, "shift the whole palette by the interval"),
        k("lead_peak", "lead melody's highest note", "リード最高音", "#FFF176", false, "beam fan opens to its widest / brightest at the top note"),
        k("hook_sample", "recurring hook sample", "フックサンプル", "#EEFF41", false, "give the hook its own look and recall it on every return"),
        k("sidechain_pump", "sidechain pump", "サイドチェイン", "#80CBC4", false, "dimmer ducks on every beat with the pump's depth and release"),
        k("kick_dropout", "kick drop-out", "キック抜き", "#B0906F", false, "hold the beat chase still while the kick is away"),
        k("triplet_figure", "triplet figure", "三連フレーズ", "#9FA8DA", false, "switch the chase to triplet steps for the figure"),
        k("delay_throw", "delay throw / echo tail", "ディレイスロー", "#CE93D8", false, "echo the last flash at falling brightness on each repeat"),
        k("bell_ping", "bell / glass ping", "ベル", "#B2EBF2", false, "one narrow beam ping, pixel twinkle"),
        k("pitch_riser", "pitch-bend riser", "ピッチライザー", "#FFE57F", false, "hue rotates upward with the pitch"),
        k("tutti_hit", "tutti hit (everyone on one off-grid hit)", "トゥッティ", "#FF8A80", false, "full-rig bump exactly on the unison hit"),
    ];
    T
}

/// The per-track summary: recurring groups (most frequent first), counts per kind, one line.
pub fn summarise(accents: &[Accent], bpb: usize) -> Summary {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for a in accents {
        *counts.entry(a.kind.clone()).or_default() += 1;
    }
    let mut by_group: BTreeMap<&str, Vec<&Accent>> = BTreeMap::new();
    for a in accents {
        if let Some(g) = a.group.as_deref() {
            by_group.entry(g).or_default().push(a);
        }
    }
    let steps = 4 * bpb.max(1);
    let mut signature: Vec<SignatureGroup> = by_group
        .iter()
        .map(|(g, v)| {
            let n = v.len();
            let mut kc: BTreeMap<&str, usize> = BTreeMap::new();
            let mut bc: BTreeMap<&str, usize> = BTreeMap::new();
            let mut pcs = [0usize; 12];
            let mut ph16 = [0usize; 4];
            let mut bar = vec![0usize; steps];
            let mut bars_seen = std::collections::BTreeSet::new();
            for a in v {
                *kc.entry(a.kind.as_str()).or_default() += 1;
                *bc.entry(a.band.as_str()).or_default() += 1;
                if let Some(p) = a.pitch_class {
                    pcs[p as usize % 12] += 1;
                }
                ph16[((a.beat_phase * 4.0).round() as usize) % 4] += 1;
                let step = ((a.beat * 4.0).round() as i64).rem_euclid(steps as i64) as usize;
                bar[step] += 1;
                bars_seen.insert((a.beat / bpb.max(1) as f64).floor() as i64);
            }
            let top = |m: &BTreeMap<&str, usize>| m.iter().max_by_key(|(_, c)| **c).map(|(k, _)| k.to_string()).unwrap_or_default();
            let kind = top(&kc);
            let off = v.iter().filter(|a| a.offbeat).count() as f32 / n as f32;
            let pc = pcs.iter().enumerate().max_by_key(|(_, c)| **c).filter(|(_, c)| **c * 2 >= n).map(|(i, _)| i as u8);
            let phases: Vec<f32> = (0..4).filter(|&q| ph16[q] * 5 >= n).map(|q| q as f32 / 4.0).collect();
            let nbars = bars_seen.len().max(1);
            let bar_pattern: String = bar.iter().map(|&c| if c * 3 >= nbars { 'x' } else { '.' }).collect();
            let conf = v.iter().map(|a| a.confidence).sum::<f32>() / n as f32;
            let base = kind_label(&kind).to_string();
            let label = if off >= 0.6 { format!("off-beat {base}") } else { base };
            SignatureGroup {
                group: g.to_string(),
                kind,
                count: n,
                label,
                offbeat_share: (off * 100.0).round() / 100.0,
                band: top(&bc),
                pitch_class: pc,
                phases,
                bar_pattern,
                first_ms: v.iter().map(|a| a.t_ms).fold(f64::MAX, f64::min),
                confidence: (conf * 100.0).round() / 100.0,
            }
        })
        .collect();
    signature.sort_by(|a, b| (a.group.len(), &a.group).cmp(&(b.group.len(), &b.group)));
    signature.truncate(8);
    let mut parts: Vec<String> = signature.iter().take(3).map(|s| format!("{} ×{} (group {})", s.label, s.count, s.group)).collect();
    let mut rest: Vec<(&String, &usize)> = counts.iter().filter(|(k, _)| !signature.iter().take(3).any(|s| &s.kind == *k)).collect();
    rest.sort_by(|a, b| b.1.cmp(a.1));
    for (k, n) in rest.into_iter().take(4) {
        parts.push(format!("{} ×{}", kind_label(k), n));
    }
    let line = if parts.is_empty() { "No accents found".to_string() } else { format!("Signature: {}", parts.join(" · ")) };
    Summary { signature, counts, line }
}
