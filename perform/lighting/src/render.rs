//! The renderer: both decks' shows (or autoloops) at their positions → mixed per-fixture looks →
//! DMX universes. Pure and allocation-free per frame after setup; the 44 Hz thread lives in
//! `system.rs`.

use std::sync::Arc;

use crate::build::Motion;
use crate::live::{Clock, DropCue, Live};
use crate::show::{CompiledShow, Look, SectionKind, Show};
use crate::venue::{ChannelKind, Venue};

/// Phase-continuous beat scaling for the chase-speed override: with factor 1 it is the identity
/// (shows stay locked to the grid); otherwise beats advance `factor` times faster, seeks jump through.
/// Back at factor 1 the moves run at up to twice or down to no speed until they are on the grid again: no light jumps.
#[derive(Clone, Copy, Debug, Default)]
pub struct ChaseClock {
    mapped: f64,
    last: f64,
    init: bool,
}

impl ChaseClock {
    /// The last mapped beat if this clock is the one that mapped `beat` (else `beat`).
    pub fn mapped_or(&self, beat: f64) -> f64 {
        if self.init && self.last == beat {
            self.mapped
        } else {
            beat
        }
    }

    pub fn map(&mut self, beat: f64, factor: f32) -> f64 {
        if factor == 1.0 || !beat.is_finite() {
            let d = beat - self.last;
            // what the moves are ahead of the grid (whole phrases of 32 beats make no difference to them)
            let ahead = (self.mapped - self.last + 16.0).rem_euclid(32.0) - 16.0;
            let left = if self.init && self.mapped != self.last && (-0.05..=4.0).contains(&d) { ahead.signum() * (ahead.abs() - d.max(0.0)).max(0.0) } else { 0.0 };
            *self = ChaseClock { mapped: beat + left, last: beat, init: true };
            return self.mapped;
        }
        if !self.init {
            *self = ChaseClock { mapped: beat, last: beat, init: true };
        }
        let d = beat - self.last;
        if d.abs() > 4.0 || d < -0.05 {
            self.mapped += d; // seek / loop jump
        } else {
            self.mapped += d * factor as f64;
        }
        self.last = beat;
        self.mapped
    }
}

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
    /// [mixlight] What the mixer does to this deck besides the fader (neutral by default).
    pub mix: DeckMix,
}

/// [mixlight] Crossfader side of a deck.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum XfSide {
    /// Decks 1 and 3 on A, 2 and 4 on B (the engine's default).
    #[default]
    ByIndex = 0,
    A = 1,
    Thru = 2,
    B = 3,
}

/// [mixlight] The rest of a deck's channel strip, as far as the source knows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeckMix {
    /// EQ gains low / mid / high, linear (1 = flat, 0 = killed).
    pub eq: [f32; 3],
    /// Filter knob, −1..1: below 0 low-pass, above 0 high-pass, 0 = off.
    pub filter: f32,
    /// Stem gains: vocals, drums, bass, instruments (1 = full, 0 = muted).
    pub stems: [f32; 4],
    pub xf_side: XfSide,
    /// Track length, seconds (0 = unknown).
    pub duration: f64,
    /// Platter speed actually playing, × normal (a brake runs it to 0, a spinback below).
    pub speed: f32,
}

impl Default for DeckMix {
    fn default() -> Self {
        DeckMix { eq: [1.0; 3], filter: 0.0, stems: [1.0; 4], xf_side: XfSide::ByIndex, duration: 0.0, speed: 1.0 }
    }
}

/// [mixlight] Decks the lights follow.
pub const DECKS: usize = crate::mix::DECKS;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MixInput {
    pub decks: [DeckInput; DECKS],
    /// 0 = A, 1 = B.
    pub crossfader: f64,
    /// Host clock (seconds) when the engine published this state; 0 = don't extrapolate.
    pub published_at: f64,
}

