//! Blocks evaluation: re-generate shows from saved analyses (`autoscript_batch` output) for a style
//! and render the MAIN-like rig (10 RGBWA wedges + 5 RGB bars) every 1/8 beat with the colour you
//! would see (white / amber emitters folded in, normalised to full, quantised like the eval's
//! `q()`): `blocks_eval <batch outdir> <style> <outdir>` → `<guid>.rigp.json` + timing.
use perform_lighting::generate::{sample_rig, GenParams};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (src, style, out) = (std::path::PathBuf::from(&a[0]), a[1].clone(), std::path::PathBuf::from(&a[2]));
    std::fs::create_dir_all(&out).unwrap();
    let mut gen_ms = vec![];
    let mut colour = vec![]; // [schemes]
    // [schemes] the tracks play as one set (sorted): each gets the previous three tracks' schemes
    // and signature ideas as set memory, like the app's batch generation
    let mut set_schemes: Vec<Vec<String>> = vec![];
    let mut set_ideas: Vec<Vec<String>> = vec![];
    let mut files: Vec<_> = std::fs::read_dir(&src).unwrap().flatten().map(|e| e.path()).collect();
    files.sort();
    for p in files {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let Some(guid) = name.strip_suffix(".analysis.json") else { continue };
        let an: perform_lighting::analysis::Analysis = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let t = std::time::Instant::now();
        let mut params = GenParams::parse(&style).0;
        params.ideas.recent_schemes = set_schemes.iter().rev().take(3).flatten().cloned().collect();
        params.ideas.recent = set_ideas.iter().rev().take(3).flatten().cloned().collect();
        let show = perform_lighting::generate::generate_with(&an, &params);
        gen_ms.push(t.elapsed().as_secs_f64() * 1e3);
        set_schemes.push(show.schemes.iter().map(|s| s.scheme.clone()).collect());
        set_ideas.push(show.ideas.as_ref().map(|r| r.picked.iter().filter(|x| x.signature).map(|x| x.id.clone()).collect()).unwrap_or_default());
        let cs = perform_lighting::CompiledShow::new(show.clone());
        let step = 60000.0 / an.bpm / 8.0;
        let mut rows = vec![];
        let mut tm = 0.0;
        while tm < an.duration_ms {
            let looks = sample_rig(&cs, &params, 10, 5, tm);
            let i: Vec<f32> = looks.iter().map(|l| (l.intensity * 100.0).round() / 100.0).collect();
            let c: Vec<[u8; 3]> = looks
                .iter()
                .map(|l| {
                    let [r, g, b, w, am, _] = l.color;
                    let rgb = [r + 0.9 * w + am, g + 0.9 * w + 0.55 * am, b + 0.85 * w];
                    let m = rgb.iter().cloned().fold(1.0f32, f32::max);
                    let n = |v: f32| ((v / m * 255.0) / 64.0).round() as u8;
                    [n(rgb[0]), n(rgb[1]), n(rgb[2])]
                })
                .collect();
            rows.push(serde_json::json!([tm.round(), i, c]));
            tm += step;
        }
        colour.push(discipline(&guid, &cs, &params, &show, an.bpm, an.duration_ms)); // [schemes]
        std::fs::write(out.join(format!("{guid}.rigp.json")), serde_json::to_string(&rows).unwrap()).unwrap();
        std::fs::write(out.join(format!("{guid}.show.json")), show.to_json()).unwrap();
    }
    std::fs::write(out.join("colour.json"), serde_json::to_string_pretty(&colour).unwrap()).unwrap();
    let med = |k: &str| {
        let mut v: Vec<f64> = colour.iter().filter_map(|c| c[k].as_f64()).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        if v.is_empty() { f64::NAN } else { v[v.len() / 2] }
    };
    eprintln!(
        "colour (median per track): hue families/track {:.1}, per 8-bar look {:.1}, per moment {:.1}, white share {:.2}, dark bars {:.2}, schemes/track {:.1}, scheme changes {:.1}, on phrase lines {:.2}",
        med("hues_track"), med("hues_look"), med("hues_moment"), med("white_share"), med("dark_bars"), med("schemes"), med("scheme_changes"), med("changes_on_phrase")
    );
    gen_ms.sort_by(|a, b| a.total_cmp(b));
    eprintln!(
        "vs the reference board: dark fixtures {:.2} (at moderate energy {:.2}; target ≈ 0.50), white share of light {:.2} (≈ 0.10), moments with ≤ 1 hue {:.2} (0.54), opposite hues together {:.2} (≤ 0.10), warm share over the set {:.2} (0.30–0.50)",
        med("dark_fixtures"), med("dark_fixtures_moderate"), med("white_light"), med("one_hue_moments"), med("opposite_moments"), { let v: Vec<f64> = colour.iter().filter_map(|c| c["warm_share"].as_f64()).collect(); v.iter().sum::<f64>() / v.len().max(1) as f64 }
    );
    eprintln!("{} shows, generate median {:.2} ms, max {:.2} ms", gen_ms.len(), gen_ms[gen_ms.len() / 2], gen_ms.last().unwrap());
}

