//! [fuse] Sections "auto": one section list from v3, dsp4 and (when the track's stems are at hand) the
//! structure model. A child module of `sections`; design and measurements in perform/SECTIONS_EVAL.md.

use serde::{Deserialize, Serialize};

use super::segment::{self, Form};
use super::{Boundary, Drop1, SectionKind, Segment};
use crate::sections_ml::{self, ModelFrames};
use crate::vocals::VocalSpan;

/// One segmenter's answer.
#[derive(Clone, Debug, Default)]
pub(super) struct Candidate {
    pub sections: Vec<Segment>,
    pub boundaries: Vec<Boundary>,
    pub drop1: Option<Drop1>,
    pub segmenter: Option<segment::Report>,
}

pub(super) struct Input<'a> {
    pub beats: &'a [f64],
    pub bar_beats: &'a [usize],
    /// The analysis' bar lines (seconds).
    pub bars: &'a [f64],
    pub duration: f64,
    /// Per beat, 0..1.
    pub low: &'a [f32],
    pub high: &'a [f32],
    pub loud: &'a [f32],
    /// Per beat, dB.
    pub loud_db: &'a [f32],
    pub low_db: &'a [f32],
    pub v3: &'a Candidate,
    pub dsp4: &'a Candidate,
    pub model: Option<&'a ModelFrames>,
    /// The deck's bar lines when they are not `bars`.
    pub model_bars: Option<&'a [f64]>,
    /// "Model": the structure model decides wherever it ran.
    pub force_model: bool,
    pub vocals: &'a [VocalSpan],
}

/// Who decided a section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    /// Summit's own analysis (v3 and dsp4).
    #[default]
    Analysis,
    /// The structure model.
    Model,
    /// Both agreed.
    Both,
    /// The stems (bass and drums coming in or going out).
    Stems,
}

impl Method {
    /// For the "why" line: "decided by …".
    pub fn label(self) -> &'static str {
        match self {
            Method::Analysis => "the analysis",
            Method::Model => "the model",
            Method::Both => "the analysis and the model",
            Method::Stems => "the stems",
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Analysis => "analysis",
            Method::Model => "model",
            Method::Both => "both",
            Method::Stems => "stems",
        }
    }
}

/// Per section (same order as `Analysis::sections`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SectionWhy {
    pub start_bar: usize,
    pub kind: SectionKind,
    pub method: Method,
    /// 0..1.
    pub confidence: f32,
    /// What each method said about these bars: "v3 verse · dsp4 chorus · model chorus 84%".
    pub votes: String,
    pub why: String,
}

/// What "auto" did for a track (`Analysis::fused`; stored as the `sections_why` blob).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Report {
    /// "auto" | "analysis" | "model".
    pub algo: String,
    pub form: Form,
    pub form_score: f32,
    pub form_why: String,
    /// "song" | "club" | "bass": which fusion rules ran.
    pub route: String,
    /// Whether the structure model's output was used, and if not, why ("" when used).
    pub model_used: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model_note: String,
    /// The model has not run yet but will when the track is loaded on a deck or a show is made for it.
    #[serde(default)]
    pub model_pending: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stems_source: String,
    #[serde(default)]
    pub stems_ms: f64,
    #[serde(default)]
    pub model_ms: f64,
    pub sections: Vec<SectionWhy>,
    /// Mean section confidence.
    pub confidence: f32,
    /// Share of bars on which v3, dsp4 (and the model) give the same lighting class.
    pub agreement: f32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bar_phase_note: String,
    pub fuse_ms: f64,
}

/// The lighting class of a kind: what the methods are compared on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Class {
    Edge,
    Groove,
    Build,
    Peak,
    Low,
}

pub(super) fn class_of(k: SectionKind) -> Class {
    match k {
        SectionKind::Intro | SectionKind::Outro => Class::Edge,
        SectionKind::Build => Class::Build,
        SectionKind::Chorus | SectionKind::Drop => Class::Peak,
        SectionKind::Break | SectionKind::Bridge => Class::Low,
        _ => Class::Groove,
    }
}

/// A section of the fused list, on the fusion's bar lines.
#[derive(Clone, Debug)]
struct Sec {
    a: usize,
    b: usize,
    kind: SectionKind,
    method: Method,
    confidence: f32,
    why: String,
    /// The boundary's own why and confidence (start of the section).
    bwhy: String,
    bconf: f32,
    cuts: Vec<usize>,
}

/// A candidate's sections on the fusion's bar lines `fb`.
fn on_bars(c: &Candidate, fb: &[f64], c_beats: &[f64], method: Method) -> Vec<Sec> {
    let nearest = |t: f64| -> usize {
        let i = fb.partition_point(|&x| x < t);
        if i == 0 {
            0
        } else if i >= fb.len() {
            fb.len() - 1
        } else if t - fb[i - 1] <= fb[i] - t {
            i - 1
        } else {
            i
        }
    };
    let mut out: Vec<Sec> = vec![];
    for (i, s) in c.sections.iter().enumerate() {
        let a = if i == 0 { 0 } else { nearest(s.start) };
        let b = if i + 1 == c.sections.len() { fb.len() } else { nearest(c.sections[i + 1].start) };
        if b <= a {
            continue;
        }
        let bd = c.boundaries.iter().find(|x| x.beat == s.start_beat);
        // dsp4: the section's self-check; v3: how clear its boundary is
        let own = c.segmenter.as_ref().and_then(|r| r.sections.get(i)).map(|x| x.confidence);
        out.push(Sec {
            a,
            b,
            kind: s.kind,
            method,
            confidence: own.unwrap_or_else(|| bd.map_or(0.5, |x| x.confidence)),
            why: s.reason.clone(),
            bwhy: bd.map_or(String::new(), |x| x.why.clone()),
            bconf: bd.map_or(if i == 0 { 1.0 } else { 0.5 }, |x| x.confidence),
            // the method's own phrase cuts inside the section (same-label neighbours it merged)
            cuts: s.cuts.iter().filter_map(|&c| c_beats.get(c).map(|&t| nearest(t))).filter(|&c| c > a && c < b).collect(),
        });
    }
    if let Some(f) = out.first_mut() {
        f.a = 0;
    }
    out
}

