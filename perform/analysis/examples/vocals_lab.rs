//! Vocal regions lab (perform/VOCALS.md): train the mix detector on stem labels, evaluate it, time it,
//! draw pictures. Music files are only read; stems come from a stems cache ($VOX_STEMS, default
//! ~/summit/data/cache/stems), read only. Lists are TSV: id, genre, name, path.
//!
//!   cargo run --release -p summit_analysis --example vocals_lab -- train TRAIN.tsv      → src/vocals/model.rs
//!   cargo run --release -p summit_analysis --example vocals_lab -- eval EVAL.tsv [OUT_DIR]   P/R per track + timings
//!   cargo run --release -p summit_analysis --example vocals_lab -- plot FILE OUT.ppm [START_S SPAN_S]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use summit_analysis::vocals::{self, feat, VocalSource, VocalSpan, Vocals};
use summit_analysis::{decode_file, Pcm};

struct Row {
    id: String,
    genre: String,
    name: String,
    path: PathBuf,
}

fn rows(tsv: &str) -> Vec<Row> {
    std::fs::read_to_string(tsv)
        .expect("tsv")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let c: Vec<&str> = l.split('\t').collect();
            Row { id: c[0].into(), genre: c[1].into(), name: c[2].into(), path: PathBuf::from(c[3]) }
        })
        .collect()
}

/// path → (stem dir, scale, vocals level vs mix dB), from every meta.json in the cache.
fn stems_index() -> HashMap<String, (PathBuf, f64, Option<f32>)> {
    let dir = std::env::var("VOX_STEMS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap()).join("summit/data/cache/stems"));
    let mut m = HashMap::new();
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let Ok(b) = std::fs::read(e.path().join("meta.json")) else { continue };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) else { continue };
        if !e.path().join("vocals.flac").exists() {
            continue;
        }
        let p = v["path"].as_str().unwrap_or_default().to_string();
        let lv = v["levels_db"]["vocals"].as_f64().map(|x| x as f32);
        m.insert(p, (e.path(), v["scale"].as_f64().unwrap_or(1.0), lv));
    }
    m
}

fn load_stem(dir: &Path, scale: f64) -> Pcm {
    let mut p = decode_file(&dir.join("vocals.flac"), None).expect("stem decode");
    let inv = (1.0 / scale.max(1e-6)) as f32;
    p.samples.iter_mut().for_each(|x| *x *= inv);
    p
}

fn rap(g: &str) -> bool {
    summit_analysis::vocals::genre_is_rap(g)
}

const SUB: usize = 3; // training: every 3rd frame (context features are smooth)

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        Some("train") => train(&a[1]),
        Some("eval") => eval(&a[1], a.get(2).map(String::as_str)),
        Some("plot") => plot(&a[1], &a[2], a.get(3).and_then(|s| s.parse().ok()), a.get(4).and_then(|s| s.parse().ok())),
        _ => eprintln!("usage: train TSV | eval TSV [OUT] | plot FILE OUT.ppm [START SPAN]"),
    }
}

/// Mix context features + stem labels (frame grid of the mix).
fn track_data(r: &Row, idx: &HashMap<String, (PathBuf, f64, Option<f32>)>) -> Option<(Vec<f32>, Vec<bool>, f64)> {
    let Some((dir, scale, lv)) = idx.get(r.path.to_str()?) else {
        eprintln!("  no stems: {}", r.name);
        return None;
    };
    let mix = decode_file(&r.path, None).ok()?;
    let d = feat::decimate(&mix.samples, mix.channels as usize, mix.sample_rate);
    let b = feat::base(&d, true);
    let ctx = feat::context(&b);
    let stem = load_stem(dir, *scale);
    let sv = vocals::detect_stem(stem.view(), *lv);
    let lab = vocals::span_frames(&sv.spans, b.hop_s, b.n, 0.0);
    Some((ctx, lab, b.hop_s))
}

// ------------------------------------------------------------------ training (MLP, Adam, class-balanced)

