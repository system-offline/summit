//! The random set (see live_set.rs): scripts of steps, played through one core with every check on.
#![allow(dead_code)]
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use perform_engine::command::{HeadphoneMode, MemoryAction, XfSide, DECKS};
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::djfilter::Character;
use perform_engine::fx::{BuildKind, ColourKind, FxKind, MASTER};
use perform_engine::grid::{GridSet, GridSpec, GridsSpec, Marker};
use perform_engine::sampler::{SampleAudio, SampleMode};
use perform_engine::stems::{StemAction, StemSet};
use perform_engine::{Command, EqBand, GridMode, HotcueAction, JogMode, Track, VinylMethod};

// ------------------------------------------------------------------ nothing allocated on the audio thread

struct Counting;
thread_local! {
    static WATCH: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
}
fn hit() {
    if WATCH.with(|w| w.get()) {
        COUNT.with(|c| c.set(c.get() + 1));
    }
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        hit();
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        hit();
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        hit();
        unsafe { System.realloc(p, l, n) }
    }
}
#[global_allocator]
static A: Counting = Counting;

/// The C++ stretcher's too (libmalloc's own hook, see perf_audio.rs).
#[cfg(target_os = "macos")]
mod czone {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
    type Logger = unsafe extern "C" fn(u32, usize, usize, usize, usize, u32);
    extern "C" {
        static mut malloc_logger: Option<Logger>;
    }
    static WATCHED: AtomicUsize = AtomicUsize::new(0);
    static COUNT: AtomicU64 = AtomicU64::new(0);
    unsafe extern "C" fn log(_: u32, _: usize, _: usize, _: usize, _: usize, _: u32) {
        let w = WATCHED.load(Relaxed);
        if w != 0 && w == (unsafe { libc::pthread_self() } as usize) {
            COUNT.fetch_add(1, Relaxed);
        }
    }
    pub fn watch(on: bool) {
        unsafe { malloc_logger = Some(log) };
        WATCHED.store(if on { (unsafe { libc::pthread_self() }) as usize } else { 0 }, Relaxed);
    }
    pub fn take() -> u64 {
        COUNT.swap(0, Relaxed)
    }
}
#[cfg(not(target_os = "macos"))]
mod czone {
    pub fn watch(_: bool) {}
    pub fn take() -> u64 {
        0
    }
}

/// Both counters are the process's: one render watched at a time.
static ONE: Mutex<()> = Mutex::new(());

fn watched(f: impl FnOnce()) -> u64 {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    COUNT.with(|c| c.set(0));
    czone::take();
    czone::watch(true);
    WATCH.with(|w| w.set(true));
    f();
    WATCH.with(|w| w.set(false));
    czone::watch(false);
    COUNT.with(|c| c.get()) + czone::take()
}

// ------------------------------------------------------------------ music