fn beat_at(beats: &[f64], t: f64) -> usize {
    let i = beats.partition_point(|&x| x < t);
    if i > 0 && (i >= beats.len() || t - beats[i - 1] <= beats[i] - t) {
        i - 1
    } else {
        i.min(beats.len())
    }
}

fn kinds_per_bar(secs: &[Sec], n: usize) -> Vec<SectionKind> {
    let mut k = vec![SectionKind::Verse; n];
    for s in secs {
        for x in k.iter_mut().take(s.b.min(n)).skip(s.a) {
            *x = s.kind;
        }
    }
    k
}

/// The weights and thresholds of the fusion (tuned on nothing but round numbers; SECTIONS_EVAL.md "auto").
#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// Song form with the model: its vote against dsp4's and v3's.
    pub song: [f32; 3],
    /// Club form with the model: model, dsp4, v3.
    pub club: [f32; 3],
    /// Without the model: dsp4, v3.
    pub dsp: [f32; 2],
    /// Boundaries of different methods within this many bars are one boundary.
    pub join_bars: usize,
    /// A peak without drums (stems) keeps this share of its votes.
    pub no_drums: f32,
    /// How much a method's own confidence in a section scales its vote (0 = not at all).
    pub conf: f32,
    /// Club form: a peak this many dB under the track's loud bars starts losing votes (0 = off), down to
    /// `quiet_min` over the next `quiet_span` dB.
    pub quiet_db: f32,
    /// The same in song form (0 = off).
    pub quiet_song_db: f32,
    pub quiet_span: f32,
    pub quiet_min: f32,
    /// The bars at the start of a peak that are this many dB under the rest of it are its build (0 = off).
    pub lead_db: f32,
    /// (stems) … or still this many dB under the peak's bass (0 = off).
    pub lead_bass_db: f32,
    /// … without stems: the mix's bass band this far under the peak's (the kick and the bass both out).
    pub lead_low_db: f32,
    /// (club form, stems) a peak whose lead + vocals are this many dB under the track's fullest peak keeps
    /// `strip_keep` of its votes (0 = off).
    pub strip_db: f32,
    pub strip_keep: f32,
    /// Song form: a peak whose vocal stem is this far under the track's sung peaks (and under the top level)
    /// keeps `strip_keep` of its votes (0 = off).
    pub strip_song_db: f32,
    /// What a stem (or bass-band) step on a bar line adds to that bar when methods' boundaries are joined.
    pub step: f32,
    pub step_club: f32,
    /// What a method's phrase cut inside one of its sections adds to that bar (against 0.5–1 for a boundary).
    pub cut: f32,
    /// A low part (break, bridge) within this many dB of the track's top level keeps `quiet_min` of its votes.
    pub loud_low_db: f32,
    /// Carve a build out of the groove before a peak where the bass is out (see `fuse`).
    pub pre_bass: bool,
    /// Without stems: the bass band's step, dB, held two bars each side.
    pub mix_step_db: f32,
    /// Song form: a peak may start up to this many bars earlier where a method hears it and the level is already up (0 = off).
    pub early_bars: usize,
}

impl Default for Params {
    fn default() -> Self {
        Params { song: [1.6, 1.0, 0.6], club: [1.0, 1.05, 0.95], dsp: [1.0, 0.6], join_bars: 2, no_drums: 0.2, conf: 0.0, quiet_db: 1.5, quiet_song_db: 0.0, quiet_span: 4.0, quiet_min: 0.3, lead_db: 3.0, lead_bass_db: 10.0, lead_low_db: 12.0, strip_db: 6.0, strip_keep: 0.4, strip_song_db: 6.0, step: 0.5, step_club: 3.0, cut: 0.3, loud_low_db: 1.0, pre_bass: true, mix_step_db: 8.0, early_bars: 2 }
    }
}

impl Params {
    /// Lab: the defaults with "key=v[,v…];key=…" applied (`section_eval --params`, `segment_lab check --params`).
    pub fn parse(ps: &str) -> Params {
        let mut p = Params::default();
        for kv in ps.split(';').filter(|x| !x.is_empty()) {
            let (k, v) = kv.split_once('=').expect("key=value");
            let f: Vec<f32> = v.split(',').map(|x| x.parse().expect("number")).collect();
            match k {
                "song" => p.song = [f[0], f[1], f[2]],
                "club" => p.club = [f[0], f[1], f[2]],
                "dsp" => p.dsp = [f[0], f[1]],
                "join" => p.join_bars = f[0] as usize,
                "nodrums" => p.no_drums = f[0],
                "conf" => p.conf = f[0],
                "quiet" => (p.quiet_db, p.quiet_span, p.quiet_min) = (f[0], f[1], f[2]),
                "quietsong" => p.quiet_song_db = f[0],
                "lead" => p.lead_db = f[0],
                "strip" => (p.strip_db, p.strip_keep) = (f[0], f[1]),
                "leadbass" => p.lead_bass_db = f[0],
                "step" => p.step = f[0],
                "cut" => p.cut = f[0],
                "loudlow" => p.loud_low_db = f[0],
                "prebass" => p.pre_bass = f[0] > 0.0,
                "stripsong" => p.strip_song_db = f[0],
                "leadlow" => p.lead_low_db = f[0],
                "stepclub" => p.step_club = f[0],
                "mixstep" => p.mix_step_db = f[0],
                "early" => p.early_bars = f[0] as usize,
                _ => panic!("unknown parameter {k}"),
            }
        }
        p
    }
}

thread_local! {
    /// Lab only: parameters for this thread's next runs (`section_eval --params`).
    pub static PARAMS: std::cell::Cell<Option<Params>> = const { std::cell::Cell::new(None) };
}

const CLASSES: [Class; 5] = [Class::Edge, Class::Groove, Class::Build, Class::Peak, Class::Low];

struct Voter {
    name: &'static str,
    model: bool,
    w: f32,
    secs: Vec<Sec>,
    /// Per bar: index into `secs`.
    at: Vec<usize>,
}

impl Voter {
    fn new(name: &'static str, model: bool, w: f32, secs: Vec<Sec>, n: usize) -> Voter {
        let mut at = vec![0usize; n];
        for (i, s) in secs.iter().enumerate() {
            for x in at.iter_mut().take(s.b.min(n)).skip(s.a) {
                *x = i;
            }
        }
        Voter { name, model, w, secs, at }
    }
    fn sec(&self, bar: usize) -> &Sec {
        &self.secs[self.at[bar.min(self.at.len() - 1)]]
    }
}

