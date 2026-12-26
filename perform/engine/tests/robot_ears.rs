//! A robot DJ with ears: random presses on three decks, the mixer, stems, effects and the sampler, and after each the
//! master and the headphones are listened to. Every deck's every stem is a tone of its own, and the vocal's tone tells the
//! second of the song it comes from, so what is heard can be held against what the screen says: nothing sounds that is off,
//! everything that is on sounds at its level and its pitch, the music is the one under the playhead, and once effects are
//! off and the knobs back, it all sounds as at the start.
use perform_engine::command::{XfSide, DECKS};
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::fx::{BuildKind, ColourKind, FxKind, MASTER};
use perform_engine::grid::GridSet;
use perform_engine::sampler::{SampleAudio, SampleMode};
use perform_engine::state::Snapshot;
use perform_engine::stems::{StemAction, StemSet};
use perform_engine::{Command, EqBand, HotcueAction, Track};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};

const SR: u32 = 48_000;
const BLOCK: usize = 512;
const LEN: f64 = 60.0;
const N: usize = 3;
/// How long is listened to.
const EAR: usize = 38 * BLOCK;
const STEMS: [&str; 4] = ["vocals", "drums", "bass", "instruments"];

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

const LOUD: f64 = 0.03;
/// The tone of a stem of song `k`; the vocal's goes up and down with the second of the song.
fn tone(k: usize, stem: usize, second: i64) -> f64 {
    match stem {
        0 => [1500.0, 2150.0, 3080.0, 4400.0][k] * (1.0 + 0.045 * second.rem_euclid(5) as f64),
        1 => [420.0, 505.0, 606.0, 727.0][k],
        2 => [60.0, 78.0, 101.0, 131.0][k],
        _ => [170.0, 204.0, 245.0, 294.0][k],
    }
}
const BPM: [f64; 4] = [126.0, 128.0, 122.0, 0.0];

