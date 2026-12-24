//! [sound] What key lock does to the sound, in numbers: a repeatable table.
//!
//!   cargo test --profile fasttest -p perform_engine --test keylock_quality -- --nocapture
//!   (real tracks with cached stems, read only: add `--ignored real_tracks`)
//!
//! Measures, for tempo only at ±1, 3, 6, 10, 16 % and for key shifts of ±1, 2, 3, 7 semitones:
//! - **hits**: where each drum hit lands against where it should (share within 5 ms, spread, mean),
//!   how much of its peak is left, how fast it rises, and the sound before it (pre-echo);
//! - **bass**: tuning of 41, 55, 61, 82, 110 Hz tones in cents, and what is not the tone (dB);
//! - **warble**: how much the partials of a held chord move in level (dB RMS, against the original);
//! - **highs**: level above 8 kHz against the original; **stereo**: side/mid ratio and L/R correlation.
//!
//! `Kind::Today` is the stretcher as the deck configures it; `Kind::Punch` is the deck's drum path
//! (`perform_engine::punch`) with the true drum stem, the rest through today's stretcher.
#![cfg(feature = "keylock")]
#![allow(dead_code)]
use perform_engine::punch;
use signalsmith_stretch::Stretch;
use std::f64::consts::PI;

pub const SR: f64 = 48000.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Today,
    /// Another block / interval (seconds).
    Config(f64, f64),
    /// Drums (second argument of `run`) through `punch`, the rest through today's.
    Punch,
    /// The key shift by reading the track faster or slower (sinc), the stretcher only corrects the tempo.
    Resample,
}

/// `x` read `step` times faster (32-point windowed sinc).
pub fn resample(x: &[f32], step: f64) -> Vec<f32> {
    let n = x.len() / 2;
    let n_out = (n as f64 / step) as usize;
    let mut y = Vec::with_capacity(2 * n_out);
    let cut = (1.0 / step).min(1.0) * 0.95;
    for i in 0..n_out {
        let p = i as f64 * step;
        let (b, mut l, mut r, mut wsum) = (p.floor() as i64, 0.0, 0.0, 0.0);
        for k in -15..=16i64 {
            let j = b + k;
            let d = p - j as f64;
            let w = if d.abs() < 1e-9 { cut } else { cut * (PI * cut * d).sin() / (PI * cut * d) } * (0.5 + 0.5 * (PI * d / 16.0).cos()).max(0.0);
            wsum += w;
            if j >= 0 && (j as usize) < n {
                l += w * x[2 * j as usize] as f64;
                r += w * x[2 * j as usize + 1] as f64;
            }
        }
        y.push((l / wsum) as f32);
        y.push((r / wsum) as f32);
    }
    y
}

/// The stretcher alone, fed as the deck feeds it (128-frame chunks), aligned: output frame `n` is
/// input frame `n × tempo`.
pub fn pv(x: &[f32], tempo: f64, semi: f32, block: f64, interval: f64) -> Vec<f32> {
    let mut st = if block == 0.0 { Stretch::preset_default(2, SR as u32) } else { Stretch::new(2, (SR * block) as usize, (SR * interval) as usize) };
    st.set_transpose_factor_semitones(semi, None);
    let (il, ol) = (st.input_latency() as f64, st.output_latency() as f64);
    let skip = (il / tempo + ol).round() as usize;
    let n_in = x.len() / 2;
    let n_out = (n_in as f64 / tempo) as usize;
    let m = 128;
    let (mut frac, mut head) = (0.0f64, 0usize);
    let mut out = Vec::with_capacity(2 * (n_out + skip + m));
    let mut o = vec![0f32; 2 * m];
    let mut inb = vec![0f32; 2 * 512];
    while out.len() < 2 * (n_out + skip) {
        let inf = frac + m as f64 * tempo;
        let n = inf.floor() as usize;
        frac = inf - n as f64;
        for f in 0..n {
            let i = head + f;
            inb[2 * f] = if i < n_in { x[2 * i] } else { 0.0 };
            inb[2 * f + 1] = if i < n_in { x[2 * i + 1] } else { 0.0 };
        }
        head += n;
        st.process(&inb[..2 * n], &mut o);
        out.extend_from_slice(&o);
    }
    out[2 * skip..2 * (skip + n_out)].to_vec()
}

/// `mix` at `tempo` and `semi` by `kind`. `drums`: the drum stem, where there is one.
pub fn run(kind: Kind, mix: &[f32], drums: Option<&[f32]>, tempo: f64, semi: f32) -> Vec<f32> {
    match (kind, drums) {
        (Kind::Config(b, i), _) => pv(mix, tempo, semi, b, i),
        (Kind::Resample, _) if semi != 0.0 => {
            let m = 2f64.powf(semi as f64 / 12.0);
            pv(&resample(mix, m), tempo / m, 0.0, 0.0, 0.0)
        }
        (Kind::Punch, Some(d)) if semi == 0.0 => {
            let rest: Vec<f32> = mix.iter().zip(d).map(|(m, d)| m - d).collect();
            let mut y = pv(&rest, tempo, semi, 0.0, 0.0);
            let dr = punch::stretch_offline(d, SR as u32, tempo);
            for (y, d) in y.iter_mut().zip(&dr) {
                *y += d;
            }
            y
        }
        _ => pv(mix, tempo, semi, 0.0, 0.0),
    }
}

// ------------------------------------------------------------------ signals

pub struct Rng(pub u32);
impl Rng {
    pub fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

pub fn tone(f: f64, secs: f64, amp: f64) -> Vec<f32> {
    (0..(secs * SR) as usize).flat_map(|i| [(amp * (2.0 * PI * f * i as f64 / SR).sin()) as f32; 2]).collect()
}

pub const CHORD: [f64; 4] = [131.0, 165.3, 197.7, 247.9];

/// A held chord: four notes, six partials each (not harmonically related, so no partial beats with another).
pub fn chord(secs: f64, amp: f64) -> Vec<f32> {
    (0..(secs * SR) as usize)
        .flat_map(|i| {
            let t = i as f64 / SR;
            let mut s = 0.0;
            for (k, f) in CHORD.iter().enumerate() {
                for h in 1..=6 {
                    s += (2.0 * PI * f * h as f64 * t + k as f64).sin() / h as f64;
                }
            }
            [(amp * s / 4.0) as f32; 2]
        })
        .collect()
}

/// Hit times (s): kicks and hats off any grid the stretcher's 30 ms step could lock to.
pub fn hit_times(secs: f64) -> Vec<(f64, bool)> {
    let mut v = vec![];
    let mut t = 0.6;
    while t < secs - 0.6 {
        v.push((t, true));
        v.push((t + 0.2291, false));
        t += 0.4713;
    }
    v
}

/// Drums (a kick with a click on its front, noise hats) and the full mix: drums over a held chord and a bass note.
pub fn drums_and_mix(secs: f64) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * SR) as usize;
    let mut d = vec![0f32; 2 * n];
    let mut r = Rng(0x1234_5678);
    for (t, kick) in hit_times(secs) {
        let i0 = (t * SR).round() as usize;
        let mut hp = 0f32;
        for k in 0..(0.25 * SR) as usize {
            let u = k as f64 / SR;
            let w = r.f();
            let s = if kick {
                let body = 0.7 * (-u * 22.0).exp() * (2.0 * PI * (48.0 * u + 90.0 / 45.0 * (1.0 - (-u * 45.0).exp()))).sin();
                body as f32 + 0.35 * w * (-u * 900.0).exp() as f32
            } else {
                let h = w - hp;
                hp = w;
                0.22 * h * (-u * 70.0).exp() as f32
            };
            if i0 + k < n {
                d[2 * (i0 + k)] += s;
                d[2 * (i0 + k) + 1] += s;
            }
        }
    }
    let pad = chord(secs, 0.12);
    let bass = tone(55.0, secs, 0.2);
    let mix = (0..2 * n).map(|i| d[i] + pad[i] + bass[i]).collect();
    (d, mix)
}

/// Wide stereo: different noise left and right, a tone on each side, one in the middle.
pub fn wide(secs: f64) -> Vec<f32> {
    let mut r = Rng(77);
    let (mut a, mut b) = (0f32, 0f32);
    (0..(secs * SR) as usize)
        .flat_map(|i| {
            let t = i as f64 / SR;
            a += 0.2 * (r.f() - a);
            b += 0.2 * (r.f() - b);
            let mid = 0.2 * (2.0 * PI * 330.0 * t).sin() as f32;
            [0.3 * a + mid + 0.15 * (2.0 * PI * 1210.0 * t).sin() as f32, 0.3 * b + mid + 0.15 * (2.0 * PI * 2630.0 * t).sin() as f32]
        })
        .collect()
}

