//! [energy] The Low of a saved show, as the app finds it: `energy_low <show.json> <out low.json>`
//! (set SUMMIT_LIGHTING_DIR to a scratch lighting folder with the analysis cache; prints how it was made).
use perform_lighting::energy::{measure::measure, store};
use perform_lighting::Show;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut high = Show::from_json(&std::fs::read_to_string(&a[0]).expect("show.json")).expect("a show");
    // `--fresh <out high.json>`: first generate the High again with today's generator (the show's own
    // parameters, the cached analysis), as Generate in the app would now
    if let Some(i) = a.iter().position(|x| x == "--fresh") {
        let mut an = perform_lighting::edit::load_analysis(&high.meta.track_id).expect("cached analysis");
        let sync = perform_lighting::dropsync::before_generate(&mut an);
        let params = high.params.clone().map(|v| v.to_string()).unwrap_or_else(|| "club".into());
        let created = high.meta.created;
        high = perform_lighting::generate::generate(&an, &params);
        high.sync = Some(sync);
        high.meta.created = created;
        std::fs::write(&a[i + 1], high.to_json()).expect("write high");
        high = Show::from_json(&high.to_json()).unwrap();
    }
    let (low, src) = store::low_for(&high);
    std::fs::write(&a[1], low.to_json()).expect("write");
    let (h, l) = (measure(&high), measure(&low));
    println!("{:?}: mean {:.3} → {:.3}, peak {:.2} → {:.2}, flashes/min {:.1} → {:.1}, strobe {:.1} s → {:.1} s, travel {:.3} → {:.3}, activity {:.3} → {:.3}", src, h.mean, l.mean, h.peak, l.peak, h.flashes_per_min, l.flashes_per_min, h.strobe_s, l.strobe_s, h.travel, l.travel, h.activity, l.activity);
}
