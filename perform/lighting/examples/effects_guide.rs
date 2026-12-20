//! [guide] Builds the effects guide's derived files (perform/lighting/src/guide.rs):
//!
//! `effects_guide md`                       perform/LIGHTING_EFFECTS_GUIDE.md from guide/effects.json
//! `effects_guide strips [id…]`             guide/strips/<id>.png: 16 frames of the rig per entry
//! `effects_guide tally <shows dir> [date]` guide/tally.json: generated saved shows per entry (read only)
//!
//! Strips render on the MAIN venue with pixel bars (10 wedges as the floor row, 5 bars of 16 segments
//! above), read back from the renderer: nothing is sent anywhere. PPM → PNG with `sips`.
use std::io::Write;
use std::sync::Arc;

use perform_lighting::analysis::{analyse_pcm_v3, Analysis};
use perform_lighting::generate::{generate_with, GenParams};
use perform_lighting::guide::{self, Entry};
use perform_lighting::motif::{self, Family, Motif, Shape, VarKind};
use perform_lighting::motion::gen::{Director, Move};
use perform_lighting::pixels::venue::pixel_bars_venue;
use perform_lighting::pixels::Pattern;
use perform_lighting::render::DeckShow;
use perform_lighting::show::*;
use perform_lighting::soundswitch::venues;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings, Venue};

const CELL: usize = 4;
const BARW: usize = 6;
const FW: usize = 108;
const FH: usize = 16 * CELL + 18;
const FRAMES: usize = 16;
const PER_ROW: usize = 8;

fn root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn frame(r: &Renderer, v: &Venue, img: &mut [[u8; 3]], w: usize, ox: usize, oy: usize) {
    let xs: Vec<f32> = v.fixtures.iter().map(|f| f.position.map(|p| p[0]).unwrap_or(0.0)).collect();
    let (lo, hi) = xs.iter().fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    let px_x = |fi: usize| 6 + (((xs[fi] - lo) / (hi - lo).max(1e-3)) * (FW - 12 - BARW) as f32) as usize;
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
            let y0 = oy + 16 * CELL + 6;
            for y in y0..y0 + 8 {
                for x in x0..x0 + BARW + 1 {
                    img[y * w + x] = p;
                }
            }
        }
    }
}

/// 16 frames from `from_ms`, `step` beats apart, two rows of 8.
fn sheet(show: &Show, v: &Venue, from_ms: f64, step: f64, out: &std::path::Path) {
    let rows = FRAMES.div_ceil(PER_ROW);
    let (w, h) = (PER_ROW * FW, rows * FH);
    let mut img = vec![[10u8, 10, 14]; w * h];
    let mut r = Renderer::new(v.clone());
    r.decks[0] = Some(DeckShow { show: Arc::new(r.prepare(show.clone())), gen: Some(1) });
    let set = Settings { autoloop: None, ..Default::default() };
    let bpm = if show.meta.bpm > 0.0 { show.meta.bpm } else { 120.0 };
    let off = show.meta.beat_offset_ms / 1000.0;
    for k in 0..FRAMES {
        let pos = from_ms / 1000.0 + k as f64 * step * 60.0 / bpm;
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: pos, rate: 1.0, volume: 1.0, bpm, beat_offset: off, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        // render a few ticks up to the frame so fades / pixel states settle
        for j in 0..3 {
            let d2 = DeckInput { position: pos - (2 - j) as f64 * 0.02, ..d.clone() };
            r.render(&MixInput { decks: perform_lighting::render::pad2([d2, DeckInput::default()]), crossfader: 0.0, published_at: 0.0 }, 1000.0 + k as f64 + j as f64 * 0.02, &set);
        }
        frame(&r, v, &mut img, w, (k % PER_ROW) * FW, (k / PER_ROW) * FH);
    }
    let ppm = out.with_extension("ppm");
    let mut f = std::fs::File::create(&ppm).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    for p in &img {
        f.write_all(p).unwrap();
    }
    drop(f);
    let ok = std::process::Command::new("sips").args(["-s", "format", "png"]).arg(&ppm).arg("--out").arg(out).output().map(|o| o.status.success()).unwrap_or(false);
    assert!(ok, "sips failed for {}", out.display());
    std::fs::remove_file(&ppm).ok();
}

fn story() -> Analysis {
    let sr = 22050;
    let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
    let mut a = analyse_pcm_v3(&pcm, sr, bpm, off);
    a.track_id = "guide".into();
    a
}

const PAL: [Color; 3] = [Color::rgb(255, 30, 0), Color::rgb(0, 60, 255), Color::rgb(255, 200, 0)];