impl MixInput {
    /// Two decks (A, B) and the crossfader; decks C and D empty.
    pub fn two(a: DeckInput, b: DeckInput, crossfader: f64) -> MixInput {
        MixInput { decks: pad2([a, b]), crossfader, published_at: 0.0 }
    }
}

/// `[a, b]` → every deck (the rest empty).
pub fn pad2(d: [DeckInput; 2]) -> [DeckInput; DECKS] {
    std::array::from_fn(|i| if i < 2 { d[i] } else { DeckInput::default() })
}

/// A show resolved against a venue: fixture indices per group track.
#[derive(Debug)]
pub struct PreparedShow {
    pub compiled: CompiledShow,
    pub groups: Vec<Vec<usize>>,
    /// Has Build cues (movement output); false = `motion` is never called.
    pub has_build: bool,
    /// [blocks] per venue fixture: white / amber emitters (colour temperature).
    pub caps: Vec<crate::blocks::Caps>,
    /// [blocks2] section levels (Pianissimo) and the smooth-fade flag (dithering).
    pub b2: crate::blocks2::ShowExtras,
}

impl PreparedShow {
    pub fn new(show: Show, venue: &Venue) -> PreparedShow {
        let compiled = CompiledShow::new(show);
        let autoloop = compiled.show.loop_beats.is_some();
        let names: Vec<&str> = compiled.tracks.iter().map(|(g, _)| g.as_str()).collect();
        let groups = venue
            .resolve_show(&names) // [rig] a show from another rig is fitted to this one
            .into_iter()
            .map(|r| {
                if r.is_empty() && autoloop {
                    venue.resolve_group("all")
                } else {
                    r
                }
            })
            .collect();
        let has_build = compiled.show.tracks.iter().any(|t| t.cues.iter().any(|c| matches!(c.effect, Some(crate::show::Effect::Build(_)))));
        let caps = crate::blocks::Caps::of_rig(venue);
        let b2 = crate::blocks2::ShowExtras::of(&compiled.show); // [blocks2]
        PreparedShow { compiled, groups, has_build, caps, b2 }
    }

    /// Movement from active Build cues into `out` (fixtures that move only). Returns true if any.
    pub fn motion(&self, t_ms: f64, beat: f64, moves: &[bool], out: &mut [Motion]) -> bool {
        if !self.has_build {
            return false;
        }
        let t = self.compiled.local_ms(t_ms);
        let mut any = false;
        for (ti, fixtures) in self.groups.iter().enumerate() {
            if let Some(c) = self.compiled.active(ti, t) {
                if let Some(crate::show::Effect::Build(bp)) = &c.cue.effect {
                    let crate::build::CuePhase::Build { p, .. } = crate::build::cue_phase(bp, c.start, c.end, t, c.mpb) else { continue };
                    let n = fixtures.len();
                    for (j, &fi) in fixtures.iter().enumerate() {
                        if fi < out.len() && moves.get(fi).copied().unwrap_or(false) {
                            out[fi] = crate::build::build_motion(bp, p, beat, j, n);
                            any = true;
                        }
                    }
                }
            }
        }
        any
    }

    /// Evaluate at show time `t_ms` and grid beat `beat` into `out` (one look per venue fixture).
    pub fn eval(&self, t_ms: f64, beat: f64, out: &mut [Look]) {
        self.eval_masked(t_ms, beat, out, crate::blocks::LayerMask::ALL);
    }

    /// [blocks] `eval` under a Slow Accretion layer budget (masks, freeze and whites included).
    pub fn eval_masked(&self, t_ms: f64, beat: f64, out: &mut [Look], mask: crate::blocks::LayerMask) {
        crate::blocks::eval::eval_tracks(&self.compiled, &self.groups, &self.caps, t_ms, beat, out, mask);
        self.b2.apply(self.compiled.local_ms(t_ms), out); // [blocks2] section levels (no-op without)
    }
}