// ------------------------------------------------------------------ measures

pub fn mono(x: &[f32]) -> Vec<f32> {
    x.chunks_exact(2).map(|f| 0.5 * (f[0] + f[1])).collect()
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| v as f64 * v as f64).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// Above `f` Hz (4th order).
pub fn highpass(x: &[f32], f: f32) -> Vec<f32> {
    let mut a = perform_engine::dsp::Svf::new(f, 0.7, SR as f32);
    let mut b = a;
    x.iter().map(|&v| b.tick(0, a.tick(0, v).high).high).collect()
}

/// The envelope hits are found on: above 2 kHz, rectified, 0.4 ms smoothing forward and back (no delay).
pub fn hit_env(x: &[f32]) -> Vec<f32> {
    let h = highpass(x, 2000.0);
    let k = 1.0 - (-1.0 / (0.0004 * SR as f32)).exp();
    let mut e: Vec<f32> = Vec::with_capacity(h.len());
    let mut s = 0f32;
    for v in &h {
        s += k * (v.abs() - s);
        e.push(s);
    }
    s = 0.0;
    for v in e.iter_mut().rev() {
        s += k * (*v - s);
        *v = s;
    }
    e
}

/// Hits of a track: places where the envelope jumps to more than 4× what it was over the 30 ms before
/// and is among the loudest; at least 90 ms apart. (For real music, where nobody tells us the hits.)
pub fn find_hits(x: &[f32]) -> Vec<f64> {
    let e = hit_env(x);
    let top = e.iter().fold(0f32, |m, &v| m.max(v));
    let w = (0.03 * SR) as usize;
    let mut slow = 0f64;
    let mut out: Vec<f64> = vec![];
    let mut last = 0usize;
    for i in 0..e.len() {
        if i >= w + 96 && e[i] > 0.15 * top && (e[i] as f64) > 4.0 * slow / w as f64 && i > last + (0.09 * SR) as usize {
            out.push(i as f64 / SR);
            last = i;
        }
        if i >= 96 {
            slow += e[i - 96] as f64;
        }
        if i >= w + 96 {
            slow -= e[i - 96 - w] as f64;
        }
    }
    out
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Hits {
    pub n: usize,
    /// Share (%) of hits within 5 ms of their place.
    pub within5: f64,
    /// Standard deviation of the error, ms; its mean, ms (late > 0).
    pub spread: f64,
    pub mean: f64,
    /// Peak of the hit against the original's, dB (mean).
    pub peak_db: f64,
    /// 10 → 90 % rise, ms (median), and the original's.
    pub rise: f64,
    pub rise0: f64,
    /// Level in the 15 ms before the hit against the 15 ms after, dB (mean), and the original's.
    pub pre: f64,
    pub pre0: f64,
}

/// One hit in an envelope: (time its front crosses half of its peak, rise ms, pre dB, peak) near `t`.
fn one_hit(e: &[f32], full: &[f32], t: f64) -> Option<(f64, f64, f64, f64)> {
    let c = (t * SR) as i64;
    let (a, b) = (c - (0.045 * SR) as i64, c + (0.045 * SR) as i64);
    if a < 0 || b as usize >= e.len() {
        return None;
    }
    let w = &e[a as usize..b as usize];
    let (ip, top) = w.iter().enumerate().fold((0, 0f32), |m, (i, &v)| if v > m.1 { (i, v) } else { m });
    // Walk back from the peak to where the front starts.
    let cross = |lvl: f32| {
        let mut i = ip;
        while i > 0 && w[i] > lvl * top {
            i -= 1;
        }
        i as f64
    };
    let (c10, c50, c90) = (cross(0.1), cross(0.5), cross(0.9));
    let on = a as usize + c50 as usize;
    let k = (0.015 * SR) as usize;
    let guard = (0.0015 * SR) as usize;
    if on < k + guard || on + k >= e.len() {
        return None;
    }
    let pre = db(rms(&e[on - k - guard..on - guard]) / rms(&e[on..on + k]).max(1e-9));
    let pk = full[on.saturating_sub(480)..(on + 480).min(full.len())].iter().fold(0f32, |m, &v| m.max(v.abs()));
    Some(((a as f64 + c50) / SR, (c90 - c10) / SR * 1000.0, pre, pk as f64))
}

/// `y` (the original `x` at `tempo`) against `x`, at the hits `times` (seconds in `x`).
pub fn hits(x: &[f32], y: &[f32], times: &[f64], tempo: f64) -> Hits {
    let (ex, ey) = (hit_env(x), hit_env(y));
    let (mut errs, mut rise, mut rise0, mut pre, mut pre0, mut pk) = (vec![], vec![], vec![], 0.0, 0.0, 0.0);
    for &t in times {
        let Some((t0, r0, p0, k0)) = one_hit(&ex, x, t) else { continue };
        let Some((t1, r1, p1, k1)) = one_hit(&ey, y, t0 / tempo) else { continue };
        errs.push((t1 - t0 / tempo) * 1000.0);
        rise.push(r1);
        rise0.push(r0);
        pre += p1;
        pre0 += p0;
        pk += db(k1 / k0.max(1e-9));
    }
    let n = errs.len().max(1) as f64;
    let mean = errs.iter().sum::<f64>() / n;
    let med = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    Hits {
        n: errs.len(),
        within5: 100.0 * errs.iter().filter(|e| e.abs() <= 5.0).count() as f64 / n,
        spread: (errs.iter().map(|e| (e - mean).powi(2)).sum::<f64>() / n).sqrt(),
        mean,
        peak_db: pk / n,
        rise: med(&mut rise),
        rise0: med(&mut rise0),
        pre: pre / n,
        pre0: pre0 / n,
    }
}

/// Amplitude and phase of `x` around `f` Hz over time (boxcar of `win` s, every 5 ms).
fn demod(x: &[f32], f: f64, win: f64) -> Vec<(f64, f64)> {
    let w = (win * SR) as usize;
    let (mut re, mut im) = (vec![0f64; x.len() + 1], vec![0f64; x.len() + 1]);
    for (i, &v) in x.iter().enumerate() {
        let p = 2.0 * PI * f * i as f64 / SR;
        re[i + 1] = re[i] + v as f64 * p.cos();
        im[i + 1] = im[i] - v as f64 * p.sin();
    }
    (0..x.len().saturating_sub(w))
        .step_by(240)
        .map(|i| {
            let (a, b) = (re[i + w] - re[i], im[i + w] - im[i]);
            (2.0 * (a * a + b * b).sqrt() / w as f64, b.atan2(a))
        })
        .collect()
}

/// A tone that should be at `f` Hz: (cents off, everything that is not the tone in dB against it).
pub fn tuning(y: &[f32], f: f64) -> (f64, f64) {
    let y = &y[(1.0 * SR) as usize..y.len() - (0.5 * SR) as usize];
    // Phase slope, twice (the second pass at the frequency found, with a window of whole periods).
    let mut fm = f;
    for _ in 0..3 {
        let w = (8.0 / fm * SR).round() / SR;
        let d = demod(y, fm, w);
        let mut ph = 0.0;
        let mut un = Vec::with_capacity(d.len());
        let mut last = d[0].1;
        for &(_, p) in &d {
            let mut dp = p - last;
            while dp > PI {
                dp -= 2.0 * PI;
            }
            while dp < -PI {
                dp += 2.0 * PI;
            }
            ph += dp;
            last = p;
            un.push(ph);
        }
        let n = un.len() as f64;
        let (mx, my) = ((n - 1.0) / 2.0, un.iter().sum::<f64>() / n);
        let slope = un.iter().enumerate().map(|(i, p)| (i as f64 - mx) * (p - my)).sum::<f64>() / un.iter().enumerate().map(|(i, _)| (i as f64 - mx).powi(2)).sum::<f64>();
        fm += slope / (2.0 * PI) * SR / 240.0;
    }
    // What is left after taking the tone out, in 0.25 s pieces (so a slow drift isn't counted as noise).
    let piece = (0.25 * SR) as usize;
    let (mut sig, mut res) = (0.0, 0.0);
    for c in y.chunks_exact(piece) {
        let (mut a, mut b) = (0.0, 0.0);
        for (i, &v) in c.iter().enumerate() {
            let p = 2.0 * PI * fm * i as f64 / SR;
            a += v as f64 * p.cos();
            b += v as f64 * p.sin();
        }
        let (a, b) = (2.0 * a / piece as f64, 2.0 * b / piece as f64);
        for (i, &v) in c.iter().enumerate() {
            let p = 2.0 * PI * fm * i as f64 / SR;
            let s = a * p.cos() + b * p.sin();
            sig += s * s;
            res += (v as f64 - s).powi(2);
        }
    }
    (1200.0 * (fm / f).log2(), 10.0 * (res / sig.max(1e-20)).max(1e-20).log10())
}

/// How much the first two partials of each chord note move in level, dB RMS (mean over the eight).
pub fn warble(y: &[f32], shift: f64) -> f64 {
    let y = &y[(1.0 * SR) as usize..y.len() - (0.5 * SR) as usize];
    let mut sum = 0.0;
    for f in CHORD {
        for h in [1.0, 2.0] {
            let d = demod(y, f * h * shift, 0.1);
            let l: Vec<f64> = d.iter().map(|a| db(a.0)).collect();
            let m = l.iter().sum::<f64>() / l.len() as f64;
            sum += (l.iter().map(|v| (v - m).powi(2)).sum::<f64>() / l.len() as f64).sqrt();
        }
    }
    sum / 8.0
}

/// Level above 8 kHz and below 150 Hz, `y` against `x`, dB.
pub fn bands(x: &[f32], y: &[f32]) -> (f64, f64) {
    let hi = db(rms(&highpass(y, 8000.0)) / rms(&highpass(x, 8000.0)));
    let low = |v: &[f32]| {
        let mut a = perform_engine::dsp::Svf::new(150.0, 0.7, SR as f32);
        let mut b = a;
        rms(&v.iter().map(|&s| b.tick(0, a.tick(0, s).low).low).collect::<Vec<_>>())
    };
    (hi, db(low(y) / low(x)))
}

/// (side/mid in dB, correlation of left and right) of interleaved stereo.
pub fn image(x: &[f32]) -> (f64, f64) {
    let (mut mm, mut ss, mut lr, mut ll, mut rr) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for f in x.chunks_exact(2) {
        let (l, r) = (f[0] as f64, f[1] as f64);
        mm += (l + r).powi(2);
        ss += (l - r).powi(2);
        lr += l * r;
        ll += l * l;
        rr += r * r;
    }
    (10.0 * (ss / mm.max(1e-20)).log10(), lr / (ll * rr).sqrt().max(1e-20))
}

pub const TEMPOS: [f64; 10] = [0.84, 0.90, 0.94, 0.97, 0.99, 1.01, 1.03, 1.06, 1.10, 1.16];

fn hit_row(kind: Kind, tempo: f64, d: &[f32], mix: &[f32], secs: f64) -> Hits {
    let y = run(kind, mix, Some(d), tempo, 0.0);
    let times: Vec<f64> = hit_times(secs).iter().map(|h| h.0).collect();
    hits(&mono(mix), &mono(&y), &times, tempo)
}

#[test]
fn table() {
    let secs = 14.0;
    let (d, mix) = drums_and_mix(secs);
    println!("\n[sound] HITS: drums over a chord and a bass note, {} hits. Original: see rise0 / pre0.", hit_times(secs).len());
    println!("engine   tempo  within5ms  spread  mean    peak     rise (orig)    before the hit (orig)");
    let mut worst_today = 100f64;
    let mut worst_punch = 100f64;
    for kind in [Kind::Today, Kind::Punch] {
        for tempo in TEMPOS {
            let h = hit_row(kind, tempo, &d, &mix, secs);
            println!(
                "{:8} {:+5.0}%  {:5.0} %   {:5.2}ms {:+5.2}ms {:+5.1}dB  {:4.2} ({:4.2}) ms  {:+6.1} ({:+6.1}) dB",
                format!("{kind:?}"),
                (tempo - 1.0) * 100.0,
                h.within5,
                h.spread,
                h.mean,
                h.peak_db,
                h.rise,
                h.rise0,
                h.pre,
                h.pre0
            );
            if kind == Kind::Today {
                worst_today = worst_today.min(h.within5);
            } else {
                worst_punch = worst_punch.min(h.within5);
                // The property that makes it good: every hit in place, as sharp as the original.
                assert!(h.within5 >= 99.0 && h.spread < 0.5, "{tempo}: {h:?}");
                assert!(h.peak_db > -1.0 && h.rise < h.rise0 * 1.5 + 0.1, "{tempo}: {h:?}");
            }
        }
    }
    println!("[sound] worst share of hits within 5 ms: today {worst_today:.0} %, drums apart {worst_punch:.0} %");

    println!("\n[sound] BASS: tuning in cents / what isn't the tone, dB");
    println!("setting        41 Hz          55 Hz          61 Hz          82 Hz          110 Hz");
    let row = |kind: Kind, name: String, tempo: f64, semi: f32| -> f64 {
        let mut s = format!("{name:12}");
        let mut worst = 0f64;
        for f in [41.2, 55.0, 61.0, 82.4, 110.0] {
            let y = run(kind, &tone(f, 7.0, 0.5), None, tempo, semi);
            let (c, n) = tuning(&mono(&y), f * 2f64.powf(semi as f64 / 12.0));
            s += &format!(" {c:+6.1}ct {n:+5.0}dB");
            worst = worst.max(c.abs());
        }
        println!("{s}");
        worst
    };
    let mut worst_tempo = 0f64;
    for tempo in TEMPOS {
        worst_tempo = worst_tempo.max(row(Kind::Today, format!("tempo {:+.0}%", (tempo - 1.0) * 100.0), tempo, 0.0));
    }
    let (mut worst_key, mut worst_fix) = (0f64, 0f64);
    for semi in [-7.0, -3.0, -2.0, -1.0, 1.0, 2.0, 3.0, 7.0f32] {
        worst_key = worst_key.max(row(Kind::Today, format!("key {semi:+.0}"), 1.0, semi));
    }
    row(Kind::Today, "key +1, +6%".into(), 1.06, 1.0);
    row(Kind::Today, "key -1, -8%".into(), 0.92, -1.0);
    println!("The key shift by resampling, the stretcher correcting the tempo (not in the deck yet):");
    for semi in [-7.0, -3.0, -2.0, -1.0, 1.0, 2.0, 3.0, 7.0f32] {
        worst_fix = worst_fix.max(row(Kind::Resample, format!("key {semi:+.0}"), 1.0, semi));
    }
    worst_fix = worst_fix.max(row(Kind::Resample, "key +1, +6%".into(), 1.06, 1.0));
    worst_fix = worst_fix.max(row(Kind::Resample, "key -1, -8%".into(), 0.92, -1.0));
    println!("[sound] worst bass tuning: tempo only {worst_tempo:.1} ct; key shift today {worst_key:.1} ct, by resampling {worst_fix:.1} ct");
    // Tempo only: bass in tune. Key shift: KNOWN FAULT today (tens of cents in the bass); resampling has none.
    assert!(worst_tempo < 1.0, "tempo only: {worst_tempo} ct");
    assert!(worst_fix < 1.0, "key shift by resampling: {worst_fix} ct");

    println!("\n[sound] HELD CHORD warble (dB RMS; original {:.3}), HIGHS above 8 kHz and LOWS below 150 Hz (dB), STEREO side/mid and L/R correlation", warble(&mono(&chord(8.0, 0.3)), 1.0));
    let ch = chord(8.0, 0.3);
    let (music, _) = (mix.clone(), 0);
    let wd = wide(8.0);
    let (sm0, co0) = image(&wd);
    println!("setting      warble   highs   lows    side/mid (orig {sm0:+.1})  correlation (orig {co0:+.2})");
    for (name, tempo, semi) in TEMPOS
        .iter()
        .map(|&t| (format!("tempo {:+.0}%", (t - 1.0) * 100.0), t, 0f32))
        .chain([-7.0, -3.0, -1.0, 1.0, 3.0, 7.0f32].iter().map(|&s| (format!("key {s:+.0}"), 1.0, s)))
    {
        let w = warble(&mono(&run(Kind::Today, &ch, None, tempo, semi)), 2f64.powf(semi as f64 / 12.0));
        let y = run(Kind::Today, &music, None, tempo, semi);
        let (hi, lo) = if semi == 0.0 { bands(&mono(&music), &mono(&y)) } else { (f64::NAN, f64::NAN) };
        let (sm, co) = image(&run(Kind::Today, &wd, None, tempo, semi));
        println!("{name:12} {w:5.2}   {hi:+5.1}   {lo:+5.1}   {sm:+6.1}             {co:+5.2}");
    }
}

/// Interleaved stereo as a 24-bit WAV.
fn write_wav24(path: &std::path::Path, x: &[f32]) {
    let mut b: Vec<u8> = Vec::with_capacity(44 + 3 * x.len());
    let data = 3 * x.len() as u32;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 1 | 2 << 16, SR as u32, SR as u32 * 6, 6 | 24 << 16] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for &v in x {
        let q = (v.clamp(-1.0, 1.0) * 8388607.0).round() as i32;
        b.extend_from_slice(&q.to_le_bytes()[..3]);
    }
    std::fs::write(path, b).unwrap();
}

