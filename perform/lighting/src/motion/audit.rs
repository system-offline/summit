//! [motion] The motion measure: what the wedges and the bars actually do, bar by bar, read from
//! the renderer's output (nothing guessed from cue types). `motion_audit` (example) prints it for
//! a folder of analyses; `tests/motion.rs` pins the shares so a regression towards "every other
//! light on / off" shows.
//!
//! One window = one bar (4 beats), 12 samples a beat. Per group (wedges; bars with their cells):
//!
//! | class | rule |
//! |---|---|
//! | dark | nothing above 4 % |
//! | static | no lit fixture changes by more than 15 % within the bar (washes, holds) |
//! | unison | every lit fixture does the same thing (whole-rig pulses, strobes) |
//! | alternation | the lit fixtures follow only TWO different curves: odd / even, every other, left / right, on / off flips |
//! | motion | three or more curves: something travels, bounces, opens, ripples or sparkles |
//!
//! Coordination: in bars where both groups move, the wedges' and the bars' pictures are reduced
//! to where the light is (centre of light across the stage, how far from the middle, how high on
//! the bars); the best correlation between a wedge curve and a bar curve within ± 1 beat is the
//! bar's score, ≥ 0.6 counts as "locked".

use std::sync::Arc;

use crate::render::DeckShow;
use crate::show::{Effect, SectionKind, Show};
use crate::venue::Venue;
use crate::{DeckInput, MixInput, Renderer, Settings};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Dark,
    Static,
    Unison,
    Alternation,
    Motion,
}

impl Class {
    pub const ALL: [Class; 5] = [Class::Dark, Class::Static, Class::Unison, Class::Alternation, Class::Motion];
    pub fn name(self) -> &'static str {
        match self {
            Class::Dark => "dark",
            Class::Static => "static",
            Class::Unison => "unison",
            Class::Alternation => "alternation",
            Class::Motion => "motion",
        }
    }
}

/// One bar of the show.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Window {
    /// Show beat the bar starts on.
    pub beat: f64,
    /// Index into `Show::sections` (usize::MAX outside).
    pub section: usize,
    pub kind: SectionKind,
    pub wedges: Class,
    pub bars: Class,
    /// Both groups move and their pictures are locked (score ≥ 0.6).
    pub locked: bool,
    pub score: f32,
    /// Effect names of the cues on top at mid-bar ("motif:chase", "motion:ping_pong", …).
    pub wedge_fx: String,
    pub bar_fx: String,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Report {
    pub windows: Vec<Window>,
}

/// Shares (0..1) of the lit bars per class, in `Class::ALL` order, and the lit bar count.
pub fn shares<'a>(ws: impl Iterator<Item = &'a Window>, group: impl Fn(&Window) -> Class) -> ([f32; 5], usize) {
    let mut n = [0usize; 5];
    for w in ws {
        n[group(w) as usize] += 1;
    }
    let lit: usize = n[1..].iter().sum();
    let mut out = [0.0; 5];
    for k in 1..5 {
        out[k] = if lit > 0 { n[k] as f32 / lit as f32 } else { 0.0 };
    }
    out[0] = n[0] as f32 / (lit + n[0]).max(1) as f32;
    (out, lit)
}

impl Report {
    /// Share of the lit wedge bars that are plain alternation.
    pub fn wedge_alternation(&self) -> f32 {
        shares(self.windows.iter(), |w| w.wedges).0[Class::Alternation as usize]
    }
    pub fn wedge_motion(&self) -> f32 {
        shares(self.windows.iter(), |w| w.wedges).0[Class::Motion as usize]
    }
    pub fn bar_alternation(&self) -> f32 {
        shares(self.windows.iter(), |w| w.bars).0[Class::Alternation as usize]
    }
    pub fn bar_motion(&self) -> f32 {
        shares(self.windows.iter(), |w| w.bars).0[Class::Motion as usize]
    }
    /// Share of the bars where both groups are lit in which their motion is locked together.
    pub fn locked(&self) -> f32 {
        let both: Vec<&Window> = self.windows.iter().filter(|w| w.wedges != Class::Dark && w.bars != Class::Dark).collect();
        if both.is_empty() {
            return 0.0;
        }
        both.iter().filter(|w| w.locked).count() as f32 / both.len() as f32
    }
}

