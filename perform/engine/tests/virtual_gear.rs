//! Virtual DDJ-FLX10, XDJ-AZ and DDJ-FLX4 (`controller_sim::units`, bytes from documents, not from
//! our maps) played by physical actions through Summit's controller code into the engine, offline.
//!
//! In the release run: every control against its label, a sloppy DJ, a pulled cable, a short set.
//! Long: `cargo test --profile fasttest -p perform_engine --test virtual_gear -- --ignored --nocapture`
//! plays the ten-minute sets; `SETS_OUT=<dir>` writes them with their logs.
//! The DDJ maps come from rekordbox's tables: skipped where rekordbox isn't installed.
use std::sync::Arc;

use perform_engine::controller::map::{Binding, ControllerMap, Encoding, Layer};
use perform_engine::controller_sim::booth::{summit_map, Booth, Song};
use perform_engine::controller_sim::units::{Kind, Model, Pads, Per, Proof, Unit};
use perform_engine::grid::GridSet;
use perform_engine::stems::StemSet;
use perform_engine::{Command, Track};

const SR: u32 = 48_000;
const ALL: [Model; 3] = [Model::Flx10, Model::Az, Model::Flx4];

// ------------------------------------------------------------------ music

#[derive(Clone, Copy, PartialEq)]
enum Style {
    House,
    HipHop,
    Pop,
    Dnb,
}