fn train(tsv: &str) {
    let idx = stems_index();
    let (mut xs, mut ys) = (Vec::<f32>::new(), Vec::<f32>::new());
    for r in rows(tsv) {
        let Some((ctx, lab, _)) = track_data(&r, &idx) else { continue };
        let pos = lab.iter().filter(|&&x| x).count() as f32 / lab.len().max(1) as f32;
        eprintln!("  {:<60} frames {:>6}  vocal {:>4.0}%", r.name, lab.len(), pos * 100.0);
        for t in (0..lab.len()).step_by(SUB) {
            xs.extend_from_slice(&ctx[t * feat::N_IN..(t + 1) * feat::N_IN]);
            ys.push(if lab[t] { 1.0 } else { 0.0 });
        }
    }
    let n = ys.len();
    let d = feat::N_IN;
    let h = 16usize;
    // standardise
    let mut mean = vec![0f64; d];
    let mut var = vec![0f64; d];
    for i in 0..n {
        for j in 0..d {
            mean[j] += xs[i * d + j] as f64;
        }
    }
    mean.iter_mut().for_each(|m| *m /= n as f64);
    for i in 0..n {
        for j in 0..d {
            let v = xs[i * d + j] as f64 - mean[j];
            var[j] += v * v;
        }
    }
    let std: Vec<f32> = var.iter().map(|v| ((v / n as f64).sqrt() as f32).max(1e-3)).collect();
    let mean: Vec<f32> = mean.iter().map(|&m| m as f32).collect();
    for i in 0..n {
        for j in 0..d {
            xs[i * d + j] = (xs[i * d + j] - mean[j]) / std[j];
        }
    }
    let pos = ys.iter().sum::<f32>() / n as f32;
    let (wp, wn) = (0.5 / pos.max(1e-3), 0.5 / (1.0 - pos).max(1e-3));
    eprintln!("train: {n} frames, {:.0}% vocal", pos * 100.0);
    // params
    let mut seed = 0x9E3779B97F4A7C15u64;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f32 / (1u64 << 53) as f32 * 2.0 - 1.0
    };
    let sc = (2.0 / d as f32).sqrt();
    let mut p: Vec<f32> = (0..h * d).map(|_| rnd() * sc).collect(); // w1
    p.extend(std::iter::repeat_n(0.0, h)); // b1
    p.extend((0..h).map(|_| rnd() * (1.0 / h as f32).sqrt())); // w2
    p.push(0.0); // b2
    let np = p.len();
    let (o_b1, o_w2, o_b2) = (h * d, h * d + h, h * d + 2 * h);
    let (mut m1, mut m2) = (vec![0f32; np], vec![0f32; np]);
    let (b1c, b2c, lr, l2) = (0.9f32, 0.999f32, 2e-3f32, 1e-3f32);
    let mut order: Vec<usize> = (0..n).collect();
    let batch = 256;
    let mut step = 0i32;
    let mut g = vec![0f32; np];
    let mut hid = vec![0f32; h];
    for epoch in 0..25 {
        // shuffle
        for i in (1..n).rev() {
            let j = ((rnd() * 0.5 + 0.5) * i as f32) as usize % (i + 1);
            order.swap(i, j);
        }
        let mut loss = 0f64;
        for chunk in order.chunks(batch) {
            g.iter_mut().for_each(|x| *x = 0.0);
            for &i in chunk {
                let x = &xs[i * d..(i + 1) * d];
                for k in 0..h {
                    let w = &p[k * d..(k + 1) * d];
                    let mut s = p[o_b1 + k];
                    for j in 0..d {
                        s += w[j] * x[j];
                    }
                    hid[k] = s.max(0.0);
                }
                let mut s = p[o_b2];
                for k in 0..h {
                    s += p[o_w2 + k] * hid[k];
                }
                let yhat = 1.0 / (1.0 + (-s).exp());
                let y = ys[i];
                let w = if y > 0.5 { wp } else { wn };
                loss += -(w * (y * yhat.max(1e-7).ln() + (1.0 - y) * (1.0 - yhat).max(1e-7).ln())) as f64;
                let ds = w * (yhat - y);
                g[o_b2] += ds;
                for k in 0..h {
                    g[o_w2 + k] += ds * hid[k];
                    if hid[k] > 0.0 {
                        let dh = ds * p[o_w2 + k];
                        g[o_b1 + k] += dh;
                        let gw = &mut g[k * d..(k + 1) * d];
                        for j in 0..d {
                            gw[j] += dh * x[j];
                        }
                    }
                }
            }
            step += 1;
            let inv = 1.0 / chunk.len() as f32;
            for q in 0..np {
                let gq = g[q] * inv + l2 * p[q];
                m1[q] = b1c * m1[q] + (1.0 - b1c) * gq;
                m2[q] = b2c * m2[q] + (1.0 - b2c) * gq * gq;
                let mh = m1[q] / (1.0 - b1c.powi(step));
                let vh = m2[q] / (1.0 - b2c.powi(step));
                p[q] -= lr * mh / (vh.sqrt() + 1e-8);
            }
        }
        eprintln!("epoch {epoch:>2}: loss {:.4}", loss / n as f64);
    }
    // write the model
    let fmt = |v: &[f32]| v.iter().map(|x| format!("{x:.6}")).collect::<Vec<_>>().join(", ");
    let id = format!("mix-mlp-{}x{}-v1", d, h);
    let src = format!(
        "//! The mix detector's weights. GENERATED by `cargo run --release -p summit_analysis --example vocals_lab -- train`\n\
         //! on {n} frames (every {SUB}rd) of the training list in perform/VOCALS.md; do not edit by hand.\n\
         use super::feat::N_IN;\n\n\
         pub const HIDDEN: usize = {h};\n\
         pub const ID: &str = \"{id}\";\n\
         pub const THRESHOLD: f32 = 0.7;\n\n\
         pub struct Model {{\n    pub mean: [f32; N_IN],\n    pub std: [f32; N_IN],\n    pub w1: [f32; HIDDEN * N_IN],\n    pub b1: [f32; HIDDEN],\n    pub w2: [f32; HIDDEN],\n    pub b2: f32,\n}}\n\n\
         #[rustfmt::skip]\n\
         pub static MODEL: Model = Model {{\n    mean: [{}],\n    std: [{}],\n    w1: [{}],\n    b1: [{}],\n    w2: [{}],\n    b2: {:.6},\n}};\n",
        fmt(&mean),
        fmt(&std),
        fmt(&p[..h * d]),
        fmt(&p[o_b1..o_b1 + h]),
        fmt(&p[o_w2..o_w2 + h]),
        p[o_b2]
    );
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/vocals/model.rs");
    std::fs::write(&out, src).expect("write model");
    eprintln!("wrote {}", out.display());
}

