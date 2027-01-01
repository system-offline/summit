//! The live layer, applied by the renderer on top of the playing show(s) every frame:
//!
//! 1. **Scenes / cue stacks** (`LiveMode`): show only, scene only, or a mix fader between them, with
//!    crossfades between scenes and auto-follow of cue-stack steps.
//! 2. **Performance overrides** (`Override`): strobe, blackout, colour, intensity, flash / drop hit,
//!    freeze and chase speed, each with a priority (higher wins), a group selection, and fade in /
//!    out. Momentary = `Press` + `Release`; latched = `Toggle`.
//! 3. **Fog** (`FogSettings`): bursts on cue, held, on an auto timer, and before drops (from the
//!    show's sections), behind an arm switch and safety limits (max burst, cooldown, duty cycle).
//!
//! All of it lives in the render thread (`Renderer::live`) and costs nothing when idle: no override,
//! no scene and fog unarmed = a few branches per frame. Commands arrive as `LiveCmd`s through the
//! system's pending queue; the render thread never touches disk.

use serde::{Deserialize, Serialize};

use crate::render::PreparedShow;
use crate::scene::{CueStack, Follow, Scene};
use crate::show::{Color, Look};
use crate::venue::Venue;

fn half() -> f32 {
    0.5
}
fn d_decay() -> f32 {
    600.0
}
fn d_house_k() -> f32 {
    3000.0
}
fn d_house_level() -> f32 {
    0.6
}

/// What an override does to the fixtures it covers.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OverrideKind {
    /// Flash on/off: beat-synced when `every_beats` > 0 (0.25 = 16ths), else `hz` (capped at 25 Hz). In beats it slows by halves above 14.5 Hz.
    /// On = `color` (white if none) at full, off = dark.
    Strobe {
        #[serde(default)]
        hz: f32,
        #[serde(default)]
        every_beats: f32,
        #[serde(default = "half")]
        duty: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<Color>,
    },
    /// Dark (fades with the override's fade times). Independent of the master blackout switch.
    Blackout,
    /// Replace the colour, keep the show's intensity and movement.
    Color { color: Color },
    /// Hold intensity at `level` (1 = full "hit" while held); dark fixtures light white, or `color`
    /// when given ("full white" = level 1 + white).
    Intensity {
        level: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<Color>,
    },
    /// One-shot hit: jumps to full and decays over `decay_ms` ("drop" flash = white, ~600–1500 ms).
    /// Ends by itself.
    Flash {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<Color>,
        #[serde(default = "d_decay")]
        decay_ms: f32,
    },
    /// Hold the look on stage at the moment of the press.
    Freeze,
    /// High-suspense build into a drop (`build.rs`), bar-quantised: ends on the next 8-bar phrase
    /// line (`bars` 0), after `bars` bars (ending on a bar line), or at the leading deck's next drop
    /// (`until_drop`, from the show's sections). `manual`: no set end, it builds until released.
    /// Release (or reaching the end) = the drop: the release style's hit fires.
    Build {
        #[serde(default)]
        bars: u32,
        #[serde(default)]
        until_drop: bool,
        #[serde(default)]
        manual: bool,
        #[serde(default)]
        params: crate::build::BuildParams,
    },
    // [blocks] 16 / 20
    /// House Lights → Drop: flat warm room light that releases itself at the leading deck's next
    /// drop (from its show's sections); without a known drop it holds until released.
    House {
        #[serde(default = "d_house_k")]
        kelvin: f32,
        #[serde(default = "d_house_level")]
        level: f32,
    },
    /// Freeze Frame, live: hold the look (`freeze`), go black (`cut`) or keep only the centre
    /// fixture's look (`single`) while held.
    FreezeFrame {
        #[serde(default)]
        mode: crate::blocks::FreezeMode,
    },
    // [/blocks]
    // [schemes]
    /// Live scheme: the whole rig's palette switches to a scheme (`schemes::LIBRARY` id), keeping
    /// the show's intensity, patterns and timing; each fixture gets its own recipe (wedges' amber /
    /// UV / white, bars' RGB). `saturation` / `temperature` as in `SchemeParams`.
    Scheme {
        scheme: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<crate::schemes::SchemeParams>,
        /// Per venue fixture, filled on press (not part of the JSON).
        #[serde(skip)]
        realised: Vec<crate::schemes::Realised>,
    },
    // [/schemes]
    /// Multiply the speed of every beat-based effect (chases, pulses, autoloops, scene effects);
    /// 0.25..4. Cue timing stays on the track.
    ChaseSpeed { factor: f32 },
}

impl OverrideKind {
    pub fn name(&self) -> &'static str {
        match self {
            OverrideKind::Strobe { .. } => "strobe",
            OverrideKind::Blackout => "blackout",
            OverrideKind::Color { .. } => "color",
            OverrideKind::Intensity { .. } => "intensity",
            OverrideKind::Flash { .. } => "flash",
            OverrideKind::Freeze => "freeze",
            OverrideKind::ChaseSpeed { .. } => "chase_speed",
            OverrideKind::Build { .. } => "build",
            OverrideKind::House { .. } => "house",
            OverrideKind::FreezeFrame { .. } => "freeze_frame",
            OverrideKind::Scheme { .. } => "scheme", // [schemes]
        }
    }

    /// Default priority (higher = applied later = wins): colour 10, intensity 20, freeze 30,
    /// strobe 50, flash 60, blackout 100. Chase speed isn't layered.
    pub fn default_priority(&self) -> i32 {
        match self {
            OverrideKind::Color { .. } => 10,
            OverrideKind::Intensity { .. } => 20,
            OverrideKind::Freeze => 30,
            OverrideKind::Strobe { .. } => 50,
            OverrideKind::Flash { .. } => 60,
            OverrideKind::Blackout => 100,
            OverrideKind::ChaseSpeed { .. } => 0,
            OverrideKind::Build { .. } => 40,
            OverrideKind::House { .. } => 35,
            OverrideKind::FreezeFrame { .. } => 30,
            OverrideKind::Scheme { .. } => 12, // [schemes] just above a colour override
        }
    }
}

/// A performance override. `id` names the slot: pressing an id that is active replaces its
/// parameters (e.g. a strobe-rate fader re-presses "strobe"), releasing it fades it out.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Override {
    pub id: String,
    pub kind: OverrideKind,
    /// Venue groups / "all" / "fixture:<id>"; empty = all fixtures.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    /// None = the kind's default priority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<i32>,
    #[serde(default)]
    pub fade_in_ms: f32,
    #[serde(default)]
    pub fade_out_ms: f32,
    /// How the UI / controller fires it: false = momentary (press/release), true = latched (toggle).
    /// The engine itself only sees press / release / toggle.
    #[serde(default)]
    pub latched: bool,
}