pub fn effect_name(e: Option<&Effect>) -> String {
    match e {
        None => "solid".into(),
        Some(Effect::Chase { colors, .. }) => format!("chase{}", colors.len()),
        Some(Effect::Run { .. }) => "run".into(),
        Some(Effect::Pulse { spread, .. }) => if *spread != 0.0 { "pulse_wave".into() } else { "pulse".into() },
        Some(Effect::Rainbow { .. }) => "rainbow".into(),
        Some(Effect::Alternate { .. }) => "alternate".into(),
        Some(Effect::Sparkle { .. }) => "sparkle".into(),
        Some(Effect::Build(_)) => "build".into(),
        Some(Effect::Wave(_)) => "wave".into(),
        Some(Effect::Reveal(_)) => "reveal".into(),
        Some(Effect::Aperture(_)) => "aperture".into(),
        Some(Effect::Hits(_)) => "hits".into(),
        Some(Effect::Notes(_)) => "notes".into(),
        Some(Effect::Freeze(_)) => "freeze".into(),
        Some(Effect::Whites(_)) => "whites".into(),
        Some(Effect::Pixel(px)) => format!("pixel:{}", px.pattern.name()),
        Some(Effect::Sweep(s)) => format!("sweep:{}", s.family.id()),
        Some(Effect::Scroll(_)) => "scroll".into(),
        Some(Effect::Path(_)) => "path".into(),
        Some(Effect::Envelope(_)) => "envelope".into(),
        Some(Effect::Drift(_)) => "drift".into(),
        Some(Effect::Motif(m)) => format!("motif:{}{}", m.family.id(), if matches!(m.family, crate::motif::Family::Chase | crate::motif::Family::Alternate) { m.colors.len().to_string() } else { String::new() }),
        Some(Effect::Accent(_)) => "accent".into(),
        Some(Effect::Motion(m)) => format!("motion:{}", m.label()),
    }
}

const SPB: usize = 12; // samples per beat
const WIN: usize = 4 * SPB;

fn classify(tr: &[Vec<[f32; 3]>]) -> Class {
    // tr[fixture][sample] = emitted rgb 0..1
    let lit: Vec<&Vec<[f32; 3]>> = tr.iter().filter(|f| f.iter().any(|c| c[0].max(c[1]).max(c[2]) > 0.04)).collect();
    if lit.is_empty() {
        return Class::Dark;
    }
    let range = |f: &Vec<[f32; 3]>| (0..3).map(|k| f.iter().map(|c| c[k]).fold(f32::MIN, f32::max) - f.iter().map(|c| c[k]).fold(f32::MAX, f32::min)).fold(0.0f32, f32::max);
    if lit.iter().all(|f| range(f) < 0.15) {
        return Class::Static;
    }
    // distinct curves among the lit fixtures
    let same = |a: &Vec<[f32; 3]>, b: &Vec<[f32; 3]>| a.iter().zip(b.iter()).all(|(x, y)| (0..3).all(|k| (x[k] - y[k]).abs() < 0.07));
    let mut reps: Vec<&Vec<[f32; 3]>> = vec![];
    for f in &lit {
        if !reps.iter().any(|r| same(r, f)) {
            reps.push(f);
            if reps.len() >= 3 {
                return Class::Motion;
            }
        }
    }
    if reps.len() == 1 {
        Class::Unison
    } else {
        Class::Alternation
    }
}

fn corr(a: &[f32], b: &[f32], lag: isize) -> f32 {
    let n = a.len() as isize;
    let (mut sa, mut sb, mut m) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let j = i + lag;
        if j < 0 || j >= n {
            continue;
        }
        sa += a[i as usize];
        sb += b[j as usize];
        m += 1.0;
    }
    if m < 8.0 {
        return 0.0;
    }
    let (ma, mb) = (sa / m, sb / m);
    let (mut c, mut va, mut vb) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let j = i + lag;
        if j < 0 || j >= n {
            continue;
        }
        let (x, y) = (a[i as usize] - ma, b[j as usize] - mb);
        c += x * y;
        va += x * x;
        vb += y * y;
    }
    if va / m < 0.0015 || vb / m < 0.0015 {
        return 0.0;
    }
    c / (va * vb).sqrt()
}

