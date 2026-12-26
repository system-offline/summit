//! Curated club colour pool and 1 main + 1 secondary sampler.
//!
//! Aesthetic target (Dog Blood / Skrillex / Justice): one deep, saturated main colour +
//! one crisp secondary colour (stark white, warm tungsten, ice cyan, amber gold, crimson, …)
//! against pitch black. Muddy combinations (orange + green, amber + purple, near-identical
//! hues < 25°) are banned so every sampled pair looks intentional on real LED wedges and bars.

use std::sync::OnceLock;

use super::{hue_deg, Scheme, SchemeKind, Swatch};
use crate::colorsets::ColorTheme;
use crate::show::Color;

const fn c6(r: u8, g: u8, b: u8, w: u8, a: u8, uv: u8) -> Color {
    Color { r, g, b, w, a, uv }
}

const fn c3(r: u8, g: u8, b: u8) -> Color {
    Color::rgb(r, g, b)
}

/// One curated club colour in [`POOL`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoolColor {
    pub id: &'static str,
    pub name: &'static str,
    pub swatch: Swatch,
    /// May lead a show as the dominant main colour.
    pub role_main: bool,
    /// 12-sector hue bucket (`0..=11`) or `12` for white / tungsten architectural neutrals.
    pub hue_bucket: u8,
}

impl PoolColor {
    pub const fn rgb(&self) -> [u8; 3] {
        let t = self.swatch.target;
        [t.r, t.g, t.b]
    }

    pub const fn is_white_or_tungsten(&self) -> bool {
        self.hue_bucket == 12
    }
}

/// A 1 main + 1 secondary club colour pair sampled from [`POOL`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorPair {
    pub main: &'static PoolColor,
    pub secondary: &'static PoolColor,
}

impl ColorPair {
    /// Canonical scheme specification string (`"pair:<main_id>+<sec_id>"`).
    pub fn spec(&self) -> String {
        format!("pair:{}+{}", self.main.id, self.secondary.id)
    }

    /// Human-readable pair title (`"Crimson + Stark White"`).
    pub fn display_name(&self) -> String {
        format!("{} + {}", self.main.name, self.secondary.name)
    }
}

macro_rules! pc {
    ($id:literal, $name:literal, $t:expr, $w:expr, $b:expr, main: $m:expr, bucket: $hb:expr) => {
        PoolColor {
            id: $id,
            name: $name,
            swatch: Swatch { id: $id, name: $name, name_ja: $name, target: $t, wedge: $w, bar: $b },
            role_main: $m,
            hue_bucket: $hb,
        }
    };
}

