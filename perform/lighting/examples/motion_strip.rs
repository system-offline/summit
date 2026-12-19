//! [motion] Contact sheets of the rig over time (10 wedges as a floor row, 5 pixel bars above),
//! read back from the renderer. One PPM per sheet; nothing is sent anywhere.
//!
//! `motion_strip moves <outdir> [linear|centre_out|edges_in] [groove|statement|sparse|develop|escalated]`
//!     one sheet per move: 32 frames a quarter beat apart (8 beats), 16 per row
//! `motion_strip show <show.json> <out.ppm> <from beat> [beats=16] [step=0.25]`
use std::io::Write;
use std::sync::Arc;

use perform_lighting::motif::VarKind;
use perform_lighting::motion::gen::{Director, Move};
use perform_lighting::pixels::venue::pixel_bars_venue;
use perform_lighting::render::DeckShow;
use perform_lighting::show::*;
use perform_lighting::soundswitch::venues;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings, Venue};

const CELL: usize = 5;
const BARW: usize = 7;
const FW: usize = 132;
const FH: usize = 16 * CELL + 22;

fn frame(r: &Renderer, v: &Venue, img: &mut [[u8; 3]], w: usize, ox: usize, oy: usize) {
    let xs: Vec<f32> = v.fixtures.iter().map(|f| f.position.map(|p| p[0]).unwrap_or(0.0)).collect();
    let (lo, hi) = xs.iter().fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    let px_x = |fi: usize| 8 + (((xs[fi] - lo) / (hi - lo)) * (FW - 16 - BARW) as f32) as usize;
    let rgb = |l: &Look| {
        let i = l.intensity.clamp(0.0, 1.0);
        let (wh, am) = (l.color[3], l.color[4]);
        [(l.color[0] + wh + am).min(255.0) * i, (l.color[1] + wh + 0.75 * am).min(255.0) * i, (l.color[2] + wh).min(255.0) * i].map(|x| (255.0 * (x / 255.0).powf(0.6)) as u8)
    };
    for (fi, f) in v.fixtures.iter().enumerate() {
        let x0 = ox + px_x(fi);
        if f.kind == "bar" {
            let rg = r.px.map.range(fi);
            for c in 0..16 {
                let l = if rg.len() == 16 && !r.px.uniform { r.px.cells[rg.start + c] } else { r.looks[fi] };
                let p = rgb(&l);
                let y0 = oy + 2 + (15 - c) * CELL;
                for y in y0..y0 + CELL - 1 {
                    for x in x0..x0 + BARW {
                        img[y * w + x] = p;
                    }
                }
            }
        } else {
            let p = rgb(&r.looks[fi]);
            let y0 = oy + 16 * CELL + 8;
            for y in y0..y0 + 9 {
                for x in x0..x0 + BARW + 2 {
                    img[y * w + x] = p;
                }
            }
        }
    }
}

