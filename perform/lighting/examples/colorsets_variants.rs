//! [colorsets] A saved show in each theme of the example colour set, as the app finds it (stored,
//! generated from the cached analysis, or derived): `colorsets_variants <track id> <out dir> [--fresh]`
//! (`--fresh`: first make the show again with today's generator from its cached analysis and own
//! parameters, as Generate in the app would, and save it in the scratch folder).
//! Set SUMMIT_LIGHTING_DIR to a scratch copy of the lighting folder (variants are stored there).
use perform_lighting::colorsets::{self, store};
use perform_lighting::Show;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut high = Show::load(&a[0]).expect("show");
    if a.iter().any(|x| x == "--fresh") {
        let mut an = perform_lighting::edit::load_analysis(&high.meta.track_id).expect("cached analysis");
        let sync = perform_lighting::dropsync::before_generate(&mut an);
        let params = high.params.clone().map(|v| v.to_string()).unwrap_or_else(|| "club".into());
        let created = high.meta.created;
        high = perform_lighting::generate::generate(&an, &params);
        high.sync = Some(sync);
        high.meta.created = created;
        perform_lighting::edit::save_generated(&high).expect("save");
        high = Show::load(&a[0]).expect("show");
    }
    let out = std::path::Path::new(&a[1]);
    std::fs::create_dir_all(out).unwrap();
    std::fs::write(out.join("show.json"), high.to_json()).unwrap();
    let set = colorsets::example();
    for t in &set.themes {
        let t0 = std::time::Instant::now();
        let (hi, _lo, src) = store::variants_for(&high, &set, t, None);
        println!("{}: {:?} in {:.1} ms; {} colours outside; {}", t.name, src, t0.elapsed().as_secs_f64() * 1000.0, colorsets::outside(&hi, t).len(), hi.theme.as_ref().unwrap().why());
        std::fs::write(out.join(format!("{}.json", t.id)), hi.to_json()).unwrap();
    }
}
