//! Label-free checks of a section breakdown (perform/SECTIONS_EVAL.md, "dsp4 self-checks"):
//! nothing here uses hand labels or cues. Everything is measured against the audio itself
//! (vocal entries, level steps, repetition), against the same audio perturbed, or against
//! another version of the same song.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use summit_analysis::decode::decode_file;
use summit_analysis::sections::{analyse_with, Analysis, SectionKind};
use summit_analysis::segment::{self, Algo, Debug, Form, Options};
use summit_analysis::Pcm;

use super::Row;

fn mean(v: &[f32]) -> f32 {
    if v.is_empty() { 0.0 } else { v.iter().sum::<f32>() / v.len() as f32 }
}

/// Which form the genre tag suggests: Some(true) = club, Some(false) = song, None = can't say.
pub fn genre_class(g: &str) -> Option<bool> {
    let g = g.to_lowercase();
    const SONG: [&str; 20] = ["pop", "rock", "alternative", "country", "rap", "hip", "r&b", "punk", "indie", "soul", "folk", "metal", "top 40", "singer", "blues", "reggae", "latin", "jazz", "funk", "christmas"];
    const CLUB: [&str; 16] = ["house", "techno", "trance", "dubstep", "drum & bass", "bass", "electro house", "mainstage", "garage", "hardstyle", "breaks", "trap", "big room", "psy", "minimal", "hard dance"];
    if g.is_empty() || g.contains("dance pop") || g.contains("dance / pop") || g.contains("electro pop") {
        return None;
    }
    if CLUB.iter().any(|k| g.contains(k)) {
        return Some(true);
    }
    if SONG.iter().any(|k| g.contains(k)) {
        return Some(false);
    }
    None
}

/// A breakdown on the bars of the dsp4 debug dump.
pub struct OnBars {
    pub bounds: Vec<usize>,
    pub kind: Vec<SectionKind>,
    pub secs: Vec<(usize, usize, SectionKind)>,
}

pub fn on_bars(a: &Analysis, d: &Debug) -> OnBars {
    let n = d.bars.len();
    let bar_of = |t: f64| -> usize {
        let mut best = 0;
        for (j, &b) in d.bars.iter().enumerate() {
            if (b - t).abs() < (d.bars[best] - t).abs() {
                best = j;
            }
        }
        best
    };
    let mut secs = vec![];
    for (i, s) in a.sections.iter().enumerate() {
        let sa = if i == 0 { 0 } else { bar_of(s.start) };
        let sb = if i + 1 == a.sections.len() { n } else { bar_of(s.end) };
        if sb > sa {
            secs.push((sa, sb, s.kind));
        }
    }
    let mut kind = vec![SectionKind::Other; n];
    for &(a0, b0, k) in &secs {
        for x in kind.iter_mut().take(b0).skip(a0) {
            *x = k;
        }
    }
    // phrase cuts inside a section (same-label neighbours merged) move the look on too: they count as starts
    let mut bounds: Vec<usize> = secs.iter().skip(1).map(|s| s.0).collect();
    for s in &a.sections {
        for &c in &s.cuts {
            if let Some(&t) = a.beats.get(c) {
                bounds.push(bar_of(t));
            }
        }
    }
    bounds.sort_unstable();
    bounds.dedup();
    OnBars { bounds, kind, secs }
}

#[derive(Default, Clone, Debug)]
pub struct Metrics {
    pub sections: f32,
    /// Vocal entries / exits (the mix detector: voice off ≥ 4 bars ↔ on ≥ 4 bars): events, boundary
    /// on the bar, within ±1 bar, and boundaries early (−) / late (+) among the near misses (±1–4 bars).
    pub voc_events: f32,
    pub voc_exact: f32,
    pub voc_near: f32,
    pub voc_early: f32,
    pub voc_late: f32,
    /// Strong level steps (energy + bass over 2 bars each side): the same counts.
    pub step_events: f32,
    pub step_exact: f32,
    pub step_near: f32,
    pub step_early: f32,
    pub step_late: f32,
    /// Builds: how many, how many end on a lift (the next 2 bars louder than the build's last 2),
    /// and bars of build that run past a lift (overshoot) or stop short of one.
    pub builds: f32,
    pub builds_lift: f32,
    pub build_over: f32,
    pub build_short: f32,
    /// Bars lit against the audio: a drop / chorus look on quiet bars, a break look at full level.
    pub wrong_hi: f32,
    pub wrong_lo: f32,
    /// Same-label sections alike minus unlike (harmony + timbre), and how many sections had a peer.
    pub coherence: f32,
    pub coherence_n: f32,
    /// The proxy lighting cost, bar-equivalents per minute (see `cost`).
    pub cost: f32,
    pub minutes: f32,
}

