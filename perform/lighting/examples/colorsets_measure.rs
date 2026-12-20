//! [colorsets] What colour themes cost: over a folder of analyses (as the app caches them), the
//! time to generate the show and each theme's High + Low variant, their size on disk (gzip), and
//! whether every colour is the theme's; over a folder of saved shows, the time to derive a variant.
//!
//! `colorsets_measure <analysis dir> [<shows dir>]` (nothing is written outside a temp folder).
use perform_lighting::analysis::Analysis;
use perform_lighting::colorsets::{self, store};
use perform_lighting::energy::EnergyLevel;
use perform_lighting::generate::{generate_with, GenParams};
use perform_lighting::Show;
use std::time::Instant;

fn gz(s: &Show) -> usize {
    use std::io::Write;
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    e.write_all(s.to_json().as_bytes()).unwrap();
    e.finish().unwrap().len()
}

fn main() {
    let dir = std::env::temp_dir().join("summit-colorsets-measure");
    std::env::set_var("SUMMIT_LIGHTING_DIR", &dir);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let set = colorsets::example();
    let p = GenParams::preset("club");
    let (mut n, mut t_show, mut t_theme, mut json, mut packed, mut bad) = (0usize, 0f64, 0f64, 0usize, 0usize, 0usize);
    let mut ents: Vec<_> = std::fs::read_dir(&args[0]).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    ents.sort();
    for path in ents {
        let Ok(mut a) = serde_json::from_str::<Analysis>(&std::fs::read_to_string(&path).unwrap()) else { continue };
        let _ = perform_lighting::dropsync::before_generate(&mut a);
        let t0 = Instant::now();
        let high = generate_with(&a, &p);
        let _low = generate_with(&a, &GenParams { energy: EnergyLevel::Low, ..p.clone() });
        t_show += t0.elapsed().as_secs_f64();
        if high.tracks.is_empty() {
            continue;
        }
        n += 1;
        for t in &set.themes {
            let t1 = Instant::now();
            let hi = store::generate_one(&a, &p, t, EnergyLevel::High);
            let lo = store::generate_one(&a, &p, t, EnergyLevel::Low);
            t_theme += t1.elapsed().as_secs_f64();
            json += hi.to_json().len() + lo.to_json().len();
            packed += gz(&hi) + gz(&lo);
            let o = colorsets::outside(&hi, t).len() + colorsets::outside(&lo, t).len();
            if o > 0 {
                bad += 1;
                eprintln!("{}: {} colours outside {}: {:?}", a.track_id, o, t.name, colorsets::outside(&hi, t).iter().take(3).collect::<Vec<_>>());
            }
        }
    }
    let k = (n * set.themes.len()).max(1) as f64;
    println!("{n} tracks: show (High + Low) {:.1} ms a track; a theme (High + Low variant) {:.1} ms a track", t_show / n.max(1) as f64 * 1000.0, t_theme / k * 1000.0);
    println!("a theme's variants: {:.0} KB JSON, {:.0} KB gzip a track; {bad} variants with colours outside their theme", json as f64 / k / 1024.0, packed as f64 / k / 1024.0);
    if let Some(sd) = args.get(1) {
        let (mut m, mut td, mut sz, mut badd) = (0usize, 0f64, 0usize, 0usize);
        for e in std::fs::read_dir(sd).unwrap().flatten().take(200) {
            let Ok(s) = std::fs::read_to_string(e.path()) else { continue };
            let Ok(show) = Show::from_json(&s) else { continue };
            let t = &set.themes[m % 3];
            let t0 = Instant::now();
            let v = colorsets::derive(&show, &set, t, None);
            let low = perform_lighting::energy::soften::derive(&v);
            td += t0.elapsed().as_secs_f64();
            sz += gz(&v) + gz(&low);
            if !colorsets::outside(&v, t).is_empty() {
                badd += 1;
                eprintln!("derived {}: {:?}", show.meta.track_id, colorsets::outside(&v, t).iter().take(3).collect::<Vec<_>>());
            }
            m += 1;
        }
        println!("{m} saved shows: derive a theme (High + Low) {:.1} ms a show, {:.0} KB gzip; {badd} with colours outside", td / m.max(1) as f64 * 1000.0, sz as f64 / m.max(1) as f64 / 1024.0);
    }
}
