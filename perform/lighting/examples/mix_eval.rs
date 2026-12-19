//! Score lighting mix policies on the transition corpus (tests/mixscenes, tests/mixeval).
//!
//!   cargo run --release -p perform_lighting --example mix_eval            # table
//!   cargo run --release -p perform_lighting --example mix_eval -- -v      # + every violation
//!   cargo run --release -p perform_lighting --example mix_eval -- --truth bass_swap_16
//!
//! Add a candidate to `main` next to the baselines.
#[path = "../tests/mixeval/mod.rs"]
#[allow(dead_code)]
mod mixeval;
use mixeval::*;
// [mixlight] the candidate: the mix brain (src/mix.rs) behind the yardstick's interface
#[path = "../tests/mixpolicy/mod.rs"]
#[allow(dead_code)]
mod mixpolicy;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let verbose = args.iter().any(|a| a == "-v");
    let scenes = corpus();
    if let Some(i) = args.iter().position(|a| a == "--truth") {
        let name = args.get(i + 1).expect("--truth <scenario>");
        let s = scenes.iter().find(|s| &s.name == name).expect("no such scenario");
        let r = s.render(false);
        let t = truth(&r);
        println!("{}: {}\n", s.name, s.about);
        println!("bar    clear  held   room  presence d1 d2 d3 d4      dominance d1 d2 d3 d4");
        let step = (t.fpb * 2.0) as usize;
        let deck = |d: Option<usize>| d.map(|d| (d + 1).to_string()).unwrap_or("-".into());
        for f in (0..r.frames.len()).step_by(step) {
            println!("{:5.1}  {:>5}  {:>4}   {:.2}  {:.2} {:.2} {:.2} {:.2}      {:.2} {:.2} {:.2} {:.2}", f as f64 / t.fpb / 4.0, deck(t.clear[f]), deck(t.leader[f]), t.r[f], t.audib[f][0], t.audib[f][1], t.audib[f][2], t.audib[f][3], t.dominance[f][0], t.dominance[f][1], t.dominance[f][2], t.dominance[f][3]);
        }
        for h in &t.handovers {
            println!("handover deck {} → deck {}: bars {:.2}–{:.2}", h.from + 1, h.to + 1, h.f0 as f64 / t.fpb / 4.0, h.f1 as f64 / t.fpb / 4.0);
        }
        return;
    }
    let show = |title: &str, rep: &Report| {
        println!("== {title}\n{}", rep.table());
        if verbose {
            println!("{}", rep.violations(0.25));
        }
    };
    let opts = ScoreOpts::default();
    show("today (volume² × crossfader, decks 1–2)", &score(&scenes, &opts, || baseline::Today::new(false)));
    show("today, follow master", &score(&scenes, &opts, || baseline::Today::new(true)));
    // [mixlight]
    show("mix brain (src/mix.rs), no hints", &score(&scenes, &opts, mixpolicy::Brain::new));
    show("mix brain, layer decks tagged by hand", &score(&scenes, &ScoreOpts { hints: true, ..opts }, mixpolicy::Brain::new));
    let rep = score(&scenes, &ScoreOpts { jitter: 4, ..opts }, mixpolicy::Brain::new);
    println!("mix brain, with 4 human-played variants per scenario: cost {:.1} over {} runs ({:.1} per run)", rep.cost, rep.scenes.len(), rep.cost / rep.scenes.len() as f64);
    let played = ScoreOpts { jitter: 4, ..opts };
    let rep = score(&scenes, &played, || baseline::Today::new(false));
    println!("today, with 4 human-played variants per scenario: cost {:.1} over {} runs ({:.1} per run)", rep.cost, rep.scenes.len(), rep.cost / rep.scenes.len() as f64);
    // the oracle: what a perfect (non-causal, audio-reading) policy scores
    let mut total = 0.0;
    for s in &scenes {
        let r = s.render(false);
        let t = truth(&r);
        total += score_outputs(&s.name, &r, &t, &oracle(&r, &t)).cost;
    }
    println!("oracle (reads the audio and the future): cost {total:.1}");
}
