//! Scenes (named looks) and cue stacks (ordered scenes with GO / back / timing), stored as JSON in
//! `~/summit/data/lighting/scenes.json` and `stacks.json` (atomic writes). The core DB has
//! `scenes` / `cue_stacks` / `cue_stack_steps` tables (perform/core SCHEMA.md); this crate keeps the
//! JSON store until summit_core is linked into the Mac build (`perform_ffi` feature `core`), then the
//! same documents move into those tables unchanged (`Scene` = `scenes.data`, `CueStack` steps = rows).
//!
//! Playback lives in `live.rs` (the render thread never touches disk: the host resolves ids to
//! documents and sends them in a `LiveCmd`).

use serde::{Deserialize, Serialize};

use crate::show::{Color, Cue, Effect, GroupTrack, Look, Show, ShowMeta, Strobe, Timebase};
use crate::venue::Venue;

pub const SCENES_VERSION: u32 = 1;

/// A named look: per group colour / intensity / effect. Static (no effect) or animated (effects run
/// on the live beat clock: the playing deck's grid, or a free-running clock when nothing plays).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Scene {
    /// Stable id ("sc-…"); the UI and controller bindings refer to it.
    pub id: String,
    pub name: String,
    /// Layered in order, later wins (like show group tracks).
    pub layers: Vec<SceneLayer>,
    /// true (default): fixtures no layer covers go dark while the scene is up. false: they keep
    /// showing the track's show underneath (a "bars only" scene).
    #[serde(default = "yes")]
    pub exclusive: bool,
    /// Default fade when fired (ms).
    #[serde(default)]
    pub fade_ms: f32,
    /// UI colour swatch / pad LED colour (defaults to the first layer's colour).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swatch: Option<Color>,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub modified: u64,
}

fn yes() -> bool {
    true
}
fn one() -> f32 {
    1.0
}

/// One group's part of a scene (a show cue without times).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SceneLayer {
    /// Venue group name, "all", or "fixture:<id>".
    pub group: String,
    #[serde(default)]
    pub color: Color,
    #[serde(default = "one")]
    pub intensity: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strobe: Option<Strobe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<Effect>,
}

/// When a cue-stack step moves on by itself (after it was entered).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Follow {
    /// Wait for GO.
    #[default]
    Manual,
    /// GO after this many milliseconds.
    AfterMs { ms: f32 },
    /// GO after this many beats of the live clock.
    AfterBeats { beats: f32 },
    /// GO on the next bar line (4 beats from the grid's downbeat).
    NextBar,
    /// GO on the next 8-bar phrase line (32 beats).
    NextPhrase,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct StackStep {
    /// Scene id.
    pub scene: String,
    /// Crossfade into this step: ms, or beats when `fade_beats` > 0 (takes precedence).
    #[serde(default)]
    pub fade_ms: f32,
    #[serde(default)]
    pub fade_beats: f32,
    #[serde(default)]
    pub follow: Follow,
    /// Optional label shown in the stack list ("verse look").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CueStack {
    pub id: String,
    pub name: String,
    pub steps: Vec<StackStep>,
    /// After the last step, GO wraps to the first.
    #[serde(default, rename = "loop")]
    pub looped: bool,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub modified: u64,
}

impl SceneLayer {
    pub fn to_cue(&self) -> Cue {
        Cue {
            start: -1e12,
            end: 1e12,
            color: self.color,
            color_to: None,
            intensity: self.intensity.clamp(0.0, 1.0),
            intensity_to: None,
            fade_in: 0.0,
            fade_out: 0.0,
            strobe: self.strobe,
            effect: self.effect.clone(),
            layer: None,
        }
    }
}

impl Scene {
    pub fn new(id: &str, name: &str, layers: Vec<SceneLayer>) -> Scene {
        Scene { id: id.into(), name: name.into(), layers, exclusive: true, fade_ms: 0.0, swatch: None, created: 0, modified: 0 }
    }

    /// A one-colour static look on a group.
    pub fn solid(id: &str, name: &str, group: &str, color: Color, intensity: f32) -> Scene {
        Scene::new(id, name, vec![SceneLayer { group: group.into(), color, intensity, strobe: None, effect: None }])
    }

    /// The scene as an endless beat-timebase show (what the renderer evaluates). Group names resolve
    /// against the venue like a track's show.
    pub fn to_show(&self) -> Show {
        let mut s = Show::new(ShowMeta { track_id: format!("scene:{}", self.id), generator: "scene".into(), ..Default::default() });
        s.timebase = Timebase::Beats;
        s.tracks = self.layers.iter().map(|l| GroupTrack { group: l.group.clone(), cues: vec![l.to_cue()] }).collect();
        s
    }

    /// Swatch for pads / the UI: explicit, else the first lit layer's colour.
    pub fn swatch(&self) -> Color {
        self.swatch.or_else(|| self.layers.iter().find(|l| l.intensity > 0.0).map(|l| l.color)).unwrap_or(Color::WHITE)
    }

    /// Record a live look (per-fixture output, venue order) as a static scene: one `fixture:<id>` layer
    /// per lit fixture ("save what's on stage now").
    pub fn record(id: &str, name: &str, venue: &Venue, looks: &[Look]) -> Scene {
        let layers = venue
            .fixtures
            .iter()
            .zip(looks)
            .filter(|(_, l)| l.intensity > 0.004)
            .map(|(f, l)| {
                let c = |x: f32| x.round().clamp(0.0, 255.0) as u8;
                SceneLayer {
                    group: format!("fixture:{}", f.id),
                    color: Color { r: c(l.color[0]), g: c(l.color[1]), b: c(l.color[2]), w: c(l.color[3]), a: c(l.color[4]), uv: c(l.color[5]) },
                    intensity: l.intensity,
                    strobe: None,
                    effect: None,
                }
            })
            .collect();
        Scene::new(id, name, layers)
    }
}

