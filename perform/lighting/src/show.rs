//! Show model: a versioned, serde-JSON timeline of cues per fixture group, plus metadata and
//! sections (the "why" view). Owned by the Lighting Engine; the auto-scripter (`generate`) and
//! the SoundSwitch importer produce it, the renderer plays it. Schema documented in LIGHTING.md.
//!
//! Rules the renderer follows (the contract for generators):
//! - All times in a show (cue start/end, fades, section bounds) are in the show's `timebase`:
//!   milliseconds of track time, or beats of the track's own grid (`meta.bpm`, `meta.beat_offset_ms`;
//!   beat 0 = the downbeat at `beat_offset_ms`, beat b = beat_offset_ms + b · 60000 / bpm).
//!   Track time is the deck position, so tempo changes, seeks and loops need nothing special.
//! - Effect periods (`step_beats`, `every_beats`, `cycle_beats`) are always in beats of the track grid.
//! - A cue covers `start <= t < end`. Within one group track the latest-starting active cue wins.
//! - Group tracks are layered in list order: a later track overrides earlier ones on the fixtures it
//!   covers while it has an active cue (LTP). Fixtures with no active cue are dark.
//! - `loop_beats` set = the show is an endless pattern (autoloop): time wraps modulo that length.

use serde::{Deserialize, Serialize};

/// Current schema version. Readers accept any version <= this one (fields are only ever added,
/// with serde defaults).
/// v2 (blocks 11–20): effects `wave`, `reveal`, `aperture`, `hits`, `notes`, `freeze`, `whites`,
/// cue `layer` tags, `blocks` (timeline lanes). v1 shows read and render unchanged.
pub const SHOW_VERSION: u32 = 2;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Show {
    pub version: u32,
    pub meta: ShowMeta,
    #[serde(default)]
    pub timebase: Timebase,
    /// Set for endless patterns (autoloops): the timeline repeats every `loop_beats` beats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_beats: Option<f64>,
    /// Detected song structure and why the generator did what it did (UI timeline).
    #[serde(default)]
    pub sections: Vec<Section>,
    /// Cue timelines, one per fixture group, layered in order (later wins).
    pub tracks: Vec<GroupTrack>,
    /// Set when the user edited this show in the timeline editor (the "user source" rule: generation
    /// never overwrites it; see `edit.rs`). None = machine-made (generated / imported / autoloop).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<EditInfo>,
    /// Building blocks the generator used and why (timeline lanes; `blocks/`). Empty for v1 shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<crate::blocks::BlockSpan>,
    /// [blocks2] Per-section motif (Leitmotif) and level (Pianissimo), keyed by time (`blocks2`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<crate::blocks2::SectionMark>,
    /// [schemes] Colour schemes in use and why (timeline / "why" view; `schemes/`). Not read by the renderer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub schemes: Vec<crate::schemes::SchemeSpan>,
    /// [ideas] What Auto picked (blocks per track) and why; `ideas/`. Not read by the renderer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ideas: Option<crate::ideas::IdeasReport>,
    /// [motif] The track's one idea and each section's variation of it; `motif/`. Not read by the renderer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motif: Option<crate::motif::MotifReport>,
    /// [accents] The track's accent markers, which ones got light and why; `accents/`. Not read by the renderer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accents: Option<crate::accents::AccentReport>,
    /// [seeds] The generation parameters as given (`GenParams` JSON, seed and locks included), so
    /// the app can re-open Generate with them. None for imported / hand-made shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<serde_json::Value>,
    /// [codec] Set when the show's times came from another tool's timeline and were moved onto
    /// Summit's (e.g. a SoundSwitch import on an MP3). None = authored in Summit's timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<TimelineShift>,
    // [dropsync] what the show was made against: deck grid, analyser version, drop anchors (`dropsync.rs`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<crate::dropsync::ShowSync>,
    /// [energy] Set on a Low variant (which High show it is the Low of); absent on High shows (`energy/`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub energy: Option<crate::energy::EnergyInfo>,
    /// [colorsets] Set on a themed variant (which set / theme, generated or derived); absent elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<crate::colorsets::ThemeInfo>,
}

/// [codec] How an imported show was moved onto Summit's timeline (`summit_codec::foreign`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct TimelineShift {
    /// "soundswitch", "pioneer".
    pub from: String,
    /// Subtracted from every imported time (ms): the tool's position − Summit's.
    pub shift_ms: f64,
    /// Why ("mp3 untrimmed (LAME/Xing header) + Info frame", "same timeline (Apple decoder)", …).
    pub basis: String,
}