// ------------------------------------------------------------------ eval

#[derive(Default)]
struct Pr {
    tp: u64,
    fp: u64,
    fn_: u64,
    tn: u64,
}
impl Pr {
    fn add(&mut self, pred: &[bool], truth: &[bool]) {
        for (p, t) in pred.iter().zip(truth) {
            match (p, t) {
                (true, true) => self.tp += 1,
                (true, false) => self.fp += 1,
                (false, true) => self.fn_ += 1,
                (false, false) => self.tn += 1,
            }
        }
    }
    fn p(&self) -> f64 {
        self.tp as f64 / (self.tp + self.fp).max(1) as f64
    }
    fn r(&self) -> f64 {
        self.tp as f64 / (self.tp + self.fn_).max(1) as f64
    }
    fn acc(&self) -> f64 {
        (self.tp + self.tn) as f64 / (self.tp + self.tn + self.fp + self.fn_).max(1) as f64
    }
}

fn kinds(v: &Vocals) -> String {
    let mut c: HashMap<String, usize> = HashMap::new();
    for s in &v.spans {
        *c.entry(format!("{:?}", s.kind).to_lowercase()).or_default() += 1;
    }
    let mut k: Vec<_> = c.into_iter().collect();
    k.sort();
    k.iter().map(|(a, b)| format!("{a}×{b}")).collect::<Vec<_>>().join(" ")
}

