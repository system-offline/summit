//! Scheme × effect affinity: how well each scheme suits each effect / block, 0..1, with a reason.
//!
//! Scores come from what each effect needs from colour (LIGHTING_SCHEMES.md › "Schemes and
//! effects"), applied to the scheme's traits, then a few named pairings from practice:
//! - **Strobes, hits, zoetrope** read best on a saturated monochrome field or black, flashing white
//!   (Bennett's white strobes for NIN, Warren's rationed strobes, Justice's whites) — busy multi-hue
//!   fields swallow them.
//! - **Chases / alternates** need two colours far enough apart to read as steps (a contrast pair);
//!   in monochrome they degrade to an intensity chase, which is fine but less legible.
//! - **Slow washes, waves, drift** need neighbouring hues: an RGB fade across complements passes
//!   through a muddy grey / pink midpoint (On Stage Lighting › colour-mixing crossfades).
//! - **Focus blocks** (Single Source, Aperture/Compression, Listening Dark, Afterimage) want one
//!   intense hue: the eye has one thing to look at; afterimages need a saturated adapt colour.
//! - **Many-hue effects** (rainbow, sparkle by colour, note colours) only suit triads/primaries,
//!   and even there they cheapen the look.

use super::{Scheme, SchemeKind};

/// Effects and blocks the generator composes (classic looks, batch 1, batch 2, pixel families).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectKind {
    Wash,
    Chase,
    Alternate,
    Run,
    Pulse,
    Sparkle,
    Rainbow,
    Strobe,
    Build,
    // batch 1
    Wave,
    Reveal,
    Aperture,
    Zoetrope,
    Notes,
    Freeze,
    SingleSource,
    House,
    // batch 2
    ListeningDark,
    Ganzfeld,
    Contrast,
    Afterimage,
    Scroll,
    PhysicsBody,
    TimbreLight,
    // pixel bars (families of patterns)
    PixelFlow,
    PixelReactive,
    PixelFire,
    PixelSpectrum,
}

pub const EFFECTS: [EffectKind; 28] = [
    EffectKind::Wash,
    EffectKind::Chase,
    EffectKind::Alternate,
    EffectKind::Run,
    EffectKind::Pulse,
    EffectKind::Sparkle,
    EffectKind::Rainbow,
    EffectKind::Strobe,
    EffectKind::Build,
    EffectKind::Wave,
    EffectKind::Reveal,
    EffectKind::Aperture,
    EffectKind::Zoetrope,
    EffectKind::Notes,
    EffectKind::Freeze,
    EffectKind::SingleSource,
    EffectKind::House,
    EffectKind::ListeningDark,
    EffectKind::Ganzfeld,
    EffectKind::Contrast,
    EffectKind::Afterimage,
    EffectKind::Scroll,
    EffectKind::PhysicsBody,
    EffectKind::TimbreLight,
    EffectKind::PixelFlow,
    EffectKind::PixelReactive,
    EffectKind::PixelFire,
    EffectKind::PixelSpectrum,
];