pub(super) fn fuse(inp: &Input<'_>) -> (Candidate, Report) {
    let t0 = std::time::Instant::now();
    let p = PARAMS.with(|c| c.get()).unwrap_or_default();
    let fb: &[f64] = match inp.model_bars {
        Some(b) if b.len() >= 8 => b,
        _ => inp.bars,
    };
    let n = fb.len();
    let d4 = inp.dsp4.segmenter.clone().unwrap_or_default();
    let mut rep = Report { algo: if inp.force_model { "model" } else if inp.model.is_some() { "auto" } else { "analysis" }.into(), form: d4.form, form_score: d4.form_score, form_why: d4.form_why.clone(), ..Default::default() };

    let v3 = on_bars(inp.v3, fb, inp.beats, Method::Analysis);
    let dsp4 = on_bars(inp.dsp4, fb, inp.beats, Method::Analysis);
    // the model's sections, decoded on the same bar lines, and what the stems do per bar
    let mut ml: Vec<Sec> = vec![];
    let mut stems: Option<sections_ml::StemBars> = None;
    if let Some(m) = inp.model {
        let mp = sections_ml::Params::default();
        let (secs, _e) = sections_ml::decode(m, fb, inp.duration, &mp);
        for s in &secs {
            ml.push(Sec { a: s.start_bar, b: s.end_bar.min(n), kind: s.kind, method: Method::Model, confidence: s.confidence, why: s.why.clone(), bwhy: if s.evidence > 0.0 { format!("model boundary {:.0}%", s.evidence * 100.0) } else { "start of the build (stems)".into() }, bconf: s.confidence, cuts: s.cuts.clone() });
        }
        if ml.is_empty() {
            rep.model_note = "the model's output does not fit this track (too short, or no bar lines)".into();
        } else {
            stems = Some(sections_ml::stem_bars(m, fb, &mp));
            rep.model = m.model.clone();
            rep.stems_source = m.stems_source.clone();
            rep.stems_ms = m.stems_ms;
            rep.model_ms = m.model_ms;
            if let Some((k, hits, total)) = sections_ml::bar_phase(m, fb) {
                rep.bar_phase_note = format!("{hits} of the model's {total} clear boundaries sit {k} beat{} after a bar line: the grid's downbeat is probably off", if k == 1 { "" } else { "s" });
            }
        }
    }
    let have_model = !ml.is_empty();
    rep.model_used = have_model;
    let song = d4.form == Form::Song;
    rep.route = if song { "song" } else { "club" }.into();
    if n < 2 || dsp4.is_empty() || v3.is_empty() {
        let (kv, kd, km) = (kinds_per_bar(&v3, n), kinds_per_bar(&dsp4, n), kinds_per_bar(&ml, n));
        let out = finish(inp, fb, if dsp4.is_empty() { v3.clone() } else { dsp4.clone() }, &kv, &kd, have_model.then_some(&km[..]), &mut rep);
        return (out, rep);
    }

    // ---- the voters ----
    let mut voters: Vec<Voter> = vec![];
    if have_model {
        let w = if inp.force_model { [10.0, 1.0, 0.6] } else if song { p.song } else { p.club };
        voters.push(Voter::new("model", true, w[0], ml.clone(), n));
        voters.push(Voter::new("dsp4", false, w[1], dsp4.clone(), n));
        voters.push(Voter::new("v3", false, w[2], v3.clone(), n));
    } else {
        voters.push(Voter::new("dsp4", false, p.dsp[0], dsp4.clone(), n));
        voters.push(Voter::new("v3", false, p.dsp[1], v3.clone(), n));
    }

    // ---- boundaries: every method's, those within `join_bars` of each other joined on the strongest bar ----
    // (a 1–2 bar build before a peak is a pull-back, not a boundary of its own: put back at the end)
    let pullback = |s: &Sec, next: Option<&Sec>| s.kind == SectionKind::Build && s.b - s.a <= 2 && next.is_some_and(|x| class_of(x.kind) == Class::Peak);
    let mut strength = vec![0f32; n + 1];
    for v in &voters {
        for (i, s) in v.secs.iter().enumerate() {
            if s.a == 0 || s.a >= n || pullback(s, v.secs.get(i + 1)) {
                continue;
            }
            // the section after a pull-back starts where the pull-back's peak does: that boundary counts
            strength[s.a] += v.w * (0.5 + 0.5 * s.bconf);
        }
        // a method's phrase cuts are weak boundaries: they stay cuts unless the vote changes class there
        for s in &v.secs {
            for &c in &s.cuts {
                if c > 0 && c < n {
                    strength[c] += v.w * p.cut;
                }
            }
        }
    }
    // the bass or the drums coming in or going out on a bar line: from the stems, else the mix's bass band
    let low: Vec<f32> = (0..n)
        .map(|b| {
            let (x, y) = (beat_at(inp.beats, fb[b]).min(inp.low_db.len()), if b + 1 < n { beat_at(inp.beats, fb[b + 1]) } else { inp.beats.len() }.min(inp.low_db.len()));
            if y > x {
                10.0 * (inp.low_db[x..y].iter().map(|d| 10f32.powf(d / 10.0)).sum::<f32>() / (y - x) as f32).max(1e-9).log10()
            } else {
                -90.0
            }
        })
        .collect();
    let steps: Vec<Option<&'static str>> = match &stems {
        Some(st) => st.steps.clone(),
        None => {
            let usual = super::percentile(&low, 0.9);
            let mut out = vec![None; n];
            for b in 2..n.saturating_sub(1) {
                let (p0, p1, n0, n1) = (low[b - 2], low[b - 1], low[b], low[b + 1]);
                if n0.min(n1) - p0.max(p1) >= p.mix_step_db && n0.min(n1) > usual - 6.0 {
                    out[b] = Some("bass in");
                } else if p0.min(p1) - n0.max(n1) >= p.mix_step_db && p0.min(p1) > usual - 6.0 {
                    out[b] = Some("bass out");
                }
            }
            out
        }
    };
    for (b, x) in steps.iter().enumerate() {
        if x.is_some() && b > 0 && b < n {
            strength[b] += if song { p.step } else { p.step_club };
        }
    }
    let mut cuts: Vec<usize> = vec![0];
    let mut b = 1;
    while b < n {
        if strength[b] <= 0.0 || (steps[b].is_some() && voters.iter().all(|v| v.secs.iter().all(|s| s.a.abs_diff(b) > p.join_bars && s.cuts.iter().all(|c| c.abs_diff(b) > p.join_bars)))) {
            // (a stem step alone, with no method's boundary near it, is not a section start)
            b += 1;
            continue;
        }
        // the cluster: bars with a boundary, each within `join_bars` of the first
        let mut e = b;
        let mut best = b;
        while e < n && e - b <= p.join_bars {
            if strength[e] > strength[best] {
                best = e;
            }
            e += 1;
        }
        // stop the cluster at its last boundary bar
        cuts.push(best);
        b = (b + p.join_bars + 1).max(best + 1);
    }
    cuts.push(n);
    cuts.dedup();

    // ---- class of each piece: the weighted vote of the methods over its bars ----
    struct Piece {
        a: usize,
        b: usize,
        class: Class,
        share: f32,
        winners: Vec<usize>,
        votes: [f32; 5],
    }
    let ci = |c: Class| CLASSES.iter().position(|x| *x == c).unwrap();
    // level per bar, dB: the stems together when there are stems, else the mix
    let bar_db: Vec<f32> = match &stems {
        Some(st) => (0..n).map(|b| st.level(b, b + 1)).collect(),
        None => (0..n)
            .map(|b| {
                let (x, y) = (beat_at(inp.beats, fb[b]), if b + 1 < n { beat_at(inp.beats, fb[b + 1]) } else { inp.beats.len() });
                let v = &inp.loud_db[x.min(inp.loud_db.len())..y.min(inp.loud_db.len()).max(x.min(inp.loud_db.len()))];
                if v.is_empty() {
                    -90.0
                } else {
                    10.0 * (v.iter().map(|d| 10f32.powf(d / 10.0)).sum::<f32>() / v.len() as f32).max(1e-9).log10()
                }
            })
            .collect(),
    };
    let level = |a: usize, b: usize| -> f32 {
        let (a, b) = (a.min(n), b.min(n));
        if b <= a {
            return -90.0;
        }
        10.0 * (bar_db[a..b].iter().map(|d| 10f32.powf(d / 10.0)).sum::<f32>() / (b - a) as f32).max(1e-9).log10()
    };
    let top = super::percentile(&bar_db, 0.9);
    let mut pieces: Vec<Piece> = vec![];
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut votes = [0f32; 5];
        for v in &voters {
            for bar in a..b {
                let sc = v.sec(bar);
                votes[ci(class_of(sc.kind))] += v.w * (1.0 + p.conf * (sc.confidence - 0.5)) / (b - a) as f32;
            }
        }
        // a break / bridge at the track's top level is not a low part (0 = off)
        if p.loud_low_db > 0.0 && top - level(a, b) < p.loud_low_db {
            votes[ci(Class::Low)] *= p.quiet_min;
        }
        // club form: a drop is among the loudest bars of the track
        // (song form: only well under the level, `quiet_song_db`; a chorus need not be the loudest part)
        let quiet_db = if song { p.quiet_song_db } else { p.quiet_db };
        if quiet_db > 0.0 {
            let under = top - level(a, b);
            if under > quiet_db {
                votes[ci(Class::Peak)] *= (1.0 - (under - quiet_db) / p.quiet_span * (1.0 - p.quiet_min)).clamp(p.quiet_min, 1.0);
            }
        }
        // a peak needs the drums (stems)
        if let Some(st) = &stems {
            if !st.present(sections_ml::DRUMS, a, b, 12.0) {
                votes[ci(Class::Peak)] *= p.no_drums;
            }
        }
        let total: f32 = votes.iter().sum();
        // ties go to the first voter's class (the model in song form, else dsp4… by weight order)
        let mut best = ci(class_of(voters[0].sec((a + b) / 2).kind));
        for k in 0..5 {
            if votes[k] > votes[best] + 1e-4 {
                best = k;
            }
        }
        let class = CLASSES[best];
        let winners: Vec<usize> = (0..voters.len()).filter(|&i| (a..b).filter(|&bar| class_of(voters[i].sec(bar).kind) == class).count() * 2 > (b - a)).collect();
        pieces.push(Piece { a, b, class, share: votes[best] / total.max(1e-6), winners, votes });
    }
    // club form, stems: a peak with its lead and vocals stripped out (against the track's other peaks) and not
    // at the top level is the groove under the drop: a DJ outro, a drums-and-bass passage
    if let (false, Some(st), true) = (song, &stems, p.strip_db > 0.0) {
        let melodic = |a: usize, b: usize| -> f32 {
            let mut v: Vec<f32> = (a..b.min(st.levels.len())).map(|i| 10.0 * (10f32.powf(st.levels[i][sections_ml::OTHER] / 10.0) + 10f32.powf(st.levels[i][sections_ml::VOCALS] / 10.0)).max(1e-9).log10()).collect();
            v.sort_by(|x, y| x.total_cmp(y));
            v.get(v.len() / 2).copied().unwrap_or(-90.0)
        };
        let full = pieces.iter().filter(|x| x.class == Class::Peak && x.b - x.a >= 4).map(|x| melodic(x.a, x.b)).fold(f32::MIN, f32::max);
        for pc in pieces.iter_mut() {
            if pc.class == Class::Peak && melodic(pc.a, pc.b) < full - p.strip_db && level(pc.a, pc.b) < top - 1.0 {
                pc.votes[ci(Class::Peak)] *= p.strip_keep;
                let k = (0..5).max_by(|&x, &y| pc.votes[x].total_cmp(&pc.votes[y])).unwrap();
                if CLASSES[k] != Class::Peak {
                    pc.class = CLASSES[k];
                    let (a, b, c) = (pc.a, pc.b, pc.class);
                    pc.winners = (0..voters.len()).filter(|&j| (a..b).filter(|&bar| class_of(voters[j].sec(bar).kind) == c).count() * 2 > (b - a)).collect();
                    pc.share = pc.votes[k] / pc.votes.iter().sum::<f32>().max(1e-6);
                }
            }
        }
    }
    // song form, stems: a chorus is sung. A peak piece where the voice is out (against the track's other peaks)
    // and the level is under the top is the passage after the chorus, not more of it
    if let (true, Some(st), true) = (song, &stems, p.strip_song_db > 0.0) {
        let voice = |a: usize, b: usize| -> f32 {
            let mut v: Vec<f32> = (a..b.min(st.levels.len())).map(|i| st.levels[i][sections_ml::VOCALS]).collect();
            v.sort_by(|x, y| x.total_cmp(y));
            v.get(v.len() / 2).copied().unwrap_or(-90.0)
        };
        let full = pieces.iter().filter(|x| x.class == Class::Peak && x.b - x.a >= 4).map(|x| voice(x.a, x.b)).fold(f32::MIN, f32::max);
        for pc in pieces.iter_mut() {
            if pc.class == Class::Peak && voice(pc.a, pc.b) < full - p.strip_song_db && level(pc.a, pc.b) < top - 1.0 {
                pc.votes[ci(Class::Peak)] *= p.strip_keep;
                let k = (0..5).max_by(|&x, &y| pc.votes[x].total_cmp(&pc.votes[y])).unwrap();
                if CLASSES[k] != Class::Peak {
                    pc.class = CLASSES[k];
                    let (a, b, c) = (pc.a, pc.b, pc.class);
                    pc.winners = (0..voters.len()).filter(|&j| (a..b).filter(|&bar| class_of(voters[j].sec(bar).kind) == c).count() * 2 > (b - a)).collect();
                    pc.share = pc.votes[k] / pc.votes.iter().sum::<f32>().max(1e-6);
                }
            }
        }
    }
    // an intro / outro only at the ends
    let np = pieces.len();
    for i in 0..np {
        if pieces[i].class != Class::Edge {
            continue;
        }
        let at_start = pieces[..i].iter().all(|x| x.class == Class::Edge);
        let at_end = pieces[i + 1..].iter().all(|x| x.class == Class::Edge);
        if !(at_start || at_end) {
            // the next best class
            let mut v = pieces[i].votes;
            v[ci(Class::Edge)] = -1.0;
            let k = (0..5).max_by(|&x, &y| v[x].total_cmp(&v[y])).unwrap();
            pieces[i].class = if v[k] > 0.0 { CLASSES[k] } else { Class::Groove };
            let c = pieces[i].class;
            let (a, b) = (pieces[i].a, pieces[i].b);
            pieces[i].winners = (0..voters.len()).filter(|&j| (a..b).filter(|&bar| class_of(voters[j].sec(bar).kind) == c).count() * 2 > (b - a)).collect();
        }
    }
    // a build leads into a peak: otherwise it is what the other votes say (or a groove)
    for i in 0..np {
        if pieces[i].class == Class::Build && pieces.get(i + 1).is_none_or(|x| !matches!(x.class, Class::Peak | Class::Build)) {
            let mut v = pieces[i].votes;
            v[ci(Class::Build)] = -1.0;
            v[ci(Class::Edge)] = -1.0;
            let k = (0..5).max_by(|&x, &y| v[x].total_cmp(&v[y])).unwrap();
            pieces[i].class = if v[k] > 0.0 { CLASSES[k] } else { Class::Groove };
            let c = pieces[i].class;
            let (a, b) = (pieces[i].a, pieces[i].b);
            pieces[i].winners = (0..voters.len()).filter(|&j| (a..b).filter(|&bar| class_of(voters[j].sec(bar).kind) == c).count() * 2 > (b - a)).collect();
        }
    }

    // a short build between two peaks that is as loud as they are is part of the peak (a bass drop-out in a chorus)
    for i in 1..np.saturating_sub(1) {
        if pieces[i].class == Class::Build && pieces[i - 1].class == Class::Peak && pieces[i + 1].class == Class::Peak && pieces[i].b - pieces[i].a <= 4 {
            let around = level(pieces[i - 1].a, pieces[i - 1].b).min(level(pieces[i + 1].a, pieces[i + 1].b));
            if level(pieces[i].a, pieces[i].b) > around - p.lead_db {
                pieces[i].class = Class::Peak;
                pieces[i].winners.clear();
            }
        }
    }

    // song form: a bar or two before a peak that a method already hears as the chorus, at the chorus' level and
    // a step over the bars before, are the chorus' first bars (two methods' boundaries two bars apart, the
    // heavier one late: the lights would come in after the band)
    if song && p.early_bars > 0 {
        for i in 0..np.saturating_sub(1) {
            let (a, b) = (pieces[i].a, pieces[i].b);
            if pieces[i].class == Class::Peak || pieces[i + 1].class != Class::Peak || b - a > p.early_bars || a < 4 {
                continue;
            }
            let heard = voters.iter().any(|v| (a..b).all(|bar| class_of(v.sec(bar).kind) == Class::Peak));
            let next = level(b, (b + 4).min(pieces[i + 1].b));
            if heard && level(a, b) >= next - 1.0 && level(a, b) >= level(a - 4, a) + 1.0 {
                pieces[i].class = Class::Peak;
                let (c, x, y) = (Class::Peak, a, b);
                pieces[i].winners = (0..voters.len()).filter(|&j| (x..y).filter(|&bar| class_of(voters[j].sec(bar).kind) == c).count() * 2 > (y - x)).collect();
            }
        }
    }

    // ---- sections: the kind, who decided, why ----
    let mut chosen: Vec<Sec> = vec![];
    for (i, pc) in pieces.iter().enumerate() {
        let mid = (pc.a + pc.b) / 2;
        // the heaviest method that voted for the class names the kind and gives the reason
        let lead = pc.winners.iter().copied().max_by(|&x, &y| voters[x].w.total_cmp(&voters[y].w));
        let kind = match (pc.class, lead) {
            (Class::Edge, _) => {
                if pieces[..i].iter().all(|x| x.class == Class::Edge) {
                    SectionKind::Intro
                } else {
                    SectionKind::Outro
                }
            }
            (_, Some(l)) if class_of(voters[l].sec(mid).kind) == pc.class => voters[l].sec(mid).kind,
            (Class::Groove, _) => SectionKind::Verse,
            (Class::Build, _) => SectionKind::Build,
            (Class::Peak, _) => {
                if song {
                    SectionKind::Chorus
                } else {
                    SectionKind::Drop
                }
            }
            (Class::Low, _) => SectionKind::Break,
        };
        let any_model = pc.winners.iter().any(|&j| voters[j].model);
        let any_dsp = pc.winners.iter().any(|&j| !voters[j].model);
        let method = match (any_model, any_dsp) {
            (true, true) => Method::Both,
            (true, false) => Method::Model,
            _ => Method::Analysis,
        };
        let names: Vec<&str> = pc.winners.iter().map(|&j| voters[j].name).collect();
        let why = match lead {
            Some(l) => format!("{} ({})", voters[l].sec(mid).why, if names.len() > 1 { format!("{} agree", names.join(" and ")) } else { format!("{} alone", names.first().copied().unwrap_or("vote")) }),
            None => "no method holds this class over most of these bars: the weighted vote bar by bar".to_string(),
        };
        // the boundary: who put one within `join_bars`, and the strongest's why
        let near: Vec<(usize, &Sec)> = voters.iter().enumerate().filter_map(|(j, v)| v.secs.iter().find(|s| s.a > 0 && s.a.abs_diff(pc.a) <= p.join_bars).map(|s| (j, s))).collect();
        let exact = near.iter().filter(|(_, s)| s.a == pc.a).count();
        let bwhy = match near.iter().filter(|(_, s)| s.a == pc.a).max_by(|x, y| voters[x.0].w.total_cmp(&voters[y.0].w)).or(near.first()) {
            Some((j, s)) => format!("{}: {}{}", voters[*j].name, s.bwhy, if near.len() > 1 { format!(" ({} of {} methods on this bar, {} within {} bars)", exact, voters.len(), near.len(), p.join_bars) } else { String::new() }),
            None => String::new(),
        };
        let bwhy = match steps.get(pc.a).copied().flatten() {
            Some(x) if pc.a > 0 => format!("{bwhy}; {x} on this bar ({})", if stems.is_some() { "stems" } else { "bass band" }),
            _ => bwhy,
        };
        let bconf = if pc.a == 0 { 1.0 } else { (near.len() as f32 / voters.len() as f32) * 0.6 + 0.4 * near.iter().map(|(_, s)| s.bconf).fold(0.0, f32::max) };
        chosen.push(Sec { a: pc.a, b: pc.b, kind, method, confidence: (0.6 * pc.share + 0.4 * bconf).clamp(0.0, 1.0), why, bwhy, bconf, cuts: vec![] });
    }
    // neighbours of the same kind are one section (the bar line between them stays as a cut)
    let mut merged: Vec<Sec> = vec![];
    for s in chosen {
        match merged.last_mut() {
            Some(l) if l.kind == s.kind || (class_of(l.kind) == class_of(s.kind) && class_of(s.kind) != Class::Edge) => {
                let (la, sa) = ((l.b - l.a) as f32, (s.b - s.a) as f32);
                l.cuts.push(s.a);
                l.confidence = (l.confidence * la + s.confidence * sa) / (la + sa);
                if l.method != s.method {
                    l.method = if sa > la { s.method } else { l.method };
                }
                if sa > la {
                    l.why = s.why;
                    l.kind = s.kind;
                }
                l.b = s.b;
            }
            _ => merged.push(s),
        }
    }
    // the start of a peak is where the level steps up: bars before that are its build
    if p.lead_db > 0.0 {
        let mut k = 0;
        while k < merged.len() {
            let (a, b) = (merged[k].a, merged[k].b);
            if class_of(merged[k].kind) == Class::Peak && b - a >= 6 && k > 0 {
                let body = level(a + (b - a) / 2, b).max(level(a, b));
                // the bass the peak has (the bass stem, else the mix's bass band: kick and bass), and bars at its
                // start still without it
                let med = |v: &mut Vec<f32>| {
                    v.sort_by(|x, y| x.total_cmp(y));
                    v.get(v.len() / 2).copied().unwrap_or(-90.0)
                };
                let (body_bass, top_bass, need) = match &stems {
                    Some(st) => (med(&mut st.levels[a + (b - a) / 2..b.min(st.levels.len())].iter().map(|l| l[sections_ml::BASS]).collect()), st.reference[sections_ml::BASS], p.lead_bass_db),
                    None => (med(&mut low[a + (b - a) / 2..b].to_vec()), super::percentile(&low, 0.9), p.lead_low_db),
                };
                let bass_at = |r: usize| stems.as_ref().map_or(low[r], |st| st.levels[r][sections_ml::BASS]);
                let no_bass = |r: usize| need > 0.0 && body_bass > top_bass - 12.0 && bass_at(r) < body_bass - need;
                let mut r = a;
                while r < (a + (b - a) / 2).min(a + 8) && (bar_db[r] < body - p.lead_db || no_bass(r)) {
                    r += 1;
                }
                // (held: the bar after is up, and where it was the bass that was missing, the bass then stays)
                let by_bass = r > a && (a..r).any(|x| bar_db[x] >= body - p.lead_db);
                let stays = !by_bass || (r..(r + 4).min(b)).all(|x| !no_bass(x));
                if r > a && r < b && bar_db[r] >= body - p.lead_db / 2.0 && stays {
                    let prev_build = class_of(merged[k - 1].kind) == Class::Build;
                    if prev_build {
                        merged[k - 1].b = r;
                        merged[k].a = r;
                    } else {
                        let lead = Sec { a, b: r, kind: SectionKind::Build, method: if stems.is_some() { Method::Stems } else { Method::Analysis }, confidence: 0.5, why: format!("the level steps up {:.0} dB after these {} bars{}: the peak starts there", body - level(a, r), r - a, if (a..r).all(&no_bass) { ", and the bass comes in" } else { "" }), bwhy: merged[k].bwhy.clone(), bconf: merged[k].bconf, cuts: vec![] };
                        merged[k].a = r;
                        merged[k].bwhy = "the bar the level steps up".into();
                        merged.insert(k, lead);
                        k += 1;
                    }
                    let m = &mut merged[k];
                    m.cuts.retain(|&c| c > r);
                }
            }
            k += 1;
        }
    }
    // the bars before a peak with the bass (and kick) pulled out, after a groove that had it: the build into the
    // peak, whatever the methods called it (a breakdown bar, a riser over the last 4 bars)
    // (stems only: the mix's bass band is too coarse for it — the anchor set gets worse)
    if p.pre_bass && stems.is_some() {
        let mut k = 1;
        while k < merged.len() {
            let (a, b) = (merged[k].a, merged[k].b);
            let prev = (merged[k - 1].a, merged[k - 1].b);
            if class_of(merged[k].kind) == Class::Peak && class_of(merged[k - 1].kind) == Class::Groove && b - a >= 4 && prev.1 - prev.0 >= 6 {
                let med = |v: &mut Vec<f32>| {
                    v.sort_by(|x, y| x.total_cmp(y));
                    v.get(v.len() / 2).copied().unwrap_or(-90.0)
                };
                let bass_at = |r: usize| stems.as_ref().map_or(low[r], |st| st.levels[r][sections_ml::BASS]);
                let (top_bass, need) = match &stems {
                    Some(st) => (st.reference[sections_ml::BASS], p.lead_bass_db),
                    None => (super::percentile(&low, 0.9), p.lead_low_db),
                };
                let body_bass = med(&mut (a..b.min(a + 8)).map(bass_at).collect());
                let out = |r: usize| bass_at(r) < body_bass - need;
                let mut r = a;
                while r > prev.0 + 4 && a - r < 8 && out(r - 1) {
                    r -= 1;
                }
                // (the groove before had the bass: at least 3 of the 4 bars before the cut)
                let had = r >= prev.0 + 4 && (r - 4..r).filter(|&x| !out(x)).count() >= 3;
                if need > 0.0 && body_bass > top_bass - 12.0 && r < a && had {
                    merged[k - 1].b = r;
                    merged[k - 1].cuts.retain(|&c| c < r);
                    let sec = Sec {
                        a: r,
                        b: a,
                        kind: SectionKind::Build,
                        method: if stems.is_some() { Method::Stems } else { Method::Analysis },
                        confidence: 0.6,
                        why: format!("the bass is out for the {} bar{} before the peak ({})", a - r, if a - r == 1 { "" } else { "s" }, if stems.is_some() { "stems" } else { "bass band" }),
                        bwhy: "the bass drops out on this bar".into(),
                        bconf: 0.6,
                        cuts: vec![],
                    };
                    merged.insert(k, sec);
                    k += 1;
                }
            }
            k += 1;
        }
    }
    // pull-backs: a method's 1–2 bar build that ends on a fused peak start
    for v in &voters {
        for (i, s) in v.secs.iter().enumerate() {
            if !pullback(s, v.secs.get(i + 1)) {
                continue;
            }
            let Some(k) = merged.iter().position(|m| m.a == s.b && class_of(m.kind) == Class::Peak) else { continue };
            if k == 0 || class_of(merged[k - 1].kind) == Class::Build || class_of(merged[k - 1].kind) == Class::Peak || merged[k - 1].b - merged[k - 1].a <= s.b - s.a {
                continue;
            }
            merged[k - 1].b = s.a;
            merged[k - 1].cuts.retain(|&c| c < s.a);
            let sec = Sec { a: s.a, b: s.b, kind: SectionKind::Build, method: if v.model { Method::Stems } else { Method::Analysis }, confidence: s.confidence, why: format!("{} ({})", s.why, v.name), bwhy: format!("{}: {}", v.name, s.bwhy), bconf: s.bconf, cuts: vec![] };
            merged.insert(k, sec);
        }
    }

    // ---- agreement between the methods, per bar ----
    let (kv, kd, km) = (kinds_per_bar(&v3, n), kinds_per_bar(&dsp4, n), kinds_per_bar(&ml, n));
    let lit = |k: SectionKind| match class_of(k) {
        Class::Edge => Class::Groove,
        c => c,
    };
    let same = (0..n).filter(|&b| lit(kv[b]) == lit(kd[b]) && (!have_model || lit(km[b]) == lit(kd[b]))).count();
    rep.agreement = same as f32 / n.max(1) as f32;

    let out = finish(inp, fb, merged, &kv, &kd, have_model.then_some(&km[..]), &mut rep);
    rep.fuse_ms = t0.elapsed().as_secs_f64() * 1000.0;
    (out, rep)
}