/// 20 rig-tested club colours: deep saturated mains, crisp secondaries, and architectural whites.
pub const POOL: &[PoolColor] = &[
    // Reds & warm fire
    pc!("crimson", "Crimson", c3(0xE6, 0x19, 0x2E), c6(230, 0, 18, 0, 0, 0), c3(230, 10, 32), main: true, bucket: 0),
    pc!("blood_red", "Blood Red", c3(0xD4, 0x11, 0x1E), c6(255, 0, 0, 0, 0, 0), c3(212, 0, 18), main: true, bucket: 0),
    pc!("scarlet", "Scarlet", c3(0xFF, 0x24, 0x00), c6(255, 0, 0, 0, 80, 0), c3(255, 28, 0), main: true, bucket: 0),
    pc!("ember", "Ember", c3(0xFF, 0x55, 0x00), c6(255, 18, 0, 0, 220, 0), c3(255, 65, 0), main: true, bucket: 1),
    pc!("amber_gold", "Amber Gold", c3(0xF5, 0xA6, 0x23), c6(210, 45, 0, 0, 255, 0), c3(245, 130, 0), main: true, bucket: 1),
    pc!("tungsten", "Tungsten", c3(0xFF, 0xBE, 0x6B), c6(0, 0, 0, 185, 235, 0), c3(255, 165, 78), main: true, bucket: 12),
    // Acid / laser greens & mint
    pc!("acid_green", "Acid Green", c3(0x28, 0xE6, 0x3C), c6(20, 255, 15, 0, 0, 0), c3(35, 235, 50), main: true, bucket: 4),
    pc!("laser_green", "Laser Green", c3(0x00, 0xFF, 0x44), c6(0, 255, 25, 0, 0, 0), c3(0, 255, 45), main: true, bucket: 4),
    pc!("mint", "Electric Mint", c3(0x00, 0xF0, 0xA8), c6(0, 245, 130, 20, 0, 0), c3(0, 235, 155), main: false, bucket: 5),
    // Cyans & deep blues
    pc!("ice_cyan", "Ice Cyan", c3(0xA8, 0xE6, 0xFF), c6(0, 180, 255, 120, 0, 0), c3(130, 220, 255), main: false, bucket: 6),
    pc!("electric_cyan", "Electric Cyan", c3(0x2C, 0xE6, 0xFF), c6(0, 190, 255, 30, 0, 0), c3(25, 215, 255), main: true, bucket: 6),
    pc!("cobalt", "Electric Cobalt", c3(0x24, 0x58, 0xFF), c6(0, 40, 255, 0, 0, 70), c3(28, 76, 255), main: true, bucket: 7),
    pc!("deep_blue", "Deep Blue", c3(0x0A, 0x24, 0xFF), c6(0, 10, 255, 0, 0, 90), c3(8, 26, 255), main: true, bucket: 8),
    pc!("indigo", "Indigo", c3(0x3A, 0x0D, 0xFF), c6(35, 0, 255, 0, 0, 200), c3(48, 10, 255), main: true, bucket: 8),
    // Violets & magenta
    pc!("uv_violet", "UV Violet", c3(0x8C, 0x3D, 0xFF), c6(70, 0, 210, 0, 0, 255), c3(120, 35, 255), main: true, bucket: 9),
    pc!("amethyst", "Amethyst", c3(0xB0, 0x26, 0xFF), c6(125, 0, 255, 0, 0, 180), c3(160, 25, 255), main: true, bucket: 9),
    pc!("magenta", "Magenta", c3(0xFF, 0x14, 0xA8), c6(255, 0, 160, 0, 0, 70), c3(255, 16, 168), main: true, bucket: 10),
    pc!("hot_pink", "Hot Pink", c3(0xFF, 0x1E, 0x6E), c6(255, 0, 85, 0, 0, 0), c3(255, 20, 95), main: false, bucket: 11),
    // Crisp architectural whites
    pc!("stark_white", "Stark White", c3(0xFF, 0xFF, 0xFF), c6(255, 255, 255, 255, 0, 0), c3(255, 255, 255), main: false, bucket: 12),
    pc!("warm_white", "Warm White", c3(0xFF, 0xF1, 0xD6), c6(0, 0, 0, 230, 180, 0), c3(255, 220, 170), main: false, bucket: 12),
];

/// Look up a pool colour by id.
pub fn by_id(id: &str) -> Option<&'static PoolColor> {
    POOL.iter().find(|c| c.id == id)
}

/// Look up a pool swatch by target sRGB colour.
pub fn swatch_of(target: Color) -> Option<&'static Swatch> {
    POOL.iter().find(|c| c.swatch.target == target).map(|c| &c.swatch)
}

/// Look up a pool colour within Euclidean RGB distance `max_dist` of `rgb`.
pub fn near_rgb(rgb: [u8; 3], max_dist: f32) -> Option<&'static PoolColor> {
    let dist = |c: &PoolColor| {
        let t = c.swatch.target;
        let (dr, dg, db) = (t.r as f32 - rgb[0] as f32, t.g as f32 - rgb[1] as f32, t.b as f32 - rgb[2] as f32);
        (dr * dr + dg * dg + db * db).sqrt()
    };
    POOL.iter().min_by(|a, b| dist(a).total_cmp(&dist(b))).filter(|c| dist(c) <= max_dist)
}

