//! The robot's hands: random but plausible presses on three playing decks, and the smallest set that breaks a rule.
use super::rules::{check, Memory};
use perform_engine::command::{HotcueAction, XfSide};
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::grid::GridSet;
use perform_engine::{Command, JogMode, Track};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

pub const SR: u32 = 44100;
const BLOCK: usize = 256;
pub const DT: f64 = BLOCK as f64 / SR as f64;
/// Blocks after a press before the picture is judged (~70 ms).
const SETTLE: usize = 12;
/// Tempo of each deck's track (0 = no beat grid).
pub const TRACKS: [f64; 3] = [126.0, 128.0, 0.0];
const LEN: f64 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Cmd(Command),
    /// Track `.1` on deck `.0`.
    Load(u8, u8),
    /// Hands off (what the shrinker leaves of a press whose time matters, not its button).
    Rest,
    /// The grid editor: the deck's tempo × this.
    Grid(u8, f64),
}
impl Act {
    pub fn deck(&self) -> Option<u8> {
        match *self {
            Act::Cmd(c) => c.deck(),
            Act::Load(d, _) | Act::Grid(d, _) => Some(d),
            Act::Rest => None,
        }
    }
    /// The press without its numbers.
    pub fn name(&self) -> String {
        match self {
            Act::Load(..) => "Load".into(),
            Act::Rest => "hands off".into(),
            Act::Grid(_, f) => format!("Grid x{f}"),
            Act::Cmd(c) => {
                let s = format!("{c:?}");
                let word = s.split([' ', '{']).next().unwrap_or("").to_string();
                match c {
                    Command::Cue { down, .. } | Command::JogTouch { down, .. } => format!("{word} {}", if *down { "down" } else { "up" }),
                    Command::SlipReverse { on, .. } | Command::Reverse { on, .. } | Command::Slip { on, .. } | Command::SyncMode { on, .. } => format!("{word} {}", if *on { "on" } else { "off" }),
                    Command::Hotcue { action, .. } => format!("{word} {action:?}"),
                    Command::Loop { beats, .. } => format!("{word} {}", if *beats > 0.0 { "on" } else { "off" }),
                    _ => word,
                }
            }
        }
    }
}

/// A press, and how many blocks the hands rest after it.
#[derive(Clone, Copy, Debug)]
pub struct Step(pub Act, pub u16);

pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1)
    }
    fn n(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n
    }
    fn f(&mut self) -> f64 {
        self.n(1 << 20) as f64 / (1 << 20) as f64
    }
    fn b(&mut self) -> bool {
        self.n(2) == 0
    }
    fn of<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.n(v.len())]
    }
}

/// What the hands hold down or have switched on (a person presses a thing again to let it go).
#[derive(Clone, Copy, Default)]
struct Hands {
    touch: bool,
    cue: bool,
    slip: bool,
    rev: bool,
    slip_rev: bool,
    looping: bool,
}

