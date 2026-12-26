//! A robot at the light desk: it mixes on the real engine and hits light pads at random, and the real renderer runs in
//! step with it at 44 frames a second, through the app's own mapping (`lighting::deck_input`). Beside it runs a twin
//! that sees the same decks and none of the pads, and each show is also read straight from its cues. So "wrong" needs
//! no taste: the lights' clock keeps step with the deck, a deck alone gets its whole show, no light jumps that no show
//! asks for, a held pad does what it says, and after the pads are let go the show is back.
//!
//! `ROBOT_RUNS=200 ROBOT_FROM=1 [ROBOT_SHOWS=<folder of show .json>] cargo test --profile fasttest -p perform_ffi
//!  --test robot_lights -- --ignored --nocapture a_long_night`
#![cfg(feature = "lighting")]
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use perform_engine::command::{EqBand, HotcueAction, XfSide};
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::grid::GridSet;
use perform_engine::{Command, JogMode, Track};
use perform_ffi::lighting::deck_input;
use perform_lighting::energy::EnergyLevel;
use perform_lighting::live::*;
use perform_lighting::render::DeckShow;
use perform_lighting::scene::{Scene, SceneLayer};
use perform_lighting::{Color, DeckLight, FollowMode, Look, MixInput, Renderer, Role, Settings, Show, Venue, DECKS};

const SR: u32 = 44100;
const BLOCK: usize = 512;
const DT: f64 = BLOCK as f64 / SR as f64;
const FRAME: f64 = 1.0 / 44.0;
const LEN: f64 = 300.0;
const N: usize = 3;
const BLUE: Color = Color::rgb(0, 0, 255);
const PINK: Color = Color::rgb(255, 60, 140);

fn env(k: &str) -> Option<u64> {
    std::env::var(k).ok().and_then(|s| s.parse().ok())
}

// ------------------------------------------------------------------ what it plays

fn rig() -> Venue {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../lighting/tests/data/SoundSwitchVenues.bin")).unwrap();
    perform_lighting::soundswitch::venues::import(&b, "MAIN", "robot").unwrap()
}

/// Generated shows of one made-up track, or the shows in `ROBOT_SHOWS`; the last "track" has no show (autoloop).
fn shows() -> &'static Vec<Show> {
    static S: OnceLock<Vec<Show>> = OnceLock::new();
    S.get_or_init(|| {
        // (Low variants are looked for on disk: nowhere near the user's.)
        std::env::set_var("SUMMIT_LIGHTING_DIR", std::env::temp_dir().join(format!("summit-robot-lights-{}", std::process::id())));
        if let Ok(dir) = std::env::var("ROBOT_SHOWS") {
            let mut f: Vec<_> = std::fs::read_dir(dir).unwrap().filter_map(|e| Some(e.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
            f.sort();
            return f.iter().map(|p| Show::from_json(&std::fs::read_to_string(p).unwrap()).unwrap()).filter(|s| s.meta.bpm > 0.0).collect();
        }
        use perform_lighting::generate::{generate_with, GenParams};
        let sr = 22050;
        let (pcm, bpm, off, _) = summit_story(sr);
        let a = perform_lighting::analysis::analyse_pcm_v3(&pcm, sr, bpm, off);
        (1..=4)
            .map(|seed| {
                let mut s = generate_with(&a, &GenParams { seed, movement: 0.9, ideas: perform_lighting::ideas::IdeaParams::auto(), ..GenParams::preset("club") });
                s.meta.track_id = format!("story-{seed}");
                s
            })
            .collect()
    })
}

/// Verse, build, drop, break, twice: a kick, a bass line and noise, loud where they should be.
fn summit_story(sr: u32) -> (Vec<f32>, f64, f64, ()) {
    let (bpm, off) = (124.0, 0.2);
    let spb = 60.0 / bpm;
    let bars = [(8, 0.3, false), (16, 0.6, true), (8, 0.5, false), (16, 1.0, true), (8, 0.2, false), (8, 0.5, false), (16, 1.0, true), (8, 0.3, false)];
    let n = ((off + bars.iter().map(|b| b.0 as f64 * 4.0 * spb).sum::<f64>() + 1.0) * sr as f64) as usize;
    let (mut v, mut x) = (vec![0.0f32; 2 * n], 12345u32);
    for i in 0..n {
        let t = i as f64 / sr as f64 - off;
        if t < 0.0 {
            continue;
        }
        let beat = t / spb;
        let mut b = (beat / 4.0) as usize;
        let Some(&(_, loud, kick)) = bars.iter().find(|s| if b < s.0 { true } else { b -= s.0; false }) else { break };
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        let ph = beat.fract() * spb;
        let tau = std::f64::consts::TAU;
        let k = if kick { (tau * 50.0 * ph).sin() * (-ph * 14.0).exp() } else { 0.0 };
        let bass = if kick { 0.4 * (tau * 82.4 * t).sin() * ((2.0 * beat).fract() > 0.5) as u8 as f64 } else { 0.0 };
        let pad = 0.2 * (tau * 440.0 * t).sin() + 0.15 * (tau * 554.4 * t).sin();
        let hiss = (x as f64 / u32::MAX as f64 - 0.5) * 0.3 * loud * (-(((2.0 * beat).fract()) * 6.0)).exp();
        let s = (0.7 * loud * (0.8 * k + bass + pad) + hiss) as f32;
        (v[2 * i], v[2 * i + 1]) = (s, s);
    }
    (v, bpm, off, ())
}

fn silence() -> Arc<Track> {
    static T: OnceLock<Arc<Track>> = OnceLock::new();
    T.get_or_init(|| Arc::new(Track::from_samples(vec![0.0; 2 * (LEN * SR as f64) as usize], SR, None))).clone()
}

// ------------------------------------------------------------------ presses

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Cmd(Command),
    /// A hand on a knob: `Volume`, `Crossfader`, `Eq` or `Filter` moved there over this long (s).
    Slide(Command, f32),
    /// Show `.1` (or none) on deck `.0`.
    Load(u8, usize),
    Pad(Override),
    LetGo(String),
    AllOff(Option<f32>),
    Scene(bool),
    Master(f32),
    Blackout(bool),
    Energy(bool),
    Follow(FollowMode),
    Rest,
}