/// Events: bars where a 0..1 curve switches between two stable states.
fn switches(v: &[f32], w: usize, lo: f32, hi: f32) -> Vec<usize> {
    let n = v.len();
    let mut out: Vec<usize> = vec![];
    for b in w..n.saturating_sub(w) {
        let (x, y) = (mean(&v[b - w..b]), mean(&v[b..b + w]));
        if (x < lo && y > hi) || (x > hi && y < lo) {
            let d = (y - x).abs();
            // keep the best bar of a run
            if let Some(&last) = out.last() {
                if b - last <= 2 {
                    let (px, py) = (mean(&v[last - w..last]), mean(&v[last..last + w]));
                    if d > (py - px).abs() {
                        *out.last_mut().unwrap() = b;
                    }
                    continue;
                }
            }
            out.push(b);
        }
    }
    out
}

fn steps(d: &Debug) -> Vec<usize> {
    let n = d.e.len();
    let s: Vec<f32> = (0..n)
        .map(|b| {
            if b < 2 || b + 2 > n {
                return 0.0;
            }
            mean(&d.e[b..b + 2]) + mean(&d.l[b..b + 2]) - mean(&d.e[b - 2..b]) - mean(&d.l[b - 2..b])
        })
        .collect();
    (2..n.saturating_sub(2)).filter(|&b| s[b].abs() > 0.45 && (b.saturating_sub(2)..(b + 3).min(n)).all(|k| s[k].abs() <= s[b].abs())).collect()
}

fn align(events: &[usize], bounds: &[usize]) -> (f32, f32, f32, f32) {
    let (mut exact, mut near, mut early, mut late) = (0f32, 0f32, 0f32, 0f32);
    for &e in events {
        let Some(off) = bounds.iter().map(|&b| b as i64 - e as i64).min_by_key(|o| o.abs()) else { continue };
        match off {
            0 => {
                exact += 1.0;
                near += 1.0;
            }
            -1 | 1 => near += 1.0,
            _ => {}
        }
        if off != 0 && off.abs() <= 4 {
            if off < 0 { early += 1.0 } else { late += 1.0 }
        }
    }
    (exact, near, early, late)
}

fn span_sim(d: &Debug, x: (usize, usize), y: (usize, usize)) -> Option<f32> {
    let n = d.bars.len();
    let m = (x.1 - x.0).min(y.1 - y.0).min(16);
    if m < 3 || x.0 == y.0 {
        return None;
    }
    let at = |xa: usize, ya: usize| (0..m).map(|k| 0.5 * (d.sc[(xa + k) * n + ya + k] + d.st[(xa + k) * n + ya + k])).sum::<f32>() / m as f32;
    Some(at(x.0, y.0).max(at(x.1 - m, y.1 - m)))
}

