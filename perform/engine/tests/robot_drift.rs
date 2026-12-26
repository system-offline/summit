//! A robot DJ on tracks whose tempo changes (a drummer who drifts, a step, a ramp), with the changing-tempo grid and the
//! constant one. Where every beat really is is known here from the list the tracks were made of, not from the engine's
//! grid code: a beat jump goes that many beats, a loop is that many beats long, the screen's beat, bar and tempo are the
//! track's, and a deck with SYNC runs with its master and doesn't drift.
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::grid::{GridMode, GridSet, GridSpec, GridsSpec, Marker};
use perform_engine::state::{DeckSnap, Snapshot};
use perform_engine::{Command, HotcueAction, Track};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};

const SR: u32 = 44_100;
const BLOCK: usize = 256;
const DT: f64 = BLOCK as f64 / SR as f64;
const LEN: f64 = 150.0;
const N: usize = 3;
const SONGS: usize = 4;

fn env(k: &str) -> Option<u64> {
    std::env::var(k).ok().and_then(|s| s.parse().ok())
}
struct Rng(u64);
impl Rng {
    fn n(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n
    }
    fn f(&mut self) -> f64 {
        self.n(1 << 20) as f64 / (1 << 20) as f64
    }
    fn of<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.n(v.len())]
    }
}

fn tempo(k: usize, t: f64) -> f64 {
    match k {
        0 => 124.0 + 3.0 * (t / 9.0).sin(),
        1 if t < 60.0 => 128.0,
        1 => 122.0,
        2 => 126.0,
        _ => 100.0 + 0.1 * t,
    }
}
struct Song {
    track: Arc<Track>,
    grids: Arc<GridSet>,
    beats: Vec<f64>,
    bpm: f64,
}
const FIRST: f64 = 0.2;
fn songs() -> &'static [Song] {
    static S: OnceLock<Vec<Song>> = OnceLock::new();
    S.get_or_init(|| {
        (0..SONGS)
            .map(|k| {
                let mut beats = vec![FIRST];
                while *beats.last().unwrap() < LEN {
                    let t = *beats.last().unwrap();
                    beats.push(t + 60.0 / tempo(k, t));
                }
                let bpm = 60.0 * (beats.len() - 1) as f64 / (beats.last().unwrap() - FIRST);
                let markers = beats.windows(2).enumerate().map(|(i, w)| Marker { time: w[0], bpm: 60.0 / (w[1] - w[0]), beat_in_bar: (i % 4) as u8 + 1, flags: 0 }).collect();
                let spec = |markers| GridSpec { bpm, first_beat: FIRST, beats_per_bar: 4, markers, confidence: Some(0.95), source: Some("analyzed".into()) };
                let both = GridsSpec { static_: Some(spec(vec![])), dynamic: Some(spec(markers)), mode: Some(GridMode::Dynamic) };
                Song {
                    track: Arc::new(Track::from_samples(vec![0.01; 2 * (LEN * SR as f64) as usize], SR, Some(bpm))),
                    grids: Arc::new(GridSet::from_spec(&both, SR)),
                    beats,
                    bpm,
                }
            })
            .collect()
    })
}
/// The beat (counted from the first, with its fraction) at `t` of song `k`, by the grid the deck uses.
fn beat(k: usize, moving: bool, t: f64) -> f64 {
    let s = &songs()[k];
    if !moving {
        return (t - FIRST) * s.bpm / 60.0;
    }
    let i = s.beats.partition_point(|&b| b <= t).clamp(1, s.beats.len() - 1) - 1;
    i as f64 + (t - s.beats[i]) / (s.beats[i + 1] - s.beats[i])
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Cmd(Command),
    Load(u8, u8),
    Rest,
}
#[derive(Clone, Copy, Debug)]
struct Step(Act, u32);

