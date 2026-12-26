//! Lab (lighting audit): the whole song's show as the renderer plays it, for `tools/audit/`. Same pipeline
//! as `song_show` (analysis → drop anchors → settle → generate), then `strip::render_strip` over the entire
//! track. The music file is only decoded; nothing is written but the files in OUT_DIR.
//!
//! `song_strip <audio> <bpm|0> <beat_offset_ms> --venue FILE.json --out OUT_DIR [--params FILE.json] [--fps 50] [--id ID]`
//!
//! Writes `OUT_DIR/strip.rgb` (row-major: fixture × sample × RGB u8, colour × intensity as the timeline
//! lanes draw it), `OUT_DIR/meta.json` (fps, samples, bpm, offset, settled sections, fixtures with kind and
//! x) and `OUT_DIR/show.json`.

use std::sync::atomic::AtomicBool;

use perform_lighting::analysis::{analyse_with, decode_file};
use perform_lighting::strip::render_strip;
use perform_lighting::venue::Venue;
use summit_analysis::sections::segment::{Algo, Options};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let (Some(vf), Some(out)) = (opt("--venue"), opt("--out")) else {
        eprintln!("usage: song_strip <audio> <bpm|0> <beat_offset_ms> --venue F --out DIR [--params F] [--fps 50] [--id ID]");
        std::process::exit(2);
    };
    let path = &args[0];
    let bpm: f64 = args[1].parse().unwrap_or(0.0);
    let off: f64 = args[2].parse().unwrap_or(0.0);
    let fps: f64 = opt("--fps").and_then(|s| s.parse().ok()).unwrap_or(50.0);
    let (pcm, sr) = decode_file(std::path::Path::new(path), &|_| {}, &AtomicBool::new(false)).expect("decode");
    let opts = Options { algo: Some(Algo::Analysis), ..Default::default() };
    let mut a = analyse_with(&pcm, 2, sr, bpm, off / 1000.0, false, &opts);
    a.path = path.clone();
    a.track_id = opt("--id").unwrap_or_else(|| "lab".into());
    let _ = perform_lighting::dropsync::apply_anchors(&mut a, &[]);
    let _ = perform_lighting::buildsync::settle(&mut a, &[]);
    let params = opt("--params").map(|f| std::fs::read_to_string(f).expect("params")).unwrap_or_else(|| "club".into());
    let show = perform_lighting::generate::generate(&a, &params);
    let venue = Venue::from_json(&std::fs::read_to_string(vf).expect("venue")).expect("venue json");
    let st = render_strip(&show, &venue, fps);
    let dir = std::path::Path::new(&out);
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("strip.rgb"), &st.rgb).unwrap();
    std::fs::write(dir.join("show.json"), show.to_json()).unwrap();
    let secs: Vec<_> = a.sections.iter().map(|s| serde_json::json!({"start": s.start, "end": s.end, "kind": s.kind.as_str(), "bars": s.bars, "energy": s.energy})).collect();
    let fixtures: Vec<_> = venue
        .fixtures
        .iter()
        .map(|f| serde_json::json!({"id": f.id, "name": f.name, "kind": f.kind, "x": f.position.map_or(0.0, |p| p[0])}))
        .collect();
    let meta = serde_json::json!({
        "audio": path, "fps": st.fps, "start_s": st.start_s, "samples": st.samples, "bpm": a.bpm,
        "beat_offset_s": a.beat_offset_ms / 1000.0, "downbeat_phase": a.downbeat_phase, "duration_s": a.duration_ms / 1000.0,
        "sections": secs, "fixtures": fixtures,
    });
    std::fs::write(dir.join("meta.json"), serde_json::to_string_pretty(&meta).unwrap()).unwrap();
    println!("{} samples @ {} fps, {} fixtures, {} sections → {}", st.samples, st.fps, st.fixtures.len(), a.sections.len(), out);
}