pub fn measure(a: &Analysis, d: &Debug) -> Metrics {
    let ob = on_bars(a, d);
    let n = d.bars.len();
    let mut m = Metrics { sections: ob.secs.len() as f32, minutes: (a.duration / 60.0) as f32, ..Default::default() };
    let ve = switches(&d.voc, 4, 0.15, 0.6);
    let (x, nr, e, l) = align(&ve, &ob.bounds);
    (m.voc_events, m.voc_exact, m.voc_near, m.voc_early, m.voc_late) = (ve.len() as f32, x, nr, e, l);
    let st = steps(d);
    let (x, nr, e, l) = align(&st, &ob.bounds);
    (m.step_events, m.step_exact, m.step_near, m.step_early, m.step_late) = (st.len() as f32, x, nr, e, l);
    // builds
    let lift = |b: usize| -> f32 {
        if b < 2 || b + 2 > n {
            return 0.0;
        }
        mean(&d.e[b..b + 2]) + mean(&d.l[b..b + 2]) - mean(&d.e[b - 2..b]) - mean(&d.l[b - 2..b])
    };
    for &(sa, sb, k) in &ob.secs {
        if k != SectionKind::Build || sb >= n {
            continue;
        }
        m.builds += 1.0;
        if lift(sb) > 0.10 || (sb >= 1 && sb + 1 <= n && d.e[sb] + d.l[sb] > d.e[sb - 1] + d.l[sb - 1] + 0.2) {
            m.builds_lift += 1.0;
        }
        // the biggest lift around the end of the build: is the end on it?
        let (lo, hi) = (sb.saturating_sub(4).max(sa + 1), (sb + 4).min(n - 1));
        if let Some(best) = (lo..=hi).max_by(|&p, &q| lift(p).total_cmp(&lift(q))) {
            if lift(best) > 0.45 && lift(best) > lift(sb) + 0.15 {
                if best < sb {
                    m.build_over += (sb - best) as f32;
                } else {
                    m.build_short += (best - sb) as f32;
                }
            }
        }
    }
    for b in 0..n {
        match ob.kind[b] {
            SectionKind::Drop | SectionKind::Chorus if d.e[b] < 0.45 => m.wrong_hi += 1.0,
            SectionKind::Break if d.e[b] >= 0.85 && d.l[b] >= 0.7 => m.wrong_lo += 1.0,
            _ => {}
        }
    }
    // repetition coherence
    let mut co = vec![];
    for (i, &(sa, sb, k)) in ob.secs.iter().enumerate() {
        if !matches!(k, SectionKind::Verse | SectionKind::Chorus | SectionKind::Drop | SectionKind::Break) {
            continue;
        }
        let same: Vec<f32> = ob.secs.iter().enumerate().filter(|(j, s)| *j != i && s.2 == k).filter_map(|(_, s)| span_sim(d, (sa, sb), (s.0, s.1))).collect();
        let other: Vec<f32> = ob.secs.iter().enumerate().filter(|(j, s)| *j != i && s.2 != k).filter_map(|(_, s)| span_sim(d, (sa, sb), (s.0, s.1))).collect();
        if !same.is_empty() && !other.is_empty() {
            co.push(mean(&same) - mean(&other));
        }
    }
    m.coherence = mean(&co);
    m.coherence_n = co.len() as f32;
    m.cost = cost(&m);
    m
}

/// The proxy lighting cost (bar-equivalents per minute): what a dancer would see go wrong.
/// A missed vocal entry or level step = 2 (the lights don't move when the music does), one bar off
/// = 1, a bar of build past its lift = 2, a bar of build missing before it = 1, a bar of drop /
/// chorus look on quiet music = 2, a bar of break look at full level = 1.
pub fn cost(m: &Metrics) -> f32 {
    let missed = (m.voc_events - m.voc_near) + (m.step_events - m.step_near);
    let off1 = (m.voc_near - m.voc_exact) + (m.step_near - m.step_exact);
    (2.0 * missed + off1 + 2.0 * m.build_over + m.build_short + 2.0 * m.wrong_hi + m.wrong_lo) / m.minutes.max(0.5)
}

// ------------------------------------------------------------------ stability

fn perturbed(pcm: &Pcm, which: usize) -> (Pcm, f64) {
    let ch = pcm.channels.max(1) as usize;
    match which {
        // −6 dB
        0 => (Pcm { sample_rate: pcm.sample_rate, channels: pcm.channels, samples: pcm.samples.iter().map(|x| x * 0.5).collect() }, 1.0),
        // a treble tilt: about +4 dB above 2 kHz
        1 => {
            let k = (-2.0 * std::f32::consts::PI * 2000.0 / pcm.sample_rate as f32).exp();
            let mut lp = vec![0f32; ch];
            let mut out = Vec::with_capacity(pcm.samples.len());
            for (i, &x) in pcm.samples.iter().enumerate() {
                let c = i % ch;
                lp[c] = k * lp[c] + (1.0 - k) * x;
                out.push(0.8 * (x + 0.6 * (x - lp[c])));
            }
            (Pcm { sample_rate: pcm.sample_rate, channels: pcm.channels, samples: out }, 1.0)
        }
        // 1.5 % slower (linear resampling; the grid is scaled with it)
        _ => {
            let f = 1.015f64;
            let frames = pcm.samples.len() / ch;
            let nf = (frames as f64 * f) as usize;
            let mut out = Vec::with_capacity(nf * ch);
            for i in 0..nf {
                let p = i as f64 / f;
                let (a, fr) = (p as usize, (p - p.floor()) as f32);
                let b = (a + 1).min(frames - 1);
                for c in 0..ch {
                    out.push(pcm.samples[a * ch + c] * (1.0 - fr) + pcm.samples[b * ch + c] * fr);
                }
            }
            (Pcm { sample_rate: pcm.sample_rate, channels: pcm.channels, samples: out }, f)
        }
    }
}

