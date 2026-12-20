//! [mixlight] The mix brain (src/mix.rs) as a yardstick policy (tests/mixeval): the frame's
//! knobs become the same `DeckInput` the engine source builds, the brain steps, and its decision
//! is reported in the scorer's terms. Shared by tests/mix.rs and examples/mix_eval.rs.

use super::mixeval::{self, Hint, MixFrame, MixPolicy, Sec};
use perform_lighting::mix::{self, DeckFacts, MixBrain, RoleChoice};
use perform_lighting::show::SectionKind;
use perform_lighting::{DeckInput, DeckMix, XfSide};

#[derive(Default)]
pub struct Brain {
    pub brain: MixBrain,
    /// Pin the lead (the Hold button).
    pub hold: Option<usize>,
    /// Track content from the frame's analysis bands instead of the section kind (the app has
    /// the section kind today; bands are what a show could carry).
    pub bands: bool,
    /// The last decision and facts (for charts).
    pub last: Option<(mix::MixOut, [DeckFacts; mix::DECKS])>,
}

impl Brain {
    pub fn new() -> Brain {
        Brain { brain: MixBrain::new(), hold: None, bands: false, last: None }
    }
    pub fn with_bands() -> Brain {
        Brain { bands: true, ..Brain::new() }
    }
}

pub fn kind(s: Sec) -> SectionKind {
    match s {
        Sec::Intro => SectionKind::Intro,
        Sec::Verse => SectionKind::Verse,
        Sec::Chorus => SectionKind::Chorus,
        Sec::Build => SectionKind::Build,
        Sec::Drop => SectionKind::Drop,
        Sec::Break => SectionKind::Break,
        Sec::Bridge => SectionKind::Bridge,
        Sec::Outro => SectionKind::Outro,
        Sec::Other => SectionKind::Other,
    }
}

/// The deck as the engine source would hand it to the lights (ffi/src/lighting.rs `deck_mix`).
pub fn deck_input(d: &mixeval::DeckFrame) -> DeckInput {
    let f = d.filter - 0.5;
    let beat_s = if d.bpm > 0.0 { 60.0 / d.bpm } else { 0.5 };
    DeckInput {
        loaded: d.loaded,
        load_gen: 1,
        playing: d.playing,
        position: d.position,
        rate: d.rate,
        // the engine has no trim; a mixer that has one applies it with the fader
        volume: (mixeval::fader_gain(d.fader) * mixeval::trim_gain(d.trim)).sqrt().min(1.0),
        bpm: d.bpm,
        beat_offset: 0.0,
        loop_start: if d.loop_beats > 0.0 { 0.0 } else { f64::NAN },
        loop_end: if d.loop_beats > 0.0 { d.loop_beats * beat_s } else { f64::NAN },
        mix: DeckMix {
            eq: [mixeval::eq_gain(d.eq[0]) as f32, mixeval::eq_gain(d.eq[1]) as f32, mixeval::eq_gain(d.eq[2]) as f32],
            filter: if f.abs() <= 0.02 { 0.0 } else { (f.signum() * (f.abs() - 0.02) / 0.48) as f32 },
            stems: d.stems.map(|s| s as f32),
            xf_side: match d.xf_assign {
                mixeval::XfSide::A => XfSide::A,
                mixeval::XfSide::Thru => XfSide::Thru,
                mixeval::XfSide::B => XfSide::B,
            },
            duration: 0.0,
            speed: if d.playing { d.speed as f32 } else { 1.0 },
        },
    }
}

impl MixPolicy for Brain {
    fn step(&mut self, fr: &MixFrame) -> mixeval::MixOut {
        let any_playing = fr.decks.iter().any(|d| d.loaded && d.playing);
        let mut facts = [DeckFacts::default(); mix::DECKS];
        let mut roles = [RoleChoice::Auto; mix::DECKS];
        for i in 0..fr.decks.len().min(mix::DECKS) {
            let d = &fr.decks[i];
            let inp = deck_input(d);
            let active = d.loaded && (d.playing || !any_playing);
            facts[i] = DeckFacts::of(&inp, mix::xf_gain(fr.crossfader, inp.mix.xf_side, i), active, d.beat);
            facts[i].has_show = d.has_show;
            if self.bands {
                facts[i].content = d.bands.map(|b| b as f32);
            } else if d.has_show {
                facts[i].content = mix::section_content(Some(kind(d.section)));
            }
            facts[i].energy = d.energy as f32;
            if d.hint == Hint::Layer {
                roles[i] = RoleChoice::Layer;
            }
        }
        let out = self.brain.step(&facts, fr.dt, &roles, self.hold);
        let (weights, accents) = out.effective(&facts);
        self.last = Some((out, facts));
        mixeval::MixOut { weights: std::array::from_fn(|i| weights[i]), lead: usize::try_from(out.lead).ok().filter(|&l| facts[l].active), accents: std::array::from_fn(|i| accents[i]) }
    }
}
