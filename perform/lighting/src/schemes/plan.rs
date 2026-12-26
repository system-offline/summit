//! Choosing schemes from the music, jointly with the effects, and realising them per fixture type.
//!
//! 1. [`plan`] scores every scheme on every section: energy range, mood (valence from mode and
//!    tempo, Palmer et al.), tension, brightness → temperature, the style's prior, the genre hint,
//!    and the mean affinity with the effects the section is likely to get (the style's looks and
//!    the blocks that are on). A **home** scheme wins over the whole track; with enough colour
//!    variety, drops may switch to a **drop scheme** (a deliberate change at the drop) and quiet
//!    sections to a **break scheme**: at most `max_schemes`, changes only on section boundaries
//!    (which sit on phrase lines), returning sections keep their scheme.
//! 2. The generator then takes each chunk's palette from the section's scheme ([`SchemePlan::palette`])
//!    and weights its look pool by affinity ([`SchemePlan::weight`]): schemes and effects are
//!    chosen together.
//! 3. [`SchemePlan::finish`] runs after the blocks and pixels: colour fades across complements
//!    become holds (no muddy midpoints), strobes take the scheme's strobe colour, every swatch
//!    becomes its wedge / bar recipe, and `Show::schemes` + each section's "why" record the choice.

use super::affinity::{self, EffectKind};
use super::{by_id, swatch_of, Scheme, SchemeKind, SchemeParams, SchemeSpan, Swatch, LIBRARY};
use crate::analysis::Analysis;
use crate::generate::GenParams;
use crate::show::{Color, Cue, Effect, SectionKind, Show};

/// One section's scheme.
#[derive(Clone, Debug)]
pub struct Choice {
    pub scheme: &'static Scheme,
    pub kind: SectionKind,
    /// "Blood red focus: sparse, minor-key break; strobes read best on saturated monochrome".
    pub why: String,
    /// Score of the chosen scheme on this section (0..1).
    pub score: f32,
    /// Emotional Temperature inside the scheme (B2-12 with a scheme on): (temperature shift,
    /// saturation scale) and its "why"; None when off or the key is unclear.
    pub emotion: Option<(f32, f32, String)>,
}

#[derive(Clone, Debug)]
pub struct SchemePlan {
    /// One per analysis section (= show section).
    pub sections: Vec<Choice>,
    /// Palette discipline from the pro reference board (one hue + dark by default). Auto and named
    /// schemes; off only for a fixed-hue limit test.
    pub reference: bool,
    pub params: SchemeParams,
    /// The user named a scheme (no automatic choice).
    pub fixed: bool,
    pub notes: Vec<String>,
}

/// Is the scheme layer on for these params? ("off", or an explicit palette with "auto", keeps the
/// classic palettes.)
pub fn active(p: &GenParams) -> bool {
    match p.scheme.as_str() {
        "" | "off" => false,
        "auto" => p.palette == "auto",
        id => by_id(id).is_some(),
    }
}

// ------------------------------------------------------------------ music features

struct Feat {
    kind: SectionKind,
    energy: f32,
    high: f32,
    /// −1 minor/slow … +1 major/fast; 0 when unclear.
    valence: f32,
    /// Is the mode clear enough to say?
    clear: bool,
    tension: f32,
    lead_alone: bool,
    beats: f32,
    silent: bool,
    /// Raw traits for Emotional Temperature: mode, key clarity, harmonic tension.
    mode: f32,
    clarity: f32,
    harm_tension: f32,
}

fn features(a: &Analysis) -> Vec<Feat> {
    let have = a.traits.len() == a.sections.len();
    let tempo = ((a.bpm as f32 - 118.0) / 12.0).clamp(-1.0, 1.0);
    a.sections
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let t = have.then(|| &a.traits[i]);
            let clear = t.is_some_and(|t| t.key_clarity >= 0.35);
            let valence = match t {
                Some(t) if clear => crate::blocks2::gen::valence(t, a.bpm),
                _ => 0.25 * tempo,
            };
            let dark = (-valence).max(0.0);
            let build = matches!(s.kind, SectionKind::Build | SectionKind::Drop);
            let tension = (0.4 * t.map(|t| t.tension).unwrap_or(0.3) + 0.4 * dark + if build { 0.25 } else { 0.1 }).clamp(0.0, 1.0);
            Feat {
                kind: s.kind,
                energy: s.energy,
                high: s.high,
                valence,
                clear,
                tension,
                lead_alone: t.is_some_and(|t| t.lead_alone),
                beats: (s.end_beat.saturating_sub(s.start_beat)) as f32,
                silent: s.energy < 0.06,
                mode: t.map(|t| t.mode).unwrap_or(0.0),
                clarity: t.map(|t| t.key_clarity).unwrap_or(0.0),
                harm_tension: t.map(|t| t.tension).unwrap_or(0.0),
            }
        })
        .collect()
}