pub struct Rng(pub u64);
impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1)
    }
    pub fn n(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n
    }
    pub fn f(&mut self) -> f64 {
        self.n(1 << 20) as f64 / (1 << 20) as f64
    }
    pub fn b(&mut self) -> bool {
        self.n(2) == 0
    }
    pub fn of<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.n(v.len())]
    }
    /// A knob: often at an end or home, else anywhere.
    fn knob(&mut self) -> f64 {
        match self.n(6) {
            0 => 0.0,
            1 => 1.0,
            2 => 0.5,
            _ => self.f(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Loud drum music, every command.
    Wild,
    /// Low tones without edges: a click has nowhere to hide. Without what makes edges by design.
    Smooth,
    /// The same tones with what `Smooth` leaves out: colour FX, gates, builds, reverse and slip, tempo that changes, the
    /// decks' own channels for an external mixer.
    Wide,
}
impl Mode {
    fn soft(self) -> bool {
        self != Mode::Wild
    }
}

pub struct Music {
    pub track: Arc<Track>,
    pub stems: Arc<StemSet>,
}

/// Tempo (0 = no grid) and length of the tracks.
const TRACKS: [(f64, f64); 6] = [(126.0, 24.0), (128.0, 20.0), (174.0, 14.0), (87.0, 18.0), (0.0, 12.0), (140.0, 1.7)];

fn make(mode: Mode, k: usize, sr: u32) -> Music {
    let (bpm, len) = TRACKS[k];
    let n = (len * sr as f64) as usize;
    let beat = 60.0 / if bpm > 0.0 { bpm } else { 120.0 };
    let tau = std::f64::consts::TAU;
    let mut r = Rng::new(k as u64 + 77);
    let (mut v, mut d, mut b, mut mix) = (vec![0f32; 2 * n], vec![0f32; 2 * n], vec![0f32; 2 * n], vec![0f32; 2 * n]);
    let mut hp = 0.0;
    for i in 0..n {
        let t = i as f64 / sr as f64;
        // (Smooth: in and out over 50 ms at the track's ends.)
        let edge = (t / 0.05).min((len - t) / 0.05).clamp(0.0, 1.0);
        let edge = 0.5 - 0.5 * (std::f64::consts::PI * edge).cos();
        let ph = (t / beat).fract() * beat;
        let (vo, dr, ba, inst) = if mode == Mode::Wild {
            let w = r.f() * 2.0 - 1.0;
            let hat = (w - hp) * (-((t / beat + 0.5).fract() * beat) * 60.0).exp() * 0.2;
            hp = w;
            let kick = 0.8 * (-ph * 25.0).exp() * (tau * (48.0 + 90.0 * (-ph * 40.0).exp()) * ph).sin();
            (0.12 * ((tau * 440.0 * t).sin() + (tau * 663.0 * t).sin()), kick + hat, 0.25 * (tau * 55.0 * t).sin(), 0.05 * (tau * 1320.0 * t).sin())
        } else {
            let f = 1.0 + 0.07 * k as f64;
            let kick = 0.12 * (1.0 - (tau * t / beat).cos()) * 0.5 * (tau * 60.0 * t).sin();
            (0.05 * (tau * 210.0 * f * t).sin(), kick, 0.06 * (tau * 48.0 * f * t).sin(), 0.03 * (tau * 150.0 * f * t).sin())
        };
        for c in 0..2 {
            let g = if mode == Mode::Smooth { edge } else { 1.0 } * if c == 0 { 1.0 } else { 0.9 };
            v[2 * i + c] = (vo * g) as f32;
            d[2 * i + c] = (dr * g) as f32;
            b[2 * i + c] = (ba * g) as f32;
            mix[2 * i + c] = ((vo + dr + ba + inst) * g) as f32;
        }
    }
    let stems = Arc::new(StemSet::from_f32([&v, &d, &b], sr, "t"));
    let mut track = Track::from_samples(mix, sr, (bpm > 0.0).then_some(bpm));
    if mode == Mode::Wild {
        (track.gain_db, track.gain_over_db) = [(0.0, 0.0), (2.5, 3.0), (-4.0, 0.0), (1.0, 0.0), (0.0, 2.0), (-1.0, 0.0)][k];
    }
    Music { track: Arc::new(track), stems }
}

type Shelf<T> = Mutex<Option<HashMap<(Mode, usize, u32), Arc<T>>>>;
fn shelf<T>(s: &Shelf<T>, key: (Mode, usize, u32), make: impl FnOnce() -> T) -> Arc<T> {
    let mut g = s.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(HashMap::new).entry(key).or_insert_with(|| Arc::new(make())).clone()
}
pub fn music(mode: Mode, k: usize, sr: u32) -> Arc<Music> {
    let mode = if mode.soft() { Mode::Smooth } else { mode };
    static S: Shelf<Music> = Mutex::new(None);
    shelf(&S, (mode, k, sr), || make(mode, k, sr))
}
/// Samples: a one-shot, two loops (4 beats, 1 beat), a tiny one.
fn sample(mode: Mode, k: usize, sr: u32) -> Arc<SampleAudio> {
    static S: Shelf<SampleAudio> = Mutex::new(None);
    shelf(&S, (mode, k, sr), || {
        let secs = [0.7, 1.875, 0.5, 0.004][k];
        let n = (secs * sr as f64) as usize;
        let mut v = vec![0f32; 2 * n];
        for i in 0..n {
            let x = i as f64 / n as f64;
            let w = (std::f64::consts::PI * x).sin().powi(2);
            let y = if mode.soft() { 0.05 * w * (std::f64::consts::TAU * 130.0 * x * secs).sin() } else { 0.5 * (std::f64::consts::TAU * 500.0 * x * secs).sin() };
            (v[2 * i], v[2 * i + 1]) = (y as f32, y as f32);
        }
        SampleAudio::new(v, sr, None, [None, Some(4.0), Some(1.0), None][k])
    })
}

// ------------------------------------------------------------------ scripts

#[derive(Clone, Copy, Debug)]
pub enum Do {
    Cmd(Command),
    /// Stamped `f32` of a buffer before the callback: lands inside it.
    Timed(Command, f32),
    Load(u8, u8),
    Stems(u8),
    Double(u8, u8),
    Sample(u8, u8, SampleMode),
    NoSample(u8),
    /// A grid whose tempo goes up and down, to follow or not.
    Grids(u8, bool),
    /// An external mixer: each deck on its own channel, before its EQ, filter and fader.
    Bypass,
    /// Blocks and their size.
    Play(u16, u16),
}

#[derive(Clone)]
pub struct Script {
    pub sr: u32,
    pub mode: Mode,
    pub steps: Vec<Do>,
    /// At the end also compare with a new engine (it takes a second).
    pub compare: bool,
}

#[derive(Clone, Debug)]
pub struct Fail {
    pub kind: &'static str,
    pub why: String,
    pub step: usize,
}
impl fmt::Display for Fail {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} at step {}: {}", self.kind, self.step, self.why)
    }
}

const D: u8 = 6;