fn peak_db(x: &[f32]) -> f64 {
    db(x.iter().fold(0f32, |m, v| m.max(v.abs())) as f64)
}

/// Real tracks whose stems Summit has cached (read only, through the engine's decoder): hits of the drum
/// stem and the peak level, today's key lock against drums apart. `KEYLOCK_CLIPS=<folder>` also writes
/// 20 s clips at −8 % and +6 %.
#[test]
#[ignore]
fn real_tracks() {
    let home = std::env::var("HOME").unwrap();
    let cache = std::path::PathBuf::from(&home).join("summit/data/cache/stems");
    let clips = std::env::var("KEYLOCK_CLIPS").ok().map(std::path::PathBuf::from);
    let Ok(dirs) = std::fs::read_dir(&cache) else { return println!("no stem cache") };
    for dir in dirs.flatten() {
        let Ok(meta) = std::fs::read_to_string(dir.path().join("meta.json")) else { continue };
        let meta: serde_json::Value = serde_json::from_str(&meta).unwrap();
        let (path, scale) = (meta["path"].as_str().unwrap().to_string(), meta["scale"].as_f64().unwrap());
        let name = std::path::Path::new(&path).file_stem().unwrap().to_string_lossy().to_string();
        let load = |p: &std::path::Path, from: f64, secs: f64| -> Option<Vec<f32>> {
            let d = perform_engine::track::decode_file(p).ok()?;
            let (a, b) = ((from * d.sample_rate as f64) as usize * 2, ((from + secs) * d.sample_rate as f64) as usize * 2);
            let cut = d.samples.get(a..b)?.to_vec();
            perform_engine::track::resample(cut, d.sample_rate, SR as u32).ok()
        };
        for from in [60.0, 150.0] {
            let (Some(mix), Some(mut drums)) = (load(std::path::Path::new(&path), from, 22.0), load(&dir.path().join("drums.flac"), from, 22.0)) else { continue };
            let n = mix.len().min(drums.len());
            let (mix, _) = mix.split_at(n);
            drums.truncate(n);
            for d in drums.iter_mut() {
                *d /= scale as f32;
            }
            // (How well the stem fits the mix: 1 = it is in there at this level.)
            let g = mix.iter().zip(&drums).map(|(a, b)| *a as f64 * *b as f64).sum::<f64>() / drums.iter().map(|b| *b as f64 * *b as f64).sum::<f64>();
            let times = find_hits(&mono(&drums));
            println!("\n[sound] {name} from {from} s: {} drum hits; drum stem in the mix at {:.2}; peak of the original {:+.2} dBFS", times.len(), g, peak_db(mix));
            println!("engine   tempo  within5ms  spread  mean    hit peak  rise (orig)    before the hit (orig)   PEAK vs original   RMS");
            for tempo in [0.84, 0.92, 0.97, 1.0, 1.03, 1.06, 1.16] {
                let mut keep = vec![];
                for kind in [Kind::Today, Kind::Punch] {
                    let y = run(kind, mix, Some(&drums), tempo, 0.0);
                    let h = hits(&mono(mix), &mono(&y), &times, tempo);
                    println!(
                        "{:8} {:+5.0}%  {:5.0} %   {:5.2}ms {:+5.2}ms {:+5.1}dB  {:4.2} ({:4.2}) ms  {:+6.1} ({:+6.1}) dB       {:+5.2} dB      {:+5.2} dB",
                        format!("{kind:?}"), (tempo - 1.0) * 100.0, h.within5, h.spread, h.mean, h.peak_db, h.rise, h.rise0, h.pre, h.pre0,
                        peak_db(&y) - peak_db(mix), db(rms(&y) / rms(mix))
                    );
                    if kind == Kind::Today && tempo != 1.0 {
                        // The peak stage behind it: ceiling = the original's own peak.
                        let ceil = mix.iter().fold(0f32, |m, v| m.max(v.abs()));
                        let mut p = perform_engine::peakshave::PeakShave::new(SR as u32);
                        let mut z = y.clone();
                        let acted = p.process(&mut z, ceil);
                        let d = 2 * p.delay();
                        let diff: Vec<f32> = z[d..].iter().zip(&y).map(|(a, b)| a - b).collect();
                        let over = y.iter().filter(|v| v.abs() > ceil).count() as f64 / y.len() as f64;
                        println!(
                            "  + peak stage:  peak {:+5.2} dB vs original, RMS {:+5.3} dB, samples over the ceiling before {:.3} %, gain moving {:.2} % of the time, what it changes {:+.1} dB under the music, highs {:+.2} dB",
                            peak_db(&z) - peak_db(mix), db(rms(&z) / rms(&y)), 100.0 * over, 100.0 * acted as f64 / (y.len() / 2) as f64, db(rms(&diff) / rms(&y)),
                            db(rms(&highpass(&mono(&z), 8000.0)) / rms(&highpass(&mono(&y), 8000.0)))
                        );
                    }
                    keep.push(y);
                }
                if let (Some(dir), true, true) = (&clips, from == 60.0, tempo == 0.92 || tempo == 1.06) {
                    std::fs::create_dir_all(dir).unwrap();
                    // Same loudness: the new one at today's RMS, both lowered alike so neither clips.
                    let (a, b) = (rms(&keep[0]), rms(&keep[1]));
                    let peak = keep[0].iter().chain(&keep[1]).fold(0f32, |m, v| m.max(v.abs())) as f64;
                    let g = (0.85 / peak).min(1.0);
                    let len = (20.0 * SR) as usize * 2;
                    let short: String = name.split(" (").next().unwrap().trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ').to_string();
                    let tag = if tempo < 1.0 { "minus 8" } else { "plus 6" };
                    for (y, gain, which) in [(&keep[0], g, "today"), (&keep[1], g * a / b, "drums apart")] {
                        let v: Vec<f32> = y.iter().take(len).map(|s| (*s as f64 * gain) as f32).collect();
                        write_wav24(&dir.join(format!("{short} {tag} - {which}.wav")), &v);
                    }
                }
            }
        }
    }
}