impl EffectKind {
    pub fn id(self) -> &'static str {
        use EffectKind::*;
        match self {
            Wash => "wash",
            Chase => "chase",
            Alternate => "alternate",
            Run => "run",
            Pulse => "pulse",
            Sparkle => "sparkle",
            Rainbow => "rainbow",
            Strobe => "strobe",
            Build => "build",
            Wave => "wave",
            Reveal => "reveal",
            Aperture => "aperture",
            Zoetrope => "zoetrope",
            Notes => "notes",
            Freeze => "freeze",
            SingleSource => "single_source",
            House => "house",
            ListeningDark => "listening_dark",
            Ganzfeld => "ganzfeld",
            Contrast => "contrast",
            Afterimage => "afterimage",
            Scroll => "data_scroll",
            PhysicsBody => "physics_body",
            TimbreLight => "timbre_light",
            PixelFlow => "pixel_flow",
            PixelReactive => "pixel_reactive",
            PixelFire => "pixel_fire",
            PixelSpectrum => "pixel_spectrum",
        }
    }
    pub fn name(self) -> &'static str {
        use EffectKind::*;
        match self {
            Wash => "Wash / fade",
            Chase => "Colour chase",
            Alternate => "Odd/even alternate",
            Run => "Running light",
            Pulse => "Beat pulse",
            Sparkle => "Sparkle",
            Rainbow => "Rainbow",
            Strobe => "Strobe / drop hit",
            Build => "Build riser",
            Wave => "Slow Sheet (wave)",
            Reveal => "Unfurl (reveal)",
            Aperture => "Compression (aperture)",
            Zoetrope => "Zoetrope hits",
            Notes => "Note Lights",
            Freeze => "Freeze Frame",
            SingleSource => "Single Source",
            House => "House Lights → Drop",
            ListeningDark => "Listening Dark",
            Ganzfeld => "Ganzfeld Drift",
            Contrast => "Simultaneous Contrast",
            Afterimage => "Afterimage",
            Scroll => "Data Scroll",
            PhysicsBody => "Physics Body",
            TimbreLight => "Timbre Light",
            PixelFlow => "Pixel flow (waterfall, comet, plasma…)",
            PixelReactive => "Pixel reactive (shockwave, bounce, sparks…)",
            PixelFire => "Pixel fire",
            PixelSpectrum => "Pixel spectrum / meter",
        }
    }
    /// The generator's classic look names → effect.
    pub fn of_look(name: &str) -> Option<EffectKind> {
        Some(match name {
            "wash" => EffectKind::Wash,
            "chase" => EffectKind::Chase,
            "alternate" => EffectKind::Alternate,
            "run" => EffectKind::Run,
            "pulse" => EffectKind::Pulse,
            "sparkle" => EffectKind::Sparkle,
            "rainbow" => EffectKind::Rainbow,
            _ => return None,
        })
    }
    /// A pixel pattern's family.
    pub fn of_pixel(p: crate::pixels::Pattern) -> EffectKind {
        use crate::pixels::Pattern as P;
        match p {
            P::Fire => EffectKind::PixelFire,
            P::Spectrum | P::Meter => EffectKind::PixelSpectrum,
            P::Shockwave | P::Bounce | P::Sparks | P::Lightning | P::Sequencer | P::Barcode => EffectKind::PixelReactive,
            _ => EffectKind::PixelFlow,
        }
    }
}