fn command(r: &mut Rng, mode: Mode) -> Command {
    let wild = mode == Mode::Wild;
    let deck = r.n(D as usize) as u8;
    let unit = r.n(3) as u8;
    let slot = r.of(&[0u8, 1, 2, 3, 4, 17, 63]);
    let beats = r.of(&[0.0, 1.0 / 64.0, 0.03125, 0.125, 0.25, 0.75, 1.0, 2.0, 4.0, 8.0, 64.0]);
    let kind = loop {
        let k = FxKind::ALL[r.n(FxKind::ALL.len())];
        // (Edges by design: noise, chopped gates and rolls, a stopping platter.)
        if wild || mode == Mode::Wide && k != FxKind::Noise || !matches!(k, FxKind::Noise | FxKind::Trans | FxKind::Gate | FxKind::Mobius) {
            break k;
        }
    };
    let action = r.of(&[StemAction::Toggle, StemAction::On, StemAction::Off, StemAction::Solo, StemAction::Reset]);
    if mode == Mode::Wide && r.n(3) == 0 {
        // (Not: noise, bit crushing.)
        let colour = r.of(&[ColourKind::Off, ColourKind::Filter, ColourKind::Space, ColourKind::DubEcho, ColourKind::Sweep, ColourKind::Pitch, ColourKind::Smash]);
        return match r.n(20) {
            0..=2 => Command::ColourSelect { kind: colour },
            3..=7 => Command::Colour { deck, value: r.knob() },
            8 => Command::ColourParam { kind: colour, value: r.knob() },
            9 | 10 => Command::Reverse { deck, on: r.b() },
            11 => Command::SlipReverse { deck, on: r.b() },
            12 | 13 => Command::Slip { deck, on: r.b() },
            14 => Command::FxSteps { unit, pattern: r.n(256) as u8 },
            15 => Command::SyncGrid { deck, mode: r.of(&[GridMode::Static, GridMode::Dynamic]) },
            16 => Command::EqIsolator { on: r.b() },
            17 => Command::FilterShape { resonance: r.knob(), width: r.knob(), drive: r.knob() },
            _ => Command::Build { deck, value: r.knob() },
        };
    }
    match r.n(if wild { 78 } else { 66 }) {
        0..=5 => Command::Play { deck },
        6 => Command::Pause { deck },
        7 => Command::Cue { deck, down: r.b() },
        8 => Command::Seek { deck, seconds: r.f() * 25.0 - 1.0 },
        9 | 10 => Command::Pitch { deck, value: r.f() * 2.0 - 1.0 },
        11 => Command::PitchRange { deck, percent: r.of(&[8.0, 16.0, 50.0, 100.0]) },
        12 | 13 => Command::Keylock { deck, on: r.n(3) > 0 },
        14 => Command::Sync { deck },
        15 => Command::SyncMode { deck, on: r.b() },
        16 => Command::Volume { deck, value: r.knob() },
        17 => Command::Eq { deck, band: r.of(&[EqBand::Low, EqBand::Mid, EqBand::High]), value: r.knob() },
        18 => Command::Filter { deck, value: r.knob() },
        19 => Command::Crossfader { value: r.knob() },
        20 => Command::Hotcue { deck, index: r.n(4) as u8, action: r.of(&[HotcueAction::Set, HotcueAction::Trigger, HotcueAction::Trigger, HotcueAction::Clear]), seconds: None },
        21 | 22 => Command::Loop { deck, beats },
        23 => Command::Eject { deck },
        24 => Command::Master { deck },
        25 => Command::KeySync { deck, on: r.b() },
        26 => Command::Key { deck, key: r.n(25) as i8 - 1 },
        27..=29 => Command::KeyShift { deck, semitones: r.of(&[0.0, 1.0, -1.0, 3.0, -5.0, 12.0, -12.0, 0.37]) },
        30 => Command::BeatJump { deck, beats: r.of(&[-16.0, -4.0, -1.0, 0.5, 1.0, 4.0, 32.0]) },
        31 => Command::LoopIn { deck },
        32 => Command::LoopOut { deck },
        33 => Command::Reloop { deck },
        34 => Command::Quantize { deck, on: r.b() },
        35 => Command::Stem { deck, stem: r.n(4) as u8, action, level: r.b().then(|| r.f()) },
        36 => Command::StemPart { deck, part: 1 + r.n(15) as u8, action },
        37 => Command::Slip { deck, on: r.b() },
        38 => Command::CrossfaderAssign { deck, side: r.of(&[XfSide::A, XfSide::Thru, XfSide::B]) },
        39..=41 => Command::FxSelect { unit, kind },
        42 => Command::FxBeats { unit, beats: beats.max(1.0 / 64.0) * if r.n(4) == 0 { -1.0 } else { 1.0 } },
        43 => Command::FxBeatStep { unit, dir: if r.b() { 1 } else { -1 } },
        44 => Command::FxTime { unit, ms: r.of(&[0.0, 1.0, 40.0, 500.0, 4000.0]) },
        45 => Command::FxDepth { unit, value: r.knob() },
        46..=49 => Command::FxOn { unit, on: r.n(3) > 0 },
        50 | 51 => Command::FxChannel { unit, channel: if r.n(4) == 0 { MASTER } else { deck } },
        52 => Command::FxPart { unit, part: if r.b() { 0 } else { r.n(16) as u8 } },
        53 => Command::FxPad { unit: 2, deck, kind, beats: r.of(&[0.25, 0.5, 1.0]), part: if r.b() { 0 } else { r.n(16) as u8 }, down: r.b() },
        54 => Command::FxParam { unit, value: r.knob() },
        55 => Command::FxBands { unit, bands: r.n(8) as u8 },
        56 => Command::FxQuantize { on: r.b() },
        57 => Command::FxTempo { bpm: r.of(&[0.0, 20.0, 128.0, 400.0]) },
        58..=60 => Command::FxFreeze { unit, on: r.n(3) > 0 },
        61 => Command::Build { deck, value: r.knob() },
        62 => Command::BuildHold { deck, beats: r.of(&[1.0, 4.0, 16.0, -8.0]) },
        63 => Command::BuildRelease { deck },
        64 => Command::BuildSelect { kind: BuildKind::ALL[if wild { r.n(4) } else { 1 + r.n(3) }] },
        65 => match r.n(5) {
            0 | 1 => Command::SamplerPad { slot, down: r.n(3) > 0, deck: r.of(&[255, deck]) },
            2 => Command::SamplerStop { slot: r.of(&[255, slot]) },
            3 => Command::SamplerMode { slot, mode: r.of(&[SampleMode::OneShot, SampleMode::Hold, SampleMode::Loop]) },
            _ => Command::SamplerLevel { slot, value: r.knob() },
        },
        // (Below: edges and other sounds of their own, only in the wild.)
        66 => Command::Jog { deck, delta: r.f() * 40.0 - 20.0, mode: r.of(&[JogMode::Scratch, JogMode::Nudge, JogMode::Seek]) },
        67 | 68 => Command::JogTouch { deck, down: r.b() },
        69 => Command::Reverse { deck, on: r.b() },
        70 => Command::SlipReverse { deck, on: r.b() },
        71 => Command::VinylSpeed { deck, on: r.b(), method: r.of(&[VinylMethod::Touch, VinylMethod::TouchRelease, VinylMethod::Release]), time: 1.0 + 4.0 * r.f() },
        72 => match r.n(6) {
            0 => Command::Trim { deck, db: r.of(&[-24.0, 0.0, 12.0]), knob: r.b() },
            1 => Command::AutoGain { on: r.b() },
            2 => Command::EqIsolator { on: r.b() },
            3 => Command::MasterVolume { value: r.knob() },
            4 => Command::Pfl { deck, on: r.b() },
            _ => Command::HeadphoneMode { mode: r.of(&[HeadphoneMode::Blend, HeadphoneMode::Split]) },
        },
        73 => match r.n(4) {
            0 => Command::FilterShape { resonance: r.knob(), width: r.knob(), drive: r.knob() },
            1 => Command::FilterCharacter { character: r.of(&[Character::Smooth, Character::Classic, Character::Warm, Character::Acid]) },
            2 => Command::FxSteps { unit, pattern: r.n(256) as u8 },
            _ => Command::ColourParam { kind: ColourKind::ALL[r.n(9)], value: r.knob() },
        },
        74 => Command::ColourSelect { kind: ColourKind::ALL[r.n(9)] },
        75 | 76 => Command::Colour { deck, value: r.knob() },
        _ => match r.n(7) {
            0 => Command::MemoryCue { deck, action: r.of(&[MemoryAction::Set, MemoryAction::Delete, MemoryAction::Clear]), seconds: None },
            1 => Command::CallCue { deck, direction: if r.b() { 1 } else { -1 } },
            2 => Command::SyncGrid { deck, mode: r.of(&[GridMode::Static, GridMode::Dynamic]) },
            3 => Command::Limiter { on: r.n(3) > 0 },
            4 => Command::SamplerVolume { value: r.knob() },
            5 => Command::SamplerCue { on: r.b() },
            _ => Command::SamplerBank { bank: r.n(4) as u8 },
        },
    }
}