/// One deck of `Core` playing `track` from 60 s for `secs`, key lock on at `pitch` (fraction; range ±16 %):
/// the master, with or without the output limiter, with or without the peak stage.
fn through_core(track: &std::sync::Arc<perform_engine::Track>, pitch: f64, semi: f64, keylock: bool, stage: bool, limiter: bool, secs: f64) -> (Vec<f32>, Vec<f32>) {
    through_core_at(track, pitch, semi, keylock, stage, limiter, secs, 0.0)
}

#[allow(clippy::too_many_arguments)]
fn through_core_at(track: &std::sync::Arc<perform_engine::Track>, pitch: f64, semi: f64, keylock: bool, stage: bool, limiter: bool, secs: f64, ceiling: f32) -> (Vec<f32>, Vec<f32>) {
    use perform_engine::core::{Core, Msg};
    use perform_engine::Command as C;
    let (mut c, mut h) = Core::new(SR as u32);
    c.set_measure(false);
    c.set_output_limiter(limiter);
    c.decks[0].keylock_peak = stage;
    c.decks[0].keylock_ceiling = ceiling;
    h.send(Msg::Load { deck: 0, track: track.clone(), gen: 1 }).unwrap();
    for m in [
        C::MasterVolume { value: 1.0 },
        C::Crossfader { value: 0.5 },
        C::Volume { deck: 0, value: 1.0 },
        C::PitchRange { deck: 0, percent: 16.0 },
        C::Keylock { deck: 0, on: keylock },
        C::Pitch { deck: 0, value: pitch / 0.16 },
        C::KeyShift { deck: 0, semitones: semi },
        C::Seek { deck: 0, seconds: 60.0 },
        C::Play { deck: 0 },
    ] {
        h.command(m).unwrap();
    }
    let mut out = vec![0f32; 2 * (secs * SR) as usize];
    let (mut da, mut db_) = (out.clone(), out.clone());
    for ((ch, a), b) in out.chunks_mut(2 * 128).zip(da.chunks_mut(2 * 128)).zip(db_.chunks_mut(2 * 128)) {
        c.render_with_stems(ch, Some(&mut [a, b]));
    }
    (out, da)
}