impl Act {
    fn name(&self) -> String {
        let word = |s: String| s.split([' ', '{', '(']).next().unwrap_or("").to_string();
        match self {
            Act::Cmd(c) | Act::Slide(c, _) => word(format!("{c:?}")),
            Act::Pad(o) => format!("pad {}", o.kind.name()),
            Act::LetGo(id) => format!("let go of {id}"),
            a => word(format!("{a:?}")),
        }
    }
    fn engine(&self) -> bool {
        matches!(self, Act::Cmd(_) | Act::Slide(..) | Act::Load(..))
    }
    /// Same for both renderers, but it takes a while to get there.
    fn both(&self) -> bool {
        matches!(self, Act::Energy(_) | Act::Follow(_))
    }
}

#[derive(Clone, Debug)]
struct Step(Act, f32);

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

fn pads() -> Vec<Override> {
    let p = |id: &str, kind, i, o| Override { fade_in_ms: i, fade_out_ms: o, ..Override::new(id, kind) };
    vec![
        p("colour", OverrideKind::Color { color: BLUE }, 300.0, 400.0),
        p("colour", OverrideKind::Color { color: PINK }, 300.0, 400.0),
        p("full", OverrideKind::Intensity { level: 1.0, color: Some(Color::WHITE) }, 300.0, 400.0),
        p("dim", OverrideKind::Intensity { level: 0.2, color: None }, 500.0, 500.0),
        p("scheme", OverrideKind::Scheme { scheme: perform_lighting::schemes::LIBRARY[3].id.into(), params: None, realised: vec![] }, 400.0, 400.0),
        p("freeze", OverrideKind::Freeze, 0.0, 400.0),
        p("dark", OverrideKind::Blackout, 300.0, 300.0),
        p("dark", OverrideKind::Blackout, 0.0, 0.0),
        p("speed", OverrideKind::ChaseSpeed { factor: 2.0 }, 0.0, 0.0),
        p("frame", OverrideKind::FreezeFrame { mode: perform_lighting::blocks::FreezeMode::Freeze }, 0.0, 300.0),
        p("strobe", OverrideKind::Strobe { hz: 0.0, every_beats: 0.25, duty: 0.5, color: None }, 0.0, 0.0),
        p("hit", OverrideKind::Flash { color: Some(Color::WHITE), decay_ms: 600.0 }, 0.0, 0.0),
        p("build", OverrideKind::Build { bars: 4, until_drop: false, manual: false, params: Default::default() }, 0.0, 0.0),
        p("build", OverrideKind::Build { bars: 0, until_drop: true, manual: false, params: Default::default() }, 0.0, 0.0),
        p("house", OverrideKind::House { kelvin: 3000.0, level: 0.6 }, 800.0, 800.0),
    ]
}

