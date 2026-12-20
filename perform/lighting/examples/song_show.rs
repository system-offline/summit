//! Lab: the show a track gets, the way the generation job makes it (analysis → drop anchors → settle →
//! generate), with the structure model's frames from a lab cache instead of the app's provider, and the rig's
//! brightness around given moments (perform/SECTIONS_EVAL.md, "song form"). The music file is only decoded;
//! nothing is written but the files named on the command line; nothing is sent to any output.
//!
//! `song_show <audio> <bpm|0> <beat_offset_ms> [--frames FILE.mf] [--algo auto|analysis|model|v3|dsp4]
//!            [--params FILE.json] [--venue FILE.json] [--at s,s,…] [--show OUT.json] [--analysis OUT.json]
//!            [--curve OUT.tsv] [--strip OUT.json] [--id TRACK_ID]`

use std::sync::atomic::AtomicBool;

use perform_lighting::analysis::{analyse_with, decode_file};
use perform_lighting::render::PreparedShow;
use perform_lighting::show::Look;
use perform_lighting::venue::Venue;
use summit_analysis::sections::segment::{Algo, Options};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 {
        eprintln!("usage: song_show <audio> <bpm|0> <beat_offset_ms> [--frames F] [--algo A] [--params F] [--venue F] [--at s,…] [--show OUT] [--analysis OUT] [--curve OUT] [--id ID]");
        std::process::exit(2);
    }
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let path = &args[0];
    let bpm: f64 = args[1].parse().unwrap_or(0.0);
    let off: f64 = args[2].parse().unwrap_or(0.0);
    let frames = opt("--frames").and_then(|f| std::fs::read(f).ok()).and_then(|b| summit_analysis::sections_ml::ModelFrames::from_bytes(&b));
    let algo = opt("--algo").and_then(|s| Algo::parse(&s)).unwrap_or(if frames.is_some() { Algo::Auto } else { Algo::Analysis });
    let (pcm, sr) = decode_file(std::path::Path::new(path), &|_| {}, &AtomicBool::new(false)).expect("decode");
    let opts = Options { algo: Some(algo), model: frames.as_ref(), ..Default::default() };
    let mut a = analyse_with(&pcm, 2, sr, bpm, off / 1000.0, false, &opts);
    a.path = path.clone();
    a.track_id = opt("--id").unwrap_or_else(|| "lab".into());
    if let Some(rep) = a.fused.as_ref().filter(|r| r.sections.len() == a.sections.len()) {
        for (s, w) in a.sections.iter_mut().zip(&rep.sections) {
            s.reason = format!("{} · decided by {} ({:.0}%)", s.reason, w.method.label(), w.confidence * 100.0);
        }
    }
    if let Some(o) = opt("--analysis") {
        std::fs::write(o, serde_json::to_string(&a).unwrap()).unwrap();
    }
    // the job's `dropsync::before_generate`, without the app's hint sidecar
    let before: Vec<(f64, String)> = a.sections.iter().map(|s| (s.start, s.kind.as_str().to_string())).collect();
    let _ = perform_lighting::dropsync::apply_anchors(&mut a, &[]);
    let settled = perform_lighting::buildsync::settle(&mut a, &[]);
    let params = opt("--params").map(|f| std::fs::read_to_string(f).expect("params")).unwrap_or_else(|| "club".into());
    let show = perform_lighting::generate::generate(&a, &params);
    println!("bpm {:.2} offset {:.3}s downbeat phase {} | algo {} | model {} | form {}", a.bpm, a.beat_offset_ms / 1000.0, a.downbeat_phase, algo.as_str(), a.fused.as_ref().is_some_and(|r| r.model_used), a.fused.as_ref().map_or(String::new(), |r| format!("{:?} {:+.2}", r.form, r.form_score)));
    println!("sections (after settle; analysis start in brackets when it moved):");
    for (i, s) in a.sections.iter().enumerate() {
        let moved = before.get(i).filter(|b| (b.0 - s.start).abs() > 1e-3).map_or(String::new(), |b| format!(" [{:.2}]", b.0));
        println!("  {:7.2}-{:7.2}s {:>3} bars {:7} e={:.2}{}  {}", s.start, s.end, s.bars, s.kind.as_str(), s.energy, moved, s.reason.chars().take(150).collect::<String>());
    }
    println!("settled: {}", settled.len());
    if let Some(o) = opt("--show") {
        std::fs::write(o, show.to_json()).unwrap();
    }
    // the rig's output over time: mean over fixtures of intensity × the brightest colour channel
    let Some(vf) = opt("--venue") else { return };
    let venue = Venue::from_json(&std::fs::read_to_string(vf).expect("venue")).expect("venue json");
    let ps = PreparedShow::new(show.clone(), &venue);
    let mut out = vec![Look::DARK; venue.fixtures.len()];
    // per fixture, the six colour channels (R G B W A UV) and the intensity every 20 ms from 8 beats before to 16 beats after each moment
    if let Some(o) = opt("--strip") {
        let beat = 60.0 / a.bpm;
        let mut out2 = out.clone();
        let mut windows = vec![];
        for t in opt("--at").unwrap_or_default().split(',').filter_map(|x| x.trim().parse::<f64>().ok()) {
            let mut cols = vec![];
            let mut x = t - 8.0 * beat;
            while x < t + 16.0 * beat {
                ps.eval(x * 1000.0, ps.compiled.beat_at(x * 1000.0), &mut out2);
                cols.push(out2.iter().map(|l| [l.color[0], l.color[1], l.color[2], l.color[3], l.color[4], l.color[5], l.intensity]).collect::<Vec<_>>());
                x += 0.02;
            }
            windows.push(serde_json::json!({"t": t, "from": t - 8.0 * beat, "step": 0.02, "beat": beat, "cols": cols}));
        }
        let secs: Vec<_> = a.sections.iter().map(|s| serde_json::json!({"start": s.start, "end": s.end, "kind": s.kind.as_str()})).collect();
        std::fs::write(o, serde_json::to_string(&serde_json::json!({"windows": windows, "sections": secs, "fixtures": venue.fixtures.len()})).unwrap()).unwrap();
    }
    let mut level = |t_ms: f64| -> (f32, f32) {
        ps.eval(t_ms, ps.compiled.beat_at(t_ms), &mut out);
        let v: Vec<f32> = out.iter().map(|l| l.intensity * l.color.iter().cloned().fold(0.0, f32::max)).collect();
        let white = out.iter().map(|l| l.intensity * l.color[..3].iter().cloned().fold(1.0, f32::min)).sum::<f32>() / v.len().max(1) as f32;
        (v.iter().sum::<f32>() / v.len().max(1) as f32, white)
    };
    if let Some(o) = opt("--curve") {
        let mut s = String::from("t_s\tlevel\twhite\n");
        let mut t = 0.0;
        while t < a.duration * 1000.0 {
            let (l, w) = level(t);
            s += &format!("{:.3}\t{:.4}\t{:.4}\n", t / 1000.0, l, w);
            t += 20.0;
        }
        std::fs::write(o, s).unwrap();
    }
    let beat = 60.0 / a.bpm;
    for t in opt("--at").unwrap_or_default().split(',').filter_map(|x| x.trim().parse::<f64>().ok()) {
        // the 4 bars before, the beat before, the first beat, the 4 bars after
        let mean = |level: &mut dyn FnMut(f64) -> (f32, f32), a: f64, b: f64| {
            let n = ((b - a) / 0.02).max(1.0) as usize;
            let v: Vec<(f32, f32)> = (0..n).map(|i| level((a + (i as f64 + 0.5) * (b - a) / n as f64) * 1000.0)).collect();
            (v.iter().map(|x| x.0).sum::<f32>() / n as f32, v.iter().map(|x| x.1).fold(0.0, f32::max))
        };
        let b4 = mean(&mut level, t - 16.0 * beat, t - beat);
        let pre = mean(&mut level, t - beat, t - 0.02);
        let hit = mean(&mut level, t, t + beat);
        let aft = mean(&mut level, t + beat, t + 16.0 * beat);
        let sec = a.sections.iter().find(|s| s.start <= t + 0.05 && s.end > t + 0.05);
        let near = a.sections.iter().map(|s| s.start - t).min_by(|x, y| x.abs().total_cmp(&y.abs())).unwrap_or(0.0);
        println!("at {t:7.2}s: in {:7} | nearest section start {:+.2} beats | level 4 bars before {:.2}, beat before {:.2}, first beat {:.2} (white {:.2}), 4 bars after {:.2}", sec.map_or("-", |s| s.kind.as_str()), near / beat, b4.0, pre.0, hit.0, hit.1, aft.0);
    }
}