#[derive(Debug, PartialEq)]
pub struct Settings {
    /// Master dimmer 0..1.
    pub master: f32,
    pub blackout: bool,
    /// [mixlight] How the lights follow the decks (default: by themselves, `mix.rs`).
    pub follow: crate::mix::FollowMode,
    /// [mixlight] Pin the lead to this deck (Auto mode).
    pub hold: Option<usize>,
    /// [mixlight] The user's role per deck (Auto mode; default inferred).
    pub roles: [crate::mix::RoleChoice; DECKS],
    /// Autoloop for decks without a show; None = such decks stay dark.
    pub autoloop: Option<String>,
    /// [flash] Most whole-rig flashes a second, at the output (`flash.rs`); 0 = no limit.
    pub flash_limit: u8,
}

impl Clone for Settings {
    fn clone(&self) -> Self {
        Settings { master: self.master, blackout: self.blackout, follow: self.follow, hold: self.hold, roles: self.roles, autoloop: self.autoloop.clone(), flash_limit: self.flash_limit }
    }
    /// [perf] the render thread copies the settings every frame: reuse the autoloop name's buffer.
    fn clone_from(&mut self, src: &Self) {
        self.master = src.master;
        self.blackout = src.blackout;
        self.follow = src.follow;
        self.hold = src.hold;
        self.roles = src.roles;
        self.autoloop.clone_from(&src.autoloop);
        self.flash_limit = src.flash_limit;
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings { master: 1.0, blackout: false, follow: Default::default(), hold: None, roles: Default::default(), autoloop: Some("dynamic".into()), flash_limit: 3 }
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
    autoloop: Option<(String, Arc<PreparedShow>)>,
    pub decks: [Option<DeckShow>; DECKS],
    /// [dropsync] per deck: the deck grid a show follows, and the audio → show time warp on it.
    pub warps: [crate::dropsync::DeckWarp; DECKS],
    scratch: [Vec<Look>; DECKS],
    /// Final per-fixture looks (colour = what the emitters show at full, intensity incl. master).
    pub looks: Vec<Look>,
    pub universes: Vec<(u16, [u8; 512])>,
    pub deck_light: [DeckLight; DECKS],
    /// Mix weight per deck (0 when not contributing): Auto = the show's level in the blend
    /// (`mix.rs`), Faders = volume² × crossfader curve.
    pub weights: [f32; DECKS],
    master_deck: usize,
    /// [mixlight] The mix brain and what it decided this frame (Auto), the fixture shares.
    pub brain: crate::mix::MixBrain,
    pub mix: crate::mix::MixOut,
    shares: crate::mix::Shares,
    /// Positions (s) the decks were evaluated at, after extrapolation.
    pub positions: [f64; DECKS],
    /// [dropsync] The show time (ms) each deck's show was evaluated at (= position unless warped).
    pub show_ms: [f64; DECKS],
    /// Overrides, scenes / cue stacks, fog (live.rs).
    pub live: Live,
    /// Per deck + scenes: chase-speed beat mapping.
    chase: [ChaseClock; DECKS + 1],
    /// The live beat clock (leading deck, else free-running).
    pub clock: Clock,
    last_now: Option<f64>,
    /// Per-fixture movement this frame (Build: shows and live); NaN = channels at rest.
    pub motion: Vec<Motion>,
    motion_dirty: bool,
    /// Fixtures with pan/tilt or an effect motor (movers, derbies): the only ones Build moves.
    pub moves: Vec<bool>,
    /// [pixels] per-cell looks of pixel fixtures, live pixel triggers (`pixels/render.rs`).
    pub px: crate::pixels::RenderPx,
    /// [blocks2] colour calibration per fixture type + low-level dithering (`blocks2/output.rs`).
    pub tuning: crate::blocks2::output::OutputTuning,
    /// [energy] the global level (High / Low) and each deck's crossfade to its Low variant (`energy/live.rs`).
    pub energy: crate::energy::live::EnergyLive,
    /// [colorsets] the night's colour theme: which variant of its show each deck plays (`colorsets/live.rs`).
    pub theme: crate::colorsets::live::ThemeLive,
    /// The deck (and its load) that led while the room could hear it.
    last_heard: Option<(usize, u64)>,
    /// [flash] the photosensitivity limit on everything above, last before the bytes (`flash.rs`).
    pub flash: crate::flash::FlashLimiter,
}

/// A deck's gain (volume and crossfader) from which the room hears it.
const HEARD: f64 = 0.003;

fn moving(f: &crate::venue::Fixture) -> bool {
    f.has(ChannelKind::Pan) || f.has(ChannelKind::Tilt) || f.kind == "effect" || f.kind == "mover"
}

impl Renderer {
    pub fn new(venue: Venue) -> Renderer {
        let n = venue.fixtures.len();
        let universes = venue.universes().into_iter().map(|u| (u, [0u8; 512])).collect();
        let live = Live::new(n, &venue);
        let moves = venue.fixtures.iter().map(moving).collect();
        let tuning = crate::blocks2::output::OutputTuning::new(&venue); // [blocks2]
        let shares = crate::mix::Shares::new(&venue);
        Renderer {
            energy: Default::default(), // [energy]
            theme: Default::default(),  // [colorsets]
            tuning,
            motion: vec![Motion::NONE; n],
            motion_dirty: false,
            moves,
            flash: crate::flash::FlashLimiter::new(&crate::pixels::PixelMap::new(&venue), &venue), // [flash]
            px: crate::pixels::RenderPx::new(&venue),
            live,
            chase: [ChaseClock::default(); DECKS + 1],
            clock: Clock { beat: 0.0, bpm: 120.0, deck: -1 },
            last_now: None,
            venue,
            autoloop: None,
            decks: Default::default(),
            warps: Default::default(), // [dropsync]
            shares,
            brain: crate::mix::MixBrain::new(),
            mix: Default::default(),
            scratch: std::array::from_fn(|_| vec![Look::DARK; n]),
            looks: vec![Look::DARK; n],
            universes,
            deck_light: [DeckLight::None; DECKS],
            weights: [0.0; DECKS],
            master_deck: 0,
            positions: [0.0; DECKS],
            show_ms: [0.0; DECKS], // [dropsync]
            last_heard: None,
        }
    }

