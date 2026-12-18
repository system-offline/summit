//! summit_director: turns a track's music analysis, its light show and the venue into an edit
//! decision list (EDL): which camera, where, moving how, cut when, and why.
//!
//! Creative rules: `perform/video/DIRECTION.md`. The EDL format (the contract with the renderer):
//! `perform/video/EDL.md`. Deterministic: same inputs + style + seed = the same bytes.
//!
//! ```text
//! Analysis (beats, bars, sections, energy) ─┐
//! Show + Venue ─ LightField (who is lit when)├─ engine::direct ─ Edl ─ renderer (Swift/Metal)
//! Venue ─ Stage (where the light is)        ─┘
//! ```

pub mod edl;
pub mod engine;
pub mod highlight;
pub mod music;
pub mod shots;
pub mod stage;
pub mod style;

pub use edl::{Camera, Edl, Shot, EDL_VERSION};
pub use engine::{direct, direct_show, Cut, Options};
pub use music::Timeline;
pub use stage::{LightField, Stage};
pub use style::{Style, STYLES};

/// 3-vectors in venue space: metres, x right (seen from the audience), y up, z towards the audience.
pub type V3 = [f64; 3];

pub(crate) mod v {
    use super::V3;
    pub fn add(a: V3, b: V3) -> V3 {
        [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
    }
    pub fn sub(a: V3, b: V3) -> V3 {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }
    pub fn mul(a: V3, s: f64) -> V3 {
        [a[0] * s, a[1] * s, a[2] * s]
    }
    pub fn dot(a: V3, b: V3) -> f64 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }
    pub fn cross(a: V3, b: V3) -> V3 {
        [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    }
    pub fn len(a: V3) -> f64 {
        dot(a, a).sqrt()
    }
    pub fn norm(a: V3) -> V3 {
        let l = len(a);
        if l < 1e-12 {
            [0.0, 0.0, 1.0]
        } else {
            mul(a, 1.0 / l)
        }
    }
    pub fn lerp(a: V3, b: V3, s: f64) -> V3 {
        add(a, mul(sub(b, a), s))
    }
}

/// SplitMix64: the director's only source of variation (seeded; no clocks, no thread ids).
#[derive(Clone, Debug)]
pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1).
    pub fn f(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.f()
    }
}

/// FNV-1a (stable across runs and platforms, unlike `DefaultHasher`).
pub fn hash_str(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Round to 3 decimals (mm, ms/1000): EDLs stay readable and byte-stable.
pub(crate) fn r3(x: f64) -> f64 {
    let y = (x * 1000.0).round() / 1000.0;
    if y == 0.0 {
        0.0
    } else {
        y
    }
}
pub(crate) fn r3v(a: V3) -> V3 {
    [r3(a[0]), r3(a[1]), r3(a[2])]
}