/// Provenance of a user-edited show (mirrors the beat-grid `source = user` rule).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct EditInfo {
    /// Version number of this saved edit (1, 2, 3 …; `shows/<id>.versions/` keeps the older ones).
    pub version: u32,
    /// Version it was edited from (0 = from the machine-made show).
    #[serde(default)]
    pub parent: u32,
    /// Unix seconds of the save.
    #[serde(default)]
    pub edited_at: u64,
    /// What the edit started from: generator name + seed + style of the machine-made show.
    #[serde(default)]
    pub base_generator: String,
    #[serde(default)]
    pub base_seed: u64,
    #[serde(default)]
    pub base_style: String,
    /// Number of edit operations in this version (for the "why" view).
    #[serde(default)]
    pub ops: u32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Timebase {
    #[default]
    Ms,
    Beats,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ShowMeta {
    /// Summit track id (`tracks.id` in summit.db), also the file name `shows/<track_id>.json`.
    pub track_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default)]
    pub duration_ms: f64,
    /// The track's native BPM (deck rate 1.0). 0 = unknown (beat-based times then assume 120).
    pub bpm: f64,
    /// Track time of beat 0 (a downbeat), ms.
    #[serde(default)]
    pub beat_offset_ms: f64,
    #[serde(default = "default_beats_per_bar")]
    pub beats_per_bar: u32,
    /// Style preset name ("club"; older shows may hold retired names, which generate as club).
    #[serde(default)]
    pub style: String,
    /// Who made it: "summit-autoscript", "placeholder", "soundswitch-import", "autoloop", "manual".
    pub generator: String,
    #[serde(default)]
    pub generator_version: String,
    #[serde(default)]
    pub seed: u64,
    /// Unix seconds when generated.
    #[serde(default)]
    pub created: u64,
    /// The venue the show was written for (group names refer to it). None = generic groups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub venue: Option<String>,
    /// Free-form notes for the "why" view (generator warnings, import gaps).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

fn default_beats_per_bar() -> u32 {
    4
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Section {
    pub start: f64,
    pub end: f64,
    pub kind: SectionKind,
    #[serde(default)]
    pub label: String,
    /// 0..1, relative energy the generator saw.
    #[serde(default)]
    pub energy: f32,
    /// Human-readable reason ("bass drops out for 16 bars → break: slow colour wash").
    #[serde(default)]
    pub why: String,
}

/// Section labels: shared with summit_analysis (auto cues, `segments.kind`), same serde names.
pub use summit_analysis::sections::SectionKind;

/// One fixture group's cue list.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GroupTrack {
    /// A venue group name (`Venue::groups`, e.g. "wedges", "bars"), "all", or "fixture:<id>" for a
    /// single fixture (used by the SoundSwitch importer).
    pub group: String,
    /// Sorted by `start` (the loader sorts if not).
    pub cues: Vec<Cue>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    /// Base colour. With an effect that has its own colours, the effect's colours win.
    #[serde(default)]
    pub color: Color,
    /// If set, the colour fades linearly from `color` to `color_to` across the cue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_to: Option<Color>,
    /// 0..1.
    #[serde(default = "one")]
    pub intensity: f32,
    /// If set, intensity ramps linearly from `intensity` to `intensity_to` across the cue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intensity_to: Option<f32>,
    /// Intensity envelope: ramps up from 0 over the first `fade_in` and down to 0 over the last
    /// `fade_out` (show timebase units).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_in: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_out: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strobe: Option<Strobe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<Effect>,
    /// Lighting vocabulary layer (Slow Accretion gates by it; untagged cues are inferred from
    /// their content, `blocks::infer_layer`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<crate::blocks::Layer>,
}

impl Default for Cue {
    fn default() -> Self {
        Cue { start: 0.0, end: 0.0, color: Color::BLACK, color_to: None, intensity: 1.0, intensity_to: None, fade_in: 0.0, fade_out: 0.0, strobe: None, effect: None, layer: None }
    }
}

fn one() -> f32 {
    1.0
}
fn is_zero(x: &f64) -> bool {
    *x == 0.0
}
fn is_zero_u8(x: &u8) -> bool {
    *x == 0
}

