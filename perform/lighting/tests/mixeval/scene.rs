//! Scenario format (tests/mixscenes/*.json), loader, and the frame synthesiser.
//!
//! A scenario is a few decks with a track each and keyframed controls. Times are in bars of the
//! mix tempo (`bpm`, 4/4); every deck is tempo-matched to it. A curve is a list of keys
//! `[bar, value]` (linear from the previous key) or `[bar, value, "cut"]` (hold the previous
//! value, jump at `bar`). Before the first key a curve holds the first value.
//!
//! ```json
//! { "name": "bass_swap_16", "about": "…", "bpm": 126, "bars": 48,
//!   "crossfader": [[0, 0.5]],
//!   "decks": [
//!     { "deck": 0, "role": "main",
//!       "track": { "kind": "track", "sections": [["drop", 0], ["outro", 32]] },
//!       "at": 0, "from": 64, "stop": 40,
//!       "fader": [[0, 1], [32, 1], [40, 0]], "eq_low": [[0, 0.5], [24, 0, "cut"]] } ] }
//! ```
//!
//! Deck fields: `deck` 0..3; `role` main | layer (drums, loops, samples, acapellas: the DJ's
//! intent, the one hand label); `track` {kind: track | drumloop | oneshot | acapella, sections:
//! [[kind, track bar]… or [kind, track bar, [low, mid, high]]…], show: bool}; `at` (mix bar the deck starts), `from` (track bar it
//! starts from), `stop` (mix bar it is paused); `hits` [[bar, beats]…] (one-shots: re-cue to
//! `from` and play that long; replaces at/stop); curves `fader`, `trim`, `eq_low`, `eq_mid`,
//! `eq_high`, `filter`, `speed`, `stems.{vocals,drums,bass,inst}`; step curves `loop` (beats, 0
//! off), `pfl`, `echo`; `xf` a | b | thru (default: the engine's, decks 1/3 A, 2/4 B).

use super::*;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    #[default]
    Main,
    Layer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    #[default]
    Track,
    Drumloop,
    Oneshot,
    Acapella,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Key {
    Lin(f64, f64),
    Mode(f64, f64, String),
}

impl Key {
    fn bar(&self) -> f64 {
        match self {
            Key::Lin(b, _) | Key::Mode(b, _, _) => *b,
        }
    }
    fn val(&self) -> f64 {
        match self {
            Key::Lin(_, v) | Key::Mode(_, v, _) => *v,
        }
    }
    fn cut(&self) -> bool {
        matches!(self, Key::Mode(_, _, m) if m == "cut")
    }
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(transparent)]
pub struct Curve(pub Vec<Key>);