/// [sound] The audit's worst fault, through `Core` with the limiter in the path: a loud master under key lock.
/// Real tracks (read only): those with cached stems, or `KEYLOCK_TRACK=<file>`.
#[test]
#[ignore]
fn loud_master() {
    let home = std::env::var("HOME").unwrap();
    let mut paths: Vec<String> = std::env::var("KEYLOCK_TRACK").ok().into_iter().collect();
    if let Ok(dirs) = std::fs::read_dir(std::path::PathBuf::from(&home).join("summit/data/cache/stems")) {
        for dir in dirs.flatten() {
            if let Ok(meta) = std::fs::read_to_string(dir.path().join("meta.json")) {
                let meta: serde_json::Value = serde_json::from_str(&meta).unwrap();
                paths.push(meta["path"].as_str().unwrap().to_string());
            }
        }
    }
    let clips = std::env::var("KEYLOCK_CLIPS").ok().map(std::path::PathBuf::from);
    for (n, path) in paths.iter().enumerate() {
        let Ok(track) = perform_engine::track::load_track(std::path::Path::new(path), SR as u32, None) else { continue };
        let track = std::sync::Arc::new(track);
        let name = std::path::Path::new(path).file_stem().unwrap().to_string_lossy().to_string();
        println!("\n[sound] {name}: the file peaks at {:+.2} dBFS", db(track.peak as f64));
        println!("setting              deck peak dBFS      limiter holds the mix down (median / most, dB)    level out (RMS dBFS)");
        let secs = 24.0;
        // What the limiter does: the master with it against without, in 100 ms pieces.
        let held = |a: &[f32], b: &[f32]| {
            let d = a.len() - b.len().min(a.len());
            let _ = d;
            let w = 2 * 4800;
            let mut v: Vec<f64> = b[2 * 48000..].chunks_exact(w).zip(a[2 * 48000 + 2 * 240..].chunks_exact(w)).filter(|(x, _)| rms(x) > 1e-3).map(|(x, y)| db(rms(y) / rms(x))).collect();
            v.sort_by(|p, q| p.partial_cmp(q).unwrap());
            (v[v.len() / 2], v[0])
        };
        for (label, pitch, semi, keylock) in [("no key lock, +6 %", 0.06, 0.0, false), ("key lock -8 %", -0.08, 0.0, true), ("key lock +3 %", 0.03, 0.0, true), ("key lock +6 %", 0.06, 0.0, true), ("key lock +16 %", 0.16, 0.0, true), ("key +1, 0 %", 0.0, 1.0, true)] {
            for stage in [false, true] {
                if !keylock && stage {
                    continue;
                }
                let (free, deck) = through_core(&track, pitch, semi, keylock, stage, false, secs);
                let (lim, _) = through_core(&track, pitch, semi, keylock, stage, true, secs);
                let (med, most) = held(&lim, &free);
                println!(
                    "{label:18} {}   {:+5.2}              {:+5.2} / {:+5.2}                                   {:+6.2}",
                    if !keylock { "     " } else if stage { "new  " } else { "today" },
                    peak_db(&deck[2 * 48000..]),
                    med,
                    most,
                    db(rms(&lim[2 * 48000..]))
                );
                if let (Some(dir), 0, "key lock +6 %") = (&clips, n, label) {
                    std::fs::create_dir_all(dir).unwrap();
                    let short: String = name.split(" (").next().unwrap().trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ').to_string();
                    write_wav24(&dir.join(format!("{short} plus 6 through the limiter, level NOT matched - {}.wav", if stage { "new" } else { "today" })), &lim[2 * 48000 * 2..2 * 48000 * 22]);
                }
            }
        }
    }
}

// ------------------------------------------------------------------ key shift in the deck

mod deck_shift {
    use super::*;
    use perform_engine::core::{Core, CoreHandle, Msg};
    use perform_engine::Command as C;
    use std::sync::Arc;

    /// (A/B: the stretcher primed where the deck starts, as before the stagger.)
    pub static STAGGER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

    pub fn start(x: Vec<f32>, pitch: f64, semi: f64, keylock: bool) -> (Core, CoreHandle) {
        let (mut c, mut h) = Core::new(SR as u32);
        c.set_measure(false);
        c.set_keylock_stagger(STAGGER.load(std::sync::atomic::Ordering::Relaxed));
        h.send(Msg::Load { deck: 0, track: Arc::new(perform_engine::Track::from_samples(x, SR as u32, Some(120.0))), gen: 1 }).unwrap();
        for m in [
            C::MasterVolume { value: 1.0 },
            C::HeadphoneVolume { value: 1.0 },
            C::CueMix { value: 1.0 },
            C::Crossfader { value: 0.5 },
            C::Volume { deck: 0, value: 1.0 },
            C::PitchRange { deck: 0, percent: 16.0 },
            C::Keylock { deck: 0, on: keylock },
            C::Pitch { deck: 0, value: pitch / 0.16 },
            C::KeyShift { deck: 0, semitones: semi },
            C::Play { deck: 0 },
        ] {
            h.command(m).unwrap();
        }
        (c, h)
    }

    pub fn run(c: &mut Core, secs: f64) -> Vec<f32> {
        let mut out = vec![0f32; 2 * (secs * SR) as usize];
        for ch in out.chunks_mut(2 * 128) {
            c.render(ch);
        }
        out
    }

    pub fn play(x: Vec<f32>, pitch: f64, semi: f64, secs: f64) -> Vec<f32> {
        let (mut c, _h) = start(x, pitch, semi, true);
        run(&mut c, secs)
    }

    #[test]
    fn bass_is_in_tune_at_every_key_shift() {
        println!("\n[sound] KEY SHIFT IN THE DECK, bass tuning in cents (through Core)");
        println!("setting         41 Hz    55 Hz    61 Hz    82 Hz   110 Hz");
        let mut worst = 0f64;
        for (semi, pitch) in [(-7.0, 0.0), (-3.0, 0.0), (-2.0, 0.0), (-1.0, 0.0), (1.0, 0.0), (2.0, 0.0), (3.0, 0.0), (7.0, 0.0), (1.0, 0.06), (-1.0, -0.08), (7.0, -0.16), (-7.0, 0.16)] {
            let mut s = format!("key {semi:+.0}, {:+3.0} %", pitch * 100.0);
            for f in [41.2, 55.0, 61.0, 82.4, 110.0] {
                let y = play(tone(f, 9.0, 0.5), pitch, semi, 7.0);
                let (c, _) = tuning(&mono(&y), f * 2f64.powf(semi / 12.0));
                s += &format!("  {c:+6.2}");
                worst = worst.max(c.abs());
            }
            println!("{s}");
        }
        println!("[sound] worst: {worst:.2} cents (the stretcher's own shift: up to 58)");
        assert!(worst < 2.0, "{worst} cents");
    }

    /// When each short burst of `x` comes out (s): peaks of the smoothed level.
    fn bursts(y: &[f32]) -> Vec<f64> {
        let e = hit_env_full(y);
        let top = e.iter().fold(0f32, |m, &v| m.max(v));
        let mut out = vec![];
        let mut i = 0;
        while i < e.len() {
            if e[i] > 0.4 * top {
                let end = (i + 4800).min(e.len());
                let (k, _) = e[i..end].iter().enumerate().fold((0, 0f32), |m, (k, &v)| if v > m.1 { (k, v) } else { m });
                out.push((i + k) as f64 / SR);
                i = end;
            } else {
                i += 1;
            }
        }
        out
    }

    fn hit_env_full(x: &[f32]) -> Vec<f32> {
        let k = 1.0 - (-1.0 / (0.001 * SR as f32)).exp();
        let mut e: Vec<f32> = Vec::with_capacity(x.len());
        let mut s = 0f32;
        for v in x {
            s += k * (v.abs() - s);
            e.push(s);
        }
        s = 0.0;
        for v in e.iter_mut().rev() {
            s += k * (*v - s);
            *v = s;
        }
        e
    }

    fn clicks() -> Vec<f32> {
        let mut x = vec![0f32; 2 * (10.0 * SR) as usize];
        let mut t = 1.0;
        while t < 9.0 {
            let c = t * SR;
            for i in (c as usize - 300)..(c as usize + 300) {
                let u = (i as f64 - c) / SR;
                let v = (0.7 * (-(u / 0.0012).powi(2)).exp() * (2.0 * PI * 900.0 * u).cos()) as f32;
                x[2 * i] = v;
                x[2 * i + 1] = v;
            }
            t += 0.4371;
        }
        x
    }