fn script(seed: u64, n: usize) -> Vec<Step> {
    use Command::*;
    let mut r = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
    // SYNC as tempo only (the app's own setting) and with its hold on the beat.
    let phase = Step(Act::Cmd(SyncPhase { on: seed % 3 == 0 }), 1);
    std::iter::once(phase)
        .chain((0..n).map(|_| {
            let deck = r.n(N) as u8;
            let a = match r.n(26) {
                0..=3 => Act::Cmd(Play { deck }),
                4 => Act::Cmd(Pause { deck }),
                5..=7 => Act::Cmd(SyncMode { deck, on: r.n(4) > 0 }),
                8 => Act::Cmd(Master { deck }),
                9..=11 => Act::Cmd(BeatJump { deck, beats: r.of(&[-16.0, -4.0, -1.0, 0.5, 1.0, 4.0, 8.0, 32.0]) }),
                12..=14 => Act::Cmd(Loop { deck, beats: r.of(&[0.0, 0.0, 0.5, 1.0, 4.0, 8.0, 16.0]) }),
                15 | 16 => Act::Cmd(SyncGrid { deck, mode: r.of(&[GridMode::Static, GridMode::Dynamic]) }),
                17 | 18 => Act::Cmd(Seek { deck, seconds: 5.0 + 110.0 * r.f() }),
                19 => Act::Cmd(Hotcue { deck, index: r.n(3) as u8, action: HotcueAction::Trigger, seconds: None }),
                20 => Act::Cmd(Pitch { deck, value: r.of(&[0.0, 0.4, -0.6]) }),
                21 => Act::Cmd(Quantize { deck, on: r.n(2) == 0 }),
                22 => Act::Cmd(Keylock { deck, on: r.n(2) == 0 }),
                23 => Act::Load(deck, r.n(SONGS) as u8),
                _ => Act::Rest,
            };
            // (Now and then long enough to hear two decks drift apart.)
            Step(a, ((if r.n(3) == 0 { 9.0 } else { r.f() }) / DT) as u32)
        }))
        .collect()
}

struct Booth {
    c: Core,
    h: CoreHandle,
    on: [usize; N],
    gen: u64,
    buf: Vec<f32>,
    host: f64,
}
impl Booth {
    fn new() -> Booth {
        let (mut c, h) = Core::new(SR);
        c.set_measure(false);
        let mut b = Booth { c, h, on: [0; N], gen: 0, buf: vec![0.0; 2 * BLOCK], host: 1000.0 };
        for d in 0..N as u8 {
            b.act(Act::Cmd(Command::Quantize { deck: d, on: false }));
            b.act(Act::Load(d, d));
            for (i, s) in [12.34, 57.7, 90.1].into_iter().enumerate() {
                b.act(Act::Cmd(Command::Hotcue { deck: d, index: i as u8, action: HotcueAction::Set, seconds: Some(s) }));
            }
            b.act(Act::Cmd(Command::Seek { deck: d, seconds: 20.0 + 13.3 * d as f64 }));
        }
        b.act(Act::Cmd(Command::Play { deck: 0 }));
        b.act(Act::Cmd(Command::Play { deck: 1 }));
        b.go(40);
        b
    }
    fn act(&mut self, a: Act) {
        match a {
            Act::Cmd(c) => self.h.command(c).unwrap(),
            Act::Load(deck, k) => {
                self.gen += 1;
                let s = &songs()[k as usize];
                self.on[deck as usize] = k as usize;
                self.h.send(Msg::Load { deck, track: s.track.clone(), gen: self.gen }).unwrap();
                self.h.send(Msg::Grids { deck, gen: self.gen, grids: s.grids.clone() }).unwrap();
            }
            Act::Rest => {}
        }
    }
    fn go(&mut self, blocks: u32) {
        for _ in 0..blocks {
            self.host += DT;
            self.c.set_host_time(self.host);
            self.c.render(&mut self.buf);
            self.h.collect_garbage();
        }
    }
}

const RULES: [&str; 6] = ["beat jump", "loop length", "loop start on the beat", "beat, bar, tempo shown", "synced tempo", "synced drift"];
static ASKED: [AtomicU64; RULES.len()] = [const { AtomicU64::new(0) }; RULES.len()];

struct Seen {
    key: String,
    step: usize,
    why: String,
}