/// The first corner in the signal that stands out of what is around it (within 10 ms): a click, not a bright sound.
fn click(x: &[[f32; 2]], sr: u32) -> Option<(usize, f32, f32)> {
    let k = (sr as f32 / 48000.0).min(1.0);
    let d: Vec<f32> = x.windows(3).map(|w| (0..2).map(|c| (w[2][c] - 2.0 * w[1][c] + w[0][c]).abs()).fold(0.0, f32::max) * k).collect();
    let (far, close) = (sr as usize / 100, sr as usize / 2000);
    (0..d.len()).filter(|&i| d[i] > 0.012).find_map(|i| {
        let ring = d[i.saturating_sub(far)..i.saturating_sub(close)].iter().chain(&d[(i + close).min(d.len())..(i + far).min(d.len())]);
        let (sum, n) = ring.fold((0f32, 0f32), |(s, n), v| (s + v * v, n + 1.0));
        let near = (sum / n.max(1.0)).sqrt();
        (d[i] > 10.0 * near).then_some((i, d[i], near))
    })
}

const MODES: [SampleMode; 3] = [SampleMode::OneShot, SampleMode::Hold, SampleMode::Loop];

impl Script {
    pub fn random(seed: u64, mode: Mode, n: usize) -> Script {
        let mut r = Rng::new(seed ^ (mode as u64) << 40);
        let sr = r.of(&[48000u32, 48000, 44100, 96000]);
        let sizes = [1u16, 7, 32, 64, 128, 256, 441, 512, 1024, 1500, 2048];
        let mut size = r.of(&sizes);
        let mut steps = Vec::new();
        for d in 0..D {
            steps.push(Do::Load(d, if r.n(3) > 0 { d } else { r.n(6) as u8 }));
            if r.n(3) > 0 {
                steps.push(Do::Stems(d));
            }
            if mode == Mode::Wide && r.b() {
                steps.push(Do::Grids(d, r.b()));
            }
        }
        if mode == Mode::Wide && r.n(4) == 0 {
            steps.push(Do::Bypass);
        }
        for s in 0..5u8 {
            steps.push(Do::Sample(s, r.n(4) as u8, r.of(&MODES)));
        }
        for d in 0..D {
            if r.n(4) > 0 {
                steps.push(Do::Cmd(Command::Play { deck: d }));
            }
        }
        steps.push(Do::Play(20, 256));
        let from = steps.len();
        while steps.len() < from + n {
            for _ in 0..r.of(&[1, 1, 1, 2, 3, 12]) {
                steps.push(match r.n(24) {
                    0 => Do::Load(r.n(D as usize) as u8, r.n(6) as u8),
                    1 => Do::Stems(r.n(D as usize) as u8),
                    2 => match r.n(4) {
                        0 => Do::Double(r.n(D as usize) as u8, r.n(D as usize) as u8),
                        1 => Do::NoSample(r.of(&[0u8, 1, 2, 3, 4])),
                        _ => Do::Sample(r.of(&[0u8, 1, 2, 3, 4, 17, 63]), r.n(4) as u8, r.of(&MODES)),
                    },
                    3 | 4 => Do::Timed(command(&mut r, mode), r.f() as f32),
                    _ => Do::Cmd(command(&mut r, mode)),
                });
            }
            if r.n(8) == 0 {
                size = r.of(&sizes);
            }
            let secs = r.f().powi(3) * 0.8;
            let blocks = (secs * sr as f64 / size as f64) as usize + 1;
            steps.push(Do::Play(blocks.min(1500) as u16, size));
        }
        Script { sr, mode, steps, compare: true }
    }