fn beats_show(wedges: Vec<Cue>, bars: Vec<Cue>) -> Show {
    let mut s = Show::new(ShowMeta { track_id: "guide".into(), bpm: 120.0, generator: "effects_guide".into(), ..Default::default() });
    s.timebase = Timebase::Beats;
    s.tracks = vec![GroupTrack { group: "wedges".into(), cues: wedges }, GroupTrack { group: "bars".into(), cues: bars }];
    s
}

fn var_kind(s: &str) -> VarKind {
    serde_json::from_value(serde_json::Value::String(s.into())).unwrap_or(VarKind::Statement)
}

fn shape(s: &str) -> Shape {
    serde_json::from_value(serde_json::Value::String(s.into())).unwrap_or(Shape::Linear)
}

/// The motif's variation over 8 beats, from the generator's own `motif::looks`.
fn motif_show(v: &serde_json::Value) -> Show {
    let fam: Family = serde_json::from_value(v["family"].clone()).unwrap_or(Family::Chase);
    let sh = shape(v["shape"].as_str().unwrap_or("linear"));
    let kind = var_kind(v["var"].as_str().unwrap_or("statement"));
    let (soft, stagger) = match fam {
        Family::Chase => (0.15, 1.0),
        Family::Pulse => (0.55, 0.18),
        Family::Run => (2.5, 1.0),
        _ => (0.0, 1.0),
    };
    let m = Motif {
        family: fam,
        spatial: None,
        shape: sh,
        step_beats: if fam == Family::Wash { 8.0 } else { 1.0 },
        soft,
        stagger,
        lift: 0.12,
        anchor: PAL[0],
        colour: ("red".into(), String::new()),
        rhythm: ("on the beat", ""),
        px_peak: Pattern::Shockwave,
        px_calm: Pattern::Kaleido,
        why: String::new(),
        why_ja: String::new(),
    };
    let mut var = motif::demo_variation(kind);
    if kind == VarKind::Escalated {
        var.level = 2;
        var.colour = true;
    }
    let quant = |x: f32| x;
    let (mut wc, mut bc) = (vec![], vec![]);
    // one cue per 2 beats so a build develops across the strip
    for i in 0..4 {
        let f = (i as f32 + 0.5) / 4.0;
        let (prim, lv, bars, bl) = motif::looks(&m, &var, PAL, f, i % 2 == 1 && i >= 2, &quant);
        let (s, e) = (i as f64 * 2.0, i as f64 * 2.0 + 2.0);
        wc.push(Cue { start: s, end: e, color: PAL[0], intensity: lv.max(0.0), effect: Some(motif::effect(&m, prim, false)), ..Default::default() });
        bc.push(Cue { start: s, end: e, color: PAL[1], intensity: bl.max(0.0), effect: Some(motif::effect(&m, bars, true)), ..Default::default() });
    }
    beats_show(wc, bc)
}

fn move_show(v: &serde_json::Value) -> Show {
    let mv = Move::ALL.iter().copied().find(|m| Some(m.id()) == v["move"].as_str()).unwrap_or(Move::PingPong);
    let sh = shape(v["shape"].as_str().unwrap_or("linear"));
    let kind = var_kind(v["var"].as_str().unwrap_or("groove"));
    let (w, b, _) = Director::demo(sh).demo_cues(mv, kind, PAL, 0.0, 16.0, false);
    beats_show(w, b)
}

/// GenParams: the preset (`"preset"`, default club) with `set`'s dotted fields over it.
fn params(set: &serde_json::Value) -> GenParams {
    let preset = set.get("preset").and_then(|x| x.as_str()).unwrap_or("club");
    let mut j = serde_json::to_value(GenParams::preset(preset)).unwrap();
    if let Some(o) = set.as_object() {
        for (k, v) in o {
            if k == "preset" {
                continue;
            }
            let mut x = &mut j;
            let parts: Vec<&str> = k.split('.').collect();
            for p in &parts[..parts.len() - 1] {
                x = &mut x[*p];
            }
            x[parts[parts.len() - 1]] = v.clone();
        }
    }
    serde_json::from_value(j).expect("visual params")
}

