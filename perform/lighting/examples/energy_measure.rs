//! [energy] High vs Low over a folder of analyses (`*.json` as the app caches them): the measure
//! (`energy::measure`) per track and on average, generated Low and derived (softened) Low.
//!
//! `energy_measure <analysis dir> [--params '<GenParams JSON or style>'] [--shows outdir]`
//! Nothing is written except `--shows` (`<id>.high.json`, `<id>.low.json`).
use perform_lighting::analysis::Analysis;
use perform_lighting::energy::measure::{colour_match, measure, Measure};
use perform_lighting::energy::{soften, EnergyLevel};
use perform_lighting::generate::{generate_with, GenParams};

fn line(name: &str, m: &Measure) -> String {
    format!(
        "| {name:<26} | {:>5.3} | {:>5.2} | {:>5.2} | {:>5.3} | {:>5.3} | {:>6.1} | {:>6.1} | {:>6.1} | {:>5.3} | {:>5.3} |",
        m.mean, m.peak, m.p95, m.drop_mean, m.rest_mean, m.flashes_per_min, m.strobe_s, m.white_s, m.travel, m.activity
    )
}

fn avg(ms: &[Measure]) -> Measure {
    let n = ms.len().max(1) as f32;
    let f = |g: &dyn Fn(&Measure) -> f32| ms.iter().map(g).sum::<f32>() / n;
    Measure {
        mean: f(&|m| m.mean),
        peak: f(&|m| m.peak),
        p95: f(&|m| m.p95),
        drop_mean: f(&|m| m.drop_mean),
        rest_mean: f(&|m| m.rest_mean),
        flashes_per_min: f(&|m| m.flashes_per_min),
        strobe_s: f(&|m| m.strobe_s),
        white_s: f(&|m| m.white_s),
        travel: f(&|m| m.travel),
        activity: f(&|m| m.activity),
        ..Default::default()
    }
}

fn main() {
    if std::env::var("SUMMIT_LIGHTING_DIR").is_err() {
        std::env::set_var("SUMMIT_LIGHTING_DIR", std::env::temp_dir().join("summit-energy-measure-none"));
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = args.first().expect("usage: energy_measure <analysis dir> [--params p] [--shows dir]");
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let (mut p, _) = GenParams::parse(&opt("--params").unwrap_or_else(|| "club".into()));
    if opt("--params").is_none() {
        p.ideas = perform_lighting::ideas::IdeaParams::auto(); // the app's default
    }
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    println!("| track                      | mean  | peak  | p95   | drops | rest  | fl/min | strb s | wht s  | travl | activ |\n|---|---|---|---|---|---|---|---|---|---|---|");
    let (mut hs, mut ls, mut ds) = (vec![], vec![], vec![]);
    let (mut same_theme, mut colour_min, mut gen_us) = (0usize, 1.0f32, 0u128);
    for f in &files {
        let Ok(a) = serde_json::from_str::<Analysis>(&std::fs::read_to_string(f).unwrap()) else { continue };
        let id = f.file_stem().unwrap().to_string_lossy().into_owned();
        let high = generate_with(&a, &p);
        if high.tracks.is_empty() {
            continue;
        }
        let mut q = p.clone();
        q.energy = EnergyLevel::Low;
        let t0 = std::time::Instant::now();
        let low = generate_with(&a, &q);
        gen_us += t0.elapsed().as_micros();
        let der = soften::derive(&high);
        let (mh, ml, md) = (measure(&high), measure(&low), measure(&der));
        let theme = high.schemes == low.schemes
            && high.motif.as_ref().map(|m| (&m.id, m.family, m.shape)) == low.motif.as_ref().map(|m| (&m.id, m.family, m.shape))
            && mh.section_kinds == ml.section_kinds
            && high.sections.iter().zip(&low.sections).all(|(x, y)| x.start == y.start && x.end == y.end);
        same_theme += theme as usize;
        for (x, y) in mh.section_colour.iter().zip(&ml.section_colour) {
            if let Some(c) = colour_match(x, y) {
                colour_min = colour_min.min(c);
            }
        }
        println!("{}", line(&format!("{id} H"), &mh));
        println!("{}", line("                 L", &ml));
        println!("{}", line("           derived", &md));
        if let Some(d) = opt("--shows") {
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(format!("{d}/{id}.high.json"), high.to_json()).unwrap();
            std::fs::write(format!("{d}/{id}.low.json"), low.to_json()).unwrap();
        }
        hs.push(mh);
        ls.push(ml);
        ds.push(md);
    }
    println!("{}", line("AVERAGE High", &avg(&hs)));
    println!("{}", line("AVERAGE Low (generated)", &avg(&ls)));
    println!("{}", line("AVERAGE Low (derived)", &avg(&ds)));
    println!("\n{} tracks; same scheme + motif + sections in {}; lowest section colour match {:.3}; Low generation {:.1} ms a track", hs.len(), same_theme, colour_min, gen_us as f64 / 1000.0 / hs.len().max(1) as f64);
}