/// Fixture colour, 0..255 per emitter. Fixtures without an emitter ignore it (no colour mixing
/// emulation: RGB-only fixtures show r,g,b; white/amber/uv are dropped).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub w: u8,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub a: u8,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub uv: u8,
}

impl Color {
    pub const BLACK: Color = Color::rgb(0, 0, 0);
    pub const WHITE: Color = Color::rgb(255, 255, 255);
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, w: 0, a: 0, uv: 0 }
    }
    pub fn to_f(self) -> [f32; 6] {
        [self.r as f32, self.g as f32, self.b as f32, self.w as f32, self.a as f32, self.uv as f32]
    }
}

/// Software strobe: gates the cue's intensity on/off. Either a fixed rate or beat-synced.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Strobe {
    /// Flashes per second (used when `every_beats` is 0).
    #[serde(default)]
    pub hz: f32,
    /// One flash every n beats (0.25 = sixteenths). Takes precedence over `hz`.
    #[serde(default)]
    pub every_beats: f32,
    /// Fraction of each period that is on.
    #[serde(default = "half")]
    pub duty: f32,
}

fn half() -> f32 {
    0.5
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    Forward,
    Backward,
    PingPong,
    Random,
}

/// Beat-relative patterns over the fixtures of the cue's group (fixture order = group order).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Effect {
    /// Step through `colors`, one step every `step_beats`; fixture i is offset by `spread · i` steps.
    /// `fade` 0 = hard cuts, 1 = crossfade over the whole step.
    Chase {
        colors: Vec<Color>,
        step_beats: f32,
        #[serde(default = "one")]
        spread: f32,
        #[serde(default)]
        direction: Direction,
        #[serde(default)]
        fade: f32,
    },
    /// A light running along the group: one fixture lit per step (others at `floor`).
    Run {
        step_beats: f32,
        #[serde(default)]
        direction: Direction,
        /// Steps the light trails behind it (0 = sharp).
        #[serde(default)]
        tail: f32,
        #[serde(default)]
        floor: f32,
    },
    /// Intensity pulse: jumps to full every `every_beats`, decays to `min` over `decay` of the period.
    /// `spread` offsets fixture i by `spread · i` periods.
    Pulse {
        every_beats: f32,
        #[serde(default = "half")]
        decay: f32,
        #[serde(default)]
        min: f32,
        #[serde(default)]
        spread: f32,
    },
    /// Hue rotation, a full cycle every `cycle_beats`; fixture i offset by `spread · i` of a cycle.
    Rainbow {
        cycle_beats: f32,
        #[serde(default)]
        spread: f32,
    },
    /// Alternate fixtures (even/odd) between `colors[0]` and `colors[1]` every `every_beats`.
    Alternate { colors: Vec<Color>, every_beats: f32 },
    /// Random fixtures flash each `every_beats`, `density` 0..1 of the group (deterministic).
    Sparkle {
        every_beats: f32,
        #[serde(default = "half")]
        density: f32,
    },
    /// High-suspense ramp across the cue into a drop (`build.rs`): accelerating chase, swell or
    /// tension, desaturation to white, ramping strobe, faster movement, black / held last beat.
    /// JSON: `{"type":"build","strobe":0.8,"movement":0.6,"release":"blackout_hit",…}`.
    Build(crate::build::BuildParams),
    // ---- blocks 11–20 (`blocks/`) ----
    /// Slow Sheet: a soft band drifting across the group (`blocks::WaveParams`).
    Wave(crate::blocks::WaveParams),
    /// Unfurl: fixtures switch on one by one across the cue (a mask over the look underneath).
    Reveal(crate::blocks::RevealParams),
    /// Compression / Single Source: the lit width closes in (a mask over the look underneath).
    Aperture(crate::blocks::ApertureParams),
    /// Zoetrope Accents: a flash per listed beat, black (or `floor`) between.
    Hits(crate::blocks::HitsParams),
    /// Note Lights: each melodic onset lights the fixture its pitch maps to.
    Notes(crate::blocks::NotesParams),
    /// Freeze Frame: the tracks underneath hold their look at `at` (or cut / single light).
    Freeze(crate::blocks::FreezeParams),
    /// Earned Colour palette rule: everything underneath becomes white at a colour temperature
    /// (warm hues warmer, cool hues cooler), rendered per fixture (real W/A where it exists).
    Whites(crate::blocks::WhitesParams),
    // [pixels] per-cell pattern on pixel bars (`pixels/`): `{"type":"pixel","pattern":"waterfall",…}`
    Pixel(Box<crate::pixels::PixelFx>),
    // [spatial] a spatial family across the group (`spatial/`): `{"type":"sweep","family":"pairs_in",…}`
    Sweep(crate::spatial::SweepFx),
    // ---- [blocks2] batch 2 (`blocks2/`) ----
    /// Data Scroll: onsets as bits shifting across the group (`blocks2::ScrollParams`).
    Scroll(crate::blocks2::ScrollParams),
    /// Physics Body: a baked path drives a `wave` band's centre (`blocks2::PathParams`).
    Path(crate::blocks2::PathParams),
    /// Timbre Light: sampled curves → intensity / grain / temperature, a mask over what's underneath.
    Envelope(crate::blocks2::EnvelopeParams),
    /// Ganzfeld Drift: `color` → `color_to` interpolated in OKLab (perceptually even).
    Drift(crate::blocks2::DriftParams),
    // [motif] the track's one idea, in the variation a section plays (`motif/`)
    Motif(crate::motif::MotifFx),
    // [accents] a short overlay on an accent marker, mixed into the look underneath (`accents/`)
    Accent(crate::accents::AccentFx),
    // [motion] one view of a motion on the rig's canvas (`motion/`): `{"type":"motion","shape":"ping_pong",…}`
    Motion(crate::motion::MotionFx),
}

