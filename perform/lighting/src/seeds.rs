//! [seeds] One variation seed, one independent stream per subsystem, and locks.
//!
//! `GenParams.seed` is the show's *variation*. Every subsystem draws from its own stream,
//! `stream(p, SALT)`, so changing one setting (Strobe, Boldness …) never reshuffles another
//! subsystem's choices: same seed + same music + one setting changed = only that setting's effect
//! differs. "New variation" in the app rolls the seed; "Generate" on a track keeps its seed.
//!
//! Locks (`GenParams.locks`) keep a part across a new variation:
//! - `motif`: the motif id to keep ("run/centre_out", or a registered spatial family's id);
//! - `schemes`: the scheme id per section to keep (the show's `schemes`, one per section);
//! - `seed`: the app keeps this track's seed in batch regeneration (the engine only stores it).
//!
//! Salts for the other lighting agents' subsystems are here too (`SPATIAL`, `ACCENTS`): use
//! `stream(p, SPATIAL)` instead of `p.seed` so their choices are independent as well.

use serde::{Deserialize, Serialize};

use crate::generate::GenParams;

/// Section looks / classic pools (`generate.rs`).
pub const LOOKS: u64 = 0x100C_5EED;
/// Classic palette family pick (`generate.rs`).
pub const PALETTE: u64 = 0xC0105;
/// The motif (`motif/`).
pub const MOTIF: u64 = 0x4D07_1F00;
/// Auto ideas (`ideas/`).
pub const IDEAS: u64 = 0x1DEA_5000;
/// Colour schemes (`schemes/plan.rs`).
pub const SCHEMES: u64 = 0x5C4E_3E00;
/// Pixel patterns (`pixels/gen.rs`).
pub const PIXELS: u64 = 0x9E15_0000;
/// [spatial] spatial families (`spatial/`): for the spatial agent.
pub const SPATIAL: u64 = 0x59A7_1A10;
/// [accentlight] accent markers → light (for the accents agent).
pub const ACCENTS: u64 = 0xACCE_4700;

/// [motion] the motion kit and which phrases move (`motion/gen.rs`).
pub const MOTION: u64 = 0x3071_0200;

/// The variation seed's stream for one subsystem.
pub fn stream(p: &GenParams, salt: u64) -> u64 {
    mix(p.seed, salt)
}

/// splitmix64 of (seed, salt).
pub fn mix(seed: u64, salt: u64) -> u64 {
    let mut z = seed ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Parts of a show kept across a new variation (see the module doc).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Locks {
    /// The app keeps this track's seed in batch regeneration.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub seed: bool,
    /// Motif id to keep ("pulse/centre_out").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub motif: Option<String>,
    /// Scheme id per section to keep (used when the section count matches).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub schemes: Vec<String>,
}