/// Affinity of `s` for effect `e`: 0 (clashes) … 1 (made for each other), and why.
pub fn affinity(s: &Scheme, e: EffectKind) -> (f32, &'static str) {
    use EffectKind::*;
    use SchemeKind::*;
    let k = s.kind;
    let sat = s.saturation;
    let mono = matches!(k, Monochrome);
    let pair = matches!(k, Complementary | SplitComplementary);
    let grad = matches!(k, Analogous | Pastel);
    let whites = matches!(k, Whites);
    let (score, why): (f32, &'static str) = match e {
        Wash => match k {
            Analogous | Pastel => (0.95, "neighbouring hues fade into each other cleanly"),
            Monochrome => (0.8, "a one-hue wash: level is the only motion, calm and focused"),
            Whites => (0.85, "temperature fades (2700 → 6500 K) read as light, not colour"),
            Triad => (0.4, "fades between primaries pass through muddy mixes"),
            _ => (0.35, "RGB fades across complements pass through grey / pink: hold or cut instead"),
        },
        Chase => match k {
            Complementary | SplitComplementary => (0.95, "two distant hues make every chase step legible"),
            Triad => (0.85, "three primaries step clearly"),
            Analogous => (0.6, "neighbouring hues chase softly, steps blur"),
            Monochrome => (0.85, "monochrome intensity and white-contrast chases read with graphic clarity"),
            Whites => (0.85, "white and dark/warm-white chase steps read as pure architecture"),
            Pastel => (0.3, "pastel steps are too close to read"),
        },
        Alternate => match k {
            Complementary | SplitComplementary => (0.95, "odd/even in a complementary pair: maximum contrast"),
            Triad => (0.7, "two of the primaries alternate cleanly"),
            Monochrome if s.contrast.target != s.base.target && matches!(s.contrast.id, "white" | "warm_white" | "cool_white") => (0.9, "colour against white: stark architectural alternate"),
            Monochrome => (0.8, "intensity alternation in one hue: focused, graphic"),
            Analogous => (0.55, "neighbours alternate gently"),
            Whites => (0.85, "warm/cool white and dark alternation: stark, sculptural"),
            Pastel => (0.3, "pastels alternate invisibly"),
        },
        Run => match k {
            Monochrome => (0.9, "one hot light running through one colour: the eye follows it"),
            Whites => (0.85, "a white light running through the dark: graphic"),
            _ if pair => (0.75, "the runner in the contrast colour pops"),
            Triad => (0.7, "fine, but the runner competes with the other primaries"),
            _ => (0.6, "a soft runner"),
        },
        Pulse => match k {
            Monochrome | Whites => (0.9, "pulses are intensity: one colour lets them read as pure beat"),
            _ if pair => (0.75, "pulsing bars against the contrast colour"),
            Triad => (0.7, "pulses fine, colours compete"),
            _ => (0.55, "soft pulses suit gradients only at low rates"),
        },
        Sparkle => match k {
            Monochrome => (0.75, "sparkle as texture in one hue"),
            Triad => (0.8, "multicolour sparkle is festival language"),
            Whites => (0.8, "white sparkle: hats as light"),
            _ if pair => (0.65, "two-colour sparkle"),
            _ => (0.4, "sparkle fights a soft gradient"),
        },
        Rainbow => match k {
            Triad => (0.45, "primaries tolerate a hue sweep, but rainbows read as cheap"),
            Pastel => (0.3, "a slow pastel rotation at most"),
            _ => (0.05, "a rainbow breaks the scheme's hue limit"),
        },
        Strobe => {
            if whites {
                (0.9, "white strobe out of whites: stark, Justice")
            } else if mono && sat >= 0.8 {
                (1.0, "strobes read best on saturated monochrome: one colour, then white or black")
            } else if pair {
                (0.75, "white hits cut through a contrast pair")
            } else if matches!(k, Triad) {
                (0.7, "blinders over primaries: main stage")
            } else if matches!(k, Pastel) {
                (0.1, "strobes shatter a pastel drift")
            } else {
                (0.6, "hits over a gradient")
            }
        }
        Build => {
            if mono || whites {
                (0.85, "a build in one colour washing to white: tension without distraction")
            } else if pair {
                (0.8, "a two-colour chase accelerating into white")
            } else if matches!(k, Pastel) {
                (0.2, "pastels can't carry a riser")
            } else {
                (0.65, "a build over neighbouring hues")
            }
        }
        Wave => match k {
            Analogous | Pastel => (0.95, "a soft band across neighbouring hues: Squidsoup / Warren sheets"),
            Whites => (0.95, "a 2700 K sheet: Warren's first light"),
            Monochrome => (0.85, "one colour drifting across the room"),
            _ => (0.45, "a wave over complements leaves muddy edges"),
        },
        Reveal => {
            if whites || mono {
                (0.9, "fixtures switching on one by one in one colour: the reveal is the event")
            } else {
                (0.7, "a reveal is mostly level, colour matters less")
            }
        }
        Aperture => {
            if mono && sat >= 0.8 {
                (1.0, "compression into one intense colour: focus, a single point of tension")
            } else if whites {
                (0.85, "a white slit closing in: graphic tension")
            } else if pair {
                (0.6, "the narrowing reads, colour contrast distracts")
            } else {
                (0.5, "soft colours undersell compression")
            }
        }
        Zoetrope => {
            if mono && sat >= 0.8 {
                (1.0, "snare flashes on black or deep monochrome: frozen motion reads")
            } else if whites {
                (0.95, "white flashes on black: the zoetrope at its purest")
            } else if matches!(k, Pastel) {
                (0.05, "flashes break a pastel drift")
            } else {
                (0.65, "flashes over colour lose some freeze")
            }
        }
        Notes => match k {
            Triad => (0.7, "pitch colours sit inside the primaries"),
            Monochrome | Whites => (0.85, "notes as light only (one hue): the melody, not a colour wheel"),
            Pastel | Analogous => (0.75, "notes in neighbouring hues stay melodic"),
            _ => (0.6, "notes in two colours"),
        },
        Freeze => (if mono || whites { 0.85 } else { 0.7 }, "a frozen look is strongest when it is one bold colour"),
        SingleSource => {
            if s.id == "sodium" || s.id == "tungsten" || s.id == "ember" {
                (1.0, "one warm lamp in the dark: the desk lamp, the street lamp")
            } else if mono || whites {
                (0.85, "one source, one colour: focused, intimate")
            } else {
                (0.4, "a single source wants one colour, not a palette")
            }
        }
        House => {
            if whites || s.temperature < -0.5 {
                (0.9, "warm house light suits a warm or whites scheme, then the drop changes everything")
            } else {
                (0.6, "house light is warm white regardless; the scheme arrives at the drop")
            }
        }
        ListeningDark => {
            if mono && s.temperature > 0.5 {
                (0.95, "an ember of deep blue in the dark: the listening room")
            } else if mono || whites || matches!(k, Analogous) && s.temperature < -0.5 {
                (0.85, "one dim warm or single-hue ember holds the dark")
            } else {
                (0.5, "darkness ignores most of the palette")
            }
        }
        Ganzfeld => match k {
            Monochrome if sat < 0.8 => (1.0, "a uniform soft hue: the Ganzfeld itself"),
            Pastel | Analogous => (0.9, "slow drift between neighbouring hues stays below notice"),
            Monochrome => (0.8, "a saturated uniform field, drifting in level"),
            Whites => (0.75, "a temperature drift"),
            _ => (0.2, "drift between complements passes through grey"),
        },
        Contrast => match k {
            Complementary | SplitComplementary => (0.95, "a fixed colour against its complement's surround shifts the most"),
            Whites => (0.8, "neutral bars against warm/cool walls: apparent colour without colour"),
            Triad => (0.6, "works, busier"),
            _ => (0.45, "a one-hue surround shifts the bars only one way"),
        },
        Afterimage => {
            if mono && sat >= 0.8 {
                (1.0, "a long saturated monochrome hold, then white: the complement appears in the eye")
            } else if whites || matches!(k, Pastel) {
                (0.1, "nothing saturated to adapt to")
            } else {
                (0.5, "two hues blur the adaptation")
            }
        }
        Scroll => {
            if whites || mono {
                (0.9, "bits as light in one colour: Ikeda's data, not a disco")
            } else {
                (0.65, "colour bits read, less stark")
            }
        }
        PhysicsBody => {
            if grad || mono {
                (0.85, "a soft body of light in one or neighbouring hues")
            } else {
                (0.7, "a body moving over a contrast surround")
            }
        }
        TimbreLight => {
            if whites || mono {
                (0.85, "grain and temperature from the sound read best on one colour")
            } else {
                (0.7, "texture over colour")
            }
        }
        PixelFlow => {
            if grad {
                (0.9, "flowing pixels in neighbouring hues: liquid gradients")
            } else if mono {
                (0.8, "one-colour flow with white heads")
            } else {
                (0.7, "flow in two colours")
            }
        }
        PixelReactive => {
            if mono && sat >= 0.8 || pair {
                (0.9, "reactive hits on a strong colour: each kick visible")
            } else if matches!(k, Pastel) {
                (0.2, "reactive bursts break an ambient drift")
            } else {
                (0.7, "reactive patterns, softer colour")
            }
        }
        PixelFire => {
            if s.temperature < -0.5 && !matches!(k, Pastel) {
                (0.95, "fire in a warm scheme is in palette")
            } else {
                (0.15, "orange fire breaks a cool or pastel scheme")
            }
        }
        PixelSpectrum => match k {
            Triad => (0.75, "a meter in primaries"),
            Monochrome | Whites => (0.7, "a one-colour meter"),
            _ => (0.5, "meters want a gradient they don't get"),
        },
    };
    (score.clamp(0.0, 1.0), why)
}

