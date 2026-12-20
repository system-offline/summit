//! Pixel bars: frame strips of every pattern, read back from the rendered DMX of the 53-ch venue
//! (dimmer × cell RGB per bar; wedges as a floor row). Writes one PPM per pattern + an index PPM
//! (rows = patterns, columns = frames) into <outdir>. [pixels]
//! usage: cargo run --release --example pixels_strip -- <outdir> [frames] [step_beats]
use std::io::Write;
use std::sync::Arc;

use perform_lighting::live::LiveCmd;
use perform_lighting::pixels::live::{PixelCmd, PxTrigger};
use perform_lighting::pixels::venue::pixel_bars_venue;
use perform_lighting::pixels::{Pattern, PixelFx};
use perform_lighting::render::DeckShow;
use perform_lighting::show::*;
use perform_lighting::soundswitch::venues;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings, Venue};

const CELL: usize = 6; // px per cell (height)
const BARW: usize = 8;
const GAP: usize = 10;
const PAD: usize = 4;

fn input(t: f64) -> MixInput {
    let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: t, rate: 1.0, volume: 1.0, bpm: 120.0, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
    MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.0, published_at: 0.0 }
}

/// One frame as an RGB image: bars left → right by stage x, cell 0 at the bottom; wedges below.
fn frame(r: &Renderer, v: &Venue, bars: &[usize], wedges: &[usize]) -> (usize, usize, Vec<[u8; 3]>) {
    let w = PAD * 2 + bars.len() * BARW + (bars.len() - 1) * GAP;
    let h = PAD * 2 + 16 * CELL + 2 + 4;
    let mut img = vec![[8u8, 8, 12]; w * h];
    for (j, &fi) in bars.iter().enumerate() {
        let f = &v.fixtures[fi];
        let u = &r.universes.iter().find(|(n, _)| *n == f.universe).unwrap().1;
        let a = f.address as usize - 1;
        let dim = u[a] as f32 / 255.0;
        for c in 0..16 {
            let px = [u[a + 1 + 3 * c], u[a + 2 + 3 * c], u[a + 3 + 3 * c]].map(|x| (x as f32 * dim).round() as u8);
            let y0 = PAD + (15 - c) * CELL;
            for y in y0..y0 + CELL - 1 {
                for x in 0..BARW {
                    img[y * w + PAD + j * (BARW + GAP) + x] = px;
                }
            }
        }
    }
    // wedges: a floor row of 10 dots spread across the width
    let y = PAD + 16 * CELL + 2;
    for (k, &fi) in wedges.iter().enumerate() {
        let l = r.looks[fi];
        let px = [0, 1, 2].map(|i| (l.color[i] * l.intensity).round().clamp(0.0, 255.0) as u8);
        let x0 = PAD + k * (w - 2 * PAD) / wedges.len();
        for yy in y..y + 3 {
            for x in x0..x0 + 3 {
                img[yy * w + x] = px;
            }
        }
    }
    (w, h, img)
}

fn write_ppm(path: &std::path::Path, w: usize, h: usize, img: &[[u8; 3]]) {
    let mut f = std::fs::File::create(path).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    for p in img {
        f.write_all(p).unwrap();
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(a.get(1).expect("outdir"));
    let n: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(12);
    let step: f64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(0.5);
    std::fs::create_dir_all(&out).unwrap();
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    let v = pixel_bars_venue(&venues::import(&b, "MAIN", "strip").unwrap()).unwrap();
    let mut bars = v.resolve_group("bars");
    bars.sort_by(|&x, &y| v.fixtures[x].position.map(|p| p[0]).unwrap_or(0.0).partial_cmp(&v.fixtures[y].position.map(|p| p[0]).unwrap_or(0.0)).unwrap());
    let wedges = v.resolve_group("wedges");
    let set = Settings { autoloop: None, ..Default::default() };
    let mut rows: Vec<(usize, usize, Vec<[u8; 3]>)> = vec![];
    // patterns as show cues on the bars, then the three live triggers over a dark rig
    let mut cases: Vec<(String, Option<Pattern>, Option<Pattern>)> = Pattern::ALL.iter().map(|p| (p.name().to_string(), Some(*p), None)).collect();
    for p in [Pattern::Shockwave, Pattern::Waterfall, Pattern::Bounce] {
        cases.push((format!("live_{}", p.name()), None, Some(p)));
    }
    for (name, cue, trig) in &cases {
        let mut r = Renderer::new(v.clone());
        if let Some(p) = cue {
            let mut s = Show::new(ShowMeta { track_id: "strip".into(), bpm: 120.0, generator: "strip".into(), ..Default::default() });
            s.timebase = Timebase::Beats;
            let fx = PixelFx::preset(*p);
            s.tracks.push(GroupTrack { group: "bars".into(), cues: vec![Cue { start: 0.0, end: 64.0, color: Color::rgb(255, 0, 90), intensity: 1.0, effect: Some(Effect::Pixel(Box::new(fx))), ..Default::default() }] });
            let ps = Arc::new(r.prepare(s));
            r.decks[0] = Some(DeckShow { show: ps, gen: Some(1) });
        }
        if let Some(p) = trig {
            r.render(&input(0.0), 0.0, &set);
            r.command(LiveCmd::Pixel(PixelCmd::Trigger(PxTrigger::signature(*p))), 0.0);
        }
        let mut frames = vec![];
        // render continuously at 44 Hz (live triggers advance per frame), sample every `step` beats
        let (mut t, mut next) = (0.0f64, 0.25 * step);
        while frames.len() < n {
            t += 1.0 / 44.0;
            r.render(&input(t), t, &set);
            if t * 2.0 >= next {
                frames.push(frame(&r, &v, &bars, &wedges));
                next += step;
            }
        }
        let (fw, fh) = (frames[0].0, frames[0].1);
        let w = fw * n + (n - 1) * 2;
        let mut img = vec![[40u8, 40, 48]; w * fh];
        for (k, (_, _, f)) in frames.iter().enumerate() {
            for y in 0..fh {
                for x in 0..fw {
                    img[y * w + k * (fw + 2) + x] = f[y * fw + x];
                }
            }
        }
        write_ppm(&out.join(format!("{name}.ppm")), w, fh, &img);
        rows.push((w, fh, img));
        println!("{name}");
    }
    let (w, fh) = (rows[0].0, rows[0].1);
    let h = rows.len() * (fh + 3);
    let mut all = vec![[0u8, 0, 0]; w * h];
    for (i, (_, _, img)) in rows.iter().enumerate() {
        for y in 0..fh {
            all[(i * (fh + 3) + y) * w..(i * (fh + 3) + y) * w + w].copy_from_slice(&img[y * w..y * w + w]);
        }
    }
    write_ppm(&out.join("index.ppm"), w, h, &all);
}
