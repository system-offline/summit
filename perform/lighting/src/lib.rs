//! perform_lighting: Summit's lighting subsystem (Mac only; linked into perform/ffi behind the
//! `lighting` feature, never into perform_jni). See perform/LIGHTING.md.
//!
//! Zero cost when off: everything lives in a [`LightingSystem`] that the host keeps in an
//! `Option` and drops on disable (render thread joined, sockets/ports closed, shows freed).

pub mod show;

pub use show::{Color, CompiledShow, Cue, Direction, Effect, GroupTrack, Look, Section, SectionKind, Show, ShowMeta, Strobe, Timebase, SHOW_VERSION};

use std::path::PathBuf;

/// `~/summit/data/lighting` (override with `SUMMIT_LIGHTING_DIR`, used by tests).
pub fn data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("SUMMIT_LIGHTING_DIR") {
        return PathBuf::from(d);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join("summit").join("data").join("lighting")
}

/// Write via a temp file + rename so readers never see half a file.
pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

pub mod analysis;
pub mod generate;
pub mod soundswitch;
pub mod venue;

pub use venue::{Channel, ChannelKind, Fixture, Group, Venue};
pub mod autoloop;
pub mod jobs;
pub mod output;
pub mod render;
pub mod system;
pub mod live;
pub mod scene;
pub mod edit;
pub mod profiles;
pub mod control;
pub mod build;
pub mod blocks; // lighting building blocks 11–20 (LIGHTING_BLOCKS.md)
pub mod blocks2; // [blocks2] building blocks batch 2 (LIGHTING_BLOCKS_2.md)
pub mod schemes; // [schemes] colour schemes + scheme × effect affinity (LIGHTING_SCHEMES.md)
pub mod seeds; // [seeds] variation seed: one stream per subsystem, locks
pub mod motif; // [motif] one idea per track, sections as its variations
pub mod ideas; // [ideas] auto building blocks (LIGHTING_SCHEMES.md › Ideas)
pub mod pixels; // [pixels] pixel-bar effects (LIGHTING_PIXELS.md)
pub mod spatial; // [spatial] wedge sweeps + pixel families (LIGHTING_SCHEMES.md › Spatial families)
pub mod rows; // [rows] the Generate sheet's Effects rows: one Auto / On / Off per family of light (rows.rs)
pub mod motion; // [motion] motion vocabulary across wedges + bars, the motion measure (LIGHTING_MOTION.md)
pub mod accents; // [accents] accent punctuation: cues on off-beat stabs, shouts, impacts… (LIGHTING_ACCENTS.md)
pub mod buildsync; // [buildfix] section starts on the beat the level steps: builds never run into the next section
pub mod dropsync; // [dropsync] show ↔ audio link: drop anchors, grid provenance, playback warp, sync check
pub mod moments; // [breakdown] the song breakdown's tension and moments in the generated show
pub mod flash; // [flash] the photosensitivity limit at the output (flash.rs)
pub mod energy; // [energy] energy levels: the Low variant of a show, the global level (LIGHTING_ENERGY.md)
pub mod guide; // [guide] the effects guide (guide/effects.json → Help › Effects Guide, LIGHTING_EFFECTS_GUIDE.md)
pub mod colorsets; // [colorsets] colour sets: a global colour theme for the night (LIGHTING_COLORSETS.md)
pub mod strip; // Lighting UI agent: rendered timeline strips (what the lanes draw)

pub mod mix; // [mixlight] lights follow the mix: roles, bass-swap handover, blend, layers (LIGHTING.md › Mix)
pub use mix::{FollowMode, Role, RoleChoice};
pub use render::{DeckInput, DeckLight, DeckMix, MixInput, Renderer, Settings, XfSide, DECKS};
pub use system::{DeckSource, LightingSystem, Status};
pub use live::{FogSettings, LiveCmd, LiveMode, LiveStatus, Override, OverrideKind};
pub use scene::{CueStack, Follow, Scene, SceneLayer, StackStep};
