//! Pixel bars: render cost per frame at 44 Hz (Renderer::render, no output), 8-ch MAIN vs the
//! 53-ch pixel venue, idle / pixel cues / live triggers. [pixels]
//! usage: cargo run --release --example pixels_cpu
use std::sync::Arc;
use std::time::Instant;

use perform_lighting::live::LiveCmd;
use perform_lighting::pixels::live::{PixelCmd, PxTrigger};
use perform_lighting::pixels::venue::pixel_bars_venue;
use perform_lighting::pixels::{Pattern, PixelFx};
use perform_lighting::render::DeckShow;
use perform_lighting::show::*;
use perform_lighting::soundswitch::venues;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings, Venue};

fn main_venue() -> Venue {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    venues::import(&b, "MAIN", "bench").unwrap()
}

fn input(t: f64) -> MixInput {
    let d = |p: f64| DeckInput { loaded: true, load_gen: 1, playing: true, position: p, rate: 1.0, volume: 1.0, bpm: 126.0, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
    MixInput { decks: perform_lighting::render::pad2([d(t), d(t + 30.0)]), crossfader: 0.5, published_at: 0.0 }
}

fn show(fx: Option<PixelFx>) -> Show {
    let mut s = Show::new(ShowMeta { track_id: "bench".into(), bpm: 126.0, generator: "bench".into(), ..Default::default() });
    s.timebase = Timebase::Beats;
    let wash = Cue { start: 0.0, end: 4000.0, color: Color::rgb(0, 80, 255), intensity: 0.8, effect: Some(Effect::Pulse { every_beats: 1.0, decay: 0.5, min: 0.1, spread: 0.0 }), ..Default::default() };
    s.tracks.push(GroupTrack { group: "wedges".into(), cues: vec![wash.clone()] });
    let bars = match fx {
        Some(fx) => Cue { start: 0.0, end: 4000.0, color: Color::rgb(255, 0, 80), intensity: 1.0, effect: Some(Effect::Pixel(Box::new(fx))), ..Default::default() },
        None => wash,
    };
    s.tracks.push(GroupTrack { group: "bars".into(), cues: vec![bars] });
    s
}

fn run(label: &str, v: &Venue, shows: [Option<Show>; 2], triggers: &[Pattern]) {
    let mut r = Renderer::new(v.clone());
    for (d, s) in shows.into_iter().enumerate() {
        if let Some(s) = s {
            let ps = Arc::new(r.prepare(s));
            r.decks[d] = Some(DeckShow { show: ps, gen: Some(1) });
        }
    }
    let set = Settings::default();
    let n = 44 * 30; // 30 s of frames
    let mut times = Vec::with_capacity(n);
    for k in 0..n {
        let t = 1.0 + k as f64 / 44.0;
        if k % 88 == 0 {
            for p in triggers {
                let mut tr = PxTrigger::signature(*p);
                tr.id = format!("{}{k}", p.name());
                r.command(LiveCmd::Pixel(PixelCmd::Trigger(tr)), t);
            }
        }
        let i = input(t);
        let t0 = Instant::now();
        std::hint::black_box(r.render(&i, t, &set));
        times.push(t0.elapsed().as_secs_f64() * 1e6);
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mean = times.iter().sum::<f64>() / n as f64;
    println!("{label:58} mean {mean:6.1} µs  p50 {:6.1}  p99 {:6.1}  max {:6.1}  ({:.3} % of one core at 44 Hz)", times[n / 2], times[n * 99 / 100], times[n - 1], mean * 44.0 / 1e4);
}

fn main() {
    let main = main_venue();
    let px = pixel_bars_venue(&main).unwrap();
    run("8-ch MAIN, autoloop (no shows)", &main, [None, None], &[]);
    run("pixel venue, autoloop (no shows)", &px, [None, None], &[]);
    run("8-ch MAIN, two plain shows", &main, [Some(show(None)), Some(show(None))], &[]);
    run("pixel venue, two plain shows (parity path)", &px, [Some(show(None)), Some(show(None))], &[]);
    for p in Pattern::ALL {
        run(&format!("pixel venue, two decks of {}", p.name()), &px, [Some(show(Some(PixelFx::preset(p)))), Some(show(Some(PixelFx::preset(Pattern::Waterfall))))], &[]);
    }
    run("8-ch MAIN, two decks of fire (column means)", &main, [Some(show(Some(PixelFx::preset(Pattern::Fire)))), Some(show(Some(PixelFx::preset(Pattern::Plasma))))], &[]);
    run("pixel venue, fire+plasma + shockwave/waterfall/bounce every 2 s", &px, [Some(show(Some(PixelFx::preset(Pattern::Fire)))), Some(show(Some(PixelFx::preset(Pattern::Plasma))))], &[Pattern::Shockwave, Pattern::Waterfall, Pattern::Bounce]);
}
