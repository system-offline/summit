//! The scorer: run a policy over scenarios, check the properties, add up a cost.
//!
//! | metric          | unit           | × cost | what it is                                                            |
//! |-----------------|----------------|-------:|-----------------------------------------------------------------------|
//! | `lead_late`     | beats          | 1      | still on the old leader after the handover (beyond 1 beat of grace)   |
//! | `lead_early`    | beats          | 1      | already on the next leader before the handover                        |
//! | `lead_wrong`    | beats          | 1      | lead is some other deck, or nothing, while one deck clearly leads     |
//! | `extra_flips`   | count          | 4      | lead changes between main decks beyond the handovers the mix has      |
//! | `drive_dip`     | beats × depth  | 4      | Σ weight × show intensity below 0.8 × the room's drive (min ±1 beat) − 0.03 |
//! | `overdrive`     | beats × excess | 2      | …above 1.25 × the room's drive (max ±1 beat) + 0.1                    |
//! | `steal`         | beats          | 2      | a layer deck is the lead while a main deck is solidly in the room (±1 beat)         |
//! | `layer_colour`  | beats × excess | 2      | a layer deck's weight above 0.3 while a main deck is solidly in the room |
//! | `leak`          | beats × level  | 4      | weight / accent / lead on a deck nobody hears (cued, cut, stopped)    |
//! | `flicker`       | count          | 2      | a weight swings ≥ 0.25 down-up or up-down within 4 beats while no deck's presence moves |
//! | `layer_ignored` | beats          | 0.25   | a layer deck clearly in the room with no weight and no accent         |

#[allow(unused_imports)]
use super::scene::*;
use super::truth::*;
use super::*;

#[derive(Clone, Copy, Debug)]
pub struct ScoreOpts {
    /// Tell the policy which decks the DJ flagged as layers (`DeckFrame::hint`).
    pub hints: bool,
    /// Also score this many human-played variants of every scenario ([`jittered`]).
    pub jitter: usize,
}