    /// Swap the venue (venue editor applied live): deck shows, autoloop and live state are
    /// re-resolved against it. Allocates; called only on a venue change.
    pub fn set_venue(&mut self, venue: Venue) {
        let n = venue.fixtures.len();
        for d in self.decks.iter_mut().flatten() {
            d.show = Arc::new(PreparedShow::new(d.show.compiled.show.clone(), &venue));
        }
        self.autoloop = None;
        self.scratch = std::array::from_fn(|_| vec![Look::DARK; n]);
        self.shares = crate::mix::Shares::new(&venue);
        self.looks = vec![Look::DARK; n];
        self.motion = vec![Motion::NONE; n];
        self.moves = venue.fixtures.iter().map(moving).collect();
        let dither = self.tuning.dither; // [blocks2]
        self.tuning = crate::blocks2::output::OutputTuning::new(&venue);
        self.tuning.dither = dither;
        self.universes = venue.universes().into_iter().map(|u| (u, [0u8; 512])).collect();
        self.live.rebind(&venue);
        self.px.rebind(&venue); // [pixels]
        self.flash = crate::flash::FlashLimiter::new(&self.px.map, &venue); // [flash]
        self.energy.reset(); // [energy]
        self.theme.rebind(&venue); // [colorsets] the rig stays in the night's colours
        self.venue = venue;
    }

    /// Apply a live command (render thread).
    pub fn command(&mut self, cmd: crate::live::LiveCmd, now: f64) {
        if let crate::live::LiveCmd::Pixel(c) = cmd {
            self.px.live.command(c, &self.venue); // [pixels]
            return;
        }
        self.live.command(cmd, &self.venue, now);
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
                self.autoloop = Some((name.clone(), Arc::new(ps)));
            }
            (None, _) => self.autoloop = None,
        }

