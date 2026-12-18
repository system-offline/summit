//! The renderer: both decks' shows (or autoloops) at their positions → mixed per-fixture looks →
//! DMX universes. Pure and allocation-free per frame after setup; the 44 Hz thread lives in
//! `system.rs`.

use std::sync::Arc;

use crate::show::{eval_cue, CompiledShow, Look, Show};
use crate::venue::{ChannelKind, Venue};

/// One deck as the renderer sees it (from the engine's frame; times in seconds).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeckInput {
    pub loaded: bool,
    /// Changes on every load/eject (binds a show to the track it was loaded for).
    pub load_gen: u64,
    pub playing: bool,
    /// Track position, seconds (latency-compensated: what you hear).
    pub position: f64,
    /// Playback rate (1.0 = native tempo).
    pub rate: f64,
    /// Channel fader 0..1 (gain = value²).
    pub volume: f64,
    /// Track BPM at rate 1.0 (0 = unknown) and beat-grid offset (s) from the engine.
    pub bpm: f64,
    pub beat_offset: f64,
    /// Active loop (NaN = none).
    pub loop_start: f64,
    pub loop_end: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MixInput {
    pub decks: [DeckInput; 2],
    /// 0 = A, 1 = B.
    pub crossfader: f64,
    /// Host clock (seconds) when the engine published this state; 0 = don't extrapolate.
    pub published_at: f64,
}

/// A show resolved against a venue: fixture indices per group track.
#[derive(Debug)]
pub struct PreparedShow {
    pub compiled: CompiledShow,
    pub groups: Vec<Vec<usize>>,
}

impl PreparedShow {
    pub fn new(show: Show, venue: &Venue) -> PreparedShow {
        let compiled = CompiledShow::new(show);
        let autoloop = compiled.show.loop_beats.is_some();
        let groups = compiled
            .tracks
            .iter()
            .map(|(g, _)| {
                let r = venue.resolve_group(g);
                if r.is_empty() && autoloop {
                    venue.resolve_group("all")
                } else {
                    r
                }
            })
            .collect();
        PreparedShow { compiled, groups }
    }