    pub fn play(&self) -> Result<(), Fail> {
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Rig::new(self).run()));
        WATCH.with(|w| w.set(false));
        czone::watch(false);
        got.unwrap_or_else(|e| {
            let why = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            Err(Fail { kind: "panic", why, step: 0 })
        })
    }

    /// The fewest steps that still fail the same way.
    pub fn shrink(&self, f: &Fail) -> String {
        std::panic::set_hook(Box::new(|_| {}));
        let t0 = std::time::Instant::now();
        let mut s = self.clone();
        let mut last = f.clone();
        if f.step > 0 && f.step + 1 < s.steps.len() {
            s.steps.truncate(f.step + 1);
        }
        let mut chunk = (s.steps.len() / 2).max(1);
        while t0.elapsed().as_secs() < 90 {
            let (mut i, mut cut) = (0, false);
            while i < s.steps.len() && t0.elapsed().as_secs() < 90 {
                let mut t = s.clone();
                t.steps.drain(i..(i + chunk).min(t.steps.len()));
                match t.play() {
                    Err(g) if g.kind == f.kind => {
                        (s, last, cut) = (t, g, true);
                    }
                    _ => i += chunk,
                }
            }
            if chunk == 1 && !cut {
                break;
            }
            chunk = if cut { chunk } else { (chunk / 2).max(1) };
        }
        let _ = std::panic::take_hook();
        let list: Vec<String> = s.steps.iter().map(|s| format!("{s:?}")).collect();
        format!("{last}\n    {}", list.join("\n    "))
    }
}

// ------------------------------------------------------------------ playing one

/// Every control back where it is on a new engine, nothing playing, nothing loaded.
fn home() -> Vec<Command> {
    use Command::*;
    let mut v = vec![
        FxQuantize { on: true },
        FxTempo { bpm: 0.0 },
        FilterShape { resonance: 0.4, width: 1.0, drive: 0.0 },
        FilterCharacter { character: Character::Classic },
        ColourSelect { kind: ColourKind::Filter },
        EqIsolator { on: true },
        AutoGain { on: true },
        Limiter { on: true },
        MasterVolume { value: 1.0 },
        HeadphoneVolume { value: 1.0 },
        CueMix { value: 1.0 },
        HeadphoneMode { mode: perform_engine::HeadphoneMode::Blend },
        Crossfader { value: 0.5 },
        SamplerStop { slot: 255 },
        SamplerVolume { value: 1.0 },
        SamplerCue { on: false },
        BuildSelect { kind: BuildKind::Lift },
    ];
    for k in ColourKind::ALL {
        v.push(ColourParam { kind: k, value: if k == ColourKind::Filter { 0.4 } else { 0.5 } });
    }
    for unit in 0..3 {
        v.extend([FxFreeze { unit, on: false }, FxOn { unit, on: false }, FxBands { unit, bands: 7 }, FxPart { unit, part: 0 }]);
    }
    for deck in 0..DECKS as u8 {
        v.extend([
            JogTouch { deck, down: false },
            SlipReverse { deck, on: false },
            Reverse { deck, on: false },
            Slip { deck, on: false },
            Loop { deck, beats: 0.0 },
            SyncMode { deck, on: false },
            KeySync { deck, on: false },
            KeyShift { deck, semitones: 0.0 },
            Keylock { deck, on: false },
            PitchRange { deck, percent: 8.0 },
            Pitch { deck, value: 0.0 },
            Quantize { deck, on: false },
            Volume { deck, value: 1.0 },
            Filter { deck, value: 0.5 },
            Colour { deck, value: 0.5 },
            Build { deck, value: 0.5 },
            BuildRelease { deck },
            Trim { deck, db: 0.0, knob: false },
            Pfl { deck, on: false },
            VinylTimes { deck, touch: 0.0, release: 0.0, brake: 0.0, start: 0.0 },
            CrossfaderAssign { deck, side: if deck % 2 == 0 { XfSide::A } else { XfSide::B } },
            SyncGrid { deck, mode: GridMode::Static },
        ]);
        for band in [EqBand::Low, EqBand::Mid, EqBand::High] {
            v.push(Eq { deck, band, value: 0.5 });
        }
        v.push(Eject { deck });
    }
    v
}