fn script(seed: u64, n: usize) -> Vec<Step> {
    let mut r = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
    let ns = shows().len();
    let mut v: Vec<Step> = (0..N).map(|d| Step(Act::Load(d as u8, if d == 2 && r.n(3) == 0 { ns } else { r.n(ns) }), 0.0)).collect();
    v.push(Step(Act::Cmd(Command::Volume { deck: 1, value: 0.0 }), 0.0));
    v.push(Step(Act::Cmd(Command::Volume { deck: 2, value: 0.0 }), 0.0));
    v.push(Step(Act::Cmd(Command::Seek { deck: 0, seconds: 20.0 + r.f() * 100.0 }), 0.0));
    v.push(Step(Act::Cmd(Command::Play { deck: 0 }), 3.0));
    let pads = pads();
    let (mut touch, mut looped, mut held) = ([false; N], [false; N], Vec::<String>::new());
    let (mut scene, mut black) = (false, false);
    let mut at = 0u8;
    while v.len() < n {
        if r.n(4) == 0 {
            at = r.n(N) as u8;
        }
        let (deck, d) = (at, at as usize);
        use Command::*;
        let pick = if touch[d] && r.n(2) == 0 { r.of(&[20, 21, 21]) } else { r.n(48) };
        let act = match pick {
            0..=3 => Act::Cmd(Play { deck }),
            4 => Act::Cmd(Pause { deck }),
            5 | 6 => Act::Cmd(Seek { deck, seconds: 5.0 + r.f() * (LEN - 60.0) }),
            7 | 8 => Act::Cmd(BeatJump { deck, beats: r.of(&[-32.0, -4.0, 1.0, 4.0, 16.0]) }),
            9 => Act::Cmd(Hotcue { deck, index: r.n(3) as u8, action: r.of(&[HotcueAction::Set, HotcueAction::Trigger]), seconds: None }),
            10 | 11 => {
                looped[d] = !looped[d];
                Act::Cmd(Loop { deck, beats: if looped[d] { r.of(&[0.25, 1.0, 4.0, 16.0]) } else { 0.0 } })
            }
            12..=14 => Act::Slide(Volume { deck, value: r.of(&[0.0, 0.0, 0.7, 1.0, 1.0]) }, r.of(&[0.05, 1.0, 4.0])),
            15 => Act::Slide(Crossfader { value: r.of(&[0.0, 0.5, 1.0]) }, r.of(&[0.05, 1.0, 4.0])),
            16 => Act::Slide(Eq { deck, band: EqBand::Low, value: r.of(&[0.0, 0.5]) }, r.of(&[0.05, 0.5])),
            17 => Act::Slide(Filter { deck, value: r.of(&[0.2, 0.5, 0.5, 0.8]) }, 1.0),
            18 => Act::Cmd(SyncMode { deck, on: r.n(4) > 0 }),
            19 => Act::Cmd(Pitch { deck, value: r.f() * 1.6 - 0.8 }),
            20 => {
                touch[d] = !touch[d];
                Act::Cmd(JogTouch { deck, down: touch[d] })
            }
            21 => Act::Cmd(Jog { deck, delta: (r.f() - 0.5) * if touch[d] { 4000.0 } else { 40.0 }, mode: if touch[d] { JogMode::Scratch } else { JogMode::Nudge } }),
            22 | 23 => {
                (touch[d], looped[d]) = (touch[d], false);
                Act::Load(deck, r.n(ns + 1))
            }
            24..=35 => {
                let p = pads[r.n(pads.len())].clone();
                held.push(p.id.clone());
                Act::Pad(p)
            }
            36..=39 if !held.is_empty() => Act::LetGo(held.swap_remove(r.n(held.len()))),
            40 | 41 => {
                held.clear();
                Act::AllOff(r.of(&[None, Some(500.0)]))
            }
            42 => {
                scene = !scene;
                Act::Scene(scene)
            }
            43 => Act::Master(r.of(&[0.0, 0.5, 1.0, 1.0])),
            44 => {
                black = !black;
                Act::Blackout(black)
            }
            45 => Act::Energy(r.n(2) == 0),
            46 => Act::Follow(r.of(&[FollowMode::Auto, FollowMode::Auto, FollowMode::Faders, FollowMode::Loudest])),
            _ => Act::Rest,
        };
        v.push(Step(act, (r.f().powi(2) * 5.0) as f32));
    }
    // Everything let go: what is left must be the show.
    v.push(Step(Act::AllOff(None), 0.1));
    v.push(Step(Act::Scene(false), 0.1));
    v.push(Step(Act::Blackout(false), 0.1));
    v.push(Step(Act::Master(1.0), 5.0));
    v
}

// ------------------------------------------------------------------ the booth