impl Default for ScoreOpts {
    fn default() -> ScoreOpts {
        ScoreOpts { hints: false, jitter: 0 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Metrics {
    pub lead_late: f64,
    pub lead_early: f64,
    pub lead_wrong: f64,
    pub extra_flips: f64,
    pub drive_dip: f64,
    pub overdrive: f64,
    pub steal: f64,
    pub layer_colour: f64,
    pub leak: f64,
    pub flicker: f64,
    pub layer_ignored: f64,
}

pub const METRICS: [(&str, f64); 11] = [
    ("lead_late", 1.0),
    ("lead_early", 1.0),
    ("lead_wrong", 1.0),
    ("extra_flips", 4.0),
    ("drive_dip", 4.0),
    ("overdrive", 2.0),
    ("steal", 2.0),
    ("layer_colour", 2.0),
    ("leak", 4.0),
    ("flicker", 2.0),
    ("layer_ignored", 0.25),
];

impl Metrics {
    pub fn values(&self) -> [f64; 11] {
        [self.lead_late, self.lead_early, self.lead_wrong, self.extra_flips, self.drive_dip, self.overdrive, self.steal, self.layer_colour, self.leak, self.flicker, self.layer_ignored]
    }
    fn slot(&mut self, i: usize) -> &mut f64 {
        [&mut self.lead_late, &mut self.lead_early, &mut self.lead_wrong, &mut self.extra_flips, &mut self.drive_dip, &mut self.overdrive, &mut self.steal, &mut self.layer_colour, &mut self.leak, &mut self.flicker, &mut self.layer_ignored]
            .into_iter()
            .nth(i)
            .unwrap()
    }
    pub fn cost(&self) -> f64 {
        self.values().iter().zip(METRICS).map(|(v, (_, k))| v * k).sum()
    }
    pub fn add(&mut self, o: &Metrics) {
        for (i, v) in o.values().into_iter().enumerate() {
            *self.slot(i) += v;
        }
    }
}

/// One stretch where a property is broken.
#[derive(Clone, Debug, PartialEq)]
pub struct Violation {
    /// A name from [`METRICS`].
    pub kind: &'static str,
    /// Deck (0-based) it is about, if any.
    pub deck: Option<usize>,
    /// Mix bars (0-based, fractional) where it starts and ends.
    pub bar0: f64,
    pub bar1: f64,
    /// Its contribution to the metric.
    pub amount: f64,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:<13}", self.kind)?;
        match self.deck {
            Some(d) => write!(f, " deck {}", d + 1)?,
            None => write!(f, "       ")?,
        }
        write!(f, "  bars {:6.2}–{:6.2}  {:.2}", self.bar0, self.bar1, self.amount)
    }
}

#[derive(Clone, Debug)]
pub struct SceneScore {
    pub name: String,
    pub metrics: Metrics,
    pub cost: f64,
    pub violations: Vec<Violation>,
    /// Handovers the mix has, and lead changes between main decks the policy made.
    pub handovers: usize,
    pub flips: usize,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub scenes: Vec<SceneScore>,
    pub total: Metrics,
    pub cost: f64,
}

impl Report {
    /// One line per scenario (cost and the metrics that are not zero), then the totals.
    pub fn table(&self) -> String {
        let mut s = String::new();
        let line = |name: &str, m: &Metrics, cost: f64| {
            let mut l = format!("{name:<26} {cost:8.1}  ");
            for (v, (n, _)) in m.values().iter().zip(METRICS) {
                if *v > 0.005 {
                    l += &format!(" {n} {v:.1}");
                }
            }
            l + "\n"
        };
        for sc in &self.scenes {
            s += &line(&sc.name, &sc.metrics, sc.cost);
        }
        s += &line("TOTAL", &self.total, self.cost);
        s
    }
    /// Every violation of at least `min_amount`, one per line.
    pub fn violations(&self, min_amount: f64) -> String {
        let mut s = String::new();
        for sc in &self.scenes {
            for v in sc.violations.iter().filter(|v| v.amount >= min_amount) {
                s += &format!("{:<26} {v}\n", sc.name);
            }
        }
        s
    }
}

/// Score a policy on `scenes` (a fresh policy from `make` for each).
pub fn score<P: MixPolicy>(scenes: &[Scene], opts: &ScoreOpts, mut make: impl FnMut() -> P) -> Report {
    let mut out = Report { scenes: Vec::new(), total: Metrics::default(), cost: 0.0 };
    for base in scenes {
        for v in 0..=opts.jitter {
            let scene = if v == 0 { base.clone() } else { jittered(base, v as u64) };
            let r = scene.render(opts.hints);
            let t = truth(&r);
            let mut p = make();
            let outs: Vec<MixOut> = r.frames.iter().map(|f| p.step(f)).collect();
            let sc = score_outputs(&scene.name, &r, &t, &outs);
            out.total.add(&sc.metrics);
            out.cost += sc.cost;
            out.scenes.push(sc);
        }
    }
    out
}

/// Score one scenario's outputs (one [`MixOut`] per frame) against its truth.
pub fn score_outputs(name: &str, r: &Rendered, t: &Truth, outs: &[MixOut]) -> SceneScore {
    let n = r.frames.len();
    assert_eq!(outs.len(), n);
    let fpb = t.fpb;
    let per = 1.0 / fpb; // one frame, in beats
    let bar = |f: usize| f as f64 / fpb / 4.0;
    let is_main = |d: usize| r.roles[d] == Role::Main;
    // per frame, per metric: (deck, amount) of a violation
    let mut flags: Vec<Vec<Option<(Option<usize>, f64)>>> = vec![vec![None; n]; METRICS.len()];
    const LATE: usize = 0;
    const EARLY: usize = 1;
    const WRONG: usize = 2;
    const FLIPS: usize = 3;
    const DIP: usize = 4;
    const OVER: usize = 5;
    const STEAL: usize = 6;
    const COLOUR: usize = 7;
    const LEAK: usize = 8;
    const FLICKER: usize = 9;
    const IGNORED: usize = 10;

    // previous / next clear leader around every frame
    let mut prev_l = vec![None; n];
    let mut next_l = vec![None; n];
    {
        let cr = runs(&t.clear);
        let clear_runs: Vec<_> = cr.iter().filter(|x| x.2.is_some()).collect();
        for (i, &&(a, b, v)) in clear_runs.iter().enumerate() {
            let p = clear_runs[..i].iter().rev().find(|x| x.2 != v).and_then(|x| x.2);
            let nx = clear_runs[i + 1..].iter().find(|x| x.2 != v).and_then(|x| x.2);
            prev_l[a..b].fill(p);
            next_l[a..b].fill(nx);
        }
    }
    let mut flips = 0;
    let mut last_main_lead: Option<usize> = None;
    for f in 0..n {
        let o = &outs[f];
        let lead = o.lead.filter(|&d| d < DECKS);
        // lead
        if let Some(want) = t.leader[f] {
            if lead != Some(want) {
                let k = if lead.is_some() && lead == prev_l[f] {
                    LATE
                } else if lead.is_some() && lead == next_l[f] {
                    EARLY
                } else {
                    WRONG
                };
                flags[k][f] = Some((lead, per));
            }
        }
        if let Some(d) = lead.filter(|&d| is_main(d)) {
            if last_main_lead.is_some() && last_main_lead != Some(d) {
                flips += 1;
                if flips > t.handovers.len() {
                    flags[FLIPS][f] = Some((Some(d), 1.0));
                }
            }
            last_main_lead = Some(d);
        }
        // drive
        let drive: f64 = (0..DECKS).map(|d| (o.weights[d] as f64).clamp(0.0, 1.0) * r.audio[f][d].energy).sum::<f64>().min(1.0);
        let lo = 0.8 * t.r_min[f] - 0.03;
        let hi = 1.25 * t.r_max[f] + 0.1;
        if drive < lo {
            flags[DIP][f] = Some((None, (lo - drive) * per));
        }
        if drive > hi {
            flags[OVER][f] = Some((None, (drive - hi) * per));
        }
        // layers, leaks
        let main_present = (0..DECKS).any(|d| is_main(d) && t.audib_min[f][d] > 0.1);
        let anyone = |not: usize| (0..DECKS).any(|d| d != not && t.audib[f][d] > 0.1);
        for d in 0..DECKS {
            let w = (o.weights[d] as f64).clamp(0.0, 1.0);
            let acc = (o.accents[d] as f64).clamp(0.0, 1.0);
            if !is_main(d) && main_present {
                if lead == Some(d) {
                    flags[STEAL][f] = Some((Some(d), per));
                }
                if w > 0.301 {
                    flags[COLOUR][f] = Some((Some(d), (w - 0.3) * per));
                }
            }
            if t.audib_max[f][d] < 0.02 {
                let mut amount = if w + acc > 0.02 { w + acc } else { 0.0 };
                if lead == Some(d) && anyone(d) {
                    amount += 1.0;
                }
                if amount > 0.0 {
                    flags[LEAK][f] = Some((Some(d), amount * per));
                }
            }
            if !is_main(d) && t.audib_min[f][d] > 0.3 && w + acc < 0.05 {
                flags[IGNORED][f] = Some((Some(d), per));
            }
        }
    }
    // weight flicker: zigzag pivots per deck
    for d in 0..DECKS {
        const THR: f64 = 0.25;
        let w = |f: usize| (outs[f].weights[d] as f64).clamp(0.0, 1.0);
        let mut pivots: Vec<usize> = Vec::new();
        let (mut dir, mut lo, mut hi, mut lo_f, mut hi_f) = (0i32, w(0), w(0), 0usize, 0usize);
        for f in 1..n {
            let x = w(f);
            if dir >= 0 {
                if x > hi {
                    hi = x;
                    hi_f = f;
                }
                if hi - x >= THR {
                    pivots.push(hi_f);
                    dir = -1;
                    lo = x;
                    lo_f = f;
                    continue;
                }
            }
            if dir <= 0 {
                if x < lo {
                    lo = x;
                    lo_f = f;
                }
                if x - lo >= THR {
                    pivots.push(lo_f);
                    dir = 1;
                    hi = x;
                    hi_f = f;
                }
            }
        }
        // each reversal needs the swing into it and the swing out of it confirmed
        pivots.push(if dir > 0 { hi_f } else { lo_f });
        for p in pivots.windows(3) {
            let (a, b, c) = (p[0], p[1], p[2]);
            if (w(b) - w(c)).abs() < THR || (c - a) as f64 >= 4.0 * fpb {
                continue;
            }
            // steady room: no deck's presence moved over the span (a chop on another deck may be answered)
            let steady = (0..DECKS).all(|e| {
                let (mut mn, mut mx) = (f64::MAX, f64::MIN);
                for f in a..=c {
                    mn = mn.min(t.audib[f][e]);
                    mx = mx.max(t.audib[f][e]);
                }
                mx - mn < 0.15
            });
            if steady {
                flags[FLICKER][b] = Some((Some(d), 1.0));
            }
        }
    }
    let mut metrics = Metrics::default();
    let mut violations = Vec::new();
    for (k, fl) in flags.iter().enumerate() {
        let decks: Vec<Option<Option<usize>>> = fl.iter().map(|x| x.map(|y| y.0)).collect();
        for (a, b, v) in runs(&decks) {
            let Some(deck) = v else { continue };
            let amount: f64 = fl[a..b].iter().map(|x| x.unwrap().1).sum();
            *metrics.slot(k) += amount;
            violations.push(Violation { kind: METRICS[k].0, deck, bar0: bar(a), bar1: bar(b), amount });
        }
    }
    violations.sort_by(|a, b| a.bar0.total_cmp(&b.bar0));
    SceneScore { name: name.to_string(), cost: metrics.cost(), metrics, violations, handovers: t.handovers.len(), flips }
}
