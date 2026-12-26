//! A robot DJ with its hands on the gear: random presses on a virtual DDJ-FLX10, XDJ-AZ and DDJ-FLX4 (`controller_sim`:
//! the bytes the units send), through Summit's controller code into the engine. After each: every setting of the engine is
//! compared with what it was. A control may change what its label says (`MAY`) and nothing else.
use perform_engine::command::DECKS;
use perform_engine::controller_sim::booth::{Booth, Song, BUFFER};
use perform_engine::controller_sim::units::{Kind, Model, Pads, Per, Unit};
use perform_engine::grid::GridSet;
use perform_engine::state::Snapshot;
use perform_engine::stems::StemSet;
use perform_engine::Track;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

const SR: u32 = 48_000;
const ALL: [Model; 3] = [Model::Flx10, Model::Az, Model::Flx4];

fn env(k: &str) -> Option<u64> {
    std::env::var(k).ok().and_then(|s| s.parse().ok())
}

struct Rng(u64);
impl Rng {
    fn n(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n
    }
    fn f(&mut self) -> f64 {
        self.n(1 << 20) as f64 / (1 << 20) as f64
    }
    fn of<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.n(v.len())]
    }
}

/// Songs of 90 s with stems; the last has no beat grid.
fn songs() -> &'static [Song] {
    static S: OnceLock<Vec<Song>> = OnceLock::new();
    S.get_or_init(|| {
        [126.0, 128.0, 87.0, 0.0]
            .into_iter()
            .enumerate()
            .map(|(k, bpm)| {
                let n = 90 * SR as usize;
                let tone = |f: f64, a: f64| -> Vec<f32> { (0..2 * n).map(|i| (a * (std::f64::consts::TAU * f * (i / 2) as f64 / SR as f64).sin()) as f32).collect() };
                let (mut v, d, b) = (tone(440.0 + 20.0 * k as f64, 0.06), tone(200.0, 0.06), tone(60.0, 0.1));
                // (Something at the top as well: a filter turned all the way must leave a part of it.)
                v.iter_mut().zip(tone(9000.0, 0.05)).for_each(|(a, b)| *a += b);
                let inst = tone(330.0, 0.05);
                let mix = (0..2 * n).map(|i| v[i] + d[i] + b[i] + inst[i]).collect();
                let json = if bpm > 0.0 { format!(r#"{{"static":{{"bpm":{bpm},"first_beat":0.1,"beats_per_bar":4}}}}"#) } else { "{}".into() };
                Song {
                    name: format!("song {k}"),
                    bpm,
                    key: [0, 7, 14, 3][k],
                    track: Arc::new(Track::from_samples(mix, SR, (bpm > 0.0).then_some(bpm))),
                    grid: Arc::new(GridSet::from_json(&json, SR).unwrap()),
                    stems: Some(Arc::new(StemSet::from_f32([&v, &d, &b], SR, "s"))),
                }
            })
            .collect()
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hand {
    /// A tap; the bool: with SHIFT.
    Press(&'static str, u8, bool),
    Down(&'static str, u8),
    Up(&'static str, u8),
    Mode(u8, Pads),
    Pad(u8, u8, f64),
    PadShift(u8, u8),
    Move(&'static str, u8, f64, f64),
    Nudge(u8, f64),
    Scratch(u8, f64),
    Put(u8, usize),
    Cable,
    Rest,
}

#[derive(Clone, Copy, Debug)]
struct Step(Hand, f64);

const PADS: [Pads; 9] = [Pads::HotCue, Pads::PadFx, Pads::PadFx2, Pads::BeatJump, Pads::BeatLoop, Pads::Sampler, Pads::KeyShift, Pads::Stems, Pads::Keyboard];

fn script(model: Model, seed: u64, n: usize) -> Vec<Step> {
    let mut r = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
    let u = Unit::new(model);
    let mut held: Vec<(&'static str, u8)> = Vec::new();
    let mut deck = 0u8;
    let mut v = Vec::new();
    while v.len() < n {
        if r.n(4) == 0 {
            deck = r.n(u.decks().min(3) as usize) as u8;
        }
        let busy = |n: &str, d: u8| held.contains(&(match n { "slip_reverse" => "slip_reverse", "cue" => "cue", "sync" => "sync", _ => "" }, d));
        let hand = match r.n(20) {
            0..=9 => {
                let row = u.rows()[r.n(u.rows().len())];
                let d = if row.per == Per::One { 0 } else { deck };
                match row.kind {
                    Kind::Button if row.name == "shift" || row.name == "touch" || row.name == "loop_half" || row.name == "loop_double" => continue,
                    Kind::Button if busy(row.name, d) => continue, // (a finger is on it)
                    Kind::Button => Hand::Press(row.name, d, r.n(4) == 0),
                    Kind::Knob14 | Kind::Knob7 => Hand::Move(row.name, d, r.of(&[0.0, 1.0, 0.5, r.0 as f64 % 97.0 / 97.0]), 0.05 + 0.2 * r.f()),
                    Kind::Jog => Hand::Nudge(deck, r.f() * 0.2 - 0.1),
                    Kind::Encoder => continue,
                }
            }
            10 | 11 => Hand::Press("play", deck, false),
            12 => {
                let p = PADS[r.n(9)];
                if u.mode_button(p).is_none() {
                    continue;
                }
                Hand::Mode(deck, p)
            }
            13..=15 => Hand::Pad(deck, r.n(8) as u8, if r.n(3) == 0 { 0.5 } else { 0.07 }),
            16 => Hand::PadShift(deck, r.n(8) as u8),
            17 => match held.pop() {
                Some((name, d)) => Hand::Up(name, d),
                None => {
                    let name = r.of(&["shift", "cue", "slip_reverse", "touch", "sync"]);
                    if !u.has(name) {
                        continue;
                    }
                    held.push((name, deck));
                    Hand::Down(name, deck)
                }
            },
            18 => match r.n(4) {
                0 => Hand::Put(deck, r.n(songs().len())),
                1 => Hand::Scratch(deck, r.f() - 0.5),
                2 if r.n(4) == 0 => {
                    held.clear();
                    Hand::Cable
                }
                _ => continue,
            },
            _ => Hand::Nudge(deck, r.f() * 0.2 - 0.1),
        };
        v.push(Step(hand, r.f().powi(2) * 0.8));
    }
    v
}

/// Every setting: name, deck, value.
fn settings(s: &Snapshot) -> Vec<(&'static str, Option<usize>, f64)> {
    let mut v = Vec::with_capacity(400);
    let b = |x: bool| x as u8 as f64;
    for (d, k) in s.decks.iter().enumerate() {
        let d = Some(d);
        for (n, x) in [
            ("track", k.gen as f64),
            ("playing", b(k.playing)),
            ("tempo", k.rate),
            ("tempo range", k.pitch_range),
            ("keylock", b(k.keylock)),
            ("sync", b(k.synced)),
            ("volume", k.volume),
            ("eq low", k.eq[0]),
            ("eq mid", k.eq[1]),
            ("eq high", k.eq[2]),
            ("filter", k.filter),
            ("headphone cue", b(k.pfl)),
            ("cue point", k.cue_point),
            ("loop start", k.loop_start),
            ("loop end", k.loop_end),
            ("hand on platter", b(k.scratch)),
            ("reverse", b(k.reverse)),
            ("trim", k.trim_db),
            ("key sync", b(k.key_sync)),
            ("key shift", k.key_shift),
            ("quantize", b(k.quantize)),
            ("slip", b(k.slip)),
            ("crossfader side", k.xf_assign as f64),
            ("grid", k.grid_mode as f64),
            ("master", b(k.master)),
        ] {
            v.push((n, d, x));
        }
        k.hotcues.iter().for_each(|&x| v.push(("hot cues", d, x)));
        v.push(("memory cues", d, k.memory.iter().filter(|m| !m.is_nan()).sum()));
        (0..4).for_each(|i| v.push(("stems", d, if k.stems.on[i] { k.stems.level[i] as f64 } else { 0.0 })));
    }
    for (d, x) in s.colour.value.iter().enumerate() {
        v.push(("colour knob", Some(d), *x));
        v.push(("build knob", Some(d), s.build.value[d]));
    }
    for (u, f) in s.fx.iter().enumerate() {
        let n: [&'static str; 8] = if u == 2 {
            ["pad fx effect", "pad fx beats", "pad fx depth", "pad fx on", "pad fx channel", "pad fx part", "pad fx param", "pad fx bands"]
        } else {
            ["fx effect", "fx beats", "fx depth", "fx on", "fx channel", "fx part", "fx param", "fx bands"]
        };
        for (n, x) in n.into_iter().zip([f.kind.index() as f64, f.beats, f.depth, b(f.on), f.channel as f64, f.part as f64, f.param, f.bands as f64]) {
            v.push((n, None, x));
        }
    }
    for (n, x) in [
        ("crossfader", s.crossfader),
        ("master volume", s.master_volume),
        ("headphone volume", s.headphone_volume),
        ("headphone mix", s.cue_mix),
        ("split cue", b(s.split)),
        ("colour effect", s.colour.kind as u8 as f64),
        ("colour param", s.colour.param),
        ("build effect", s.build.kind as u8 as f64),
        ("build on the knobs", b(s.build.knobs)),
        ("sampler bank", s.sampler.bank as f64),
        ("sampler volume", s.sampler.volume),
        ("sampler cue", b(s.sampler.cue)),
    ] {
        v.push((n, None, x));
    }
    v
}

/// What a control may change, on its own deck, with and without SHIFT: read off the first hunt, each line checked
/// against what the control is for.
#[rustfmt::skip]
const MAY: &[(&str, &[&str])] = &[
    ("tempo", &["tempo range", "tempo of another deck"]), // (one with SYNC follows)
    ("fx_kind", &["fx beats"]),
    ("master", &["tempo of another deck"]), // (one with SYNC follows)
    ("cue let go", &["playing"]),
    ("call_right", &["loop start", "loop end"]),
    ("cue", &["master", "master of another deck"]),
    ("colour_space", &["build knob"]),
    ("PadFx2 pad", &["pad fx param"]),
    ("memory_delete", &["memory cues"]),
    ("smart_cfx", &["build knob"]),
    ("loop_4", &["place"]),
    ("call_left", &["loop start"]),
    ("colour_noise", &["build knob"]),
    ("colour_crush", &["build knob"]),
    ("colour_echo", &["build knob"]),
    ("colour_pitch", &["build knob"]),
    ("cable", &["reverse", "slip", "fx on", "pad fx on", "playing"]),
    ("vinyl", &["hand on platter"]),
    ("search_back", &["loop end", "loop start"]),
    ("KeyShift pad", &["key sync"]),
    ("BeatLoop pad", &["place"]),
    ("colour_space", &["build effect"]),
    ("PadFx2 pad", &["pad fx part"]),
    ("play", &["master", "master of another deck"]),
    ("call_right", &["cue point", "playing", "place"]),
    ("BeatJump pad", &["loop end", "loop start", "place"]),
    ("BeatLoop pad", &["loop end", "loop start"]),
    ("HotCue pad", &["hot cues", "loop end", "loop start", "place", "playing"]),
    ("KeyShift pad", &["key shift"]),
    ("PadFx pad", &["pad fx beats", "pad fx channel", "pad fx effect", "pad fx param", "pad fx part"]),
    ("PadFx2 pad", &["pad fx beats", "pad fx channel", "pad fx effect"]),
    ("Stems pad", &["pad fx beats", "pad fx channel", "pad fx effect", "pad fx param", "pad fx part", "stems"]),
    ("cable", &["hand on platter"]),
    ("call_left", &["cue point", "loop end", "memory cues", "playing"]),
    ("call_right", &["loop end", "memory cues"]),
    ("colour", &["build knob", "colour knob", "filter"]),
    ("colour_crush", &["build effect", "build on the knobs", "colour effect", "colour param"]),
    ("colour_echo", &["build effect", "build on the knobs", "colour effect", "colour param"]),
    ("colour_filter", &["build knob", "build on the knobs", "colour effect", "colour param"]),
    ("colour_noise", &["build on the knobs", "colour effect", "colour param"]),
    ("colour_pitch", &["build effect", "build on the knobs", "colour effect", "colour param"]),
    ("colour_space", &["build on the knobs", "colour effect", "colour param"]),
    ("crossfader", &["crossfader"]),
    ("cue", &["cue point", "loop end", "loop start", "place", "playing"]),
    ("cue held", &["cue point", "loop end", "loop start", "playing"]),
    ("eq_high", &["eq high"]),
    ("eq_low", &["eq low"]),
    ("eq_mid", &["eq mid"]),
    ("fader", &["volume"]),
    ("fx_beat_down", &["fx beats"]),
    ("fx_beat_up", &["fx beats"]),
    ("fx_ch1", &["fx channel"]),
    ("fx_channel", &["fx channel"]),
    ("fx_depth", &["fx depth"]),
    ("fx_drums", &["fx part"]),
    ("fx_inst", &["fx part"]),
    ("fx_kind", &["fx bands", "fx effect"]),
    ("fx_on", &["fx channel", "fx on"]),
    ("fx_on_ch2", &["fx on"]),
    ("fx_select", &["fx beats", "fx effect", "fx param"]),
    ("fx_vocal", &["fx part"]),
    ("instant_double", &["track"]),
    ("jog side", &["place"]),
    ("jump_back", &["loop end", "loop start", "place"]),
    ("jump_fwd", &["loop end", "loop start", "place"]),
    ("key_sync", &["key shift", "key sync", "keylock"]),
    ("keylock", &["keylock"]),
    ("load", &["track"]),
    ("loop_4", &["loop end", "loop start"]),
    ("loop_8", &["loop end", "loop start"]),
    ("loop_in", &["loop end"]),
    ("loop_in_held", &["loop end", "loop start"]),
    ("loop_out", &["loop end", "loop start"]),
    ("master", &["master", "master of another deck"]),
    ("master_level", &["master volume"]),
    ("memory", &["memory cues"]),
    ("needle", &["loop end", "loop start"]),
    ("part_drums", &["stems"]),
    ("part_inst", &["stems"]),
    ("part_vocal", &["stems"]),
    ("pfl", &["headphone cue"]),
    ("phones_level", &["headphone volume"]),
    ("phones_mix", &["headphone mix"]),
    ("play", &["playing"]),
    ("quantize", &["quantize"]),
    ("reloop", &["loop end", "loop start", "place"]),
    ("scratch", &["hand on platter", "place"]),
    ("search_back", &["place"]),
    ("search_fwd", &["loop end", "loop start", "place"]),
    ("slip", &["slip"]),
    ("slip_reverse", &["reverse"]),
    ("slip_reverse held", &["reverse", "slip"]),
    ("slip_reverse let go", &["reverse", "slip"]),
    ("smart_cfx", &["build effect", "build on the knobs"]),
    ("sync", &["master", "master of another deck", "sync", "tempo", "tempo range"]),
    ("sync held", &["sync", "tempo"]),
    ("tempo", &["tempo"]),
    ("tempo_range", &["tempo", "tempo range"]),
    ("tempo_reset", &["sync", "tempo", "tempo range"]),
    ("touch held", &["hand on platter"]),
    ("touch let go", &["hand on platter"]),
    ("track_prev", &["loop end", "loop start", "place"]),
    ("trim", &["trim"]),
    ("xf_a", &["crossfader side"]),
    ("xf_b", &["crossfader side"]),
    ("xf_thru", &["crossfader side"]),
];

fn may(control: &str, setting: &str) -> bool {
    let control = control.trim_start_matches('+');
    MAY.iter().any(|(c, s)| *c == control && s.contains(&setting))
}

struct Seen {
    key: String,
    step: usize,
    why: String,
}

fn play(model: Model, steps: &[Step]) -> Vec<Seen> {
    let Some(mut b) = Booth::new(model, SR) else { return Vec::new() };
    b.forget_audio();
    let decks = b.unit.decks().min(3);
    for d in 0..decks {
        b.put(d, &songs()[d as usize]);
        b.run(0.05);
        for (i, s) in [4.3, 20.05, 41.4].into_iter().enumerate() {
            b.screen(perform_engine::Command::Hotcue { deck: d, index: i as u8, action: perform_engine::command::HotcueAction::Set, seconds: Some(s) });
        }
        b.screen(perform_engine::Command::Seek { deck: d, seconds: 10.0 });
    }
    b.crate_ = songs().to_vec();
    b.screen(perform_engine::Command::SyncPhase { on: false }); // (as the app sets it)
    b.press("play", 0);
    b.press("play", 1);
    b.run(1.0);
    b.faults.clear();
    let mut out: Vec<Seen> = Vec::new();
    let one = BUFFER as f64 / SR as f64;
    let mut pulled = false;
    for (i, &Step(h, rest)) in steps.iter().enumerate() {
        let (was, t0) = (b.snap(), b.now());
        let before = was.clone();
        pulled |= h == Hand::Cable;
        let log = b.log.len();
        let (name, deck, takes) = match h {
            Hand::Press(n, d, s) => {
                if s {
                    b.shift_press(n, d)
                } else {
                    b.press(n, d)
                }
                (format!("{}{n}", if s { "+" } else { "" }), Some(d), 0.1)
            }
            Hand::Down(n, d) => {
                b.down(n, d);
                (format!("{n} held"), Some(d), 0.1)
            }
            Hand::Up(n, d) => {
                b.up(n, d);
                (format!("{n} let go"), Some(d), 0.1)
            }
            Hand::Mode(d, p) => {
                b.mode(d, p);
                ("pad mode".into(), Some(d), 0.05)
            }
            Hand::Pad(d, p, s) => {
                b.hold_pad(d, p, s);
                (format!("{:?} pad", b.unit.pads[d as usize]), Some(d), s + 0.05)
            }
            Hand::PadShift(d, p) => {
                b.down("shift", d);
                b.run(0.03);
                b.pad(d, p);
                b.run(0.1);
                b.up("shift", d);
                (format!("+{:?} pad", b.unit.pads[d as usize]), Some(d), 0.05)
            }
            Hand::Move(n, d, to, s) => {
                b.move_to(n, d, to, s);
                (n.to_string(), Some(d), s + 0.02)
            }
            Hand::Nudge(d, t) => {
                b.nudge(d, t, 0.15);
                ("jog side".into(), Some(d), 0.6)
            }
            Hand::Scratch(d, t) => {
                b.scratch(d, t, 0.3, 1);
                ("scratch".into(), Some(d), 0.9)
            }
            Hand::Put(d, k) => {
                b.put(d, &songs()[k]);
                ("load".into(), Some(d), 0.1)
            }
            Hand::Cable => {
                b.cable_out(0.5);
                ("cable".into(), None, 0.7)
            }
            Hand::Rest => ("hands off".into(), None, 0.05),
        };
        // (A control of the whole unit has no deck of its own.)
        let whole = matches!(h, Hand::Press(n, ..) | Hand::Move(n, ..) if b.unit.row(n).is_some_and(|r| r.per == Per::One));
        let own = if whole { None } else { deck.map(|d| d as usize) };
        let mut end = false;
        b.run(takes + 0.1);
        for (name, rest) in [(name, 0.0), ("hands off".to_string(), rest)] {
            let was = if rest > 0.0 { b.snap() } else { was };
            if rest > 0.0 {
                b.run(rest);
            } else if name == "hands off" {
                break;
            }
            let now = b.snap();
            let dt = if rest > 0.0 { (rest / one).round().max(1.0) * one } else { b.now() - t0 };
            let did: Vec<String> = b.log[log.min(b.log.len())..].iter().flat_map(|e| e.did.iter().map(|c| format!("{c:?}"))).take(4).collect();
            let plays = (0..DECKS).any(|d| was.decks[d].playing != now.decks[d].playing || was.decks[d].gen != now.decks[d].gen);
            let mut seen: BTreeMap<String, String> = BTreeMap::new();
            for ((n, d, x), (_, _, y)) in settings(&was).into_iter().zip(settings(&now)) {
                if x.is_nan() && y.is_nan() || (x - y).abs() < 1e-3 {
                    continue;
                }
                let k = d.map(|d| (&was.decks[d], &now.decks[d]));
                if let Some((a, z)) = k {
                    // (With another track everything of the deck is new; at an end it stops; synced it goes along.)
                    if a.gen != z.gen && n != "track" || n == "playing" && (z.position < 0.05 || z.position > z.duration - 0.05) {
                        continue;
                    }
                    // (SLIP REVERSE's own slip lasts as long as a hand is on the platter.)
                    if n == "slip" && (z.scratch || a.scratch) {
                        continue;
                    }
                    // (Plugged in, the unit says where its faders stand: a stopped deck takes that.)
                    if n == "tempo" && name == "cable" && !z.playing || n == "tempo" && a.synced && z.synced && (!z.playing || !a.playing || (x / y - 1.0).abs() < 0.045) || n == "key shift" && z.key_sync || n == "master" && plays {
                        continue;
                    }
                }
                let other = d.is_some() && d != own && own.is_some();
                let label = format!("{n}{}", if other { " of another deck" } else { "" });
                if !may(&name, &label) {
                    seen.entry(format!("{model:?} {name} | {label}")).or_insert(format!("deck {d:?}: {x:.3} became {y:.3}; {}", did.join("; ")));
                }
            }
            // Where the decks are: a hand on one control doesn't send another deck anywhere.
            for d in 0..decks as usize {
                let (a, z) = (&was.decks[d], &now.decks[d]);
                let steady = a.playing && z.playing && a.gen == z.gen && !a.scratch && !z.scratch && !a.reverse && !z.reverse && (a.rate - z.rate).abs() < 1e-3;
                if !steady || z.position > z.duration - 0.3 {
                    continue;
                }
                let mut off = z.position - a.position - a.rate * dt;
                let l = z.loop_end - z.loop_start;
                if l > 0.0 {
                    off -= l * (off / l).round();
                }
                // (Round the loop it was in until just now, too.)
                let was_l = a.loop_end - a.loop_start;
                if was_l > 0.0 && off.abs() > 0.06 {
                    let raw = z.position - a.position - a.rate * dt;
                    off = [raw + was_l, raw - was_l, off].into_iter().min_by(|x, y| x.abs().total_cmp(&y.abs())).unwrap();
                }
                let near = if z.synced && z.bpm > 0.0 { 1.05 * 60.0 / z.bpm } else { 0.06 };
                let label = format!("place{}", if own.is_some() && own != Some(d) { " of another deck" } else { "" });
                if off.abs() > near && !may(&name, &label) {
                    seen.entry(format!("{model:?} {name} | {label}")).or_insert(format!("deck {d}: {:.3} went to {:.3} in {dt:.3} s ({off:+.3}); {}", a.position, z.position, did.join("; ")));
                }
                end |= z.position > z.duration - 5.0;
            }
            out.extend(seen.into_iter().map(|(key, why)| Seen { key, step: i, why }));
        }
        for (f, _) in std::mem::take(&mut b.faults) {
            // (A deck that stands still takes the tempo fader as it is; a closed master is silent; after the cable the
            // AZ says the pad mode of its two upper decks only.)
            let heard = |k: &perform_engine::state::DeckSnap| k.playing && k.volume > 0.0 && !(k.xf_assign == 0 && before.crossfader > 0.99) && !(k.xf_assign == 2 && before.crossfader < 0.01);
            let none = !before.decks.iter().any(heard);
            // (A deck nobody hears takes its knobs where they stand; one that follows another ignores its tempo fader.)
            let still = match h {
                Hand::Move("tempo", d, ..) => { let k = &before.decks[d as usize]; !k.playing || k.synced && !k.master }
                Hand::Move("fader", d, ..) => !before.decks[d as usize].playing,
                Hand::Move("eq_low" | "eq_mid" | "eq_high" | "trim" | "colour", d, ..) => !heard(&before.decks[d as usize]),
                _ => false,
            };
            // (Backwards to the start of the track is an end, too.)
            if f.ends_with("stops by itself") && b.snap().decks.iter().any(|k| !k.playing && k.position < 0.05 && k.loaded) {
                continue;
            }
            // (Out of the fader's reach the range is widened instead: the tempo itself stays.)
            let wide = matches!(h, Hand::Move("tempo", d, ..) if before.decks[d as usize].pitch_range != b.snap().decks[d as usize].pitch_range);
            if f.contains("jumps to where") && (still || none || wide) || f.starts_with("silence") && (b.snap().fx.iter().any(|f| f.on && f.kind == perform_engine::fx::FxKind::VinylBrake) || before.master_volume < 0.3 || b.snap().colour.value.iter().any(|v| (v - 0.5).abs() > 0.4) || b.snap().decks.iter().any(|k| (k.filter - 0.5).abs() > 0.4) || b.snap().decks.iter().any(|k| k.playing && k.position < 0.05) || b.snap().master_volume < 0.3 || b.snap().decks.iter().any(|k| k.playing && k.stems.on == [false; 4])) || f.contains("light hot cue pad") && pulled {
                continue;
            }
            let f = f.split([',', '(']).next().unwrap_or("").trim().to_string();
            out.push(Seen { key: format!("{model:?} FAULT {f}"), step: i, why: format!("{h:?}; fx {:?}; {:?} {:?} {:?}; {:?}", b.snap().fx.iter().filter(|f| f.on || f.active).map(|f| (f.kind, f.channel, f.depth, f.beats)).collect::<Vec<_>>(), before.decks[..3].iter().map(|k| (k.pitch, k.synced, k.master, k.playing)).collect::<Vec<_>>(), before.decks[..3].iter().map(|k| (k.eq, k.filter)).collect::<Vec<_>>(), before.colour.value, b.log[log.min(b.log.len())..].iter().filter(|e| !e.did.is_empty()).map(|e| (e.did.clone(), e.note.clone())).take(3).collect::<Vec<_>>()) });
        }
        if end {
            break;
        }
    }
    out
}

fn shrink(model: Model, steps: &[Step], key: &str) -> (Vec<Step>, String) {
    let fails = |s: &[Step]| play(model, s).into_iter().find(|x| x.key == key).map(|x| (x.step, x.why));
    let mut s = steps.to_vec();
    let mut why = String::new();
    if let Some((at, w)) = fails(&s) {
        s.truncate(at + 1);
        why = w;
    }
    let mut chunk = (s.len() / 2).max(1);
    loop {
        let (mut i, mut cut) = (0, false);
        while i < s.len() {
            let mut t = s.clone();
            t.drain(i..(i + chunk).min(t.len()));
            match fails(&t) {
                Some((_, w)) => (s, why, cut) = (t, w, true),
                None => i += chunk,
            }
        }
        if chunk == 1 && !cut {
            return (s, why);
        }
        chunk = if cut { chunk } else { (chunk / 2).max(1) };
    }
}

type Found = BTreeMap<String, (usize, u64, usize, String, Model)>;
fn hunt(from: u64, runs: u64, n: usize) -> Found {
    let threads = env("ROBOT_THREADS").unwrap_or(4);
    let mut all: Found = BTreeMap::new();
    songs();
    std::thread::scope(|sc| {
        let jobs: Vec<_> = (0..threads)
            .map(|t| {
                sc.spawn(move || {
                    let mut v = Vec::new();
                    for seed in (from + t..from + runs).step_by(threads as usize) {
                        let model = ALL[seed as usize % 3];
                        v.push((seed, model, play(model, &script(model, seed, n))));
                    }
                    v
                })
            })
            .collect();
        for (seed, model, bad) in jobs.into_iter().flat_map(|j| j.join().unwrap()) {
            for x in bad {
                let e = all.entry(x.key).or_insert((0, seed, x.step, x.why.clone(), model));
                e.0 += 1;
                if x.step < e.2 {
                    (e.1, e.2, e.3) = (seed, x.step, x.why);
                }
            }
        }
    });
    all
}

/// Without a DDJ's table (it comes with rekordbox) that unit is skipped.
#[test]
fn a_control_changes_what_it_is_for_and_nothing_else() {
    let bad: Vec<String> = hunt(1, 60, 50).into_iter().map(|(k, f)| format!("{k} (seed {}): {}", f.1, f.3)).collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// `ROBOT_RUNS=300 cargo test --profile fasttest -p perform_engine --test robot_gear -- --ignored --nocapture`
/// (`ROBOT_SHRINK=1`: each by the fewest presses.)
#[test]
#[ignore = "long: the hunt itself"]
fn a_long_night_on_the_gear() {
    let (runs, n) = (env("ROBOT_RUNS").unwrap_or(150), env("ROBOT_STEPS").unwrap_or(60) as usize);
    let t0 = std::time::Instant::now();
    let found = hunt(env("ROBOT_FROM").unwrap_or(1), runs, n);
    println!("[gear] {runs} sets of {n} presses in {:.1} s, {} kinds", t0.elapsed().as_secs_f64(), found.len());
    let few = |key: &str, seed: u64, model: Model| {
        let (s, why) = shrink(model, &script(model, seed, n), key);
        format!("{why}\n      {}", s.iter().map(|x| format!("{:?}, then {:.2} s", x.0, x.1)).collect::<Vec<_>>().join("\n      "))
    };
    let few = &few;
    if env("ROBOT_SHRINK").is_some() {
        let only = std::env::var("ROBOT_ONLY").unwrap_or_default();
        let v: Vec<_> = found.iter().filter(|(k, _)| only.split(';').any(|o| k.contains(o))).collect();
        for part in v.chunks(env("ROBOT_THREADS").unwrap_or(4) as usize) {
            let told: Vec<String> = std::thread::scope(|s| {
                let j: Vec<_> = part.iter().map(|&(k, f)| s.spawn(move || format!("{k}  [{}, seed {}]\n    {}", f.0, f.1, few(k, f.1, f.4)))).collect();
                j.into_iter().map(|j| j.join().unwrap()).collect()
            });
            println!("{}", told.join("\n"));
        }
    } else {
        for (k, f) in &found {
            println!("{k}  [{}, seed {}]  {}", f.0, f.1, f.3);
        }
    }
}