fn play(steps: &[Step]) -> Vec<Seen> {
    let mut b = Booth::new();
    let mut out = Vec::new();
    for (i, &Step(a, rest)) in steps.iter().enumerate() {
        let mut say = |key: &str, why: String| out.push(Seen { key: key.into(), step: i, why });
        let was = b.h.snapshot();
        b.act(a);
        b.go(12);
        let now = b.h.snapshot();
        let at = |k: &DeckSnap, d: usize, t: f64| beat(b.on[d], k.grid_mode == 1, t);
        let has = |k: &DeckSnap| !k.loop_start.is_nan();
        if let Act::Cmd(c) = a {
            let d = c.deck().unwrap_or(0) as usize;
            let (x, y) = (&was.decks[d], &now.decks[d]);
            match c {
                // (Held on the beat by SYNC, half a beat isn't somewhere it can stay.)
                Command::BeatJump { beats, .. } if !has(x) && !has(y) && !(y.synced && beats.fract() != 0.0) => {
                    let gone = if y.playing { 12.0 * DT * y.rate } else { 0.0 };
                    let (from, to) = (at(y, d, x.position), at(y, d, y.position - gone));
                    let end = from + beats;
                    if end > 2.0 && end < at(y, d, LEN - 3.0) && x.position > 1.0 && y.position < LEN - 1.0 {
                        ASKED[0].fetch_add(1, Relaxed);
                        // (SYNC may move it by its own correction.)
                        if (to - from - beats).abs() > if y.synced { 0.12 } else { 0.03 } {
                            say("a beat jump goes that many beats", format!("deck {d} song {}: asked {beats}, went {:.3}; {:.3} -> {:.3}, grid {}, synced {}, quantize {}", b.on[d], to - from, x.position, y.position, y.grid_mode, y.synced, y.quantize));
                        }
                    }
                }
                // (The same button again leaves the loop as it is, on whichever grid it was set.)
                Command::Loop { beats, .. } if beats > 0.0 && has(y) && y.loop_asked == 0.0 && (x.loop_start, x.loop_end) != (y.loop_start, y.loop_end) => {
                    let (s, e) = (at(y, d, y.loop_start), at(y, d, y.loop_end));
                    if y.loop_start > 1.0 && y.loop_end < LEN - 2.0 {
                        ASKED[1].fetch_add(1, Relaxed);
                        if (e - s - beats).abs() > 0.01 {
                            say("a loop is as many beats long as asked", format!("deck {d} song {}: asked {beats}, is {:.3}; {:.3}..{:.3}, grid {}", b.on[d], e - s, y.loop_start, y.loop_end, y.grid_mode));
                        }
                        if y.quantize && !has(x) {
                            ASKED[2].fetch_add(1, Relaxed);
                            if (s - s.round()).abs() > 0.01 {
                                say("with quantize a loop starts on the beat", format!("deck {d} song {}: starts at beat {s:.3}, grid {}", b.on[d], y.grid_mode));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        // What the screen says of beat, bar and tempo.
        for d in 0..N {
            let k = &now.decks[d];
            if !k.loaded || k.beat.is_nan() || k.position < 3.0 || k.position > LEN - 5.0 {
                continue;
            }
            ASKED[3].fetch_add(1, Relaxed);
            let t = at(k, d, k.position);
            let off = k.beat - t;
            let how = format!("deck {d} song {} at {:.3}, grid {}", b.on[d], k.position, k.grid_mode);
            if (off - off.round()).abs() > 0.02 {
                say("the beat shown is the track's", format!("{how}: shows {:.3}, is {t:.3}", k.beat));
            }
            if (t.fract() - 0.5).abs() < 0.45 && k.beat_in_bar as i64 != (t.floor() as i64).rem_euclid(4) + 1 {
                say("the place in the bar shown is the track's", format!("{how}: shows {}, is beat {t:.3}", k.beat_in_bar));
            }
            let real = if k.grid_mode == 1 { tempo(b.on[d], k.position) } else { songs()[b.on[d]].bpm };
            if (k.local_bpm / real - 1.0).abs() > 0.012 && !(b.on[d] == 1 && (k.position - 60.0).abs() < 3.0) {
                say("the tempo shown is the track's there", format!("{how}: shows {:.2}, is {real:.2}", k.local_bpm));
            }
        }
        // Left alone for a while: does SYNC hold?
        let first = rest.min((3.0 / DT) as u32);
        b.go(first);
        let x = b.h.snapshot();
        b.go(rest - first);
        let y = b.h.snapshot();
        if (rest - first) as f64 * DT > 4.0 {
            hold(&b.on, &x, &y, (rest - first) as f64 * DT, &mut say);
        }
    }
    out
}

fn hold(on: &[usize; N], x: &Snapshot, y: &Snapshot, secs: f64, say: &mut impl FnMut(&str, String)) {
    let m = y.master;
    if m < 0 || x.master != m || m as usize >= N {
        return;
    }
    let runs = |d: usize| {
        let (a, b) = (&x.decks[d], &y.decks[d]);
        a.playing && b.playing && a.loop_start.is_nan() && b.loop_start.is_nan() && a.gen == b.gen && a.position > 3.0 && b.position < LEN - 5.0 && b.position > a.position
    };
    let m = m as usize;
    if !runs(m) {
        return;
    }
    let gone = |d: usize| {
        let moving = y.decks[d].grid_mode == 1;
        beat(on[d], moving, y.decks[d].position) - beat(on[d], moving, x.decks[d].position)
    };
    for d in (0..N).filter(|&d| d != m && runs(d) && x.decks[d].synced && y.decks[d].synced) {
        let ratio = gone(d) / gone(m);
        let near = [0.25, 0.5, 1.0, 2.0, 4.0].into_iter().min_by(|a: &f64, b: &f64| (ratio / a).ln().abs().total_cmp(&(ratio / b).ln().abs())).unwrap();
        let how = format!(
            "deck {d} (song {}, grid {}) on deck {m} (song {}, grid {}): {:.3} beats against {:.3} in {secs:.1} s, rates {:.4} and {:.4}, from {:.2} and {:.2}, range {}",
            on[d], y.decks[d].grid_mode, on[m], y.decks[m].grid_mode, gone(d), gone(m), y.decks[d].rate, y.decks[m].rate, x.decks[d].position, x.decks[m].position, y.decks[d].pitch_range
        );
        ASKED[4].fetch_add(1, Relaxed);
        if (ratio / near - 1.0).abs() > 0.02 {
            say("a synced deck runs at its master's tempo", how);
            continue;
        }
        ASKED[5].fetch_add(1, Relaxed);
        let drift = gone(d) - near * gone(m);
        // (Bending back onto the beat isn't drifting: it ends nearer to it than it began.)
        let apart = |s: &Snapshot| {
            let p = |e: usize| beat(on[e], y.decks[e].grid_mode == 1, s.decks[e].position) * if e == m { near } else { 1.0 };
            let q = p(d) - p(m);
            (q - q.round()).abs()
        };
        let back = !y.decks[d].sync_error_ms.is_nan() && (apart(y) < apart(x) - 0.03 || apart(y) < 0.02);
        if drift.abs() > 0.06 && !back {
            say("a synced deck doesn't drift", format!("{drift:+.3} beats; {how}"));
        }
    }
}

fn shrink(steps: &[Step], key: &str) -> (Vec<Step>, String) {
    let fails = |s: &[Step]| play(s).into_iter().find(|x| x.key == key).map(|x| (x.step, x.why));
    let mut s = steps.to_vec();
    let mut why = String::new();
    if let Some((at, w)) = fails(&s) {
        s.truncate(at + 1);
        why = w;
    }
    let mut chunk = (s.len() / 2).max(1);
    loop {
        let (mut i, mut cut) = (0, false);
        while i < s.len() {
            let mut t = s.clone();
            t.drain(i..(i + chunk).min(t.len()));
            match fails(&t) {
                Some((_, w)) => (s, why, cut) = (t, w, true),
                None => i += chunk,
            }
        }
        if chunk == 1 && !cut {
            return (s, why);
        }
        chunk = if cut { chunk } else { (chunk / 2).max(1) };
    }
}

type Found = BTreeMap<String, (usize, u64, usize, String)>;
fn hunt(from: u64, runs: u64, n: usize) -> Found {
    let threads = env("ROBOT_THREADS").unwrap_or(4);
    let mut all = Found::new();
    songs();
    std::thread::scope(|sc| {
        let jobs: Vec<_> = (0..threads).map(|t| sc.spawn(move || (from + t..from + runs).step_by(threads as usize).map(|seed| (seed, play(&script(seed, n)))).collect::<Vec<_>>())).collect();
        for (seed, bad) in jobs.into_iter().flat_map(|j| j.join().unwrap()) {
            for x in bad {
                let e = all.entry(x.key).or_insert((0, seed, x.step, x.why.clone()));
                e.0 += 1;
                if x.step < e.2 {
                    (e.1, e.2, e.3) = (seed, x.step, x.why);
                }
            }
        }
    });
    all
}

#[test]
fn beats_loops_and_sync_hold_on_a_drummer() {
    let bad: Vec<String> = hunt(1, 40, 40).into_iter().map(|(k, f)| format!("{k} (seed {}): {}", f.1, f.3)).collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(ASKED.iter().all(|n| n.load(Relaxed) > 3), "a rule was never put to the test: {ASKED:?}");
}

/// `ROBOT_RUNS=200 cargo test --profile fasttest -p perform_engine --test robot_drift -- --ignored --nocapture`
#[test]
#[ignore = "long: the hunt itself"]
fn a_long_night_with_a_drummer() {
    let (runs, n) = (env("ROBOT_RUNS").unwrap_or(100), env("ROBOT_STEPS").unwrap_or(40) as usize);
    let t0 = std::time::Instant::now();
    let found = hunt(env("ROBOT_FROM").unwrap_or(1), runs, n);
    println!("[drift] {runs} sets of {n} presses in {:.1} s, {} kinds", t0.elapsed().as_secs_f64(), found.len());
    println!("asked: {}", RULES.iter().zip(&ASKED).map(|(r, n)| format!("{r} {}", n.load(Relaxed))).collect::<Vec<_>>().join(", "));
    for (k, f) in &found {
        let (few, why) = shrink(&script(f.1, n), k);
        println!("{k}  [{}, seed {}]\n    {why}\n      {}", f.0, f.1, few.iter().map(|x| format!("{:?}, then {:.2} s", x.0, x.1 as f64 * DT)).collect::<Vec<_>>().join("\n      "));
    }
}