fn sheet(show: &Show, v: &Venue, from: f64, beats: f64, step: f64, out: &std::path::Path) {
    let n = (beats / step).round() as usize;
    let per_row = 16.min(n.max(1));
    let rows = n.div_ceil(per_row);
    let (w, h) = (per_row * FW, rows * FH);
    let mut img = vec![[10u8, 10, 14]; w * h];
    let mut r = Renderer::new(v.clone());
    r.decks[0] = Some(DeckShow { show: Arc::new(r.prepare(show.clone())), gen: Some(1) });
    let set = Settings { autoloop: None, ..Default::default() };
    let bpm = if show.meta.bpm > 0.0 { show.meta.bpm } else { 120.0 };
    let off = show.meta.beat_offset_ms / 1000.0;
    for k in 0..n {
        let pos = off + (from + k as f64 * step) * 60.0 / bpm;
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: pos, rate: 1.0, volume: 1.0, bpm, beat_offset: off, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        r.render(&MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.0, published_at: 0.0 }, 1000.0 + k as f64, &set);
        frame(&r, v, &mut img, w, (k % per_row) * FW, (k / per_row) * FH);
    }
    let mut f = std::fs::File::create(out).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    for p in &img {
        f.write_all(p).unwrap();
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    let v = pixel_bars_venue(&venues::import(&b, "MAIN", "strip").unwrap()).unwrap();
    match a.first().map(|s| s.as_str()) {
        Some("moves") => {
            let out = std::path::PathBuf::from(a.get(1).expect("outdir"));
            std::fs::create_dir_all(&out).unwrap();
            let shape = match a.get(2).map(|s| s.as_str()) {
                Some("centre_out") => perform_lighting::motif::Shape::CentreOut,
                Some("edges_in") => perform_lighting::motif::Shape::EdgesIn,
                _ => perform_lighting::motif::Shape::Linear,
            };
            let kind = match a.get(3).map(|s| s.as_str()) {
                Some("statement") => VarKind::Statement,
                Some("sparse") => VarKind::Sparse,
                Some("develop") => VarKind::Develop,
                Some("escalated") => VarKind::Escalated,
                _ => VarKind::Groove,
            };
            let d = Director::demo(shape);
            for mv in Move::ALL {
                let pal = [Color::rgb(255, 30, 0), Color::rgb(0, 60, 255), Color::rgb(255, 200, 0)];
                let (w, bars, why) = d.demo_cues(mv, kind, pal, 0.0, 32.0, false);
                let mut s = Show::new(ShowMeta { track_id: "m".into(), bpm: 120.0, generator: "motion_strip".into(), ..Default::default() });
                s.timebase = Timebase::Beats;
                s.tracks = vec![GroupTrack { group: "wedges".into(), cues: w }, GroupTrack { group: "bars".into(), cues: bars }];
                sheet(&s, &v, 0.0, 8.0, 0.25, &out.join(format!("{}.ppm", mv.id())));
                println!("{}: {why}", mv.id());
            }
        }
        // every move in turn in one show (close-up films): `demo <out.json> [beats each]`
        Some("demo") => {
            let each: f64 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(16.0);
            let pals = [
                [Color::rgb(255, 40, 0), Color::rgb(0, 70, 255), Color::rgb(255, 200, 0)],
                [Color::rgb(0, 200, 255), Color::rgb(255, 0, 140), Color::rgb(255, 255, 255)],
                [Color::rgb(255, 150, 0), Color::rgb(120, 0, 255), Color::rgb(0, 255, 120)],
            ];
            let mut s = Show::new(ShowMeta { track_id: "motion-demo".into(), title: Some("Motion close-ups".into()), bpm: 120.0, generator: "motion_strip".into(), venue: Some("MAIN (pixel bars)".into()), duration_ms: Move::ALL.len() as f64 * each * 500.0, ..Default::default() });
            s.timebase = Timebase::Beats;
            let (mut wc, mut bc) = (vec![], vec![]);
            for (i, mv) in Move::ALL.into_iter().enumerate() {
                let kind = match mv {
                    Move::Roll => VarKind::Develop,
                    Move::Bounce | Move::CentreOut | Move::OutsideIn => VarKind::Statement,
                    _ => VarKind::Groove,
                };
                let shape = if matches!(mv, Move::CentreOut | Move::Wave) { perform_lighting::motif::Shape::CentreOut } else { perform_lighting::motif::Shape::Linear };
                let t0 = i as f64 * each;
                let (w, b, why) = Director::demo(shape).demo_cues(mv, kind, pals[i % 3], t0, t0 + each, false);
                println!("{:>5.1} s  {}: {why}", t0 * 0.5, mv.id());
                wc.extend(w);
                bc.extend(b);
            }
            s.tracks = vec![GroupTrack { group: "wedges".into(), cues: wc }, GroupTrack { group: "bars".into(), cues: bc }];
            std::fs::write(&a[1], s.to_json()).unwrap();
        }
        Some("show") => {
            let show = Show::from_json(&std::fs::read_to_string(&a[1]).expect("show")).expect("show json");
            let from: f64 = a[3].parse().unwrap();
            let beats: f64 = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(16.0);
            let step: f64 = a.get(5).and_then(|s| s.parse().ok()).unwrap_or(0.25);
            sheet(&show, &v, from, beats, step, std::path::Path::new(&a[2]));
        }
        _ => eprintln!("motion_strip moves <outdir> [shape] [kind] | demo <out.json> [beats each] | show <show.json> <out.ppm> <from beat> [beats] [step]"),
    }
}
