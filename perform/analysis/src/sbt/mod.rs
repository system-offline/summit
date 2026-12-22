//! SBT, the Summit Beat Tracker's fine stage: sample-precise beats from coarse (neural) beats.
//!
//! A port of the Python prototype `perform/beatlab/algo/sbt.py` (function `analyze`), which is the
//! specification: same constants, windows, thresholds and order of operations. The coarse beats
//! and downbeats (Beat This!, ~20 ms precision) are an input.
//!
//! Pipeline:
//!   1. onsets     high-resolution transient candidates from the >1 kHz envelope
//!   2. templates  the track's own hit templates (waveform domain, then envelope domain, then a
//!                 low band for soft kicks), learned by iterative alignment; each template's onset
//!                 point by a 10 % constant-fraction crossing of the high-passed envelope
//!   3. match      normalised cross-correlation of every candidate against the templates
//!   4. fit        constant (lattice + robust line) -> piecewise constant -> dynamic (robust
//!                 Whittaker smoother); classification and error budget
//!   5. output     beats, bar positions, tempo markers, confidence, a static grid
//!
//! All times are seconds from sample 0 of the decoded audio.
//!
//! Not ported: the second, looser segmentation pass is ported but off by default as in the
//! prototype (`Params::loose`); the prototype's late octave branch (its multiplier is always 1) is
//! left out.

pub mod assemble;
pub mod coarse_fix;
pub mod downbeats;
pub mod dsp;
pub mod dynamic;
pub mod lattice;
pub mod np;
pub mod onsets;
pub mod templates;

use std::time::Instant;

use serde::Serialize;

use assemble::{Beats, ConfidenceSection, Marker};
use dsp::{boxcar, butter_sos, sosfilt, sosfiltfilt, Band};
use dynamic::DynInfo;
use lattice::{Seg, TightStats};
use np::rint;
use templates::{learn_templates, Segs, Template};

/// The prototype's tunables (`P`).
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    /// Waveform-domain high-pass (Hz).
    pub hp_w: f64,
    /// Attack band high-pass (Hz).
    pub hp_hi: f64,
    /// Attack envelope smoothing (ms).
    pub env_smooth_ms: f64,
    /// Constant fraction of the onset rule.
    pub cfd: f64,
    /// Waveform template window around the candidate (ms).
    pub w_pre_ms: f64,
    pub w_post_ms: f64,
    /// Envelope template window (ms).
    pub e_pre_ms: f64,
    pub e_post_ms: f64,
    /// Lag search (ms).
    pub lag_ms: f64,
    /// Accept thresholds.
    pub rho_w: f64,
    pub rho_e: f64,
    /// ms: sigma = sigma0 * sqrt(1 - rho^2) / rho.
    pub sigma0_w: f64,
    pub sigma0_e: f64,
    pub sigma_floor: f64,
    /// ms: a coarse (neural) beat as an observation.
    pub sigma_coarse: f64,
    /// Constant model accepted when the residual trend stays inside this (ms)...
    pub tight_trend_ms: f64,
    /// ...and the robust inlier scatter is below this (ms).
    pub tight_sigma_ms: f64,
    pub tight_inlier: f64,
    pub bpm_min: f64,
    pub bpm_max: f64,
    /// Below this attack-to-baseline ratio the >1 kHz onset is not trusted.
    pub onset_q_min: f64,
    pub sigma0_l: f64,
    pub rho_l: f64,
    /// Smoother stiffness (3rd-difference penalty) of the dynamic pulse.
    pub lam_dyn: f64,
    /// Second pass (looser constant-tempo runs of all onsets).
    pub loose: bool,
    /// Causal attack-band filters (no pre-ringing before the hit).
    pub causal: bool,
    /// Candidates below this share (-30 dB) of the 99th-percentile attack level and below
    /// `cand_floor_med` times the median level are dropped (the ripple of sustained tones).
    pub cand_floor: f64,
    pub cand_floor_med: f64,
    /// A template with at least `metr_min_n` matches whose beat positions concentrate less than
    /// this at every subdivision is a texture, not a drum.
    pub metr_r: f64,
    pub metr_min_n: usize,
    /// Low-band attacks this many times stronger on the half-beats than on the beats (in 90 % of
    /// the 32-beat windows): the beats move onto them.
    pub kick_phase_ratio: f64,
    /// Seconds: a lattice beat this little before 0 is kept, at 0.
    pub start_slack: f64,
    /// Dynamic grid: coarse beats this regular across a hitless gap shape the bridge.
    pub bridge_reg_tol: f64,
    /// Halving: a run of coarse beats leaves the track's parity when its four-band contrast for
    /// the other one exceeds this.
    pub halve_run_contrast: f64,
    /// Fused bar phase ([`downbeats::fuse`]: neural downbeats + audio evidence + continuity)
    /// instead of the prototype's neural-only vote. `None` = the entry point's default: off in
    /// [`analyze`] (the prototype, bit for bit), on in [`analyze_with_coarse_raw`]. Only bar
    /// positions depend on it, never beat times.
    pub fuse_downbeats: Option<bool>,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            hp_w: 150.0,
            hp_hi: 1000.0,
            env_smooth_ms: 0.25,
            cfd: 0.10,
            w_pre_ms: 3.0,
            w_post_ms: 25.0,
            e_pre_ms: 4.0,
            e_post_ms: 12.0,
            lag_ms: 4.0,
            rho_w: 0.60,
            rho_e: 0.60,
            sigma0_w: 0.10,
            sigma0_e: 0.50,
            sigma_floor: 0.02,
            sigma_coarse: 20.0,
            tight_trend_ms: 0.6,
            tight_sigma_ms: 0.6,
            tight_inlier: 0.70,
            bpm_min: 70.0,
            bpm_max: 180.0,
            onset_q_min: 20.0,
            sigma0_l: 0.5,
            rho_l: 0.75,
            lam_dyn: 30.0,
            loose: false,
            causal: true,
            cand_floor: 0.0316,
            cand_floor_med: 4.0,
            metr_r: 0.2,
            metr_min_n: 64,
            kick_phase_ratio: 4.0,
            start_slack: 1e-3,
            bridge_reg_tol: 0.12,
            halve_run_contrast: 0.6,
            fuse_downbeats: None,
        }
    }
}