/// (share of the baseline's section starts found on the same bar, share of time with the same label)
fn agree(base: &Analysis, other: &Analysis, f: f64) -> (f32, f32) {
    let bar = 4.0 * 60.0 / base.bpm;
    let b0: Vec<f64> = base.sections.iter().skip(1).map(|s| s.start).collect();
    let b1: Vec<f64> = other.sections.iter().skip(1).map(|s| s.start / f).collect();
    let hit = |x: &[f64], y: &[f64]| x.iter().filter(|&&t| y.iter().any(|&u| (u - t).abs() < 0.5 * bar)).count() as f32;
    let (p, r) = (hit(&b1, &b0) / b1.len().max(1) as f32, hit(&b0, &b1) / b0.len().max(1) as f32);
    let fm = if p + r > 0.0 { 2.0 * p * r / (p + r) } else { 1.0 };
    let steps = (base.duration / 0.5) as usize;
    let same = (0..steps).filter(|&i| {
        let t = i as f64 * 0.5 + 0.25;
        base.section_at(t).map(|s| s.kind) == other.section_at(t * f).map(|s| s.kind)
    });
    (fm, same.count() as f32 / steps.max(1) as f32)
}

pub fn stability(pcm: &Pcm, r: &Row, algo: Algo, base: &Analysis) -> (f32, f32) {
    let (mut fb, mut lb) = (0f32, 0f32);
    for which in 0..3 {
        let (p, f) = perturbed(pcm, which);
        let a = analyse_with(&p.samples, p.channels as usize, p.sample_rate, r.bpm / f, r.first * f, r.bpm.is_finite(), &Options { algo: Some(algo), vocals: None, ..Default::default() });
        let (x, y) = agree(base, &a, f);
        fb += x / 3.0;
        lb += y / 3.0;
    }
    (fb, lb)
}

// ------------------------------------------------------------------ versions of one song