/// A made-up track with real parts (drums, bass, chords, a voice-like lead). Attacks are rounded
/// off, so a click by the engine stands out against it.
fn song(name: &str, style: Style, bpm: f64, root: f64, secs: f64) -> Song {
    let n = (secs * SR as f64) as usize;
    let (mut dr, mut bs, mut ch, mut vo) = (vec![0f32; 2 * n], vec![0f32; 2 * n], vec![0f32; 2 * n], vec![0f32; 2 * n]);
    let tau = std::f64::consts::TAU;
    let beat = 60.0 / bpm;
    let mut hit = |at: f64, len: f64, f: &dyn Fn(f64) -> f64| {
        let i0 = (at * SR as f64) as usize;
        for k in 0..(len * SR as f64) as usize {
            if i0 + k >= n {
                break;
            }
            let t = k as f64 / SR as f64;
            let edge = (t / 0.003).min(1.0) * ((len - t) / 0.01).min(1.0);
            let y = (f(t) * edge) as f32;
            dr[2 * (i0 + k)] += y;
            dr[2 * (i0 + k) + 1] += y;
        }
    };
    let kick = |t: f64| 0.42 * (-t * 11.0).exp() * (tau * (48.0 * t + 3.2 * (1.0 - (-t * 38.0).exp()))).sin();
    let snare = |t: f64| 0.10 * (-t * 17.0).exp() * [187.0, 331.0, 533.0, 811.0, 1290.0, 1733.0].iter().map(|f| (tau * f * t).sin()).sum::<f64>();
    let hat = |t: f64| 0.012 * (-t * 55.0).exp() * [3170.0, 3990.0, 4730.0, 5510.0].iter().map(|f| (tau * f * t).sin()).sum::<f64>();
    for b in 0..(secs / beat) as usize {
        let t = b as f64 * beat;
        let bar = b % 4;
        match style {
            Style::House | Style::Pop => {
                hit(t, 0.35, &kick);
                if bar % 2 == 1 {
                    hit(t, 0.2, &snare);
                }
                hit(t + 0.5 * beat, 0.08, &hat);
            }
            Style::HipHop => {
                if bar == 0 || bar == 2 {
                    hit(t, 0.4, &kick);
                } else {
                    hit(t, 0.25, &snare);
                }
                if bar == 1 {
                    hit(t + 0.75 * beat, 0.3, &kick);
                }
                hit(t + 0.5 * beat, 0.08, &hat);
            }
            Style::Dnb => {
                if bar == 0 {
                    hit(t, 0.3, &kick);
                }
                if bar % 2 == 1 {
                    hit(t, 0.2, &snare);
                }
                if bar == 2 {
                    hit(t + 0.5 * beat, 0.3, &kick);
                }
                hit(t + 0.5 * beat, 0.06, &hat);
            }
        }
    }
    const CHORDS: [[f64; 3]; 4] = [[0.0, 3.0, 7.0], [-4.0, 0.0, 3.0], [-9.0, -5.0, 0.0], [-2.0, 2.0, 5.0]];
    const TUNE: [f64; 8] = [12.0, 15.0, 14.0, 10.0, 12.0, 7.0, 10.0, 12.0];
    let hz = |semi: f64| root * 2f64.powf(semi / 12.0);
    let (mut ph, mut pb, mut pv) = ([0f64; 3], 0f64, 0f64);
    let dt = 1.0 / SR as f64;
    let glide = 1.0 - (-dt / 0.012f64).exp();
    let (mut fc, mut fb, mut fv) = ([hz(0.0), hz(3.0), hz(7.0)], hz(-12.0), hz(12.0));
    for i in 0..n {
        let t = i as f64 * dt;
        let b = t / beat;
        let c = CHORDS[(b / 4.0) as usize % 4];
        let duck = 1.0 - 0.45 * (-(b.fract() * beat) * 9.0).exp();
        let mut y = [0f64; 2];
        for k in 0..3 {
            fc[k] += glide * (hz(c[k]) - fc[k]);
            ph[k] = (ph[k] + fc[k] * dt).fract();
            let v = (1..6).map(|h| (tau * h as f64 * ph[k]).sin() / (h * h) as f64).sum::<f64>();
            y[0] += v * [1.0, 0.7, 0.5][k];
            y[1] += v * [0.5, 0.7, 1.0][k];
        }
        ch[2 * i] = (0.05 * duck * y[0]) as f32;
        ch[2 * i + 1] = (0.05 * duck * y[1]) as f32;
        fb += glide * (hz(c[0] - 12.0) - fb);
        pb = (pb + fb * dt).fract();
        let on = 0.6 + 0.4 * (tau * (b * 0.5 + 0.25)).sin();
        let v = (0.13 * on * ((tau * pb).sin() + 0.3 * (2.0 * tau * pb).sin())) as f32;
        bs[2 * i] = v;
        bs[2 * i + 1] = v;
        fv += glide * (hz(TUNE[(b / 2.0) as usize % 8]) - fv);
        pv = (pv + fv * (1.0 + 0.006 * (tau * 5.2 * t).sin()) * dt).fract();
        let words = (0.5 - 0.5 * (tau * b * if style == Style::HipHop { 2.0 } else { 0.5 }).cos()) * if (b / 16.0) as usize % 2 == 1 { 1.0 } else { 0.25 };
        let v = (0.09 * words * ((tau * pv).sin() + 0.6 * (2.0 * tau * pv).sin() + 0.35 * (3.0 * tau * pv).sin())) as f32;
        vo[2 * i] = v;
        vo[2 * i + 1] = v;
    }
    let mix: Vec<f32> = (0..2 * n).map(|i| dr[i] + bs[i] + ch[i] + vo[i]).collect();
    let grid = GridSet::from_json(&format!(r#"{{"static":{{"bpm":{bpm},"first_beat":0.0,"beats_per_bar":4}}}}"#), SR).unwrap();
    Song {
        name: name.into(),
        bpm,
        key: ((69.0 + 12.0 * (root / 440.0).log2()).round() as i64).rem_euclid(12) as i8 + 12,
        track: Arc::new(Track::from_samples(mix, SR, Some(bpm))),
        grid: Arc::new(grid),
        stems: Some(Arc::new(StemSet::from_f32([&vo, &dr, &bs], SR, name))),
    }
}

/// The sharpest edge (second difference) in the songs, for the click detector.
fn sharpest(songs: &[Song]) -> f32 {
    let mut m = 0f32;
    for s in songs {
        let t = &s.track;
        let x: Vec<f32> = (0..t.frames.min(60 * SR as usize)).map(|i| t.samples[2 * i]).collect();
        m = x.windows(3).fold(m, |m, w| m.max((w[2] - 2.0 * w[1] + w[0]).abs()));
    }
    m
}

/// The map with the bindings a DDJ's jogs and faders need, when Summit's own lacks them: the rest
/// of the engine can then be played. `None` when nothing was missing.
fn completed(model: Model) -> Option<(ControllerMap, Vec<String>)> {
    let mut map = summit_map(model)?;
    let u = Unit::new(model);
    let mut added = Vec::new();
    for (name, action, mode) in [
        ("touch", "deck.jog_touch", ""),
        ("jog_top", "deck.jog", "auto"),
        ("jog_side", "deck.jog", "nudge"),
        ("fader", "deck.volume", ""),
        ("crossfader", "crossfader", ""),
    ] {
        let row = u.row(name).unwrap();
        for d in 0..if row.per == Per::One { 1 } else { u.decks() } {
            let m = u.place_of(name, d);
            let midi = format!("{:02X} {:02X}", m[0], m[1]);
            if map.inputs.iter().any(|b| b.midi == midi) {
                continue;
            }
            added.push(format!("{name} {midi}"));
            let abs = row.kind == Kind::Knob14;
            map.inputs.push(Binding {
                lsb: abs.then(|| format!("{:02X} {:02X}", m[0], m[1] + 0x20)),
                enc: match row.kind {
                    Kind::Knob14 => Encoding::Abs14,
                    Kind::Jog => Encoding::RelOffset,
                    _ => Encoding::Button,
                },
                midi,
                layer: Layer::Any,
                deck: (row.per != Per::One).then_some(d),
                action: action.into(),
                params: if mode.is_empty() { serde_json::Value::Null } else { serde_json::json!({ "mode": mode }) },
                label: name.into(),
                note: None,
                invert: false,
                takeover: None,
                scale: None,
                press_only: false,
            });
        }
    }
    Some((map, added))
}

fn booth(model: Model, songs: &[Song]) -> Option<Booth> {
    let mut b = if model == Model::Az {
        Booth::new(model, SR)?
    } else {
        let Some((map, added)) = completed(model) else {
            eprintln!("no map for {model:?} (rekordbox isn't installed): skipped");
            return None;
        };
        if !added.is_empty() {
            eprintln!("{model:?}: missing in Summit's map, added here to play on: {}", added.join(", "));
        }
        Booth::with_map(model, Some(map), SR)
    };
    b.crate_ = songs.to_vec();
    b.click_above = 3.0 * sharpest(songs);
    b.screen(Command::MasterVolume { value: 1.0 });
    Some(b)
}

// ------------------------------------------------------------------ every control, one by one

/// Press / move `what` on a unit with deck 1 playing and deck 2 cued up, and look.
fn check(b: &mut Booth, what: &str) -> Result<(), String> {
    let ok = |yes: bool, got: String| if yes { Ok(()) } else { Err(got) };
    let s0 = b.snap();
    let tap = |b: &mut Booth, n: &'static str, d: u8| {
        b.press(n, d);
        b.run(0.25);
        b.snap()
    };
    let shift = |b: &mut Booth, n: &'static str, d: u8| {
        b.shift_press(n, d);
        b.run(0.15);
        b.snap()
    };
    let d0 = |s: &perform_engine::state::Snapshot| s.decks[0];
    let near = |a: f64, b: f64, tol: f64| (a - b).abs() < tol;
    macro_rules! knob {
        ($n:expr, $get:expr) => {{
            for (to, want) in [(0.2, 0.2), (0.8, 0.8)] {
                b.move_to($n, 0, to, 0.3);
                b.run(0.4);
                let v: f64 = $get(&b.snap());
                if !near(v, want, 0.03) {
                    return Err(format!("at {to}: {v:.3}"));
                }
            }
            Ok(())
        }};
    }
    match what {
        "play" => {
            let s = tap(b, "play", 1);
            ok(s.decks[1].playing, "deck 2 doesn't start".into())
        }
        "cue (deck playing)" => {
            let s = tap(b, "cue", 0);
            ok(!s.decks[0].playing && near(s.decks[0].position, s.decks[0].cue_point, 0.02), format!("{:?}", s.decks[0].position))
        }
        "cue (held)" => {
            b.hold("cue", 1, 0.5);
            b.run(0.3);
            let on = b.snap().decks[1].running;
            b.run(0.5);
            ok(on && !b.snap().decks[1].running, "no preview, or it doesn't end".into())
        }
        "SHIFT + cue" => {
            let s = shift(b, "cue", 0);
            ok(s.decks[0].position < 1.0, format!("at {:.1} s, not back at the start", s.decks[0].position))
        }
        "sync" => {
            let s = tap(b, "sync", 1);
            ok(s.decks[1].synced || near(s.decks[1].bpm * s.decks[1].rate, s0.decks[0].bpm * s0.decks[0].rate, 0.05), format!("deck 2 at {:.2}", s.decks[1].bpm * s.decks[1].rate))
        }
        "sync again (off)" => {
            tap(b, "sync", 1);
            let s = tap(b, "sync", 1);
            ok(!s.decks[1].synced, "stays on".into())
        }
        "master" => {
            tap(b, "play", 1);
            let s = match b.unit.model {
                Model::Flx10 => shift(b, "sync", 1),
                _ => tap(b, "master", 1),
            };
            ok(s.master == 1, format!("master {}", s.master))
        }
        "key_sync" => {
            let s = tap(b, "key_sync", 1);
            ok(s.decks[1].key_sync, "off".into())
        }
        "keylock" => {
            let s = tap(b, "keylock", 0);
            ok(s.decks[0].keylock != s0.decks[0].keylock, "no change".into())
        }
        "quantize" => {
            let s = tap(b, "quantize", 0);
            ok(s.decks[0].quantize != s0.decks[0].quantize, "no change".into())
        }
        "slip" => {
            let s = tap(b, "slip", 0);
            ok(s.decks[0].slip, "off".into())
        }
        "slip_reverse (held)" => {
            b.hold("slip_reverse", 0, 0.4);
            b.run(0.25);
            let back = b.snap().decks[0].reverse;
            b.run(0.4);
            ok(back && !b.snap().decks[0].reverse, "doesn't run backwards while held".into())
        }
        "tempo_reset" => {
            b.move_to("tempo", 0, 0.75, 0.3);
            b.run(0.4);
            let s = tap(b, "tempo_reset", 0);
            ok(near(s.decks[0].rate, 1.0, 1e-4), format!("rate {:.4}", s.decks[0].rate))
        }
        "tempo range" => {
            let s = match b.unit.model {
                Model::Flx10 => shift(b, "tempo_reset", 0),
                Model::Flx4 => shift(b, "sync", 0),
                Model::Az => tap(b, "tempo_range", 0),
            };
            ok(s.decks[0].pitch_range != s0.decks[0].pitch_range, "no change".into())
        }
        "tempo" => {
            b.move_to("tempo", 0, 0.75, 0.3); // towards the DJ: faster
            b.run(0.4);
            let s = b.snap();
            ok(near(s.decks[0].pitch, 0.5, 0.01) && s.decks[0].rate > 1.0, format!("pitch {:.3}", s.decks[0].pitch))
        }
        "loop_in, loop_out" => {
            tap(b, "loop_in", 0);
            b.run(1.0);
            let s = tap(b, "loop_out", 0);
            ok(!d0(&s).loop_start.is_nan(), "no loop".into())
        }
        "loop_4" => {
            let s = tap(b, "loop_4", 0);
            ok(d0(&s).loop_beats == 4.0, format!("{} beats", d0(&s).loop_beats))
        }
        "loop_4 again (out)" => {
            tap(b, "loop_4", 0);
            let s = tap(b, "loop_4", 0);
            ok(d0(&s).loop_start.is_nan(), "still looping".into())
        }
        "halve and double a loop" => {
            tap(b, "loop_4", 0);
            b.run(0.3);
            let (h, d) = if b.unit.model == Model::Flx10 { ("loop_in", "loop_out") } else { ("call_left", "call_right") };
            let s = tap(b, h, 0);
            if d0(&s).loop_beats != 2.0 {
                return Err(format!("{h}: {} beats", d0(&s).loop_beats));
            }
            let s = tap(b, d, 0);
            ok(d0(&s).loop_beats == 4.0, format!("{d}: {} beats", d0(&s).loop_beats))
        }
        "jump_fwd" | "jump_back" => {
            let n = if what == "jump_fwd" { "jump_fwd" } else { "jump_back" };
            let s = tap(b, n, 0);
            let moved = (d0(&s).position - d0(&s0).position - 0.25) * d0(&s0).bpm / 60.0;
            ok(near(moved, if n == "jump_fwd" { 4.0 } else { -4.0 }, 1.0), format!("{moved:.1} beats"))
        }
        "memory cue: set, call back" => {
            let at = s0.decks[1].position;
            if b.unit.model == Model::Az {
                tap(b, "memory", 1);
            } else {
                shift(b, if b.unit.model == Model::Flx10 { "call_left" } else { "call_right" }, 1);
            }
            b.screen(Command::Seek { deck: 1, seconds: at + 5.0 });
            b.run(0.1);
            let s = tap(b, "call_left", 1);
            ok(near(s.decks[1].position, at, 0.05), format!("at {:.2}, not {at:.2}", s.decks[1].position))
        }
        "touch + jog_top (scratch)" => {
            b.down("touch", 0);
            b.run(0.1);
            let held = d0(&b.snap()).scratch;
            b.scratch(0, 0.25, 0.5, 1);
            b.run(0.25);
            let p = d0(&b.snap()).position;
            b.run(0.6);
            b.up("touch", 0);
            b.run(1.0);
            let s = b.snap();
            ok(held && !d0(&s).scratch && d0(&s).playing, format!("held {held}, at {p:.2}"))
        }
        "a quarter turn = 0.45 s" => {
            b.down("touch", 1);
            b.run(0.1);
            let p0 = b.snap().decks[1].position;
            b.scratch(1, 0.25, 0.6, 1);
            b.run(0.31);
            let p1 = b.snap().decks[1].position;
            b.run(0.5);
            b.up("touch", 1);
            b.run(0.2);
            ok(near(p1 - p0, 0.45, 0.08), format!("{:.2} s", p1 - p0))
        }
        "jog_side (bend)" => {
            b.nudge(0, 0.3, 0.4);
            b.run(0.2);
            let s = b.snap();
            b.run(1.0);
            let after = b.snap();
            ok(d0(&s).speed > 1.003 && near(d0(&after).speed, d0(&after).rate, 0.002), format!("speed {:.4}, then {:.4}", d0(&s).speed, d0(&after).speed))
        }
        "trim" => {
            b.move_to("trim", 0, 0.8, 0.3);
            b.run(0.4);
            let s = b.snap();
            ok(near(d0(&s).trim_db, 7.2, 0.8), format!("{:.1} dB", d0(&s).trim_db))
        }
        "eq_high" => knob!("eq_high", |s: &perform_engine::state::Snapshot| s.decks[0].eq[2]),
        "eq_mid" => knob!("eq_mid", |s: &perform_engine::state::Snapshot| s.decks[0].eq[1]),
        "eq_low" => knob!("eq_low", |s: &perform_engine::state::Snapshot| s.decks[0].eq[0]),
        "fader" => knob!("fader", |s: &perform_engine::state::Snapshot| s.decks[0].volume),
        "crossfader" => knob!("crossfader", |s: &perform_engine::state::Snapshot| s.crossfader),
        "master_level" => knob!("master_level", |s: &perform_engine::state::Snapshot| s.master_volume),
        "phones_mix" => knob!("phones_mix", |s: &perform_engine::state::Snapshot| s.cue_mix),
        "phones_level" => knob!("phones_level", |s: &perform_engine::state::Snapshot| s.headphone_volume),
        "colour" => knob!("colour", |s: &perform_engine::state::Snapshot| if s.colour.value[0] != 0.5 { s.colour.value[0] } else { s.decks[0].filter }),
        "pfl" => {
            let s = tap(b, "pfl", 1);
            ok(s.decks[1].pfl != s0.decks[1].pfl, "no change".into())
        }
        "crossfader assign" => {
            let s = tap(b, "xf_thru", 0);
            ok(d0(&s).xf_assign == 1, format!("side {}", d0(&s).xf_assign))
        }
        "colour type buttons" => {
            use perform_engine::fx::ColourKind as C;
            for (n, k) in [("colour_space", C::Space), ("colour_echo", C::DubEcho), ("colour_crush", C::Crush), ("colour_pitch", C::Pitch), ("colour_noise", C::Noise), ("colour_filter", C::Filter)] {
                let s = tap(b, n, 0);
                if s.colour.kind != k {
                    return Err(format!("{n}: {:?}", s.colour.kind));
                }
            }
            Ok(())
        }
        "stem buttons" => {
            for (n, i) in [("part_vocal", 0), ("part_drums", 1), ("part_inst", 3)] {
                let s = tap(b, n, 0);
                if d0(&s).stems.on[i] {
                    return Err(format!("{n} doesn't mute"));
                }
                tap(b, n, 0);
            }
            Ok(())
        }
        "Beat FX: echo, channel 1, on, off" => {
            if b.unit.model == Model::Flx10 {
                tap(b, "fx_kind", 1);
                tap(b, "fx_channel", 0);
            } else {
                b.down("fx_ch1", 0);
                b.run(0.1);
            }
            let s = tap(b, "fx_on", 0);
            if !(s.fx[0].on && s.fx[0].channel == 0) {
                return Err(format!("on {}, channel {} (4 decks up: master)", s.fx[0].on, s.fx[0].channel));
            }
            let s = tap(b, "fx_on", 0);
            ok(!s.fx[0].on, "stays on".into())
        }
        "Beat FX on channel 2" => {
            b.down("fx_ch2", 0);
            b.run(0.1);
            let s = tap(b, "fx_on_ch2", 0);
            ok(s.fx.iter().any(|f| f.on && f.channel == 1), format!("{:?}", s.fx.iter().map(|f| (f.on, f.channel)).collect::<Vec<_>>()))
        }
        "Beat FX select" => {
            let s = tap(b, "fx_select", 0);
            ok(s.fx[0].kind != s0.fx[0].kind, "the effect stays the same".into())
        }
        "Beat FX beats" => {
            let s = tap(b, "fx_beat_up", 0);
            let up = s.fx[0].beats;
            let s = tap(b, "fx_beat_down", 0);
            ok(up > s0.fx[0].beats && s.fx[0].beats < up, format!("{} → {up} → {}", s0.fx[0].beats, s.fx[0].beats))
        }
        "fx_depth" => knob!("fx_depth", |s: &perform_engine::state::Snapshot| s.fx[0].depth),
        "load, browse" => {
            let deck = 1;
            if b.unit.has("browse") {
                let m = b.unit.message("browse", 0);
                let before = b.cursor;
                b.raw(&[m[0], m[1], 1]);
                if b.cursor != before + 1 {
                    return Err(format!("the browse knob moved {} rows", b.cursor as i64 - before as i64));
                }
            }
            let gen = s0.decks[1].gen;
            let s = tap(b, "load", deck);
            ok(s.decks[1].gen != gen, "nothing loaded".into())
        }
        "hot cue pads: set, jump, delete" => {
            b.mode(0, Pads::HotCue);
            b.pad(0, 2);
            b.run(0.2);
            let at = d0(&b.snap()).hotcues[2];
            if at.is_nan() {
                return Err("pad 3 sets nothing".into());
            }
            b.run(2.0);
            b.pad(0, 2);
            b.run(0.1);
            let p = d0(&b.snap()).position;
            if p > at + 1.2 {
                return Err(format!("pad 3 doesn't jump back: at {p:.2}, cue {at:.2}"));
            }
            b.down("shift", 0);
            b.run(0.05);
            b.pad(0, 2);
            b.run(0.1);
            b.up("shift", 0);
            b.run(0.1);
            ok(d0(&b.snap()).hotcues[2].is_nan(), "SHIFT + pad 3 doesn't delete".into())
        }
        "beat jump pads" => {
            b.mode(0, Pads::BeatJump);
            let p0 = d0(&b.snap()).position;
            b.pad(0, 5);
            b.run(0.2);
            let m = (d0(&b.snap()).position - p0 - 0.2) * s0.decks[0].bpm / 60.0;
            ok(near(m, 4.0, 0.6), format!("pad 6: {m:.1} beats"))
        }
        "beat loop pads" => {
            b.mode(0, Pads::BeatLoop);
            b.pad(0, 2);
            b.run(0.2);
            let l = d0(&b.snap()).loop_beats;
            ok(l == 1.0, format!("pad 3: {l} beats"))
        }
        "pad FX (while held)" => {
            b.mode(0, Pads::PadFx);
            b.hold_pad(0, 5, 0.5);
            b.run(0.3);
            let on = b.snap().fx[2].on;
            b.run(0.4);
            ok(on && !b.snap().fx[2].on, format!("on while held: {on}"))
        }
        "key shift pads" => {
            b.mode(0, Pads::KeyShift);
            b.pad(0, 1);
            b.run(0.2);
            let k = d0(&b.snap()).key_shift;
            ok(k != 0.0, "pad 2 does nothing".into())
        }
        "stems pads" => {
            b.mode(0, Pads::Stems);
            b.pad(0, 0);
            b.run(0.2);
            let off = !d0(&b.snap()).stems.on[0];
            b.pad(0, 0);
            b.run(0.2);
            ok(off && d0(&b.snap()).stems.on[0], "pad 1 doesn't mute and bring back the vocal".into())
        }
        "sampler pads" => Err("Summit has no sampler".into()),
        "smart_fader, smart_cfx" => {
            let n = b.log.len();
            tap(b, "smart_fader", 0);
            tap(b, "smart_cfx", 0);
            ok(b.log[n..].iter().any(|e| !e.did.is_empty()), "nothing happens".into())
        }
        "instant double" => {
            b.hold("instant_double", 1, 0.8);
            b.run(1.0);
            let s = b.snap();
            ok(s.decks[1].playing && near(s.decks[0].position, s.decks[1].position, 0.02), "deck 2 is no double".into())
        }
        "deck 3 plays" => {
            b.put(2, &b.crate_[1].clone());
            b.run(0.3);
            let s = tap(b, "play", 2);
            ok(s.decks[2].playing, "no".into())
        }
        _ => panic!("no such check: {what}"),
    }
}