fn lum(l: &Look) -> f32 {
    l.color.iter().copied().fold(0.0f32, f32::max) / 255.0 * l.intensity
}
fn mean(l: &[Look]) -> f32 {
    l.iter().map(lum).sum::<f32>() / l.len().max(1) as f32
}
/// How far two looks are apart: the strongest emitter's difference, 0..1.
fn apart(a: &Look, b: &Look) -> f32 {
    (0..6).map(|c| (a.color[c] * a.intensity - b.color[c] * b.intensity).abs() / 255.0).fold(0.0, f32::max)
}
fn worst(a: &[Look], b: &[Look]) -> (usize, f32) {
    a.iter().zip(b).map(|(a, b)| apart(a, b)).enumerate().fold((0, 0.0), |m, x| if x.1 > m.1 { x } else { m })
}

struct Booth {
    c: Core,
    h: CoreHandle,
    r: Renderer,
    twin: Renderer,
    s: Settings,
    clean: Settings,
    buf: Vec<f32>,
    rng: Rng,
    gen: u64,
    /// The lights' clock, the next audio callback, and what the engine published last.
    t: f64,
    audio: f64,
    input: MixInput,
    slides: Vec<(Command, f64, f64, f64)>,
    // when something was last touched
    hands: f64,
    both: f64,
    pads: f64,
    /// The chase speed was last let go or changed: the moves take up to 16 beats back onto the grid.
    speed: f64,
    held: BTreeMap<String, Override>,
    scene: bool,
    /// Each deck's show by itself: a renderer that has nothing but this deck, fader up.
    solo: Vec<Renderer>,
    raw: Vec<Vec<Look>>,
    was: Option<Frame>,
    /// How long each lasting rule has been broken.
    since: BTreeMap<&'static str, f64>,
}

#[derive(Clone)]
struct Frame {
    t: f64,
    input: MixInput,
    ms: [f64; DECKS],
    raw: Vec<Vec<Look>>,
    looks: Vec<Look>,
    twin: Vec<Look>,
    lead: i8,
    second: i8,
    roles: [Role; DECKS],
    limiting: bool,
    w: [f32; DECKS],
    share: f32,
}

fn knob(c: &Command, d: &[perform_engine::state::DeckSnap], xf: f64) -> f64 {
    match *c {
        Command::Volume { deck, .. } => d[deck as usize].volume,
        Command::Crossfader { .. } => xf,
        Command::Eq { deck, band, .. } => d[deck as usize].eq[band.index()],
        Command::Filter { deck, .. } => d[deck as usize].filter,
        _ => 0.0,
    }
}
fn turned(c: &Command, v: f64) -> Command {
    match *c {
        Command::Volume { deck, .. } => Command::Volume { deck, value: v },
        Command::Crossfader { .. } => Command::Crossfader { value: v },
        Command::Eq { deck, band, .. } => Command::Eq { deck, band, value: v },
        Command::Filter { deck, .. } => Command::Filter { deck, value: v },
        c => c,
    }
}
fn goal(c: &Command) -> f64 {
    match *c {
        Command::Volume { value, .. } | Command::Crossfader { value } | Command::Eq { value, .. } | Command::Filter { value, .. } => value,
        _ => 0.0,
    }
}