impl Curve {
    pub fn at(&self, bar: f64, default: f64) -> f64 {
        let k = &self.0;
        if k.is_empty() {
            return default;
        }
        if bar < k[0].bar() {
            return k[0].val();
        }
        let mut i = 0;
        while i + 1 < k.len() && k[i + 1].bar() <= bar {
            i += 1;
        }
        if i + 1 == k.len() {
            return k[i].val();
        }
        let (a, b) = (&k[i], &k[i + 1]);
        if b.cut() || b.bar() <= a.bar() {
            a.val()
        } else {
            a.val() + (b.val() - a.val()) * (bar - a.bar()) / (b.bar() - a.bar())
        }
    }
    /// Step curve: the value of the last key at or before `bar`.
    pub fn step(&self, bar: f64, default: f64) -> f64 {
        self.0.iter().take_while(|k| k.bar() <= bar).last().map(|k| k.val()).unwrap_or(default)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum SectionSpec {
    Plain(Sec, f64),
    Bands(Sec, f64, [f64; 3]),
}

impl SectionSpec {
    fn parts(&self) -> (Sec, f64, Option<[f64; 3]>) {
        match *self {
            SectionSpec::Plain(s, b) => (s, b, None),
            SectionSpec::Bands(s, b, c) => (s, b, Some(c)),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct TrackSpec {
    #[serde(default)]
    pub kind: TrackKind,
    /// [[kind, track bar]…] or [[kind, track bar, [low, mid, high]]…] (content that differs from
    /// the usual for that kind of section), sorted. Empty: one "other" section.
    #[serde(default)]
    pub sections: Vec<SectionSpec>,
    /// How far the real track is from what its analysis says, per band (× content; the policy
    /// is not told). Set by [`jittered`]; none = the analysis is exact.
    pub tilt: Option<[f64; 3]>,
    /// Has a generated show (default: only `track`).
    pub show: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct StemCurves {
    #[serde(default)]
    pub vocals: Curve,
    #[serde(default)]
    pub drums: Curve,
    #[serde(default)]
    pub bass: Curve,
    #[serde(default)]
    pub inst: Curve,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeckSpec {
    pub deck: usize,
    #[serde(default)]
    pub role: Role,
    #[serde(default)]
    pub track: TrackSpec,
    #[serde(default)]
    pub at: f64,
    #[serde(default)]
    pub from: f64,
    pub stop: Option<f64>,
    #[serde(default)]
    pub hits: Vec<(f64, f64)>,
    #[serde(default)]
    pub fader: Curve,
    #[serde(default)]
    pub trim: Curve,
    #[serde(default)]
    pub eq_low: Curve,
    #[serde(default)]
    pub eq_mid: Curve,
    #[serde(default)]
    pub eq_high: Curve,
    #[serde(default)]
    pub filter: Curve,
    #[serde(default)]
    pub speed: Curve,
    #[serde(default)]
    pub stems: StemCurves,
    #[serde(default, rename = "loop")]
    pub loop_: Curve,
    #[serde(default)]
    pub pfl: Curve,
    #[serde(default)]
    pub echo: Curve,
    pub xf: Option<XfSide>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    pub name: String,
    pub about: String,
    pub bpm: f64,
    pub bars: f64,
    #[serde(default)]
    pub crossfader: Curve,
    pub decks: Vec<DeckSpec>,
}

/// What one deck puts into the room at one frame (the audio model's answer; hidden from policies).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeckAudio {
    /// Amplitude per band (low, mid, high) after everything, including an echo tail.
    pub band: [f64; 3],
    /// Mixer gain on this deck's content (content-weighted over the bands; 1 = untouched).
    pub gain: f64,
    /// Perceived presence 0..1 (gain^0.6: loudness doubles per 10 dB).
    pub audib: f64,
    /// The show's intensity at the playhead (same as `DeckFrame::energy`).
    pub energy: f64,
}

/// A scenario sampled at [`FPS`]: the frames a policy sees and the audio behind them.
pub struct Rendered {
    pub frames: Vec<MixFrame>,
    pub audio: Vec<[DeckAudio; DECKS]>,
    pub roles: [Role; DECKS],
    pub bpm: f64,
}

/// Content per band (low, mid, high) and show intensity of a section of a full track.
pub fn section_content(kind: TrackKind, sec: Sec) -> ([f64; 3], f64) {
    match kind {
        TrackKind::Drumloop => ([0.8, 0.25, 0.7], 0.5),
        TrackKind::Oneshot => ([0.3, 0.7, 0.6], 0.5),
        TrackKind::Acapella => ([0.0, 0.8, 0.35], 0.4),
        TrackKind::Track => match sec {
            Sec::Intro | Sec::Outro => ([0.8, 0.3, 0.5], 0.45),
            Sec::Verse => ([0.8, 0.6, 0.5], 0.6),
            Sec::Chorus => ([0.9, 0.8, 0.7], 0.8),
            Sec::Build => ([0.25, 0.8, 0.9], 0.7),
            Sec::Drop => ([1.0, 0.85, 0.8], 1.0),
            Sec::Break => ([0.1, 0.7, 0.4], 0.3),
            Sec::Bridge => ([0.5, 0.6, 0.5], 0.5),
            Sec::Other => ([0.7, 0.6, 0.6], 0.6),
        },
    }
}

/// Share of each band that each stem carries (rows: low, mid, high; columns: vocals, drums, bass, inst).
pub const STEM_SHARE: [[f64; 4]; 3] = [[0.0, 0.45, 0.55, 0.0], [0.3, 0.2, 0.1, 0.4], [0.1, 0.55, 0.0, 0.35]];
/// Weight of each band in perceived loudness (dance music: the lows carry half of it).
pub const LOUD_W: [f64; 3] = [0.5, 0.3, 0.2];
/// Echo tail half-life, beats.
pub const ECHO_HALF_LIFE: f64 = 1.5;

fn q7(v: f64) -> f64 {
    (v.clamp(0.0, 1.0) * 127.0).round() / 127.0
}
/// Knobs with a centre detent: 7-bit, but 0.5 stays 0.5.
fn q7c(v: f64) -> f64 {
    if (v - 0.5).abs() < 1e-9 {
        0.5
    } else {
        q7(v)
    }
}

impl Scene {
    pub fn parse(json: &str) -> Result<Scene, String> {
        let s: Scene = serde_json::from_str(json).map_err(|e| e.to_string())?;
        for d in &s.decks {
            if d.deck >= DECKS {
                return Err(format!("{}: deck {} out of range", s.name, d.deck));
            }
        }
        Ok(s)
    }

    pub fn beat_s(&self) -> f64 {
        60.0 / self.bpm
    }

    /// Sample the scenario: frames for the policy, audio for the truth.
    pub fn render(&self, hints: bool) -> Rendered {
        let dt = 1.0 / FPS;
        let n = (self.bars * 4.0 * self.beat_s() / dt).ceil() as usize;
        let blank = DeckFrame {
            loaded: false,
            playing: false,
            position: 0.0,
            beat: 0.0,
            bpm: self.bpm,
            rate: 1.0,
            speed: 0.0,
            fader: 0.0,
            trim: 0.5,
            eq: [0.5; 3],
            filter: 0.5,
            stems: [1.0; 4],
            pfl: false,
            xf_assign: XfSide::Thru,
            loop_beats: 0.0,
            echo: false,
            has_show: false,
            section: Sec::Other,
            bands: [0.0; 3],
            energy: 0.0,
            next_section: None,
            hint: Hint::Auto,
        };
        let mut frames = Vec::with_capacity(n);
        let mut audio = Vec::with_capacity(n);
        let mut roles = [Role::Main; DECKS];
        // per-deck running state: track beat, loop (start, len), echo tail, next hit
        struct St {
            beat: f64,
            lp: Option<(f64, f64)>,
            tail: [f64; 3],
            was_playing: bool,
            hit: usize,
        }
        let mut st: Vec<St> = self.decks.iter().map(|d| St { beat: d.from * 4.0, lp: None, tail: [0.0; 3], was_playing: false, hit: 0 }).collect();
        for d in &self.decks {
            roles[d.deck] = d.role;
        }
        let decay = 0.5f64.powf(dt / (ECHO_HALF_LIFE * self.beat_s()));
        for f in 0..n {
            let t = f as f64 * dt;
            let bar = t / (4.0 * self.beat_s());
            let cf = q7c(self.crossfader.at(bar, 0.5));
            let mut df = [blank; DECKS];
            let mut da = [DeckAudio::default(); DECKS];
            for (i, d) in self.decks.iter().enumerate() {
                let s = &mut st[i];
                // transport
                let mut playing = bar >= d.at && d.stop.map(|e| bar < e).unwrap_or(true);
                if !d.hits.is_empty() {
                    playing = false;
                    for (h, &(hb, len)) in d.hits.iter().enumerate() {
                        if bar >= hb && bar < hb + len / 4.0 {
                            playing = true;
                            if !s.was_playing || s.hit != h {
                                s.beat = d.from * 4.0 + (bar - hb) * 4.0;
                                s.hit = h;
                            }
                        }
                    }
                }
                let speed = if playing { d.speed.at(bar, 1.0) } else { 0.0 };
                if playing && s.was_playing {
                    s.beat += dt / self.beat_s() * speed;
                }
                s.was_playing = playing;
                let lb = d.loop_.step(bar, 0.0);
                if lb > 0.0 {
                    let start = match s.lp {
                        Some((st0, _)) => st0,
                        None => (s.beat / lb.min(1.0)).round() * lb.min(1.0),
                    };
                    s.lp = Some((start, lb));
                    if s.beat >= start + lb {
                        s.beat = start + (s.beat - start) % lb;
                    }
                } else {
                    s.lp = None;
                }
                // track
                let kind = d.track.kind;
                let tbar = s.beat / 4.0;
                let mut section = Sec::Other;
                let mut next = None;
                let mut bands = None;
                for (j, s) in d.track.sections.iter().enumerate() {
                    let (sec, b, c) = s.parts();
                    if b <= tbar || j == 0 {
                        section = sec;
                        bands = c;
                        next = d.track.sections.get(j + 1).map(|n| (n.parts().0, (n.parts().1 - tbar) * 4.0));
                    }
                }
                let (table, energy) = section_content(kind, section);
                let known = bands.unwrap_or(table);
                let tilt = d.track.tilt.unwrap_or([1.0; 3]);
                let content = [known[0] * tilt[0], known[1] * tilt[1], known[2] * tilt[2]];
                // controls
                let fader = q7(d.fader.at(bar, 1.0));
                let trim = q7c(d.trim.at(bar, 0.5));
                let eq = [q7c(d.eq_low.at(bar, 0.5)), q7c(d.eq_mid.at(bar, 0.5)), q7c(d.eq_high.at(bar, 0.5))];
                let filter = q7c(d.filter.at(bar, 0.5));
                let stems = [q7(d.stems.vocals.at(bar, 1.0)), q7(d.stems.drums.at(bar, 1.0)), q7(d.stems.bass.at(bar, 1.0)), q7(d.stems.inst.at(bar, 1.0))];
                let xf = d.xf.unwrap_or(if d.deck % 2 == 0 { XfSide::A } else { XfSide::B });
                let echo = d.echo.step(bar, 0.0) > 0.5;
                // audio
                let chan = fader_gain(fader) * trim_gain(trim) * xf_gain(cf, xf) * speed.abs().min(1.0);
                let fg = filter_gain(filter);
                let (mut num, mut den) = (0.0, 0.0);
                let mut band = [0.0; 3];
                for b in 0..3 {
                    let stem = if kind == TrackKind::Track { (0..4).map(|k| STEM_SHARE[b][k] * stems[k]).sum::<f64>() } else { 1.0 };
                    let g = if playing { chan * eq_gain(eq[b]) * fg[b] * stem } else { 0.0 };
                    let direct = g * content[b];
                    s.tail[b] = if echo { direct.max(s.tail[b] * decay) } else { direct };
                    band[b] = s.tail[b];
                    num += LOUD_W[b] * band[b];
                    den += LOUD_W[b] * content[b];
                }
                let gain = if den > 0.0 { num / den } else { 0.0 };
                da[d.deck] = DeckAudio { band, gain, audib: gain.powf(0.6).min(1.0), energy };
                df[d.deck] = DeckFrame {
                    loaded: true,
                    playing,
                    position: s.beat * self.beat_s(),
                    beat: s.beat,
                    bpm: self.bpm,
                    rate: 1.0,
                    speed,
                    fader,
                    trim,
                    eq,
                    filter,
                    stems,
                    pfl: d.pfl.step(bar, 0.0) > 0.5,
                    xf_assign: xf,
                    loop_beats: lb,
                    echo,
                    has_show: d.track.show.unwrap_or(kind == TrackKind::Track),
                    section,
                    bands: known,
                    energy,
                    next_section: next,
                    hint: if hints && d.role == Role::Layer { Hint::Layer } else { Hint::Auto },
                };
            }
            frames.push(MixFrame { t, dt, decks: df, crossfader: cf });
            audio.push(da);
        }
        Rendered { frames, audio, roles, bpm: self.bpm }
    }
}

macro_rules! scenes {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_str!(concat!("../mixscenes/", $name, ".json")))),*]
    };
}

/// The scenario files, embedded: (file stem, JSON).
pub const FILES: &[(&str, &str)] = scenes![
    "bass_swap_16",
    "bass_swap_gradual",
    "lows_in_cut_out",
    "long_blend_32",
    "quick_cut_phrase",
    "echo_out",
    "filter_out",
    "break_into_drop",
    "double_bass_mistake",
    "drum_loop_deck3",
    "samples_deck4",
    "acapella_over",
    "vocal_stem_swap",
    "headphone_cue",
    "forgot_crossfader",
    "crossfader_cut",
    "spinback",
    "brake_drop",
    "goofy_loop_roll_build",
    "goofy_fader_chops",
    "goofy_decks_3_4",
    "goofy_loop_bridge",
    "goofy_three_way",
    "goofy_layer_on_deck2",
    "bass_swap_pad_intro",
    "goofy_sub_break",
];

/// Every scenario of the corpus.
pub fn corpus() -> Vec<Scene> {
    FILES
        .iter()
        .map(|(n, j)| {
            let s = Scene::parse(j).unwrap_or_else(|e| panic!("mixscenes/{n}.json: {e}"));
            assert_eq!(&s.name, n, "mixscenes/{n}.json: name must match the file");
            s
        })
        .collect()
}

/// A human-played variant: every curve key moves by up to ±¼ beat and every value that is not
/// on a stop or detent (0, 0.5, 1) by up to ±0.03, and every track's real content is up to ±20 %
/// per band off what its analysis says (`TrackSpec::tilt`). Transport (at / stop / hits / loops) stays
/// quantized. Deterministic in `seed`.
pub fn jittered(scene: &Scene, seed: u64) -> Scene {
    let mut s = scene.clone();
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
    let mut rnd = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    };
    let jit = |c: &mut Curve, rnd: &mut dyn FnMut() -> f64| {
        let mut last = f64::NEG_INFINITY;
        for k in c.0.iter_mut() {
            let (b, v, cut) = (k.bar(), k.val(), k.cut());
            let nb = if b <= 0.0 { b } else { (b + rnd() / 16.0).max(last) };
            let nv = if v == 0.0 || v == 0.5 || v == 1.0 { v } else { (v + 0.03 * rnd()).clamp(0.0, 1.0) };
            last = nb;
            *k = if cut { Key::Mode(nb, nv, "cut".into()) } else { Key::Lin(nb, nv) };
        }
    };
    jit(&mut s.crossfader, &mut rnd);
    for d in s.decks.iter_mut() {
        for c in [&mut d.fader, &mut d.trim, &mut d.eq_low, &mut d.eq_mid, &mut d.eq_high, &mut d.filter] {
            jit(c, &mut rnd);
        }
        d.track.tilt = Some([1.0 + 0.2 * rnd(), 1.0 + 0.2 * rnd(), 1.0 + 0.2 * rnd()]);
        for c in [&mut d.stems.vocals, &mut d.stems.drums, &mut d.stems.bass, &mut d.stems.inst] {
            jit(c, &mut rnd);
        }
    }
    s.name = format!("{}~{}", scene.name, seed);
    s
}