impl StackStep {
    /// Fade length in ms at `bpm` (beats win when set).
    pub fn fade_ms_at(&self, bpm: f64) -> f32 {
        if self.fade_beats > 0.0 {
            (self.fade_beats as f64 * crate::show::ms_per_beat(bpm)) as f32
        } else {
            self.fade_ms.max(0.0)
        }
    }
}

// ------------------------------------------------------------------ storage

#[derive(Serialize, Deserialize, Default)]
struct ScenesFile {
    version: u32,
    #[serde(default)]
    scenes: Vec<Scene>,
}

#[derive(Serialize, Deserialize, Default)]
struct StacksFile {
    version: u32,
    #[serde(default)]
    stacks: Vec<CueStack>,
}

pub fn scenes_path() -> std::path::PathBuf {
    crate::data_dir().join("scenes.json")
}

pub fn stacks_path() -> std::path::PathBuf {
    crate::data_dir().join("stacks.json")
}

fn now_s() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A fresh id with a prefix ("sc", "st"): time + counter, unique within the process.
pub fn new_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    format!("{prefix}-{:x}{:03x}", t, N.fetch_add(1, Ordering::Relaxed) & 0xfff)
}

pub fn load_scenes() -> Result<Vec<Scene>, String> {
    let p = scenes_path();
    match std::fs::read_to_string(&p) {
        Ok(s) => {
            let f: ScenesFile = serde_json::from_str(&s).map_err(|e| format!("{}: {e}", p.display()))?;
            Ok(f.scenes)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

pub fn save_scenes(scenes: &[Scene]) -> Result<(), String> {
    let f = ScenesFile { version: SCENES_VERSION, scenes: scenes.to_vec() };
    crate::write_atomic(&scenes_path(), serde_json::to_string_pretty(&f).unwrap().as_bytes())
}

pub fn load_stacks() -> Result<Vec<CueStack>, String> {
    let p = stacks_path();
    match std::fs::read_to_string(&p) {
        Ok(s) => {
            let f: StacksFile = serde_json::from_str(&s).map_err(|e| format!("{}: {e}", p.display()))?;
            Ok(f.stacks)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

pub fn save_stacks(stacks: &[CueStack]) -> Result<(), String> {
    let f = StacksFile { version: SCENES_VERSION, stacks: stacks.to_vec() };
    crate::write_atomic(&stacks_path(), serde_json::to_string_pretty(&f).unwrap().as_bytes())
}

/// Insert or replace a scene by id (a missing id gets a new one); stamps created/modified. Returns it.
pub fn put_scene(mut scene: Scene) -> Result<Scene, String> {
    let mut all = load_scenes()?;
    if scene.id.trim().is_empty() {
        scene.id = new_id("sc");
    }
    if scene.name.trim().is_empty() {
        return Err("a scene needs a name".into());
    }
    let now = now_s();
    scene.modified = now;
    match all.iter_mut().find(|s| s.id == scene.id) {
        Some(s) => {
            scene.created = s.created;
            *s = scene.clone();
        }
        None => {
            scene.created = now;
            all.push(scene.clone());
        }
    }
    save_scenes(&all)?;
    Ok(scene)
}

pub fn delete_scene(id: &str) -> Result<bool, String> {
    let mut all = load_scenes()?;
    let n = all.len();
    all.retain(|s| s.id != id);
    if all.len() == n {
        return Ok(false);
    }
    save_scenes(&all)?;
    Ok(true)
}

pub fn get_scene(id: &str) -> Result<Scene, String> {
    load_scenes()?.into_iter().find(|s| s.id == id).ok_or_else(|| format!("no scene {id:?}"))
}

pub fn put_stack(mut stack: CueStack) -> Result<CueStack, String> {
    let mut all = load_stacks()?;
    if stack.id.trim().is_empty() {
        stack.id = new_id("st");
    }
    if stack.name.trim().is_empty() {
        return Err("a cue stack needs a name".into());
    }
    let now = now_s();
    stack.modified = now;
    match all.iter_mut().find(|s| s.id == stack.id) {
        Some(s) => {
            stack.created = s.created;
            *s = stack.clone();
        }
        None => {
            stack.created = now;
            all.push(stack.clone());
        }
    }
    save_stacks(&all)?;
    Ok(stack)
}

pub fn delete_stack(id: &str) -> Result<bool, String> {
    let mut all = load_stacks()?;
    let n = all.len();
    all.retain(|s| s.id != id);
    if all.len() == n {
        return Ok(false);
    }
    save_stacks(&all)?;
    Ok(true)
}

pub fn get_stack(id: &str) -> Result<CueStack, String> {
    load_stacks()?.into_iter().find(|s| s.id == id).ok_or_else(|| format!("no cue stack {id:?}"))
}

/// The stack's scenes in step order (None = the step's scene was deleted: the step is skipped).
pub fn resolve_stack(stack: &CueStack) -> Result<Vec<Option<Scene>>, String> {
    let all = load_scenes()?;
    Ok(stack.steps.iter().map(|st| all.iter().find(|s| s.id == st.scene).cloned()).collect())
}