/// Coarse beats and downbeats (seconds), e.g. from Beat This!.
#[derive(Clone, Debug, Default)]
pub struct Coarse {
    pub beats: Vec<f64>,
    pub downbeats: Vec<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TemplateInfo {
    /// "w" waveform, "e" envelope, "l" low band.
    pub domain: &'static str,
    pub n: usize,
    pub rho: f64,
    pub onset_q: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct SegmentInfo {
    pub t0: f64,
    pub t1: f64,
    pub bpm: f64,
    pub sigma_ms: f64,
    pub loose: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct StaticGrid {
    pub bpm: f64,
    pub anchor: f64,
    pub beats: Vec<f64>,
}

/// Seconds per stage.
#[derive(Clone, Debug, Default, Serialize)]
pub struct StageTimings {
    pub octave: f64,
    pub filters: f64,
    pub candidates: f64,
    pub templates_w: f64,
    pub templates_e: f64,
    #[serde(rename = "match")]
    pub match_: f64,
    pub lowband: f64,
    pub fit_const: f64,
    pub fit_dyn: f64,
    pub assemble: f64,
    pub total: f64,
}

/// The coarse stage as the fine stage needs it: beats and downbeats from decoded audio, e.g. the
/// neural tracker (Beat This!). This crate has no model of its own; the app passes an
/// implementation (see `core_adapter::register_all_with_coarse`).
pub trait CoarseTracker: Send + Sync {
    /// `mono` is (L+R)/2 at the file's own rate `sample_rate`. Beats and downbeats in seconds from
    /// sample 0, as the tracker gives them (no conditioning). May be called from several worker
    /// threads at once.
    fn track(&self, mono: &[f32], sample_rate: u32) -> Result<Coarse, String>;

    /// [`CoarseTracker::track`] that gives up (with any error) soon after `cancelled` turns true. The neural
    /// tracker takes seconds a track on several threads: without this it ran on into a deck's playback.
    fn track_until(&self, mono: &[f32], sample_rate: u32, cancelled: &dyn Fn() -> bool) -> Result<Coarse, String> {
        let _ = cancelled;
        self.track(mono, sample_rate)
    }
}

/// What the prototype's result dict carries (same JSON field names).
#[derive(Clone, Debug, Default, Serialize)]
pub struct SbtResult {
    pub sr: u32,
    pub duration: f64,
    pub coarse_beats: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coarse_octave: Option<f64>,
    /// The coarse beats were moved half a beat onto the kick ([`kick_phase`]).
    pub kick_phase_shift: bool,
    /// Templates dropped as textures ([`metrical_templates`]).
    #[serde(skip_serializing_if = "is_zero")]
    pub texture_templates: usize,
    /// "machine_tight" | "live_drifting" | "unsure"
    pub klass: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub templates: Vec<TemplateInfo>,
    pub n_candidates: usize,
    pub n_hits: usize,
    pub n_hits_w: usize,
    pub n_hits_l: usize,
    pub n_hits_cfd: usize,
    /// The whole-track constant fit's tightness numbers (None when there was no fit).
    pub constant_fit: Option<TightStats>,
    pub n_loose_segments: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dynamic: Option<DynInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coarse_unstable: Option<f64>,
    pub tight_coverage: f64,
    pub octave_mult: f64,
    pub segments: Vec<SegmentInfo>,
    pub bpm: f64,
    pub beats_per_bar: i64,
    pub beats: Vec<f64>,
    pub beat_in_bar: Vec<i64>,
    pub downbeats: Vec<f64>,
    pub beat_sd_ms: Vec<f64>,
    pub err_ms_p99: Option<f64>,
    pub beat_onsets: Vec<Option<f64>>,
    pub beat_conf: Vec<f64>,
    pub pulse: Vec<f64>,
    pub confidence_sections: Vec<ConfidenceSection>,
    #[serde(rename = "static")]
    pub static_grid: StaticGrid,
    pub markers: Vec<Marker>,
    pub timings: StageTimings,
    /// Why the bar phase is what it is (with [`Params::fuse_downbeats`] only; not in the
    /// prototype's result).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bar_phase: Option<downbeats::FuseInfo>,
    /// What the coarse conditioning did ([`analyze_with_coarse_raw`] only; not in the prototype's
    /// result).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coarse_fix: Option<coarse_fix::CoarseFixInfo>,
}

fn lap(t: &mut Instant) -> f64 {
    let d = t.elapsed().as_secs_f64();
    *t = Instant::now();
    d
}

fn to_f32(v: Vec<f64>) -> Vec<f32> {
    v.into_iter().map(|x| x as f32).collect()
}

fn is_zero(v: &usize) -> bool {
    *v == 0
}

/// The subdivisions of the beat a template's matches may concentrate at.
const METR_H: [f64; 6] = [1.0, 2.0, 3.0, 4.0, 6.0, 8.0];

/// A drum template's matches sit on the metrical grid: at some subdivision of the coarse beat,
/// their positions concentrate. A template whose matches are spread evenly over the beat is not
/// a drum - it is a texture (the beating of a sustained chord that leaks into the attack band
/// makes "onsets" at every phase, and they all look alike). Such templates are dropped.
fn metrical_templates(s: &Segs, tmpls: Vec<Template>, pos: &[f64], rho_min: f64, prm: &Params, dropped: &mut usize) -> Vec<Template> {
    let mut keep = Vec::with_capacity(tmpls.len());
    for tp in tmpls {
        let m = s.ncc(&tp.tmpl, None);
        let ph: Vec<f64> = (0..s.rows()).filter(|&i| m.rho[i] >= rho_min).map(|i| pos[i]).collect();
        let n = ph.len();
        let mut r = 1.0f64;
        if n > 0 {
            r = f64::NEG_INFINITY;
            for h in METR_H {
                let c: Vec<f64> = ph.iter().map(|&p| (2.0 * std::f64::consts::PI * h * p).cos()).collect();
                let q: Vec<f64> = ph.iter().map(|&p| (2.0 * std::f64::consts::PI * h * p).sin()).collect();
                r = r.max(np::sum(&c).hypot(np::sum(&q)) / n as f64);
            }
        }
        if n >= prm.metr_min_n && r < prm.metr_r {
            *dropped += 1;
            continue;
        }
        keep.push(tp);
    }
    keep
}

/// The coarse tracker on the off-beat of a four-on-the-floor kick (it followed the off-beat hat):
/// when the low band's attacks sit on the half-beats, overwhelmingly and along the whole track,
/// the beats move half a beat onto them. Deliberately far from the ambiguous cases - a syncopated
/// bass or a kick on the "and" gives ratios of 1 to 3 - so those are left alone. Returns the
/// beats and whether they were moved.
pub fn kick_phase(x: &[f32], sample_rate: u32, cb: Vec<f64>, prm: &Params) -> (Vec<f64>, bool) {
    let (env, srl) = coarse_fix::env_lo(x, sample_rate);
    let half = coarse_fix::shift_half(&cb);
    let (on, off) = (coarse_fix::rise(&env, srl, &cb), coarse_fix::rise(&env, srl, &half));
    const W: usize = 32;
    let (mut n_w, mut wins) = (0usize, 0usize);
    let mut a_ = 0;
    while a_ + W / 2 < cb.len() {
        let z_ = (a_ + W).min(cb.len());
        n_w += 1;
        if np::sum(&off[a_..z_]) > prm.kick_phase_ratio * np::sum(&on[a_..z_]) {
            wins += 1;
        }
        a_ += W;
    }
    if n_w >= 2 && wins as f64 >= 0.9 * n_w as f64 && np::sum(&off) > prm.kick_phase_ratio * np::sum(&on) {
        return (half, true);
    }
    (cb, false)
}

/// Best template per row: (rho, fractional lag, class or -1).
fn classify(s: &Segs, tmpls: &[Template]) -> (Vec<f64>, Vec<f64>, Vec<i64>) {
    let n = s.rows();
    let (mut rho, mut lag, mut cls) = (vec![0.0; n], vec![0.0; n], vec![-1i64; n]);
    for (ci, tp) in tmpls.iter().enumerate() {
        let m = s.ncc(&tp.tmpl, None);
        for i in 0..n {
            if m.rho[i] > rho[i] {
                rho[i] = m.rho[i];
                lag[i] = m.lagf[i];
                cls[i] = ci as i64;
            }
        }
    }
    (rho, lag, cls)
}

/// The members with the highest rho first, at most 300.
fn top_members(mem: Vec<usize>, rho: &[f64]) -> Vec<usize> {
    let r: Vec<f64> = mem.iter().map(|&i| rho[i]).collect();
    np::argsort_desc(&r).iter().take(300).map(|&k| mem[k]).collect()
}

fn energy_norm(xw: &[f32], a: i64, z: i64) -> f64 {
    let n = xw.len() as i64;
    let sq: Vec<f64> = xw[a.clamp(0, n) as usize..z.clamp(0, n) as usize].iter().map(|&v| (v as f64) * (v as f64)).collect();
    np::sum(&sq).sqrt() + 1e-12
}

fn steepest_rise(env: &[f64], ms: f64, pre: usize) -> i64 {
    let e32: Vec<f32> = env.iter().map(|&v| v as f32).collect();
    let sm = boxcar(&e32, (0.5 * ms) as usize | 1);
    let d: Vec<f64> = sm.windows(2).map(|p| p[1] as f64 - p[0] as f64).collect();
    let lo = pre - (4.0 * ms) as usize;
    let hi = (pre + (6.0 * ms) as usize).min(d.len());
    (lo + np::argmax(&d[lo.min(hi)..hi])) as i64
}

/// The whole pipeline from the neural tracker's beats as they are: coarse conditioning
/// ([`coarse_fix::condition`]), then the fine stage ([`analyze`]). `mono` is (L+R)/2 at the file's
/// own rate.
pub fn analyze_with_coarse_raw(mono: &[f32], sample_rate: u32, raw: &Coarse, prm: &Params) -> SbtResult {
    let (coarse, info) = coarse_fix::condition(mono, sample_rate, raw);
    let prm = Params { fuse_downbeats: Some(prm.fuse_downbeats.unwrap_or(true)), ..prm.clone() };
    let mut res = analyze(mono, sample_rate, &coarse, &prm);
    res.coarse_fix = Some(info);
    res
}

/// Sample-precise beats from decoded audio and coarse beats. `mono` is (L+R)/2 at the file's own
/// rate.
pub fn analyze(mono: &[f32], sample_rate: u32, coarse: &Coarse, prm: &Params) -> SbtResult {
    let t_all = Instant::now();
    let mut t0 = Instant::now();
    let x = mono;
    let sr = sample_rate as f64;
    let dur = x.len() as f64 / sr;
    let ms = sr / 1000.0;
    let mut res = SbtResult { sr: sample_rate, duration: dur, coarse_beats: coarse.beats.len(), octave_mult: 1.0, beats_per_bar: 4, ..Default::default() };
    let mut cb = coarse.beats.clone();
    let cdb = &coarse.downbeats;
    let too_short = sample_rate < 8000 || dur < 1.0;
    if cb.len() >= 8 && !too_short {
        let m0 = assemble::octave_choice(60.0 / lattice::robust_period(&cb), prm);
        res.coarse_octave = Some(m0);
        if m0 == 2.0 {
            let mut nb = Vec::with_capacity(2 * cb.len() - 1);
            for i in 0..cb.len() {
                nb.push(cb[i]);
                if i + 1 < cb.len() {
                    nb.push(0.5 * (cb[i] + cb[i + 1]));
                }
            }
            cb = nb;
        } else if m0 == 0.5 {
            // keep the half that carries the attacks (one parity for the track)
            cb = assemble::halve_beats(x, sr, &cb, cdb, prm);
        }
    }
    if cb.len() >= 8 && !too_short {
        let (b, moved) = kick_phase(x, sample_rate, cb, prm);
        cb = b;
        res.kick_phase_shift = moved;
    }
    if cb.len() < 8 || too_short {
        res.klass = "unsure".into();
        res.reason = Some(if too_short { "audio too short" } else { "too few coarse beats" }.into());
        res.timings.total = t_all.elapsed().as_secs_f64();
        return res;
    }
    res.timings.octave = lap(&mut t0);

    // --- signals
    let sos_w = butter_sos(2, Band::High(prm.hp_w), sr);
    let sos_b = butter_sos(2, Band::High(30.0), sr);
    let sos_h = butter_sos(4, Band::High(prm.hp_hi), sr);
    let nsm = (rint(prm.env_smooth_ms * ms) as usize) | 1;
    let (xw, xb, hi, envh): (Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>) = if prm.causal {
        // causal attack band: nothing before the hit leaks back in time (no pre-ringing), so the
        // envelope leaves its baseline exactly at the physical start of the transient
        let (xw, xb, hi) = dsp::filter_bank(x, &sos_w, &sos_b, &sos_h);
        let envh = dsp::boxcar_abs_delayed(&hi, nsm, nsm / 2);
        (xw, xb, hi, envh)
    } else {
        let hi = to_f32(sosfiltfilt(&sos_h, x));
        let e = dsp::boxcar_abs_delayed(&hi, nsm, 0);
        (to_f32(sosfiltfilt(&sos_w, x)), to_f32(sosfilt(&sos_b, x)), hi, e)
    };
    res.timings.filters = lap(&mut t0);

    let (cands, strength) = onsets::find_candidates(&envh, sr, prm);
    if cands.len() < 8 {
        res.reason = Some("no transients".into());
    }
    let n = cands.len();
    // coarse beat position of each candidate (linear extrapolation outside)
    let kk: Vec<f64> = (0..cb.len()).map(|i| i as f64).collect();
    let (ibi0, ibi1) = (cb[1] - cb[0], cb[cb.len() - 1] - cb[cb.len() - 2]);
    let cb_last = cb[cb.len() - 1];
    let pos: Vec<f64> = cands
        .iter()
        .map(|&c| {
            let tsec = c as f64 / sr;
            if tsec > cb_last {
                kk[kk.len() - 1] + (tsec - cb_last) / ibi1
            } else if tsec < cb[0] {
                (tsec - cb[0]) / ibi0
            } else {
                np::interp(tsec, &cb, &kk)
            }
        })
        .collect();
    let onbeat: Vec<usize> = (0..n).filter(|&i| (pos[i] - rint(pos[i])).abs() < 0.12).collect();
    res.timings.candidates = lap(&mut t0);

    // --- templates: waveform domain, then envelope domain for what it does not explain
    let lag = rint(prm.lag_ms * ms) as usize;
    let sw = Segs::new(&xw, &cands, (prm.w_pre_ms * ms) as usize, (prm.w_post_ms * ms) as usize, lag, false);
    let min_mem = 8.max((0.04 * onbeat.len() as f64) as usize);
    let tw = learn_templates(&sw, &onbeat, &strength, 3, prm.rho_w, min_mem);
    let tw = metrical_templates(&sw, tw, &pos, prm.rho_w, prm, &mut res.texture_templates);
    let (best_rho, best_lag, best_cls) = classify(&sw, &tw);
    let w_ok: Vec<bool> = best_rho.iter().map(|&r| r >= prm.rho_w).collect();
    res.timings.templates_w = lap(&mut t0);

    let sqrt_env: Vec<f32> = envh.iter().map(|v| v.sqrt()).collect();
    let se = Segs::new(&sqrt_env, &cands, (prm.e_pre_ms * ms) as usize, (prm.e_post_ms * ms) as usize, lag, true);
    drop(sqrt_env);
    let pool_e: Vec<usize> = onbeat.iter().cloned().filter(|&i| !w_ok[i]).collect();
    let te = if pool_e.len() >= 8 { learn_templates(&se, &pool_e, &strength, 2, prm.rho_e, min_mem) } else { vec![] };
    let te = metrical_templates(&se, te, &pos, prm.rho_e, prm, &mut res.texture_templates);
    let (e_rho, e_lag, e_cls) = classify(&se, &te);
    res.timings.templates_e = lap(&mut t0);

    // --- onset point of each template (the onset rule on the template)
    let (pre, post) = ((12.0 * ms) as usize, (10.0 * ms) as usize);
    let wl = pre + post;
    // Average the high-passed waveform of the members at their lags; CFD on its envelope.
    let template_onset_w = |ci: usize| -> (f64, f64) {
        let mem = top_members((0..n).filter(|&i| best_cls[i] == ci as i64 && w_ok[i]).collect(), &best_rho);
        let centre = |i: usize| sw.start[i] + rint(best_lag[i]) as i64 + sw.pre as i64; // sample of the template's nominal centre
        let mut acc = vec![0f64; wl];
        let mut cnt = 0usize;
        for &i in &mem {
            let st = centre(i);
            let a = st - pre as i64;
            if a < 0 || a as usize + wl > hi.len() {
                continue;
            }
            let nrm = energy_norm(&xw, st - sw.pre as i64, st + sw.post as i64);
            for (o, &v) in acc.iter_mut().zip(&hi[a as usize..a as usize + wl]) {
                *o += v as f64 / nrm;
            }
            cnt += 1;
        }
        if cnt == 0 {
            return (0.0, 0.0);
        }
        let abs: Vec<f32> = acc.iter().map(|v| (v / cnt as f64).abs() as f32).collect();
        let mut env: Vec<f64> = boxcar(&abs, nsm).iter().map(|&v| v as f64).collect();
        if prm.causal {
            let h = nsm / 2;
            env.rotate_right(h);
            env[..h].fill(0.0);
        }
        let ig = steepest_rise(&env, ms, pre);
        let (on, qual) = onsets::cfd_onset(&env, sr, ig, prm.cfd);
        if qual < prm.onset_q_min {
            // no usable click above 1 kHz (soft kick, bass note): the foot of the averaged
            // broadband waveform itself
            let mut accx = vec![0f64; wl];
            let mut c2 = 0usize;
            for &i in &mem {
                let st = centre(i);
                let a = st - pre as i64;
                if a < 0 || a as usize + wl > x.len() {
                    continue;
                }
                let nrm = energy_norm(&xw, st - sw.pre as i64, st + sw.post as i64);
                for (o, &v) in accx.iter_mut().zip(&xb[a as usize..a as usize + wl]) {
                    *o += v as f64 / nrm;
                }
                c2 += 1;
            }
            let d = c2.max(1) as f64;
            for v in accx.iter_mut() {
                *v /= d;
            }
            if let Some(fo) = onsets::foot_onset(&accx, sr, pre as i64 - (4.0 * ms) as i64) {
                return (fo - pre as f64, -1.0);
            }
        }
        (on - pre as f64, qual) // offset (samples) from the template's nominal centre
    };
    let template_onset_e = |ci: usize| -> (f64, f64) {
        let mem = top_members((0..n).filter(|&i| e_cls[i] == ci as i64 && e_rho[i] >= prm.rho_e && !w_ok[i]).collect(), &e_rho);
        let mut acc = vec![0f64; wl];
        let mut cnt = 0usize;
        for &i in &mem {
            let st = se.start[i] + rint(e_lag[i]) as i64 + se.pre as i64;
            let a = st - pre as i64;
            if a < 0 || a as usize + wl > envh.len() {
                continue;
            }
            let wv = &envh[a as usize..a as usize + wl];
            let mx = wv.iter().cloned().fold(f32::NEG_INFINITY, f32::max) as f64 + 1e-12;
            for (o, &v) in acc.iter_mut().zip(wv) {
                *o += v as f64 / mx;
            }
            cnt += 1;
        }
        if cnt == 0 {
            return (0.0, 0.0);
        }
        let env: Vec<f64> = acc.iter().map(|v| v / cnt as f64).collect();
        let ig = steepest_rise(&env, ms, pre);
        let (on, qual) = onsets::cfd_onset(&env, sr, ig, prm.cfd);
        (on - pre as f64, qual)
    };
    let off_w: Vec<(f64, f64)> = (0..tw.len()).map(template_onset_w).collect();
    let off_e: Vec<(f64, f64)> = (0..te.len()).map(template_onset_e).collect();

    // --- hits: (tau, sigma, domain)
    let mut tau = vec![f64::NAN; n];
    let mut sig = vec![f64::INFINITY; n];
    let mut dom = vec![0u8; n]; // 1 = w, 2 = e
    for i in 0..n {
        if w_ok[i] {
            let (o, qual) = off_w[best_cls[i] as usize];
            tau[i] = (sw.start[i] as f64 + best_lag[i] + sw.pre as f64 + o) / sr;
            let r = best_rho[i].min(0.9999);
            sig[i] = (prm.sigma0_w * (1.0 - r * r).sqrt() / r).max(prm.sigma_floor);
            dom[i] = 1;
            if 0.0 <= qual && qual < prm.onset_q_min {
                sig[i] = sig[i].max(5.0); // the template's onset point is not trustworthy (no clean attack)
            }
        } else if e_cls[i] >= 0 && e_rho[i] >= prm.rho_e {
            let (o, _) = off_e[e_cls[i] as usize];
            tau[i] = (se.start[i] as f64 + e_lag[i] + se.pre as f64 + o) / sr;
            let r = e_rho[i].min(0.9999);
            sig[i] = (prm.sigma0_e * (1.0 - r * r).sqrt() / r).max(0.1);
            dom[i] = 2;
        }
    }
    let hit: Vec<bool> = tau.iter().map(|t| t.is_finite()).collect();
    drop(se);
    res.timings.match_ = lap(&mut t0);

    // --- low-band domain: beats that no click/envelope template explains (soft kicks, 808s)
    let mut tl_info = Vec::new();
    let mut covered_beats = vec![false; cb.len()];
    for i in (0..n).filter(|&i| hit[i]) {
        let kb = rint(pos[i]);
        if (pos[i] - kb).abs() < 0.12 && kb >= 0.0 && (kb as usize) < cb.len() {
            covered_beats[kb as usize] = true;
        }
    }
    let (mut lt_tau, mut lt_sig, mut lt_pos) = (Vec::new(), Vec::new(), Vec::new());
    let uncovered: Vec<usize> = (0..cb.len()).filter(|&k| !covered_beats[k]).collect();
    if uncovered.len() as f64 / cb.len() as f64 > 0.25 {
        let sos_l = butter_sos(2, Band::Pass(30.0, 300.0), sr);
        let dec = ((sr / 11000.0).floor() as usize).max(1);
        let xl: Vec<f32> = sosfiltfilt(&sos_l, x).iter().step_by(dec).map(|&v| v as f32).collect();
        let srl = sr / dec as f64;
        let msl = srl / 1000.0;
        let abs: Vec<f32> = xl.iter().map(|v| v.abs()).collect();
        let envl = boxcar(&abs, (8.0 * msl) as usize | 1);
        // the steepest rise of the low-band envelope near each uncovered beat
        let mut d = vec![0f32; envl.len()];
        for i in 1..envl.len() {
            d[i] = envl[i] - envl[i - 1];
        }
        let d = boxcar(&d, (4.0 * msl) as usize | 1);
        let (mut lc_i, mut lc_s, mut lc_k) = (Vec::new(), Vec::new(), Vec::new());
        let w60 = (60.0 * msl) as i64;
        for &k in &uncovered {
            let c0 = (cb[k] * srl) as i64;
            let a_ = (c0 - w60).max(0);
            let z_ = (d.len() as i64).min(c0 + w60);
            if z_ - a_ < 8 {
                continue;
            }
            let j = a_ as usize + np::argmax_f32(&d[a_ as usize..z_ as usize]);
            if d[j] > 0.0 {
                // the rise is steepest a few ms into the attack: centre the window a little earlier
                lc_i.push(j as i64 - (6.0 * msl) as i64);
                lc_s.push(d[j] as f64);
                lc_k.push(k);
            }
        }
        if lc_i.len() >= 12 {
            let m = lc_i.len();
            let sl = Segs::new(&xl, &lc_i, (8.0 * msl) as usize, (60.0 * msl) as usize, (15.0 * msl) as usize, false);
            let all: Vec<usize> = (0..m).collect();
            let tl = learn_templates(&sl, &all, &lc_s, 2, prm.rho_l, 8.max((0.15 * m as f64) as usize));
            let (l_rho, l_lag, l_cls) = classify(&sl, &tl);
            let (pre, post) = ((25.0 * ms) as usize, (30.0 * ms) as usize);
            let wl = pre + post;
            let mut offs: Vec<Option<f64>> = Vec::new();
            for (ci, tp) in tl.iter().enumerate() {
                let mem = top_members((0..m).filter(|&i| l_cls[i] == ci as i64 && l_rho[i] >= prm.rho_l).collect(), &l_rho);
                let mut acc = vec![0f64; wl];
                let mut cnt = 0usize;
                for &i in &mem {
                    let st = rint((sl.start[i] as f64 + l_lag[i] + sl.pre as f64) * dec as f64) as i64;
                    let a_ = st - pre as i64;
                    if a_ < 0 || a_ as usize + wl > xb.len() {
                        continue;
                    }
                    let wv = &xb[a_ as usize..a_ as usize + wl];
                    let sq: Vec<f64> = wv.iter().map(|&v| (v as f64) * (v as f64)).collect();
                    let nrm = np::sum(&sq).sqrt() + 1e-12;
                    for (o, &v) in acc.iter_mut().zip(wv) {
                        *o += v as f64 / nrm;
                    }
                    cnt += 1;
                }
                let fo = if cnt > 0 {
                    let avg: Vec<f64> = acc.iter().map(|v| v / cnt as f64).collect();
                    onsets::foot_onset(&avg, sr, pre as i64 - (18.0 * ms) as i64)
                } else {
                    None
                };
                offs.push(fo.map(|f| (f - pre as f64) / dec as f64));
                tl_info.push(TemplateInfo { domain: "l", n: mem.len(), rho: np::round_to(tp.rho_med, 3), onset_q: if fo.is_some() { -1.0 } else { 0.0 } });
            }
            for i in 0..m {
                if l_cls[i] >= 0 && l_rho[i] >= prm.rho_l {
                    if let Some(off) = offs[l_cls[i] as usize] {
                        lt_tau.push((sl.start[i] as f64 + l_lag[i] + sl.pre as f64 + off) / srl);
                        let r = l_rho[i].min(0.9999);
                        lt_sig.push((prm.sigma0_l * (1.0 - r * r).sqrt() / r).max(0.1));
                        lt_pos.push(lc_k[i] as f64);
                    }
                }
            }
        }
    }
    res.timings.lowband = lap(&mut t0);
    for (i, t) in tw.iter().enumerate() {
        res.templates.push(TemplateInfo { domain: "w", n: t.n, rho: np::round_to(t.rho_med, 3), onset_q: np::round_to(off_w[i].1, 1) });
    }
    for (i, t) in te.iter().enumerate() {
        res.templates.push(TemplateInfo { domain: "e", n: t.n, rho: np::round_to(t.rho_med, 3), onset_q: np::round_to(off_e[i].1, 1) });
    }
    res.templates.extend(tl_info);
    res.n_candidates = n;
    res.n_hits = hit.iter().filter(|&&h| h).count();
    res.n_hits_w = dom.iter().filter(|&&d| d == 1).count();
    res.n_hits_l = lt_tau.len();

    let p0 = lattice::robust_period(&cb);
    let sort3 = |t: Vec<f64>, s: Vec<f64>, p: Vec<f64>| -> (Vec<f64>, Vec<f64>, Vec<f64>) {
        let o = np::argsort(&t);
        (o.iter().map(|&i| t[i]).collect(), o.iter().map(|&i| s[i]).collect(), o.iter().map(|&i| p[i]).collect())
    };
    let mut ht: Vec<f64> = (0..n).filter(|&i| hit[i]).map(|i| tau[i]).collect();
    let mut hs: Vec<f64> = (0..n).filter(|&i| hit[i]).map(|i| sig[i]).collect();
    let mut hpos: Vec<f64> = (0..n).filter(|&i| hit[i]).map(|i| pos[i]).collect();
    ht.extend(&lt_tau);
    hs.extend(&lt_sig);
    hpos.extend(&lt_pos);
    let (ht, hs, hpos) = sort3(ht, hs, hpos);
    // third tier: every other transient by the per-hit onset rule (weaker, but it is evidence)
    let (mut at, mut asg, mut apos) = (ht.clone(), hs.clone(), hpos);
    for i in (0..n).filter(|&i| !hit[i]) {
        let (on_s, q) = onsets::cfd_onset_f32_seconds(&envh, sample_rate, cands[i], prm.cfd);
        if q >= 4.0 {
            at.push(on_s);
            asg.push(if q >= 20.0 { 0.6 } else { 1.2 });
            apos.push(pos[i]);
            res.n_hits_cfd += 1;
        }
    }
    let (at, asg, apos) = sort3(at, asg, apos);

    // ---------------- model 1: one constant tempo; model 2: tight constant segments
    let fit = if ht.len() >= 16 { lattice::fit_constant(&ht, &hs, p0, 0.025, prm) } else { None };
    let (tight, st) = lattice::is_tight(fit.as_ref(), &ht, &hs, false, prm);
    res.constant_fit = st;
    let mut segs: Vec<Seg> = if tight {
        vec![Seg::new(fit.unwrap(), 0, ht.len())]
    } else if ht.len() >= 24 {
        lattice::refine_boundaries(lattice::merge_segments(lattice::grow_segments(&ht, &hs, &cb, 24, false, prm), &ht, &hs, false, prm), &ht)
    } else {
        vec![]
    };
    res.timings.fit_const = lap(&mut t0);
    let mut ct: Vec<f64> = cands.iter().map(|&c| c as f64 / sr).collect();
    ct.sort_by(|a, b| a.total_cmp(b));
    for s in segs.iter_mut() {
        s.h0 = ht[s.i0];
        s.h1 = ht[s.i1 - 1];
        s.loose = false;
    }
    // pass 2: in what the template hits left open, constant-tempo runs of ALL onsets (looser test)
    if !tight && prm.loose {
        let mut edges = vec![f64::NEG_INFINITY];
        for s in &segs {
            edges.push(s.h0);
            edges.push(s.h1);
        }
        edges.push(f64::INFINITY);
        let mut extra = Vec::new();
        for e in edges.chunks(2) {
            let idx: Vec<usize> = (0..at.len()).filter(|&i| at[i] > e[0] + 0.05 && at[i] < e[1] - 0.05).collect();
            if idx.len() < 32 {
                continue;
            }
            let tg: Vec<f64> = idx.iter().map(|&i| at[i]).collect();
            let sg2: Vec<f64> = idx.iter().map(|&i| asg[i]).collect();
            for mut g in lattice::refine_boundaries(lattice::merge_segments(lattice::grow_segments(&tg, &sg2, &cb, 32, true, prm), &tg, &sg2, true, prm), &tg) {
                g.h0 = tg[g.i0];
                g.h1 = tg[g.i1 - 1];
                g.loose = true;
                extra.push(g);
            }
        }
        segs.extend(extra);
        segs.sort_by(|a, b| a.h0.total_cmp(&b.h0));
    }
    res.n_loose_segments = segs.iter().filter(|s| s.loose).count();
    for s in segs.iter_mut() {
        let pb = s.fit.p;
        s.r0 = s.h0 - 0.25 * pb;
        s.r1 = s.h1 + 0.25 * pb;
        if s.loose {
            lattice::segment_lattice(s, &cb, &at, &asg, prm);
        } else {
            lattice::segment_lattice(s, &cb, &ht, &hs, prm);
        }
    }
    if tight {
        segs[0].r0 = f64::NEG_INFINITY;
        segs[0].r1 = f64::INFINITY;
    }
    lattice::bridge_gaps(&mut segs, &ct);
    let in_seg = |segs: &[Seg], t: f64| segs.iter().any(|s| s.r0 <= t && t < s.r1);
    let covered = if at.is_empty() { 0.0 } else { at.iter().filter(|&&t| in_seg(&segs, t)).count() as f64 / at.len() as f64 };
    let whole = !segs.is_empty() && covered >= 0.97 && segs.len() <= 12;
    if whole {
        let last = segs.len() - 1;
        segs[0].r0 = f64::NEG_INFINITY;
        segs[last].r1 = f64::INFINITY;
        for j in 0..last {
            if segs[j].r1 < segs[j + 1].r0 {
                segs[j].r1 = segs[j + 1].r0;
            }
        }
    }
    lattice::snap_junctions(&mut segs);
    let mut b = Beats::default();
    for (j, s) in segs.iter().enumerate() {
        let (bt, bsd) = lattice::segment_beats(s, dur, prm);
        for (t, sd) in bt.into_iter().zip(bsd) {
            b.push(t, sd, j as i64, f64::NAN, 1.0, t);
        }
    }
    if !whole {
        let d = dynamic::beats_dynamic(&cb, &at, &asg, &apos, dur, prm);
        for i in 0..d.beats.len() {
            if !in_seg(&segs, d.beats[i]) {
                b.push(d.beats[i], d.sd[i], -1, d.onsets[i], d.conf[i], d.pulse[i]);
            }
        }
        res.dynamic = Some(d.info);
    }
    let b = b.sorted().junction_cleanup().regularity_repair();
    let nb = b.t.len();
    res.klass = if whole {
        "machine_tight".into()
    } else {
        let cu = assemble::coarse_unstable(&cb);
        res.coarse_unstable = Some(cu);
        let share = b.conf.iter().filter(|&&c| c >= 0.9).count() as f64 / nb as f64;
        if share < 0.35 || cu > 0.10 { "unsure" } else { "live_drifting" }.into()
    };
    res.tight_coverage = covered;
    res.timings.fit_dyn = lap(&mut t0);

    // ---------------- bar position from coarse downbeats
    let (bpb, phase) = assemble::bar_phase(&b.t, &cb, cdb);
    let in_bar: Vec<i64> = (0..nb as i64).map(|i| np::pymod(i - phase, bpb) + 1).collect();
    let mut in_bar = assemble::bar_phase_runs(&b.t, &in_bar, &b.src, cdb, bpb);
    if prm.fuse_downbeats == Some(true) && nb >= 8 {
        let ev = downbeats::evidence(x, sample_rate, &b.t, cdb);
        let (fused, info) = downbeats::fuse(&ev, &b.t, &b.src, bpb as usize);
        in_bar = fused;
        res.bar_phase = Some(info);
    }
    res.segments = segs
        .iter()
        .map(|s| SegmentInfo { t0: s.r0.max(0.0), t1: s.r1.min(dur), bpm: 60.0 / s.p_beat, sigma_ms: s.fit.s, loose: s.loose })
        .collect();
    let ibi: Vec<f64> = b.t.windows(2).map(|p| p[1] - p[0]).collect();
    let bpm_med = 60.0 / np::median(&ibi);
    res.bpm = if whole && segs.len() == 1 { 60.0 / segs[0].p_beat } else { bpm_med };
    res.beats_per_bar = bpb;
    res.downbeats = (0..nb).filter(|&i| in_bar[i] == 1).map(|i| b.t[i]).collect();
    res.err_ms_p99 = if nb > 0 { Some(np::percentile(&b.sd, 99.0) * 2.58) } else { None };
    res.beat_onsets = b.onset.iter().map(|&v| if v.is_finite() { Some(v) } else { None }).collect();
    res.confidence_sections = assemble::confidence_sections(&b.t, &b.src, &b.conf);
    let (sbpm, sanchor, sbeats) = dynamic::static_grid(&b.t, &b.conf, &b.src, &segs, dur, prm);
    res.static_grid = StaticGrid { bpm: sbpm, anchor: sanchor, beats: sbeats };
    res.markers = assemble::markers_from(&b.t, &in_bar, &b.src, &segs);
    res.beat_in_bar = in_bar;
    res.beats = b.t;
    res.beat_sd_ms = b.sd;
    res.beat_conf = b.conf;
    res.pulse = b.pulse;
    res.timings.assemble = lap(&mut t0);
    res.timings.total = t_all.elapsed().as_secs_f64();
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 44100;

    /// Kick-like hits (a decaying 60 Hz sine plus a 2 ms noise click, identical every time) at the
    /// given times; cf. `clicks` in the `beats` tests.
    fn clicks_at(times: &[f64], secs: f64) -> Vec<f32> {
        let sr = SR as f64;
        let n = (sr * secs) as usize;
        let mut x = vec![0f32; n];
        for (k, &t) in times.iter().enumerate() {
            let i0 = (t * sr).round() as usize;
            let amp = if k % 4 == 0 { 1.0 } else { 0.6 };
            // long enough for the tail to die away (a cut-off tail would be a second transient)
            for i in 0..(0.15 * sr) as usize {
                if i0 + i < n {
                    let tt = i as f64 / sr;
                    x[i0 + i] += amp * ((2.0 * std::f64::consts::PI * 60.0 * tt).sin() * (-tt / 0.01).exp()) as f32
                        + 0.3 * amp * (((i * 7919) % 101) as f32 / 50.0 - 1.0) * (-tt / 0.002).exp() as f32;
                }
            }
        }
        x
    }

    /// Coarse beats as a neural tracker would give them: the true beats jittered by up to ±15 ms.
    fn jittered(times: &[f64]) -> Coarse {
        let mut s = 12345u64;
        let beats: Vec<f64> = times
            .iter()
            .map(|&t| {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                t + (((s >> 33) as f64 / (1u64 << 31) as f64) * 2.0 - 1.0) * 0.015
            })
            .collect();
        Coarse { downbeats: beats.iter().step_by(4).cloned().collect(), beats }
    }

    #[test]
    fn constant_click_track_is_machine_tight() {
        let (bpm, offset, secs) = (128.0, 0.25, 60.0);
        let p = 60.0 / bpm;
        let times: Vec<f64> = (0..).map(|k| offset + k as f64 * p).take_while(|&t| t < secs - 0.1).collect();
        let r = analyze(&clicks_at(&times, secs), SR, &jittered(&times), &Params::default());
        assert_eq!(r.klass, "machine_tight");
        assert_eq!(r.markers.len(), 1, "{:?}", r.markers);
        assert!((r.bpm - bpm).abs() < 0.001, "bpm {}", r.bpm);
        assert!((r.markers[0].bpm - bpm).abs() < 0.001);
        assert_eq!(r.beats.len(), times.len());
        // every beat within 0.1 ms of a constant offset from the true beat
        let d: Vec<f64> = r.beats.iter().zip(&times).map(|(b, t)| (b - t) * 1000.0).collect();
        let (lo, hi) = d.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        assert!(hi - lo < 0.1 && lo.abs() < 1.0, "beat - truth spans {lo}..{hi} ms");
        assert_eq!(r.beats_per_bar, 4);
        assert_eq!(&r.beat_in_bar[..5], &[1, 2, 3, 4, 1]);
        assert_eq!(r.confidence_sections.len(), 1);
        assert_eq!(r.confidence_sections[0].kind, "tight");
        assert!((r.static_grid.bpm - bpm).abs() < 0.001);
        assert!(serde_json::to_string(&r).unwrap().contains("\"klass\":\"machine_tight\""));
    }

    #[test]
    fn tempo_step_gives_two_markers() {
        let (p1, p2) = (60.0 / 120.0, 60.0 / 132.0);
        let mut times: Vec<f64> = (0..64).map(|k| 0.5 + k as f64 * p1).collect();
        let t1 = 0.5 + 64.0 * p1;
        times.extend((0..64).map(|k| t1 + k as f64 * p2));
        let secs = times[times.len() - 1] + 1.0;
        let r = analyze(&clicks_at(&times, secs), SR, &jittered(&times), &Params::default());
        assert_eq!(r.klass, "machine_tight");
        assert_eq!(r.markers.len(), 2, "{:?}", r.markers);
        assert!((r.markers[0].bpm - 120.0).abs() < 0.01 && (r.markers[1].bpm - 132.0).abs() < 0.01, "{:?}", r.markers);
        assert!((r.markers[1].time - t1).abs() < 0.002, "step at {} (true {t1})", r.markers[1].time);
        // the two lattices run to the ends of the audio: a beat before the first hit, one after the last
        assert!(r.beats.len() >= times.len() && r.beats.len() <= times.len() + 3, "{} beats", r.beats.len());
        for t in &times {
            let d = r.beats.iter().map(|b| (b - t).abs()).fold(f64::INFINITY, f64::min);
            assert!(d < 0.2e-3, "no beat within 0.2 ms of the hit at {t} (nearest {d} s)");
        }
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        let prm = Params::default();
        // too few coarse beats
        let r = analyze(&vec![0f32; SR as usize * 5], SR, &Coarse { beats: vec![1.0, 1.5, 2.0], downbeats: vec![] }, &prm);
        assert_eq!((r.klass.as_str(), r.beats.len()), ("unsure", 0));
        // digital silence with plausible coarse beats: nothing to refine, the coarse pulse comes back
        let beats: Vec<f64> = (0..40).map(|k| 0.5 + 0.5 * k as f64).collect();
        let r = analyze(&vec![0f32; SR as usize * 21], SR, &Coarse { downbeats: vec![], beats: beats.clone() }, &prm);
        assert_eq!(r.klass, "unsure");
        assert_eq!(r.reason.as_deref(), Some("no transients"));
        assert_eq!(r.beats.len(), beats.len());
        assert!(serde_json::to_string(&r).is_ok());
        // no audio at all
        let r = analyze(&[], SR, &Coarse { beats, downbeats: vec![] }, &prm);
        assert_eq!(r.klass, "unsure");
    }
}
