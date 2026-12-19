//! Mix → lighting yardstick: a corpus of DJ transitions (tests/mixscenes/*.json), what the audio
//! does in each (a small mixer model that mirrors the engine's gain laws), the behaviour a
//! lighting mix policy should show (checkable properties derived from that audio), and a scorer.
//!
//! This is a test helper, not part of the library. Use it from a test or an example with
//!
//! ```ignore
//! #[path = "mixeval/mod.rs"]            // from tests/*.rs
//! #[path = "../tests/mixeval/mod.rs"]   // from examples/*.rs
//! #[allow(dead_code)]
//! mod mixeval;
//! use mixeval::*;
//!
//! let report = score(&corpus(), &ScoreOpts::default(), || MyPolicy::new());
//! println!("{}", report.table());
//! ```
//!
//! # The interface (keep it small)
//!
//! * [`MixFrame`] / [`DeckFrame`]: what the mixer knows at one lighting frame (44 Hz), for up to
//!   four decks. Every field is something Summit's engine snapshot has (or, for `section`, `bands`,
//!   `energy`, `next_section`, what the deck's show knows). No audio.
//! * [`MixOut`]: what a policy answers: a weight per deck (how much of that deck's show is in
//!   the base look), the lead deck (owns colour scheme, motion and the beat clock), and an
//!   accent level per deck (flashes on top that never own the colour).
//! * [`MixPolicy`]: `fn step(&mut self, &MixFrame) -> MixOut`. Any `FnMut(&MixFrame) -> MixOut`
//!   is one. The scorer makes a fresh policy per scenario.
//! * [`score`] runs a policy over scenarios and returns a [`Report`] (cost, per-scenario
//!   metrics, violations with bar numbers). [`truth`] gives the derived expectations of one
//!   scenario for plots and debugging.
//! * [`baseline::Today`] is what render.rs does today (decks 1–2, volume² × crossfader curve).
//!
//! `cargo run --release -p perform_lighting --example mix_eval` prints the baseline's score.

pub mod baseline;
pub mod scene;
pub mod score;
pub mod truth;

#[allow(unused_imports)]
pub use scene::{corpus, jittered, Rendered, Role, Scene};
#[allow(unused_imports)]
pub use score::{score, score_outputs, Metrics, Report, SceneScore, ScoreOpts, Violation};
#[allow(unused_imports)]
pub use truth::{oracle, truth, Truth};

pub const DECKS: usize = 4;
/// Lighting frame rate the scenarios are sampled at.
pub const FPS: f64 = 44.0;

/// Which side of the crossfader a channel is on (engine: `xf_assign` 0 A, 1 THRU, 2 B).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum XfSide {
    A,
    Thru,
    B,
}

/// Section of the track at the playhead (the show's / analysis' kinds).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sec {
    Intro,
    Verse,
    Chorus,
    Build,
    Drop,
    Break,
    Bridge,
    Outro,
    Other,
}

/// What the user told us about a deck (a per-deck "Lights" toggle; the simple UI feature).
/// Only set when [`ScoreOpts::hints`] is on, so a policy is scored with and without it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Hint {
    /// Nothing said: work it out.
    #[default]
    Auto,
    /// "This deck is a layer" (drums, loop, samples, acapella): accents only, never the lead.
    Layer,
}

/// One deck as the mixer knows it at one frame. Knob values are raw positions with the
/// engine's laws (perform/engine/src/dsp.rs), quantized to 7 bits like a MIDI controller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeckFrame {
    pub loaded: bool,
    pub playing: bool,
    /// Track position, seconds, and the track beat at the playhead (fractional, 0 = first downbeat).
    pub position: f64,
    pub beat: f64,
    /// Track BPM at rate 1 and the tempo ratio (pitch fader / sync).
    pub bpm: f64,
    pub rate: f64,
    /// Platter speed actually playing, × normal, signed (brake → 0, spinback < 0). Engine: `speed`.
    pub speed: f64,
    /// Channel fader 0..1 (gain = value²).
    pub fader: f64,
    /// Trim 0..1, 0.5 = unity, ±12 dB. Summit's engine has no trim today: always 0.5 there.
    pub trim: f64,
    /// EQ low / mid / high: 0 = kill, 0.5 = flat, 1 = +6 dB.
    pub eq: [f64; 3],
    /// Filter knob: 0.5 = off, below = low-pass closing, above = high-pass opening.
    pub filter: f64,
    /// Stem gains (on × level): vocals, drums, bass, inst. All 1 = the plain mix.
    pub stems: [f64; 4],
    /// Headphone cue button (has no effect on what the room hears).
    pub pfl: bool,
    pub xf_assign: XfSide,
    /// Active loop length in beats (0 = no loop). Rolls show up as short loops.
    pub loop_beats: f64,
    /// An echo / reverb beat FX is on for this channel (its tail outlives the fader).
    pub echo: bool,
    /// The deck has a generated show (drum loops and one-shots usually don't).
    pub has_show: bool,
    /// Section at the playhead, the show's intensity there (0..1), and the next section with
    /// the track beats until it (None at the end / unknown).
    pub section: Sec,
    /// What the track's analysis says is in it at the playhead: level per band (low, mid, high,
    /// 0..1, before any mixer gain). An estimate: the real content can be ±20 % off.
    pub bands: [f64; 3],
    pub energy: f64,
    pub next_section: Option<(Sec, f64)>,
    pub hint: Hint,
}

