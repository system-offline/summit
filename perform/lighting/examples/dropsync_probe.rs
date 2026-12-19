//! [dropsync] Where do the lights fire against the audio? Generates a show through the real job
//! path (decode → analysis → drop anchors → generator → save) and steps it through the live
//! renderer at its frame rate around given audio times. Read-only on the music file; writes only
//! under SUMMIT_LIGHTING_DIR (required: a scratch copy) and the output folder. Nothing is sent.
//!
//! `dropsync_probe <track_id> <audio> <bpm> <venue> <params.json|style> <out dir> <tag> <probe_ms,…> [anchor_ms,…]`
//! Writes `<out>/<tag>.show.json` and `<out>/<tag>.csv` (probe, t_ms, show_ms, lit, level, r, g, b).
use std::sync::Arc;

use perform_lighting::analysis::AnalysisRequest;
use perform_lighting::dropsync::{self, DropAnchor, SyncHints};
use perform_lighting::jobs::Jobs;
use perform_lighting::render::DeckShow;
use perform_lighting::system::FPS;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings, Show, Venue};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 8 {
        eprintln!("dropsync_probe <track_id> <audio> <bpm> <venue> <params.json|style> <out dir> <tag> <probe_ms,…> [anchor_ms,…]");
        std::process::exit(2);
    }
    let dir = std::env::var("SUMMIT_LIGHTING_DIR").expect("set SUMMIT_LIGHTING_DIR to a scratch copy");
    assert!(!dir.contains("summit/data"), "not the user's lighting folder");
    let (id, audio, bpm, venue, style, out, tag) = (&a[0], &a[1], a[2].parse::<f64>().unwrap_or(0.0), &a[3], &a[4], &a[5], &a[6]);
    let list = |s: &str| -> Vec<f64> { s.split(',').filter_map(|x| x.trim().parse().ok()).collect() };
    let probes = list(&a[7]);
    let anchors = a.get(8).map(|s| list(s)).unwrap_or_default();
    let style = std::fs::read_to_string(style).unwrap_or_else(|_| style.clone());
    // hints as the app writes them before it generates
    dropsync::save_hints(id, &SyncHints { grid: None, drops: anchors.iter().map(|ms| DropAnchor { ms: *ms, from: "cue".into() }).collect() }).unwrap();
    let mut jobs = Jobs::new();
    let job = jobs.start(AnalysisRequest { track_id: id.clone(), path: audio.clone(), bpm, beat_offset_ms: 0.0, duration_ms: 0.0 }, style);
    let st = loop {
        let s = jobs.state(job).unwrap();
        if s.done {
            break s;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    if let Some(e) = st.error {
        panic!("generate: {e}");
    }
    let show = Show::load(id).expect("generated show");
    std::fs::create_dir_all(out).unwrap();
    std::fs::write(format!("{out}/{tag}.show.json"), show.to_json()).unwrap();
    eprintln!("{tag}: generated in {:.0} ms, bpm {:.2}, beat 0 at {:.1} ms, anchors {:?}", st.elapsed_ms, show.meta.bpm, show.meta.beat_offset_ms, show.sync.as_ref().map(|s| &s.anchors));
    for s in &show.sections {
        eprintln!("  {:>9.1} ms  beat {:>5.0}  {:?}  {}", show.to_ms(s.start), s.start, s.kind, s.label);
    }
    // the live path: deck position → Renderer::render, one frame at a time
    let venue = Venue::load(venue).expect("venue");
    let mut r = Renderer::new(venue);
    r.decks[0] = Some(DeckShow { show: Arc::new(r.prepare(show)), gen: Some(1) });
    let settings = Settings { autoloop: None, ..Default::default() };
    let frame = 1000.0 / FPS;
    let mut csv = String::from("probe,t_ms,show_ms,lit,level,r,g,b\n");
    for p in probes {
        let mut t = p - 3000.0;
        while t <= p + 3000.0 {
            let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: t / 1000.0, rate: 1.0, volume: 1.0, bpm, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
            r.render(&MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.0, published_at: 0.0 }, 0.0, &settings);
            let n = r.looks.len().max(1) as f32;
            let lit = r.looks.iter().filter(|l| l.intensity > 0.05).count();
            let level = r.looks.iter().map(|l| l.intensity).sum::<f32>() / n;
            let mut rgb = [0f32; 3];
            for l in &r.looks {
                // white / amber emitters fold into RGB for the strip
                rgb[0] += (l.color[0] + l.color[3] + l.color[4]).min(255.0) * l.intensity;
                rgb[1] += (l.color[1] + l.color[3] + 0.6 * l.color[4]).min(255.0) * l.intensity;
                rgb[2] += (l.color[2] + l.color[3]).min(255.0) * l.intensity;
            }
            csv.push_str(&format!("{p},{t:.2},{:.2},{lit},{level:.4},{:.1},{:.1},{:.1}\n", r.show_ms[0], rgb[0] / n, rgb[1] / n, rgb[2] / n));
            t += frame;
        }
    }
    std::fs::write(format!("{out}/{tag}.csv"), csv).unwrap();
}