/// Pairing compatibility rules: bans muddy/brownish combos (orange + green, red + green,
/// amber/yellow + purple/violet, green + magenta/violet, near-identical hues < 25° unless one
/// is white/tungsten) while keeping high-contrast club pairs clean.
pub fn is_compatible(main: &PoolColor, secondary: &PoolColor) -> bool {
    if main.id == secondary.id || !main.role_main {
        return false;
    }
    let has = |id: &str| main.id == id || secondary.id == id;
    let is_red = |c: &PoolColor| c.hue_bucket == 0;
    let is_amber = |c: &PoolColor| c.hue_bucket == 1;
    let is_green = |c: &PoolColor| matches!(c.hue_bucket, 4 | 5);
    let is_purple_pink = |c: &PoolColor| matches!(c.hue_bucket, 8 | 9 | 10 | 11);
    let is_violet_pink = |c: &PoolColor| matches!(c.hue_bucket, 9 | 10 | 11);

    // Two whites/tungsten: only tungsten + stark_white has clean contrast.
    if main.is_white_or_tungsten() && secondary.is_white_or_tungsten() {
        return main.id == "tungsten" && secondary.id == "stark_white";
    }

    // Green / mint + warm white or tungsten reads muddy/sickly; keep greens with stark white or cool hues.
    if (is_green(main) || is_green(secondary)) && (has("warm_white") || has("tungsten")) {
        return false;
    }

    // Tungsten pairs cleanly with reds, blues, indigo, violet, stark white (not amber/orange or pink/magenta).
    if has("tungsten") {
        let other = if main.id == "tungsten" { secondary } else { main };
        return !is_amber(other) && !matches!(other.hue_bucket, 10 | 11);
    }

    // Any remaining main + stark_white / warm_white is always sharp.
    if secondary.id == "stark_white" || secondary.id == "warm_white" {
        return true;
    }

    // Ban muddy chromatic pairs:
    // 1. Orange / amber + green / mint
    if (is_amber(main) && is_green(secondary)) || (is_green(main) && is_amber(secondary)) {
        return false;
    }
    // 2. Red + green / mint
    if (is_red(main) && is_green(secondary)) || (is_green(main) && is_red(secondary)) {
        return false;
    }
    // 3. Yellow / amber / orange + purple / indigo / violet / magenta / pink
    if (is_amber(main) && is_purple_pink(secondary)) || (is_purple_pink(main) && is_amber(secondary)) {
        return false;
    }
    // 4. Green / mint + violet / magenta / pink
    if (is_green(main) && is_violet_pink(secondary)) || (is_violet_pink(main) && is_green(secondary)) {
        return false;
    }
    // 5. Near-identical hues (< 25° apart)
    if hue_deg(main.swatch.target, secondary.swatch.target) < 25.0 {
        return false;
    }
    true
}

/// Aesthetic weight favoring iconic Dog Blood / Skrillex / Justice pairs.
fn pair_weight(main: &PoolColor, secondary: &PoolColor) -> u32 {
    if !is_compatible(main, secondary) {
        return 0;
    }
    match (main.id, secondary.id) {
        // Signature Dog Blood / Justice / Skrillex pairs
        ("crimson", "stark_white")
        | ("blood_red", "stark_white")
        | ("amber_gold", "warm_white")
        | ("acid_green", "stark_white")
        | ("laser_green", "stark_white")
        | ("cobalt", "ice_cyan")
        | ("cobalt", "stark_white")
        | ("deep_blue", "ice_cyan")
        | ("blood_red", "amber_gold")
        | ("crimson", "amber_gold")
        | ("uv_violet", "electric_cyan")
        | ("uv_violet", "ice_cyan")
        | ("tungsten", "blood_red")
        | ("tungsten", "crimson")
        | ("deep_blue", "crimson")
        | ("cobalt", "amethyst") => 6,

        // Strong club pairs
        ("cobalt", "electric_cyan")
        | ("deep_blue", "electric_cyan")
        | ("deep_blue", "stark_white")
        | ("indigo", "electric_cyan")
        | ("indigo", "ice_cyan")
        | ("amethyst", "ice_cyan")
        | ("amethyst", "electric_cyan")
        | ("crimson", "warm_white")
        | ("blood_red", "warm_white")
        | ("blood_red", "ember")
        | ("crimson", "ember")
        | ("ember", "warm_white")
        | ("ember", "stark_white")
        | ("amber_gold", "stark_white")
        | ("tungsten", "stark_white")
        | ("tungsten", "deep_blue")
        | ("tungsten", "cobalt")
        | ("electric_cyan", "stark_white")
        | ("magenta", "electric_cyan")
        | ("magenta", "stark_white")
        | ("crimson", "cobalt")
        | ("blood_red", "deep_blue")
        | ("deep_blue", "uv_violet")
        | ("acid_green", "electric_cyan") => 4,

        // Any other saturated main + stark_white / warm_white
        (_, "stark_white") => 4,
        (_, "warm_white") => 3,

        // Remaining valid pairs
        _ => 1,
    }
}

fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Deterministically sample a compatible `(main, secondary)` club colour pair from [`POOL`].
///
/// When `avoid` is `Some((avoid_main, avoid_secondary))`, avoids repeating the same pair and
/// prefers shifting away from `avoid_main` so live "New Pair" clicks feel fresh immediately.
pub fn sample_pair(seed: u64, avoid: Option<(&str, &str)>) -> ColorPair {
    let mut cands: Vec<(ColorPair, u32)> = Vec::with_capacity(128);
    let mut exact_fallback: Vec<(ColorPair, u32)> = Vec::with_capacity(128);
    for main in POOL {
        if !main.role_main {
            continue;
        }
        for secondary in POOL {
            let w = pair_weight(main, secondary);
            if w == 0 {
                continue;
            }
            let pair = ColorPair { main, secondary };
            match avoid {
                Some((am, as_)) => {
                    let same_exact = !am.is_empty() && !as_.is_empty() && main.id == am && secondary.id == as_;
                    let same_main = !am.is_empty() && main.id == am;
                    let same_sec_only = am.is_empty() && !as_.is_empty() && secondary.id == as_;
                    if !same_main && !same_sec_only {
                        cands.push((pair, w));
                    }
                    if !same_exact {
                        exact_fallback.push((pair, w));
                    }
                }
                None => cands.push((pair, w)),
            }
        }
    }
    let list = if !cands.is_empty() {
        &cands
    } else if !exact_fallback.is_empty() {
        &exact_fallback
    } else {
        // Guaranteed unreachable with our 20-colour pool, kept as a safe total fallback.
        return ColorPair { main: &POOL[0], secondary: &POOL[POOL.len() - 2] };
    };
    let total: u64 = list.iter().map(|&(_, w)| w as u64).sum();
    let mut pick = mix64(seed) % total;
    for &(pair, w) in list {
        let wu = w as u64;
        if pick < wu {
            return pair;
        }
        pick -= wu;
    }
    list[list.len() - 1].0
}

/// Parse `"pair:<main_id>+<sec_id>"` (e.g. `"pair:crimson+stark_white"`).
pub fn parse_pair(spec: &str) -> Option<ColorPair> {
    let rest = spec.strip_prefix("pair:")?;
    let mut parts = rest.split('+');
    let main_id = parts.next()?;
    let sec_id = parts.next()?;
    if parts.next().is_some() || main_id.is_empty() || sec_id.is_empty() {
        return None;
    }
    let main = by_id(main_id)?;
    let secondary = by_id(sec_id)?;
    if main.id == secondary.id {
        return None;
    }
    Some(ColorPair { main, secondary })
}

/// Convert a [`ColorPair`] into a strict 2-colour `[main, secondary]` [`ColorTheme`].
pub fn pair_to_theme(pair: &ColorPair, id: &str, name: &str) -> ColorTheme {
    ColorTheme {
        id: id.to_string(),
        name: name.to_string(),
        colors: vec![pair.main.rgb(), pair.secondary.rgb()],
    }
}