impl Booth {
    fn new(seed: u64) -> Booth {
        let (mut c, h) = Core::new(SR);
        c.set_measure(false);
        let v = rig();
        let n = v.fixtures.len();
        let solo = (0..N).map(|_| Renderer::new(v.clone())).collect();
        let (mut r, mut twin) = (Renderer::new(v.clone()), Renderer::new(v));
        (r.energy.inline, twin.energy.inline) = (true, true);
        // (With the flash limit as the app sets it, and without: it hides what is under it.)
        let limit = if seed % 3 == 0 { 3 } else { 0 };
        let s = Settings { flash_limit: limit, ..Default::default() };
        let mut b = Booth {
            c, h, r, twin, clean: s.clone(), s,
            buf: vec![0.0; 2 * BLOCK],
            rng: Rng(seed | 1),
            gen: 0,
            t: 1000.0,
            audio: 1000.0,
            input: MixInput::default(),
            slides: vec![],
            hands: 1000.0,
            both: 0.0,
            pads: 0.0,
            speed: 0.0,
            held: BTreeMap::new(),
            scene: false,
            solo,
            raw: vec![vec![Look::DARK; n]; N],
            was: None,
            since: BTreeMap::new(),
        };
        for deck in 0..N as u8 {
            b.say(Command::CrossfaderAssign { deck, side: [XfSide::A, XfSide::B, XfSide::Thru][deck as usize] });
            b.say(Command::Volume { deck, value: 1.0 });
            b.say(Command::Quantize { deck, on: false });
        }
        b.say(Command::Crossfader { value: 0.5 });
        b
    }
    fn say(&mut self, c: Command) {
        self.h.command(c).unwrap();
    }
    fn live(&mut self, c: LiveCmd) {
        self.pads = self.t;
        if self.r.live.chase_factor() != 1.0 || self.held.contains_key("speed") {
            self.speed = self.t;
        }
        self.r.command(c, self.t);
    }
    fn act(&mut self, a: &Act) {
        if a.engine() {
            self.hands = self.t;
        }
        if a.both() {
            self.both = self.t;
        }
        match a {
            Act::Cmd(c) => self.say(*c),
            Act::Slide(c, secs) => {
                let s = self.h.snapshot();
                let from = knob(c, &s.decks, s.crossfader);
                self.slides.retain(|x| std::mem::discriminant(&x.0) != std::mem::discriminant(c));
                self.slides.push((*c, from, self.audio, *secs as f64));
            }
            Act::Load(d, k) => {
                self.gen += 1;
                let gen = self.gen;
                self.h.send(Msg::Load { deck: *d, track: silence(), gen }).unwrap();
                let show = shows().get(*k);
                let (bpm, first) = show.map_or((126.0, 0.1), |s| (s.meta.bpm, s.meta.beat_offset_ms / 1000.0));
                let g = GridSet::from_json(&format!(r#"{{"static":{{"bpm":{bpm},"first_beat":{first},"beats_per_bar":4}}}}"#), SR).unwrap();
                self.h.send(Msg::Grids { deck: *d, gen, grids: Arc::new(g) }).unwrap();
                // (As the app does it: the show comes with the track's load generation, a little later.)
                self.go(0.05, None);
                let ds = show.map(|s| DeckShow { show: Arc::new(self.r.prepare(s.clone())), gen: Some(gen) });
                self.r.decks[*d as usize] = ds.clone();
                self.solo[*d as usize].decks[*d as usize] = ds.clone();
                self.twin.decks[*d as usize] = ds;
                self.hands = self.t;
            }
            Act::Pad(o) => {
                self.held.insert(o.id.clone(), o.clone());
                self.live(LiveCmd::Press(o.clone()));
            }
            Act::LetGo(id) => {
                self.held.remove(id);
                self.live(LiveCmd::Release(id.clone()));
            }
            Act::AllOff(ms) => {
                self.held.clear();
                self.live(LiveCmd::ReleaseAll { fade_ms: *ms });
            }
            Act::Scene(on) => {
                self.scene = *on;
                let layer = SceneLayer { group: "all".into(), color: BLUE, intensity: 0.8, strobe: None, effect: None };
                let scene = Scene { id: "sc".into(), name: "sc".into(), layers: vec![layer], exclusive: true, fade_ms: 500.0, swatch: None, created: 0, modified: 0 };
                self.live(if *on { LiveCmd::SceneGo { scene, fade_ms: 500.0 } } else { LiveCmd::SceneRelease { fade_ms: 500.0 } });
            }
            Act::Master(v) => (self.s.master, self.pads) = (*v, self.t),
            Act::Blackout(on) => (self.s.blackout, self.pads) = (*on, self.t),
            Act::Energy(low) => {
                let e = if *low { EnergyLevel::Low } else { EnergyLevel::High };
                (self.r.energy.target, self.twin.energy.target) = (e, e);
            }
            Act::Follow(m) => (self.s.follow, self.clean.follow) = (*m, *m),
            Act::Rest => {}
        }
    }
    /// `secs` on, a frame at a time; `see` gets every rule broken.
    fn go(&mut self, secs: f64, mut see: Option<&mut dyn FnMut(&'static str, String)>) {
        let end = self.t + secs;
        while self.t < end {
            // (Neither clock is perfect: a callback comes up to 1 ms late, a frame up to 2 ms.)
            self.t += FRAME;
            let now = self.t + 0.002 * self.rng.f();
            while self.audio + 0.001 < now {
                self.slide();
                self.c.set_host_time(self.audio);
                self.c.render(&mut self.buf);
                self.h.collect_garbage();
                let s = self.h.snapshot();
                for d in 0..DECKS.min(s.decks.len()) {
                    self.input.decks[d] = deck_input(&s.decks[d], s.decks[d].loaded, s.decks[d].gen);
                }
                self.input.crossfader = s.crossfader;
                self.input.published_at = self.audio + 0.001 * self.rng.f();
                self.audio += DT;
            }
            self.r.render(&self.input, now, &self.s);
            self.twin.render(&self.input, now, &self.clean);
            for d in 0..N {
                let mut one = MixInput::default();
                one.decks[d] = perform_lighting::DeckInput { position: self.twin.show_ms[d] / 1000.0, playing: true, volume: 1.0, loop_start: f64::NAN, loop_end: f64::NAN, mix: Default::default(), ..self.input.decks[d] };
                one.decks[d].mix.xf_side = perform_lighting::XfSide::Thru;
                one.decks[d].mix.duration = LEN;
                self.solo[d].render(&one, now, &Settings { flash_limit: 0, follow: FollowMode::Faders, ..Default::default() });
                self.raw[d].copy_from_slice(&self.solo[d].looks);
            }
            let f = Frame {
                t: now,
                input: self.input,
                ms: self.twin.show_ms,
                raw: self.raw.clone(),
                looks: self.r.looks.clone(),
                twin: self.twin.looks.clone(),
                lead: self.twin.mix.lead,
                second: self.twin.mix.second,
                roles: self.twin.mix.roles,
                limiting: self.r.flash.status().limiting || self.twin.flash.status().limiting,
                w: self.twin.weights,
                share: self.twin.mix.share,
            };
            if let (Some(was), Some(see)) = (self.was.take(), see.as_mut()) {
                self.rules(&was, &f, see);
            }
            self.was = Some(f);
        }
    }
    fn slide(&mut self) {
        let now = self.audio;
        for (c, from, t0, secs) in std::mem::take(&mut self.slides) {
            let x = ((now - t0) / secs).clamp(0.0, 1.0);
            self.say(turned(&c, from + (goal(&c) - from) * x));
            self.hands = self.t;
            if x < 1.0 {
                self.slides.push((c, from, t0, secs));
            }
        }
    }

    /// `key` is broken now: said once it has lasted `secs`.
    fn lasts(&mut self, key: &'static str, broken: bool, dt: f64, secs: f64) -> bool {
        let s = self.since.entry(key).or_insert(0.0);
        *s = if broken { *s + dt } else { 0.0 };
        broken && *s >= secs
    }

    fn rules(&mut self, was: &Frame, f: &Frame, see: &mut dyn FnMut(&'static str, String)) {
        let dt = f.t - was.t;
        let calm = f.t - self.hands;
        let (st, tw) = (&self.s, &self.twin);
        let auto = st.follow == FollowMode::Auto;
        let limit = st.flash_limit;
        // (A hand on a platter, a nudge, a brake: the light goes with the sound, however jerky.)
        let steady = [was, f].iter().all(|f| f.input.decks[..N].iter().all(|d| !d.playing || (d.mix.speed - 1.0).abs() < 0.2));
        let high = (0..N).all(|d| tw.energy.mix(d) == 0.0);

        // 1. The lights' clock keeps step with the deck.
        if calm > 0.4 {
            for d in 0..N {
                let (a, b) = (&was.input.decks[d], &f.input.decks[d]);
                if !(a.loaded && b.loaded && a.playing && b.playing && a.load_gen == b.load_gen && (a.mix.speed - 1.0).abs() < 0.2 && (b.mix.speed - 1.0).abs() < 0.2) {
                    continue; // (a hand on the platter, a nudge or a brake is the DJ's own)
                }
                let mut off = (f.ms[d] - was.ms[d]) / 1000.0 - dt * b.rate;
                let len = b.loop_end - b.loop_start;
                if len.is_finite() && len > 0.0 {
                    off -= (off / len).round() * len;
                }
                if off.abs() > 0.006 {
                    see("the lights' clock keeps step with the deck", format!("deck {}: {:+.1} ms in a frame of {:.1} ms at rate {:.3}", d + 1, 1000.0 * (off + dt * b.rate), dt * 1000.0, b.rate));
                }
            }
        }

        let heard: Vec<usize> = (0..N).filter(|&d| tw.weights[d] > 0.0).collect();

        // 2. No light jumps that no show asks for (the decks' hand-over apart: that is a new look on the beat).
        let same = (was.lead, was.second) == (f.lead, f.second) && was.roles == f.roles && !f.roles.contains(&Role::Layer);
        if limit == 0 && calm > 0.25 && steady && high && f.t - self.both > 6.0 && same && (0..N).all(|d| tw.deck_light[d] != DeckLight::Autoloop || tw.weights[d] == 0.0) {
            for x in 0..f.twin.len() {
                let step = apart(&f.twin[x], &was.twin[x]);
                let asked = (0..N).filter(|&d| tw.weights[d] > 0.0).map(|d| apart(&f.raw[d][x], &was.raw[d][x])).fold(0.0, f32::max);
                // (Two shows on the rig: the second one's colour comes up fast from the dark, by design.)
                let mixed = tw.mix.share > 0.0 && heard.len() > 1;
                if step > 0.25 && asked < if mixed { 0.02 } else { 0.1 } {
                    see("no light jumps that no show asks for", {
                        let l = |l: &Look| format!("{:?} x {:.2}", l.color.map(|c| c as u8), l.intensity);
                        let side = |f: &Frame| format!("{} (weights {:.2?} share {:.2}; {})", l(&f.twin[x]), &f.w[..N], f.share, heard.iter().map(|&d| format!("show {}: {}", d + 1, l(&f.raw[d][x]))).collect::<Vec<_>>().join(", "));
                        format!("light {x} by {step:.2}, its show by {asked:.2}; lead {} second {}\n      was {}\n      now {}", f.lead + 1, f.second + 1, side(was), side(f))
                    });
                    break;
                }
            }
        }

        // 3. A deck playing alone gets its whole show, at the place it plays.
        let alone = match heard[..] {
            [d] => {
                let i = &f.input.decks[d];
                let m = &i.mix;
                let flat = i.playing && i.volume > 0.99 && m.eq.iter().all(|e| (e - 1.0).abs() < 0.05) && m.filter == 0.0 && (m.speed - 1.0).abs() < 0.02;
                let through = perform_lighting::mix::xf_gain(f.input.crossfader, m.xf_side, d) > 0.99;
                (flat && through && tw.deck_light[d] == DeckLight::Show && tw.energy.mix(d) == 0.0).then_some(d)
            }
            _ => None,
        };
        if limit == 0 && calm > 3.0 && f.t - self.both > 6.0 {
            let (x, off) = alone.map_or((0, 0.0), |d| worst(&f.twin, &f.raw[d]));
            let role = alone.map(|d| (f.roles[d], tw.weights[d]));
            if self.lasts("a deck alone gets its whole show", off > 0.05, dt, 0.3) {
                see("a deck alone gets its whole show", format!("light {x} is {off:.2} off, {role:?}"));
            }
        }

        // 4. Music in the room and light in its show: the room isn't dark.
        let dark = auto && high && calm > 2.0 && f.input.decks[..N].iter().enumerate().any(|(d, i)| i.playing && i.volume > 0.9 && i.mix.filter == 0.0 && i.mix.eq[0] > 0.9 && (i.mix.speed - 1.0).abs() < 0.05 && perform_lighting::mix::xf_gain(f.input.crossfader, i.mix.xf_side, d) > 0.9 && mean(&f.raw[d]) > 0.15)
            && mean(&f.twin) < 0.02;
        if self.lasts("music and a lit show: not dark", dark, dt, 0.7) {
            see("music and a lit show: not dark", format!("lead {} roles {:?} weights {:?}", f.lead, &f.roles[..N], &self.twin.weights[..N]));
        }

        // 5. Pads.
        let held = |k: &str| self.held.values().any(|o| o.kind.name() == k);
        let quiet = f.t - self.pads;
        if (self.s.blackout || self.s.master == 0.0 || (held("blackout") && quiet > 0.5)) && mean(&f.looks) > 0.0 && quiet > 0.05 {
            see("blackout is dark", format!("mean {:.3}", mean(&f.looks)));
        }
        let over = held("strobe") || held("flash") || held("build") || held("house") || held("freeze") || held("freeze_frame") || self.scene;
        // (A flash pad and the hit of a build end by themselves.)
        if let (Some(o), false, false) = (self.held.get("colour"), over || held("scheme") || held("intensity"), limit > 0 || quiet < 1.0) {
            if self.r.live.build_level().is_none() {
                let c = o.kind.pad_color().unwrap().to_f();
                if let Some((x, l)) = f.looks.iter().enumerate().find(|(_, l)| lum(l) > 0.1 && (0..6).any(|k| (l.color[k] - c[k]).abs() > 3.0)) {
                    see("a colour pad colours every light", format!("light {x} {:?}, asked {c:?}", l.color));
                }
            }
        }
        let still = (held("freeze") || held("freeze_frame")) && !(held("strobe") || held("flash") || held("build") || held("house"));
        if still && limit == 0 && quiet > 1.5 && self.s.master == 1.0 && self.r.live.build_level().is_none() {
            let (x, off) = worst(&f.looks, &was.looks);
            if off > 0.02 {
                see("a held freeze stands still", format!("light {x} moved by {off:.2}"));
            }
        }

        // 6. All pads let go: the show again, as if they had never been there.
        let none = self.held.is_empty() && !self.scene && !self.s.blackout && self.s.master == 1.0 && quiet > 2.5 && f.t - self.speed > 14.0 && (self.speed == 0.0 || heard.iter().all(|&d| f.input.decks[d].playing)); // (a stopped deck's moves can't run back onto the beat)
        let (x, off) = worst(&f.looks, &f.twin);
        if self.lasts("pads let go: the show is back", none && off > 0.03 && !f.limiting, dt, if limit > 0 { 3.0 } else { 0.1 }) {
            let mut s = LiveStatus::default();
            self.r.live.status_into(&mut s, f.t);
            see("pads let go: the show is back", format!("light {x} is {off:.2} off; still on: {:?}, scene {:.2}", s.overrides.iter().map(|o| &o.id).collect::<Vec<_>>(), s.scene_level));
        }

        // 7. Soft pads (they have fade times) never make a light jump.
        let soft = self.held.values().all(|o| o.fade_in_ms >= 200.0 && o.kind.name() != "house") && !self.scene && limit == 0;
        if soft && steady && f.t - self.speed > 14.0 && calm > 0.25 && same && self.r.live.build_level().is_none() {
            let mut s = LiveStatus::default();
            self.r.live.status_into(&mut s, f.t);
            let hard = s.overrides.iter().any(|o| matches!(o.kind.as_str(), "strobe" | "flash" | "build" | "house" | "freeze" | "freeze_frame" | "blackout" | "chase_speed"));
            if !hard && quiet > 0.08 && s.scene_level == 0.0 {
                for x in 0..f.looks.len() {
                    let (step, own) = (apart(&f.looks[x], &was.looks[x]), apart(&f.twin[x], &was.twin[x]));
                    if step > 0.3 && own < 0.1 {
                        see("a pad with a fade fades", format!("light {x} jumps by {step:.2}, its show by {own:.2}: {:.0?} to {:.0?}, show {:.0?} to {:.0?}; on: {:?}", was.looks[x], f.looks[x], was.twin[x], f.twin[x], s.overrides.iter().map(|o| (&o.id, o.level)).collect::<Vec<_>>()));
                        break;
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ playing, hunting, shrinking

/// Every rule a script breaks: key → (step, why), the first time each.
fn play(seed: u64, steps: &[Step]) -> BTreeMap<String, (usize, String)> {
    let mut b = Booth::new(seed);
    let mut bad: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for (i, Step(a, rest)) in steps.iter().enumerate() {
        b.act(a);
        let mut see = |k: &'static str, why: String| {
            bad.entry(k.to_string()).or_insert((i, format!("{why} (after {})", a.name())));
        };
        b.go(*rest as f64, Some(&mut see));
    }
    bad
}

fn shrink(seed: u64, steps: &[Step], key: &str) -> (Vec<Step>, String) {
    let fails = |s: &[Step]| play(seed, s).remove(key);
    let mut s = steps.to_vec();
    let Some((at, mut why)) = fails(&s) else { return (s, "not again".into()) };
    s.truncate(at + 1);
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

fn told(s: &[Step]) -> String {
    s.iter().map(|Step(a, r)| format!("{a:?}, then {r:.2} s")).collect::<Vec<_>>().join("\n      ")
}

type Found = BTreeMap<String, (usize, u64, usize, String)>;

fn hunt(from: u64, runs: u64, steps: usize) -> Found {
    let threads = env("ROBOT_THREADS").unwrap_or(4);
    (shows(), silence());
    let mut all = Found::new();
    std::thread::scope(|s| {
        let jobs: Vec<_> = (0..threads).map(|t| s.spawn(move || (from + t..from + runs).step_by(threads as usize).map(|x| (x, play(x, &script(x, steps)))).collect::<Vec<_>>())).collect();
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

fn report(found: &Found, runs: u64, steps: usize) -> String {
    std::thread::scope(|s| {
        let jobs: Vec<_> = found
            .iter()
            .map(|(key, (n, seed, ..))| {
                s.spawn(move || {
                    let (few, why) = shrink(*seed, &script(*seed, steps), key);
                    format!("{key}  [{n} of {runs} sets, seed {seed}]\n    {why}\n      {}", told(&few))
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect::<Vec<_>>().join("\n")
    })
}

#[test]
fn the_lights_follow_the_decks_and_the_pads() {
    let found = hunt(1, 24, 40);
    assert!(found.is_empty(), "{}", report(&found, 24, 40));
}

#[test]
#[ignore = "long: the hunt itself"]
fn a_long_night() {
    let (runs, steps) = (env("ROBOT_RUNS").unwrap_or(100), env("ROBOT_STEPS").unwrap_or(50) as usize);
    let t0 = std::time::Instant::now();
    let found = hunt(env("ROBOT_FROM").unwrap_or(1), runs, steps);
    println!("[robot] {} shows, {runs} sets of {steps} presses in {:.1} s, {} rules broken", shows().len(), t0.elapsed().as_secs_f64(), found.len());
    println!("{}", report(&found, runs, steps));
}