pub fn script(seed: u64, n: usize) -> Vec<Step> {
    let mut r = Rng::new(seed);
    let mut hands = [Hands::default(); TRACKS.len()];
    // (SYNC as tempo only, the app's own setting, and with its hold on the beat.)
    let mut v = vec![Step(Act::Cmd(Command::SyncPhase { on: seed % 2 == 0 }), 0)];
    let mut at = 0u8;
    while v.len() < n {
        // (A person works on one deck for a while.)
        if r.n(5) == 0 {
            at = r.n(TRACKS.len()) as u8;
        }
        let deck = at;
        let h = &mut hands[deck as usize];
        use Command::*;
        // (A hand on the platter mostly turns it or lets go.)
        let pick = if h.touch && r.n(2) == 0 { r.of(&[24, 26, 26]) } else { r.n(34) };
        let act = match pick {
            0..=3 => Act::Cmd(Play { deck }),
            4 | 5 => Act::Cmd(Pause { deck }),
            6 | 7 => {
                h.cue = !h.cue;
                Act::Cmd(Cue { deck, down: h.cue })
            }
            8 => Act::Cmd(Seek { deck, seconds: 1.0 + r.f() * (LEN - 0.5) }),
            9..=11 => Act::Cmd(Hotcue { deck, index: r.n(4) as u8, action: HotcueAction::Trigger, seconds: None }),
            12 => Act::Cmd(Hotcue { deck, index: r.n(4) as u8, action: r.of(&[HotcueAction::Set, HotcueAction::Clear]), seconds: None }),
            13..=15 => {
                h.looping = !h.looping;
                Act::Cmd(Loop { deck, beats: if h.looping { r.of(&[0.25, 0.5, 1.0, 2.0, 4.0, 8.0]) } else { 0.0 } })
            }
            16 => Act::Cmd(Reloop { deck }),
            17 => Act::Cmd(if r.b() { LoopIn { deck } } else { LoopOut { deck } }),
            18 => Act::Cmd(BeatJump { deck, beats: r.of(&[-16.0, -4.0, -1.0, 1.0, 4.0, 16.0]) }),
            19 | 20 => {
                h.slip = !h.slip;
                Act::Cmd(Slip { deck, on: h.slip })
            }
            21 => {
                h.rev = !h.rev;
                Act::Cmd(Reverse { deck, on: h.rev })
            }
            22 | 23 => {
                h.slip_rev = !h.slip_rev;
                Act::Cmd(SlipReverse { deck, on: h.slip_rev })
            }
            24 | 25 => {
                h.touch = !h.touch;
                Act::Cmd(JogTouch { deck, down: h.touch })
            }
            26 => Act::Cmd(Jog { deck, delta: (r.f() - 0.5) * if h.touch { 4000.0 } else { 40.0 }, mode: if h.touch { JogMode::Scratch } else { JogMode::Nudge } }),
            27 => Act::Cmd(Sync { deck }),
            28 => Act::Cmd(SyncMode { deck, on: r.n(4) > 0 }),
            29 => Act::Cmd(Master { deck }),
            30 => Act::Cmd(Pitch { deck, value: r.f() * 2.0 - 1.0 }),
            31 => Act::Cmd(PitchRange { deck, percent: r.of(&[8.0, 16.0, 50.0]) }),
            32 => match r.n(3) {
                0 => Act::Cmd(Quantize { deck, on: r.b() }),
                1 => Act::Cmd(Keylock { deck, on: r.n(3) == 0 }),
                _ => Act::Grid(deck, r.of(&[0.5, 2.0])),
            },
            _ => {
                *h = Hands { touch: h.touch, slip: h.slip, ..Hands::default() };
                Act::Load(deck, r.n(TRACKS.len()) as u8)
            }
        };
        v.push(Step(act, (r.f().powi(2) * 1.5 / DT) as u16));
    }
    v
}

fn track(k: usize) -> Arc<Track> {
    static T: OnceLock<Vec<Arc<Track>>> = OnceLock::new();
    T.get_or_init(|| {
        TRACKS
            .iter()
            .enumerate()
            .map(|(k, &bpm)| {
                let n = (LEN * SR as f64) as usize;
                let v = (0..2 * n).map(|i| (0.1 * (std::f64::consts::TAU * (110.0 + 30.0 * k as f64) * (i / 2) as f64 / SR as f64).sin()) as f32).collect();
                Arc::new(Track::from_samples(v, SR, (bpm > 0.0).then_some(bpm)))
            })
            .collect()
    })[k]
        .clone()
}

