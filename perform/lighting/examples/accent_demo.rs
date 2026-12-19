//! [accents] Evidence for accent punctuation (`src/accents/`). Nothing is sent anywhere.
//!
//! `accent_demo synth <outdir> [style] [venue]`
//!     The synthetic story track with off-beat stabs mixed into the audio at the fixture's accent
//!     times → `<outdir>/track.wav`, `analysis.json`, `accents.json`, `show.json` (Ideas on Auto),
//!     `show_plain.json` (the same without accents), and a report on stdout: the picks, the why,
//!     a timing table (accent ms vs cue ms vs the 16th grid), an ASCII strip of the rig every 10 ms
//!     around a few stabs, and the generation time.
//! `accent_demo show <analysis.json> <accents.json> <out show.json> [style] [venue]`
//!     A real track: its saved lighting analysis + the analysis layer's accents JSON → a show.
//! `accent_demo strip <show.json> <venue> <from_ms> <to_ms> [step_ms]`
//!     The ASCII strip of any show.
use perform_lighting::accents::{fixture, AccentSet};
use perform_lighting::analysis::{analyse_pcm, Analysis};
use perform_lighting::generate::{generate_with, GenParams};
use perform_lighting::ideas::IdeaParams;
use perform_lighting::render::PreparedShow;
use perform_lighting::show::{Effect, Look, Show};
use perform_lighting::venue::Venue;

/// Interleaved stereo f32 → 16-bit WAV.
fn write_wav(path: &std::path::Path, pcm: &[f32], sr: u32) {
    let n = pcm.len() as u32;
    let mut b = Vec::with_capacity(44 + pcm.len() * 2);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + n * 2).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&sr.to_le_bytes());
    b.extend_from_slice(&(sr * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(n * 2).to_le_bytes());
    for s in pcm {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, b).expect("write wav");
}

/// Mix a short bright chord stab (three detuned saws, fast decay) into `pcm` at `t_ms`.
fn add_stab(pcm: &mut [f32], sr: u32, t_ms: f64, dur_ms: f64, pitch_class: u8, gain: f32) {
    let i0 = (t_ms / 1000.0 * sr as f64) as usize;
    let n = ((dur_ms.max(90.0) * 1.6) / 1000.0 * sr as f64) as usize;
    let root = 440.0 * 2f64.powf((pitch_class as f64 - 9.0) / 12.0 + 1.0);
    for k in 0..n {
        if 2 * (i0 + k) + 1 >= pcm.len() {
            break;
        }
        let t = k as f64 / sr as f64;
        let env = (-t * 1000.0 / (dur_ms.max(60.0) * 0.45)).exp() * (t * 2000.0).min(1.0);
        let mut v = 0.0;
        for (m, det) in [(1.0, 0.0), (1.2599, 0.004), (1.4983, -0.003)] {
            let ph = (t * root * m * (1.0 + det)).fract();
            v += 2.0 * ph - 1.0;
        }
        let x = (v / 3.0 * env) as f32 * gain;
        pcm[2 * (i0 + k)] += x;
        pcm[2 * (i0 + k) + 1] += x;
    }
}

fn glyph(l: &Look) -> char {
    let i = l.intensity;
    if i < 0.04 {
        return '.';
    }
    let c = l.color;
    let white = c[3] > 120.0 || (c[0] > 180.0 && c[1] > 180.0 && c[2] > 180.0);
    let ch = if white {
        'w'
    } else if c[0] >= c[1] && c[0] >= c[2] {
        if c[1] > 0.45 * c[0] {
            'a'
        } else {
            'r'
        }
    } else if c[1] >= c[2] {
        'g'
    } else {
        'b'
    };
    if i > 0.7 {
        ch.to_ascii_uppercase()
    } else {
        ch
    }
}

