//! Dump generated shows (synthetic track, every style) + a sampled rig as JSON, for parity checks:
//! `blocks_dump <outdir>`.
fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("outdir"));
    std::fs::create_dir_all(&out).unwrap();
    let sr = 22050;
    let (pcm, bpm, off) = summit_analysis::sections::synth_track(sr);
    let a = perform_lighting::analysis::analyse_pcm(&pcm, sr, bpm, off);
    for style in ["club", "chill", "party", "big_room"] {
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