struct Booth {
    c: Core,
    h: CoreHandle,
    gen: u64,
    /// Generation and tempo of what is on each deck.
    on: [(u64, f64); TRACKS.len()],
    buf: Vec<f32>,
    host: f64,
}
impl Booth {
    fn new() -> Booth {
        let (mut c, h) = Core::new(SR);
        c.set_measure(false);
        let mut b = Booth { c, h, gen: 0, on: [(0, 0.0); TRACKS.len()], buf: vec![0.0; 2 * BLOCK], host: 1000.0 };
        for deck in 0..TRACKS.len() as u8 {
            b.say(Command::CrossfaderAssign { deck, side: XfSide::Thru });
            b.say(Command::Volume { deck, value: 1.0 });
            b.say(Command::Quantize { deck, on: false });
            b.say(Command::VinylTimes { deck, touch: 0.0, release: 0.0, brake: 0.0, start: 0.0 });
            b.act(Act::Load(deck, deck));
        }
        for _ in 0..SETTLE {
            b.block();
        }
        for deck in 0..TRACKS.len() as u8 {
            // (Cue points and hot cues off the beat, as people set them, and the decks playing.)
            for (i, s) in [3.21, 9.3, 20.05, 31.4].into_iter().enumerate() {
                b.say(Command::Hotcue { deck, index: i as u8, action: HotcueAction::Set, seconds: Some(s) });
            }
            b.say(Command::Seek { deck, seconds: 5.0 });
            b.say(Command::Cue { deck, down: true });
            b.say(Command::Cue { deck, down: false });
            b.say(Command::Seek { deck, seconds: 8.0 + deck as f64 });
            b.say(Command::Play { deck });
        }
        for _ in 0..4 * SETTLE {
            b.block();
        }
        b
    }
    fn say(&mut self, c: Command) {
        self.h.command(c).unwrap();
    }
    fn act(&mut self, a: Act) {
        match a {
            Act::Cmd(c) => self.say(c),
            Act::Rest => {}
            Act::Load(d, k) => {
                self.gen += 1;
                self.on[d as usize] = (self.gen, TRACKS[k as usize]);
                self.h.send(Msg::Load { deck: d, track: track(k as usize), gen: self.gen }).unwrap();
                self.grid(d);
            }
            Act::Grid(d, f) => {
                let bpm = self.on[d as usize].1 * f;
                // (The editor doesn't go further than this either.)
                if (50.0..=260.0).contains(&bpm) {
                    self.on[d as usize].1 = bpm;
                    self.grid(d);
                }
            }
        }
    }
    fn grid(&mut self, d: u8) {
        let (gen, bpm) = self.on[d as usize];
        if bpm > 0.0 {
            let g = GridSet::from_json(&format!(r#"{{"static":{{"bpm":{bpm},"first_beat":0.1,"beats_per_bar":4}}}}"#), SR).unwrap();
            self.h.send(Msg::Grids { deck: d, gen, grids: Arc::new(g) }).unwrap();
        }
    }
    fn block(&mut self) {
        self.host += DT;
        self.c.set_host_time(self.host);
        self.c.render(&mut self.buf);
        self.h.collect_garbage();
    }
    /// `n` blocks on: how far each deck went at its own speed.
    fn go(&mut self, n: usize) -> [f64; TRACKS.len()] {
        let mut moved = [0.0; TRACKS.len()];
        for _ in 0..n {
            let a = self.h.snapshot();
            self.block();
            let b = self.h.snapshot();
            for (d, m) in moved.iter_mut().enumerate() {
                let (x, y) = (&a.decks[d], &b.decks[d]);
                *m += 0.5 * DT * (if x.running { x.speed } else { 0.0 } + if y.running { y.speed } else { 0.0 });
            }
        }
        moved
    }
}

/// Every rule a script breaks: key → (step, why), the first time each.
pub fn play(steps: &[Step]) -> BTreeMap<String, (usize, String)> {
    let mut b = Booth::new();
    let mut mem = [Memory::default(); TRACKS.len()];
    let mut bad = BTreeMap::new();
    for (i, Step(act, rest)) in steps.iter().enumerate() {
        for (act, blocks) in [(Some(*act), SETTLE), (None, *rest as usize)] {
            if blocks == 0 {
                continue;
            }
            let was = b.h.snapshot();
            if let Some(a) = act {
                b.act(a);
            }
            let moved = b.go(blocks);
            let now = b.h.snapshot();
            for x in check(act, &was, &now, &moved, &mut mem, blocks as f64 * DT) {
                bad.entry(x.key).or_insert((i, x.why));
            }
        }
    }
    bad
}

/// The fewest presses that still break `key`.
pub fn shrink(steps: &[Step], key: &str) -> (Vec<Step>, String) {
    let fails = |s: &[Step]| play(s).remove(key);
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
            break;
        }
        chunk = if cut { chunk } else { (chunk / 2).max(1) };
    }
    // Presses kept only for the time they took become rests, and rests run together.
    for i in 0..s.len() {
        let mut t = s.clone();
        t[i].0 = Act::Rest;
        if let Some((_, w)) = fails(&t) {
            (s, why) = (t, w);
        }
    }
    let mut i = 1;
    while i < s.len() {
        if s[i].0 == Act::Rest {
            let mut t = s.clone();
            t[i - 1].1 += t[i].1 + SETTLE as u16;
            t.remove(i);
            if let Some((_, w)) = fails(&t) {
                (s, why) = (t, w);
                continue;
            }
        }
        i += 1;
    }
    (s, why)
}

pub fn told(s: &[Step]) -> String {
    s.iter().map(|Step(a, rest)| format!("{a:?}, then {:.2} s", (*rest as f64 + SETTLE as f64) * DT)).collect::<Vec<_>>().join("\n      ")
}