fn eval(tsv: &str, out: Option<&str>) {
    let idx = stems_index();
    let hop = 0.01;
    let (mut all, mut all_raw) = (Pr::default(), Pr::default());
    let sweep = [0.4f32, 0.5, 0.6, 0.7, 0.8, 0.85, 0.9];
    let mut sw: Vec<Pr> = sweep.iter().map(|_| Pr::default()).collect();
    let mut times = Vec::new();
    println!("| track | genre | stem cov | mix cov | P | R | acc | stem kinds | mix kinds | decode ms | mix ms | stem ms |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|");
    for r in rows(tsv) {
        let t0 = Instant::now();
        let mix = decode_file(&r.path, None).expect("decode");
        let dec = t0.elapsed().as_secs_f64() * 1000.0;
        let mv = vocals::detect_mix(mix.view(), rap(&r.genre));
        let Some((dir, scale, lv)) = idx.get(r.path.to_str().unwrap()) else {
            println!("| {} | {} | – | {:.0}% | – | – | – | – | {} | {dec:.0} | {:.0} | – |", r.name, r.genre, mv.coverage * 100.0, kinds(&mv), mv.elapsed_ms);
            continue;
        };
        let t1 = Instant::now();
        let stem = load_stem(dir, *scale);
        let sdec = t1.elapsed().as_secs_f64() * 1000.0;
        let sv = vocals::detect_stem(stem.view(), *lv);
        let n = (mv.duration_ms / 1000.0 / hop) as usize;
        let truth = vocals::span_frames(&sv.spans, hop, n, 0.0);
        let pred = vocals::span_frames(&mv.spans, hop, n, 0.0);
        let mut pr = Pr::default();
        pr.add(&pred, &truth);
        all.add(&pred, &truth);
        // raw: frame probabilities at 0.5 against the stem's frame activity (before spans)
        {
            let d = feat::decimate(&mix.samples, mix.channels as usize, mix.sample_rate);
            let b = feat::base(&d, true);
            let p = vocals::mix_prob(&feat::context(&b));
            let tr = vocals::span_frames(&sv.spans, b.hop_s, b.n, 0.0);
            let pb: Vec<bool> = p.iter().map(|&x| x >= 0.5).collect();
            all_raw.add(&pb, &tr);
        }
        times.push((dec, mv.elapsed_ms, sdec, sv.elapsed_ms));
        if std::env::var("VOX_SWEEP").is_ok() {
            for (i, &th) in sweep.iter().enumerate() {
                let m = vocals::detect_mix_at(mix.view(), th, rap(&r.genre));
                sw[i].add(&vocals::span_frames(&m.spans, hop, n, 0.0), &truth);
            }
        }
        println!(
            "| {} | {} | {:.0}% | {:.0}% | {:.2} | {:.2} | {:.2} | {} | {} | {dec:.0} | {:.0} | {:.0}+{sdec:.0} |",
            r.name,
            r.genre,
            sv.coverage * 100.0,
            mv.coverage * 100.0,
            pr.p(),
            pr.r(),
            pr.acc(),
            kinds(&sv),
            kinds(&mv),
            mv.elapsed_ms,
            sv.elapsed_ms
        );
        if let Some(o) = out {
            std::fs::create_dir_all(o).ok();
            let j = serde_json::json!({"id": r.id, "name": r.name, "path": r.path, "stem": sv, "mix": mv});
            std::fs::write(format!("{o}/{}.json", r.id), j.to_string()).ok();
        }
    }
    println!("\nall (spans, 10 ms frames): P {:.3}  R {:.3}  acc {:.3}", all.p(), all.r(), all.acc());
    println!("all (raw frame prob ≥ 0.5): P {:.3}  R {:.3}  acc {:.3}", all_raw.p(), all_raw.r(), all_raw.acc());
    if std::env::var("VOX_SWEEP").is_ok() {
        for (i, th) in sweep.iter().enumerate() {
            println!("threshold {th:.2}: P {:.3}  R {:.3}  acc {:.3}", sw[i].p(), sw[i].r(), sw[i].acc());
        }
    }
    let mean = |f: fn(&(f64, f64, f64, f64)) -> f64| times.iter().map(f).sum::<f64>() / times.len().max(1) as f64;
    let max = |f: fn(&(f64, f64, f64, f64)) -> f64| times.iter().map(f).fold(0.0, f64::max);
    println!(
        "timing ms (mean / max): mix decode {:.0}/{:.0}  mix detect {:.0}/{:.0}  stem decode {:.0}/{:.0}  stem detect {:.0}/{:.0}",
        mean(|t| t.0),
        max(|t| t.0),
        mean(|t| t.1),
        max(|t| t.1),
        mean(|t| t.2),
        max(|t| t.2),
        mean(|t| t.3),
        max(|t| t.3)
    );
}

// ------------------------------------------------------------------ pictures

