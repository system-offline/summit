//! A robot DJ: random but plausible presses on three playing decks, and after each one the question the other random
//! tests (live_set.rs, dj_monkey.rs) don't ask: did the press do what it says, and nothing else? The rules are in
//! robot_dj/rules.rs.
#[path = "robot_dj/robot.rs"]
mod robot;
#[path = "robot_dj/rules.rs"]
mod rules;
use robot::*;
use std::collections::BTreeMap;

fn env(k: &str) -> Option<u64> {
    std::env::var(k).ok().and_then(|s| s.parse().ok())
}

/// Seeds `from..from+runs` on a few threads: each broken rule, how often, and the seed that broke it soonest.
fn hunt(from: u64, runs: u64, steps: usize) -> BTreeMap<String, (usize, u64, usize, String)> {
    let threads = env("ROBOT_THREADS").unwrap_or(4);
    let mut all: BTreeMap<String, (usize, u64, usize, String)> = BTreeMap::new();
    std::thread::scope(|s| {
        let jobs: Vec<_> = (0..threads)
            .map(|t| s.spawn(move || (from + t..from + runs).step_by(threads as usize).map(|seed| (seed, play(&script(seed, steps)))).collect::<Vec<_>>()))
            .collect();
        for (seed, bad) in jobs.into_iter().flat_map(|j| j.join().unwrap()) {
            for (key, (at, why)) in bad {
                let e = all.entry(key).or_insert((0, seed, at, why.clone()));
                e.0 += 1;
                if at < e.2 {
                    (e.1, e.2, e.3) = (seed, at, why);
                }
            }
        }
    });
    all
}

/// Bugs the robot saw (D… = the 2026-12-26 bug list, R… = its own finds), all fixed: each by the fewest presses that
/// showed it, and the rule they broke.
fn bugs() -> Vec<(&'static str, &'static str, Vec<Act>)> {
    use perform_engine::command::HotcueAction::Trigger;
    use perform_engine::Command::*;
    use perform_engine::JogMode::Scratch;
    use Act::{Cmd, Grid, Load, Rest};
    let slip = Cmd(Slip { deck: 0, on: true });
    let pause = Cmd(Pause { deck: 0 });
    let play = Cmd(Play { deck: 0 });
    let sync = Cmd(SyncMode { deck: 1, on: true });
    let hot = Cmd(Hotcue { deck: 0, index: 2, action: Trigger, seconds: None });
    let on = Cmd(Loop { deck: 0, beats: 2.0 });
    let off = Cmd(Loop { deck: 0, beats: 0.0 });
    vec![
        ("D3 CUE after the track ran out moves the cue point to the end", "CUE after the track ran out goes back to the cue point | Cue down", vec![Cmd(Seek { deck: 0, seconds: 39.9 }), Rest, Cmd(Cue { deck: 0, down: true })]),
        ("D6 SLIP, pause, hot cue: plays from the hidden place", "a hot cue plays from its place | Hotcue Trigger", vec![slip, pause, hot]),
        ("D7 the tempo range moves a synced deck's tempo", "a playing deck's tempo only changes when told | PitchRange", vec![sync, Cmd(PitchRange { deck: 1, percent: 50.0 })]),
        ("D7 the tempo range drops SYNC", "SYNC stays on until switched off | PitchRange", vec![sync, Cmd(PitchRange { deck: 1, percent: 50.0 })]),
        ("D8 x2 on a synced deck's grid: half speed", "a playing deck's tempo only changes when told | Grid x2", vec![sync, Grid(1, 2.0)]),
        ("D9 no beat grid and SYNC on: a dead tempo fader", "the tempo fader sets the tempo | Pitch", vec![Cmd(SyncMode { deck: 2, on: true }), Cmd(Pitch { deck: 2, value: 0.5 })]),
        ("D146 MASTER on a paused deck changes the playing one's tempo", "a playing deck's tempo only changes when told | Master on another deck", vec![pause, sync, Cmd(Master { deck: 0 })]),
        ("D147 SLIP, hand on, CUE, hand off: leaves the cue point", "letting go of the platter leaves the deck on its cue point | JogTouch up", vec![slip, Cmd(JogTouch { deck: 0, down: true }), Cmd(Cue { deck: 0, down: true }), Cmd(JogTouch { deck: 0, down: false })]),
        ("D148 SLIP REVERSE in a loop: leaving the loop throws the deck ahead", "leaving a loop goes on from there | Loop off", vec![on, Cmd(SlipReverse { deck: 0, on: true }), Cmd(SlipReverse { deck: 0, on: false }), Rest, off]),
        ("D149 SLIP, a loop set while paused: leaving it jumps back", "SLIP comes back to where the music would be | Loop off", vec![pause, slip, on, play, off]),
        ("D150 paused, SLIP on: the platter snaps back", "letting go of the platter leaves a stopped deck where the hand put it | JogTouch up", vec![pause, slip, Cmd(JogTouch { deck: 0, down: true }), Cmd(Jog { deck: 0, delta: 500.0, mode: Scratch }), Rest, Cmd(JogTouch { deck: 0, down: false })]),
        ("R1 x2 or /2 on the leader's grid: the synced deck goes to double or half speed", "a playing deck's tempo only changes when told | Grid x0.5 on another deck", vec![sync, Grid(0, 0.5)]),
        ("R2 SLIP, pause, a click on the waveform, PLAY: starts from the hidden place", "a deck goes on from where it is | Play", vec![slip, pause, Cmd(Seek { deck: 0, seconds: 30.0 }), play]),
        ("R4 a track loaded with SLIP REVERSE held: SLIP stays on, PLAY after a pause starts elsewhere", "a deck goes on from where it is | Play", vec![Cmd(SlipReverse { deck: 0, on: true }), Load(0, 1), play, pause, play]),
        ("R5 the platter turned from the side on a stopped deck with a loop: out of it, still lit", "a lit loop holds the deck | hands off", vec![pause, Cmd(Loop { deck: 0, beats: 0.5 }), Cmd(Jog { deck: 0, delta: 250.0, mode: Scratch }), play, Rest]),
        ("R7 SYNC on a paused deck in a loop: out of it, still lit", "a lit loop holds the deck | hands off", vec![Cmd(Pause { deck: 1 }), Cmd(Seek { deck: 1, seconds: 9.75 }), Cmd(Loop { deck: 1, beats: 0.25 }), Rest, sync, Cmd(Play { deck: 1 }), Rest]),
        ("R8 paused during SLIP REVERSE: SLIP stays lit, PLAY starts elsewhere", "a deck goes on from where it is | Play", vec![Cmd(SlipReverse { deck: 0, on: true }), Rest, pause, Cmd(SlipReverse { deck: 0, on: false }), play]),
        ("R9 CUE let go outside a loop moved meanwhile: it stays lit, the jog puts it out", "a loop only changes when told | Jog", vec![pause, Cmd(Seek { deck: 0, seconds: 25.0 }), Cmd(Cue { deck: 0, down: true }), Cmd(Cue { deck: 0, down: false }), Cmd(Loop { deck: 0, beats: 1.0 }), Cmd(Cue { deck: 0, down: true }), Cmd(BeatJump { deck: 0, beats: -16.0 }), Cmd(Cue { deck: 0, down: false }), Cmd(Jog { deck: 0, delta: -15.0, mode: perform_engine::JogMode::Nudge })]),
        ("R10 a loop set under a hand resting at the start: thrown to its end, PLAY runs out of it", "a lit loop holds the deck | hands off", vec![Load(0, 1), Cmd(JogTouch { deck: 0, down: true }), Cmd(Jog { deck: 0, delta: -37.0, mode: Scratch }), Rest, Cmd(Loop { deck: 0, beats: 2.0 }), Rest, Cmd(JogTouch { deck: 0, down: false }), play, Rest]),
        ("R3 the same with quantize on", "a lit loop holds the deck | hands off", vec![Cmd(Quantize { deck: 0, on: true }), Cmd(Seek { deck: 0, seconds: 9.55 }), Cmd(Reverse { deck: 0, on: true }), on, Rest]),
        ("R3 a loop set while playing backwards, the nearest beat ahead: lit, but the deck runs away from it", "a lit loop holds the deck | hands off", vec![Cmd(Seek { deck: 0, seconds: 9.55 }), Cmd(Reverse { deck: 0, on: true }), on, Rest]),
    ]
}