/// (check, units that have the control)
fn checks() -> Vec<(&'static str, &'static [Model])> {
    use Model::*;
    const A: &[Model] = &[Flx10, Az, Flx4];
    const D: &[Model] = &[Flx10, Flx4];
    const F: &[Model] = &[Flx10, Az];
    vec![
        ("play", A), ("cue (deck playing)", A), ("cue (held)", A), ("SHIFT + cue", D), ("sync", A), ("sync again (off)", A), ("master", A),
        ("key_sync", F), ("keylock", &[Az]), ("quantize", F), ("slip", F), ("slip_reverse (held)", &[Flx10]), ("tempo_reset", F),
        ("tempo range", A), ("tempo", A), ("loop_in, loop_out", A), ("loop_4", A), ("loop_4 again (out)", A), ("halve and double a loop", D),
        ("jump_fwd", F), ("jump_back", F), ("memory cue: set, call back", A), ("touch + jog_top (scratch)", A), ("a quarter turn = 0.45 s", A),
        ("jog_side (bend)", A), ("trim", D), ("eq_high", D), ("eq_mid", D), ("eq_low", D), ("fader", D), ("crossfader", D),
        ("master_level", D), ("phones_mix", D), ("phones_level", D), ("colour", D), ("pfl", D), ("crossfader assign", &[Flx10]),
        ("colour type buttons", &[Flx10]), ("stem buttons", &[Flx10]), ("Beat FX: echo, channel 1, on, off", D), ("Beat FX on channel 2", &[Flx4]),
        ("Beat FX select", &[Flx4]), ("Beat FX beats", D), ("fx_depth", D), ("load, browse", A), ("hot cue pads: set, jump, delete", A),
        ("beat jump pads", A), ("beat loop pads", A), ("pad FX (while held)", A), ("key shift pads", A), ("stems pads", A), ("sampler pads", A),
        ("smart_fader, smart_cfx", &[Flx4]), ("instant double", &[Az]), ("deck 3 plays", F),
    ]
}