    /// Evaluate at show time `t_ms` and grid beat `beat` into `out` (one look per venue fixture).
    pub fn eval(&self, t_ms: f64, beat: f64, out: &mut [Look]) {
        out.fill(Look::DARK);
        let t = self.compiled.local_ms(t_ms);
        for (ti, fixtures) in self.groups.iter().enumerate() {
            if fixtures.is_empty() {
                continue;
            }
            if let Some(c) = self.compiled.active(ti, t) {
                let n = fixtures.len();
                for (j, &fi) in fixtures.iter().enumerate() {
                    if fi < out.len() {
                        out[fi] = eval_cue(c, t, beat, j, n);
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Master dimmer 0..1.
    pub master: f32,
    pub blackout: bool,
    /// Only the dominant deck drives the lights (instead of mixing both).
    pub follow_master: bool,
    /// Autoloop for decks without a show; None = such decks stay dark.
    pub autoloop: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { master: 1.0, blackout: false, follow_master: false, autoloop: Some("dynamic".into()) }
    }
}

/// What drives a deck's lights right now.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeckLight {
    #[default]
    None = 0,
    Show = 1,
    Autoloop = 2,
}

/// A show loaded on a deck, bound to the deck's load generation (a new track drops it).
#[derive(Clone, Debug)]
pub struct DeckShow {
    pub show: Arc<PreparedShow>,
    /// None = bind on the next frame.
    pub gen: Option<u64>,
}

pub struct Renderer {
    pub venue: Venue,
    autoloop: Option<(String, PreparedShow)>,
    pub decks: [Option<DeckShow>; 2],
    scratch: [Vec<Look>; 2],
    /// Final per-fixture looks (colour = what the emitters show at full, intensity incl. master).
    pub looks: Vec<Look>,
    pub universes: Vec<(u16, [u8; 512])>,
    pub deck_light: [DeckLight; 2],
    /// Mix weight per deck (volume² × crossfader curve, 0 when not contributing).
    pub weights: [f32; 2],
    master_deck: usize,
    /// Positions (s) the decks were evaluated at, after extrapolation.
    pub positions: [f64; 2],
}

fn xf_gain(cf: f64, deck: usize) -> f64 {
    // engine curve: both full in the middle, cosine fade over the far half
    let x = if deck == 0 { cf } else { 1.0 - cf };
    if x <= 0.5 {
        1.0
    } else if x >= 1.0 {
        0.0
    } else {
        ((x - 0.5) * std::f64::consts::PI).cos().max(0.0)
    }
}

impl Renderer {
    pub fn new(venue: Venue) -> Renderer {
        let n = venue.fixtures.len();
        let universes = venue.universes().into_iter().map(|u| (u, [0u8; 512])).collect();
        Renderer {
            venue,
            autoloop: None,
            decks: [None, None],
            scratch: [vec![Look::DARK; n], vec![Look::DARK; n]],
            looks: vec![Look::DARK; n],
            universes,
            deck_light: [DeckLight::None; 2],
            weights: [0.0; 2],
            master_deck: 0,
            positions: [0.0; 2],
        }
    }

    pub fn prepare(&self, show: Show) -> PreparedShow {
        PreparedShow::new(show, &self.venue)
    }

    /// Effective position of a deck at host time `now` (extrapolated from the snapshot, wrapping loops).
    pub fn deck_position(d: &DeckInput, published_at: f64, now: f64) -> f64 {
        let mut pos = d.position;
        if d.playing && published_at > 0.0 {
            let dt = now - published_at;
            if dt > 0.0 && dt < 0.25 {
                pos += dt * d.rate;
            }
            if d.loop_start.is_finite() && d.loop_end.is_finite() && d.loop_end > d.loop_start && d.position < d.loop_end && pos >= d.loop_end {
                pos = d.loop_start + (pos - d.loop_start) % (d.loop_end - d.loop_start);
            }
        }
        pos
    }

    /// Render one frame: returns the DMX universes (also kept in `self.universes`).
    pub fn render(&mut self, input: &MixInput, now: f64, settings: &Settings) -> &[(u16, [u8; 512])] {
        // autoloop selection (rebuilt only when the name changes)
        match (&settings.autoloop, &self.autoloop) {
            (Some(name), Some((cur, _))) if name == cur => {}
            (Some(name), _) => {
                let ps = PreparedShow::new(crate::autoloop::autoloop(name), &self.venue);
                self.autoloop = Some((name.clone(), ps));
            }
            (None, _) => self.autoloop = None,
        }

        let mut w = [0.0f64; 2];
        let any_playing = input.decks.iter().any(|d| d.loaded && d.playing);
        for i in 0..2 {
            let d = &input.decks[i];
            // bind / drop the deck's show by load generation
            if let Some(ds) = &mut self.decks[i] {
                match ds.gen {
                    None => ds.gen = Some(d.load_gen),
                    Some(g) if g != d.load_gen => self.decks[i] = None,
                    _ => {}
                }
            }
            self.deck_light[i] = DeckLight::None;
            if !d.loaded {
                continue;
            }
            // paused decks only contribute when nothing is playing (static preview at the playhead)
            if d.playing || !any_playing {
                w[i] = d.volume.clamp(0.0, 1.0).powi(2) * xf_gain(input.crossfader.clamp(0.0, 1.0), i);
            }
            let pos = Renderer::deck_position(d, input.published_at, now);
            self.positions[i] = pos;
            let t_ms = pos * 1000.0;
            if let Some(ds) = &self.decks[i] {
                let beat = ds.show.compiled.beat_at(t_ms);
                ds.show.eval(t_ms, beat, &mut self.scratch[i]);
                self.deck_light[i] = DeckLight::Show;
            } else if let Some((_, al)) = &self.autoloop {
                // lock the loop to the deck's own grid
                let mpb = crate::show::ms_per_beat(d.bpm);
                let beat = (t_ms - d.beat_offset * 1000.0) / mpb;
                let t_auto = al.compiled.show.to_ms(beat);
                al.eval(t_auto, beat, &mut self.scratch[i]);
                self.deck_light[i] = DeckLight::Autoloop;
            } else {
                w[i] = 0.0;
            }
            if self.deck_light[i] == DeckLight::None {
                w[i] = 0.0;
            }
        }
        if settings.follow_master {
            // the louder deck wins, with hysteresis so near-equal decks don't flicker
            let other = 1 - self.master_deck;
            if w[other] > w[self.master_deck] + 0.1 || w[self.master_deck] == 0.0 {
                self.master_deck = if w[other] > w[self.master_deck] { other } else { self.master_deck };
            }
            w[1 - self.master_deck] = 0.0;
        }
        self.weights = [w[0] as f32, w[1] as f32];

        let master = if settings.blackout { 0.0 } else { settings.master.clamp(0.0, 1.0) };
        for f in 0..self.looks.len() {
            let mut inten = 0.0f32;
            let mut col = [0.0f32; 6];
            let mut cw = 0.0f32;
            for i in 0..2 {
                if w[i] <= 0.0 {
                    continue;
                }
                let l = self.scratch[i][f];
                let k = w[i] as f32 * l.intensity;
                inten += k;
                for c in 0..6 {
                    col[c] += l.color[c] * k;
                }
                cw += k;
            }
            if cw > 0.0 {
                for c in col.iter_mut() {
                    *c /= cw;
                }
            }
            self.looks[f] = Look { color: col, intensity: (inten.min(1.0)) * master };
        }
        self.write_dmx();
        &self.universes
    }

    /// Per-fixture looks → DMX bytes, through each fixture's channel layout.
    pub fn write_dmx(&mut self) {
        for (_, u) in self.universes.iter_mut() {
            u.fill(0);
        }
        for (fi, f) in self.venue.fixtures.iter().enumerate() {
            let Some(u) = self.universes.iter_mut().find(|(n, _)| *n == f.universe).map(|x| &mut x.1) else {
                continue;
            };
            let l = self.looks[fi];
            let has_dimmer = f.has(ChannelKind::Intensity);
            let scale = if has_dimmer { 1.0 } else { l.intensity };
            let byte = |v: f32| (v * scale).round().clamp(0.0, 255.0) as u8;
            for ch in &f.channels {
                let a = f.address as usize - 1 + ch.offset as usize;
                if a >= 512 {
                    continue;
                }
                u[a] = match ch.kind {
                    ChannelKind::Intensity => (l.intensity * 255.0).round().clamp(0.0, 255.0) as u8,
                    ChannelKind::Red => byte(l.color[0]),
                    ChannelKind::Green => byte(l.color[1]),
                    ChannelKind::Blue => byte(l.color[2]),
                    ChannelKind::White => byte(l.color[3]),
                    ChannelKind::Amber => byte(l.color[4]),
                    ChannelKind::Uv => byte(l.color[5]),
                    // TODO(movement/strobe hw): pan/tilt/gobo/strobe channels rest at their defaults;
                    // strobes are rendered in software (intensity gating).
                    _ => ch.default,
                };
            }
        }
    }
}
