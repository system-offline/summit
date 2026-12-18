//! Batch-2 blocks on the synthetic story track (or a file): prints sections, traits and the
//! generator's reasons, writes `<outdir>/<name>.show.json` per block for `Summit --viz-show`.
//! `cargo run --release -p perform_lighting --example blocks2_story -- <outdir> [audio file] [style]`
use perform_lighting::analysis::analyse_pcm;
use perform_lighting::generate::{generate_with, GenParams};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(args.get(1).cloned().unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&out).unwrap();
    let t0 = std::time::Instant::now();
    let a = match args.get(2).filter(|s| !s.is_empty() && *s != "-") {
        Some(path) => {
            let req = perform_lighting::analysis::AnalysisRequest { track_id: "file".into(), path: path.clone(), bpm: 0.0, beat_offset_ms: 0.0, duration_ms: 0.0 };
            perform_lighting::analysis::analyze(&req, &|_| {}, &std::sync::atomic::AtomicBool::new(false)).unwrap()
        }
        None => {
            let sr = 22050;
            let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
            let mut a = analyse_pcm(&pcm, sr, bpm, off);
            a.track_id = "story".into();
            a
        }
    };
    let t_an = t0.elapsed().as_secs_f64() * 1000.0;
    let style = args.get(3).cloned().unwrap_or_else(|| "club".into());
    println!("{} BPM, analysis {:.0} ms (traits+timbre inside)", a.bpm, t_an);
    for (s, t) in a.sections.iter().zip(&a.traits) {
        println!(
            "{:?} bars {}..{} e {:.2} low {:.2} | motif {}{} sim {:.2} mode {:+.2} clar {:.2} tens {:.2} lead {:.2}{} flat {:.2}±{:.2} cent {:.2} kick {:.1} ons {:.1}",
            s.kind,
            (s.start_beat as i64 - a.downbeat_phase as i64) / 4,
            (s.end_beat as i64 - a.downbeat_phase as i64) / 4,
            s.energy,
            s.low,
            summit_analysis::dramaturgy::motif_letter(t.motif),
            t.occurrence,
            t.similarity,
            t.mode,
            t.key_clarity,
            t.tension,
            t.lead_score,
            if t.lead_alone { "*" } else { "" },
            t.flatness,
            t.flatness_sd,
            t.centroid_range,
            t.kick_density,
            t.onset_density
        );
    }
    let blocks = ["none", "leitmotif", "emotion", "listening_dark", "pianissimo", "timbre_light", "physics_body", "data_scroll", "ganzfeld", "contrast", "afterimage", "suggested", "restraint"];
    for b in blocks {
        let mut p = GenParams::preset(if b == "restraint" { "restraint" } else { &style });
        match b {
            "emotion" => p.emotion = 1.0,
            "suggested" => perform_lighting::blocks2::gen::use_suggested(&mut p),
            "none" | "restraint" => {}
            id => p.blocks2.set(id, true),
        }
        let t1 = std::time::Instant::now();
        let mut show = generate_with(&a, &p);
        let ms = t1.elapsed().as_secs_f64() * 1000.0;
        show.meta.track_id = format!("{}-{b}", a.track_id);
        println!("\n== {b} ({ms:.2} ms)");
        for l in show.blocks.iter().filter(|l| !matches!(l.block.as_str(), "emotional_temperature") || b == "emotion") {
            println!("  [{}] {:.0}..{:.0}: {}", l.block, l.start, l.end, l.why);
        }
        std::fs::write(out.join(format!("{b}.show.json")), show.to_json()).unwrap();
    }
}