/// All ordered `POOL` pairs (`main != secondary`) materialised once as `&'static Scheme`
/// so `schemes::by_id("pair:<main>+<sec>")`, `SchemePlan`, `ideas`, and live `OverrideKind::Scheme`
/// all work uniformly with zero per-call allocations.
fn pair_schemes() -> &'static [Scheme] {
    static ALL: OnceLock<Vec<Scheme>> = OnceLock::new();
    ALL.get_or_init(|| {
        let stark_white = by_id("stark_white").expect("stark_white in POOL").swatch;
        let mut out = Vec::with_capacity(POOL.len() * (POOL.len() - 1));
        for main in POOL {
            for sec in POOL {
                if main.id == sec.id {
                    continue;
                }
                let id: &'static str = Box::leak(format!("pair:{}+{}", main.id, sec.id).into_boxed_str());
                let name: &'static str = Box::leak(format!("{} + {}", main.name, sec.name).into_boxed_str());
                let sec_is_neutral = sec.is_white_or_tungsten();
                let hues = if sec_is_neutral { 1 } else { 2 };
                let kind = if sec_is_neutral {
                    SchemeKind::Monochrome
                } else if hue_deg(main.swatch.target, sec.swatch.target) <= 65.0 {
                    SchemeKind::Analogous
                } else {
                    SchemeKind::Complementary
                };
                let punct = if matches!(sec.id, "warm_white" | "tungsten") { sec.swatch } else { stark_white };
                let temperature = match main.hue_bucket {
                    0 | 1 | 12 => -0.8,
                    4 | 5 => 0.2,
                    6 | 7 | 8 => 0.9,
                    _ => 0.3,
                };
                let valence = match main.hue_bucket {
                    0 | 8 | 9 => -0.4,
                    1 | 6 | 10 | 11 => 0.2,
                    _ => 0.0,
                };
                out.push(Scheme {
                    id,
                    name,
                    name_ja: name,
                    summary: "Curated 1 main + 1 secondary club pair.",
                    summary_ja: "クラブ用メイン＋サブの2色ペア。",
                    kind,
                    base: main.swatch,
                    contrast: sec.swatch,
                    accent: main.swatch, // Strict 1+1: never introduce a 3rd hue
                    punct,
                    strobe_base: false,
                    hues,
                    saturation: 1.0,
                    temperature,
                    energy: (0.0, 1.0),
                    valence,
                    tension: 0.7,
                    styles: &[("club", 0.9)],
                    genres: &[],
                    explicit_only: false,
                });
            }
        }
        out
    })
}

/// Look up the `&'static Scheme` for a `"pair:<main>+<sec>"` specification.
pub fn scheme_by_id(id: &str) -> Option<&'static Scheme> {
    if !id.starts_with("pair:") {
        return None;
    }
    pair_schemes().iter().find(|s| s.id == id)
}