        let factor = self.live.chase_factor();
        // [blocks] Slow Accretion: the set clock's layer budget (ALL when disarmed)
        let layer_mask = self.live.layer_mask(now, input.decks.iter().any(|d| d.loaded && d.playing));
        let mut beats = [f64::NAN; DECKS];
        let mut bpms = [0.0f64; DECKS];
        let mut w = [0.0f64; DECKS];
        let mut facts = [crate::mix::DeckFacts::default(); DECKS];
        let cf = input.crossfader.clamp(0.0, 1.0);
        let any_playing = input.decks.iter().any(|d| d.loaded && d.playing);
        // The song the room heard last is paused and what still runs is silent: the lights stay on that song. (Only
        // that one: a fader cut on a playing deck must not flash up whatever waits, cued, on another.)
        let heard = |i: usize| {
            let d = &input.decks[i];
            d.loaded && d.volume.clamp(0.0, 1.0).powi(2) * crate::mix::xf_gain(cf, d.mix.xf_side, i) as f64 > HEARD
        };
        let sounding = (0..DECKS).any(|i| input.decks[i].playing && heard(i));
        let stopped = self.last_heard.filter(|&(i, gen)| !sounding && input.decks[i].load_gen == gen && !input.decks[i].playing && heard(i)).map(|(i, _)| i);
        let dt = self.last_now.map(|t| (now - t).clamp(0.0, 0.25)).unwrap_or(0.0);
        self.last_now = Some(now);
        // pass 1: where every deck is (position, show time, beat) and what the mixer lets through
        let mut t_show = [0.0f64; DECKS];
        for i in 0..DECKS {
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
            self.px.deck_idle(i); // [pixels]
            if !d.loaded {
                continue;
            }
            let pos = Renderer::deck_position(d, input.published_at, now);
            self.positions[i] = pos;
            self.show_ms[i] = pos * 1000.0; // [dropsync]
            let t_ms = pos * 1000.0;
            if let Some(ds) = &self.decks[i] {
                // [dropsync] audio time → show time on the deck's grid (identity without one)
                let t_ms = self.warps[i].map(&ds.show.compiled.show, Arc::as_ptr(&ds.show) as usize, d.load_gen, t_ms);
                self.show_ms[i] = t_ms;
                beats[i] = ds.show.compiled.beat_at(t_ms);
                bpms[i] = ds.show.compiled.show.meta.bpm;
                self.deck_light[i] = DeckLight::Show;
            } else if self.autoloop.is_some() {
                // lock the loop to the deck's own grid
                let mpb = crate::show::ms_per_beat(d.bpm);
                beats[i] = (t_ms - d.beat_offset * 1000.0) / mpb;
                bpms[i] = d.bpm;
                self.deck_light[i] = DeckLight::Autoloop;
            }
            t_show[i] = self.show_ms[i];
            // paused decks only contribute when nothing is playing (static preview at the playhead)
            let active = self.deck_light[i] != DeckLight::None && (d.playing || !any_playing || stopped == Some(i));
            let xf = crate::mix::xf_gain(cf, d.mix.xf_side, i);
            facts[i] = crate::mix::DeckFacts::of(d, xf, active, beats[i]);
            // what the track is doing there: the show's section (its kind and energy)
            match &self.decks[i] {
                Some(ds) => {
                    let show = &ds.show.compiled.show;
                    let t = self.show_ms[i];
                    let sec = show.sections.iter().find(|s| t >= show.to_ms(s.start) && t < show.to_ms(s.end));
                    facts[i].has_show = true;
                    facts[i].content = crate::mix::section_content(sec.map(|s| s.kind));
                    facts[i].energy = sec.map(|s| if s.energy > 0.0 { s.energy.clamp(0.2, 1.0) } else { crate::mix::section_energy(s.kind) }).unwrap_or(0.6);
                }
                None => facts[i].energy = 0.5,
            }
            if active {
                w[i] = d.volume.clamp(0.0, 1.0).powi(2) * xf as f64; // Faders / Loudest
            }
        }
        // [mixlight] who leads, who blends in, who pulses on top
        use crate::mix::FollowMode;
        let blend = match settings.follow {
            FollowMode::Auto => {
                self.mix = self.brain.step(&facts, dt, &settings.roles, settings.hold);
                for i in 0..DECKS {
                    w[i] = self.mix.w[i] as f64;
                }
                crate::mix::Blend::of(&self.mix)
            }
            mode => {
                if mode == FollowMode::Loudest {
                    // the louder deck wins, with hysteresis so near-equal decks don't flicker
                    let m = self.master_deck;
                    let mut best = m;
                    for i in 0..DECKS {
                        if w[i] > w[best] {
                            best = i;
                        }
                    }
                    if best != m && (w[best] > w[m] + 0.1 || w[m] == 0.0) {
                        self.master_deck = best;
                    }
                    for i in 0..DECKS {
                        if i != self.master_deck {
                            w[i] = 0.0;
                        }
                    }
                }
                self.mix = Default::default();
                crate::mix::Blend::weighted(std::array::from_fn(|i| w[i] as f32))
            }
        };
        self.weights = std::array::from_fn(|i| w[i] as f32);