impl Override {
    pub fn new(id: &str, kind: OverrideKind) -> Override {
        Override { id: id.into(), kind, groups: vec![], priority: None, fade_in_ms: 0.0, fade_out_ms: 0.0, latched: false }
    }
    pub fn priority(&self) -> i32 {
        self.priority.unwrap_or_else(|| self.kind.default_priority())
    }
}

impl OverrideKind {
    /// The colour of a Color override (None for the other kinds).
    pub fn pad_color(&self) -> Option<Color> {
        match self {
            OverrideKind::Color { color } => Some(*color),
            _ => None,
        }
    }

    /// The same id with another colour or scheme: pressing it changes the look instead of ending it.
    fn other_choice(&self, new: &OverrideKind) -> bool {
        match (self, new) {
            (OverrideKind::Color { color: a }, OverrideKind::Color { color: b }) => a != b,
            (OverrideKind::Scheme { scheme: a, .. }, OverrideKind::Scheme { scheme: b, .. }) => a != b,
            _ => false,
        }
    }
}

/// Show / scene / mix.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LiveMode {
    /// The track's show (or autoloop) only. Firing a scene switches to `Scene`.
    #[default]
    Show,
    /// The active scene replaces the show (fixtures outside a non-exclusive scene keep the show).
    Scene,
    /// Show and scene crossfaded by the mix fader (0 = show, 1 = scene).
    Mix,
}

/// Fog machine control and safety limits. Unarmed by default: nothing fires until the user arms it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct FogSettings {
    pub armed: bool,
    /// Output level while firing, 0..1 (fog channel value).
    pub level: f32,
    /// Length of a manual burst (ms).
    pub burst_ms: u32,
    /// Auto timer: a burst every `auto_every_s` seconds (0 = off) of `auto_burst_ms`.
    pub auto_every_s: f32,
    pub auto_burst_ms: u32,
    /// Fire before each drop of the leading deck's show (its sections), `before_drop_beats` ahead,
    /// for `before_drop_ms`.
    pub before_drop: bool,
    pub before_drop_beats: f32,
    pub before_drop_ms: u32,
    /// Safety: longest continuous output (also caps a held button), minimum gap after a burst, and
    /// the maximum fraction of time on within a rolling window.
    pub max_burst_ms: u32,
    pub min_gap_ms: u32,
    pub max_duty: f32,
    pub duty_window_s: f32,
}

impl Default for FogSettings {
    fn default() -> Self {
        FogSettings {
            armed: false,
            level: 1.0,
            burst_ms: 3000,
            auto_every_s: 0.0,
            auto_burst_ms: 2000,
            before_drop: false,
            before_drop_beats: 8.0,
            before_drop_ms: 3000,
            max_burst_ms: 10_000,
            min_gap_ms: 5_000,
            max_duty: 0.25,
            duty_window_s: 300.0,
        }
    }
}

impl FogSettings {
    /// Clamp to safe ranges (applied on every update).
    pub fn sanitized(mut self) -> FogSettings {
        self.level = self.level.clamp(0.0, 1.0);
        self.max_burst_ms = self.max_burst_ms.clamp(500, 30_000);
        self.burst_ms = self.burst_ms.clamp(100, self.max_burst_ms);
        self.auto_burst_ms = self.auto_burst_ms.clamp(100, self.max_burst_ms);
        self.before_drop_ms = self.before_drop_ms.clamp(100, self.max_burst_ms);
        self.min_gap_ms = self.min_gap_ms.clamp(1000, 600_000);
        self.max_duty = self.max_duty.clamp(0.01, 0.5);
        self.duty_window_s = self.duty_window_s.clamp(30.0, 3600.0);
        if self.auto_every_s > 0.0 {
            self.auto_every_s = self.auto_every_s.max(10.0);
        }
        self.before_drop_beats = self.before_drop_beats.clamp(0.0, 64.0);
        self
    }
}

/// Commands into the live layer (from the host API or a control surface).
#[derive(Clone, Debug)]
pub enum LiveCmd {
    Press(Override),
    Release(String),
    /// Latched: press if not active (or fading out), else release.
    Toggle(Override),
    /// Release every override (fade_ms None = each one's own fade out).
    ReleaseAll { fade_ms: Option<f32> },
    FogBurst { ms: Option<u32> },
    FogHold(bool),
    FogStop,
    FogSettings(FogSettings),
    SceneGo { scene: Scene, fade_ms: f32 },
    SceneRelease { fade_ms: f32 },
    Mode { mode: LiveMode, fade_ms: f32 },
    Mix(f32),
    /// Load a stack (scenes resolved in step order; None = deleted scene, skipped); `go` fires step 1.
    StackLoad { stack: CueStack, scenes: Vec<Option<Scene>>, go: bool },
    StackGo,
    StackBack,
    StackGoto(usize),
    StackRelease { fade_ms: f32 },
    /// [blocks] Slow Accretion set clock: arm (optionally with a new schedule) / disarm / nudge.
    Accretion { armed: bool, settings: Option<crate::blocks::accretion::AccretionSettings>, offset_min: Option<f32> },
    /// [pixels] live pixel triggers (handled by the renderer's `pixels::RenderPx`).
    Pixel(crate::pixels::live::PixelCmd),
}

/// The beat clock overrides, scenes and stacks follow.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    /// Beat on the leading deck's grid (beat 0 = its first downbeat), or free-running.
    pub beat: f64,
    /// Effective tempo (BPM × rate).
    pub bpm: f64,
    /// Leading deck (0/1), -1 = free-running (nothing playing).
    pub deck: i32,
}