fn cos(a: &[f32], b: &[f32]) -> f32 {
    let (mut ab, mut aa, mut bb) = (0f32, 0f32, 0f32);
    for (x, y) in a.iter().zip(b.iter()) {
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    ab / (aa.sqrt() * bb.sqrt() + 1e-9)
}

/// What the lights do with a label: peak (chorus, drop), groove, low, build.
fn look(k: SectionKind) -> u8 {
    match k {
        SectionKind::Chorus | SectionKind::Drop => 0,
        SectionKind::Verse | SectionKind::Bridge | SectionKind::Other => 1,
        SectionKind::Intro | SectionKind::Outro | SectionKind::Break => 2,
        SectionKind::Build => 3,
    }
}

/// Section starts of A carried to B through the harmony (8 bars around each start, aligned bar
/// for bar wherever B plays the same 8 bars): the share that B also starts a section on (±1 bar),
/// the share of those where the label that starts is the same, and how many were carried.
pub fn transfer(da: &Debug, a: &OnBars, db: &Debug, b: &OnBars) -> (f32, f32, f32) {
    let (na, nb) = (da.bars.len(), db.bars.len());
    let (mut found, mut same, mut total) = (0f32, 0f32, 0f32);
    for &x in &a.bounds {
        if x < 4 || x + 4 > na {
            continue;
        }
        let score = |j: usize| -> f32 { (0..8).map(|k| cos(&da.chroma[x - 4 + k], &db.chroma[j - 4 + k])).sum::<f32>() / 8.0 };
        let sc: Vec<f32> = (0..nb).map(|j| if j < 4 || j + 4 > nb { -1.0 } else { score(j) }).collect();
        for j in 4..nb.saturating_sub(4) {
            if sc[j] >= 0.6 && sc[j] >= sc[j - 1] && sc[j] >= sc[j + 1] {
                total += 1.0;
                if let Some(&y) = b.bounds.iter().find(|&&y| y.abs_diff(j) <= 1) {
                    found += 1.0;
                    if look(a.kind[x]) == look(b.kind[y.min(nb - 1)]) {
                        same += 1.0;
                    }
                }
            }
        }
    }
    (found, same, total)
}

// ------------------------------------------------------------------ the run

struct TrackOut {
    row: Row,
    m: [Metrics; 2],
    stab: Option<[(f32, f32); 2]>,
    form: Form,
    form_score: f32,
    self_check: f32,
    plaus: f32,
    feats: Vec<f32>,
    ms: [f64; 2],
    seg_ms: f64,
    voc_ms: f64,
    debug: Debug,
    on: [OnBars; 2],
}

fn base_title(t: &str) -> String {
    let t = t.split(" — ").next().unwrap_or(t);
    let artist = t.len();
    let _ = artist;
    let cut = t.find(|c| c == '(' || c == '[').unwrap_or(t.len());
    t[..cut].to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

pub fn run(list: &[Row], args: &[String]) {
    let do_stab = args.iter().any(|a| a == "--stability");
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1).cloned());
    let frames_dir = opt("--frames").map(std::path::PathBuf::from);
    let pair: Vec<Algo> = opt("--pair").unwrap_or_else(|| "v3,dsp4".into()).split(',').map(|a| Algo::parse(a).expect("--pair: v3 | dsp4 | analysis | auto | model")).collect();
    assert!(pair.len() == 2, "--pair A,B");
    let names = format!("{} → {}", pair[0].as_str(), pair[1].as_str());
    let params = opt("--params").map(|p| summit_analysis::sections::fuse::Params::parse(&p));
    let optvals: Vec<String> = ["--frames", "--pair", "--params"].iter().filter_map(|k| opt(k)).collect();
    let out_path = args.iter().find(|a| !a.starts_with("--") && !optvals.contains(a)).cloned();
    segment::set_debug(true);
    let next = Mutex::new(0usize);
    let results: Mutex<Vec<TrackOut>> = Mutex::new(vec![]);
    std::thread::scope(|sc| {
        for _ in 0..4 {
            sc.spawn(|| loop {
                let i = {
                    let mut g = next.lock().unwrap();
                    let i = *g;
                    *g += 1;
                    i
                };
                let Some(r) = list.get(i) else { break };
                let Ok(pcm) = decode_file(Path::new(&r.path), None) else { continue };
                if pcm.duration() < 60.0 || pcm.duration() > 900.0 {
                    continue;
                }
                // [fuse] `--pair A,B` (v3 | dsp4 | analysis | auto | model; default v3,dsp4); auto / model read the
                // cached model frames (`--frames DIR`, DIR/<id>.mf) and skip tracks without them
                let frames = frames_dir.as_ref().and_then(|d| std::fs::read(d.join(format!("{}.mf", r.id))).ok()).and_then(|b| summit_analysis::sections_ml::ModelFrames::from_bytes(&b));
                if pair.iter().any(|a| a.wants_model()) && frames.is_none() {
                    continue;
                }
                // `--params "key=v;…"`: fusion parameters for the second of the pair (lab: A/B of one rule)
                let run_as = |algo: Algo| analyse_with(&pcm.samples, pcm.channels as usize, pcm.sample_rate, r.bpm, r.first, r.bpm.is_finite(), &Options { algo: Some(algo), model: frames.as_ref(), ..Default::default() });
                summit_analysis::sections::fuse::PARAMS.with(|c| c.set(params));
                let a4 = run_as(pair[1]);
                summit_analysis::sections::fuse::PARAMS.with(|c| c.set(None));
                let Some(d) = segment::take_debug().or_else(|| {
                    super::run(&pcm, r, Algo::Dsp4);
                    segment::take_debug()
                }) else {
                    continue;
                };
                let a3 = run_as(pair[0]);
                let _ = segment::take_debug();
                let Some(rep) = a4.segmenter.clone().or_else(|| a3.segmenter.clone()).or_else(|| super::run(&pcm, r, Algo::Dsp4).segmenter) else { continue };
                let stab = (do_stab && frames.is_none()).then(|| [stability(&pcm, r, pair[0], &a3), stability(&pcm, r, pair[1], &a4)]);
                let t = TrackOut {
                    row: r.clone(),
                    m: [measure(&a3, &d), measure(&a4, &d)],
                    stab,
                    form: rep.form,
                    form_score: rep.form_score,
                    self_check: rep.self_check,
                    plaus: rep.plausibility,
                    feats: rep.form_features.clone(),
                    ms: [a3.elapsed_ms, a4.elapsed_ms],
                    seg_ms: rep.elapsed_ms,
                    voc_ms: rep.vocals_ms,
                    on: [on_bars(&a3, &d), on_bars(&a4, &d)],
                    debug: d,
                };
                results.lock().unwrap().push(t);
            });
        }
    });
    let mut res = results.into_inner().unwrap();
    res.sort_by(|a, b| a.row.id.cmp(&b.row.id));
    if let Some(p) = &out_path {
        let mut s = String::from("id\tgenre\tclass\tform\tform_score\tself_check\tplausibility\tcost_v3\tcost_dsp4\tsections_v3\tsections_dsp4\tstab_bound_v3\tstab_bound_dsp4\tstab_label_v3\tstab_label_dsp4\ttitle\tfeatures\n");
        for t in &res {
            let st = t.stab.unwrap_or([(f32::NAN, f32::NAN); 2]);
            s += &format!(
                "{}\t{}\t{}\t{:?}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{}\t{}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{}\t{}\n",
                t.row.id,
                t.row.genre,
                match genre_class(&t.row.genre) {
                    Some(true) => "club",
                    Some(false) => "song",
                    None => "mixed",
                },
                t.form,
                t.form_score,
                t.self_check,
                t.plaus,
                t.m[0].cost,
                t.m[1].cost,
                t.m[0].sections,
                t.m[1].sections,
                st[0].0,
                st[1].0,
                st[0].1,
                st[1].1,
                t.row.title,
                t.feats.iter().map(|x| format!("{x:.3}")).collect::<Vec<_>>().join(",")
            );
        }
        std::fs::write(p, s).expect("write");
    }
    // ---- tables ----
    let class = |t: &TrackOut| match genre_class(&t.row.genre) {
        Some(true) => "club genres",
        Some(false) => "song genres",
        None => "mixed / untagged",
    };
    let mut groups: BTreeMap<String, Vec<&TrackOut>> = BTreeMap::new();
    for t in &res {
        groups.entry("ALL".into()).or_default().push(t);
        groups.entry(class(t).into()).or_default().push(t);
    }
    let mut by_genre: BTreeMap<String, Vec<&TrackOut>> = BTreeMap::new();
    for t in &res {
        if !t.row.genre.is_empty() {
            by_genre.entry(format!("  {}", t.row.genre)).or_default().push(t);
        }
    }
    for (g, v) in by_genre {
        if v.len() >= 6 {
            groups.insert(g, v);
        }
    }
    let pct = |a: f32, b: f32| if b > 0.0 { format!("{:>3.0}%", 100.0 * a / b) } else { "  – ".into() };
    if std::env::var("LAB_MISSES").is_ok() {
        for t in res.iter().take(40) {
            let d = &t.debug;
            let st = steps(d);
            let miss: Vec<String> = st.iter().filter(|&&e| !t.on[1].bounds.iter().any(|&b| b.abs_diff(e) <= 0)).map(|&e| format!("\n   {e}(near {:?}) e/l/ev: {}", t.on[1].bounds.iter().map(|&b| b as i64 - e as i64).min_by_key(|o| o.abs()), (e.saturating_sub(3)..(e + 4).min(d.e.len())).map(|k| format!("{}{:.0}/{:.0}/{:.0}", if k == e { "*" } else { "" }, d.e[k] * 100.0, d.l[k] * 100.0, d.evidence[k][0] * 100.0)).collect::<Vec<_>>().join("  "))).collect();
            println!("{} {} missed steps: {}", t.row.id, t.row.title, miss.join(" "));
        }
    }
    println!("\n### Label-free checks, {names} ({} tracks)\n", res.len());
    println!("| group | n | sections | cost/min | vocal entry on bar | ±1 bar | early:late | level step on bar | ±1 bar | early:late | builds ending on a lift | build bars past lift /track | coherence (n) |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    for (g, v) in &groups {
        let sum = |k: usize, f: &dyn Fn(&Metrics) -> f32| v.iter().map(|t| f(&t.m[k])).sum::<f32>();
        let cell = |f: &dyn Fn(usize) -> String| format!("{} → {}", f(0), f(1));
        let n = v.len() as f32;
        println!(
            "| {g} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            v.len(),
            cell(&|k| format!("{:.1}", sum(k, &|m| m.sections) / n)),
            cell(&|k| format!("{:.2}", sum(k, &|m| m.cost) / n)),
            cell(&|k| pct(sum(k, &|m| m.voc_exact), sum(k, &|m| m.voc_events))),
            cell(&|k| pct(sum(k, &|m| m.voc_near), sum(k, &|m| m.voc_events))),
            cell(&|k| format!("{:.0}:{:.0}", sum(k, &|m| m.voc_early), sum(k, &|m| m.voc_late))),
            cell(&|k| pct(sum(k, &|m| m.step_exact), sum(k, &|m| m.step_events))),
            cell(&|k| pct(sum(k, &|m| m.step_near), sum(k, &|m| m.step_events))),
            cell(&|k| format!("{:.0}:{:.0}", sum(k, &|m| m.step_early), sum(k, &|m| m.step_late))),
            cell(&|k| format!("{} of {:.0}", pct(sum(k, &|m| m.builds_lift), sum(k, &|m| m.builds)), sum(k, &|m| m.builds))),
            cell(&|k| format!("{:.2}", sum(k, &|m| m.build_over) / n)),
            cell(&|k| {
                let w = sum(k, &|m| m.coherence_n);
                format!("{:.2} ({:.0})", if w > 0.0 { sum(k, &|m| m.coherence * m.coherence_n) / w } else { 0.0 }, w)
            }),
        );
    }
    // where the proxy cost comes from (bar-equivalents per minute, the weights of `cost`)
    println!("\n### The proxy cost in parts (per minute), {names}\n");
    println!("| group | missed entries / steps ×2 | one bar off | build past its lift ×2 | build short of it | peak look on quiet bars ×2 | break look at full level |");
    println!("|---|---|---|---|---|---|---|");
    for (g, v) in &groups {
        let mins = |k: usize| v.iter().map(|t| t.m[k].minutes.max(0.5)).sum::<f32>();
        let part = |f: &dyn Fn(&Metrics) -> f32| format!("{:.2} → {:.2}", v.iter().map(|t| f(&t.m[0])).sum::<f32>() / mins(0), v.iter().map(|t| f(&t.m[1])).sum::<f32>() / mins(1));
        println!(
            "| {g} | {} | {} | {} | {} | {} | {} |",
            part(&|m| 2.0 * ((m.voc_events - m.voc_near) + (m.step_events - m.step_near))),
            part(&|m| (m.voc_near - m.voc_exact) + (m.step_near - m.step_exact)),
            part(&|m| 2.0 * m.build_over),
            part(&|m| m.build_short),
            part(&|m| 2.0 * m.wrong_hi),
            part(&|m| m.wrong_lo),
        );
    }
    if do_stab {
        println!("\n### Stability under −6 dB, a +4 dB treble tilt and a 1.5 % stretch (mean of the three), {names}\n");
        println!("| group | n | section starts kept (F) | time with the same label |");
        println!("|---|---|---|---|");
        for (g, v) in &groups {
            let n = v.len() as f32;
            let s = |k: usize, w: usize| v.iter().map(|t| t.stab.map_or(0.0, |s| if w == 0 { s[k].0 } else { s[k].1 })).sum::<f32>() / n;
            println!("| {g} | {} | {:.0}% → {:.0}% | {:.0}% → {:.0}% |", v.len(), 100.0 * s(0, 0), 100.0 * s(1, 0), 100.0 * s(0, 1), 100.0 * s(1, 1));
        }
    }
    // form vs genre tag
    println!("\n### dsp4 form against the genre tag\n");
    let tagged: Vec<&TrackOut> = res.iter().filter(|t| genre_class(&t.row.genre).is_some()).collect();
    let ok = |want: bool| {
        let v: Vec<&&TrackOut> = tagged.iter().filter(|t| genre_class(&t.row.genre) == Some(want)).collect();
        let hit = v.iter().filter(|t| (t.form == Form::Club) == want).count();
        (hit, v.len())
    };
    let (c, cn) = ok(true);
    let (s, sn) = ok(false);
    println!("club-genre tracks called club form: {c} of {cn}; song-genre tracks called song form: {s} of {sn}");
    let mut wrong: Vec<&&TrackOut> = tagged.iter().filter(|t| genre_class(&t.row.genre) != Some(t.form == Form::Club)).collect();
    wrong.sort_by(|a, b| b.form_score.abs().total_cmp(&a.form_score.abs()));
    for t in wrong.iter().take(12) {
        println!("  against the tag: {} [{}] {:?} {:+.2}  {}", t.row.id, t.row.genre, t.form, t.form_score, t.row.title);
    }
    // self-check calibration: does a low self-check predict a high cost / low stability?
    println!("\n### dsp4 self-check calibration (tracks sorted by self-check, in thirds)\n");
    let mut by: Vec<&TrackOut> = res.iter().collect();
    by.sort_by(|a, b| a.self_check.total_cmp(&b.self_check));
    let third = (by.len() / 3).max(1);
    println!("| self-check third | n | mean self-check | plausibility | cost/min (dsp4) | starts kept | same label |");
    println!("|---|---|---|---|---|---|---|");
    for (name, ch) in ["low", "middle", "high"].iter().zip(by.chunks(third)) {
        let n = ch.len() as f32;
        let st = |w: usize| ch.iter().map(|t| t.stab.map_or(f32::NAN, |s| if w == 0 { s[1].0 } else { s[1].1 })).sum::<f32>() / n;
        println!("| {name} | {} | {:.0}% | {:.0}% | {:.2} | {:.0}% | {:.0}% |", ch.len(), 100.0 * ch.iter().map(|t| t.self_check).sum::<f32>() / n, 100.0 * ch.iter().map(|t| t.plaus).sum::<f32>() / n, ch.iter().map(|t| t.m[1].cost).sum::<f32>() / n, 100.0 * st(0), 100.0 * st(1));
    }
    // versions of the same song
    println!("\n### Versions of one song (section starts carried through the harmony), {names}\n");
    let mut fam: BTreeMap<String, Vec<&TrackOut>> = BTreeMap::new();
    for t in &res {
        let artist: String = t.row.title.split(" — ").nth(1).unwrap_or("").to_lowercase().chars().filter(|c| c.is_alphanumeric()).take(8).collect();
        fam.entry(format!("{}|{}", base_title(&t.row.title), artist)).or_default().push(t);
    }
    let mut tot = [[0f32; 3]; 2];
    let mut pairs = 0;
    for (_, v) in fam.iter().filter(|(k, v)| v.len() >= 2 && k.len() > 4) {
        for i in 0..v.len() {
            for j in 0..v.len() {
                if i == j {
                    continue;
                }
                let mut line = format!("  {} → {}:", v[i].row.id, v[j].row.id);
                for k in 0..2 {
                    let (f, s, t) = transfer(&v[i].debug, &v[i].on[k], &v[j].debug, &v[j].on[k]);
                    tot[k][0] += f;
                    tot[k][1] += s;
                    tot[k][2] += t;
                    line += &format!(" {} {:.0}/{:.0} starts, {:.0} same label;", if k == 0 { "v3" } else { "dsp4" }, f, t, s);
                }
                pairs += 1;
                if pairs <= 16 {
                    println!("{line}");
                }
            }
        }
    }
    println!("{pairs} ordered pairs. Section starts found in the other version: {} → {}; with the same label: {} → {}", pct(tot[0][0], tot[0][2]), pct(tot[1][0], tot[1][2]), pct(tot[0][1], tot[0][2]), pct(tot[1][1], tot[1][2]));
    // timing
    let n = res.len().max(1) as f64;
    println!("\n### Timing (after decode, one core, {} tracks)\n", res.len());
    println!("v3 whole analysis {:.0} ms; dsp4 whole analysis {:.0} ms, of which the segmenter {:.1} ms and the vocal detector {:.0} ms", res.iter().map(|t| t.ms[0]).sum::<f64>() / n, res.iter().map(|t| t.ms[1]).sum::<f64>() / n, res.iter().map(|t| t.seg_ms).sum::<f64>() / n, res.iter().map(|t| t.voc_ms).sum::<f64>() / n);
}