fn strip(show: &Show, venue: &Venue, from_ms: f64, to_ms: f64, step: f64, marks: &[(f64, String)]) {
    let ps = PreparedShow::new(show.clone(), venue);
    let mut px = perform_lighting::pixels::render::RenderPx::new(venue);
    let mut out = vec![Look::DARK; venue.fixtures.len()];
    let wedges = venue.resolve_group("wedges");
    let bars = venue.resolve_group("bars");
    println!("   track ms    beat     wedges      bars (one column per bar; 4 rows of 4 segments, top first on pixel bars)");
    let mut t = from_ms;
    while t <= to_ms + 1e-9 {
        let beat = ps.compiled.beat_at(t);
        ps.eval(t, beat, &mut out);
        px.eval_deck(0, &ps, t, beat, &mut out);
        let w: String = wedges.iter().map(|&i| glyph(&out[i])).collect();
        let b: String = bars.iter().map(|&i| glyph(&out[i])).collect();
        let note: String = marks.iter().filter(|(m, _)| *m >= t - 1e-9 && *m < t + step).map(|(m, k)| format!("  ← {k} at {m:.1} ms")).collect();
        let on_beat = (beat - beat.round()).abs() * show.ms_per_beat() < step / 2.0;
        println!("  {t:9.1}  {beat:7.3}  {w}  {b}{}{note}", if on_beat { "  ┃ beat" } else { "" });
        t += step;
    }
}