// ------------------------------------------------------------------ status

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct OverrideStatus {
    pub id: String,
    pub kind: String,
    /// Envelope 0..1 (fading in / out).
    pub level: f32,
    pub priority: i32,
    pub releasing: bool,
    /// Build: progress 0..1 and beats until the drop (None for other kinds / manual builds).
    #[serde(default)]
    pub progress: Option<f32>,
    #[serde(default)]
    pub beats_left: Option<f32>,
    /// Color: which one is on (pads that share an id light up one at a time).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct StackStatus {
    pub id: String,
    pub name: String,
    /// Current step (None = loaded, not started).
    pub index: Option<usize>,
    pub steps: usize,
    /// Label of the current / next step.
    pub current: String,
    pub next: String,
    /// Auto-follow countdown, seconds (None = waits for GO).
    pub follow_in_s: Option<f32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct FogStatus {
    pub armed: bool,
    pub on: bool,
    /// Current output 0..1.
    pub level: f32,
    /// Seconds left of the running burst.
    pub remaining_s: f32,
    /// Seconds until another burst is allowed (0 = ready).
    pub cooldown_s: f32,
    /// Fraction of the duty window used.
    pub duty: f32,
    /// Why the last request didn't fire ("not armed", "cooldown 3.1 s", "duty limit 25 %").
    pub blocked: Option<String>,
    /// Why the current / last burst fired ("manual", "auto timer", "before drop at 1:32").
    pub reason: String,
    /// Fog fixtures in the venue.
    pub fixtures: u32,
    pub settings: FogSettings,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct LiveStatus {
    pub mode: LiveMode,
    /// Mix fader (Mix mode).
    pub mix: f32,
    /// How much of the output is the scene right now (0..1, animated).
    pub scene_level: f32,
    pub scene: Option<String>,
    /// Scene being crossfaded from, and progress 0..1.
    pub scene_from: Option<String>,
    pub crossfade: f32,
    pub overrides: Vec<OverrideStatus>,
    /// Effective chase-speed multiplier.
    pub chase_factor: f32,
    pub stack: Option<StackStatus>,
    pub fog: FogStatus,
    pub clock: Clock,
    /// [blocks] Slow Accretion set clock.
    #[serde(default)]
    pub accretion: crate::blocks::accretion::AccretionStatus,
}

// ------------------------------------------------------------------ helpers

/// Intensity-weighted blend from `a` to `b` by `x` (a dark side doesn't wash the colour).
#[inline]
pub fn blend(a: Look, b: Look, x: f32) -> Look {
    if x <= 0.0 {
        return a;
    }
    if x >= 1.0 {
        return b;
    }
    let wa = a.intensity * (1.0 - x);
    let wb = b.intensity * x;
    let wt = wa + wb;
    let mut color = a.color;
    if wt > 1e-6 {
        for c in 0..6 {
            color[c] = (a.color[c] * wa + b.color[c] * wb) / wt;
        }
    } else {
        for c in 0..6 {
            color[c] = a.color[c] + (b.color[c] - a.color[c]) * x;
        }
    }
    Look { color, intensity: a.intensity + (b.intensity - a.intensity) * x }
}

/// How much of its level a light shows once it is recoloured: a colour near black is a dark light, not a level of 1.
pub(crate) fn glow(c: &[f32; 6]) -> f32 {
    (c.iter().copied().fold(0.0, f32::max) / 51.0).min(1.0)
}

fn is_black(c: &[f32; 6]) -> bool {
    c.iter().all(|v| *v < 1.0)
}

const WHITE: [f32; 6] = [255.0, 255.0, 255.0, 0.0, 0.0, 0.0];

fn approach(v: f32, target: f32, rate_per_s: f32, dt: f32) -> f32 {
    if rate_per_s <= 0.0 || !rate_per_s.is_finite() {
        return target;
    }
    let step = rate_per_s * dt;
    if (target - v).abs() <= step {
        target
    } else if target > v {
        v + step
    } else {
        v - step
    }
}

fn rate_for(fade_ms: f32) -> f32 {
    if fade_ms > 0.5 {
        1000.0 / fade_ms
    } else {
        f32::INFINITY
    }
}

// ------------------------------------------------------------------ fog

#[derive(Default)]
struct Fog {
    s: FogSettings,
    on_since: Option<f64>,
    on_until: f64,
    holding: bool,
    last_off: Option<f64>,
    /// (start, end) of past bursts inside the duty window.
    history: Vec<(f64, f64)>,
    last_auto: Option<f64>,
    /// (deck, load_gen, section index) of drops already fogged.
    fired: Vec<(usize, u64, usize)>,
    blocked: Option<String>,
    reason: String,
}

impl Fog {
    fn duty(&self, now: f64) -> f32 {
        let w = self.s.duty_window_s as f64;
        let from = now - w;
        let mut on = 0.0;
        for &(a, b) in &self.history {
            on += (b.min(now) - a.max(from)).max(0.0);
        }
        if let Some(a) = self.on_since {
            on += now - a.max(from);
        }
        (on / w) as f32
    }

    fn cooldown(&self, now: f64) -> f64 {
        match self.last_off {
            Some(t) if self.on_since.is_none() => (self.s.min_gap_ms as f64 / 1000.0 - (now - t)).max(0.0),
            _ => 0.0,
        }
    }

    /// Ask for fog for `ms`. Extends a running burst (up to the max burst length).
    fn request(&mut self, now: f64, ms: u32, reason: &str) -> Result<(), String> {
        let r = self.check(now);
        if let Err(e) = &r {
            self.blocked = Some(e.clone());
            return r;
        }
        self.blocked = None;
        let ms = ms.min(self.s.max_burst_ms) as f64 / 1000.0;
        if self.on_since.is_none() {
            self.on_since = Some(now);
        }
        let cap = self.on_since.unwrap() + self.s.max_burst_ms as f64 / 1000.0;
        self.on_until = (now + ms).max(self.on_until).min(cap);
        self.reason = reason.to_string();
        Ok(())
    }

    fn check(&self, now: f64) -> Result<(), String> {
        if !self.s.armed {
            return Err("fog is not armed".into());
        }
        if self.on_since.is_some() {
            return Ok(()); // extending is fine (capped)
        }
        let cd = self.cooldown(now);
        if cd > 0.0 {
            return Err(format!("cooldown {:.1} s", cd));
        }
        if self.duty(now) >= self.s.max_duty {
            return Err(format!("duty limit {:.0} % of {:.0} min reached", self.s.max_duty * 100.0, self.s.duty_window_s / 60.0));
        }
        Ok(())
    }

    fn stop(&mut self, now: f64) {
        if let Some(a) = self.on_since.take() {
            self.history.push((a, now));
            self.last_off = Some(now);
        }
        self.holding = false;
        self.on_until = 0.0;
    }

    /// Advance; returns the output level.
    fn tick(&mut self, now: f64, drop: Option<&DropCue>) -> f32 {
        if !self.s.armed {
            if self.on_since.is_some() {
                self.stop(now);
            }
            return 0.0;
        }
        if self.s.auto_every_s > 0.0 {
            let due = self.last_auto.map(|t| now - t >= self.s.auto_every_s as f64).unwrap_or(true);
            if due {
                self.last_auto = Some(now);
                let _ = self.request(now, self.s.auto_burst_ms, "auto timer");
            }
        }
        if self.s.before_drop {
            if let Some(d) = drop {
                let key = (d.deck, d.load_gen, d.section);
                if d.in_ms >= 0.0 && d.in_ms <= d.lead_ms && !self.fired.contains(&key) {
                    self.fired.push(key);
                    if self.fired.len() > 64 {
                        self.fired.remove(0);
                    }
                    let at = d.drop_ms / 1000.0;
                    let _ = self.request(now, self.s.before_drop_ms, &format!("before drop at {}:{:02}", (at / 60.0) as u32, (at % 60.0) as u32));
                }
            }
        }
        if let Some(a) = self.on_since {
            let cap = a + self.s.max_burst_ms as f64 / 1000.0;
            if (!self.holding && now >= self.on_until) || now >= cap {
                self.stop(now);
            }
        }
        let w = self.s.duty_window_s as f64;
        self.history.retain(|&(_, b)| b > now - w);
        if self.on_since.is_some() {
            self.s.level
        } else {
            0.0
        }
    }
}

/// The next drop of the leading deck's show (from its sections), for "fog before drop".
#[derive(Clone, Copy, Debug)]
pub struct DropCue {
    pub deck: usize,
    pub load_gen: u64,
    pub section: usize,
    /// Track time of the drop (ms) and real time until it (ms, at the deck's rate).
    pub drop_ms: f64,
    pub in_ms: f64,
    /// Lead window (ms of real time).
    pub lead_ms: f64,
}

// ------------------------------------------------------------------ live

struct Active {
    ov: Override,
    prio: i32,
    seq: u64,
    fixtures: Vec<usize>,
    level: f32,
    releasing: bool,
    t0: f64,
    snapshot: Vec<Look>,
    /// Build run state (set on its first frame), and "drop now" (released).
    build: Option<BuildRun>,
    finish: bool,
    /// [blocks] House: the drop it waits for ((deck, load_gen, section), ms until it).
    house: Option<((usize, u64, usize), f64)>,
}

/// A running build counts its own beats (`at`, from 0 to `end`): the deck's beat number jumps when another deck
/// takes the lead, and on a loop or a seek, and a build must go on through all of them.
#[derive(Clone, Copy, Debug)]
struct BuildRun {
    at: f64,
    end: f64,
    /// Deck and beat at the last frame.
    last: (i32, f64),
    /// The drop it ends on (deck, load_gen, section): a loop before it moves the end back.
    drop: Option<(usize, u64, usize)>,
    fog_fired: bool,
    p: f32,
    left: f64,
}

struct SceneSlot {
    id: String,
    prep: PreparedShow,
    /// Fixtures the scene covers (non-exclusive scenes leave the others to the show).
    covered: Vec<bool>,
}

struct StackRun {
    stack: CueStack,
    scenes: Vec<Option<Scene>>,
    index: Option<usize>,
    entered: f64,
    entered_beat: f64,
}

pub struct Live {
    overrides: Vec<Active>,
    seq: u64,
    mode: LiveMode,
    mix: f32,
    cur: Option<SceneSlot>,
    prev: Option<SceneSlot>,
    xf: f32,
    xf_rate: f32,
    amt: f32,
    amt_rate: f32,
    releasing_scene: bool,
    stack: Option<StackRun>,
    fog: Fog,
    pub fog_level: f32,
    fog_fixtures: u32,
    scratch_a: Vec<Look>,
    scratch_b: Vec<Look>,
    last_now: Option<f64>,
    pub clock: Clock,
    pending_freeze: bool,
    /// The deck the clock follows plays and the room hears it (set by the renderer each frame).
    pub lead_heard: bool,
    /// [blocks] Slow Accretion set clock.
    pub accretion: crate::blocks::accretion::SetClock,
}

impl Live {
    pub fn new(n: usize, venue: &Venue) -> Live {
        Live {
            overrides: vec![],
            seq: 0,
            mode: LiveMode::Show,
            mix: 0.0,
            cur: None,
            prev: None,
            xf: 1.0,
            xf_rate: f32::INFINITY,
            amt: 0.0,
            amt_rate: f32::INFINITY,
            releasing_scene: false,
            stack: None,
            fog: Fog::default(),
            fog_level: 0.0,
            fog_fixtures: fog_fixture_count(venue),
            scratch_a: vec![Look::DARK; n],
            scratch_b: vec![Look::DARK; n],
            last_now: None,
            clock: Clock { beat: 0.0, bpm: 120.0, deck: -1 },
            pending_freeze: false,
            lead_heard: true,
            accretion: Default::default(),
        }
    }

    /// Highest-priority active live scheme override after `apply`, for per-cell pixel-bar remapping.
    pub fn active_scheme(&self) -> Option<(&'static crate::schemes::Scheme, &[crate::schemes::Realised], &[usize], f32)> {
        self.overrides
            .iter()
            .filter(|a| a.level > 1e-4)
            .filter_map(|a| match &a.ov.kind {
                OverrideKind::Scheme { scheme, realised, .. } => {
                    let s = crate::schemes::by_id(scheme)?;
                    Some((a.prio, a.seq, s, realised.as_slice(), a.fixtures.as_slice(), a.level))
                }
                _ => None,
            })
            .max_by_key(|(p, seq, ..)| (*p, *seq))
            .map(|(_, _, s, realised, fixtures, level)| (s, realised, fixtures, level))
    }

    /// Re-resolve everything against a changed venue (venue editor applied live).
    pub fn rebind(&mut self, venue: &Venue) {
        let n = venue.fixtures.len();
        self.scratch_a = vec![Look::DARK; n];
        self.scratch_b = vec![Look::DARK; n];
        self.fog_fixtures = fog_fixture_count(venue);
        for a in &mut self.overrides {
            a.fixtures = resolve(&a.ov.groups, venue);
            a.snapshot.resize(n, Look::DARK);
            crate::schemes::realise_override(&mut a.ov.kind, venue); // [schemes]
        }
        for slot in [&mut self.cur, &mut self.prev].into_iter().flatten() {
            let show = slot.prep.compiled.show.clone();
            let covered = covered_by(&show, venue);
            slot.prep = PreparedShow::new(show, venue);
            slot.covered = covered;
        }
    }

    /// True when nothing live is happening (no override, no scene, fog idle): the renderer skips us.
    pub fn idle(&self) -> bool {
        self.overrides.is_empty() && self.cur.is_none() && self.amt == 0.0 && !self.fog.s.armed && self.fog_level == 0.0 && self.stack.is_none()
    }

    /// Wants the next drop of the leading deck (fog before drop is armed).
    pub fn wants_drops(&self) -> bool {
        (self.fog.s.armed && self.fog.s.before_drop)
            || self.overrides.iter().any(|a| matches!(a.ov.kind, OverrideKind::House { .. }) && !a.releasing)
            || self.overrides.iter().any(|a| matches!(a.ov.kind, OverrideKind::Build { until_drop: true, .. }))
    }

    pub fn fog_settings(&self) -> &FogSettings {
        &self.fog.s
    }

    /// [blocks] Slow Accretion: the allowed layers now (`ALL` when disarmed). Starts the set
    /// clock on the first play when it waits for one.
    pub fn layer_mask(&mut self, now: f64, playing: bool) -> crate::blocks::LayerMask {
        if !self.accretion.armed {
            return crate::blocks::LayerMask::ALL;
        }
        self.accretion.tick(now, playing);
        self.accretion.mask(now)
    }

    /// Effective chase-speed multiplier (1 = unchanged).
    pub fn chase_factor(&self) -> f32 {
        let mut f = 1.0f32;
        for a in &self.overrides {
            if let OverrideKind::ChaseSpeed { factor } = a.ov.kind {
                let k = factor.clamp(0.25, 4.0);
                f *= 1.0 + (k - 1.0) * a.level;
            }
        }
        f
    }

    pub fn command(&mut self, cmd: LiveCmd, venue: &Venue, now: f64) {
        match cmd {
            LiveCmd::Press(ov) => self.press(ov, venue, now),
            LiveCmd::Release(id) => self.release(&id, None),
            LiveCmd::Toggle(ov) => {
                if self.overrides.iter().any(|a| a.ov.id == ov.id && !a.releasing && !a.ov.kind.other_choice(&ov.kind)) {
                    self.release(&ov.id, None);
                } else {
                    self.press(ov, venue, now);
                }
            }
            LiveCmd::ReleaseAll { fade_ms } => {
                // a clean way out: a build ends without its hit (releasing it by itself is the drop)
                for a in &mut self.overrides {
                    a.releasing = true;
                    a.finish = false;
                    if let Some(f) = fade_ms {
                        a.ov.fade_out_ms = f;
                    }
                }
            }
            LiveCmd::FogBurst { ms } => {
                let ms = ms.unwrap_or(self.fog.s.burst_ms);
                let _ = self.fog.request(now, ms, "manual");
            }
            LiveCmd::FogHold(on) => {
                if on {
                    if self.fog.request(now, self.fog.s.max_burst_ms, "held").is_ok() {
                        self.fog.holding = true;
                    }
                } else if self.fog.holding {
                    self.fog.holding = false;
                    self.fog.on_until = now;
                }
            }
            LiveCmd::FogStop => self.fog.stop(now),
            LiveCmd::FogSettings(s) => {
                let s = s.sanitized();
                if !s.armed {
                    self.fog.stop(now);
                }
                if s.auto_every_s != self.fog.s.auto_every_s {
                    self.fog.last_auto = Some(now); // first auto burst one period from now
                }
                self.fog.s = s;
            }
            LiveCmd::SceneGo { scene, fade_ms } => self.scene_go(&scene, fade_ms, venue),
            LiveCmd::SceneRelease { fade_ms } => self.scene_release(fade_ms),
            LiveCmd::Mode { mode, fade_ms } => {
                self.mode = mode;
                self.amt_rate = rate_for(fade_ms);
                self.releasing_scene = false;
            }
            LiveCmd::Mix(x) => {
                self.mix = x.clamp(0.0, 1.0);
                if self.mode != LiveMode::Mix {
                    self.mode = LiveMode::Mix;
                }
                self.amt_rate = 8.0; // fader smoothing (~125 ms full travel)
            }
            LiveCmd::StackLoad { stack, scenes, go } => {
                self.stack = Some(StackRun { stack, scenes, index: None, entered: now, entered_beat: self.clock.beat });
                if go {
                    self.stack_step(1, venue, now);
                }
            }
            LiveCmd::StackGo => self.stack_step(1, venue, now),
            LiveCmd::StackBack => self.stack_step(-1, venue, now),
            LiveCmd::StackGoto(i) => self.stack_goto(i, venue, now),
            LiveCmd::StackRelease { fade_ms } => {
                self.stack = None;
                self.scene_release(fade_ms);
            }
            LiveCmd::Pixel(_) => {} // [pixels] the renderer takes these before us
            LiveCmd::Accretion { armed, settings, offset_min } => {
                if armed {
                    if !self.accretion.armed || settings.is_some() {
                        self.accretion.arm(settings, now, false);
                    }
                    if let Some(m) = offset_min {
                        self.accretion.offset_min = m;
                    }
                } else {
                    self.accretion.disarm();
                }
            }
        }
    }

    pub(crate) fn press(&mut self, mut ov: Override, venue: &Venue, now: f64) {
        let fixtures = resolve(&ov.groups, venue);
        crate::schemes::realise_override(&mut ov.kind, venue); // [schemes]
        let n = venue.fixtures.len();
        let prio = ov.priority();
        if let Some(a) = self.overrides.iter_mut().find(|a| a.ov.id == ov.id) {
            let restart = matches!(ov.kind, OverrideKind::Flash { .. }) || a.releasing;
            let refreeze = matches!(ov.kind, OverrideKind::Freeze | OverrideKind::FreezeFrame { .. }) && a.releasing;
            a.ov = ov;
            a.prio = prio;
            a.fixtures = fixtures;
            a.releasing = false;
            if restart {
                a.t0 = now;
            }
            if refreeze {
                self.pending_freeze = true;
            }
        } else {
            self.seq += 1;
            let freeze = matches!(ov.kind, OverrideKind::Freeze | OverrideKind::FreezeFrame { .. });
            self.overrides.push(Active { ov, prio, seq: self.seq, fixtures, level: 0.0, releasing: false, t0: now, snapshot: vec![Look::DARK; n], build: None, finish: false, house: None });
            if freeze {
                self.pending_freeze = true;
            }
        }
        self.overrides.sort_by_key(|a| (a.prio, a.seq));
    }

    fn release(&mut self, id: &str, fade_ms: Option<f32>) {
        for a in &mut self.overrides {
            if a.ov.id == id {
                if matches!(a.ov.kind, OverrideKind::Build { .. }) {
                    a.finish = true; // release = the drop
                    continue;
                }
                a.releasing = true;
                if let Some(f) = fade_ms {
                    a.ov.fade_out_ms = f;
                }
            }
        }
    }

    fn scene_go(&mut self, scene: &Scene, fade_ms: f32, venue: &Venue) {
        let show = scene.to_show();
        let mut covered = covered_by(&show, venue);
        if scene.exclusive {
            covered.iter_mut().for_each(|c| *c = true);
        }
        let slot = SceneSlot { id: scene.id.clone(), prep: PreparedShow::new(show, venue), covered };
        let rate = rate_for(fade_ms);
        if self.cur.is_some() && self.amt > 0.0 && !self.releasing_scene {
            self.prev = self.cur.take();
            self.xf = 0.0;
        } else {
            self.prev = None;
            self.xf = 1.0;
        }
        self.xf_rate = rate;
        self.cur = Some(slot);
        self.releasing_scene = false;
        if self.mode == LiveMode::Show {
            self.mode = LiveMode::Scene;
        }
        self.amt_rate = rate;
    }

    fn scene_release(&mut self, fade_ms: f32) {
        if self.cur.is_some() {
            self.releasing_scene = true;
            self.amt_rate = rate_for(fade_ms);
        }
    }

    fn stack_step(&mut self, dir: i32, venue: &Venue, now: f64) {
        let Some(run) = &self.stack else { return };
        let n = run.stack.steps.len();
        if n == 0 {
            return;
        }
        // skip steps whose scene was deleted
        let mut i = run.index.map(|i| i as i64).unwrap_or(-1);
        for _ in 0..n {
            i += dir as i64;
            if i >= n as i64 {
                if run.stack.looped {
                    i = 0;
                } else {
                    return;
                }
            }
            if i < 0 {
                if run.stack.looped && run.index.is_some() {
                    i = n as i64 - 1;
                } else {
                    return;
                }
            }
            if run.scenes.get(i as usize).map(|s| s.is_some()).unwrap_or(false) {
                break;
            }
        }
        self.stack_goto(i as usize, venue, now);
    }

    fn stack_goto(&mut self, i: usize, venue: &Venue, now: f64) {
        let beat = self.clock.beat;
        let bpm = self.clock.bpm;
        let Some(run) = &mut self.stack else { return };
        let Some(Some(scene)) = run.scenes.get(i).cloned() else { return };
        let fade = run.stack.steps[i].fade_ms_at(bpm);
        run.index = Some(i);
        run.entered = now;
        run.entered_beat = beat;
        self.scene_go(&scene, fade, venue);
    }

    /// Per frame, after the decks are mixed into `looks` (no master yet). `dt` from `now`.
    /// Returns true if it wrote movement into `motion` (Build on moving fixtures).
    #[allow(clippy::too_many_arguments)]
    pub fn apply(&mut self, looks: &mut [Look], now: f64, clock: Clock, scene_beat: f64, drop: Option<&DropCue>, venue: &Venue, moves: &[bool], motion: &mut [crate::build::Motion]) -> bool {
        let mut moved = false;
        let mut spawn: Vec<Override> = vec![];
        let dt = match self.last_now {
            Some(t) => (now - t).clamp(0.0, 0.25) as f32,
            None => 0.0,
        };
        let elapsed = self.last_now.map_or(0.0, |t| (now - t).clamp(0.0, 5.0));
        self.last_now = Some(now);
        self.clock = clock;

        // cue-stack auto follow
        if let Some(run) = &self.stack {
            if let Some(i) = run.index {
                let go = match run.stack.steps[i].follow {
                    Follow::Manual => false,
                    Follow::AfterMs { ms } => (now - run.entered) * 1000.0 >= ms as f64,
                    Follow::AfterBeats { beats } => clock.beat - run.entered_beat >= beats as f64,
                    Follow::NextBar => (clock.beat / 4.0).floor() > (run.entered_beat / 4.0).floor(),
                    Follow::NextPhrase => (clock.beat / 32.0).floor() > (run.entered_beat / 32.0).floor(),
                };
                if go {
                    self.stack_step(1, venue, now);
                }
            }
        }

        // scene layer
        let target = if self.releasing_scene || self.cur.is_none() {
            0.0
        } else {
            match self.mode {
                LiveMode::Show => 0.0,
                LiveMode::Scene => 1.0,
                LiveMode::Mix => self.mix,
            }
        };
        self.amt = approach(self.amt, target, self.amt_rate, dt);
        self.xf = approach(self.xf, 1.0, self.xf_rate, dt);
        if self.xf >= 1.0 {
            self.prev = None;
        }
        if self.releasing_scene && self.amt <= 0.0 {
            self.cur = None;
            self.prev = None;
            self.releasing_scene = false;
            if self.mode == LiveMode::Scene {
                self.mode = LiveMode::Show;
            }
        }
        if self.amt > 0.0 {
            if let Some(cur) = &self.cur {
                let t_ms = cur.prep.compiled.show.to_ms(scene_beat);
                cur.prep.eval(t_ms, scene_beat, &mut self.scratch_a);
                let mut cov_prev: Option<&Vec<bool>> = None;
                if let Some(prev) = &self.prev {
                    prev.prep.eval(t_ms, scene_beat, &mut self.scratch_b);
                    for f in 0..self.scratch_a.len() {
                        self.scratch_a[f] = blend(self.scratch_b[f], self.scratch_a[f], self.xf);
                    }
                    cov_prev = Some(&prev.covered);
                }
                for f in 0..looks.len().min(self.scratch_a.len()) {
                    let c = cur.covered.get(f).copied().unwrap_or(true);
                    let p = cov_prev.and_then(|v| v.get(f).copied()).unwrap_or(false);
                    // fixtures covered by neither scene keep the show
                    let k = if c {
                        self.amt
                    } else if p {
                        self.amt * (1.0 - self.xf)
                    } else {
                        0.0
                    };
                    if k > 0.0 {
                        looks[f] = blend(looks[f], self.scratch_a[f], k);
                    }
                }
            }
        }

        // overrides (ascending priority: the highest is applied last and wins)
        if self.pending_freeze {
            self.pending_freeze = false;
            for a in &mut self.overrides {
                if matches!(a.ov.kind, OverrideKind::Freeze | OverrideKind::FreezeFrame { .. }) && a.level == 0.0 {
                    let n = looks.len().min(a.snapshot.len());
                    a.snapshot[..n].copy_from_slice(&looks[..n]);
                }
            }
        }
        for a in &mut self.overrides {
            // envelope
            if a.releasing {
                a.level = approach(a.level, 0.0, rate_for(a.ov.fade_out_ms), dt);
            } else {
                a.level = approach(a.level, 1.0, rate_for(a.ov.fade_in_ms), dt);
            }
            let e = a.level;
            match &a.ov.kind {
                OverrideKind::Strobe { hz, every_beats, duty, color } => {
                    let duty = duty.clamp(0.05, 0.95);
                    let ph = if *every_beats > 0.0 {
                        (clock.beat / strobe_beats(*every_beats, clock.bpm)).rem_euclid(1.0) as f32
                    } else {
                        ((now - a.t0) * hz.clamp(0.1, 25.0) as f64).rem_euclid(1.0) as f32
                    };
                    let on = ph < duty;
                    let col = color.map(|c| c.to_f()).unwrap_or(WHITE);
                    let target = Look { color: col, intensity: if on { 1.0 } else { 0.0 } };
                    for &f in &a.fixtures {
                        if let Some(l) = looks.get_mut(f) {
                            *l = blend_plain(*l, target, e);
                        }
                    }
                }
                OverrideKind::Blackout => {
                    for &f in &a.fixtures {
                        if let Some(l) = looks.get_mut(f) {
                            l.intensity *= 1.0 - e;
                        }
                    }
                }
                OverrideKind::Color { color } => {
                    let c = color.to_f();
                    for &f in &a.fixtures {
                        if let Some(l) = looks.get_mut(f) {
                            *l = blend(*l, Look { color: c, intensity: l.intensity * glow(&l.color) }, e);
                        }
                    }
                }
                OverrideKind::Intensity { level, color } => {
                    let c = color.map(|c| c.to_f());
                    for &f in &a.fixtures {
                        if let Some(l) = looks.get_mut(f) {
                            // (black is dark, however bright: it must not come up in the pad's colour at that level)
                            let from = if is_black(&l.color) { Look { color: l.color, intensity: 0.0 } } else { *l };
                            let color = c.unwrap_or(if is_black(&l.color) { WHITE } else { l.color });
                            *l = blend(from, Look { color, intensity: level.clamp(0.0, 1.0) }, e);
                        }
                    }
                }
                OverrideKind::Flash { color, decay_ms } => {
                    let age = ((now - a.t0) * 1000.0) as f32;
                    let d = (1.0 - age / decay_ms.max(30.0)).max(0.0);
                    let k = e * d * d;
                    if d <= 0.0 {
                        a.releasing = true;
                        a.level = 0.0;
                    }
                    for &f in &a.fixtures {
                        if let Some(l) = looks.get_mut(f) {
                            let col = color.map(|c| c.to_f()).unwrap_or(if is_black(&l.color) || l.intensity < 0.05 { WHITE } else { l.color });
                            *l = blend_plain(*l, Look { color: col, intensity: 1.0 }, k);
                        }
                    }
                }
                OverrideKind::Freeze => {
                    for &f in &a.fixtures {
                        if let (Some(l), Some(s)) = (looks.get_mut(f), a.snapshot.get(f)) {
                            *l = blend(*l, *s, e);
                        }
                    }
                }
                OverrideKind::ChaseSpeed { .. } => {}
                // [blocks] 16: House Lights → Drop (released by the drop itself)
                OverrideKind::House { kelvin, level } => {
                    let key = drop.map(|d| ((d.deck, d.load_gen, d.section), d.in_ms));
                    match (key, a.house) {
                        // the music stopped: that is no drop, the room stays lit
                        _ if !self.lead_heard => {}
                        (Some((k, ms)), None) => a.house = Some((k, ms)),
                        (Some((k, ms)), Some((h, _))) if k == h => a.house = Some((h, ms)),
                        (_, Some(_)) => {
                            // the drop it waited for has arrived (or the deck changed): out at once
                            a.releasing = true;
                            a.level = 0.0;
                            continue;
                        }
                        (None, None) => {}
                    }
                    for &f in &a.fixtures {
                        if let Some(l) = looks.get_mut(f) {
                            let caps = venue.fixtures.get(f).map(crate::blocks::Caps::of).unwrap_or_default();
                            let target = Look { color: crate::blocks::kelvin_look(*kelvin, caps), intensity: level.clamp(0.0, 1.0) };
                            *l = blend(*l, target, e);
                        }
                    }
                }
                // [blocks] 20: Freeze Frame, live
                OverrideKind::FreezeFrame { mode } => {
                    let centre = a.fixtures.get(a.fixtures.len() / 2).copied();
                    for &f in &a.fixtures {
                        if let (Some(l), Some(s)) = (looks.get_mut(f), a.snapshot.get(f)) {
                            let target = match mode {
                                crate::blocks::FreezeMode::Freeze => *s,
                                crate::blocks::FreezeMode::Cut => Look { color: l.color, intensity: 0.0 },
                                crate::blocks::FreezeMode::Single => {
                                    if Some(f) == centre {
                                        *s
                                    } else {
                                        Look { color: l.color, intensity: 0.0 }
                                    }
                                }
                            };
                            *l = blend(*l, target, e);
                        }
                    }
                }
                // [schemes] live scheme: recolour, keep intensity and patterns
                OverrideKind::Scheme { scheme, realised, .. } => {
                    if let Some(s) = crate::schemes::by_id(scheme) {
                        for &f in &a.fixtures {
                            if let (Some(l), Some(r)) = (looks.get_mut(f), realised.get(f)) {
                                let c = crate::schemes::remap(l, s, r);
                                *l = blend(*l, Look { color: c, intensity: l.intensity * glow(&l.color) }, e);
                            }
                        }
                    }
                }
                OverrideKind::Build { bars, until_drop, manual, params } => {
                    let beat = clock.beat;
                    let mpb = 60.0 / clock.bpm.max(1.0);
                    let to_drop = drop.filter(|_| *until_drop && !*manual).map(|d| ((d.deck, d.load_gen, d.section), d.in_ms / 1000.0 / mpb));
                    let mut run = a.build.unwrap_or_else(|| {
                        let len = if *manual {
                            if *bars > 0 { *bars as f64 * 4.0 } else { 32.0 }
                        } else if let Some((_, beats)) = to_drop {
                            beats
                        } else {
                            crate::build::end_beat(beat, *bars) - beat
                        };
                        BuildRun { at: 0.0, end: len.max(1.0), last: (clock.deck, beat), drop: to_drop.map(|d| d.0), fog_fired: false, p: 0.0, left: len }
                    });
                    let steady = elapsed / mpb;
                    let step = beat - run.last.1;
                    // the deck's own beats while they run on; a jump or another deck: time at its tempo
                    run.at += if run.last.0 == clock.deck && step >= 0.0 && step <= steady * 1.5 + 0.5 { step } else { steady };
                    run.last = (clock.deck, beat);
                    if let Some((key, beats)) = to_drop {
                        if run.drop == Some(key) {
                            run.end = (run.at + beats).max(1.0);
                        }
                    }
                    let mut p = (run.at / run.end.max(1.0)) as f32;
                    let mut left = run.end - run.at;
                    if *manual {
                        p = p.min(0.97);
                        left = left.max(2.0);
                    } else if run.at >= run.end && !a.releasing {
                        a.finish = true;
                    }
                    run.p = p.clamp(0.0, 1.0);
                    run.left = left.max(0.0);
                    if params.fog && !run.fog_fired && p >= 0.8 {
                        run.fog_fired = true;
                        let ms = ((left.max(1.0) * mpb * 1000.0) as u32).min(4000);
                        let _ = self.fog.request(now, ms, "build");
                    }
                    a.build = Some(run);
                    if a.finish {
                        if params.release != crate::build::BuildRelease::Straight {
                            let mut hit = Override::new("build-hit", OverrideKind::Flash { color: Some(Color::WHITE), decay_ms: crate::build::hit_decay_ms(clock.bpm) });
                            hit.groups = a.ov.groups.clone();
                            spawn.push(hit);
                        }
                        a.releasing = true;
                        a.level = 0.0;
                        continue;
                    }
                    let n = a.fixtures.len();
                    for (j, &f) in a.fixtures.iter().enumerate() {
                        if let Some(l) = looks.get_mut(f) {
                            let b = crate::build::build_frame(params, p, left, scene_beat, j, n, *l);
                            for k in 0..6 {
                                l.color[k] += (b.color[k] - l.color[k]) * e;
                            }
                            l.intensity += (b.intensity - l.intensity) * e;
                        }
                        if moves.get(f).copied().unwrap_or(false) {
                            if let Some(m) = motion.get_mut(f) {
                                *m = crate::build::build_motion(params, p, scene_beat, j, n);
                                moved = true;
                            }
                        }
                    }
                }
            }
        }
        self.overrides.retain(|a| !(a.releasing && a.level <= 0.0));
        for ov in spawn {
            self.press(ov, venue, now);
        }

        // fog
        self.fog_level = self.fog.tick(now, drop);
        moved
    }

    /// Fill `out` (reusing its allocations).
    /// [flash] A blackout over the whole rig is held.
    pub fn blacked_out(&self, fixtures: usize) -> bool {
        self.overrides.iter().any(|a| !a.releasing && matches!(a.ov.kind, OverrideKind::Blackout) && a.fixtures.len() >= fixtures)
    }

    /// [pixels] Progress of the running live Build (the pixel bars show it as a fill meter).
    pub fn build_level(&self) -> Option<f32> {
        self.overrides.iter().filter(|a| !a.releasing).find_map(|a| a.build.map(|b| b.p))
    }

    pub fn status_into(&self, out: &mut LiveStatus, now: f64) {
        out.mode = self.mode;
        out.mix = self.mix;
        out.scene_level = self.amt;
        set_opt(&mut out.scene, self.cur.as_ref().map(|s| s.id.as_str()));
        set_opt(&mut out.scene_from, self.prev.as_ref().map(|s| s.id.as_str()));
        out.crossfade = self.xf;
        out.overrides.truncate(self.overrides.len());
        for (i, a) in self.overrides.iter().enumerate() {
            if i >= out.overrides.len() {
                out.overrides.push(OverrideStatus::default());
            }
            let o = &mut out.overrides[i];
            if o.id != a.ov.id {
                o.id.clone_from(&a.ov.id);
            }
            if o.kind != a.ov.kind.name() {
                o.kind = a.ov.kind.name().to_string();
            }
            o.level = a.level;
            o.priority = a.prio;
            o.releasing = a.releasing;
            o.color = a.ov.kind.pad_color();
            let manual = matches!(a.ov.kind, OverrideKind::Build { manual: true, .. });
            o.progress = a.build.filter(|_| !manual).map(|b| b.p);
            o.beats_left = a.build.filter(|_| !manual).map(|b| b.left as f32);
            if let Some((_, ms)) = a.house {
                // [blocks] House: beats until the drop that releases it
                o.beats_left = Some((ms / 1000.0 * self.clock.bpm.max(1.0) / 60.0).max(0.0) as f32);
            }
        }
        out.chase_factor = self.chase_factor();
        match &self.stack {
            None => out.stack = None,
            Some(run) => {
                let st = out.stack.get_or_insert_with(StackStatus::default);
                if st.id != run.stack.id {
                    st.id.clone_from(&run.stack.id);
                    st.name.clone_from(&run.stack.name);
                }
                st.index = run.index;
                st.steps = run.stack.steps.len();
                let label = |i: usize| -> String {
                    let s = &run.stack.steps[i];
                    if !s.label.is_empty() {
                        s.label.clone()
                    } else {
                        run.scenes.get(i).and_then(|x| x.as_ref()).map(|x| x.name.clone()).unwrap_or_else(|| "(missing scene)".into())
                    }
                };
                let n = run.stack.steps.len();
                st.current = run.index.map(label).unwrap_or_default();
                let next = match run.index {
                    None if n > 0 => Some(0),
                    Some(i) if i + 1 < n => Some(i + 1),
                    Some(_) if run.stack.looped && n > 0 => Some(0),
                    _ => None,
                };
                st.next = next.map(label).unwrap_or_default();
                st.follow_in_s = run.index.and_then(|i| {
                    let beat_s = 60.0 / self.clock.bpm.max(1.0);
                    let b = self.clock.beat;
                    match run.stack.steps[i].follow {
                        Follow::Manual => None,
                        Follow::AfterMs { ms } => Some((ms as f64 / 1000.0 - (now - run.entered)).max(0.0) as f32),
                        Follow::AfterBeats { beats } => Some(((run.entered_beat + beats as f64 - b) * beat_s).max(0.0) as f32),
                        Follow::NextBar => Some((((run.entered_beat / 4.0).floor() + 1.0) * 4.0 - b).max(0.0) as f32 * beat_s as f32),
                        Follow::NextPhrase => Some((((run.entered_beat / 32.0).floor() + 1.0) * 32.0 - b).max(0.0) as f32 * beat_s as f32),
                    }
                });
            }
        }
        let f = &self.fog;
        let fs = &mut out.fog;
        fs.armed = f.s.armed;
        fs.on = f.on_since.is_some();
        fs.level = self.fog_level;
        fs.remaining_s = if f.on_since.is_some() {
            if f.holding {
                (f.on_since.unwrap() + f.s.max_burst_ms as f64 / 1000.0 - now).max(0.0) as f32
            } else {
                (f.on_until - now).max(0.0) as f32
            }
        } else {
            0.0
        };
        fs.cooldown_s = f.cooldown(now) as f32;
        fs.duty = f.duty(now);
        if fs.blocked != f.blocked {
            fs.blocked.clone_from(&f.blocked);
        }
        if fs.reason != f.reason {
            fs.reason.clone_from(&f.reason);
        }
        fs.fixtures = self.fog_fixtures;
        if fs.settings != f.s {
            fs.settings = f.s.clone();
        }
        out.clock = self.clock;
        if self.accretion.armed || out.accretion.armed || out.accretion.settings != self.accretion.settings {
            out.accretion = self.accretion.status(now);
        }
    }
}

fn set_opt(dst: &mut Option<String>, src: Option<&str>) {
    match (dst.as_deref(), src) {
        (Some(a), Some(b)) if a == b => {}
        (None, None) => {}
        _ => *dst = src.map(str::to_string),
    }
}

/// Fastest strobe (Hz) set in beats: three frames of a 44 Hz rig, so its on and off halves stay even.
const MAX_STROBE_HZ: f64 = 14.5;

/// Beats per flash of a strobe set in beats: doubled (still on the grid) until the rig can show it.
fn strobe_beats(every: f32, bpm: f64) -> f64 {
    let mut p = (every as f64).max(1.0 / 64.0);
    while bpm.is_finite() && bpm > 0.0 && bpm / 60.0 / p > MAX_STROBE_HZ {
        p *= 2.0;
    }
    p
}

/// Plain linear blend (strobe / flash: the target's colour shows even while the base is dark).
#[inline]
fn blend_plain(a: Look, b: Look, x: f32) -> Look {
    if x <= 0.0 {
        return a;
    }
    let mut color = a.color;
    // colour jumps to the target's while it's lit, so a white strobe isn't tinted
    let cx = if b.intensity > 0.0 { x } else { 0.0 };
    for c in 0..6 {
        color[c] += (b.color[c] - color[c]) * cx;
    }
    Look { color, intensity: a.intensity + (b.intensity - a.intensity) * x }
}

fn resolve(groups: &[String], venue: &Venue) -> Vec<usize> {
    if groups.is_empty() {
        return venue.resolve_group("all");
    }
    let mut v: Vec<usize> = groups.iter().flat_map(|g| venue.resolve_group(g)).collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn covered_by(show: &crate::show::Show, venue: &Venue) -> Vec<bool> {
    let mut c = vec![false; venue.fixtures.len()];
    for t in &show.tracks {
        for i in venue.resolve_group(&t.group) {
            c[i] = true;
        }
    }
    c
}

fn fog_fixture_count(venue: &Venue) -> u32 {
    venue.fixtures.iter().filter(|f| f.has(crate::venue::ChannelKind::Fog)).count() as u32
}