impl Effect {
    /// Mask effects scale / recolour the look underneath instead of replacing it (blocks).
    pub fn is_mask(&self) -> bool {
        matches!(self, Effect::Reveal(_) | Effect::Aperture(_) | Effect::Whites(_) | Effect::Envelope(_))
    }
}

// ------------------------------------------------------------------ IO

static SAVES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Goes up whenever a saved show was written or removed in this process (cheap: the Pro DJ Link source reads it
/// every frame to pick up a show made after a player's track was matched).
pub fn saves() -> u64 {
    SAVES.load(std::sync::atomic::Ordering::Relaxed)
}

/// A show file changed other than through `Show::save` (removed, or put back by the app).
pub fn note_saved() {
    SAVES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

impl Show {
    pub fn new(meta: ShowMeta) -> Show {
        Show { version: SHOW_VERSION, meta, timebase: Timebase::Ms, loop_beats: None, sections: vec![], tracks: vec![], edit: None, blocks: vec![], marks: vec![], schemes: vec![], ideas: None, motif: None, accents: None, params: None, timeline: None, sync: None, energy: None, theme: None }
    }

    pub fn from_json(s: &str) -> Result<Show, String> {
        let mut show: Show = serde_json::from_str(s).map_err(|e| format!("show JSON: {e}"))?;
        if show.version > SHOW_VERSION {
            return Err(format!("show version {} is newer than this build ({SHOW_VERSION})", show.version));
        }
        // [codec] SoundSwitch imports saved before the timeline fix are in SoundSwitch's timeline:
        // move them onto Summit's once (marked in `timeline`, so never twice). Reads only headers.
        crate::soundswitch::ssfile::align_to_summit(&mut show);
        Ok(show)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("show serialises")
    }

    /// True when the user edited this show (generation must not replace it).
    pub fn is_user_edited(&self) -> bool {
        self.edit.is_some()
    }

    /// Track time (ms) → show timebase value (inverse of `to_ms`).
    pub fn from_ms(&self, ms: f64) -> f64 {
        match self.timebase {
            Timebase::Ms => ms,
            Timebase::Beats => (ms - self.meta.beat_offset_ms) / self.ms_per_beat(),
        }
    }

    /// `~/summit/data/lighting/shows/<track_id>.json`.
    pub fn path_for(track_id: &str) -> std::path::PathBuf {
        crate::data_dir().join("shows").join(format!("{}.json", sanitize(track_id)))
    }

    pub fn load(track_id: &str) -> Result<Show, String> {
        let p = Show::path_for(track_id);
        let s = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        Show::from_json(&s)
    }

    /// [codec] Move every time in the show by `-ms` (Ms timebase: cue/section/mark/block times; Beats
    /// timebase: the grid phase). Times are kept ≥ 0.
    pub fn shift_earlier(&mut self, ms: f64) {
        if ms == 0.0 {
            return;
        }
        match self.timebase {
            Timebase::Beats => self.meta.beat_offset_ms -= ms,
            Timebase::Ms => {
                let sh = |t: &mut f64| *t = (*t - ms).max(0.0);
                for tr in &mut self.tracks {
                    for c in &mut tr.cues {
                        sh(&mut c.start);
                        sh(&mut c.end);
                    }
                    // a cue that lay wholly before the new 0 is gone
                    tr.cues.retain(|c| c.end > c.start);
                }
                for sct in &mut self.sections {
                    sh(&mut sct.start);
                    sh(&mut sct.end);
                }
                for m in &mut self.marks {
                    sh(&mut m.start);
                    sh(&mut m.end);
                }
                for b in &mut self.blocks {
                    sh(&mut b.start);
                    sh(&mut b.end);
                }
            }
        }
    }

    /// Atomic write (tmp + rename) to `path_for(meta.track_id)`.
    pub fn save(&self) -> Result<std::path::PathBuf, String> {
        let p = Show::path_for(&self.meta.track_id);
        crate::write_atomic(&p, self.to_json().as_bytes())?;
        note_saved();
        Ok(p)
    }

    /// Nothing in it, and nobody made it so: a track with it plays the automatic look, not dark.
    pub fn is_blank(&self) -> bool {
        self.tracks.iter().all(|t| t.cues.is_empty()) && !self.is_user_edited()
    }

    /// Milliseconds per beat of the track grid (120 BPM when unknown).
    pub fn ms_per_beat(&self) -> f64 {
        ms_per_beat(self.meta.bpm)
    }

    /// Show-timebase value → track ms.
    pub fn to_ms(&self, t: f64) -> f64 {
        match self.timebase {
            Timebase::Ms => t,
            Timebase::Beats => self.meta.beat_offset_ms + t * self.ms_per_beat(),
        }
    }

    /// Show-timebase duration → ms.
    pub fn dur_ms(&self, d: f64) -> f64 {
        match self.timebase {
            Timebase::Ms => d,
            Timebase::Beats => d * self.ms_per_beat(),
        }
    }
}

pub fn ms_per_beat(bpm: f64) -> f64 {
    if bpm > 0.0 && bpm.is_finite() {
        60000.0 / bpm
    } else {
        500.0
    }
}

pub(crate) fn sanitize(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

// ------------------------------------------------------------------ evaluation

/// What one fixture shows at one instant: colour (0..255 floats: r,g,b,w,a,uv) and intensity 0..1
/// (strobe and envelope already applied).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub color: [f32; 6],
    pub intensity: f32,
}

impl Look {
    pub const DARK: Look = Look { color: [0.0; 6], intensity: 0.0 };
}

/// A cue with all times resolved to track ms (internal).
#[derive(Clone, Debug)]
pub(crate) struct CCue {
    pub start: f64,
    pub end: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    pub cue: Cue,
    /// ms per beat of the show grid (Build progress / beats left).
    pub mpb: f64,
    /// Track ms of grid beat 0 (event effects: `hits`, `notes`).
    pub bo: f64,
}

/// A show prepared for playback: times in ms, cues sorted, ready for binary search.
#[derive(Clone, Debug)]
pub struct CompiledShow {
    pub show: Show,
    pub(crate) tracks: Vec<(String, Vec<CCue>)>,
    pub(crate) ms_per_beat: f64,
    pub(crate) beat_offset_ms: f64,
    pub(crate) loop_ms: Option<f64>,
}

impl CompiledShow {
    pub fn new(show: Show) -> CompiledShow {
        let mut tracks = Vec::with_capacity(show.tracks.len());
        let mpb0 = show.ms_per_beat();
        for gt in &show.tracks {
            let mut cues: Vec<CCue> = gt
                .cues
                .iter()
                .filter(|c| c.end > c.start)
                .map(|c| CCue {
                    start: show.to_ms(c.start),
                    end: show.to_ms(c.end),
                    fade_in: show.dur_ms(c.fade_in),
                    fade_out: show.dur_ms(c.fade_out),
                    cue: c.clone(),
                    mpb: mpb0,
                    bo: show.meta.beat_offset_ms,
                })
                .collect();
            cues.sort_by(|a, b| a.start.total_cmp(&b.start));
            tracks.push((gt.group.clone(), cues));
        }
        let mpb = show.ms_per_beat();
        let loop_ms = show.loop_beats.filter(|b| *b > 0.0).map(|b| b * mpb);
        CompiledShow { ms_per_beat: mpb, beat_offset_ms: show.meta.beat_offset_ms, loop_ms, tracks, show }
    }

    /// Wrap a track time into the loop for autoloops (identity otherwise).
    pub(crate) fn local_ms(&self, t_ms: f64) -> f64 {
        match self.loop_ms {
            Some(l) => {
                let x = (t_ms - self.beat_offset_ms).rem_euclid(l);
                self.beat_offset_ms + x
            }
            None => t_ms,
        }
    }

    /// Index of the active cue on track `ti` at `t_ms` (already loop-wrapped), if any.
    pub(crate) fn active(&self, ti: usize, t_ms: f64) -> Option<&CCue> {
        let cues = &self.tracks[ti].1;
        // last cue with start <= t
        let n = cues.partition_point(|c| c.start <= t_ms);
        // latest-starting active cue wins; overlaps are rare, so scan back a little
        let mut i = n;
        let mut scanned = 0;
        while i > 0 && scanned < 8 {
            i -= 1;
            scanned += 1;
            if t_ms < cues[i].end {
                return Some(&cues[i]);
            }
        }
        None
    }

    /// Evaluate the active cue for fixture `idx` of `n` in its group at track time `t_ms`.
    /// `beat` is the beat position on the track grid (for effects and synced strobes).
    #[allow(dead_code)]
    pub(crate) fn eval_cue(&self, c: &CCue, t_ms: f64, beat: f64, idx: usize, n: usize) -> Look {
        eval_cue(c, t_ms, beat, idx, n)
    }

    /// Track-grid beat at a track time.
    pub fn beat_at(&self, t_ms: f64) -> f64 {
        (t_ms - self.beat_offset_ms) / self.ms_per_beat
    }
}

fn lerp(a: f32, b: f32, x: f32) -> f32 {
    a + (b - a) * x
}

fn lerp_color(a: [f32; 6], b: [f32; 6], x: f32) -> [f32; 6] {
    let mut o = [0.0; 6];
    for i in 0..6 {
        o[i] = lerp(a[i], b[i], x);
    }
    o
}

/// Deterministic hash → 0..1.
fn hash01(a: u64, b: u64) -> f32 {
    let mut x = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

fn hsv(h: f32) -> [f32; 6] {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor();
    let f = h - i;
    let (r, g, b) = match i as i32 {
        0 => (1.0, f, 0.0),
        1 => (1.0 - f, 1.0, 0.0),
        2 => (0.0, 1.0, f),
        3 => (0.0, 1.0 - f, 1.0),
        4 => (f, 0.0, 1.0),
        _ => (1.0, 0.0, 1.0 - f),
    };
    [r * 255.0, g * 255.0, b * 255.0, 0.0, 0.0, 0.0]
}

fn step_index(direction: Direction, step: i64, k: usize, salt: u64) -> usize {
    if k == 0 {
        return 0;
    }
    let k = k as i64;
    match direction {
        Direction::Forward => step.rem_euclid(k) as usize,
        Direction::Backward => (-step).rem_euclid(k) as usize,
        Direction::PingPong => {
            if k == 1 {
                return 0;
            }
            let p = 2 * (k - 1);
            let s = step.rem_euclid(p);
            (if s < k { s } else { p - s }) as usize
        }
        Direction::Random => (hash01(step as u64, salt) * k as f32) as usize % k as usize,
    }
}

#[allow(dead_code)] // the v1 path, kept as the parity reference (blocks tests)
pub(crate) fn eval_cue(c: &CCue, t_ms: f64, beat: f64, idx: usize, n: usize) -> Look {
    eval_cue_masked(c, t_ms, beat, idx, n, crate::blocks::LayerMask::ALL)
}

/// `eval_cue` under a Slow Accretion layer budget (`LayerMask::ALL` = unchanged): without
/// `movement` patterns hold still, without `pulse` pulses hold their mean, without `strobe`
/// software strobes don't gate. (Colour and skipped accents are handled per track, `blocks::eval`.)
pub(crate) fn eval_cue_masked(c: &CCue, t_ms: f64, beat: f64, idx: usize, n: usize, mask: crate::blocks::LayerMask) -> Look {
    let cue = &c.cue;
    let gated = !mask.is_all();
    // without the movement layer, patterns that travel hold still (at the cue's start)
    let mv_beat = if gated && !mask.allows(crate::blocks::Layer::Movement) { (c.start - c.bo) / c.mpb.max(1e-9) } else { beat };
    let len = (c.end - c.start).max(1e-9);
    let x = ((t_ms - c.start) / len).clamp(0.0, 1.0) as f32;
    let mut color = match cue.color_to {
        Some(to) => lerp_color(cue.color.to_f(), to.to_f(), x),
        None => cue.color.to_f(),
    };
    let mut intensity = match cue.intensity_to {
        Some(to) => lerp(cue.intensity, to, x),
        None => cue.intensity,
    };
    // envelope
    if c.fade_in > 0.0 && t_ms - c.start < c.fade_in {
        intensity *= ((t_ms - c.start) / c.fade_in).clamp(0.0, 1.0) as f32;
    }
    if c.fade_out > 0.0 && c.end - t_ms < c.fade_out {
        intensity *= ((c.end - t_ms) / c.fade_out).clamp(0.0, 1.0) as f32;
    }
    let fi = idx as f32;
    if let Some(e) = &cue.effect {
        match e {
            Effect::Chase { colors, step_beats, spread, direction, fade } => {
                if !colors.is_empty() && *step_beats > 0.0 {
                    let pos = mv_beat as f32 / step_beats + spread * fi;
                    let step = pos.floor();
                    let frac = pos - step;
                    let k = colors.len();
                    let a = colors[step_index(*direction, step as i64, k, 1)].to_f();
                    color = if *fade > 0.0 && frac > 1.0 - fade {
                        let b = colors[step_index(*direction, step as i64 + 1, k, 1)].to_f();
                        lerp_color(a, b, (frac - (1.0 - fade)) / fade)
                    } else {
                        a
                    };
                }
            }
            Effect::Run { step_beats, direction, tail, floor } => {
                if *step_beats > 0.0 && n > 0 {
                    let step = (mv_beat as f32 / step_beats).floor() as i64;
                    let lit = step_index(*direction, step, n, 2);
                    let frac = mv_beat as f32 / step_beats - step as f32;
                    let level = if lit == idx {
                        1.0
                    } else if *tail > 0.0 {
                        // distance behind the light, in steps
                        let mut best = f32::MAX;
                        for back in 1..=n {
                            if step_index(*direction, step - back as i64, n, 2) == idx {
                                best = back as f32 - 1.0 + frac;
                                break;
                            }
                        }
                        (1.0 - best / tail).max(0.0)
                    } else {
                        0.0
                    };
                    intensity *= floor + (1.0 - floor) * level;
                }
            }
            Effect::Pulse { every_beats, decay, min, spread } => {
                if gated && !mask.allows(crate::blocks::Layer::Pulse) {
                    intensity *= min + (1.0 - min) * 0.5 * decay.clamp(0.0, 1.0);
                } else if *every_beats > 0.0 {
                    let ph = (beat as f32 / every_beats - spread * fi).rem_euclid(1.0);
                    let d = decay.max(1e-3);
                    let level = if ph < d { 1.0 - ph / d } else { 0.0 };
                    intensity *= min + (1.0 - min) * level;
                }
            }
            Effect::Rainbow { cycle_beats, spread } => {
                if *cycle_beats > 0.0 {
                    color = hsv(mv_beat as f32 / cycle_beats + spread * fi);
                }
            }
            Effect::Alternate { colors, every_beats } => {
                if colors.len() >= 2 && *every_beats > 0.0 {
                    let step = (mv_beat as f32 / every_beats).floor() as i64;
                    let which = ((step + idx as i64) & 1) as usize;
                    color = colors[which].to_f();
                }
            }
            Effect::Build(bp) => {
                let base = Look { color, intensity };
                let l = match crate::build::cue_phase(bp, c.start, c.end, t_ms, c.mpb) {
                    crate::build::CuePhase::Build { p, beats_left } => crate::build::build_frame(bp, p, beats_left, beat, idx, n, base),
                    crate::build::CuePhase::Hit(x) => crate::build::hit_look(bp, x, base),
                };
                color = l.color;
                intensity = l.intensity;
            }
            Effect::Sparkle { every_beats, density } => {
                if gated && !mask.allows(crate::blocks::Layer::Pulse) {
                    intensity *= density.clamp(0.0, 1.0);
                } else if *every_beats > 0.0 {
                    let step = (beat as f32 / every_beats).floor() as i64;
                    let on = hash01(step as u64, idx as u64 + 17) < *density;
                    if !on {
                        intensity = 0.0;
                    }
                }
            }
            Effect::Wave(w) => intensity *= crate::blocks::wave_level(w, mv_beat, idx, n),
            Effect::Reveal(r) => intensity *= crate::blocks::reveal_level(r, x, idx, n),
            Effect::Aperture(a) => {
                let left = (c.end - t_ms) / c.mpb.max(1e-9);
                let (m, g) = crate::blocks::aperture_level(a, x, left, idx, n);
                intensity = (intensity * m * g).min(1.0);
            }
            Effect::Hits(h) => {
                let gb = (t_ms - c.bo) / c.mpb.max(1e-9);
                intensity *= crate::blocks::hits_level(h, gb);
            }
            Effect::Notes(nt) => {
                let gb = (t_ms - c.bo) / c.mpb.max(1e-9);
                let (l, col) = if gated && !mask.allows(crate::blocks::Layer::Pulse) { (0.3, None) } else { crate::blocks::notes_level(nt, gb, idx, n) };
                intensity *= l;
                if let Some(col) = col {
                    color = col;
                }
            }
            // evaluated per track in `blocks::eval` (they need the looks underneath)
            Effect::Freeze(_) | Effect::Whites(_) => {}
            // [pixels] fixture level: the pattern's column mean (the renderer's `pixels::RenderPx`
            // renders the cells of pixel fixtures on top, from the raw base look)
            Effect::Pixel(px) => {
                let l = crate::pixels::fallback(px, ((t_ms - c.start) / c.mpb.max(1e-9)) as f32, ((c.end - c.start) / c.mpb.max(1e-9)) as f32, beat, idx, n, Look { color, intensity });
                color = l.color;
                intensity = l.intensity;
            }
            // [spatial] stepped on the cue's own beats (cues start on the grid), held when movement is masked
            Effect::Sweep(sw) => {
                let mpb = c.mpb.max(1e-9);
                let cb = mv_beat - (c.start - c.bo) / mpb;
                let (col, l) = crate::spatial::sweep_look(sw, cb, (c.end - c.start) / mpb, idx, n, color);
                color = col;
                intensity *= l;
            }
            // [blocks2] scroll / path run on the grid beat (events), drift recolours; envelope is a mask
            Effect::Scroll(sp) => intensity *= crate::blocks2::scroll_level(sp, (t_ms - c.bo) / c.mpb.max(1e-9), idx, n),
            Effect::Path(pp) => intensity *= crate::blocks2::path_level(pp, (t_ms - c.bo) / c.mpb.max(1e-9), idx, n),
            Effect::Drift(dp) => color = crate::blocks2::drift_color(dp, cue, x),
            Effect::Envelope(_) => {}
            // [accents] evaluated per track in `blocks::eval` (it mixes into the look underneath)
            Effect::Accent(_) => {}
            // [motion] by the fixture's place in its group (the renderer's pixel pass draws the cells
            // of pixel bars, and uses the venue's plan positions: `pixels::RenderPx`)
            Effect::Motion(m) => {
                if !crate::pixels::is_raw() {
                    let (col, l) = crate::motion::look(m, mv_beat, crate::motion::index_x(idx, n), None, color);
                    color = col;
                    intensity *= l;
                }
            }
            Effect::Motif(fx) => {
                let (col, l) = if gated && !mask.allows(crate::blocks::Layer::Pulse) && fx.family == crate::motif::Family::Pulse {
                    let (c0, _) = crate::motif::motif_look(fx, mv_beat, idx, n, color);
                    (c0, fx.floor + (1.0 - fx.floor) * 0.3)
                } else {
                    crate::motif::motif_look(fx, mv_beat, idx, n, color)
                };
                color = col;
                intensity *= l;
            }
        }
    }
    if let Some(s) = cue.strobe.as_ref().filter(|_| !gated || mask.allows(crate::blocks::Layer::Strobe)) {
        let duty = s.duty.clamp(0.01, 0.99);
        let ph = if s.every_beats > 0.0 {
            Some((beat as f32 / s.every_beats).rem_euclid(1.0))
        } else if s.hz > 0.0 {
            Some(((t_ms - c.start) as f32 / 1000.0 * s.hz).rem_euclid(1.0))
        } else {
            None
        };
        if let Some(ph) = ph {
            if ph >= duty {
                intensity = 0.0;
            }
        }
    }
    Look { color, intensity: intensity.clamp(0.0, 1.0) }
}
