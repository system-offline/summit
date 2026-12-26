//! Dump generated shows (synthetic track, every style) + a sampled rig as JSON, for parity checks:
//! `blocks_dump <outdir>`.
fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("outdir"));
    std::fs::create_dir_all(&out).unwrap();
    let sr = 22050;
    let (pcm, bpm, off) = summit_analysis::sections::synth_track(sr);
    let a = perform_lighting::analysis::analyse_pcm(&pcm, sr, bpm, off);
    let (pcm2, bpm2, off2, _, _) = summit_analysis::events::events_test_track();
    let a2 = perform_lighting::analysis::analyse_pcm(&pcm2, 22050, bpm2, off2);
    for (name, an) in [("restraint", &a), ("restraint_events", &a2)] {
        // the retired Restraint style's blocks on the club preset
        let mut p = perform_lighting::generate::GenParams::preset("club");
        p.restraint = 0.7;
        p.blocks = perform_lighting::blocks::compose::BlockSet::restraint();
        if name == "restraint_events" {
            p.blocks.note_lights.on = true;
        }
        let t = std::time::Instant::now();
        let show = perform_lighting::generate::generate_with(an, &p);
        eprintln!("{name}: generate {:.2} ms, {} sections, {} block spans", t.elapsed().as_secs_f64() * 1e3, show.sections.len(), show.blocks.len());
        for b in &show.blocks {
            eprintln!("  [{:>6.1}..{:>6.1}] {:14} {}", b.start, b.end, b.block, b.why);
        }
        for n in &show.meta.notes {
            eprintln!("  note: {n}");
        }
        for s in &show.sections {
            eprintln!("  {:?} {:.0}..{:.0}: {}", s.kind, s.start, s.end, s.why);
        }
        std::fs::write(out.join(format!("{name}.show.json")), show.to_json()).unwrap();
    }
    for style in perform_lighting::generate::STYLES {
        let show = perform_lighting::generate::generate(&a, style);
        let p = perform_lighting::generate::GenParams::preset(style);
        let cs = perform_lighting::CompiledShow::new(show.clone());
        let mut rows = vec![];
        let mut t = 0.0;
        while t < a.duration_ms {
            let l = perform_lighting::generate::sample_rig(&cs, &p, 10, 5, t);
            rows.push(l.iter().map(|x| format!("{:.4}:{:.1},{:.1},{:.1},{:.1},{:.1}", x.intensity, x.color[0], x.color[1], x.color[2], x.color[3], x.color[4])).collect::<Vec<_>>().join(" "));
            t += 37.0;
        }
        let mut v: serde_json::Value = serde_json::from_str(&show.to_json()).unwrap();
        v["version"] = serde_json::json!(0); // compare content, not the schema number
        std::fs::write(out.join(format!("{style}.show.json")), serde_json::to_string_pretty(&v).unwrap()).unwrap();
        std::fs::write(out.join(format!("{style}.rig.txt")), rows.join("\n")).unwrap();
    }
}