/// [schemes] Colour discipline of one rendered show (10 wedges + 5 bars, every 1/4 beat).
fn discipline(guid: &str, cs: &perform_lighting::CompiledShow, p: &GenParams, show: &perform_lighting::Show, bpm: f64, dur_ms: f64) -> serde_json::Value {
    use perform_lighting::schemes::hue_family;
    let mpb = 60000.0 / bpm.max(1.0);
    let bars8 = (dur_ms / (32.0 * mpb)).ceil() as usize;
    let mut track = [0u32; 13];
    let mut looks: Vec<[u32; 13]> = vec![[0; 13]; bars8.max(1)];
    let (mut lit, mut white) = (0u32, 0u32);
    let nbars = (dur_ms / (4.0 * mpb)).ceil() as usize;
    let mut dark = 0;
    let mut moments: Vec<usize> = vec![];
    // [schemes] reference-board targets (data/lighting-refs/REFERENCES.md › Targets)
    let (mut fx, mut fx_dark, mut fx_mod, mut fx_mod_dark) = (0u32, 0u32, 0u32, 0u32);
    let (mut mom, mut mom_one, mut mom_comp, mut coloured, mut warm) = (0u32, 0u32, 0u32, 0u32, 0u32);
    let (mut light, mut light_white) = (0.0f64, 0.0f64);
    for bar in 0..nbars {
        let mut lvl = 0.0;
        for q in 0..16 {
            let t = show.meta.beat_offset_ms + (bar as f64 * 4.0 + q as f64 * 0.25) * mpb;
            if t < 0.0 || t > dur_ms {
                continue;
            }
            let mut seen = [false; 13];
            let beat = (t - show.meta.beat_offset_ms) / mpb;
            let energy = show.sections.iter().find(|s| s.start <= beat && beat < s.end).map(|s| s.energy).unwrap_or(0.0);
            let moderate = (0.3..=0.7).contains(&energy);
            for l in sample_rig(cs, p, 10, 5, t) {
                lvl += l.intensity;
                fx += 1;
                // emitted level: the dimmer × the brightest emitter (a black colour at full is dark)
                let d = l.intensity * l.color.iter().cloned().fold(0.0f32, f32::max) / 255.0 <= 0.10;
                fx_dark += d as u32;
                if moderate {
                    fx_mod += 1;
                    fx_mod_dark += d as u32;
                }
                if l.intensity > 0.05 {
                    if let Some(f) = hue_family(&l.color) {
                        light += l.intensity as f64;
                        if f == 12 {
                            light_white += l.intensity as f64;
                        } else {
                            coloured += 1;
                            warm += (f <= 2) as u32;
                        }
                    }
                }
                if l.intensity > 0.05 {
                    if let Some(f) = hue_family(&l.color) {
                        seen[f as usize] = true;
                    }
                }
                if l.intensity > 0.05 {
                    if let Some(f) = hue_family(&l.color) {
                        lit += 1;
                        track[f as usize] += 1;
                        let li = (bar / 8).min(looks.len() - 1);
                        looks[li][f as usize] += 1;
                        if f == 12 {
                            white += 1;
                        }
                    }
                }
            }
            let k = seen.iter().filter(|x| **x).count();
            if k > 0 {
                moments.push(k);
                mom += 1;
                let hues: Vec<i32> = (0..12).filter(|&f| seen[f as usize]).collect();
                mom_one += (hues.len() <= 1) as u32;
                let comp = hues.iter().any(|&a| hues.iter().any(|&b| { let d = (a - b).rem_euclid(12); d.min(12 - d) >= 4 }));
                mom_comp += comp as u32;
            }
        }
        if lvl / (16.0 * 15.0) <= 0.02 {
            dark += 1;
        }
    }
    let fams = |h: &[u32; 13], min: f64| {
        let tot: u32 = h.iter().sum();
        h.iter().filter(|&&n| tot > 0 && n as f64 / tot as f64 >= min).count()
    };
    let mut per_look: Vec<usize> = looks.iter().filter(|h| h.iter().sum::<u32>() > 0).map(|h| fams(h, 0.05)).collect();
    per_look.sort();
    moments.sort();
    let schemes: std::collections::BTreeSet<&str> = show.schemes.iter().map(|s| s.scheme.as_str()).collect();
    let changes = show.schemes.len().saturating_sub(1);
    let on_phrase = show.schemes.iter().skip(1).filter(|s| (s.start.rem_euclid(32.0)).min(32.0 - s.start.rem_euclid(32.0)) < 0.5).count();
    let tot: u32 = track.iter().sum();
    let shares: Vec<f64> = track.iter().map(|&n| if tot > 0 { (n as f64 / tot as f64 * 100.0).round() / 100.0 } else { 0.0 }).collect();
    serde_json::json!({
        "track": guid,
        "hues_track": fams(&track, 0.01),
        "family_shares": shares,
        "hues_look": per_look.get(per_look.len() / 2).copied().unwrap_or(0),
        "hues_moment": moments.get(moments.len() / 2).copied().unwrap_or(0),
        "white_share": if lit > 0 { white as f64 / lit as f64 } else { 0.0 },
        "dark_bars": dark as f64 / nbars.max(1) as f64,
        "dark_fixtures": fx_dark as f64 / fx.max(1) as f64,
        "dark_fixtures_moderate": if fx_mod > 0 { fx_mod_dark as f64 / fx_mod as f64 } else { f64::NAN },
        "white_light": if light > 0.0 { light_white / light } else { 0.0 },
        "one_hue_moments": mom_one as f64 / mom.max(1) as f64,
        "opposite_moments": mom_comp as f64 / mom.max(1) as f64,
        "warm_share": if coloured > 0 { warm as f64 / coloured as f64 } else { f64::NAN },
        "schemes": schemes.len(),
        "scheme_ids": schemes.iter().collect::<Vec<_>>(),
        "scheme_changes": changes,
        "changes_on_phrase": if changes > 0 { on_phrase as f64 / changes as f64 } else { 1.0 },
    })
}