/// Mean affinity of `s` for a set of (effect, weight), and the reason worth telling: among the
/// section's main effects (weight ≥ half the largest), the one the scheme suits best.
pub fn mean(s: &Scheme, effects: &[(EffectKind, f32)]) -> (f32, Option<(EffectKind, &'static str)>) {
    let mut sum = 0.0;
    let mut w = 0.0;
    let wmax = effects.iter().map(|x| x.1).fold(0.0f32, f32::max);
    let mut best: Option<(f32, EffectKind, &'static str)> = None;
    for &(e, x) in effects {
        let (a, why) = affinity(s, e);
        sum += a * x;
        w += x;
        if x >= 0.5 * wmax && best.is_none_or(|b| a > b.0) {
            best = Some((a, e, why));
        }
    }
    (if w > 0.0 { sum / w } else { 0.5 }, best.map(|b| (b.1, b.2)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schemes::{by_id, LIBRARY};

    #[test]
    fn named_pairings() {
        let red = by_id("blood_red").unwrap();
        for e in [EffectKind::Strobe, EffectKind::Aperture, EffectKind::Zoetrope, EffectKind::Afterimage] {
            assert!(affinity(red, e).0 >= 0.95, "{e:?}");
        }
        assert!(affinity(by_id("sodium").unwrap(), EffectKind::SingleSource).0 >= 0.95);
        assert!(affinity(by_id("congo").unwrap(), EffectKind::ListeningDark).0 >= 0.9);
        assert!(affinity(by_id("ice_fire").unwrap(), EffectKind::Chase).0 > affinity(red, EffectKind::Chase).0);
        assert!(affinity(by_id("sunset").unwrap(), EffectKind::Wave).0 > affinity(by_id("ice_fire").unwrap(), EffectKind::Wave).0);
        assert!(affinity(by_id("pastel_drift").unwrap(), EffectKind::Strobe).0 < 0.2);
        for s in LIBRARY.iter() {
            assert!(affinity(s, EffectKind::Rainbow).0 < 0.5, "{}: rainbows are never a good fit", s.id);
            for e in EFFECTS {
                let (a, why) = affinity(s, e);
                assert!((0.0..=1.0).contains(&a) && !why.is_empty());
            }
        }
    }
}
