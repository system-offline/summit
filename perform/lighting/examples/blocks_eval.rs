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
        std::fs::write(out.join(format!("{guid}.rigp.json")), serde_json::to_string(&rows).unwrap()).unwrap();
        std::fs::write(out.join(format!("{guid}.show.json")), show.to_json()).unwrap();
    }
    gen_ms.sort_by(|a, b| a.total_cmp(b));
    eprintln!("{} shows, generate median {:.2} ms, max {:.2} ms", gen_ms.len(), gen_ms[gen_ms.len() / 2], gen_ms.last().unwrap());
}
