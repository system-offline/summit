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
    show("causal sketch (mixer state only; see Sketch below)", &score(&scenes, &opts, Sketch::default));
    let rep = score(&scenes, &ScoreOpts { jitter: 4, ..opts }, Sketch::default);
    println!("causal sketch, with 4 human-played variants per scenario: cost {:.1} over {} runs\n", rep.cost, rep.scenes.len());
    // [mixlight] the algorithm in the renderer (src/mix.rs)
    show("mix brain (src/mix.rs; track content from the section kind, as in the app), no hints", &score(&scenes, &opts, mixpolicy::Brain::new));
    show("mix brain, layer decks tagged by hand", &score(&scenes, &ScoreOpts { hints: true, ..opts }, mixpolicy::Brain::new));
    show("mix brain, track content from the frame's analysis bands", &score(&scenes, &opts, mixpolicy::Brain::with_bands));
    for (what, make) in [("section kinds", mixpolicy::Brain::new as fn() -> mixpolicy::Brain), ("analysis bands", mixpolicy::Brain::with_bands)] {
        let rep = score(&scenes, &ScoreOpts { jitter: 4, ..opts }, make);
        println!("mix brain ({what}), with 4 human-played variants per scenario: cost {:.1} over {} runs ({:.2} per run)", rep.cost, rep.scenes.len(), rep.cost / rep.scenes.len() as f64);
    }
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

/// A causal sketch, to show the properties are reachable from the mixer state alone (no audio,
/// no future). Not the algorithm: the real one lives in the renderer. It rebuilds each deck's
/// presence from the knobs with the engine's gain laws, lets the bass owner lead (a challenger
/// must dominate for 0.6 beat, so half-beat chops don't flip it), and fills the look lead first.
#[derive(Default)]
struct Sketch {
    lead: Option<usize>,
    challenger: Option<(usize, f64)>,
    tail: [[f64; 3]; DECKS],
}

impl MixPolicy for Sketch {
    fn step(&mut self, f: &MixFrame) -> MixOut {
        let mut presence = [0.0f64; DECKS];
        let mut dom = [0.0f64; DECKS];
        let mut layer = [false; DECKS];
        let mut beat_s = 0.5;
        for (i, d) in f.decks.iter().enumerate() {
            if !d.loaded {
                continue;
            }
            beat_s = 60.0 / (d.bpm * d.rate).max(1.0);
            layer[i] = d.hint == Hint::Layer || !d.has_show;
            let content = d.bands;
            let chan = if d.playing { fader_gain(d.fader) * trim_gain(d.trim) * xf_gain(f.crossfader, d.xf_assign) * d.speed.abs().min(1.0) } else { 0.0 };
            let fg = filter_gain(d.filter);
            let decay = 0.5f64.powf(f.dt / (scene::ECHO_HALF_LIFE * beat_s));
            let (mut num, mut den) = (0.0f64, 0.0f64);
            for b in 0..3 {
                let stem = if d.has_show { (0..4).map(|k| scene::STEM_SHARE[b][k] * d.stems[k]).sum::<f64>() } else { 1.0 };
                let direct = chan * eq_gain(d.eq[b]) * fg[b] * stem * content[b];
                self.tail[i][b] = if d.echo { direct.max(self.tail[i][b] * decay) } else { direct };
                num += scene::LOUD_W[b] * self.tail[i][b];
                den += scene::LOUD_W[b] * content[b];
                dom[i] += truth::DOM_W[b] * self.tail[i][b];
            }
            presence[i] = if den > 0.0 { (num / den).powf(0.6).min(1.0) } else { 0.0 };
        }
        // lead: the dominant main deck, with a short hold against chops
        let best = (0..DECKS).filter(|&i| !layer[i] && dom[i] >= 0.05).max_by(|&a, &b| dom[a].total_cmp(&dom[b]));
        let cur = self.lead.filter(|&l| !layer[l]).map(|l| dom[l]).unwrap_or(0.0);
        match best {
            Some(b) if Some(b) != self.lead && dom[b] >= 1.6 * cur => {
                let since = match self.challenger {
                    Some((c, t0)) if c == b => t0,
                    _ => f.t,
                };
                self.challenger = Some((b, since));
                if self.lead.is_none() || f.t - since >= 0.6 * beat_s {
                    self.lead = Some(b);
                    self.challenger = None;
                }
            }
            _ => self.challenger = None,
        }
        let main_in = (0..DECKS).any(|i| !layer[i] && presence[i] > 0.1);
        let mut lead = self.lead;
        if !main_in {
            // only layers in the room (a loop bridge): the most present one carries the look
            lead = (0..DECKS).filter(|&i| presence[i] > 0.02).max_by(|&a, &b| presence[a].total_cmp(&presence[b])).or(lead.filter(|&l| presence[l] > 0.02));
        }
        let mut o = MixOut { lead, ..Default::default() };
        let mut need = (0..DECKS).map(|i| presence[i] * f.decks[i].energy).fold(0.0, f64::max);
        let mut order: Vec<usize> = (0..DECKS).filter(|&i| presence[i] > 0.02 && f.decks[i].energy > 0.0).collect();
        order.sort_by(|&a, &b| (Some(a) != lead, -presence[a] * f.decks[a].energy).partial_cmp(&(Some(b) != lead, -presence[b] * f.decks[b].energy)).unwrap());
        for i in order {
            let cap = if layer[i] && main_in { 0.3 } else { 1.0 };
            let w = (need / f.decks[i].energy).clamp(0.0, cap);
            o.weights[i] = w as f32;
            need -= w * f.decks[i].energy;
            if layer[i] {
                o.accents[i] = presence[i] as f32;
            }
        }
        o
    }
}