pub struct Rig {
    s: Script,
    pub c: Core,
    pub h: CoreHandle,
    gen: u64,
    gens: [(u64, u8); DECKS],
    host: f64,
    /// Master and phones of the last block; what a mixer would get of each deck.
    out: Vec<f32>,
    phones: Vec<f32>,
    lanes: Vec<Vec<f32>>,
    /// The whole master (smooth music only), and where each step begins on it.
    tape: Vec<[f32; 2]>,
    marks: Vec<usize>,
    bypass: bool,
    keep: Vec<Arc<SampleAudio>>,
    limiting: bool,
    /// Frames since: the limiter was switched on; something was asked that moves a deck; each deck ran.
    since_lim: usize,
    since_move: usize,
    still: [usize; DECKS],
    /// The deck's build or an effect on its stems or a pad was to be heard: frames it is given to die away in.
    built: [usize; DECKS],
    last: Option<perform_engine::state::Snapshot>,
    pub worst: f32,
}

impl Rig {
    pub fn new(s: &Script) -> Rig {
        let (mut c, mut h) = Core::new(s.sr);
        c.set_measure(false);
        c.set_output_limiter(true);
        for x in home() {
            h.command(x).unwrap();
        }
        let mut r = Rig {
            s: s.clone(),
            c,
            h,
            gen: 0,
            gens: [(0, 0); DECKS],
            host: 1000.0,
            out: vec![0.0; 4096],
            phones: vec![0.0; 4096],
            lanes: vec![vec![0.0; 4096]; DECKS],
            tape: Vec::new(),
            marks: Vec::new(),
            bypass: false,
            keep: Vec::new(),
            limiting: true,
            since_lim: 1 << 20,
            since_move: 0,
            still: [0; DECKS],
            built: [0; DECKS],
            last: None,
            worst: 0.0,
        };
        if s.mode.soft() {
            // (The limiter off: gain changes would be its own. Room for everything at once.)
            r.h.command(Command::Limiter { on: false }).unwrap();
            r.h.command(Command::MasterVolume { value: 0.6 }).unwrap();
            r.h.command(Command::BuildSelect { kind: BuildKind::Echo }).unwrap(); // (Lift has noise in it.)
            r.limiting = false;
        }
        r.c.set_host_time(r.host);
        r.c.render(&mut vec![0.0; 512]);
        r
    }

    fn act(&mut self, a: Do) {
        let (mode, sr) = (self.s.mode, self.s.sr);
        match a {
            Do::Cmd(c) => {
                if let Command::Limiter { on } = c {
                    (self.limiting, self.since_lim) = (on, 0);
                }
                self.since_move = if c.deck().is_some() { 0 } else { self.since_move };
                self.h.command(c).unwrap();
            }
            Do::Timed(c, ago) => {
                if let Command::Limiter { on } = c {
                    (self.limiting, self.since_lim) = (on, 0);
                }
                self.since_move = if c.deck().is_some() { 0 } else { self.since_move };
                let at = self.host - ago as f64 * 256.0 / sr as f64;
                self.h.command_at(c, at).unwrap();
            }
            Do::Load(d, k) => {
                self.since_move = 0;
                self.gen += 1;
                self.gens[d as usize] = (self.gen, k);
                let m = music(mode, k as usize, sr);
                self.h.send(Msg::Load { deck: d, track: m.track.clone(), gen: self.gen }).unwrap();
            }
            Do::Stems(d) => {
                let (gen, k) = self.gens[d as usize];
                let set = music(mode, k as usize, sr).stems.clone();
                self.h.send(Msg::Stems { deck: d, gen, set }).unwrap();
            }
            Do::Double(d, f) => {
                self.since_move = 0;
                let (_, k) = self.gens[f as usize];
                self.gen += 1;
                // (As the engine does: only where the message will be taken.)
                self.h.send(Msg::Double { deck: d, from: f, track: music(mode, k as usize, sr).track.clone(), gen: self.gen }).unwrap();
            }
            Do::Sample(slot, k, m) => {
                let a = sample(mode, k as usize, sr);
                self.keep.push(a.clone());
                self.h.send(Msg::Sample { slot, audio: Some(a), mode: m, level: 1.0 }).unwrap();
            }
            Do::NoSample(slot) => self.h.send(Msg::Sample { slot, audio: None, mode: SampleMode::OneShot, level: 1.0 }).unwrap(),
            Do::Bypass => {
                self.bypass = true;
                self.c.set_bypass_fx(true);
            }
            Do::Grids(d, on) => {
                let (gen, k) = self.gens[d as usize];
                let (bpm, len) = TRACKS[k as usize];
                if bpm > 0.0 {
                    let (mut t, mut i, mut markers) = (0.05, 0u32, Vec::new());
                    while t < len {
                        let b = bpm * (1.0 + 0.02 * (t * 0.7).sin());
                        markers.push(Marker { time: t, bpm: b, beat_in_bar: (i % 4) as u8 + 1, flags: 0 });
                        t += 60.0 / b;
                        i += 1;
                    }
                    let spec = |markers| GridSpec { bpm, first_beat: 0.05, beats_per_bar: 4, markers, confidence: Some(0.9), source: Some("analyzed".into()) };
                    let both = GridsSpec { static_: Some(spec(vec![])), dynamic: Some(spec(markers)), mode: Some(if on { GridMode::Dynamic } else { GridMode::Static }) };
                    self.since_move = 0;
                    self.h.send(Msg::Grids { deck: d, gen, grids: Arc::new(GridSet::from_spec(&both, sr)) }).unwrap();
                }
            }
            Do::Play(..) => {}
        }
    }