/// Measure a show on a venue (deck playing from 0 to the end; no live layer, nothing is sent).
pub fn audit(show: &Show, venue: &Venue) -> Report {
    let mut r = Renderer::new(venue.clone());
    let bpm = if show.meta.bpm > 0.0 { show.meta.bpm } else { 120.0 };
    let off = show.meta.beat_offset_ms / 1000.0;
    let spb = 60.0 / bpm;
    let ps = Arc::new(r.prepare(show.clone()));
    r.decks[0] = Some(DeckShow { show: ps.clone(), gen: Some(1) });
    let settings = Settings { autoloop: None, flash_limit: 0, ..Default::default() } /* the show as written */;
    let x_of = |fi: usize| venue.fixtures[fi].position.map(|p| p[0]).unwrap_or(0.0);
    let mut wedges = venue.resolve_group("wedges");
    let mut bars = venue.resolve_group("bars");
    wedges.sort_by(|&a, &b| x_of(a).total_cmp(&x_of(b)));
    bars.sort_by(|&a, &b| x_of(a).total_cmp(&x_of(b)));
    let (xmin, xmax) = venue.fixtures.iter().map(|f| f.position.map(|p| p[0]).unwrap_or(0.0)).fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
    let nx = |fi: usize| if xmax > xmin { (x_of(fi) - xmin) / (xmax - xmin) } else { 0.5 };
    let end_beat = show.sections.iter().map(|s| s.end).fold(0.0f64, f64::max);
    let nwin = (end_beat / 4.0).floor().max(0.0) as usize;
    let mut out = Report::default();
    let mut now = 1000.0;
    let emit = |l: &crate::show::Look| -> [f32; 3] {
        let i = l.intensity.clamp(0.0, 1.0) / 255.0;
        let (w, a) = (l.color[3], l.color[4]);
        [(l.color[0] + w + a).min(255.0) * i, (l.color[1] + w + 0.75 * a).min(255.0) * i, (l.color[2] + w).min(255.0) * i]
    };
    let top_fx = |group: &[usize], t_ms: f64| -> String {
        // topmost track with an active, visible cue covering the group's first fixture
        for ti in (0..ps.groups.len()).rev() {
            if !group.first().is_some_and(|f| ps.groups[ti].contains(f)) {
                continue;
            }
            if let Some(c) = ps.compiled.active(ti, t_ms) {
                if matches!(c.cue.effect, Some(Effect::Accent(_))) || c.cue.effect.as_ref().is_some_and(|e| e.is_mask()) {
                    continue;
                }
                return effect_name(c.cue.effect.as_ref());
            }
        }
        "none".into()
    };
    for wi in 0..nwin {
        let b0 = wi as f64 * 4.0;
        let mut wt: Vec<Vec<[f32; 3]>> = vec![Vec::with_capacity(WIN); wedges.len()];
        let ncell: usize = bars.iter().map(|&fi| r.px.map.range(fi).len().max(1)).sum();
        let mut bt: Vec<Vec<[f32; 3]>> = vec![Vec::with_capacity(WIN); ncell];
        // light pictures: wedges (centre x, spread), bars (centre x, spread, height)
        let mut feats: [Vec<f32>; 5] = Default::default();
        for k in 0..WIN {
            let beat = b0 + k as f64 / SPB as f64;
            let pos = off + beat * spb;
            now += spb / SPB as f64;
            let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: pos, rate: 1.0, volume: 1.0, bpm, beat_offset: off, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
            r.render(&MixInput { decks: crate::render::pad2([d, DeckInput::default()]), crossfader: 0.0, published_at: 0.0 }, now, &settings);
            let (mut sw, mut sx, mut ss) = (0.0f32, 0.0f32, 0.0f32);
            for (j, &fi) in wedges.iter().enumerate() {
                let e = emit(&r.looks[fi]);
                wt[j].push(e);
                let l = e[0].max(e[1]).max(e[2]);
                sw += l;
                sx += l * nx(fi);
                ss += l * (nx(fi) - 0.5).abs() * 2.0;
            }
            feats[0].push(if sw > 0.02 { sx / sw } else { 0.5 });
            feats[1].push(if sw > 0.02 { ss / sw } else { 0.5 });
            let (mut bw, mut bx, mut bs, mut by) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            let mut ci = 0;
            for &fi in &bars {
                let rg = r.px.map.range(fi);
                let nc = rg.len().max(1);
                for c in 0..nc {
                    let l = if rg.len() > 1 && !r.px.uniform { r.px.cells[rg.start + c] } else { r.looks[fi] };
                    let e = emit(&l);
                    bt[ci].push(e);
                    ci += 1;
                    let lv = e[0].max(e[1]).max(e[2]);
                    bw += lv;
                    bx += lv * nx(fi);
                    bs += lv * (nx(fi) - 0.5).abs() * 2.0;
                    by += lv * (c as f32 + 0.5) / nc as f32;
                }
            }
            feats[2].push(if bw > 0.02 { bx / bw } else { 0.5 });
            feats[3].push(if bw > 0.02 { bs / bw } else { 0.5 });
            feats[4].push(if bw > 0.02 { by / bw } else { 0.5 });
        }
        let (cw, cb) = (classify(&wt), classify(&bt));
        let mut score = 0.0f32;
        if cw != Class::Dark && cb != Class::Dark {
            for a in 0..2 {
                for b in 2..5 {
                    for lag in -(SPB as isize)..=(SPB as isize) {
                        score = score.max(corr(&feats[a], &feats[b], lag).abs());
                    }
                }
            }
        }
        let mid = b0 + 2.0;
        let section = show.sections.iter().position(|s| s.start <= mid && mid < s.end).unwrap_or(usize::MAX);
        let kind = show.sections.get(section).map(|s| s.kind).unwrap_or(SectionKind::Other);
        let t_mid = show.to_ms(mid);
        out.windows.push(Window { beat: b0, section, kind, wedges: cw, bars: cb, locked: score >= 0.6, score, wedge_fx: top_fx(&wedges, t_mid), bar_fx: top_fx(&bars, t_mid) });
    }
    out
}