    #[test]
    fn hits_stay_in_place_under_a_key_shift() {
        println!("\n[sound] KEY SHIFT IN THE DECK, where hits land against no shift (ms)");
        for pitch in [0.0, 0.06, -0.16, 0.16] {
            let base = bursts(&mono(&play(clicks(), pitch, 0.0, 6.0)));
            for semi in [-7.0, -3.0, 1.0, 3.0, 7.0] {
                let b = bursts(&mono(&play(clicks(), pitch, semi, 6.0)));
                assert_eq!(b.len(), base.len(), "pitch {pitch}, key {semi}: {} hits of {}", b.len(), base.len());
                let worst = b.iter().zip(&base).map(|(a, b)| (a - b) * 1000.0).fold(0f64, |m, d| if d.abs() > m.abs() { d } else { m });
                println!("pitch {:+3.0} %, key {semi:+.0}: {worst:+.2} ms", pitch * 100.0);
                assert!(worst.abs() < 1.5, "pitch {pitch}, key {semi}: {worst} ms");
            }
        }
    }

    /// A busy minute under a key shift: stems moving, loops set and left, the key and the pitch changing, a jump.
    fn busy(ahead: bool, block: usize) -> Vec<f32> {
        let (d, mix) = drums_and_mix(12.0);
        let rest: Vec<f32> = mix.iter().zip(&d).map(|(m, d)| m - d).collect();
        let zero = vec![0f32; mix.len()];
        let (mut c, mut h) = start(mix.clone(), 0.06, 3.0, true);
        c.decks[0].key_shift_ahead = ahead;
        let set = Arc::new(perform_engine::stems::StemSet::from_f32([&rest, &d, &zero], SR as u32, "synth"));
        h.send(Msg::Stems { deck: 0, gen: 1, set }).unwrap();
        let mut y = vec![];
        let mut out = vec![0f32; 2 * block];
        for k in 0..(8.0 * SR) as usize / block {
            let cmd = match k * block / 4800 {
                _ if (k * block) % 4800 >= block => None,
                5 => Some(C::Stem { deck: 0, stem: 1, action: perform_engine::stems::StemAction::Off, level: None }),
                12 => Some(C::Loop { deck: 0, beats: 1.0 }),
                25 => Some(C::Loop { deck: 0, beats: 0.0 }),
                30 => Some(C::Stem { deck: 0, stem: 1, action: perform_engine::stems::StemAction::On, level: Some(0.7) }),
                36 => Some(C::KeyShift { deck: 0, semitones: -5.0 }),
                44 => Some(C::Pitch { deck: 0, value: -0.4 }),
                52 => Some(C::Seek { deck: 0, seconds: 2.0 }),
                60 => Some(C::KeyShift { deck: 0, semitones: 0.0 }),
                66 => Some(C::Loop { deck: 0, beats: 0.25 }),
                72 => Some(C::KeyShift { deck: 0, semitones: 7.0 }),
                _ => None,
            };
            if let Some(cmd) = cmd {
                h.command(cmd).unwrap();
            }
            c.render(&mut out);
            y.extend_from_slice(&out);
        }
        y
    }

    #[test]
    fn reading_ahead_under_a_key_shift_changes_no_sample() {
        for block in [128, 64, 97] {
            let (a, b) = (busy(true, block), busy(false, block));
            let differ = a.iter().zip(&b).filter(|(x, y)| x != y).count();
            assert!(rms(&a) > 0.01);
            assert_eq!(differ, 0, "{block}-frame callbacks: {differ} samples differ");
        }
    }

    /// Hz of a plain tone, from its zero crossings.
    fn hz(m: &[f32]) -> f64 {
        let z: Vec<usize> = (1..m.len()).filter(|&i| m[i - 1] <= 0.0 && m[i] > 0.0).collect();
        if z.len() < 3 { 0.0 } else { (z.len() - 1) as f64 * SR / (z[z.len() - 1] - z[0]) as f64 }
    }

    /// Reverse, slip reverse and a hand on the platter while a key shift is set: these play through varispeed,
    /// where the shift can't be (the stretcher doesn't run backwards). What one hears going in and out.
    #[test]
    fn reverse_slip_and_scratch_under_a_key_shift() {
        use perform_engine::JogMode;
        println!("\n[sound] KEY SHIFT +3 on a 220 Hz tone (shifted: 261.6 Hz): before / during / after, loudest 5 ms above 6 kHz at the way in / out (dB against the tone), position against a deck left alone");
        for (keylock, semi) in [(false, 3.0), (true, 3.0), (true, 0.0)] {
            for (name, on, off) in [
                ("reverse", vec![C::Reverse { deck: 0, on: true }], vec![C::Reverse { deck: 0, on: false }]),
                ("slip reverse", vec![C::SlipReverse { deck: 0, on: true }], vec![C::SlipReverse { deck: 0, on: false }]),
                ("hand on the platter, slip", vec![C::Slip { deck: 0, on: true }, C::JogTouch { deck: 0, down: true }, C::Jog { deck: 0, delta: -40.0, mode: JogMode::Scratch }], vec![C::JogTouch { deck: 0, down: false }]),
                ("hand on the platter", vec![C::JogTouch { deck: 0, down: true }, C::Jog { deck: 0, delta: -40.0, mode: JogMode::Scratch }], vec![C::JogTouch { deck: 0, down: false }]),
            ] {
                let slip = name.contains("slip");
                let (mut c, mut h) = start(tone(220.0, 30.0, 0.4), 0.0, semi, keylock);
                let (mut c0, mut h0) = start(tone(220.0, 30.0, 0.4), 0.0, semi, keylock);
                run(&mut c0, 4.0);
                let before = mono(&run(&mut c, 1.5));
                for m in on {
                    h.command(m).unwrap();
                }
                let during = mono(&run(&mut c, 0.5));
                for m in off {
                    h.command(m).unwrap();
                }
                let after = mono(&run(&mut c, 2.0));
                let above = |m: &[f32]| db(highpass(m, 6000.0)[2400..].chunks(240).map(rms).fold(0f64, f64::max) / 0.283);
                let way_in: Vec<f32> = before[before.len() - 9600..].iter().chain(&during[..9600]).copied().collect();
                let way_out: Vec<f32> = during[during.len() - 9600..].iter().chain(&after[..19200]).copied().collect();
                let (p, p0) = (h.snapshot().decks[0].position, h0.snapshot().decks[0].position);
                let (f0, f1, f2) = (hz(&before[24000..]), hz(&during[9600..]), hz(&after[48000..]));
                let quietest = after[..24000].chunks(240).map(rms).fold(f64::MAX, f64::min);
                println!(
                    "key lock {}, key {semi:+.0}: {name:26} {f0:6.1} / {f1:6.1} / {f2:6.1} Hz   in {:+6.1}  out {:+6.1}   position {:+.1} ms   quietest 5 ms after the return {:+.1} dB",
                    if keylock { "on " } else { "off" },
                    above(&way_in),
                    above(&way_out),
                    (p - p0) * 1000.0,
                    db(quietest / 0.283)
                );
                // The shift is back afterwards, without a click or a hole; with slip the deck is where it would have been.
                assert!((f2 / (220.0 * 2f64.powf(semi / 12.0)) - 1.0).abs() < 0.003, "{name}: {f2} Hz after");
                // (A hand stopping the platter is a sound of its own on the way in.)
                assert!(above(&way_in) < if name.contains("hand") { -35.0 } else { -45.0 } && above(&way_out) < -45.0, "{name}: a click");
                assert!(db(quietest / 0.283) > -6.0, "{name}: a hole after the return");
                if slip {
                    assert!((p - p0).abs() < 0.0025, "{name}: {} ms from where the deck would be", (p - p0) * 1000.0);
                }
            }
        }
    }

    #[test]
    fn hits_stay_in_place_when_the_key_changes_while_playing() {
        for pitch in [0.0, 0.03, -0.08, 0.16] {
            let base = bursts(&mono(&play(clicks(), pitch, 0.0, 8.0)));
            for (from, to) in [(0.0, 1.0), (0.0, -3.0), (0.0, 7.0), (3.0, 0.0), (-7.0, 5.0)] {
                let (mut c, mut h) = start(clicks(), pitch, from, true);
                let mut y = run(&mut c, 1.3);
                h.command(C::KeyShift { deck: 0, semitones: to }).unwrap();
                y.extend(run(&mut c, 2.0));
                h.command(C::KeyShift { deck: 0, semitones: from }).unwrap();
                y.extend(run(&mut c, 4.7));
                let b = bursts(&mono(&y));
                let pos = h.snapshot().decks[0].position;
                let worst = b.iter().zip(&base).map(|(a, b)| (a - b) * 1000.0).fold(0f64, |m, d| if d.abs() > m.abs() { d } else { m });
                println!("[sound] pitch {:+3.0} %, key {from:+.0} → {to:+.0} → {from:+.0} while playing: hits land {worst:+.2} ms from where they do without ({} of {} hits), position {:.4} s", pitch * 100.0, b.len(), base.len(), pos);
                // (The hit that falls into the change itself can be a few ms off; those after it are in place.)
                assert!(b.len() == base.len() && worst.abs() < 4.0, "{worst} ms");
            }
        }
    }