/// (show, start in ms) for a `show` visual.
fn generated(a: &Analysis, v: &serde_json::Value) -> Option<(Show, f64)> {
    let p = params(&v["set"]);
    let s = generate_with(a, &p);
    let at = v["at"].as_str().unwrap_or("drop1");
    let nth = |k: SectionKind, n: usize| s.sections.iter().filter(|x| x.kind == k).nth(n - 1).map(|x| x.start);
    let t = match at {
        "drop1" => nth(SectionKind::Drop, 1).or_else(|| nth(SectionKind::Chorus, 1)),
        "drop2" => nth(SectionKind::Drop, 2).or_else(|| nth(SectionKind::Chorus, 2)),
        "build1" => nth(SectionKind::Build, 1),
        "break1" => nth(SectionKind::Break, 1),
        "intro" => s.sections.first().map(|x| x.start),
        "outro" => nth(SectionKind::Outro, 1).or_else(|| s.sections.last().map(|x| x.start)),
        "before_drop1" => nth(SectionKind::Drop, 1).map(|t| s.from_ms(s.to_ms(t) - 4.0 * 60000.0 / s.meta.bpm.max(1.0))),
        b if b.starts_with("block:") => s.blocks.iter().find(|x| x.block == b[6..]).map(|x| x.start),
        _ => None,
    }?;
    let ms = s.to_ms(t);
    Some((s, ms))
}

fn strips(only: &[String]) {
    let g = guide::load_file();
    let out = root().join("guide/strips");
    std::fs::create_dir_all(&out).unwrap();
    let b = std::fs::read(root().join("tests/data/SoundSwitchVenues.bin")).unwrap();
    let venue = pixel_bars_venue(&venues::import(&b, "MAIN", "strip").unwrap()).unwrap();
    let a = story();
    let want = |e: &Entry| only.is_empty() || only.iter().any(|o| o == &e.id);
    for e in g.entries.iter().filter(|e| want(e)) {
        let Some(v) = &e.visual else { continue };
        let png = out.join(format!("{}.png", e.id));
        let beats = v["beats"].as_f64().unwrap_or(8.0);
        let step = beats / FRAMES as f64;
        match v["kind"].as_str() {
            Some("motif") => sheet(&motif_show(v), &venue, 0.0, 0.5, &png),
            Some("move") => sheet(&move_show(v), &venue, 0.0, step, &png),
            // `"analysis": "<file>"` (an analysis saved by the app, read only) when the synthetic track has no
            // passage the effect needs
            Some("show") => match v["analysis"].as_str().map(|f| f.replace('~', &std::env::var("HOME").unwrap_or_default())).and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str::<Analysis>(&t).ok()).map(|x| generated(&x, v)).unwrap_or_else(|| generated(&a, v)) {
                Some((s, ms)) => sheet(&s, &venue, ms, step, &png),
                None => {
                    eprintln!("{}: nothing at {} (no strip)", e.id, v["at"]);
                    continue;
                }
            },
            k => {
                eprintln!("{}: unknown visual {k:?}", e.id);
                continue;
            }
        }
        println!("{}", png.display());
    }
}

fn tally(dir: &str, date: &str) {
    let g = guide::load_file();
    let mut t = guide::Tally { date: date.into(), ..Default::default() };
    for e in &g.entries {
        if !e.tally.is_empty() {
            t.counts.insert(e.id.clone(), 0);
        }
    }
    for f in std::fs::read_dir(dir).expect("shows dir").filter_map(|x| x.ok()) {
        let Ok(text) = std::fs::read_to_string(f.path()) else { continue };
        let Ok(s) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        if !guide::is_generated(&s) {
            continue;
        }
        t.shows += 1;
        for e in &g.entries {
            if !e.tally.is_empty() && e.tally.iter().any(|m| guide::matches(&s, m)) {
                *t.counts.get_mut(&e.id).unwrap() += 1;
            }
        }
    }
    std::fs::write(root().join("guide/tally.json"), serde_json::to_string_pretty(&t).unwrap() + "\n").unwrap();
    println!("{} generated shows", t.shows);
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(|s| s.as_str()) {
        Some("md") => {
            let md = guide::markdown(&guide::load_file(), &guide::tally_file(), "lighting/guide/strips/");
            std::fs::write(root().join("../LIGHTING_EFFECTS_GUIDE.md"), md).unwrap();
        }
        Some("strips") => strips(&a[1..]),
        // which saved analysis (read only) shows an entry's visual: `find <analysis dir> <entry id>`
        Some("find") => {
            let g = guide::load_file();
            let e = g.entries.iter().find(|e| e.id == a[2]).expect("entry");
            let v = e.visual.clone().expect("visual");
            let mut fs: Vec<_> = std::fs::read_dir(&a[1]).unwrap().filter_map(|x| x.ok()).map(|x| x.path()).collect();
            fs.sort();
            for f in fs {
                let Some(x) = std::fs::read_to_string(&f).ok().and_then(|t| serde_json::from_str::<Analysis>(&t).ok()) else { continue };
                if !x.sections.is_empty() && generated(&x, &v).is_some() {
                    println!("{}", f.display());
                }
            }
        }
        Some("tally") => tally(&a[1], a.get(2).map(|s| s.as_str()).unwrap_or("")),
        _ => eprintln!("effects_guide md | strips [id…] | tally <shows dir> [date]"),
    }
}