/// Controls known not to do what they say. A new name here needs a reason; one that works again
/// only prints a line (the maps are being worked on elsewhere).
const KNOWN: &[(Model, &str)] = &[];

#[test]
fn every_control_does_what_its_label_says() {
    let songs = [song("one", Style::House, 124.0, 220.0, 60.0), song("two", Style::House, 126.0, 261.6, 60.0), song("three", Style::Pop, 104.0, 196.0, 60.0)];
    let mut new = Vec::new();
    for model in ALL {
        let real = if model == Model::Az { None } else { summit_map(model) };
        if model != Model::Az && real.is_none() {
            continue;
        }
        for (what, on) in checks() {
            if !on.contains(&model) {
                continue;
            }
            let mut b = Booth::with_map(model, real.clone(), SR);
            b.forget_audio();
            b.crate_ = songs.to_vec();
            b.put(0, &songs[0]);
            b.put(1, &songs[1]);
            b.run(0.1);
            for d in 0..2 {
                b.screen(Command::Seek { deck: d, seconds: 20.0 * 60.0 / songs[d as usize].bpm * 2.0 });
            }
            b.run(0.05);
            b.press("cue", 1); // the cue point where it stands
            b.screen(Command::Play { deck: 0 });
            b.run(0.5);
            let r = check(&mut b, what);
            let bytes = b.log.iter().rev().find(|e| !e.bytes.is_empty()).map(|e| e.bytes.clone()).unwrap_or_default();
            let known = KNOWN.contains(&(model, what));
            match r {
                Err(e) => {
                    println!("{model:?}: {what}: {e} [last bytes {bytes}]{}", if known { " (known)" } else { "" });
                    if !known {
                        new.push(format!("{model:?}: {what}: {e} [last bytes {bytes}]"));
                    }
                }
                Ok(()) if known => println!("{model:?}: {what}: works now, take it off the list"),
                Ok(()) => {}
            }
        }
    }
    assert!(new.is_empty(), "{} controls don't do what they say:\n{}", new.len(), new.join("\n"));
}

#[test]
fn guesses_are_marked() {
    for m in ALL {
        let u = Unit::new(m);
        let guesses: Vec<_> = u.rows().iter().filter(|r| r.proof == Proof::Guess).map(|r| r.name).collect();
        let one: Vec<_> = u.rows().iter().filter(|r| r.proof == Proof::OneSource).map(|r| r.name).collect();
        println!("{}: {} controls, guessed: {guesses:?}, one source only: {one:?}", u.name(), u.rows().len());
        // No two controls may send the same bytes.
        let mut seen = std::collections::HashMap::new();
        for r in u.rows() {
            for d in 0..if r.per == Per::One { 1 } else { u.decks() } {
                let k = u.place_of(r.name, d);
                if let Some(o) = seen.insert(k, r.name) {
                    assert!(r.per == Per::Number || o == r.name, "{}: {} and {} both send {k:02X?}", u.name(), o, r.name);
                }
            }
        }
    }
}