/// The effects a section is likely to get under these params (weights), before any is chosen.
fn likely_effects(f: &Feat, p: &GenParams) -> Vec<(EffectKind, f32)> {
    use EffectKind::*;
    let mv = p.movement.clamp(0.0, 1.0);
    let st = p.strobe.clamp(0.0, 1.0);
    let b = &p.blocks;
    let b2 = &p.blocks2;
    let px = p.pixels.resolved(&p.style).0;
    let mut v: Vec<(EffectKind, f32)> = vec![];
    match f.kind {
        SectionKind::Drop | SectionKind::Chorus => {
            v.extend([(Chase, 1.0), (Alternate, 0.6), (Run, 0.3 + 0.9 * mv), (Pulse, 0.5), (Strobe, 1.5 * st)]);
            if b.zoetrope.on {
                v.push((Zoetrope, 1.0));
            }
            if b2.afterimage.on {
                v.push((Afterimage, 0.5));
            }
            v.push((PixelReactive, px));
        }
        SectionKind::Build => {
            v.extend([(Build, 0.5 + p.build_drama), (Strobe, st), (Chase, 0.5)]);
            if b.compression.on {
                v.push((Aperture, 1.0));
            }
            v.push((PixelSpectrum, 0.3 * px));
        }
        SectionKind::Break => {
            v.push((Wash, 1.0));
            if b.slow_sheet.on {
                v.push((Wave, 1.0));
            }
            if b.single_source.on {
                v.push((SingleSource, 1.0));
            }
            if b2.listening_dark.on && f.lead_alone {
                v.push((ListeningDark, 1.2));
            }
            if b2.ganzfeld.on {
                v.push((Ganzfeld, 0.8));
            }
            v.push((PixelFlow, 0.4 * px));
        }
        SectionKind::Intro | SectionKind::Outro => {
            v.extend([(Wash, 1.0), (Pulse, 0.4 * mv)]);
            if b.unfurl.on {
                v.push((Reveal, 0.8));
            }
            if b.single_source.on {
                v.push((SingleSource, 0.8));
            }
            if b.house.mode == "on" {
                v.push((House, 0.6));
            }
            v.push((PixelFlow, 0.3 * px));
        }
        _ => {
            v.extend([(Chase, 0.7), (Alternate, 0.6), (Pulse, 0.6), (Wash, 0.8 * (1.0 - mv)), (Run, 0.3 * mv)]);
            if b2.contrast.on {
                v.push((Contrast, 0.6));
            }
            if b2.data_scroll.on {
                v.push((Scroll, 0.5));
            }
            if b2.physics_body.on {
                v.push((PhysicsBody, 0.5));
            }
            if b2.timbre_light.on {
                v.push((TimbreLight, 0.4));
            }
            v.push((PixelFlow, 0.4 * px));
        }
    }
    if b.note_lights.on && f.energy < 0.5 {
        v.push((Notes, 0.6));
    }
    v.retain(|x| x.1 > 0.0);
    v
}

fn hash01(a: u64, b: u64) -> f32 {
    let mut z = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xBF58_476D_1CE4_E5B9) ^ 0x94D0_49BB_1331_11EB;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

/// How far a track's own lean moves a scheme's score (0..1 scale).
const TRACK_LEAN: f32 = 0.13;

