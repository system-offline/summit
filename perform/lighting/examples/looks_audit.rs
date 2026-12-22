//! Lab: generate shows from the cached analyses (read-only), render them as the renderer plays them on a
//! venue, and measure what the audience would see. Nothing is sent to any output.
//!
//! `looks_audit <params.json | style> <venue.json> <out dir | -> <analysis.json>…`
//!
//! Per show one line of numbers, plus (with an out dir) `<id>.ppm`: one row block per fixture (wedges on top,
//! bars below), time left to right, 6 px a second, sections marked on top.
use perform_lighting::analysis::Analysis;
use perform_lighting::show::SectionKind as K;
use perform_lighting::strip::render_strip;
use perform_lighting::venue::Venue;

const FPS: f64 = 44.0;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 4 {
        eprintln!("looks_audit <params.json|style> <venue.json> <out dir|-> <analysis.json>…");
        std::process::exit(2);
    }
    let params = std::fs::read_to_string(&a[0]).unwrap_or_else(|_| a[0].clone());
    let venue = Venue::from_json(&std::fs::read_to_string(&a[1]).expect("venue")).expect("venue json");
    let verbose = std::env::var("VERBOSE").is_ok();
    println!("{:16} {:>5} {:>5} {:>5} {:>5} {:>6} {:>6} {:>6} {:>6} {:>6} {:>5}", "track", "drop", "groov", "break", "build", "d/pre", "ramp", "pastel", "flash", "same", "gen");
    for f in &a[3..] {
        let Ok(an) = serde_json::from_str::<Analysis>(&std::fs::read_to_string(f).unwrap_or_default()) else { continue };
        let mut an = an;
        // as the job does
        let _ = perform_lighting::dropsync::apply_anchors(&mut an, &[]);
        let _ = perform_lighting::buildsync::settle(&mut an, &[]);
        let t0 = std::time::Instant::now();
        let show = perform_lighting::generate::generate(&an, &params);
        let gen_ms = t0.elapsed().as_secs_f64() * 1e3;
        let t0 = std::time::Instant::now();
        let s = render_strip(&show, &venue, FPS);
        // (evaluation of the whole rig, one core)
        let frame_us = t0.elapsed().as_secs_f64() * 1e6 / s.samples.max(1) as f64;
        let nf = venue.fixtures.len();
        let px = |fx: usize, k: usize| {
            let o = (fx * s.samples + k) * 3;
            [s.rgb[o] as f32 / 255.0, s.rgb[o + 1] as f32 / 255.0, s.rgb[o + 2] as f32 / 255.0]
        };
        let mx = |c: [f32; 3]| c[0].max(c[1]).max(c[2]);
        let level: Vec<f32> = (0..s.samples).map(|k| (0..nf).map(|f| mx(px(f, k))).sum::<f32>() / nf as f32).collect();
        let mean = |t0: f64, t1: f64| {
            let (a, b) = (((t0 * FPS) as usize).min(level.len()), ((t1 * FPS) as usize).min(level.len()));
            if b > a { level[a..b].iter().sum::<f32>() / (b - a) as f32 } else { 0.0 }
        };
        let sec_t: Vec<(f64, f64, K)> = show.sections.iter().map(|x| ((show.to_ms(x.start) / 1e3).max(0.0), show.to_ms(x.end) / 1e3, x.kind)).collect();
        let spb = 60.0 / show.meta.bpm.max(1.0);
        let avg = |ks: &[K]| {
            let v: Vec<f32> = sec_t.iter().filter(|x| ks.contains(&x.2)).map(|x| mean(x.0, x.1)).collect();
            if v.is_empty() { f32::NAN } else { v.iter().sum::<f32>() / v.len() as f32 }
        };
        // the drop's first 4 bars against the 4 bars before (its last beat left out), and a build's last quarter over its first
        let (mut dp, mut ramp) = (vec![], vec![]);
        for (i, x) in sec_t.iter().enumerate() {
            if matches!(x.2, K::Drop | K::Chorus) && i > 0 {
                dp.push(mean(x.0 + spb, x.0 + 16.0 * spb) / mean(x.0 - 16.0 * spb, x.0 - spb).max(0.02));
            }
            if x.2 == K::Build {
                let l = x.1 - x.0;
                ramp.push(mean(x.1 - 0.25 * l - spb, x.1 - spb) / mean(x.0, x.0 + 0.25 * l).max(0.02));
            }
        }
        let m = |v: &[f32]| if v.is_empty() { f32::NAN } else { v.iter().sum::<f32>() / v.len() as f32 };
        // light that is neither a saturated hue nor white
        let (mut past, mut tot) = (0.0f32, 0.0f32);
        for k in 0..s.samples {
            for fx in 0..nf {
                let c = px(fx, k);
                let h = mx(c);
                if h > 0.05 {
                    let sat = c[0].min(c[1]).min(c[2]) / h;
                    tot += h;
                    if (0.22..0.8).contains(&sat) {
                        past += h;
                    }
                }
            }
        }
        // flashes a second: up-steps of the whole rig (≥ 0.4 within 2 frames), worst second
        let ups: Vec<usize> = (2..s.samples).filter(|&k| level[k] - level[k - 2] >= 0.4 && level[k - 1] - level[k - 2] >= 0.2).collect();
        let worst = ups.iter().map(|&u| ups.iter().filter(|&&v| v >= u && v < u + FPS as usize).count()).max().unwrap_or(0);
        let strobed = ups.len();
        // how alike the drops / choruses look: correlation of the first 16 beats' fixture pictures
        let pic = |t: f64| -> Vec<f32> { (0..64).flat_map(|j| (0..nf).flat_map(move |fx| [(fx, j)])).flat_map(|(fx, j)| px(fx, (((t + (j as f64 + 0.5) * 0.25 * spb + 2.0 * spb) * FPS) as usize).min(s.samples - 1))).collect() };
        let peaks: Vec<Vec<f32>> = sec_t.iter().filter(|x| matches!(x.2, K::Drop | K::Chorus)).map(|x| pic(x.0)).collect();
        let mut same = vec![];
        for i in 0..peaks.len() {
            for j in i + 1..peaks.len() {
                let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
                same.push(dot(&peaks[i], &peaks[j]) / (dot(&peaks[i], &peaks[i]) * dot(&peaks[j], &peaks[j])).sqrt().max(1e-6));
            }
        }
        // [looks] how alike each section is to the one before: correlation of their fixture pictures (what moves,
        // not how bright), mean over the track
        let shape = |t: f64| { let mut v = pic(t); let m = v.iter().sum::<f32>() / v.len() as f32; v.iter_mut().for_each(|x| *x -= m); v };
        let looks: Vec<Vec<f32>> = sec_t.iter().filter(|x| x.1 - x.0 >= 18.0 * spb).map(|x| shape(x.0)).filter(|v| v.iter().any(|x| x.abs() > 0.02)).collect();
        let near: Vec<f32> = looks.windows(2).map(|w| { let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>(); (dot(&w[0], &w[1]) / (dot(&w[0], &w[0]) * dot(&w[1], &w[1])).sqrt().max(1e-6)).max(0.0) }).collect();
        println!("next {:.3}", m(&near));
        // [looks] the hue most of the light has: over the song, on its first and on its last peak
        let lead = |t0: f64, t1: f64| {
            let mut w = [0.0f32; 9];
            for k in (((t0 * FPS) as usize)..((t1 * FPS) as usize).min(s.samples)).step_by(3) {
                for fx in 0..nf {
                    let c = px(fx, k);
                    let (h, sat, v) = perform_lighting::schemes::hsv(c);
                    let i = if sat < 0.35 { 8 } else { [15.0, 50.0, 70.0, 155.0, 200.0, 252.0, 290.0, 345.0].iter().position(|e| h * 360.0 < *e).unwrap_or(0) };
                    w[i] += v;
                }
            }
            let i = (0..9).max_by(|a, b| w[*a].total_cmp(&w[*b])).unwrap();
            ["red", "amber", "yellow", "green", "cyan", "blue", "violet", "magenta", "white"][i]
        };
        let pk: Vec<&(f64, f64, K)> = sec_t.iter().filter(|x| matches!(x.2, K::Drop | K::Chorus)).collect();
        println!("hue {} {}", lead(0.0, 1e9), if pk.len() > 1 { format!("{}>{}", lead(pk[0].0, pk[0].1), lead(pk[pk.len() - 1].0, pk[pk.len() - 1].1)) } else { "one-peak".into() });
        // [breakdown] what the song offered and what the show took up
        let bd = summit_analysis::breakdown::breakdown(&an);
        for k in &bd.moments {
            println!("moment {:?} {}", k.kind, if k.size >= 0.45 { "big" } else { "small" });
        }
        for w in ["everything stops", "the bass goes", "it lands again", "drum fill", "a voice alone", "a lead alone"] {
            let n = show.sections.iter().map(|x| x.why.matches(w).count()).sum::<usize>() + show.blocks.iter().filter(|b| b.why.contains(w)).count();
            if n > 0 {
                println!("took {n} {w}");
            }
        }
        if std::env::var("FLASH").is_ok() {
            flash(&show, &venue);
        }
        println!(
            "{:16} {:5.2} {:5.2} {:5.2} {:5.2} {:6.2} {:6.2} {:6.2} {:3}/{:<3} {:5.2} {:5.1}",
            an.track_id, avg(&[K::Drop, K::Chorus]), avg(&[K::Verse, K::Other, K::Bridge]), avg(&[K::Break]), avg(&[K::Build]), m(&dp), m(&ramp), past / tot.max(1e-6), worst, strobed, m(&same), gen_ms
        );
        if std::env::var("TIME").is_ok() {
            println!("render {frame_us:.2} us/frame");
        }
        if let Ok(d) = std::env::var("SHOW_OUT") {
            std::fs::write(format!("{d}/{}.json", an.track_id), show.to_json()).unwrap();
        }
        if verbose {
            for (x, w) in sec_t.iter().zip(&show.sections) {
                println!("   {:6.1}-{:6.1} {:8} {:.2}  {}", x.0, x.1, w.label, mean(x.0, x.1), w.why.chars().take(400).collect::<String>());
            }
            for n in &show.meta.notes {
                println!("   · {n}");
            }
        }
        if a[2] != "-" {
            // wedges first, then the bars left to right
            let rows: Vec<usize> = s.groups.iter().flat_map(|g| g.1.iter().copied()).collect();
            let from: f64 = std::env::var("FROM").ok().and_then(|x| x.parse().ok()).unwrap_or(0.0);
            let to: f64 = std::env::var("TO").ok().and_then(|x| x.parse().ok()).unwrap_or(s.samples as f64 / FPS).min(s.samples as f64 / FPS);
            let ppsec = std::env::var("PPS").ok().and_then(|x| x.parse().ok()).unwrap_or(6.0);
            let (w, rh) = ((((to - from) * ppsec) as usize).max(1), 12usize);
            let h = 10 + rows.len() * rh + 40;
            let mut img = vec![12u8; w * h * 3];
            let col = |k: K| match k { K::Drop => [255, 60, 60], K::Chorus => [255, 140, 40], K::Build => [250, 220, 60], K::Break => [70, 120, 255], K::Intro | K::Outro => [110, 110, 110], _ => [70, 190, 110] };
            for x in 0..w {
                let t = from + x as f64 / ppsec;
                let (k0, k1) = ((t * FPS) as usize, (((t + 1.0 / ppsec) * FPS) as usize).min(s.samples));
                if let Some(z) = sec_t.iter().find(|z| z.0 <= t && t < z.1) {
                    for y in 0..8 {
                        img[(y * w + x) * 3..][..3].copy_from_slice(&col(z.2));
                    }
                }
                for (r, &fx) in rows.iter().enumerate() {
                    let mut c = [0f32; 3];
                    for k in k0..k1.max(k0 + 1).min(s.samples) {
                        let p = px(fx, k);
                        for j in 0..3 { c[j] += p[j]; }
                    }
                    let n = (k1.max(k0 + 1) - k0) as f32;
                    for y in 0..rh - 2 {
                        let o = ((10 + r * rh + y + if r >= 10 { 4 } else { 0 }) * w + x) * 3;
                        for j in 0..3 { img[o + j] = ((c[j] / n).clamp(0.0, 1.0) * 255.0) as u8; }
                    }
                }
                let l = level[k0.min(level.len() - 1)..k1.max(k0 + 1).min(level.len())].iter().sum::<f32>() / (k1.max(k0 + 1) - k0) as f32;
                for y in 0..((l * 34.0) as usize).min(34) {
                    img[((h - 1 - y) * w + x) * 3..][..3].copy_from_slice(&[200, 200, 200]);
                }
            }
            let mut out = format!("P6 {w} {h} 255\n").into_bytes();
            out.extend(img);
            std::fs::write(format!("{}/{}.ppm", a[2], an.track_id), out).unwrap();
        }
    }
}