/// Get the `&'static Scheme` for an already-resolved [`ColorPair`].
pub fn pair_scheme(pair: ColorPair) -> &'static Scheme {
    let spec = pair.spec();
    scheme_by_id(&spec).expect("valid pool pair always has a Scheme")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_is_well_formed() {
        assert_eq!(POOL.len(), 20);
        for (i, a) in POOL.iter().enumerate() {
            assert!(a.swatch.bar.w == 0 && a.swatch.bar.a == 0 && a.swatch.bar.uv == 0, "{}: bar must be RGB only", a.id);
            for b in &POOL[i + 1..] {
                assert_ne!(a.id, b.id, "duplicate id {}", a.id);
                assert_ne!(a.swatch.target, b.swatch.target, "duplicate target {} / {}", a.id, b.id);
            }
        }
    }

    #[test]
    fn compatibility_bans_mud_and_allows_iconic_pairs() {
        let get = |id: &str| by_id(id).unwrap_or_else(|| panic!("missing pool colour {id}"));
        // Banned muddy or near-identical pairs
        for (a, b) in [
            ("ember", "acid_green"),
            ("amber_gold", "laser_green"),
            ("amber_gold", "mint"),
            ("crimson", "acid_green"),
            ("blood_red", "laser_green"),
            ("amber_gold", "uv_violet"),
            ("amber_gold", "amethyst"),
            ("ember", "uv_violet"),
            ("acid_green", "magenta"),
            ("acid_green", "warm_white"),
            ("crimson", "blood_red"),
            ("cobalt", "deep_blue"),
            ("uv_violet", "amethyst"),
            ("acid_green", "laser_green"),
            ("tungsten", "warm_white"),
            ("tungsten", "amber_gold"),
            ("stark_white", "crimson"),
        ] {
            assert!(!is_compatible(get(a), get(b)), "should ban {a} + {b}");
        }
        // Iconic Skrillex / Justice / Dog Blood pairs
        for (a, b) in [
            ("crimson", "stark_white"),
            ("amber_gold", "warm_white"),
            ("acid_green", "stark_white"),
            ("cobalt", "ice_cyan"),
            ("cobalt", "amethyst"),
            ("crimson", "amber_gold"),
            ("blood_red", "amber_gold"),
            ("deep_blue", "crimson"),
            ("tungsten", "blood_red"),
            ("uv_violet", "ice_cyan"),
            ("uv_violet", "electric_cyan"),
            ("tungsten", "stark_white"),
        ] {
            assert!(is_compatible(get(a), get(b)), "should allow {a} + {b}");
        }
    }

    #[test]
    fn sampled_pairs_over_200_seeds_are_compatible_deterministic_and_diverse() {
        let mut mains = std::collections::BTreeSet::new();
        let mut pairs = std::collections::BTreeSet::new();
        for seed in 0..200u64 {
            let p = sample_pair(seed, None);
            assert_eq!(p, sample_pair(seed, None), "deterministic for seed {seed}");
            assert!(p.main.role_main, "seed {seed}: main {} must have role_main", p.main.id);
            assert!(is_compatible(p.main, p.secondary), "seed {seed}: {} + {} incompatible", p.main.id, p.secondary.id);
            // Parse round-trip
            let spec = p.spec();
            assert_eq!(parse_pair(&spec), Some(p), "round-trip failed for {spec}");
            // Scheme lookup works and is strict 2-colour
            let s = scheme_by_id(&spec).expect("scheme_by_id");
            assert_eq!(s.base.target, p.main.swatch.target);
            assert_eq!(s.contrast.target, p.secondary.swatch.target);
            assert_eq!(s.accent.target, p.main.swatch.target);
            // Theme conversion is strict 2-colour
            let theme = pair_to_theme(&p, "slot_1", &p.display_name());
            assert_eq!(theme.colors, vec![p.main.rgb(), p.secondary.rgb()]);
            // Avoid shifts away from the current pair
            let next = sample_pair(seed, Some((p.main.id, p.secondary.id)));
            assert!(is_compatible(next.main, next.secondary));
            assert_ne!(next.main.id, p.main.id, "avoid should pick a fresh main colour");
            mains.insert(p.main.id);
            pairs.insert(spec);
        }
        assert!(mains.len() >= 10, "expected diverse main colours across 200 seeds, got {}", mains.len());
        assert!(pairs.len() >= 25, "expected diverse pairs across 200 seeds, got {}", pairs.len());
    }

    #[test]
    fn parse_pair_validates_inputs() {
        let p = parse_pair("pair:crimson+stark_white").unwrap();
        assert_eq!(p.main.id, "crimson");
        assert_eq!(p.secondary.id, "stark_white");
        assert!(parse_pair("crimson+stark_white").is_none());
        assert!(parse_pair("pair:crimson").is_none());
        assert!(parse_pair("pair:crimson+stark_white+cobalt").is_none());
        assert!(parse_pair("pair:crimson+crimson").is_none());
        assert!(parse_pair("pair:nope+stark_white").is_none());
    }
}
