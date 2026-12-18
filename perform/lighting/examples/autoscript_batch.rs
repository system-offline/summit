//! Batch auto-scripting for evaluation: `autoscript_batch <tracks.json> <outdir> [style] [threads]`.
//! tracks.json: [{"guid","path","bpm",...}]. Writes <outdir>/<guid>.analysis.json and .show.json,
//! <guid>.rig.json (10 + 5 fixtures rendered every 1/8 beat, for research/autoscript_eval/showeval.py),
//! and prints per-track decode/analysis timings. Music files are opened read-only.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use perform_lighting::analysis::{analyse_pcm, decode_file};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tracks: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(&args[0]).unwrap()).unwrap();
    let out = std::path::PathBuf::from(&args[1]);
    std::fs::create_dir_all(&out).unwrap();
    let style = args.get(2).cloned().unwrap_or_else(|| "club".into());
    let threads: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(8);
    let next = AtomicUsize::new(0);
    let cancel = AtomicBool::new(false);
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(t) = tracks.get(i) else { break };
                let guid = t["guid"].as_str().unwrap_or("x").to_string();
                let path = t["path"].as_str().unwrap_or("");
                let bpm = t["bpm"].as_f64().unwrap_or(0.0);
                let t0 = Instant::now();
                let (pcm, sr) = match decode_file(std::path::Path::new(path), &|_| {}, &cancel) {
                    Ok(x) => x,
                    Err(e) => {
                        println!("{guid} ERROR {e}");
                        continue;
                    }
                };
                let dec = t0.elapsed().as_secs_f64();
                let t1 = Instant::now();
                // no engine phase here: the analysis searches the whole beat (the app passes the
                // engine's phase, which is kept when the tempo needed no correction)
                let mut a = analyse_pcm(&pcm, sr, bpm, 0.0);
                let an = t1.elapsed().as_secs_f64();
                a.path = path.into();
                a.track_id = guid.clone();
                let show = perform_lighting::generate::generate(&a, &style);
                std::fs::write(out.join(format!("{guid}.analysis.json")), serde_json::to_string(&a).unwrap()).unwrap();
                std::fs::write(out.join(format!("{guid}.show.json")), show.to_json()).unwrap();
                // rendered rig (10 wedges + 5 bars) every 1/8 beat: [t_ms, [intensity×15], [rgb/64 ×15]]
                let params = perform_lighting::generate::GenParams::preset(&style);
                let cs = perform_lighting::CompiledShow::new(show.clone());
                let step = 60000.0 / a.bpm / 8.0;
                let mut rows = vec![];
                let mut t = 0.0;
                while t < a.duration_ms {
                    let looks = perform_lighting::generate::sample_rig(&cs, &params, 10, 5, t);
                    let i: Vec<f32> = looks.iter().map(|l| (l.intensity * 100.0).round() / 100.0).collect();
                    let c: Vec<[u8; 3]> = looks.iter().map(|l| [(l.color[0] / 64.0).round() as u8, (l.color[1] / 64.0).round() as u8, (l.color[2] / 64.0).round() as u8]).collect();
                    rows.push(serde_json::json!([t.round(), i, c]));
                    t += step;
                }
                std::fs::write(out.join(format!("{guid}.rig.json")), serde_json::to_string(&rows).unwrap()).unwrap();
                println!("{guid} {:.1}s decode {:.0}ms analysis {:.0}ms", a.duration, dec * 1e3, an * 1e3);
            });
        }
    });
}
