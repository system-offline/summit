//! [energy] The ruler: what a show does on the MAIN-shaped rig (10 pattern fixtures + 5 bars),
//! rendered at 16 samples a beat. `tests/energy.rs` holds a Low show against its High with it;
//! `examples/energy_measure` prints it for real tracks.

use crate::generate::{sample_rig, GenParams};
use crate::show::{CompiledShow, SectionKind, Show};

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Measure {
    /// Mean fixture level over the track (0..1).
    pub mean: f32,
    /// Highest rig-mean level reached, and the 95th percentile.
    pub peak: f32,
    pub p95: f32,
    /// Mean level inside drops / choruses and inside everything else (a drop still reads as a drop).
    pub drop_mean: f32,
    pub rest_mean: f32,
    /// Flashes: the rig-mean level jumping up by ≥ 0.25 within an eighth of a beat. Per minute.
    pub flashes_per_min: f32,
    /// Seconds spent strobing: beats in which the rig-mean level crosses its own mean ≥ 6 times.
    pub strobe_s: f32,
    /// Seconds the rig is white (low saturation) at a rig-mean level ≥ 0.4.
    pub white_s: f32,
    /// How fast the light travels: mean |Δ centre of light| across the pattern fixtures, rig
    /// widths per beat.
    pub travel: f32,
    /// How busy it is: mean |Δ level| per fixture per beat.
    pub activity: f32,
    /// Per section: the mean colour as a unit RGB vector (zero when dark). Theming: Low ≈ High.
    pub section_colour: Vec<[f32; 3]>,
    pub section_kinds: Vec<SectionKind>,
}

const NP: usize = 10;
const NS: usize = 5;
const SPB: usize = 16;

pub fn measure(show: &Show) -> Measure {
    let params = show.params.as_ref().and_then(|v| serde_json::from_value::<GenParams>(v.clone()).ok()).unwrap_or_default();
    let cs = CompiledShow::new(show.clone());
    let mpb = show.ms_per_beat();
    let to_beat = |t: f64| if show.timebase == crate::show::Timebase::Ms { t / mpb } else { t };
    let first = show.sections.first().map(|s| to_beat(s.start)).unwrap_or(0.0).max(0.0);
    let last = show.sections.last().map(|s| to_beat(s.end)).unwrap_or(first);
    let mut m = Measure { section_kinds: show.sections.iter().map(|s| s.kind).collect(), section_colour: vec![[0.0; 3]; show.sections.len()], ..Default::default() };
    if last <= first {
        return m;
    }
    let n = ((last - first) * SPB as f64) as usize;
    let secs_per_sample = mpb / 1000.0 / SPB as f64;
    let mut prev: Option<Vec<f32>> = None;
    let mut prev_cx: Option<f32> = None;
    let mut rig: Vec<f32> = Vec::with_capacity(n);
    let (mut sum, mut travel, mut act) = (0.0f64, 0.0f64, 0.0f64);
    let (mut dsum, mut dn, mut rsum, mut rn) = (0.0f64, 0usize, 0.0f64, 0usize);
    let mut si = 0usize;
    for k in 0..n {
        let beat = first + k as f64 / SPB as f64;
        while si + 1 < show.sections.len() && beat >= to_beat(show.sections[si].end) {
            si += 1;
        }
        let looks = sample_rig(&cs, &params, NP, NS, show.meta.beat_offset_ms + beat * mpb);
        let lv: Vec<f32> = looks.iter().map(|l| l.intensity).collect();
        let mean = lv.iter().sum::<f32>() / lv.len() as f32;
        rig.push(mean);
        sum += mean as f64;
        let peaky = matches!(show.sections.get(si).map(|s| s.kind), Some(SectionKind::Drop | SectionKind::Chorus));
        if peaky {
            dsum += mean as f64;
            dn += 1;
        } else {
            rsum += mean as f64;
            rn += 1;
        }
        // colour
        let mut rgb = [0.0f32; 3];
        for l in &looks {
            let a = crate::schemes::appearance(&l.color);
            for c in 0..3 {
                rgb[c] += a[c] * l.intensity;
            }
        }
        if let Some(sc) = m.section_colour.get_mut(si) {
            for c in 0..3 {
                sc[c] += rgb[c];
            }
        }
        let (mx, mn) = (rgb[0].max(rgb[1]).max(rgb[2]), rgb[0].min(rgb[1]).min(rgb[2]));
        if mean >= 0.4 && mx > 0.0 && mn / mx > 0.6 {
            m.white_s += secs_per_sample as f32;
        }
        // travel: the centre of light across the pattern fixtures
        let w: f32 = lv[..NP].iter().sum();
        let cx = if w > 0.05 { Some(lv[..NP].iter().enumerate().map(|(i, x)| i as f32 / (NP - 1) as f32 * x).sum::<f32>() / w) } else { None };
        if let (Some(a), Some(b)) = (prev_cx, cx) {
            travel += (a - b).abs() as f64;
        }
        prev_cx = cx;
        if let Some(p) = &prev {
            act += p.iter().zip(&lv).map(|(a, b)| (a - b).abs()).sum::<f32>() as f64 / lv.len() as f64;
        }
        prev = Some(lv);
    }
    let beats = (last - first).max(1e-9);
    let minutes = (beats * mpb / 60000.0).max(1e-9);
    m.mean = (sum / n.max(1) as f64) as f32;
    m.drop_mean = if dn > 0 { (dsum / dn as f64) as f32 } else { 0.0 };
    m.rest_mean = if rn > 0 { (rsum / rn as f64) as f32 } else { 0.0 };
    m.travel = (travel / beats) as f32;
    m.activity = (act / beats) as f32;
    let mut sorted = rig.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    m.peak = sorted.last().copied().unwrap_or(0.0);
    m.p95 = sorted.get(sorted.len() * 95 / 100).copied().unwrap_or(0.0);
    // flashes: a jump up within two samples (an eighth of a beat), counted once per rise
    let mut flashes = 0usize;
    let mut armed = true;
    for k in 2..rig.len() {
        let up = rig[k] - rig[k - 2].min(rig[k - 1]);
        if up >= 0.25 {
            if armed {
                flashes += 1;
            }
            armed = false;
        } else {
            armed = true;
        }
    }
    m.flashes_per_min = (flashes as f64 / minutes) as f32;
    // strobing beats
    for b in rig.chunks(SPB) {
        let mean = b.iter().sum::<f32>() / b.len() as f32;
        let (lo, hi) = (b.iter().copied().fold(f32::MAX, f32::min), b.iter().copied().fold(0.0, f32::max));
        if hi - lo < 0.2 {
            continue;
        }
        let crossings = b.windows(2).filter(|w| (w[0] > mean) != (w[1] > mean)).count();
        if crossings >= 6 {
            m.strobe_s += (mpb / 1000.0) as f32;
        }
    }
    for sc in m.section_colour.iter_mut() {
        let l = (sc[0] * sc[0] + sc[1] * sc[1] + sc[2] * sc[2]).sqrt();
        if l > 1e-6 {
            for c in sc.iter_mut() {
                *c /= l;
            }
        }
    }
    m
}

/// Cosine of two section colours (1 = same hue mix); None when either is dark.
pub fn colour_match(a: &[f32; 3], b: &[f32; 3]) -> Option<f32> {
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (la, lb) = ((a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt(), (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt());
    if la < 1e-6 || lb < 1e-6 {
        None
    } else {
        Some(dot / (la * lb))
    }
}