        // the leading deck: Auto = the brain's lead; else the heaviest playing deck
        let mut lead: Option<usize> = None;
        if blend.auto {
            lead = usize::try_from(self.mix.lead).ok().filter(|&i| input.decks[i].loaded && input.decks[i].playing && beats[i].is_finite());
        }
        if lead.is_none() {
            for i in 0..DECKS {
                let d = &input.decks[i];
                if d.loaded && d.playing && beats[i].is_finite() && lead.map(|l| w[i] > w[l]).unwrap_or(true) {
                    lead = Some(i);
                }
            }
        }
        if let Some(i) = lead.filter(|&i| heard(i)) {
            self.last_heard = Some((i, input.decks[i].load_gen));
        }
        self.live.lead_heard = lead.is_some_and(heard);
        // live beat clock: the leading deck, else free-running at the last tempo
        match lead {
            Some(i) => {
                let bpm = if bpms[i] > 0.0 { bpms[i] } else { 120.0 };
                let rate = if input.decks[i].rate > 0.0 { input.decks[i].rate } else { 1.0 };
                self.clock = Clock { beat: beats[i], bpm: bpm * rate, deck: i as i32 };
            }
            None => {
                let bpm = if self.clock.bpm > 0.0 { self.clock.bpm } else { 120.0 };
                self.clock = Clock { beat: self.clock.beat + dt * bpm / 60.0, bpm, deck: -1 };
            }
        }