/// The show on a deck through the whole renderer, with no flash limit and with 3 a second: the most rig-wide rises
/// (a tenth of the mean level) in a second, and how much of the light the limit changed. SPLIT=dir writes twelve
/// seconds from the last peak's start on as a picture, unlimited over limited.
fn flash(show: &perform_lighting::Show, venue: &Venue) {
    use perform_lighting::{render::{pad2, DeckShow}, DeckInput, MixInput, Renderer, Settings};
    let (mut worst, mut changed, mut n) = ([0usize; 2], 0.0f64, 0usize);
    let from = show.sections.iter().rev().find(|x| matches!(x.kind, K::Drop | K::Chorus)).map(|x| show.to_ms(x.start) / 1e3).unwrap_or(0.0);
    let (w, nf) = ((12.0 * FPS) as usize, venue.fixtures.len());
    let mut img = vec![40u8; w * 3 * (2 * nf * 12 + 12)];
    for (i, limit) in [0u8, 3].into_iter().enumerate() {
        let mut r = Renderer::new(venue.clone());
        r.decks[0] = Some(DeckShow { show: std::sync::Arc::new(r.prepare(show.clone())), gen: None });
        let s = Settings { autoloop: None, flash_limit: limit, ..Default::default() };
        let (mut ext, mut high, mut at) = (0.0f32, false, Vec::<usize>::new());
        for k in 0..(show.meta.duration_ms / 1e3 * FPS) as usize {
            let t = k as f64 / FPS;
            let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: t, rate: 1.0, volume: 1.0, bpm: show.meta.bpm, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
            r.render(&MixInput { decks: pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: t }, t, &s);
            let x = r.looks.iter().map(|l| l.intensity * l.color.iter().copied().fold(0.0, f32::max) / 255.0).sum::<f32>() / nf as f32;
            if high {
                if x > ext { ext = x } else if x <= ext - 0.1 { (high, ext) = (false, x) }
            } else if x >= ext + 0.1 {
                (high, ext) = (true, x);
                at.push(k);
            } else {
                ext = ext.min(x)
            }
            if limit == 3 {
                n += 1;
                changed += r.flash.changed as f64;
                if r.flash.changed > 0.0 && std::env::var("BY").is_ok() {
                    let b = t * show.meta.bpm / 60.0;
                    let kind = show.sections.iter().find(|x| b >= x.start && b < x.end).map(|x| x.kind);
                    let top = |g: &str| show.tracks.iter().rev().filter(|t| t.group == g).flat_map(|t| &t.cues).find(|c| c.start <= b && c.end > b).map(|c| {
                        let e = serde_json::to_value(&c.effect).unwrap();
                        let g = |k: &str| e.get(k).map(|v| v.to_string()).unwrap_or_default();
                        format!("{}{}{}/{}{}{}{}", g("type"), g("shape"), g("pattern"), g("period"), g("step_beats"), g("speed_beats"), if e.get("pump").is_some() { " pump" } else { "" })
                    }).unwrap_or_default();
                    println!("by {:.4} {:?} W {} B {} A {}", r.flash.changed, kind, top("wedges"), top("bars"), top("all"));
                }
            }
            let col = k as i64 - (from * FPS) as i64;
            if (0..w as i64).contains(&col) {
                for (f, l) in r.looks.iter().enumerate() {
                    let c = perform_lighting::schemes::appearance(&l.color);
                    let g = l.intensity.clamp(0.0, 1.0) * 255.0 / c[0].max(c[1]).max(c[2]).max(255.0);
                    for y in 0..11 {
                        let o = ((i * (nf * 12 + 12) + f * 12 + y) * w + col as usize) * 3;
                        (0..3).for_each(|j| img[o + j] = (c[j] * g) as u8);
                    }
                }
            }
        }
        worst[i] = at.iter().map(|a| at.iter().filter(|b| **b >= *a && **b < *a + FPS as usize).count()).max().unwrap_or(0);
    }
    println!("limit worst {} -> {} light changed {:.1} %", worst[0], worst[1], 100.0 * changed / n.max(1) as f64);
    if let Ok(d) = std::env::var("SPLIT") {
        let mut out = format!("P6 {w} {} 255\n", 2 * nf * 12 + 12).into_bytes();
        out.extend(img);
        std::fs::write(format!("{d}/{}-limit.ppm", show.meta.track_id), out).unwrap();
    }
}