struct Song {
    track: Arc<Track>,
    stems: Arc<StemSet>,
    grid: Arc<GridSet>,
}
fn songs() -> &'static [Song] {
    static S: OnceLock<Vec<Song>> = OnceLock::new();
    S.get_or_init(|| {
        (0..4)
            .map(|k| {
                let n = (LEN * SR as f64) as usize;
                let part = |s: usize| -> Vec<f32> {
                    let mut ph = 0.0f64;
                    let mut v = Vec::with_capacity(2 * n);
                    for i in 0..n {
                        let x = (LOUD * (std::f64::consts::TAU * ph).sin()) as f32;
                        v.extend([x, x]);
                        ph = (ph + tone(k, s, i as i64 / SR as i64) / SR as f64).fract();
                    }
                    v
                };
                let p: Vec<Vec<f32>> = (0..4).map(part).collect();
                let mix = (0..2 * n).map(|i| p[0][i] + p[1][i] + p[2][i] + p[3][i]).collect();
                let bpm = BPM[k];
                let json = if bpm > 0.0 { format!(r#"{{"static":{{"bpm":{bpm},"first_beat":0.0,"beats_per_bar":4}}}}"#) } else { "{}".into() };
                Song {
                    track: Arc::new(Track::from_samples(mix, SR, (bpm > 0.0).then_some(bpm))),
                    stems: Arc::new(StemSet::from_f32([&p[0], &p[1], &p[2]], SR, "t")),
                    grid: Arc::new(GridSet::from_json(&json, SR).unwrap()),
                }
            })
            .collect()
    })
}

const SAMPLE_HZ: f64 = 6100.0;

/// How loud `hz` is in the left channel (amplitude; Hann window).
fn level(x: &[f32], hz: f64) -> f64 {
    let n = x.len() / 2;
    let w = std::f64::consts::TAU * hz / SR as f64;
    let (c, mut s1, mut s2) = (2.0 * w.cos(), 0.0, 0.0);
    for i in 0..n {
        let h = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
        let s = x[2 * i] as f64 * h + c * s1 - s2;
        (s2, s1) = (s1, s);
    }
    (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt() * 4.0 / n as f64
}
fn db(a: f64) -> f64 {
    20.0 * a.max(1e-9).log10()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Cmd(Command),
    Load(u8, u8),
    Double(u8, u8),
    /// Everything of the deck's channel back to the middle, effects off.
    Home,
    Rest,
}
#[derive(Clone, Copy, Debug)]
struct Step(Act, u32);

fn script(seed: u64, n: usize) -> Vec<Step> {
    use Command::*;
    let mut r = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
    let mut v = Vec::with_capacity(n);
    while v.len() < n {
        let deck = r.n(N) as u8;
        let on = r.n(2) == 0;
        let unit = r.n(2) as u8;
        let a = match r.n(48) {
            0..=3 => Act::Cmd(Play { deck }),
            4 => Act::Cmd(Pause { deck }),
            5 => Act::Cmd(Volume { deck, value: r.of(&[0.0, 1.0, 1.0, 0.5]) }),
            6 | 7 => Act::Cmd(Crossfader { value: r.of(&[0.0, 0.5, 0.5, 1.0]) }),
            8 => Act::Cmd(CrossfaderAssign { deck, side: r.of(&[XfSide::A, XfSide::Thru, XfSide::B]) }),
            9..=11 => Act::Cmd(Stem { deck, stem: r.n(4) as u8, action: r.of(&[StemAction::Toggle, StemAction::On, StemAction::Off, StemAction::Solo, StemAction::Reset]), level: None }),
            12 | 13 => Act::Cmd(Pfl { deck, on }),
            14 => Act::Cmd(Eq { deck, band: r.of(&[EqBand::Low, EqBand::Mid, EqBand::High]), value: r.of(&[0.0, 0.5, 0.5]) }),
            15 => Act::Cmd(Filter { deck, value: r.of(&[0.0, 1.0, 0.5, 0.5]) }),
            16 => Act::Cmd(Colour { deck, value: r.of(&[0.1, 0.9, 0.5, 0.5]) }),
            17 => Act::Cmd(ColourSelect { kind: r.of(&[ColourKind::Off, ColourKind::Filter, ColourKind::Space, ColourKind::DubEcho, ColourKind::Sweep, ColourKind::Pitch, ColourKind::Smash]) }),
            18 | 19 => Act::Cmd(FxOn { unit, on }),
            20 => Act::Cmd(FxSelect { unit, kind: FxKind::ALL[r.n(FxKind::ALL.len())] }),
            21 => Act::Cmd(FxChannel { unit, channel: if r.n(3) == 0 { MASTER } else { deck } }),
            22 => Act::Cmd(FxPart { unit, part: if on { 0 } else { r.n(16) as u8 } }),
            23 => Act::Cmd(FxPad { unit: 2, deck, kind: FxKind::ALL[r.n(FxKind::ALL.len())], beats: r.of(&[0.25, 0.5, 1.0]), part: 0, down: on }),
            24 => Act::Cmd(Build { deck, value: r.of(&[0.0, 1.0, 0.5, 0.5]) }),
            25 => Act::Cmd(BuildSelect { kind: BuildKind::ALL[r.n(BuildKind::ALL.len())] }),
            26 => Act::Cmd(BuildRelease { deck }),
            27 | 28 => Act::Cmd(Keylock { deck, on }),
            29 => Act::Cmd(KeyShift { deck, semitones: r.of(&[0.0, 0.0, 1.0, -2.0, 3.0]) }),
            30 | 31 => Act::Cmd(Pitch { deck, value: r.of(&[0.0, 0.5, -0.7, 0.9]) }),
            32 => Act::Cmd(SyncMode { deck, on }),
            33 => Act::Cmd(Hotcue { deck, index: r.n(4) as u8, action: HotcueAction::Trigger, seconds: None }),
            34 => Act::Cmd(Loop { deck, beats: r.of(&[0.0, 0.0, 8.0, 16.0]) }),
            35 => Act::Cmd(Seek { deck, seconds: r.f() * 40.0 }),
            36 => Act::Cmd(BeatJump { deck, beats: r.of(&[-4.0, 4.0, 1.0]) }),
            37 => Act::Cmd(Reverse { deck, on: r.n(4) == 0 }),
            38 => Act::Cmd(Slip { deck, on }),
            39 => Act::Load(deck, r.n(4) as u8),
            40 => Act::Double(deck, ((deck as usize + 1 + r.n(N - 1)) % N) as u8),
            41 => Act::Cmd(SamplerPad { slot: 0, down: true, deck: 255 }),
            42 => Act::Cmd(SamplerStop { slot: 0 }),
            43 => Act::Cmd(Eject { deck }),
            44 => Act::Cmd(CueMix { value: r.of(&[0.0, 0.0, 1.0]) }),
            45 | 46 => Act::Home,
            _ => Act::Rest,
        };
        v.push(Step(a, 45 + r.n(60) as u32));
    }
    v
}

struct Booth {
    core: Core,
    h: CoreHandle,
    on: [usize; N],
    gen: u64,
    master: Vec<f32>,
    phones: Vec<f32>,
    /// Blocks since the deck's way out was last touched by an effect or a knob, and since the sampler sounded.
    clean: [u32; N],
    quiet_pad: u32,
}

/// Nothing works on the deck's sound.
fn neutral(s: &Snapshot, d: usize) -> bool {
    let k = &s.decks[d];
    k.eq == [0.5; 3]
        && k.filter == 0.5
        && !s.colour.active[d]
        && (s.colour.value[d] == 0.5 || s.colour.kind == ColourKind::Off)
        && !s.build.active[d]
        && s.build.value[d] == 0.5
        && !s.fx.iter().any(|f| f.active && (f.channel as usize == d || f.channel == MASTER))
}

impl Booth {
    fn new() -> Booth {
        let (mut core, h) = Core::new(SR);
        core.set_measure(false);
        let mut b = Booth { core, h, on: [0; N], gen: 0, master: Vec::new(), phones: Vec::new(), clean: [0; N], quiet_pad: 0 };
        for d in 0..N as u8 {
            b.load(d, d);
            for (i, s) in [2.0, 12.0, 25.0, 41.0].into_iter().enumerate() {
                b.cmd(Command::Hotcue { deck: d, index: i as u8, action: HotcueAction::Set, seconds: Some(s) });
            }
            b.cmd(Command::Volume { deck: d, value: 1.0 });
            b.cmd(Command::CrossfaderAssign { deck: d, side: XfSide::Thru });
            b.cmd(Command::Seek { deck: d, seconds: 5.0 + d as f64 });
        }
        let x = (0..SR as usize).flat_map(|i| [(LOUD * (std::f64::consts::TAU * SAMPLE_HZ * i as f64 / SR as f64).sin()) as f32; 2]).collect();
        b.h.send(Msg::Sample { slot: 0, audio: Some(Arc::new(SampleAudio::new(x, SR, None, None))), mode: SampleMode::OneShot, level: 1.0 }).unwrap();
        b.cmd(Command::CueMix { value: 0.0 });
        b.cmd(Command::MasterVolume { value: 1.0 });
        b.cmd(Command::Play { deck: 0 });
        b.run(100);
        b
    }
    fn cmd(&mut self, c: Command) {
        self.h.command(c).unwrap();
    }
    fn load(&mut self, deck: u8, k: u8) {
        self.gen += 1;
        let s = &songs()[k as usize];
        self.h.send(Msg::Load { deck, track: s.track.clone(), gen: self.gen }).unwrap();
        self.h.send(Msg::Grids { deck, gen: self.gen, grids: s.grid.clone() }).unwrap();
        self.h.send(Msg::Stems { deck, gen: self.gen, set: s.stems.clone() }).unwrap();
        self.on[deck as usize] = k as usize;
    }
    fn act(&mut self, a: Act) {
        use Command::*;
        match a {
            Act::Cmd(c) => self.cmd(c),
            Act::Load(d, k) => self.load(d, k),
            Act::Double(deck, from) => {
                let s = self.h.snapshot();
                if s.decks[deck as usize].playing || !s.decks[from as usize].loaded {
                    return;
                }
                self.gen += 1;
                let k = self.on[from as usize];
                self.h.send(Msg::Double { deck, from, track: songs()[k].track.clone(), gen: self.gen }).unwrap();
                self.on[deck as usize] = k;
            }
            Act::Home => {
                for unit in 0..3 {
                    self.cmd(FxOn { unit, on: false });
                }
                for deck in 0..N as u8 {
                    for band in [EqBand::Low, EqBand::Mid, EqBand::High] {
                        self.cmd(Eq { deck, band, value: 0.5 });
                    }
                    self.cmd(Filter { deck, value: 0.5 });
                    self.cmd(Colour { deck, value: 0.5 });
                    self.cmd(Build { deck, value: 0.5 });
                }
            }
            Act::Rest => {}
        }
    }
    fn run(&mut self, blocks: u32) {
        let (mut m, mut p) = ([0f32; 2 * BLOCK], [0f32; 2 * BLOCK]);
        for _ in 0..blocks {
            self.core.render_split(&mut p, &mut m);
            self.h.collect_garbage();
            self.master.extend_from_slice(&m);
            self.phones.extend_from_slice(&p);
            let s = self.h.snapshot();
            for d in 0..N {
                self.clean[d] = if neutral(&s, d) { self.clean[d] + 1 } else { 0 };
            }
            self.quiet_pad = if s.sampler.playing | s.sampler.waiting != 0 { 0 } else { self.quiet_pad + 1 };
        }
        let keep = 4 * EAR;
        for v in [&mut self.master, &mut self.phones] {
            if v.len() > 2 * keep {
                v.drain(..v.len() - keep);
            }
        }
    }
}

/// How often each rule was put to the test (a rule that never is finds nothing).
static ASKED: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
fn asked(rule: usize) {
    ASKED[rule].fetch_add(1, Relaxed);
}

/// What is wrong with what is heard now: `a` when the listening began, `b` at its end.
fn listen(booth: &Booth, a: &Snapshot, b: &Snapshot) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let ear = &booth.master[booth.master.len() - 2 * EAR..];
    let cue = &booth.phones[booth.phones.len() - 2 * EAR..];
    let secs = EAR as f64 / SR as f64;
    let mut open = [0.0f64; N];
    // Where every tone would be now.
    let mut tones: Vec<(usize, usize, f64)> = Vec::new();
    let mut steady = [false; N];
    for d in 0..N {
        let (x, y) = (&a.decks[d], &b.decks[d]);
        let side = match y.xf_assign {
            0 => b.crossfader < 0.99,
            2 => b.crossfader > 0.01,
            _ => true,
        };
        let full = match y.xf_assign {
            0 => b.crossfader < 0.01,
            2 => b.crossfader > 0.99,
            _ => true,
        };
        open[d] = if !side || y.volume == 0.0 { 0.0 } else if full && y.volume == 1.0 { 1.0 } else { 0.5 };
        steady[d] = x.playing && y.playing && x.gen == y.gen && !y.reverse && !y.scratch && (y.position - x.position - secs * y.rate).abs() < 0.01 && (x.rate - y.rate).abs() < 2e-4 && x.key_shift == y.key_shift;
        // (A key shift goes through the stretcher, which holds the key as well.)
        let f = 2f64.powf(y.key_shift / 12.0) * if y.keylock || y.key_shift != 0.0 { 1.0 } else { y.rate };
        (0..4).for_each(|s| tones.push((d, s, f * tone(booth.on[d], s, y.position.floor() as i64))));
    }
    // (A seam or a jump is a short sound of its own, at every pitch.)
    let smooth = (0..N).all(|d| steady[d] || !a.decks[d].running && !b.decks[d].running);
    let same_song = |d: usize| (0..N).any(|e| e != d && booth.on[e] == booth.on[d]);
    let alone = |d: usize, s: usize, hz: f64| !tones.iter().any(|&(e, t, h)| (e, t) != (d, s) && ((h - hz).abs() < if b.decks[e].keylock || b.decks[e].key_shift != 0.0 { 0.08 } else { 0.03 } * hz + 12.0));
    for &(d, s, hz) in &tones {
        let y = &b.decks[d];
        let clean = booth.clean[d] > 160;
        // (Any master effect smears: only judged when no deck is under one.)
        let calm = smooth && (0..N).all(|e| booth.clean[e] > 160);
        if same_song(d) || !alone(d, s, hz) || !y.loaded {
            continue;
        }
        let on = y.stems.on[s] || !y.stems.ready; // (chosen before the stems were there: from then on)
        let (m, p) = (level(ear, hz) / LOUD, level(cue, hz) / LOUD);
        let name = STEMS[s];
        let tell = |rule: &str, x: f64| {
            (
                rule.to_string(),
                format!(
                    "deck {d} {name}: {:.1} dB at {hz:.0} Hz; playing {}, volume {}, crossfader {} side {}, stems {:?} ready {}, keylock {}, rate {:.4}, shift {}, pfl {}, position {:.2}, loop {:.2}..{:.2}",
                    db(x), y.playing, y.volume, b.crossfader, y.xf_assign, y.stems.on, y.stems.ready, y.keylock, y.rate, y.key_shift, y.pfl, y.position, y.loop_start, y.loop_end
                ),
            )
        };
        let stopped = !a.decks[d].running && !y.running && !y.playing;
        if calm {
            asked(if stopped { 0 } else if open[d] == 0.0 { 1 } else if !on && s != 0 { 2 } else { 7 });
        }
        if calm && db(m) > -45.0 {
            if stopped {
                out.push(tell("a stopped deck is silent", m));
            } else if open[d] == 0.0 {
                out.push(tell("a closed fader is silent", m));
            } else if !on && s != 0 {
                out.push(tell("a stem that is off is silent", m));
            }
        }
        if !steady[d] || !clean {
            continue;
        }
        // (The vocal's tone changes with the second: only in the middle of one.)
        let from = a.decks[d].position - 0.12;
        if s == 0 && from.floor() != (y.position + 0.02).floor() {
            continue;
        }
        let slack = if y.keylock || y.key_shift != 0.0 { 4.0 } else { 1.0 };
        if on && open[d] == 1.0 && b.master_volume == 1.0 && calm {
            asked(3);
            if db(m).abs() > slack {
                // The pitch or the place is wrong when the tone is somewhere else.
                let other = (0..5).filter(|&q| q != (y.position.floor() as i64).rem_euclid(5)).find(|&q| s == 0 && db(level(ear, hz / tone(booth.on[d], 0, y.position.floor() as i64) * tone(booth.on[d], 0, q)) / LOUD) > -6.0);
                out.push(match other {
                    Some(q) => (tell("the music heard is where the playhead is", m).0, format!("heard second {q} of 5; {}", tell("", m).1)),
                    None => tell("a stem that is on is heard at its level and pitch", m),
                });
            }
        }
        if on && calm && b.cue_mix == 0.0 {
            asked(if y.pfl { 4 } else { 5 });
            if y.pfl && db(p) < -14.0 {
                out.push(tell("the headphones have a deck with CUE lit", p));
            }
            if !y.pfl && db(p) > -45.0 {
                out.push(tell("the headphones don't have a deck without CUE", p));
            }
        }
    }
    let pad = db(level(ear, SAMPLE_HZ) / LOUD);
    if booth.quiet_pad > 160 && pad > -45.0 && (0..N).all(|e| booth.clean[e] > 160) {
        out.push(("a sampler pad that is dark is silent".into(), format!("{pad:.1} dB")));
    }
    // Something heard that nobody plays.
    if booth.quiet_pad > 160 && (0..N).all(|e| booth.clean[e] > 160 && !a.decks[e].running && !b.decks[e].running) {
        asked(6);
        let peak = ear.iter().chain(cue).fold(0f32, |m, x| m.max(x.abs()));
        if peak > 1e-4 {
            out.push(("nothing plays: silence".into(), format!("peak {:.1} dB", db(peak as f64))));
        }
    }
    out
}

struct Seen {
    key: String,
    step: usize,
    why: String,
}
fn play(steps: &[Step]) -> Vec<Seen> {
    let mut b = Booth::new();
    let mut out = Vec::new();
    let ear = (EAR / BLOCK) as u32;
    for (i, &Step(a, rest)) in steps.iter().enumerate() {
        b.act(a);
        b.run(rest);
        let was = b.h.snapshot();
        b.run(ear);
        let now = b.h.snapshot();
        for d in 0..N {
            if now.decks[d].loaded && !now.decks[d].stems.ready {
                out.push(Seen { key: "a track has its stems".into(), step: i, why: format!("deck {d}") });
            }
        }
        for (key, why) in listen(&b, &was, &now) {
            out.push(Seen { key, step: i, why });
        }
    }
    // At the end everything off and back in the middle: some seconds later nothing works on the sound any more.
    b.act(Act::Home);
    b.run((25.0 * SR as f64 / BLOCK as f64) as u32);
    let s = b.h.snapshot();
    let mut late = |key: String, why: String| out.push(Seen { key, step: steps.len(), why });
    for (u, f) in s.fx.iter().enumerate().filter(|(_, f)| f.active) {
        late(format!("an effect switched off rings out | {:?}", f.kind), format!("unit {u} {f:?}"));
    }
    for d in 0..N {
        if s.colour.active[d] {
            late(format!("a colour knob in the middle does nothing | {:?}", s.colour.kind), format!("deck {d}, value {}", s.colour.value[d]));
        }
        if s.build.active[d] {
            late(format!("a build knob in the middle does nothing | {:?}", s.build.kind), format!("deck {d}: {:?}", s.build));
        }
    }
    for d in 0..N as u8 {
        b.cmd(Command::Reverse { deck: d, on: false });
        b.cmd(Command::Loop { deck: d, beats: 0.0 });
        b.cmd(Command::Seek { deck: d, seconds: 10.2 + 0.1 * d as f64 });
        b.cmd(Command::Play { deck: d });
    }
    b.run(20);
    let was = b.h.snapshot();
    b.run(ear);
    let now = b.h.snapshot();
    out.extend(listen(&b, &was, &now).into_iter().map(|(key, why)| Seen { key: format!("{key} (at the end)"), step: steps.len(), why }));
    out
}

fn shrink(steps: &[Step], key: &str) -> (Vec<Step>, String) {
    let fails = |s: &[Step]| play(s).into_iter().find(|x| x.key == key).map(|x| (x.step, x.why));
    let mut s = steps.to_vec();
    let mut why = String::new();
    if let Some((at, w)) = fails(&s) {
        s.truncate(at + 1); // (past the end: all of it)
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
    let mut all: Found = BTreeMap::new();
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
fn what_is_heard_is_what_the_screen_says() {
    let bad: Vec<String> = hunt(1, 40, 40).into_iter().map(|(k, f)| format!("{k} (seed {}): {}", f.1, f.3)).collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // (Deaf ears find nothing: every rule was put to the test.)
    assert!(ASKED[..7].iter().all(|n| n.load(Relaxed) > 20), "{ASKED:?}");
}

/// `ROBOT_RUNS=300 cargo test --profile fasttest -p perform_engine --test robot_ears -- --ignored --nocapture`
#[test]
#[ignore = "long: the hunt itself"]
fn a_long_night_of_listening() {
    let (runs, n) = (env("ROBOT_RUNS").unwrap_or(100), env("ROBOT_STEPS").unwrap_or(40) as usize);
    let t0 = std::time::Instant::now();
    let found = hunt(env("ROBOT_FROM").unwrap_or(1), runs, n);
    println!("[ears] {runs} sets of {n} presses in {:.1} s, {} kinds", t0.elapsed().as_secs_f64(), found.len());
    const RULES: [&str; 8] = ["stopped: silent", "fader closed: silent", "stem off: silent", "on: at its level", "CUE lit: in the headphones", "CUE dark: not there", "nothing plays: silence", "-"];
    println!("asked: {}", RULES.iter().zip(&ASKED).map(|(r, n)| format!("{r} {}", n.load(Relaxed))).collect::<Vec<_>>().join(", "));
    let told: Vec<String> = std::thread::scope(|s| {
        let j: Vec<_> = found
            .iter()
            .map(|(k, f)| {
                s.spawn(move || {
                    let (few, why) = shrink(&script(f.1, n), k);
                    let few = few.iter().map(|x| format!("{:?}, then {:.2} s", x.0, x.1 as f64 * BLOCK as f64 / SR as f64)).collect::<Vec<_>>().join("\n      ");
                    format!("{k}  [{}, seed {}]\n    {why}\n      {few}", f.0, f.1)
                })
            })
            .collect();
        j.into_iter().map(|j| j.join().unwrap()).collect()
    });
    println!("{}", told.join("\n"));
}