/// The fused sections as `Segment`s and `Boundary`s on the analysis' beats, and the per-section report.
fn finish(inp: &Input<'_>, fb: &[f64], secs: Vec<Sec>, kv: &[SectionKind], kd: &[SectionKind], km: Option<&[SectionKind]>, rep: &mut Report) -> Candidate {
    let n = fb.len();
    let nbeats = inp.beats.len();
    let beat_of = |t: f64| -> usize {
        let i = inp.beats.partition_point(|&x| x < t);
        if i > 0 && (i >= nbeats || t - inp.beats[i - 1] <= inp.beats[i] - t) {
            i - 1
        } else {
            i.min(nbeats)
        }
    };
    let bar_of_beat = |beat: usize| inp.bar_beats.partition_point(|&b| b < beat).min(inp.bar_beats.len().saturating_sub(1));
    let mean = |v: &[f32], a: usize, b: usize| -> f32 {
        let (a, b) = (a.min(v.len()), b.min(v.len()));
        if b > a {
            v[a..b].iter().sum::<f32>() / (b - a) as f32
        } else {
            0.0
        }
    };
    // what the methods say over a bar range: the most common kind of each
    let vote = |k: &[SectionKind], a: usize, b: usize| -> SectionKind {
        let mut best = (0usize, SectionKind::Verse);
        for cand in [SectionKind::Intro, SectionKind::Verse, SectionKind::Build, SectionKind::Chorus, SectionKind::Drop, SectionKind::Break, SectionKind::Bridge, SectionKind::Outro] {
            let c = k[a.min(k.len())..b.min(k.len())].iter().filter(|&&x| x == cand).count();
            if c > best.0 {
                best = (c, cand);
            }
        }
        best.1
    };
    let mut out = Candidate::default();
    let mut conf_sum = 0.0;
    for s in &secs {
        let sb = if s.a == 0 { 0 } else { beat_of(fb[s.a]) };
        let eb = if s.b >= n { nbeats } else { beat_of(fb[s.b]) };
        if eb <= sb {
            continue;
        }
        let start = if s.a == 0 { 0.0 } else { fb[s.a] };
        let end = if s.b >= n { inp.duration } else { fb[s.b] };
        // trend: least-squares slope of loudness + highs, per 8 bars (as the DSP labellers)
        let len = (eb - sb) as f32;
        let val = |b: usize| 0.5 * inp.loud.get(b).copied().unwrap_or(0.0) + 0.5 * inp.high.get(b).copied().unwrap_or(0.0);
        let my = (sb..eb).map(val).sum::<f32>() / len;
        let (mut num, mut den) = (0f32, 0f32);
        for (i, b) in (sb..eb).enumerate() {
            let dx = i as f32 - (len - 1.0) / 2.0;
            num += dx * (val(b) - my);
            den += dx * dx;
        }
        out.sections.push(Segment {
            kind: s.kind,
            start,
            end,
            start_beat: sb,
            end_beat: eb,
            bars: s.b.min(n) - s.a,
            energy: mean(inp.loud, sb, eb),
            low: mean(inp.low, sb, eb),
            high: mean(inp.high, sb, eb),
            trend: if den > 0.0 { num / den * 8.0 } else { 0.0 },
            reason: s.why.clone(),
            cuts: s.cuts.iter().filter(|&&c| c > s.a && c < s.b).map(|&c| beat_of(fb[c])).filter(|&c| c > sb && c < eb).collect(),
        });
        if s.a > 0 {
            out.boundaries.push(Boundary { time: start, beat: sb, bar: bar_of_beat(sb), confidence: s.bconf, moved_bars: 0, on_phrase: false, drop1: false, why: s.bwhy.clone() });
        }
        let mut votes = format!("v3 {} · dsp4 {}", vote(kv, s.a, s.b).as_str(), vote(kd, s.a, s.b).as_str());
        if let Some(km) = km {
            votes += &format!(" · model {}", vote(km, s.a, s.b).as_str());
        }
        conf_sum += s.confidence;
        rep.sections.push(SectionWhy { start_bar: s.a, kind: s.kind, method: s.method, confidence: s.confidence, votes, why: s.why.clone() });
    }
    rep.confidence = conf_sum / rep.sections.len().max(1) as f32;
    // (dsp4's form and track-level report; its per-section rows belong to its own section list)
    out.segmenter = inp.dsp4.segmenter.clone().map(|mut r| {
        r.sections.clear();
        r
    });
    out
}