/// A spectrogram of the mix (0–7 kHz) with the stem's spans (top bar) and the mix's (bottom bar),
/// coloured by kind; mix spans striped. PPM, 1 px = 50 ms.
fn plot(file: &str, out: &str, start: Option<f64>, span: Option<f64>) {
    let idx = stems_index();
    let mix = decode_file(Path::new(file), None).expect("decode");
    // VOX_PLOT_STEM=1: draw the vocal stem's spectrogram instead of the mix's
    let shown = match (std::env::var("VOX_PLOT_STEM").is_ok(), idx.get(file)) {
        (true, Some((dir, sc, _))) => load_stem(dir, *sc),
        _ => mix.clone(),
    };
    let d = feat::decimate(&shown.samples, shown.channels as usize, shown.sample_rate);
    let pw = feat::power_frames(&d.mid);
    let n = pw.len() / feat::BINS;
    let hop = feat::HOP as f64 / d.fs as f64;
    let mv = vocals::detect_mix(mix.view(), false);
    let sv = idx.get(file).map(|(dir, sc, lv)| {
        let st = load_stem(dir, *sc);
        let sd = feat::decimate(&st.samples, st.channels as usize, st.sample_rate);
        let b = feat::base(&sd, false);
        let (act, _) = vocals::stem_activity(&b, *lv);
        let on: Vec<f32> = (0..b.n).filter(|&t| act[t] > 0.3).map(|t| b.voicing[t]).collect();
        let off: Vec<f32> = (0..b.n).filter(|&t| act[t] <= 0.3 && b.energy_db[t] > -60.0).map(|t| b.voicing[t]).collect();
        let pc = |v: &[f32]| [0.1, 0.25, 0.5, 0.75, 0.9].map(|q| (summit_analysis::dsp::percentile(v, q) * 100.0).round() / 100.0);
        eprintln!("stem voicing on {:?} off {:?}  level p50 {:.1} p95 {:.1} rel {:?}", pc(&on), pc(&off), summit_analysis::dsp::percentile(&b.energy_db, 0.5), summit_analysis::dsp::percentile(&b.energy_db, 0.95), lv);
        vocals::detect_stem(st.view(), *lv)
    });
    let ref_db = {
        let e: Vec<f32> = pw.iter().step_by(7).map(|&x| 10.0 * (x + 1e-10).log10()).collect();
        summit_analysis::dsp::percentile(&e, 0.995)
    };
    let t0 = start.unwrap_or(0.0);
    let t1 = span.map(|s| t0 + s).unwrap_or(n as f64 * hop);
    let px_s = if span.is_some() { 0.02 } else { 0.1 };
    let w = ((t1 - t0) / px_s) as usize;
    let bins = (7000.0 / d.fs * feat::N_FFT as f32) as usize;
    let (bar, hgt) = (14usize, bins * 2);
    let h = hgt + 2 * bar + 4;
    let mut img = vec![[16u8, 16, 20]; w * h];
    let mut cols = vec![0f32; bins];
    for x in 0..w {
        let t = t0 + x as f64 * px_s;
        let f = ((t / hop) as usize).min(n.saturating_sub(1));
        for k in 0..bins {
            cols[k] = 10.0 * (pw[f * feat::BINS + k] + 1e-10).log10();
        }
        for k in 0..bins {
            let v = ((cols[k] - ref_db + 70.0) / 70.0).clamp(0.0, 1.0);
            let c = [(v * 230.0) as u8, (v * v * 200.0) as u8, (v.sqrt() * 120.0) as u8];
            for yy in 0..2 {
                img[(bar + 2 + hgt - 1 - (2 * k + yy)) * w + x] = c;
            }
        }
        // the 1-second ticks
        if ((t * 10.0).round() as i64) % 100 == 0 {
            for y in 0..3 {
                img[(bar + 2 + y) * w + x] = [200, 200, 200];
            }
        }
    }
    let colour = |k: vocals::VocalKind| match k {
        vocals::VocalKind::Lead => [80u8, 200, 255],
        vocals::VocalKind::Rap => [255, 170, 60],
        vocals::VocalKind::Spoken => [200, 120, 255],
        vocals::VocalKind::Backing => [120, 220, 140],
    };
    let mut draw = |spans: &[VocalSpan], y0: usize| {
        for s in spans {
            let a = ((s.start_ms / 1000.0 - t0) / px_s).max(0.0) as usize;
            let b = (((s.end_ms / 1000.0 - t0) / px_s).max(0.0) as usize).min(w);
            for x in a..b {
                if s.source == VocalSource::Mix && (x / 3) % 2 == 1 {
                    continue;
                }
                let c = colour(s.kind).map(|v| (v as f32 * s.confidence) as u8);
                for y in y0..y0 + bar {
                    img[y * w + x] = c;
                }
            }
        }
    };
    if let Some(sv) = &sv {
        draw(&sv.spans, 0);
    }
    draw(&mv.spans, bar + 4 + hgt);
    let mut buf = format!("P6\n{w} {h}\n255\n").into_bytes();
    for p in img {
        buf.extend_from_slice(&p);
    }
    std::fs::write(out, buf).expect("write");
    eprintln!("{out}: {w}x{h}, stem spans {}, mix spans {}", sv.map(|v| v.spans.len()).unwrap_or(0), mv.spans.len());
}