/// The whole mixer at one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixFrame {
    /// Seconds since the scenario started, and the frame period.
    pub t: f64,
    pub dt: f64,
    pub decks: [DeckFrame; DECKS],
    /// 0 = A, 1 = B. Often left in the middle, or parked and forgotten on unassigned channels.
    pub crossfader: f64,
}

/// A policy's answer for one frame.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct MixOut {
    /// How much of each deck's show is in the base look (0..1).
    pub weights: [f32; DECKS],
    /// The deck that owns the colour scheme, motion and beat clock (None = nothing playing).
    pub lead: Option<usize>,
    /// Accents from a deck on top of the look (0..1): flashes, never the colour scheme.
    pub accents: [f32; DECKS],
}

/// A lighting mix policy: stateful, called once per frame in order.
pub trait MixPolicy {
    fn step(&mut self, frame: &MixFrame) -> MixOut;
}

impl<F: FnMut(&MixFrame) -> MixOut> MixPolicy for F {
    fn step(&mut self, frame: &MixFrame) -> MixOut {
        self(frame)
    }
}

// ---------------------------------------------------------------- engine gain laws (dsp.rs)

/// Fader 0..1 → gain.
pub fn fader_gain(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    v * v
}

/// EQ knob → gain (0 kill, 0.5 flat, 1 = +6 dB).
pub fn eq_gain(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.5 {
        (v * 2.0) * (v * 2.0)
    } else {
        10f64.powf(6.0 * (v - 0.5) * 2.0 / 20.0)
    }
}

/// Trim knob → gain (0.5 unity, ±12 dB).
pub fn trim_gain(v: f64) -> f64 {
    10f64.powf(24.0 * (v.clamp(0.0, 1.0) - 0.5) / 20.0)
}

/// Crossfader (0 = A, 1 = B) → gain of a channel on `side`.
pub fn xf_gain(cf: f64, side: XfSide) -> f64 {
    let x = match side {
        XfSide::A => cf.clamp(0.0, 1.0),
        XfSide::B => 1.0 - cf.clamp(0.0, 1.0),
        XfSide::Thru => return 1.0,
    };
    if x <= 0.5 {
        1.0
    } else if x >= 1.0 {
        0.0
    } else {
        ((x - 0.5) * std::f64::consts::PI).cos().max(0.0)
    }
}

/// Band centres (Hz) of the low / mid / high bands in the audio model.
pub const BAND_HZ: [f64; 3] = [80.0, 1000.0, 6000.0];

/// Filter knob → gain of each band (engine `filter_params`: 12 dB/oct, LP 18 k → 60 Hz below
/// the centre, HP 20 Hz → 9 kHz above it).
pub fn filter_gain(v: f64) -> [f64; 3] {
    const DEAD: f64 = 0.02;
    let d = v.clamp(0.0, 1.0) - 0.5;
    let mut g = [1.0; 3];
    if d < -DEAD {
        let a = (-d - DEAD) / (0.5 - DEAD);
        let fc = 18000.0 * (60.0f64 / 18000.0).powf(a);
        for b in 0..3 {
            g[b] = 1.0 / (1.0 + (BAND_HZ[b] / fc).powi(4)).sqrt();
        }
    } else if d > DEAD {
        let a = (d - DEAD) / (0.5 - DEAD);
        let fc = 20.0 * (9000.0f64 / 20.0).powf(a);
        for b in 0..3 {
            g[b] = 1.0 / (1.0 + (fc / BAND_HZ[b]).powi(4)).sqrt();
        }
    }
    g
}