    fn block(&mut self, n: usize, lanes: bool) -> Result<(), (&'static str, String)> {
        self.host += n as f64 / self.s.sr as f64;
        self.c.set_host_time(self.host);
        let (out, phones, c) = (&mut self.out[..2 * n], &mut self.phones[..2 * n], &mut self.c);
        let lanes = lanes || self.bypass;
        let allocs = if lanes {
            let mut l: Vec<&mut [f32]> = self.lanes.iter_mut().map(|l| &mut l[..2 * n]).collect();
            let a = watched(|| c.render_with_stems(phones, Some(&mut l)));
            out.copy_from_slice(phones); // (cue mix on master, level 1: the phones are the master)
            a
        } else {
            watched(|| c.render_split(phones, out))
        };
        self.h.collect_garbage();
        if allocs > 0 && std::env::var_os("SET_DBG").is_none() {
            return Err(("allocates", format!("{allocs} allocations or frees in one block of {n}")));
        }
        if out.iter().chain(phones.iter()).any(|v| !v.is_finite()) {
            return Err(("not finite", "NaN or infinity on the output".into()));
        }
        let snap = self.h.snapshot();
        // (What the limiter had in its look-ahead when it was switched on, it never saw coming.)
        let peak = perform_engine::simd::peak(out);
        self.worst = self.worst.max(peak);
        let top = if self.limiting && self.since_lim > self.s.sr as usize / 20 { 0.8915 } else { 1.0 };
        if peak > top {
            return Err(("too loud", format!("sample peak {peak:.3}, limiter {}", self.limiting)));
        }
        if snap.master_level.iter().any(|&l| l > 60.0) {
            return Err(("runaway", format!("the master bus is at {:?}", snap.master_level)));
        }
        if self.bypass {
            // (What the mixer gets.)
            for f in 0..n {
                self.tape.push(std::array::from_fn(|c| self.lanes.iter().map(|l| l[2 * f + c]).sum()));
            }
        } else if self.s.mode.soft() {
            self.tape.extend(out.chunks_exact(2).map(|f| [f[0], f[1]]));
        }
        let dt = n as f64 / self.s.sr as f64;
        for d in 0..DECKS {
            let k = &snap.decks[d];
            if !(k.position.is_finite() && k.speed.is_finite()) || k.position < -1e-6 || k.position > k.duration + 0.005 {
                return Err(("lost position", format!("deck {d}: position {} of {}, speed {}", k.position, k.duration, k.speed)));
            }
            let now = self.c.build[d].sounding() || self.c.fx.iter().any(|u| u.part != 0 && u.channel as usize == d && u.audible());
            let now = now || self.bypass && snap.sampler.playing != 0;
            self.built[d] = if now { self.s.sr as usize / 5 } else { self.built[d].saturating_sub(n) };
            let built = self.built[d] > 0;
            self.still[d] = if k.running { 0 } else { self.still[d] + n };
            // (With an external mixer the pads and the Beat FX play on the decks' channels.)
            if lanes && !(self.bypass && (snap.sampler.playing != 0 || self.c.fx.iter().any(|u| u.channel as usize == d && u.audible()))) && self.still[d] > self.s.sr as usize && !self.c.fx.iter().any(|u| u.part != 0 && u.channel as usize == d && u.audible()) && !snap.colour.active[d] && !built {
                let p = perform_engine::simd::peak(&self.lanes[d][..2 * n]);
                if p > 1e-5 {
                    return Err(("not silent", format!("deck {d} stopped for {:.1} s, still {p:.1e}", self.still[d] as f64 / self.s.sr as f64)));
                }
            }
            let Some(l) = self.last.as_ref().map(|l| &l.decks[d]) else { continue };
            // 80 ms after the last hand on anything, a running deck does one thing: on at its speed, round its loop.
            let calm = self.since_move > self.s.sr as usize * 8 / 100;
            // (Synced and not heard, it jumps onto a new master's beat.)
            let calm = calm && (!k.synced || self.c.heard(d));
            if calm && k.running && l.running && k.gen == l.gen && !k.scratch && !l.scratch && k.position > 0.001 && k.position < k.duration - 0.1 && l.position > 0.001 {
                let mut off = k.position - l.position - 0.5 * (k.speed + l.speed) * dt;
                let ll = k.loop_end - k.loop_start;
                if ll > 0.0 {
                    off -= ll * (off / ll).round();
                }
                if off.abs() > 0.004 + 0.02 * dt {
                    return Err(("jumps", format!("deck {d} moves {:+.1} ms by itself: {:.4} -> {:.4} s at {:.3}x, block {n}, loop {:.3}..{:.3} synced {} keylock {} shift {} slip {}", off * 1e3, l.position, k.position, k.speed, k.loop_start, k.loop_end, k.synced, k.keylock, k.key_shift, k.slip)));
                }
            }
        }
        self.last = Some(snap);
        self.since_lim += n;
        self.since_move += n;
        Ok(())
    }