        // pass 2: evaluate the shows that contribute
        for i in 0..DECKS {
            // [colorsets] the deck's variant in the night's theme (pointer compares; every loaded deck,
            // so one about to come in has its variant ready)
            let src = match &self.decks[i] {
                Some(ds) => Some(&ds.show),
                None if input.decks[i].loaded || w[i] > 0.0 => self.autoloop.as_ref().map(|(_, al)| al),
                None => None,
            };
            let themed = src.and_then(|s| self.theme.pick(i, s, &self.venue));
            if w[i] <= 0.0 {
                continue;
            }
            let mb = self.chase[i].map(beats[i], factor);
            let bpm = bpms[i] * input.decks[i].rate;
            if let Some(ds) = &self.decks[i] {
                let show = themed.as_ref().map(|t| &t.0).unwrap_or(&ds.show);
                if let Some((h, l)) = &themed {
                    self.energy.provide(i, h, l); // [colorsets] the variant's own Low
                }
                show.eval_masked(t_show[i], mb, &mut self.scratch[i], layer_mask);
                self.px.eval_deck(i, show, t_show[i], mb, &mut self.scratch[i]); // [pixels]
                self.energy.deck_show(i, show, &self.venue, t_show[i], mb, layer_mask, bpm, now, &mut self.scratch[i], &mut self.px); // [energy] towards the show's Low (nothing at High)
                self.theme.fade(i, t_show[i], mb, layer_mask, bpm, now, self.energy.mix(i) >= 0.5, &mut self.scratch[i], &mut self.px); // [colorsets]
            } else if let Some((_, al)) = &self.autoloop {
                let al = themed.as_ref().map(|t| &t.0).unwrap_or(al);
                let t_auto = al.compiled.show.to_ms(mb);
                al.eval_masked(t_auto, mb, &mut self.scratch[i], layer_mask);
                self.px.eval_deck(i, al, t_auto, mb, &mut self.scratch[i]); // [pixels]
                if let Some(name) = &settings.autoloop {
                    let key = match &al.compiled.show.theme {
                        Some(t) => format!("{name}|{}", t.key),
                        None => name.clone(),
                    };
                    self.energy.deck_autoloop(i, &key, &al.compiled.show, &self.venue, t_auto, mb, layer_mask, bpm, now, &mut self.scratch[i], &mut self.px); // [energy]
                }
                self.theme.fade(i, t_auto, mb, layer_mask, bpm, now, self.energy.mix(i) >= 0.5, &mut self.scratch[i], &mut self.px); // [colorsets]
            }
        }