/// Rules known to break, not fixed yet: key and why.
const KNOWN: &[(&str, &str)] = &[];

fn known(key: &str) -> bool {
    KNOWN.iter().any(|k| k.0 == key)
}

fn steps(presses: &[Act]) -> Vec<Step> {
    presses.iter().map(|&a| Step(a, 150)).collect()
}

/// The robot plays; a rule broken in a way nobody has written down yet fails, with the presses that do it.
#[test]
fn every_press_does_what_it_says_and_nothing_else() {
    let new: Vec<String> = hunt(1, 100, 60)
        .into_iter()
        .filter(|(key, _)| !known(key))
        .map(|(key, (_, seed, ..))| {
            let (few, why) = shrink(&script(seed, 60), &key);
            format!("{key} (seed {seed})\n    {why}\n      {}", told(&few))
        })
        .collect();
    assert!(new.is_empty(), "{}", new.join("\n"));
}

/// None of these again. (On the engine of 2026-12-26 before the fixes, each was seen: the robot has eyes for them.)
#[test]
fn fixed_bugs_stay_fixed() {
    let back: Vec<String> = bugs().into_iter().filter_map(|(name, key, presses)| play(&steps(&presses)).remove(key).map(|(_, why)| format!("{name}: back again: {why}"))).collect();
    assert!(back.is_empty(), "{}", back.join("\n"));
}

/// `ROBOT_RUNS=2000 ROBOT_FROM=1 cargo test --profile fasttest -p perform_engine --test robot_dj -- --ignored --nocapture`
#[test]
#[ignore = "long: the hunt itself"]
fn a_long_night() {
    let steps = env("ROBOT_STEPS").unwrap_or(60) as usize;
    let t0 = std::time::Instant::now();
    let runs = env("ROBOT_RUNS").unwrap_or(200);
    let found = hunt(env("ROBOT_FROM").unwrap_or(1), runs, steps);
    println!("[robot] {runs} sets of {steps} presses in {:.1} s, {} rules broken", t0.elapsed().as_secs_f64(), found.len());
    let shrunk: Vec<String> = std::thread::scope(|s| {
        let jobs: Vec<_> = found.iter().map(|(key, (n, seed, _, _))| s.spawn(move || {
            let (few, why) = shrink(&script(*seed, steps), key);
            format!("{}{key}  [{n} of {runs} sets, seed {seed}]\n    {why}\n      {}", if known(key) { "" } else { "NEW " }, told(&few))
        })).collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect()
    });
    println!("{}", shrunk.join("\n"));
}
