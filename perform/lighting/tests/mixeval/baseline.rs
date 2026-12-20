//! Baselines: what the renderer does today.

use super::*;

/// perform/lighting/src/render.rs today: only decks 1 and 2, weight = volume² × the crossfader
/// curve with deck 1 on side A and deck 2 on side B whatever the channel assignment says; the
/// lead (beat clock, motion) is the heavier playing deck. With `follow_master` the louder deck
/// takes everything, with 0.1 hysteresis.
#[derive(Default)]
pub struct Today {
    pub follow_master: bool,
    master: usize,
}

impl Today {
    pub fn new(follow_master: bool) -> Today {
        Today { follow_master, master: 0 }
    }
}

impl MixPolicy for Today {
    fn step(&mut self, f: &MixFrame) -> MixOut {
        let any_playing = f.decks[..2].iter().any(|d| d.loaded && d.playing);
        let mut w = [0.0f64; 2];
        for i in 0..2 {
            let d = &f.decks[i];
            if d.loaded && (d.playing || !any_playing) {
                let side = if i == 0 { XfSide::A } else { XfSide::B };
                w[i] = fader_gain(d.fader) * xf_gain(f.crossfader, side);
            }
        }
        if self.follow_master {
            let other = 1 - self.master;
            if (w[other] > w[self.master] + 0.1 || w[self.master] == 0.0) && w[other] > w[self.master] {
                self.master = other;
            }
            w[1 - self.master] = 0.0;
        }
        let mut lead = None;
        for i in 0..2 {
            let d = &f.decks[i];
            if d.loaded && d.playing && lead.map(|l: usize| w[i] > w[l]).unwrap_or(true) {
                lead = Some(i);
            }
        }
        MixOut { weights: [w[0] as f32, w[1] as f32, 0.0, 0.0], lead, accents: [0.0; DECKS] }
    }
}