        let mut blend = blend;
        if blend.auto && blend.layer.iter().any(|&l| l) && blend.lead >= 0 && w[blend.lead as usize] > 0.0 {
            // the lead frame's mean colour: what a layer's pulse wears on a dark fixture
            let mut col = [0.0f32; 6];
            let mut k = 0.0f32;
            for l in &self.scratch[blend.lead as usize] {
                k += l.intensity;
                for c in 0..6 {
                    col[c] += l.color[c] * l.intensity;
                }
            }
            if k > 0.0 {
                blend.tint = col.map(|c| c / k);
            }
        }
        let share = if blend.auto { self.mix.share } else { 0.0 };
        for f in 0..self.looks.len() {
            let scratch = &self.scratch;
            self.looks[f] = blend.mix(self.shares.own(f, share), |i| scratch[i][f]);
        }
        // [pixels] decks' cells mixed like the looks; remember the looks before the live layer
        self.px.mix(&blend, &self.shares, share, &self.scratch);
        self.px.before_live(&self.looks);
        // movement (Build cues of the leading deck's show)
        if self.motion_dirty {
            self.motion.fill(Motion::NONE);
            self.motion_dirty = false;
        }
        if let Some(i) = lead {
            if let Some(ds) = &self.decks[i] {
                let t_ms = self.show_ms[i]; // [dropsync]
                let b = self.chase[i].mapped_or(beats[i]);
                self.motion_dirty |= ds.show.motion(t_ms, b, &self.moves, &mut self.motion);
            }
        }
        if !self.live.idle() {
            let drop = if self.live.wants_drops() { self.next_drop(input, lead) } else { None };
            let scene_beat = self.chase[DECKS].map(self.clock.beat, factor);
            let clock = self.clock;
            self.motion_dirty |= self.live.apply(&mut self.looks, now, clock, scene_beat, drop.as_ref(), &self.venue, &self.moves, &mut self.motion);
        }
        let master = if settings.blackout { 0.0 } else { settings.master.clamp(0.0, 1.0) };
        if master < 1.0 {
            for l in self.looks.iter_mut() {
                l.intensity *= master;
            }
        }
        // [pixels] live / master changes onto the cells, live Build fill meter, live pixel triggers
        let build = self.live.build_level();
        self.px.finish(&mut self.looks, self.clock, now, master, build, self.live.active_scheme());
        // [flash] nothing after this changes a light
        let cut = master == 0.0 || self.live.blacked_out(self.looks.len());
        self.flash.apply(&mut self.looks, &mut self.px, self.clock.beat, self.clock.bpm, now, settings.flash_limit, cut);
        // [blocks2] dither low levels while a show that asks for smooth fades contributes
        self.tuning.smooth_show = (0..DECKS).any(|i| w[i] > 0.0 && self.deck_light[i] == DeckLight::Show && self.decks[i].as_ref().is_some_and(|d| d.show.b2.smooth));
        self.tuning.next_frame();
        self.write_dmx();
        &self.universes
    }

    /// The next drop section of the leading deck's show (fog before drop).
    fn next_drop(&self, input: &MixInput, lead: Option<usize>) -> Option<DropCue> {
        let i = lead?;
        let ds = self.decks[i].as_ref()?;
        let show = &ds.show.compiled.show;
        let pos_ms = self.show_ms[i]; // [dropsync] show time: the drop comes when the show reaches it
        let rate = if input.decks[i].rate > 0.0 { input.decks[i].rate } else { 1.0 };
        let (si, sec) = show.sections.iter().enumerate().find(|(_, s)| s.kind == SectionKind::Drop && show.to_ms(s.start) > pos_ms)?;
        let drop_ms = show.to_ms(sec.start);
        let bpm = if show.meta.bpm > 0.0 { show.meta.bpm } else { 120.0 };
        let lead_ms = self.live.fog_settings().before_drop_beats as f64 * 60000.0 / (bpm * rate);
        Some(DropCue { deck: i, load_gen: ds.gen.unwrap_or(0), section: si, drop_ms, in_ms: (drop_ms - pos_ms) / rate, lead_ms })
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
            // [blocks2] dithered bytes (plain rounding unless dithering is on)
            let tuning = &self.tuning;
            let byte = |v: f32, k: usize| tuning.byte(fi, k, v * scale);
            let l0 = l;
            for ch in &f.channels {
                let a = f.address as usize - 1 + ch.offset as usize;
                if a >= 512 {
                    continue;
                }
                let cell = if f.flip && ch.cell < f.cells { f.cells - 1 - ch.cell } else { ch.cell }; // [spatial] upside-down bar
                let l = self.px.cell_look(fi, cell, l0); // [pixels] this channel's cell (= l0 unless pixel-mapped)
                // [blocks2] calibrated colour: W/A folded into RGB-only fixtures, profile matrix (identity by default)
                let l = Look { color: tuning.colour(fi, l.color), intensity: l.intensity };
                u[a] = match ch.kind {
                    ChannelKind::Intensity => tuning.byte(fi, 6, l.intensity * 255.0),
                    ChannelKind::Red => byte(l.color[0], 0),
                    ChannelKind::Green => byte(l.color[1], 1),
                    ChannelKind::Blue => byte(l.color[2], 2),
                    ChannelKind::White => byte(l.color[3], 3),
                    ChannelKind::Amber => byte(l.color[4], 4),
                    ChannelKind::Uv => byte(l.color[5], 5),
                    ChannelKind::Pan | ChannelKind::Tilt | ChannelKind::FunctionSpeed if !self.motion[fi].is_none() => {
                        let m = self.motion[fi];
                        let off = |v: f32| (ch.default as f32 + v * 127.0).round().clamp(0.0, 255.0) as u8;
                        match ch.kind {
                            ChannelKind::Pan if m.pan.is_finite() => off(m.pan),
                            ChannelKind::Tilt if m.tilt.is_finite() => off(m.tilt),
                            ChannelKind::FunctionSpeed if m.spin.is_finite() => (m.spin * 255.0).round().clamp(0.0, 255.0) as u8,
                            _ => ch.default,
                        }
                    }
                    // fog: only the fog controller drives it (not shows, master or blackout)
                    ChannelKind::Fog => (self.live.fog_level * 255.0).round().clamp(0.0, 255.0) as u8,
                    // TODO(movement/strobe hw): pan/tilt/gobo/strobe channels rest at their defaults;
                    // strobes are rendered in software (intensity gating).
                    _ => ch.default,
                };
            }
        }
    }
}