type SongHue = (f32, &'static str, f32, f32);

/// The song's own place on the color wheel: its key, one step around the circle of fifths per 30° (C red, G orange,
/// D yellow, A and E green, F sharp cyan, A flat blue, E flat violet, B flat magenta; a minor key takes its relative
/// major's), turned by how bright it sounds: highs on top toward the next colors, a dark mix back the other way (nearly
/// half of a real library shares one key). (hue 0..1, key, how sure 0..1, brightness); None when the harmony is unclear.
fn song_hue(a: &Analysis) -> Option<SongHue> {
    let (mut w, mut clear, mut tot, mut high) = ([0.0f32; 24], 0.0, 0.0, 0.0);
    for (t, s) in a.traits.iter().zip(&a.sections) {
        let b = s.end_beat.saturating_sub(s.start_beat) as f32;
        tot += b;
        high += b * s.high;
        if t.key_clarity >= 0.35 {
            w[(t.tonic % 12) as usize + if t.mode < 0.0 { 12 } else { 0 }] += b * t.key_clarity;
            clear += b * t.key_clarity;
        }
    }
    let (i, x) = w.iter().copied().enumerate().max_by(|x, y| x.1.total_cmp(&y.1))?;
    if x <= 0.0 || tot <= 0.0 {
        return None;
    }
    const NAMES: [&str; 24] = [
        "C major", "D flat major", "D major", "E flat major", "E major", "F major", "F sharp major", "G major", "A flat major", "A major", "B flat major", "B major", "C minor", "C sharp minor", "D minor",
        "E flat minor", "E minor", "F minor", "F sharp minor", "G minor", "A flat minor", "A minor", "B flat minor", "B minor",
    ];
    let major = if i >= 12 { (i - 12 + 3) % 12 } else { i };
    // fifths from C: 0 = C, 1 = G … 11 = F
    let fifth = (major * 7) % 12;
    // (0.53 … 0.76 from the darkest to the brightest tenth of a 112-track library)
    let bright = high / tot - 0.65;
    let hue = (fifth as f32 / 12.0 + (2.2 * bright).clamp(-0.4, 0.4)).rem_euclid(1.0);
    Some((hue, NAMES[i], (x / clear.max(1e-3)).min(1.0) * (clear / tot * 2.0).min(1.0), bright))
}

/// 0..1: how near a scheme's lead color is to the song's hue. Whites have no hue: they sit in the middle.
fn near_song(s: &Scheme, song: Option<SongHue>) -> f32 {
    let Some((h, _, sure, _)) = song else { return 0.5 };
    let (sh, sat, _) = super::hsv(super::appearance(&s.base.target.to_f()));
    if sat < 0.3 {
        return 0.5;
    }
    let d = (sh - h).rem_euclid(1.0);
    0.5 + sure * (0.5 - 2.0 * d.min(1.0 - d))
}

/// How far the song's key moves a scheme's score: a lean for the song, a real say in what its last peak earns.
const KEY_LEAN: f32 = 0.08;
const KEY_EARNS: f32 = 0.4;

/// How well `s` suits section `f` (0..1) and the effect reason worth telling.
fn score(track: u64, s: &Scheme, si: usize, f: &Feat, p: &GenParams, effects: &[(EffectKind, f32)]) -> (f32, Option<(EffectKind, &'static str)>) {
    let (lo, hi) = s.energy;
    let out = if f.energy < lo { lo - f.energy } else if f.energy > hi { f.energy - hi } else { 0.0 };
    let e_fit = (1.0 - 2.5 * out).max(0.0);
    let v_fit = 1.0 - (f.valence - s.valence).abs() / 2.0;
    let t_fit = 1.0 - (f.tension - s.tension).abs();
    // bright timbres read cool, dark ones warm (gentle)
    let b_fit = 1.0 - (s.temperature - (f.high * 2.0 - 1.0) * 0.6).abs() / 2.0;
    let style = s.styles.iter().find(|x| x.0 == p.style).map(|x| x.1).unwrap_or(0.15);
    let g = p.genre.to_lowercase();
    let genre = if g.trim().is_empty() {
        None
    } else {
        Some(if s.genres.iter().any(|x| g.contains(x)) { 1.0 } else { 0.0 })
    };
    let (aff, why) = affinity::mean(s, effects);
    let mut sc = 0.2 * e_fit + 0.18 * v_fit + 0.1 * t_fit + 0.05 * b_fit + 0.2 * style + 0.27 * aff;
    if let Some(gm) = genre {
        sc = sc * 0.85 + 0.15 * gm;
    }
    // party never holds still in one hue; restraint dislikes triads; nothing strobes pastel drops
    if p.style == "party" && matches!(s.kind, SchemeKind::Whites) {
        sc *= 0.6;
    }
    if matches!(s.kind, SchemeKind::Pastel) && matches!(f.kind, SectionKind::Drop | SectionKind::Build) && f.energy > 0.6 {
        sc *= 0.5;
    }
    // [schemes] reference board: floods, hue + white, fire and deep cool are the defaults;
    // contrast pairs and full spectrum are the deliberate exception at drops; red and blue first
    let peak = matches!(f.kind, SectionKind::Drop | SectionKind::Chorus);
    sc *= match super::archetype(s) {
        super::Archetype::SignatureContrast => if peak { 0.9 } else { 0.7 },
        super::Archetype::FullSpectrum => if peak { 0.8 } else { 0.5 },
        super::Archetype::SingleSource => if f.energy < 0.4 { 1.0 } else { 0.85 },
        _ => 1.0,
    };
    if s.hues >= 3 {
        sc *= if peak { 0.7 } else { 0.5 };
    }
    if matches!(super::hue_family(&s.base.target.to_f()), Some(0 | 8 | 9)) {
        sc += 0.03;
    }
    // set memory: the previous tracks' schemes score lower (a set moves through 3–4 hue families)
    sc -= 0.05 * p.ideas.recent_schemes.iter().filter(|x| *x == s.id).count() as f32;
    // … and balances warm and cool (30–50 % warm over a set)
    let temps: Vec<f32> = p.ideas.recent_schemes.iter().filter_map(|x| super::by_id(x)).map(|x| x.temperature).collect();
    if !temps.is_empty() {
        let mean = temps.iter().sum::<f32>() / temps.len() as f32;
        sc -= 0.12 * (mean * s.temperature).max(0.0);
    }
    // a little seeded variety between near-equal schemes (Regenerate gives another)
    sc += 0.035 * hash01(crate::seeds::stream(p, crate::seeds::SCHEMES), (si as u64) << 8 | LIBRARY.iter().position(|x| x.id == s.id).unwrap_or(0) as u64);
    // … and between tracks: near-equal schemes lean by the track, the same way in every section (the jitter
    // above averages out over a track: 68 of 112 tracks came home to one scheme)
    sc += TRACK_LEAN * hash01(p.seed.wrapping_mul(31) ^ track, 0x7ac0 + LIBRARY.iter().position(|x| x.id == s.id).unwrap_or(0) as u64);
    (sc, why)
}

fn music_words(f: &Feat) -> String {
    let energy = if f.energy < 0.3 {
        "sparse"
    } else if f.energy < 0.6 {
        "steady"
    } else if f.energy < 0.85 {
        "driving"
    } else {
        "peak"
    };
    let mode = if !f.clear {
        ""
    } else if f.valence < -0.2 {
        ", minor-key"
    } else if f.valence > 0.2 {
        ", major-key"
    } else {
        ", modal"
    };
    let kind = match f.kind {
        SectionKind::Intro => "intro",
        SectionKind::Verse => "groove",
        SectionKind::Chorus => "chorus",
        SectionKind::Build => "build",
        SectionKind::Drop => "drop",
        SectionKind::Break => "break",
        SectionKind::Bridge => "bridge",
        SectionKind::Outro => "outro",
        SectionKind::Other => "section",
    };
    format!("{energy}{mode} {kind}")
}

/// Plan schemes for a track (None = classic palettes).
pub fn plan(a: &Analysis, p: &GenParams) -> Option<SchemePlan> {
    if !active(p) || a.sections.is_empty() {
        return None;
    }
    let feats = features(a);
    let track = a.track_id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    let effects: Vec<Vec<(EffectKind, f32)>> = feats.iter().map(|f| likely_effects(f, p)).collect();
    let n = feats.len();
    let mut notes = vec![];
    if let Some(s) = by_id(&p.scheme) {
        let sections = (0..n)
            .map(|i| {
                let (sc, why) = score(track, s, i, &feats[i], p, &effects[i]);
                Choice { scheme: s, kind: feats[i].kind, why: reason(s, &feats[i], why, "chosen"), score: sc, emotion: emotion(p, &feats, i) }
            })
            .collect();
        return Some(SchemePlan { sections, reference: true, params: p.scheme_params.clone(), fixed: true, notes });
    }
    // [seeds] locked schemes (one id per section, from the show being re-varied) stay
    if p.locks.schemes.len() == n {
        let locked: Vec<&'static Scheme> = p.locks.schemes.iter().filter_map(|id| by_id(id)).collect();
        if locked.len() == n {
            let sections = (0..n)
                .map(|i| {
                    let (sc, why) = score(track, locked[i], i, &feats[i], p, &effects[i]);
                    Choice { scheme: locked[i], kind: feats[i].kind, why: reason(locked[i], &feats[i], why, "kept (locked)"), score: sc, emotion: emotion(p, &feats, i) }
                })
                .collect();
            notes.push("schemes kept (locked)".into());
            return Some(SchemePlan { sections, reference: true, params: p.scheme_params.clone(), fixed: false, notes });
        }
    }
    // with Earned Colour on, the whites are already the block's: the scheme is the colour it earns
    let earn = p.blocks.earned_colour.on;
    let cands: Vec<&'static Scheme> = LIBRARY.iter().filter(|s| !s.explicit_only && !(earn && s.kind == SchemeKind::Whites)).collect();
    let song = song_hue(a);
    // S[c][i]
    let table: Vec<Vec<(f32, Option<(EffectKind, &'static str)>)>> =
        cands
            .iter()
            .map(|s| {
                let lean = KEY_LEAN * near_song(s, song);
                (0..n).map(|i| { let x = score(track, s, i, &feats[i], p, &effects[i]); (x.0 + lean, x.1) }).collect()
            })
            .collect();
    let total = |c: usize, pick: &dyn Fn(&Feat) -> bool| -> (f32, f32) {
        let mut s = 0.0;
        let mut w = 0.0;
        for (i, f) in feats.iter().enumerate() {
            if f.silent || !pick(f) {
                continue;
            }
            s += table[c][i].0 * f.beats.max(1.0);
            w += f.beats.max(1.0);
        }
        (s, w)
    };
    let best = |pick: &dyn Fn(&Feat) -> bool, not: &[usize]| -> Option<(usize, f32)> {
        (0..cands.len())
            .filter(|c| !not.contains(c))
            .map(|c| {
                let (s, w) = total(c, pick);
                (c, if w > 0.0 { s / w } else { 0.0 })
            })
            .max_by(|x, y| x.1.total_cmp(&y.1))
    };
    let (home, home_score) = best(&|_| true, &[])?;
    let mut chosen = vec![home; n];
    let max = match p.scheme_params.max_schemes {
        0 => {
            if p.colour_variety < 0.5 {
                1
            } else if p.colour_variety < 0.85 {
                2
            } else {
                3
            }
        }
        m => m.min(3),
    };
    let is_drop = |f: &Feat| matches!(f.kind, SectionKind::Drop | SectionKind::Chorus);
    let is_quiet = |f: &Feat| matches!(f.kind, SectionKind::Break | SectionKind::Intro | SectionKind::Outro) && f.energy < 0.5;
    let mut used = vec![home];
    let margin = 0.03;
    // The drop scheme takes over at the first drop and holds through the last drop (sections in
    // between keep it: no flipping back and forth); the outro returns to the home scheme (a
    // bookend). So at most 2 changes, plus 2 for one breakdown scheme at 3 schemes.
    let first_drop = feats.iter().position(is_drop);
    let last_drop = feats.iter().rposition(is_drop);
    if let (true, Some(d0), Some(d1)) = (max >= 2 && p.colour_variety >= 0.7, first_drop, last_drop) {
        let span = |i: usize| i >= d0 && i <= d1;
        let in_span = |f: &Feat| is_drop(f);
        let here = {
            let (s, w) = total(home, &in_span);
            s / w.max(1.0)
        };
        // the drop scheme shares a hue with home where it can: 2 hue families per track
        let fams = |s: &Scheme| [s.base, s.contrast].iter().filter_map(|w| super::hue_family(&w.target.to_f())).collect::<Vec<u8>>();
        let hf = fams(cands[home]);
        let alt_best = (0..cands.len())
            .filter(|c| !used.contains(c))
            .map(|c| {
                let (s, w) = total(c, &in_span);
                let share = if fams(cands[c]).iter().any(|f| hf.contains(f)) { 0.04 } else { -0.02 };
                (c, if w > 0.0 { s / w + share } else { 0.0 })
            })
            .max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((alt, sc)) = alt_best {
            if sc > here + margin {
                for (i, c) in chosen.iter_mut().enumerate() {
                    if span(i) {
                        *c = alt;
                    }
                }
                used.push(alt);
                notes.push(format!(
                    "scheme change at the drop: {} → {} ({:.2} vs {:.2} on the drops), back to {} after the last drop",
                    cands[home].name, cands[alt].name, sc, here, cands[home].name
                ));
                // one breakdown scheme: the longest quiet section inside the drop span
                if max >= 3 {
                    let bd = (d0..=d1).filter(|&i| is_quiet(&feats[i])).max_by(|&x, &y| feats[x].beats.total_cmp(&feats[y].beats));
                    if let Some(bi) = bd {
                        let bdone = |f: &Feat| std::ptr::eq(f, &feats[bi]);
                        let here = total(alt, &bdone).0 / feats[bi].beats.max(1.0);
                        if let Some((q, qs)) = best(&bdone, &used) {
                            if qs > here + 2.0 * margin {
                                chosen[bi] = q;
                                notes.push(format!("breakdown in {} ({:.2} vs {:.2})", cands[q].name, qs, here));
                            }
                        }
                    }
                }
            }
        }
    }
    // [looks] the journey: when every peak so far wore the same hue, the last one earns another. The song has
    // said its color by then; a new one on the biggest moment says "this is it". The outro goes back home.
    let mut earned: Option<(usize, String)> = None;
    if p.scheme_params.max_schemes == 0 && p.colour_variety >= 0.4 && !earn && used.len() < max as usize {
        // a peak = a run of drops / choruses with something else (or 32 bars) since the last one
        let starts: Vec<usize> = (0..n).filter(|&i| is_drop(&feats[i]) && (i == 0 || !is_drop(&feats[i - 1]))).collect();
        let hue = |c: usize| cands[c].base.target;
        let apart = |a: usize, b: usize| super::hue_deg(hue(a), hue(b));
        let sat = |c: usize| super::hue_family(&hue(c).to_f()).is_some_and(|f| f < 12);
        if let (true, Some(&at)) = (starts.len() >= 2, starts.last()) {
            let now = chosen[at];
            if sat(now) && starts.iter().all(|&i| apart(chosen[i], now) < 45.0) {
                let end = last_drop.unwrap_or(at);
                let on = |f: &Feat| (at..=end).any(|i| std::ptr::eq(f, &feats[i]));
                let fit = |c: usize| { let (s, w) = total(c, &on); s / w.max(1.0) };
                // prefer WhiteArchitecture / HueWhiteKey over an unrelated 60°+ hue; key on the color wheel still steers the choice
                let bright = (at..=end).map(|i| feats[i].high).sum::<f32>() / (end + 1 - at) as f32;
                // (a song that keeps changing key still has a main one: here it counts in full)
                let song = song.filter(|s| s.2 >= 0.2).map(|s| (s.0, s.1, 1.0, s.3));
                let white_key = |c: usize| matches!(super::archetype(cands[c]), super::Archetype::WhiteArchitecture | super::Archetype::HueWhiteKey);
                let own = |c: usize| {
                    let white = if sat(c) { 0.0 } else { 0.25 * (bright - 0.5) + if song.is_none() { 0.05 } else { -0.05 } };
                    let wk = if white_key(c) { 0.25 } else { 0.0 };
                    0.4 * fit(c) + KEY_EARNS * near_song(cands[c], song) + white + wk
                };
                let next = (0..cands.len()).filter(|&c| !used.contains(&c) && (white_key(c) || !sat(c) || apart(c, now) >= 60.0) && fit(c) >= fit(now) - 0.3).max_by(|&x, &y| own(x).total_cmp(&own(y)));
                if let Some(c) = next {
                    let key = song.filter(|_| near_song(cands[c], song) > 0.65).map(|s| format!(", from {}{}", s.1, if s.3 > 0.05 { " and a bright mix" } else if s.3 < -0.05 { " and a dark mix" } else { "" })).unwrap_or_default();
                    let why = format!("the last peak earns a new color: {} after {}{key}", cands[c].name, cands[now].name);
                    chosen[at..=end].fill(c);
                    used.push(c);
                    notes.push(format!("{why} ({:.2} vs {:.2} there)", fit(c), fit(now)));
                    earned = Some((at, why));
                }
            }
        }
    }
    notes.insert(0, format!("home scheme {} (fit {:.2})", cands[home].name, home_score));
    let sections = (0..n)
        .map(|i| {
            let c = chosen[i];
            let s = cands[c];
            let tag = if let Some((_, why)) = earned.as_ref().filter(|e| i >= e.0 && Some(i) <= last_drop) {
                why.as_str()
            } else if c == home {
                "home scheme"
            } else if first_drop == Some(i) {
                "changes at the drop"
            } else if is_quiet(&feats[i]) && used.get(1) != Some(&c) {
                "breakdown scheme"
            } else {
                "drop scheme"
            };
            Choice { scheme: s, kind: feats[i].kind, why: reason(s, &feats[i], table[c][i].1, tag), score: table[c][i].0, emotion: emotion(p, &feats, i) }
        })
        .collect();
    Some(SchemePlan { sections, reference: true, params: p.scheme_params.clone(), fixed: false, notes })
}

/// Emotional Temperature with a scheme: the harmony shifts the scheme's temperature and
/// saturation (Palmer et al.: major + fast → warmer, richer; minor + slow → cooler, desaturated;
/// tension → greyer) instead of recolouring its hues, so the swatches stay fixture-accurate.
/// Sections without a clear key borrow the nearest clear neighbour's mood.
fn emotion(p: &GenParams, feats: &[Feat], i: usize) -> Option<(f32, f32, String)> {
    let e = p.emotion.clamp(0.0, 1.0);
    if e <= 0.0 {
        return None;
    }
    let min = p.blocks2.emotional_temperature.min_clarity;
    let n = feats.len();
    let src = if feats[i].clarity >= min {
        i
    } else {
        (1..n).find_map(|d| [i.checked_sub(d), Some(i + d).filter(|&j| j < n)].into_iter().flatten().find(|&j| feats[j].clarity >= min))?
    };
    let f = &feats[src];
    let v = f.valence;
    let temp = (-0.7 * e * v).clamp(-1.0, 1.0);
    let sat = (1.0 + e * (0.15 * v - 0.45 * f.harm_tension.max(0.0) - 0.25 * (-v).max(0.0))).clamp(0.35, 1.2);
    let mood = if f.mode > 0.2 {
        "major"
    } else if f.mode < -0.2 {
        "minor"
    } else {
        "modal"
    };
    let dir = if v > 0.15 {
        "warmer, richer"
    } else if v < -0.15 {
        "cooler"
    } else {
        "neutral"
    };
    let borrowed = if src != i { " (no clear key: neighbour's mood)" } else { "" };
        Some((temp, sat, format!("emotional temperature: {mood}, key clarity {:.0} %{borrowed} → {dir} (within the scheme)", f.clarity * 100.0)))
}

fn reason(s: &Scheme, f: &Feat, eff: Option<(EffectKind, &'static str)>, tag: &str) -> String {
    let mut r = format!("{}: {}", s.name, music_words(f));
    if let Some((_, why)) = eff {
        r.push_str("; ");
        r.push_str(why);
    }
    r.push_str(&format!(" ({tag})"));
    r
}

// ------------------------------------------------------------------ the generator's side

impl SchemePlan {
    fn choice(&self, si: usize) -> &Choice {
        &self.sections[si.min(self.sections.len() - 1)]
    }
    fn contrast(&self, s: &Scheme) -> Swatch {
        // a hue limit of 1 swaps a two-hue scheme's contrast for its punctuation white
        if self.params.max_hues == 1 && s.hues >= 2 {
            s.punct
        } else if s.hues <= 1 && super::hue_family(&s.contrast.target.to_f()) != Some(12) && super::hue_deg(s.base.target, s.contrast.target) > 30.0 {
            s.punct
        } else {
            s.contrast
        }
    }
    fn accent(&self, s: &Scheme) -> Swatch {
        // clamp accent when limited to 1 hue so a 2nd/3rd hue cannot leak
        if self.params.max_hues == 1 || s.hues <= 1 {
            if super::hue_family(&s.accent.target.to_f()) == Some(12) || super::hue_deg(s.base.target, s.accent.target) <= 30.0 {
                s.accent
            } else {
                s.base
            }
        } else {
            s.accent
        }
    }
    /// The [main, contrast, accent] palette for chunk `ci` of section `si` (targets), varying the
    /// roles by section kind and alternate phrases without leaving the scheme.
    pub fn palette(&self, si: usize, ci: usize) -> [Color; 3] {
        let ch = self.choice(si);
        let s = ch.scheme;
        let (b, c, a, x) = (s.base, self.contrast(s), self.accent(s), s.punct);
        let odd = ci % 2 == 1;
        // [schemes] reference board (REFERENCES.md › Targets): one hue at once with half the rig
        // dark by default; a second hue only at peaks, and only a neighbour, except the contrast /
        // full-spectrum archetypes, which show their pair on every other drop phrase (≤ ~15 % of a
        // track). `dark` = black in a slot: that part of the rig stays off.
        if self.reference {
            let d = Color::BLACK;
            let arch = super::archetype(s);
            let neighbour = c.target != a.target && super::hue_deg(b.target, c.target) <= 60.0 || matches!(s.kind, SchemeKind::Whites);
            return match ch.kind {
                SectionKind::Drop | SectionKind::Chorus => {
                    if arch.peaks_only() {
                        if odd { [b.target, c.target, d] } else { [b.target, d, a.target] }
                    } else if neighbour || c.target == Color::WHITE {
                        if odd { [b.target, d, c.target] } else { [b.target, c.target, d] }
                    } else if odd {
                        [b.target, c.target, d]
                    } else {
                        [b.target, d, a.target]
                    }
                }
                SectionKind::Verse | SectionKind::Other | SectionKind::Bridge if odd => [a.target, d, b.target],
                _ => [b.target, d, a.target],
            };
        }
        let _ = x;
        // slot 3 (bars in chases, phrase-end fills) is the accent, a neighbour of base: a look shows
        // base + one other hue, and white stays punctuation (strobes, hits) as in the reference shows
        let pair = matches!(s.kind, SchemeKind::Complementary | SchemeKind::SplitComplementary | SchemeKind::Triad);
        let sw: [Swatch; 3] = match ch.kind {
            SectionKind::Drop | SectionKind::Chorus | SectionKind::Build => {
                if odd && pair {
                    [c, b, a]
                } else if odd {
                    [b, a, c]
                } else {
                    [b, c, a]
                }
            }
            SectionKind::Break => [a, b, x],
            SectionKind::Intro | SectionKind::Outro => [b, a, x],
            _ => {
                if odd {
                    [a, b, c]
                } else {
                    [b, a, c]
                }
            }
        };
        [sw[0].target, sw[1].target, sw[2].target]
    }
    /// The user's scheme params with this section's Emotional Temperature folded in.
    fn section_params(&self, si: usize) -> SchemeParams {
        let mut q = self.params.clone();
        if let Some((t, s, _)) = &self.choice(si).emotion {
            q.temperature = (q.temperature + t).clamp(-1.0, 1.0);
            // never a tint: a desaturated red is pink. A sad section turns cooler and dimmer (its level), not paler
            q.saturation = (q.saturation * s.max(1.0)).clamp(0.0, 1.5);
        }
        q
    }
    /// Look-pool weight factor for a classic look ("chase", "wash" …) in section `si`.
    pub fn weight(&self, si: usize, look: &str) -> f32 {
        match EffectKind::of_look(look) {
            Some(e) => 0.25 + affinity::affinity(self.choice(si).scheme, e).0,
            None => 1.0,
        }
    }
    /// Params for the later passes: the planner owns colour mood (Emotional Temperature's recolour
    /// is off; its mode feeds the choice instead), and Earned Colour runs when that scheme is used.
    pub fn effective(&self, p: &GenParams) -> GenParams {
        let mut q = p.clone();
        q.emotion = 0.0;
        if self.sections.iter().any(|c| c.scheme.id == "earned") {
            q.blocks.earned_colour.on = true;
        }
        q
    }

    /// After the blocks and pixel passes: realise and record (see the module doc).
    pub fn finish(&self, p: &GenParams, show: &mut Show) {
        if self.sections.is_empty() {
            return;
        }
        let spans: Vec<(f64, f64)> = show.sections.iter().map(|s| (s.start, s.end)).collect();
        let at = |b: f64| -> usize {
            if spans.is_empty() {
                return 0;
            }
            spans.iter().position(|(s, e)| b >= *s - 1e-9 && b < *e).unwrap_or(if b < spans[0].0 { 0 } else { spans.len() - 1 })
        };
        let mut held = 0usize;
        // [colorsets] a themed variant: the plan's roles in the theme's inks; a section with the
        // track's second / third scheme leads with the theme's next colour
        let theme = p.theme.as_ref().map(|t| {
            let mut seen: Vec<&str> = vec![];
            let ord: Vec<usize> = self
                .sections
                .iter()
                .map(|c| match seen.iter().position(|x| *x == c.scheme.id) {
                    Some(i) => i,
                    None => {
                        seen.push(c.scheme.id);
                        seen.len() - 1
                    }
                })
                .collect();
            (crate::colorsets::Palette::of(t), ord)
        });
        for tr in show.tracks.iter_mut() {
            let role = if tr.group == p.primary_group || tr.group.starts_with("fixture:") {
                Role::Wedge
            } else if tr.group == p.secondary_group {
                Role::Bar
            } else {
                Role::Both
            };
            for c in tr.cues.iter_mut() {
                // Ganzfeld's uniform field must look the same on wedges and bars: plain RGB
                if matches!(c.effect, Some(crate::show::Effect::Drift(_))) {
                    continue;
                }
                let si = at(c.start).min(self.sections.len() - 1);
                let s = self.sections[si].scheme;
                let sp = self.section_params(si);
                // no RGB fades across complements: hold the start colour
                if let Some(to) = c.color_to {
                    if swatch_of(c.color).is_some() && swatch_of(to).is_some() && super::hue_deg(c.color, to) > 100.0 {
                        c.color_to = None;
                        held += 1;
                    }
                }
                // strobes and white accents: the scheme's strobe colour
                if c.color == Color::WHITE && (c.strobe.is_some() || role == Role::Both) {
                    c.color = s.strobe().target;
                }
                match &theme {
                    Some((pal, ord)) => theme_cue(c, role, s, ord[si], pal),
                    None => realise_cue(c, role, s, &sp),
                }
            }
        }
        // spans + why
        let mut out: Vec<SchemeSpan> = vec![];
        for (i, ch) in self.sections.iter().enumerate() {
            let Some(&(a, b)) = spans.get(i) else { break };
            if let Some(sec) = show.sections.get_mut(i) {
                sec.why = format!("Scheme · {} · {}", ch.why, sec.why);
                if let Some((_, _, w)) = &ch.emotion {
                    sec.why = format!("{} · {w}", sec.why);
                }
            }
            if let Some((_, _, w)) = &ch.emotion {
                show.blocks.push(crate::blocks::BlockSpan { block: "emotional_temperature".into(), start: a, end: b, why: w.clone() });
            }
            match out.last_mut() {
                Some(l) if l.scheme == ch.scheme.id && (l.end - a).abs() < 1e-6 => l.end = b,
                _ => out.push(SchemeSpan { start: a, end: b, scheme: ch.scheme.id.into(), why: ch.why.clone() }),
            }
        }
        show.schemes = out;
        show.blocks.sort_by(|x, y| x.start.total_cmp(&y.start));
        show.meta.notes.extend(self.notes.iter().cloned());
        if held > 0 {
            show.meta.notes.push(format!("{held} fade{} across complements held (an RGB fade there passes through grey)", if held > 1 { "s" } else { "" }));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Wedge,
    Bar,
    Both,
}

fn realise(c: Color, role: Role, p: &SchemeParams) -> Color {
    let Some(sw) = swatch_of(c) else { return c };
    let o = match role {
        Role::Wedge => sw.wedge,
        Role::Bar => sw.bar,
        // a cue on every fixture: the bar's RGB plus the wedge's extra emitters
        Role::Both => Color { w: sw.wedge.w, a: sw.wedge.a, uv: sw.wedge.uv, ..sw.bar },
    };
    p.adjust(o)
}

fn realise_cue(c: &mut Cue, role: Role, s: &Scheme, p: &SchemeParams) {
    c.color = realise(c.color, role, p);
    if let Some(t) = c.color_to {
        c.color_to = Some(realise(t, role, p));
    }
    match &mut c.effect {
        Some(Effect::Chase { colors, .. }) | Some(Effect::Alternate { colors, .. }) | Some(Effect::Motif(crate::motif::MotifFx { colors, .. })) | Some(Effect::Motion(crate::motion::MotionFx { colors, .. })) => {
            for x in colors.iter_mut() {
                *x = realise(*x, role, p);
            }
        }
        Some(Effect::Build(bp)) => {
            for x in bp.colors.iter_mut() {
                *x = realise(*x, role, p);
            }
        }
        Some(Effect::Sweep(sw)) => sw.colors.iter_mut().for_each(|x| *x = realise(*x, role, p)), // [spatial]
        Some(Effect::Pixel(fx)) => {
            use crate::pixels::Pattern as P;
            // Smooth-blending pixel patterns linearly interpolate palette slots (RED + WHITE → pink);
            // discrete/hard-edge patterns keep pure white without pastel midpoints.
            let blends = matches!(
                fx.pattern,
                P::Waterfall | P::Matrix | P::Fire | P::Plasma | P::Kaleido | P::Helix | P::Comet | P::Bounce | P::Shockwave | P::Spectrum | P::Sparks | P::Particles | P::Meter
            );
            let hue_white = s.contrast.id == "white" || s.contrast.id == "warm_white";
            let keep_white = s.kind == SchemeKind::Whites || (hue_white && !blends);
            if fx.colors.is_empty() {
                fx.colors = if keep_white {
                    vec![s.base.target, s.punct.target]
                } else {
                    vec![s.base.target, if s.hues >= 2 { s.contrast.target } else { s.accent.target }]
                };
            }
            if !keep_white {
                for x in fx.colors.iter_mut() {
                    if *x == Color::WHITE {
                        *x = if s.hues >= 2 { s.contrast.target } else { s.accent.target };
                    }
                }
            }
            for x in fx.colors.iter_mut() {
                *x = realise(*x, Role::Bar, p);
            }
        }
        _ => {}
    }
}

/// [colorsets] `realise_cue` for a themed variant: scheme roles → the theme's inks (anything else
/// is left for `colorsets::lock`).
fn theme_cue(c: &mut Cue, role: Role, s: &Scheme, ord: usize, pal: &crate::colorsets::Palette) {
    use crate::colorsets::Role as R;
    let r = match role {
        Role::Wedge => R::Wedge,
        Role::Bar => R::Bar,
        Role::Both => R::Both,
    };
    let map = |x: Color, r: R| crate::colorsets::for_role(x, s, ord, pal).map(|k| k.on(r)).unwrap_or(x);
    c.color = map(c.color, r);
    if let Some(t) = c.color_to {
        c.color_to = Some(map(t, r));
    }
    match &mut c.effect {
        Some(Effect::Chase { colors, .. }) | Some(Effect::Alternate { colors, .. }) | Some(Effect::Motif(crate::motif::MotifFx { colors, .. })) | Some(Effect::Motion(crate::motion::MotionFx { colors, .. })) => {
            colors.iter_mut().for_each(|x| *x = map(*x, r));
        }
        Some(Effect::Build(bp)) => bp.colors.iter_mut().for_each(|x| *x = map(*x, r)),
        Some(Effect::Sweep(sw)) => sw.colors.iter_mut().for_each(|x| *x = map(*x, r)),
        Some(Effect::Pixel(fx)) => {
            if fx.colors.is_empty() {
                fx.colors = vec![pal.hue(0).target, pal.white.target];
            }
            for x in fx.colors.iter_mut() {
                *x = if *x == Color::WHITE || *x == pal.white.target {
                    pal.white.bar
                } else {
                    map(*x, R::Bar)
                };
            }
            for x in fx.colors.iter_mut() {
                if let Some(k) = pal.chroma.iter().find(|k| k.target == *x) {
                    *x = k.bar;
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_palettes_one_hue_with_dark_and_contrast_only_at_drops() {
        let s = by_id("red_blue").unwrap();
        let kinds = [SectionKind::Intro, SectionKind::Verse, SectionKind::Build, SectionKind::Drop, SectionKind::Break];
        let plan = SchemePlan {
            reference: true,
            sections: kinds.iter().map(|k| Choice { scheme: s, kind: *k, why: String::new(), score: 1.0, emotion: None }).collect(),
            params: SchemeParams::default(),
            fixed: true,
            notes: vec![],
        };
        for (si, k) in kinds.iter().enumerate() {
            for ci in 0..4 {
                let p = plan.palette(si, ci);
                let has_contrast = p[..2].contains(&s.contrast.target);
                if *k == SectionKind::Drop {
                    assert_eq!(has_contrast, ci % 2 == 1, "drop phrase {ci}: {p:?}");
                } else {
                    assert_eq!(p[1], Color::BLACK, "{k:?}: one hue + the dark half ({p:?})");
                    assert!(!has_contrast, "{k:?}: no opposite pair outside drops");
                }
            }
        }
    }

    #[test]
    fn palettes_stay_inside_the_scheme() {
        let s = by_id("ice_fire").unwrap();
        let plan = SchemePlan {
            reference: false,
            sections: [SectionKind::Intro, SectionKind::Verse, SectionKind::Build, SectionKind::Drop, SectionKind::Break]
                .iter()
                .map(|k| Choice { scheme: s, kind: *k, why: String::new(), score: 1.0, emotion: None })
                .collect(),
            params: SchemeParams::default(),
            fixed: true,
            notes: vec![],
        };
        for si in 0..5 {
            for ci in 0..4 {
                for c in plan.palette(si, ci) {
                    assert!(s.has(c), "{si}/{ci}: {c:?}");
                }
            }
        }
    }
}
