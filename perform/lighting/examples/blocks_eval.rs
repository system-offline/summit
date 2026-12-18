//! Blocks evaluation: re-generate shows from saved analyses (`autoscript_batch` output) for a style
//! and render the MAIN-like rig (10 RGBWA wedges + 5 RGB bars) every 1/8 beat with the colour you
//! would see (white / amber emitters folded in, normalised to full, quantised like the eval's
//! `q()`): `blocks_eval <batch outdir> <style> <outdir>` → `<guid>.rigp.json` + timing.
use perform_lighting::generate::{generate, sample_rig, GenParams};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (src, style, out) = (std::path::PathBuf::from(&a[0]), a[1].clone(), std::path::PathBuf::from(&a[2]));
    std::fs::create_dir_all(&out).unwrap();
    let mut gen_ms = vec![];
    let mut colour = vec![]; // [schemes]
    for e in std::fs::read_dir(&src).unwrap().flatten() {
        let p = e.path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let Some(guid) = name.strip_suffix(".analysis.json") else { continue };
        let an: perform_lighting::analysis::Analysis = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let t = std::time::Instant::now();
        let show = generate(&an, &style);
        gen_ms.push(t.elapsed().as_secs_f64() * 1e3);
        let params = GenParams::parse(&style).0;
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
    for bar in 0..nbars {
        let mut lvl = 0.0;
        for q in 0..16 {
            let t = show.meta.beat_offset_ms + (bar as f64 * 4.0 + q as f64 * 0.25) * mpb;
            if t < 0.0 || t > dur_ms {
                continue;
            }
            let mut seen = [false; 13];
            for l in sample_rig(cs, p, 10, 5, t) {
                lvl += l.intensity;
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
    serde_json::json!({
        "track": guid,
        "hues_track": fams(&track, 0.01),
        "hues_look": per_look.get(per_look.len() / 2).copied().unwrap_or(0),
        "hues_moment": moments.get(moments.len() / 2).copied().unwrap_or(0),
        "white_share": if lit > 0 { white as f64 / lit as f64 } else { 0.0 },
        "dark_bars": dark as f64 / nbars.max(1) as f64,
        "schemes": schemes.len(),
        "scheme_ids": schemes.iter().collect::<Vec<_>>(),
        "scheme_changes": changes,
        "changes_on_phrase": if changes > 0 { on_phrase as f64 / changes as f64 } else { 1.0 },
    })
}