    #[test]
    fn changing_the_key_while_playing_does_not_click_or_jump() {
        let (mut c, mut h) = start(tone(110.0, 30.0, 0.4), 0.03, 0.0, true);
        run(&mut c, 1.0);
        let steady = mono(&run(&mut c, 1.0));
        let above = |m: &[f32]| db(highpass(m, 6000.0)[2400..].chunks(240).map(rms).fold(0f64, f64::max) / rms(m));
        let before = above(&steady);
        let mut y = vec![];
        let mut worst_jump = 0f64;
        let mut last = h.snapshot().decks[0].position;
        for semi in [3.0, -7.0, 0.0, 7.0, 1.0, 0.0, -1.0] {
            h.command(C::KeyShift { deck: 0, semitones: semi }).unwrap();
            for _ in 0..75 {
                y.extend(run(&mut c, 0.01));
                let p = h.snapshot().decks[0].position;
                worst_jump = worst_jump.max((p - last - 0.01 * 1.03).abs());
                last = p;
            }
        }
        // A click: energy above 6 kHz (the tone and its shifts are far below).
        let m = mono(&y);
        let click = above(&m);
        println!("[sound] key changed 7 times while playing: loudest 5 ms above 6 kHz {click:+.1} dB against the tone (steady, no change: {before:+.1} dB), largest step of the position {:.3} ms", worst_jump * 1000.0);
        assert!(click < -60.0);
        // (Up to 0.85 ms is the deck's model of where the stretcher puts hits, which depends on its ratio.)
        assert!(worst_jump < 0.001, "the position jumped by {} ms", worst_jump * 1000.0);
    }

    #[test]
    fn stems_stay_aligned_to_the_sample_under_a_key_shift() {
        // The mix is the vocal stem alone: with the vocals off, what is left is the misalignment.
        let (_, mix) = drums_and_mix(10.0);
        let zero = vec![0f32; mix.len()];
        let mut level = vec![];
        for off in [false, true] {
            let (mut c, mut h) = start(mix.clone(), 0.06, 3.0, true);
            let set = Arc::new(perform_engine::stems::StemSet::from_f32([&mix, &zero, &zero], SR as u32, "synth"));
            h.send(Msg::Stems { deck: 0, gen: 1, set }).unwrap();
            run(&mut c, 0.5);
            if off {
                h.command(C::Stem { deck: 0, stem: 0, action: perform_engine::stems::StemAction::Off, level: None }).unwrap();
            }
            run(&mut c, 1.0);
            h.command(C::Loop { deck: 0, beats: 1.0 }).unwrap();
            level.push(rms(&run(&mut c, 3.0)));
        }
        println!("[sound] key +3, +6 %, a loop: with the only stem off, {:+.1} dB is left", db(level[1] / level[0]));
        assert!(db(level[1] / level[0]) < -60.0);
    }

    #[test]
    fn highs_and_aliasing_at_the_ends() {
        println!("\n[sound] KEY SHIFT IN THE DECK, a tone in → its level out (dB) / everything else (dB against the tone in)");
        let band = |y: &[f32], f: f64| {
            let m = mono(y);
            let m = &m[(1.0 * SR) as usize..];
            let (mut a, mut b) = (0.0, 0.0);
            for (i, &v) in m.iter().enumerate() {
                let p = 2.0 * PI * f * i as f64 / SR;
                a += v as f64 * p.cos();
                b += v as f64 * p.sin();
            }
            let amp = 2.0 * (a * a + b * b).sqrt() / m.len() as f64;
            (amp, (rms(m).powi(2) - amp * amp / 2.0).max(0.0).sqrt())
        };
        for (semi, pitch) in [(7.0, 0.0), (7.0, -0.16), (-7.0, 0.0), (-7.0, 0.16)] {
            let mut s = format!("key {semi:+.0}, {:+3.0} %:", pitch * 100.0);
            for f in [1000.0, 5000.0, 10000.0, 13000.0, 17000.0, 20000.0] {
                let out_f = f * 2f64.powf(semi / 12.0);
                let y = play(tone(f, 6.0, 0.25), pitch, semi, 4.0);
                if out_f < 0.5 * SR {
                    // (The stretcher leaves a tone within a fraction of a Hz: look at the level near it.)
                    let (amp, _) = [-1.0, -0.5, 0.0, 0.5, 1.0].iter().map(|d| band(&y, out_f + d)).fold((0.0, 0.0), |m, v| if v.0 > m.0 { v } else { m });
                    let rest = (rms(&mono(&y)[(1.0 * SR) as usize..]).powi(2) - amp * amp / 2.0).max(0.0).sqrt();
                    s += &format!("  {:.0}k {:+.1}/{:+.0}", f / 1000.0, db(amp / 0.25), db(rest / (0.25 / 2f64.sqrt())));
                    if f <= 10000.0 {
                        assert!(db(amp / 0.25).abs() < 1.0, "{f} Hz at key {semi}: {} dB", db(amp / 0.25));
                    }
                } else {
                    // Would land above half the sample rate: it must be gone, not folded back.
                    let left = db(rms(&mono(&y)[(1.0 * SR) as usize..]) / (0.25 / 2f64.sqrt()));
                    s += &format!("  {:.0}k gone to {:+.0}", f / 1000.0, left);
                    assert!(left < -55.0, "{f} Hz at key {semi} folds back at {left} dB");
                }
            }
            println!("{s}");
        }
    }
}

/// [sound] Clips of the key shift: something with a clear bass line at key −3 and −7, the stretcher's own
/// shift ("today") against reading the track slower ("new"), same loudness. `KEYLOCK_CLIPS=<folder>`,
/// `KEYLOCK_BASS_TRACK=<file>` (read only).
#[test]
#[ignore]
fn key_shift_clips() {
    use perform_engine::core::{Core, Msg};
    use perform_engine::Command as C;
    let (Ok(dir), Ok(path)) = (std::env::var("KEYLOCK_CLIPS"), std::env::var("KEYLOCK_BASS_TRACK")) else { return println!("set KEYLOCK_CLIPS and KEYLOCK_BASS_TRACK") };
    let track = std::sync::Arc::new(perform_engine::track::load_track(std::path::Path::new(&path), SR as u32, None).unwrap());
    let name = std::path::Path::new(&path).file_stem().unwrap().to_string_lossy().split(" (").next().unwrap().to_string();
    std::fs::create_dir_all(&dir).unwrap();
    for semi in [-3.0, -7.0] {
        let mut keep = vec![];
        for legacy in [true, false] {
            let (mut c, mut h) = Core::new(SR as u32);
            c.set_measure(false);
            c.decks[0].legacy_key_shift = legacy;
            h.send(Msg::Load { deck: 0, track: track.clone(), gen: 1 }).unwrap();
            for m in [C::MasterVolume { value: 1.0 }, C::Crossfader { value: 0.5 }, C::Volume { deck: 0, value: 1.0 }, C::KeyShift { deck: 0, semitones: semi }, C::Seek { deck: 0, seconds: 60.0 }, C::Play { deck: 0 }] {
                h.command(m).unwrap();
            }
            let mut out = vec![0f32; 2 * (21.0 * SR) as usize];
            let (mut da, mut db_) = (out.clone(), out.clone());
            for ((ch, a), b) in out.chunks_mut(2 * 128).zip(da.chunks_mut(2 * 128)).zip(db_.chunks_mut(2 * 128)) {
                c.render_with_stems(ch, Some(&mut [a, b]));
            }
            keep.push(da[2 * 48000..].to_vec());
        }
        let peak = keep.iter().flatten().fold(0f32, |m, v| m.max(v.abs())) as f64;
        let (a, b) = (rms(&keep[0]), rms(&keep[1]));
        let g = (0.85 / peak / (a / b).max(1.0)).min(1.0);
        for (y, gain, which) in [(&keep[0], g, "today"), (&keep[1], g * a / b, "new")] {
            let v: Vec<f32> = y.iter().map(|s| (*s as f64 * gain) as f32).collect();
            write_wav24(&std::path::Path::new(&dir).join(format!("{name} key {semi:+.0} - {which}.wav")), &v);
        }
        println!("[sound] {name}, key {semi:+.0}: written (level new against today before matching {:+.2} dB)", db(b / a));
    }
}