impl Report {
    /// One line for a track: "Sections: the analysis and the structure model (prepared stems), club form, 82% sure".
    pub fn summary(&self) -> String {
        let form = match self.form {
            Form::Club => "club form",
            Form::Song => "song form",
        };
        if self.model_used {
            format!("Sections: the analysis and the structure model ({}), {form}, {:.0}% sure", self.stems_source, self.confidence * 100.0)
        } else if self.model_note.is_empty() {
            format!("Sections: the analysis, {form}, {:.0}% sure", self.confidence * 100.0)
        } else {
            format!("Sections: the analysis, {form}, {:.0}% sure (structure model: {})", self.confidence * 100.0, self.model_note)
        }
    }

    /// Record why the model's frames were not there (after the analysis; the fusion itself only knows it had none).
    pub fn without_model(&mut self, u: &sections_ml::Unavailable) {
        if !self.model_used {
            self.model_note = u.why.clone();
            self.model_pending = u.later;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sections::segment::{Algo, Options};
    use crate::sections::{analyse_with, synth_track};

    #[test]
    fn params_parse_and_defaults() {
        let p = Params::parse("song=2,1,0.5;join=3;prebass=0;early=0");
        assert_eq!((p.song, p.join_bars, p.pre_bass, p.early_bars), ([2.0, 1.0, 0.5], 3, false, 0));
        assert_eq!(Params::default().early_bars, 2);
        assert_eq!(Params::parse("").club, Params::default().club);
    }

    /// Without the model's frames "auto" is the two analyses fused: one report row per section, each with a
    /// method and a confidence, Drop 1 on a section start, and the build ending where the kick comes back.
    #[test]
    fn auto_without_frames_is_the_fused_analysis() {
        let (pcm, bpm, off) = synth_track(22_050);
        let a = analyse_with(&pcm, 2, 22_050, bpm, off, false, &Options { algo: Some(Algo::Auto), ..Default::default() });
        let rep = a.fused.as_ref().expect("report");
        assert!(!rep.model_used && rep.algo == "analysis");
        assert_eq!(rep.sections.len(), a.sections.len());
        assert!(rep.sections.iter().all(|s| s.method == Method::Analysis && (0.0..=1.0).contains(&s.confidence) && !s.votes.is_empty()));
        let d = a.drop1.as_ref().expect("drop 1");
        assert!(a.sections.iter().any(|s| s.start_beat == d.beat), "a section starts on Drop 1");
        // 16-bar intro, 16-bar groove, 8-bar build, 16-bar drop: the build is bars 32–40
        let bar = 4.0 * 60.0 / bpm;
        let build = a.sections.iter().find(|s| s.kind == SectionKind::Build).expect("a build");
        assert!(((build.end - off) / bar - 40.0).abs() < 0.01 && ((build.start - off) / bar - 32.0).abs() < 0.01, "{:?}", a.sections.iter().map(|s| (s.kind, (s.start - off) / bar)).collect::<Vec<_>>());
        assert!(rep.summary().starts_with("Sections: the analysis, "));
        // why not: recorded after the fact
        let mut rep = rep.clone();
        rep.without_model(&sections_ml::Unavailable { why: "no prepared stems yet".into(), later: true });
        assert!(rep.model_pending && rep.summary().contains("no prepared stems yet"));
    }

    /// The model's frames survive the compact cache format.
    #[test]
    fn model_frames_round_trip() {
        let m = ModelFrames { fps: 100.0, boundary: vec![0.1, 0.9, 0.2], function: vec![0.1; 30], stems_db: vec![-20.0; 12], ..Default::default() };
        let b = ModelFrames::from_bytes(&m.to_bytes()).expect("parse");
        assert_eq!(b.boundary.len(), 3);
        assert!((b.boundary[1] - 0.9).abs() < 0.01);
    }
}
