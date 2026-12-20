//! [mixlight] One scenario of the transition corpus through the mix brain, as CSV (per frame):
//!   cargo run --release -p perform_lighting --example mix_chart -- bass_swap_16 > out.csv
//! Columns: bar, lead (1-based, 0 none), second, share, then per deck presence, dominance, w, role,
//! and the yardstick's weights / accents and the room's drive band.
#[path = "../tests/mixeval/mod.rs"]
#[allow(dead_code)]
mod mixeval;
#[path = "../tests/mixpolicy/mod.rs"]
#[allow(dead_code)]
mod mixpolicy;
use mixeval::*;

fn main() {
    let name = std::env::args().nth(1).expect("scenario name");
    let hints = std::env::args().any(|a| a == "--hints");
    let s = corpus().into_iter().find(|s| s.name == name).expect("no such scenario");
    let r = s.render(hints);
    let t = truth(&r);
    let mut p = mixpolicy::Brain::new();
    println!("bar,lead,second,pending,share,truth,drive,drive_lo,drive_hi,p1,p2,p3,p4,d1,d2,d3,d4,w1,w2,w3,w4,r1,r2,r3,r4,e1,e2,e3,e4,a1,a2,a3,a4");
    for (f, fr) in r.frames.iter().enumerate() {
        let o = p.step(fr);
        let (m, facts) = p.last.unwrap();
        let drive: f64 = (0..4).map(|d| o.weights[d] as f64 * r.audio[f][d].energy).sum::<f64>().min(1.0);
        let j = |v: [f64; 4]| v.map(|x| format!("{x:.3}")).join(",");
        println!(
            "{:.4},{},{},{},{:.3},{},{:.3},{:.3},{:.3},{},{},{},{},{},{},{}",
            f as f64 / t.fpb / 4.0,
            m.lead + 1,
            m.second + 1,
            m.pending + 1,
            m.share,
            t.leader[f].map(|d| d + 1).unwrap_or(0),
            drive,
            0.8 * t.r_min[f] - 0.03,
            1.25 * t.r_max[f] + 0.1,
            j(std::array::from_fn(|d| facts[d].presence() as f64)),
            j(std::array::from_fn(|d| facts[d].dominance() as f64)),
            j(std::array::from_fn(|d| m.w[d] as f64)),
            m.roles.map(|x| (x as u8).to_string()).join(","),
            j(std::array::from_fn(|d| o.weights[d] as f64)),
            j(std::array::from_fn(|d| o.accents[d] as f64)),
            j(std::array::from_fn(|d| r.audio[f][d].energy)),
        );
    }
}