#[allow(dead_code)]
#[path = "common/mod.rs"]
mod common;
#[allow(dead_code)]
mod perf_rig;

/// [perf] Six decks at festival load (128-frame callbacks) and one deck alone (64-frame callbacks, where the
/// stretcher's burst shows), thread CPU per callback. All variants in one run, taken in turn for five rounds,
/// the best round of each counted: other work loads this Mac, and only the comparison within a run means much.
#[test]
#[ignore]
fn cpu_six_decks() {
    use perf_rig::{cpu_us, Load, Rig, FULL};
    use perform_engine::Command as C;
    // (peak stage, key of deck 1 (each further deck one less; 0 = none), the stretcher's own shift, reading ahead)
    let variants: [(&str, bool, f64, bool, bool); 7] = [
        ("key lock, as before (no peak stage)", false, 0.0, false, true),
        ("key lock + peak stage", true, 0.0, false, true),
        ("key shift +3.., as before (stretcher's own)", false, 3.0, true, true),
        ("key shift +3.. by reading, nothing ahead", true, 3.0, false, false),
        ("key shift +3.. by reading", true, 3.0, false, true),
        ("key shift +7.. by reading", true, 7.0, false, true),
        ("key shift -2.. by reading", true, -2.0, false, true),
    ];
    let one = |decks: usize, frames: usize, load: Load, v: &(&str, bool, f64, bool, bool)| -> (f64, f64, f64) {
        let mut rig = Rig::with(decks, load);
        for (c, h) in rig.cores.iter_mut() {
            for d in 0..decks as u8 {
                c.decks[d as usize].keylock_peak = v.1;
                c.decks[d as usize].legacy_key_shift = v.3;
                c.decks[d as usize].key_shift_ahead = v.4;
                h.command(C::KeyShift { deck: d, semitones: if v.2 == 0.0 { 0.0 } else { v.2 - d as f64 } }).unwrap();
            }
        }
        let mut out = vec![0f32; 2 * frames];
        for _ in 0..400 {
            rig.twiddle();
            rig.callback(&mut out);
        }
        let n = 3000 * 128 / frames;
        let mut t = Vec::with_capacity(n);
        for _ in 0..n {
            rig.twiddle();
            let c0 = cpu_us();
            rig.callback(&mut out);
            t.push(cpu_us() - c0);
            rig.gc();
        }
        let mean = t.iter().sum::<f64>() / t.len() as f64;
        t.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (mean, t[t.len() * 99 / 100], *t.last().unwrap())
    };
    for (title, decks, frames, load) in [
        ("six decks, festival load (key lock, stems, FX, sync, limiter), 128 frames", 6, 128, FULL),
        ("one deck alone (key lock, stems; no FX), 64 frames", 1, 64, Load { fx: false, colour: false, sync: false, ..FULL }),
    ] {
        let mut best = [(f64::MAX, f64::MAX, f64::MAX); 7];
        for _ in 0..5 {
            for (k, v) in variants.iter().enumerate() {
                let (mean, p99, max) = one(decks, frames, load, v);
                best[k] = (best[k].0.min(mean), best[k].1.min(p99), best[k].2.min(max));
            }
        }
        let b = frames as f64 / 48000.0 * 1e6;
        println!("\n[perf] {title} = {b:.0} µs:");
        println!("setting                                          mean          p99          max");
        for (v, (mean, p99, max)) in variants.iter().zip(&best) {
            println!("{:46} {mean:6.0} µs {:4.1} %  {p99:6.0} µs {:4.1} %  {max:6.0} µs {:4.1} %", v.0, 100.0 * mean / b, 100.0 * p99 / b, 100.0 * max / b);
        }
        // No callback anywhere near a miss (perf_audio.rs: p99 under 75 % of the callback), and the key shift by
        // reading costs no more than half again what the stretcher's own did.
        for (mean, p99, _) in &best {
            assert!(*mean < 1.5 * best[2].0 && *p99 < 0.75 * b, "over budget: mean {mean:.0} µs (key shift before: {:.0}), p99 {p99:.0} µs of {b:.0}", best[2].0);
        }
    }
}

/// The level `share` of the samples of `x` stay under (a histogram of 1/64 dB steps would be finer than needed).
fn percentile(x: &[f32], share: f64) -> f32 {
    let mut h = vec![0u64; 8192];
    for v in x {
        h[((v.abs() * 4096.0) as usize).min(8191)] += 1;
    }
    let mut left = ((1.0 - share) * x.len() as f64) as u64;
    for (i, n) in h.iter().enumerate().rev() {
        if *n > left {
            return (i + 1) as f32 / 4096.0;
        }
        left -= n;
    }
    0.0
}

/// [sound] Which ceiling for the peak stage: the file's peak, that but no more than full scale, or a level
/// nearly all samples stay under. By what the limiter then does, and what it costs the loudest hits.
#[test]
#[ignore]
fn ceilings() {
    let home = std::env::var("HOME").unwrap();
    let Ok(dirs) = std::fs::read_dir(std::path::PathBuf::from(&home).join("summit/data/cache/stems")) else { return };
    let mut paths: Vec<String> = std::env::var("KEYLOCK_TRACK").ok().into_iter().collect();
    for dir in dirs.flatten() {
        if let Ok(meta) = std::fs::read_to_string(dir.path().join("meta.json")) {
            paths.push(serde_json::from_str::<serde_json::Value>(&meta).unwrap()["path"].as_str().unwrap().to_string());
        }
    }
    for path in &paths {
        let Ok(track) = perform_engine::track::load_track(std::path::Path::new(path), SR as u32, None) else { continue };
        let track = std::sync::Arc::new(track);
        let name = std::path::Path::new(path).file_stem().unwrap().to_string_lossy().to_string();
        let cands = [
            ("file peak", track.peak),
            ("min(peak, 0 dBFS)", track.peak.min(1.0)),
            ("99.999 % of samples", percentile(&track.samples, 0.99999)),
            ("99.99 %", percentile(&track.samples, 0.9999)),
            ("99.9 %", percentile(&track.samples, 0.999)),
        ];
        println!("\n[sound] {name}");
        println!("ceiling                       dBFS   | limiter holds down (median / most)  level out | loudest hits  all     what it changes");
        for pitch in [0.06, -0.08] {
            let secs = 24.0;
            let (free0, deck0) = through_core(&track, pitch, 0.0, true, false, false, secs);
            let (lim0, _) = through_core(&track, pitch, 0.0, true, false, true, secs);
            let held = |a: &[f32], b: &[f32]| {
                let w = 2 * 4800;
                let mut v: Vec<f64> = b[2 * 48000..].chunks_exact(w).zip(a[2 * 48000 + 2 * 240..].chunks_exact(w)).filter(|(x, _)| rms(x) > 1e-3).map(|(x, y)| db(rms(y) / rms(x))).collect();
                v.sort_by(|p, q| p.partial_cmp(q).unwrap());
                (v[v.len() / 2], v[0])
            };
            let (m0, w0) = held(&lim0, &free0);
            println!("{:+3.0} %: no stage                       |  {m0:+5.2} / {w0:+5.2}                  {:+6.2}", pitch * 100.0, db(rms(&lim0[2 * 48000..])));
            for (label, c) in cands {
                let (free, deck) = through_core_at(&track, pitch, 0.0, true, true, false, secs, c);
                let (lim, _) = through_core_at(&track, pitch, 0.0, true, true, true, secs, c);
                let (med, most) = held(&lim, &free);
                // The loudest 2 % of 10 ms pieces of the deck without the stage: how much lower with it.
                let w = 2 * 480;
                let mut pieces: Vec<(f64, f64)> = deck0[2 * 48000..].chunks_exact(w).zip(deck[2 * 48000..].chunks_exact(w)).map(|(a, b)| (rms(a), rms(b))).collect();
                pieces.sort_by(|p, q| q.0.partial_cmp(&p.0).unwrap());
                let top = &pieces[..pieces.len() / 50];
                let hit = top.iter().map(|(a, b)| db(b / a)).sum::<f64>() / top.len() as f64;
                let diff: Vec<f32> = deck.iter().zip(&deck0).map(|(a, b)| a - b).collect();
                println!(
                    "       {label:22} {:+5.2}  |  {med:+5.2} / {most:+5.2}                  {:+6.2}   |  {hit:+5.2} dB   {:+5.2} dB  {:+5.1} dB",
                    db(c as f64),
                    db(rms(&lim[2 * 48000..])),
                    db(rms(&deck[2 * 48000..]) / rms(&deck0[2 * 48000..])),
                    db(rms(&diff[2 * 48000..]) / rms(&deck0[2 * 48000..]))
                );
            }
        }
    }
}
