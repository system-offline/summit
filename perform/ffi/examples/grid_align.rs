//! [onebar] Do a deck's beats sit on the kicks? Measured on real tracks, with the engine's own decoder, grids and
//! sync, for two grid rules: "old" = the active row as stored (an imported BPM starts at 0:00), "new" = what
//! `app.perform_track` hands the deck. Works on a SCRATCH copy of the library; music files are only decoded; no
//! audio device is opened.
//!
//!   cargo run --release -p perform_ffi --features core --example grid_align -- /scratch/core.db [--n 200] [--pairs 40] [--why tempo] [--seed 1]
//!     [--disagree beats|bar|tempo|none --like <copy before>] [--dynamic]   imported tracks by what our analysis said;
//!                                  "old" = what the deck had before (its DYNAMIC grid with --dynamic)
//!     [--like /scratch/other.db]   pick the tracks by the other copy (the same ones before and after a change)
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::grid::{GridMode, GridSet};
use perform_engine::{Command, Track};
use std::sync::Arc;

const SR: u32 = 48000;

struct T {
    title: String,
    path: String,
    bpm: f64,
    old: String,
    new: String,
}

const HOP: f64 = 0.002;

/// How sharply the low band (below 130 Hz) rises, every 2 ms: a kick is a tall narrow spike, a held bass is not.
fn rises(mono: &[f32], sr: u32) -> Vec<f64> {
    let k = 1.0 - (-2.0 * std::f64::consts::PI * 130.0 / sr as f64).exp();
    let hop = sr as f64 * HOP; // not a whole number of samples at 44.1 kHz: cut by position, or the times drift
    let mut lp = [0f64; 3];
    let n = (mono.len() as f64 / hop) as usize;
    let mut env = Vec::with_capacity(n);
    for i in 0..n {
        let c = &mono[(i as f64 * hop) as usize..((i + 1) as f64 * hop) as usize];
        let mut e = 0.0;
        for &x in c {
            lp[0] += k * (x as f64 - lp[0]);
            lp[1] += k * (lp[0] - lp[1]);
            lp[2] += k * (lp[1] - lp[2]);
            e += lp[2] * lp[2];
        }
        env.push((e / c.len() as f64).sqrt());
    }
    let mean = |a: usize, b: usize| env[a..b].iter().sum::<f64>() / (b - a) as f64;
    (0..env.len()).map(|i| if i < 15 || i + 8 > env.len() { 0.0 } else { (mean(i, i + 8) - mean(i - 15, i)).max(0.0) }).collect()
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// The tallest bin's place when it stands out (three times the average), else None.
fn spike(v: &[f64]) -> Option<usize> {
    let k = (0..v.len()).max_by(|&a, &b| v[a].total_cmp(&v[b]))?;
    (v[k] > 3.0 * v.iter().sum::<f64>() / v.len() as f64 && v[k] > 0.0).then_some(k)
}

/// How late `rises` finds a kick, s: measured on a made one (a click into a 150 to 50 Hz sweep) at a known time.
fn detector_lag() -> f64 {
    let sr = 44100u32;
    let (mut ph, mut v) = (0f64, vec![0f32; sr as usize]);
    let at = sr as usize / 2;
    for i in at..at + sr as usize / 5 {
        let t = (i - at) as f64 / sr as f64;
        ph += 2.0 * std::f64::consts::PI * (50.0 + 100.0 * (-t / 0.03).exp()) / sr as f64;
        v[i] = (ph.sin() * (-t / 0.08).exp()) as f32;
    }
    let r = rises(&v, sr);
    (0..r.len()).max_by(|&a, &b| r[a].total_cmp(&r[b])).unwrap() as f64 * HOP - 0.5
}

/// Every 16 beats: how far the strongest repeating low hit is from the beat. (median |ms|, share of the windows
/// within 30 ms, median signed ms). Off-beat bass does not count: only the strongest place in the beat does.
fn fit(r: &[f64], grids: &str, secs: f64, lag: f64) -> Option<(f64, f64, f64)> {
    let set = GridSet::from_json(grids, SR).ok()?;
    let beats: Vec<f64> = set.get(set.mode.unwrap_or(GridMode::Static))?.beats_between(0.0, secs).iter().map(|b| b.0).collect();
    let mut d = vec![];
    for w in beats.chunks(17).filter(|w| w.len() == 17) {
        const N: usize = 100;
        let mut fold = [0f64; N];
        for p in w.windows(2) {
            for (i, f) in fold.iter_mut().enumerate() {
                let t = p[0] + (p[1] - p[0]) * (i as f64 / N as f64 - 0.5) + lag;
                *f += r.get((t / HOP).round().max(0.0) as usize).copied().unwrap_or(0.0);
            }
        }
        if let Some(i) = spike(&fold) {
            d.push((i as f64 / N as f64 - 0.5) * (w[16] - w[0]) / 16.0 * 1000.0);
        }
    }
    let side = median(&mut d.clone()); // + = the hits come after the beats
    let (m, near) = score(d.iter().map(|x| x.abs()).collect(), 4)?;
    Some((m, near, side))
}

fn score(mut d: Vec<f64>, least: usize) -> Option<(f64, f64)> {
    if d.len() < least {
        return None; // hardly any kicks
    }
    let near = d.iter().filter(|x| **x <= 30.0).count() as f64 / d.len() as f64;
    Some((median(&mut d), near))
}

fn cmd(h: &mut CoreHandle, c: Command) {
    h.command(c).unwrap();
}

/// Deck B synced to deck A for 40 s, both in STATIC: how far B's kicks are from A's, (median ms, share within 30 ms).
fn pair(a: &(Arc<Track>, &str), b: &(Arc<Track>, &str)) -> Option<(f64, f64)> {
    let (mut core, mut h) = Core::new(SR);
    core.set_measure(false);
    for (d, (t, g)) in [a, b].into_iter().enumerate() {
        h.send(Msg::Load { deck: d as u8, track: t.clone(), gen: d as u64 + 1 }).ok()?;
        h.send(Msg::Grids { deck: d as u8, gen: d as u64 + 1, grids: Arc::new(GridSet::from_json(g, SR).ok()?) }).ok()?;
    }
    let mut out = vec![0f32; 512];
    core.render(&mut out);
    cmd(&mut h, Command::Master { deck: 0 });
    for d in 0..2 {
        cmd(&mut h, Command::Seek { deck: d, seconds: 60.0 });
        cmd(&mut h, Command::Play { deck: d });
    }
    let (mut sa, mut sb) = (vec![0f32; 512], vec![0f32; 512]);
    let mut rec = [vec![], vec![]];
    let blocks = 45 * SR as usize / 256;
    for i in 0..blocks {
        if i == SR as usize / 256 {
            cmd(&mut h, Command::SyncMode { deck: 1, on: true });
        }
        core.render_with_stems(&mut out, Some(&mut [&mut sa[..], &mut sb[..]]));
        if i > 5 * SR as usize / 256 {
            for (r, s) in rec.iter_mut().zip([&sa, &sb]) {
                r.extend(s.chunks(2).map(|c| (c[0] + c[1]) * 0.5));
            }
        }
    }
    // every 4 s: the shift (within half a beat) at which B's low hits fall on A's
    let (ra, rb) = (rises(&rec[0], SR), rises(&rec[1], SR));
    let (win, half) = ((4.0 / HOP) as usize, (30.0 / a.0.bpm? / HOP) as i64);
    let mut d = vec![];
    let mut at = half as usize;
    while at + win + (half as usize) < ra.len().min(rb.len()) {
        let x: Vec<f64> = (-half..=half).map(|l| (0..win).map(|i| ra[at + i] * rb[(at as i64 + i as i64 + l) as usize]).sum()).collect();
        if let Some(k) = spike(&x) {
            d.push((k as f64 - half as f64).abs() * HOP * 1000.0);
        }
        at += win;
    }
    score(d, 3)
}

fn summary(name: &str, v: &[(f64, f64)]) {
    let mut m: Vec<f64> = v.iter().map(|x| x.0).collect();
    let good = v.iter().filter(|x| x.0 <= 20.0).count();
    println!("  {name}: median {:.0} ms, {:.0}% of windows within 30 ms, {good} of {} lined up (median within 20 ms)", median(&mut m), 100.0 * v.iter().map(|x| x.1).sum::<f64>() / v.len().max(1) as f64, v.len());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let num = |k: &str, d: usize| opt(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let db = args.first().expect("usage: grid_align <scratch core.db>");
    assert!(!db.contains("summit/data/"), "a scratch copy, not the real database");
    let why = opt("--why").unwrap_or("analyzed".into());
    let core = summit_core::Core::open(db).unwrap();
    let mut rows: Vec<(String, String)> = core
        .db
        .read(|c| Ok(c.prepare("SELECT uid, COALESCE(title, '') FROM tracks WHERE hidden = 0 ORDER BY uid")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?))
        .unwrap();
    let mut rng = 0x9e3779b97f4a7c15u64.wrapping_mul(num("--seed", 1) as u64 + 1);
    for i in (1..rows.len()).rev() {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rows.swap(i, (rng % (i as u64 + 1)) as usize);
    }
    let n = num("--n", 200);
    let like = opt("--like").map(|p| summit_core::Core::open(p).unwrap());
    let mut ts: Vec<T> = vec![];
    for (uid, title) in rows {
        let get = |c: &summit_core::Core| summit_core::api::call(c, "app.perform_track", &serde_json::json!({"id": uid})).unwrap();
        let p = get(like.as_ref().unwrap_or(&core));
        if let Some(want) = opt("--disagree") {
            let d: Option<Option<String>> = core.db.read(|c| Ok(c.prepare("SELECT json_extract(CAST(b.data AS TEXT), '$.disagree') FROM analysis_blobs b JOIN tracks t ON t.id = b.track_id WHERE t.uid = ? AND b.kind = 'grid_import'")?.query_map([&uid], |r| r.get(0))?.next().transpose()?)).unwrap();
            if d.map(|d| d.unwrap_or("none".into())) != Some(want) || p["exists"] != true {
                continue;
            }
            let mut old = p["grids"].clone();
            if args.iter().any(|a| a == "--dynamic") {
                if old["dynamic"].is_null() {
                    continue;
                }
                old["static"] = serde_json::Value::Null;
                old["mode"] = "dynamic".into();
            }
            ts.push(T { title, path: p["path"].as_str().unwrap_or("").into(), bpm: p["bpm"].as_f64().unwrap_or(0.0), old: old.to_string(), new: get(&core)["grids"].to_string() });
            if ts.len() == n {
                break;
            }
            continue;
        }
        let (g, bpm) = (&p["grids"], p["bpm"].as_f64().unwrap_or(0.0));
        // "tempo", "octave": every such track; "analyzed": the confident ones
        if p["exists"] != true || g["why"] != why.as_str() || (why == "analyzed" && g["check"] == true) || g["static"].is_null() || bpm <= 0.0 {
            continue;
        }
        let old = serde_json::json!({"static": {"bpm": bpm, "first_beat": 0.0, "beats_per_bar": 4, "markers": []}, "mode": "static"}).to_string();
        ts.push(T { title, path: p["path"].as_str().unwrap_or("").into(), bpm, old, new: if like.is_some() { get(&core)["grids"].to_string() } else { g.to_string() } });
        if ts.len() == n {
            break;
        }
    }
    let lag = detector_lag();
    println!("{} tracks, why = {why}; detector lag {:.0} ms (taken off)", ts.len(), lag * 1000.0);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out = std::sync::Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(t) = ts.get(i) else { break };
                let Ok(d) = summit_codec::decode_stereo(std::path::Path::new(&t.path)) else { continue };
                let mono: Vec<f32> = d.samples.chunks(2).map(|c| (c[0] + c[1]) * 0.5).collect();
                let k = rises(&mono, d.sample_rate);
                let secs = mono.len() as f64 / d.sample_rate as f64;
                if let (Some(a), Some(b)) = (fit(&k, &t.old, secs, lag), fit(&k, &t.new, secs, lag)) {
                    out.lock().unwrap().push((i, a, b));
                }
            });
        }
    });
    let mut r = out.into_inner().unwrap();
    r.sort_by_key(|x| x.0);
    println!("grid beats against kicks, {} tracks with enough kicks:", r.len());
    summary("old", &r.iter().map(|x| (x.1 .0, x.1 .1)).collect::<Vec<_>>());
    summary("new", &r.iter().map(|x| (x.2 .0, x.2 .1)).collect::<Vec<_>>());
    let mut side: Vec<f64> = r.iter().filter(|x| x.2 .0 < 60.0).map(|x| x.2 .2).collect();
    side.sort_by(f64::total_cmp);
    let q = |p: f64| side.get((side.len() as f64 * p) as usize).copied().unwrap_or(f64::NAN);
    println!("  new, tracks within 60 ms: hits after the beat by {:.0} / {:.0} / {:.0} ms (10th / 50th / 90th percentile)", q(0.1), q(0.5), q(0.9));
    println!("  better on {}, worse on {} (by more than 5 ms)", r.iter().filter(|x| x.2 .0 < x.1 .0 - 5.0).count(), r.iter().filter(|x| x.2 .0 > x.1 .0 + 5.0).count());
    if args.iter().any(|a| a == "--show") {
        for (i, a, b) in &r {
            println!("{:>4.0} ms {:>3.0}% -> {:>4.0} ms {:>3.0}%  {:.2}  {}", a.0, a.1 * 100.0, b.0, b.1 * 100.0, ts[*i].bpm, ts[*i].title);
        }
    }
    // two decks: neighbours in the shuffled list whose tempos are within 6 %
    let want = num("--pairs", 0);
    let mut res = vec![];
    let mut i = 0;
    while res.len() < want && i + 1 < r.len() {
        let (a, x) = (&ts[r[i].0], r[i].0);
        i += 1;
        let Some(b) = ts.iter().skip(x + 1).find(|b| (b.bpm / a.bpm - 1.0).abs() < 0.06) else { continue };
        let load = |t: &T| perform_engine::track::decode_file(std::path::Path::new(&t.path)).ok().and_then(|d| Track::from_decoded(d, SR, Some(t.bpm)).ok()).map(Arc::new);
        let (Some(ta), Some(tb)) = (load(a), load(b)) else { continue };
        let Some(old) = pair(&(ta.clone(), &a.old), &(tb.clone(), &b.old)) else { continue };
        let Some(new) = pair(&(ta, &a.new), &(tb, &b.new)) else { continue };
        res.push((old, new));
    }
    if want > 0 {
        println!("two synced decks, kick against kick, {} pairs:", res.len());
        summary("old", &res.iter().map(|x| x.0).collect::<Vec<_>>());
        summary("new", &res.iter().map(|x| x.1).collect::<Vec<_>>());
    }
}