fn report(a: &Analysis, set: &AccentSet, show: &Show) {
    let Some(rep) = &show.accents else {
        println!("no accents in this show: {:?}", show.ideas.as_ref().map(|i| &i.notes));
        return;
    };
    println!("accents: {} markers ({}), {} lit; flash gap ≥ {} ms", rep.total, rep.source, rep.treated, rep.flash_gap_ms);
    println!("why: {}", rep.why);
    println!("JA:  {}", rep.why_ja);
    if let Some(m) = &show.motif {
        println!("motif: {}", m.name);
    }
    if let Some(i) = &show.ideas {
        println!("ideas: {}", i.picked.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(" · "));
        if let Some(p) = i.picked.iter().find(|p| p.id == perform_lighting::accents::IDEA_ID) {
            println!("chip: {}", p.why);
        }
    }
    let mut kinds: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
    let mut skips: std::collections::BTreeMap<String, usize> = Default::default();
    for m in &rep.marks {
        let e = kinds.entry(m.kind.clone()).or_default();
        e.0 += 1;
        if !m.how.is_empty() {
            e.1 += 1;
        } else {
            *skips.entry(m.skip.clone()).or_default() += 1;
        }
    }
    println!("by kind (markers / lit): {}", kinds.iter().map(|(k, (n, l))| format!("{k} {n}/{l}")).collect::<Vec<_>>().join(", "));
    println!("left out: {}", skips.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", "));
    for (i, s) in show.sections.iter().enumerate() {
        if let Some(l) = rep.sections.get(i).filter(|l| !l.is_empty()) {
            println!("  {:<8} {:>5.1}–{:<5.1} s  {l}", s.label, show.to_ms(s.start) / 1000.0, show.to_ms(s.end) / 1000.0);
        }
    }
    // timing: the accent's analysis time vs the cue that lights it
    let cues: Vec<(f64, f64)> = show.tracks.iter().flat_map(|t| &t.cues).filter(|c| matches!(c.effect, Some(Effect::Accent(_)))).map(|c| (show.to_ms(c.start), show.to_ms(c.end))).collect();
    let mpb = show.ms_per_beat();
    let (mut worst, mut n, mut off16) = (0.0f64, 0, 0);
    println!("timing (first 12 lit):   accent ms      cue ms    error µs   beat phase   off the 16th grid");
    for (m, ac) in rep.marks.iter().zip(&set.accents).filter(|(m, _)| !m.how.is_empty()) {
        let near = cues.iter().flat_map(|(s, e)| [*s, *e]).min_by(|x, y| (x - ac.moment_ms()).abs().total_cmp(&(y - ac.moment_ms()).abs())).unwrap_or(f64::NAN);
        let d = (near - ac.moment_ms()).abs();
        worst = worst.max(d);
        let g16 = ((m.t * 4.0).round() / 4.0 - m.t).abs() * mpb;
        if g16 > 2.0 {
            off16 += 1;
        }
        if n < 12 {
            println!("  {:<12} {:>12.3} {:>11.3} {:>10.4}   {:>8.3}     {:>6.1} ms", m.how, ac.moment_ms(), near, d * 1000.0, m.phase, g16);
        }
        n += 1;
    }
    println!("timing: {n} lit accents, worst |cue − accent| = {:.6} ms; {off16} of them more than 2 ms off the 16th grid (so not quantised)", worst);
    let _ = a;
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(|s| s.as_str()) {
        Some("synth") if a.len() >= 3 => {
            let dir = std::path::PathBuf::from(&a[2]);
            std::fs::create_dir_all(&dir).expect("outdir");
            let style = a.get(3).map(|s| s.as_str()).unwrap_or("club");
            let sr = 44100;
            let (mut pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
            let mut an = analyse_pcm(&pcm, sr, bpm, off);
            an.track_id = "accent-demo".into();
            let mut set = fixture::offbeat_stabs(&an, 7);
            // STABS_BAND=low: the stab as a body sound → wedge-pair pings instead of bar dashes
            if std::env::var("STABS_BAND").as_deref() == Ok("low") {
                set.accents.iter_mut().filter(|x| x.group == 0).for_each(|x| x.band = perform_lighting::accents::Band::Low);
            }
            for ac in &set.accents {
                match ac.group {
                    0 => add_stab(&mut pcm, sr, ac.t_ms, ac.dur_ms, ac.pitch_class.unwrap_or(9), 0.22 * ac.strength),
                    1 => add_stab(&mut pcm, sr, ac.t_ms, ac.dur_ms, 4, 0.12 * ac.strength),
                    _ => {}
                }
            }
            let peak = pcm.iter().fold(0.0f32, |m, x| m.max(x.abs())).max(1e-6);
            if peak > 0.98 {
                pcm.iter_mut().for_each(|x| *x *= 0.98 / peak);
            }
            write_wav(&dir.join("track.wav"), &pcm, sr);
            std::fs::write(dir.join("analysis.json"), serde_json::to_string(&an).unwrap()).unwrap();
            std::fs::write(dir.join("accents.json"), serde_json::to_string(&set).unwrap()).unwrap();
            let mut p = GenParams::preset(style);
            p.ideas = IdeaParams::auto();
            p.accents.set = Some(set.clone());
            if let Ok(s) = std::env::var("SEED") {
                p.seed = s.parse().unwrap_or(1);
            }
            if let Ok(s) = std::env::var("SCHEME") {
                p.scheme = s;
            }
            if let Some(b) = std::env::var("BOLDNESS").ok().and_then(|s| s.parse().ok()) {
                p.ideas.boldness = b;
            }
            p.accents.safe = std::env::var("SAFE").is_ok();
            let mut show = generate_with(&an, &p);
            show.meta.title = Some("Accent demo (off-beat stabs)".into());
            std::fs::write(dir.join("show.json"), show.to_json()).unwrap();
            let mut q = p.clone();
            q.ideas.without = vec![perform_lighting::accents::IDEA_ID.into()];
            std::fs::write(dir.join("show_plain.json"), generate_with(&an, &q).to_json()).unwrap();
            println!("{} BPM, first downbeat {:.1} ms, {:.1} s; style {style}", an.bpm, an.beat_offset_ms, an.duration);
            report(&an, &set, &show);
            let mut ts: Vec<f64> = (0..25)
                .map(|_| {
                    let t = std::time::Instant::now();
                    let _ = generate_with(&an, &p);
                    t.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            ts.sort_by(|x, y| x.total_cmp(y));
            println!("generate with accents: median {:.2} ms, max {:.2} ms (25 runs)", ts[12], ts[24]);
            if let Some(v) = a.get(4).and_then(|v| Venue::load(v).ok()) {
                let rep = show.accents.as_ref().unwrap();
                let marks: Vec<(f64, String)> = rep.marks.iter().filter(|m| !m.how.is_empty()).map(|m| (m.ms, format!("{} → {}", m.kind, m.how))).collect();
                // one bar in the first groove with stabs, every 10 ms
                if let Some(first) = rep.groups.first().map(|g| g.first_s * 1000.0) {
                    let bar = 4.0 * show.ms_per_beat();
                    let from = show.to_ms((show.from_ms(first) / 4.0).floor() * 4.0) - 20.0;
                    println!("\none bar from the first stab, every 10 ms:");
                    strip(&show, &v, from, from + bar + 40.0, 10.0, &marks);
                }
            }
        }
        Some("show") if a.len() >= 5 => {
            let an: Analysis = serde_json::from_str(&std::fs::read_to_string(&a[2]).expect("analysis")).expect("analysis json");
            let mut set = AccentSet::from_json(&std::fs::read_to_string(&a[3]).expect("accents")).expect("accents json");
            if set.source.is_empty() {
                set.source = "analysis".into();
            }
            let mut p = GenParams::preset(a.get(5).map(|s| s.as_str()).unwrap_or("club"));
            p.ideas = IdeaParams::auto();
            p.accents.set = Some(set.clone());
            if let Some(b) = std::env::var("BOLDNESS").ok().and_then(|s| s.parse().ok()) {
                p.ideas.boldness = b;
            }
            p.accents.safe = std::env::var("SAFE").is_ok();
            let show = generate_with(&an, &p);
            std::fs::write(&a[4], show.to_json()).unwrap();
            println!("{} BPM, first downbeat {:.1} ms, {:.1} s", an.bpm, an.beat_offset_ms, an.duration);
            report(&an, &set, &show);
            if let Some(v) = a.get(6).and_then(|v| Venue::load(v).ok()) {
                let rep = show.accents.as_ref().unwrap();
                let marks: Vec<(f64, String)> = rep.marks.iter().filter(|m| !m.how.is_empty()).map(|m| (m.ms, format!("{} → {}", m.kind, m.how))).collect();
                if let Some(first) = rep.groups.first().map(|g| g.first_s * 1000.0) {
                    let bar = 4.0 * show.ms_per_beat();
                    let from = show.to_ms((show.from_ms(first) / 4.0).floor() * 4.0) - 20.0;
                    println!("\none bar from the first signature hit, every 10 ms:");
                    strip(&show, &v, from, from + bar + 40.0, 10.0, &marks);
                }
            }
        }
        Some("strip") if a.len() >= 6 => {
            let show = Show::from_json(&std::fs::read_to_string(&a[2]).expect("show")).expect("show json");
            let v = Venue::load(&a[3]).expect("venue");
            let marks: Vec<(f64, String)> = show.accents.as_ref().map(|r| r.marks.iter().filter(|m| !m.how.is_empty()).map(|m| (m.ms, format!("{} → {}", m.kind, m.how))).collect()).unwrap_or_default();
            strip(&show, &v, a[4].parse().unwrap(), a[5].parse().unwrap(), a.get(6).and_then(|s| s.parse().ok()).unwrap_or(10.0), &marks);
        }
        // `accent_demo cells <show.json> <venue> <ms>…`: every bar's segments (top first) at these times
        Some("cells") if a.len() >= 5 => {
            let show = Show::from_json(&std::fs::read_to_string(&a[2]).expect("show")).expect("show json");
            let v = Venue::load(&a[3]).expect("venue");
            let ps = PreparedShow::new(show.clone(), &v);
            let mut px = perform_lighting::pixels::render::RenderPx::new(&v);
            let mut out = vec![Look::DARK; v.fixtures.len()];
            let mut cells = vec![];
            for t in a[4..].iter().filter_map(|s| s.parse::<f64>().ok()) {
                let beat = ps.compiled.beat_at(t);
                ps.eval(t, beat, &mut out);
                px.eval_deck(0, &ps, t, beat, &mut out);
                px.deck_idle(1);
                px.mix(&[1.0, 0.0], &[out.clone(), out.clone()]);
                px.cells_into(&v, &out, &mut cells);
                println!("{t:.1} ms (beat {beat:.3})  wedges {}", v.resolve_group("wedges").iter().map(|&i| glyph(&out[i])).collect::<String>());
                let mut k = 0;
                let mut cols: Vec<String> = vec![];
                for (fi, f) in v.fixtures.iter().enumerate() {
                    let n = f.cells.max(1) as usize;
                    if v.resolve_group("bars").contains(&fi) {
                        cols.push(cells[k..k + n].iter().rev().map(glyph).collect());
                    }
                    k += n;
                }
                println!("  bars (segments top → bottom): {}", cols.join("  "));
            }
        }
        // `accent_demo pixel-venue`: save "MAIN (pixel bars)" beside MAIN in the lighting data dir
        // (use a scratch SUMMIT_LIGHTING_DIR), for the strips and the stage renders
        Some("pixel-venue") => {
            let v = perform_lighting::pixels::venue::pixel_bars_venue(&Venue::load("MAIN").expect("MAIN")).expect("pixel venue");
            println!("{}", v.save().expect("save").display());
        }
        _ => {
            eprintln!("accent_demo synth <outdir> [style] [venue]\naccent_demo show <analysis.json> <accents.json> <out show.json> [style] [venue]\naccent_demo strip <show.json> <venue> <from_ms> <to_ms> [step_ms]");
            std::process::exit(2);
        }
    }
}