    pub fn run(mut self) -> Result<(), Fail> {
        for i in 0..self.s.steps.len() {
            let a = self.s.steps[i];
            self.marks.push(self.tape.len());
            self.act(a);
            if let Do::Play(blocks, n) = a {
                for b in 0..blocks {
                    self.block(n as usize, b % 3 == 1).map_err(|(kind, why)| Fail { kind, why: format!("block {b}: {why}"), step: i })?;
                }
            }
        }
        if let Some((at, d2, near)) = click(&self.tape, self.s.sr) {
            let step = self.marks.iter().rposition(|&m| m <= at + 2).unwrap_or(0); // (the corner's last frame)
            if std::env::var_os("SET_DBG").is_some() {
                println!("around it: {:?}", self.tape[at.saturating_sub(4)..(at + 6).min(self.tape.len())].iter().map(|x| x[0]).collect::<Vec<_>>());
            }
            return Err(Fail { kind: "click", why: format!("a corner of {d2:.3} (around it {near:.4}) {} frames into it, at {at}", at + 2 - self.marks[step]), step });
        }
        let end = |kind, why: String| Fail { kind, why, step: 0 };
        self.c.set_bypass_fx(false);
        // All off, all home: the tails die.
        let zeros = vec![0f32; 1024];
        for c in home() {
            self.h.command(c).unwrap();
        }
        let sr = self.s.sr as usize;
        let mut quiet = 0;
        for k in 0.. {
            let out = &mut self.out[..1024];
            self.c.set_host_time(self.host);
            self.c.render(out);
            self.h.collect_garbage();
            quiet = if out[..] == zeros[..] { quiet + 512 } else { 0 };
            if quiet > sr / 2 && self.c.nothing_to_play() {
                break;
            }
            // (An echo of 64 beats has its ten repeats to go.)
            let slow = (0..3).map(|u| self.c.fx[u].snap().time_ms).fold(0.0, f64::max) / 1000.0;
            if (k * 512) as f64 > (45.0 + 14.0 * slow) * sr as f64 {
                let u: Vec<String> = self.c.fx.iter().filter(|u| u.audible()).map(|u| format!("{:?} frozen {}", u.kind, u.frozen())).collect();
                let s = self.h.snapshot();
                return Err(end("never ends", format!("45 s after everything off: peak {:.1e}, idle {}, units {u:?}, colour {:?}, build {:?}, sampler {}", perform_engine::simd::peak(&self.out[..1024]), self.c.nothing_to_play(), s.colour.active, (0..DECKS).filter(|&d| self.c.build[d].sounding()).collect::<Vec<_>>(), self.c.sampler.active())));
            }
        }
        if !self.s.compare {
            return Ok(());
        }
        // And a track plays as on a new engine, bit for bit.
        let fresh = Script { steps: Vec::new(), mode: Mode::Wild, ..self.s.clone() };
        let mut new = Rig::new(&fresh);
        for r in [&mut self, &mut new] {
            r.h.command(Command::Limiter { on: true }).unwrap();
            r.h.command(Command::MasterVolume { value: 1.0 }).unwrap();
            for d in 0..D {
                let m = music(Mode::Wild, [2usize, 3, 0, 5, 4, 1][d as usize], fresh.sr);
                r.h.send(Msg::Load { deck: d, track: m.track.clone(), gen: 9000 + d as u64 }).unwrap();
            }
            // (Nothing for 45 s: every ramp has arrived, the limiter has let go of the slowest it holds.)
            for _ in 0..45 * sr / 512 {
                r.c.render(&mut vec![0.0; 1024]);
            }
        }
        for d in 0..D {
            for r in [&mut self, &mut new] {
                r.h.command(Command::Play { deck: d }).unwrap();
            }
            for k in 0..sr / 2 / 512 {
                let (mut a, mut b) = (vec![0f32; 1024], vec![0f32; 1024]);
                self.c.render(&mut a);
                new.c.render(&mut b);
                if a != b {
                    let off = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
                    return Err(end("not itself again", format!("deck {d} joins, block {k}: off by {off:.2e} from a new engine")));
                }
            }
            for r in [&mut self, &mut new] {
                r.h.command(Command::Pause { deck: d }).unwrap();
                for _ in 0..sr / 512 {
                    r.c.render(&mut vec![0.0; 1024]);
                }
            }
        }
        Ok(())
    }
}
