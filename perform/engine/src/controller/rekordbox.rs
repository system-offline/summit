//! rekordbox controller-map importer: reads one of the `*.midi.csv` files rekordbox ships in its
//! app bundle (read-only; never copied into the repo) and turns it into a Summit
//! [`ControllerMap`], with the list of functions Summit could not map.
//!
//! CSV columns: `name, function, type, input, deck1..deck4, output, deck1..deck4, option,
//! comment`. `input`/`output` are status + data1 in hex ("900B"). A deck column holds either the
//! MIDI channel (decimal, ORed into the status) or a whole message ("9646"); an empty deck column
//! with a non-empty input means a global control. `KnobSliderHiRes` is 14-bit with the LSB on
//! CC + 0x20; jogs are relative around 0x40, browse encoders two's complement. Pioneer controllers
//! send a different message when shifted, so no shift layer is needed.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Value};

use super::map::{hex, msg_key, Binding, ControllerMap, Encoding, Layer, Led, Options, Unmapped, FORMAT};

/// Where rekordbox 7 keeps its maps on this Mac.
pub const DEFAULT_DIR: &str = "/Applications/rekordbox 7/rekordbox.app/Contents/Resources/MidiMappings";
/// Pioneer compact/capacitive DDJ jog resolution assumed until calibrated (Mixxx uses 720 for DDJ-400/FLX4).
pub const PIONEER_JOG_TICKS: f64 = 720.0;
/// Estimated MIDI jog resolution for Pioneer full-size mechanical platters (DDJ-FLX10, DDJ-1000, DDJ-XZ,
/// CDJ-3000, etc.). Exact FLX10 MIDI ticks/rev is unverified on hardware and easily calibrated via `measure_jog`.
pub const PIONEER_MECHANICAL_JOG_TICKS: f64 = 2048.0;

/// Per-model Pioneer jog ticks per revolution default (overridden by `UnitPrefs::jog_ticks` when calibrated).
pub fn pioneer_jog_ticks_for(name: &str) -> f64 {
    let u = name.to_uppercase();
    if u.contains("XDJ-AZ") {
        crate::xdjaz_map::JOG_TICKS_PER_REV
    } else if u.contains("FLX10")
        || u.contains("DDJ-1000")
        || u.contains("DDJ-XZ")
        || u.contains("XDJ-XZ")
        || u.contains("DDJ-SZ")
        || u.contains("DDJ-RZ")
        || u.contains("DDJ-REV7")
        || u.contains("CDJ-")
    {
        PIONEER_MECHANICAL_JOG_TICKS
    } else {
        PIONEER_JOG_TICKS
    }
}

/// Pads in BEAT JUMP mode: pairs (REV, FWD) of 1, 2, 4, 8 beats (as the XDJ-AZ map).
const PAD_JUMP_BEATS: [f64; 8] = [-1.0, 1.0, -2.0, 2.0, -4.0, 4.0, -8.0, 8.0];
const PAD_KEY_SHIFT: [f64; 8] = [1.0, 2.0, 3.0, 4.0, -1.0, -2.0, -3.0, -4.0];

#[derive(Clone, Debug, Serialize)]
pub struct CsvFile {
    pub file: String,
    pub path: String,
    /// Controller name from the `@file` line.
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ImportResult {
    pub map: ControllerMap,
    pub mapped: usize,
    pub leds: usize,
    pub unmapped: usize,
}

/// The CSV maps in `dir` (default: rekordbox 7's bundle), sorted by name.
pub fn list(dir: Option<&Path>) -> Result<Vec<CsvFile>, String> {
    let dir: PathBuf = dir.map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(DEFAULT_DIR));
    let rd = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut v = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        let f = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
        if !f.ends_with(".midi.csv") {
            continue;
        }
        let name = std::fs::read_to_string(&p)
            .ok()
            .and_then(|t| t.lines().find(|l| l.starts_with("@file")).map(|l| l.split(',').nth(2).unwrap_or("").to_string()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| f.trim_end_matches(".midi.csv").to_string());
        v.push(CsvFile { file: f, path: p.to_string_lossy().into(), name });
    }
    v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(v)
}

/// Read and convert one CSV file (read-only).
pub fn import_file(path: &Path) -> Result<ImportResult, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let file = path.file_name().and_then(|s| s.to_str()).unwrap_or("map.csv");
    Ok(import_csv(&text, file))
}

fn slug(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            o.push(c.to_ascii_lowercase());
        } else if !o.ends_with('-') {
            o.push('-');
        }
    }
    o.trim_matches('-').to_string()
}

fn parse_msg(s: &str) -> Option<(u8, u8)> {
    let s = s.trim();
    if s.len() != 4 {
        return None;
    }
    let st = u8::from_str_radix(&s[0..2], 16).ok()?;
    let d1 = u8::from_str_radix(&s[2..4], 16).ok()?;
    (st & 0x80 != 0).then_some((st, d1))
}

/// Messages per deck from `base` + deck columns: Vec<(controller deck or None, status, data1)>.
fn expand(base: &str, cols: &[&str]) -> Vec<(Option<u8>, u8, u8)> {
    let b = parse_msg(base);
    let mut v = Vec::new();
    let mut any_deck = false;
    for (i, c) in cols.iter().enumerate() {
        let c = c.trim();
        if c.is_empty() {
            continue;
        }
        any_deck = true;
        if c.len() == 4 {
            if let Some((st, d1)) = parse_msg(c) {
                v.push((Some(i as u8), st, d1));
            }
        } else if let (Some((st, d1)), Ok(ch)) = (b, c.parse::<u8>()) {
            if ch < 16 {
                v.push((Some(i as u8), st | ch, d1));
            }
        }
    }
    if !any_deck {
        if let Some((st, d1)) = b {
            v.push((None, st, d1));
        }
    }
    v
}

/// [fx] PAD FX1 bank (16 pads): echoes, rolls, then gates and sweeps.
pub const PAD_FX1: [(&str, f64); 16] = [
    ("echo", 0.25),
    ("echo", 0.5),
    ("echo", 0.75),
    ("echo", 1.0),
    ("roll", 0.125),
    ("roll", 0.25),
    ("roll", 0.5),
    ("roll", 1.0),
    ("trans", 0.125),
    ("trans", 0.25),
    ("flanger", 4.0),
    ("phaser", 4.0),
    ("spiral", 0.5),
    ("reverb", 4.0),
    ("vinyl_brake", 1.0),
    ("helix", 0.5),
];
/// [fx] PAD FX2 bank: rolls 1/16 … 4 and in thirds, then mobius, trans 1/8 … 1, filter, noise, ping pong.
pub const PAD_FX2: [(&str, f64); 16] = [
    ("roll", 0.0625),
    ("roll", 0.125),
    ("roll", 0.25),
    ("roll", 0.5),
    ("roll", 1.0),
    ("roll", 2.0),
    ("roll", 4.0),
    ("triplet_roll", 1.0 / 3.0),
    ("mobius", 16.0),
    ("trans", 0.125),
    ("trans", 0.25),
    ("trans", 0.5),
    ("trans", 1.0),
    ("filter", 4.0),
    ("noise", 4.0),
    ("ping_pong", 0.5),
];
/// [ctlview] Pad modes in the order of the pads' notes (`97 <mode><pad>` on the DDJ-FLX10 and DDJ-FLX4).
pub const PAD_MODES: [&str; 8] = ["hot_cue", "pad_fx1", "beat_jump", "sampler", "stems", "pad_fx2", "beat_loop", "key_shift"];
/// [fx] Stems pads (the FLX10's KEYBOARD pad mode; Summit has no keyboard mode): pads 1–4 mute
/// vocal / drums / bass / inst, 5–8 stem FX while held (echo on the vocal, roll on the drums,
/// reverb on the vocal, trans on the drums), 9–12 solo, 13 all stems back.
fn stems_pad(i: usize) -> Option<(&'static str, Value)> {
    const PARTS: [u8; 4] = [1, 2, 4, 8];
    Some(match i {
        0..=3 => ("deck.stem_toggle", json!({"part": PARTS[i]})),
        4 => ("fx.pad", json!({"kind": "echo", "beats": 0.5, "part": 1})),
        5 => ("fx.pad", json!({"kind": "roll", "beats": 0.25, "part": 2})),
        6 => ("fx.pad", json!({"kind": "reverb", "beats": 4.0, "part": 1})),
        7 => ("fx.pad", json!({"kind": "trans", "beats": 0.125, "part": 2})),
        8..=11 => ("deck.stem_solo", json!({"part": PARTS[i - 8]})),
        12 => ("deck.stem_reset", Value::Null),
        _ => return None,
    })
}

/// rekordbox Beat FX names (FX select) → Summit effects. What Summit has no effect of the same name for plays the nearest
/// one: LOW CUT ECHO = Echo on mids and highs only, MT DELAY = Ping Pong (repeats that move), ENIGMA JET = Endless Phaser,
/// STRETCH = Vinyl Brake, SLIP ROLL = Roll, MOBIUS SAW / TRI = Mobius with a buzzing / a pure edge.
pub fn rekordbox_fx(name: &str) -> Option<&'static str> {
    Some(match name {
        "ECHO" | "LOWCUTECHO" => "echo",
        "DELAY" => "delay",
        "SPIRAL" => "spiral",
        "REVERB" => "reverb",
        "TRANS" => "trans",
        "FLANGER" => "flanger",
        // The manual: "the pitch continues to rise or fall", −64 … +64 beats. That is the endless phaser, not a flanger.
        "ENIGMAJET" => "endless_phaser",
        "PHASER" => "phaser",
        "ROLL" | "SLIPROLL" => "roll",
        "STRETCH" => "vinyl_brake",
        "MOBIUSSAW" | "MOBIUSTRI" | "MOBIUS" => "mobius",
        "TRIPLETFILTER" => "triplet_filter",
        "TRIPLETROLL" => "triplet_roll",
        "PINGPONG" | "MTDELAY" => "ping_pong",
        "PITCH" => "pitch",
        "FILTER" => "filter",
        "NOISE" => "noise",
        "HELIX" => "helix",
        "VINYLBRAKE" => "vinyl_brake",
        _ => return None,
    })
}

/// [ctlview] Controls some of rekordbox's files have commented out although the unit sends them (rekordbox reads them
/// another way on those units; the same messages are ordinary rows in its files for the units next to them). Skipping
/// them left the DDJ-FLX10, 1000, 800 … without jogs, channel faders and crossfader. Only these rows, by exact name;
/// every other '#' row stays a comment.
const COMMENTED_OUT: [&str; 8] =
    ["JogScratch", "JogPitchBend", "JogSearch", "JogTouch", "WheelPitchBend", "WheelSearch", "CrossFader", "ChannelFader"];

/// [ctlview] An FX select position: the effect, and what comes with it (frequency ranges, second knob).
fn fx_select_params(unit: u8, name: &str) -> Option<Value> {
    let mut p = json!({"unit": unit, "kind": rekordbox_fx(name)?});
    match name {
        "LOWCUTECHO" => p["bands"] = json!(6),
        "MOBIUSSAW" => p["param"] = json!(0.8),
        "MOBIUSTRI" => p["param"] = json!(0.2),
        _ => return Some(p),
    }
    Some(p)
}

/// [fx] Colour FX type from the CSV comment ("CFX SPACE On/Off").
fn colour_from_comment(c: &str) -> Option<&'static str> {
    let c = c.to_uppercase();
    Some(if c.contains("SPACE") {
        "space"
    } else if c.contains("D-ECHO") || c.contains("DUB") {
        "dub_echo"
    } else if c.contains("CRUSH") {
        "crush"
    } else if c.contains("PITCH") {
        "pitch"
    } else if c.contains("NOISE") {
        "noise"
    } else if c.contains("FILTER") {
        "filter"
    } else if c.contains("SWEEP") {
        "sweep"
    } else {
        return None;
    })
}

/// [fx] Beat FX, stem FX, colour FX and stem buttons. `comment` is the CSV's last column.
fn fx_action_for(n: &str, comment: &str) -> Option<(&'static str, Value)> {
    // FX1 / FX2 sections.
    for (pre, unit) in [("FX1", 0u8), ("FX2", 1u8)] {
        let Some(rest) = n.strip_prefix(pre) else { continue };
        let u = json!({"unit": unit});
        return match rest {
            "BeatDown" => Some(("fx.beat_down", u)),
            "BeatUp" => Some(("fx.beat_up", u)),
            "TapBeat" => Some(("fx.tap", Value::Null)),
            "AutoBeat" => Some(("fx.tempo_auto", Value::Null)),
            "-1" => Some(("fx.depth", u)),
            "-1On" => Some(("fx.on_toggle", u)),
            // DDJ-FLX4 (and others with one FX SELECT button).
            "-1BeatDown" => Some(("fx.beat_down", u)),
            "-1BeatUp" => Some(("fx.beat_up", u)),
            "-1Select" => Some(("fx.next", u)),
            "-1SelectBack" => Some(("fx.previous", u)),
            _ => {
                if let Some(name) = rest.strip_prefix("-1Select.") {
                    fx_select_params(unit, name).map(|p| ("fx.select", p))
                } else if let Some(ch) = rest.strip_prefix("Assign.") {
                    let c = match ch {
                        "CH1" => 0,
                        "CH2" => 1,
                        "CH3" => 2,
                        "CH4" => 3,
                        "LEFT" | "CFA" | "CF.A" | "CrossFaderA" | "CROSSFADERA" => crate::fx::CF_A,
                        "RIGHT" | "CFB" | "CF.B" | "CrossFaderB" | "CROSSFADERB" => crate::fx::CF_B,
                        "SAMPLER" | "Sampler" => crate::fx::SAMPLER,
                        "MASTER" => crate::fx::MASTER,
                        _ => return None, // MIC: Summit has no mic input
                    };
                    Some(("fx.channel", json!({"unit": unit, "channel": c})))
                } else {
                    None
                }
            }
        };
    }
    match n {
        // The DDJ's own Beat FX on/off state (sent when its FX ON is toggled).
        "DDJFXOn" => return Some(("fx.on_hold", json!({"unit": 0}))),
        "FXPartSelectVocal" => return Some(("fx.part_toggle", json!({"unit": 0, "part": crate::fx::PART_VOCALS}))),
        "FXPartSelectDrums" => return Some(("fx.part_toggle", json!({"unit": 0, "part": crate::fx::PART_DRUMS}))),
        "FXPartSelectInst" => return Some(("fx.part_toggle", json!({"unit": 0, "part": crate::fx::PART_INST3}))),
        "ActivePartButtonVocal" | "ActivePartVocal" => return Some(("deck.stem_toggle", json!({"part": crate::fx::PART_VOCALS}))),
        "ActivePartButtonDrums" | "ActivePartDrums" => return Some(("deck.stem_toggle", json!({"part": crate::fx::PART_DRUMS}))),
        "ActivePartButtonInst" | "ActivePartInst" => return Some(("deck.stem_toggle", json!({"part": crate::fx::PART_INST3}))),
        _ => {}
    }
    if let Some(k) = n.strip_prefix("CFX").and_then(|r| r.strip_suffix("On")) {
        if k.parse::<u8>().is_ok() {
            return colour_from_comment(comment).map(|c| ("colour.select", json!({"kind": c})));
        }
    }
    // Pad FX and stems pads: PAD5_PadMode2 (+Shift: same function).
    if let Some(rest) = n.strip_prefix("PAD") {
        let (num, what) = rest.split_once('_')?;
        let i = num.parse::<usize>().ok()?.checked_sub(1)?;
        // SHIFT + pads 1–8 = slots 9–16 (as the DDJ-FLX4's and the XDJ-AZ's own numbering).
        let (what, i) = match what.strip_suffix("+Shift") {
            Some(w) if i < 8 && matches!(w, "PadMode2" | "PadMode5" | "PadMode6" | "Keyboard") => (w, i + 8),
            Some(w) => (w, i),
            None => (what, i),
        };
        let bank = match what {
            "PadMode2" | "PadFx1" => &PAD_FX1,
            "PadMode6" | "PadFx2" => &PAD_FX2,
            "PadMode5" | "Keyboard" => return stems_pad(i),
            // Pioneer pad layout: 3 = beat jump, 7 = beat loop, 8 = key shift (pads 1–8).
            "PadMode3" if i < 8 => return Some(("deck.beat_jump", json!({"beats": PAD_JUMP_BEATS[i]}))),
            "PadMode7" if i < 8 => return Some(("deck.loop", json!({"beats": 2f64.powi(i as i32 - 2)}))),
            "PadMode8" if i < 8 => return Some(("deck.key_shift", json!({"semitones": PAD_KEY_SHIFT[i], "toggle": true}))),
            _ => return None,
        };
        let (kind, beats) = *bank.get(i)?;
        return Some(("fx.pad", json!({"kind": kind, "beats": beats})));
    }
    None
}

/// [build] The one-knob build on the DDJ-FLX10 and DDJ-FLX4: their colour knobs, chosen with the colour buttons. (Never on
/// the crossfader: effects over two tracks driven by it are patented.)
fn build_controls(
    name: &str,
    inputs: &mut Vec<Binding>,
    outputs: &mut Vec<Led>,
    seen: &mut HashSet<u16>,
    unmapped: &mut Vec<Unmapped>,
    notes: &mut Vec<String>,
) {
    let n = name.to_uppercase();
    let flavors = [(0x08u8, "lift"), (0x09, "echo"), (0x0A, "pump"), (0x0B, "roll")];
    let mut put: Vec<(u8, u8, &str, Value, &str)> = Vec::new();
    if n.contains("FLX10") {
        for (d1, kind) in flavors {
            put.push((0x96, d1, "build.select", json!({"kind": kind}), "SHIFT + SOUND COLOR FX: Build"));
            // The colour button's own light says which flavor is on.
            for l in outputs.iter_mut().filter(|l| l.state == "colour.kind" && l.midi == hex(&[0x96, d1 - 8])) {
                l.params["build"] = json!(kind);
            }
        }
        put.push((0x94, 0x43, "build.release", Value::Null, "SHIFT + BEAT FX ON/OFF: Build lets go"));
        notes.push("Build: SHIFT + SPACE (Lift), D.ECHO (Echo), CRUSH (Pump) or PITCH (Roll), then the COLOR knobs; SHIFT + BEAT FX ON/OFF lets go on the beat; a color button alone goes back.".into());
    } else if n.contains("FLX4") {
        put.push((0x96, 0x00, "build.toggle", Value::Null, "SMART CFX: Build"));
        outputs.push(Led { midi: "96 00".into(), deck: None, state: "build.on".into(), params: Value::Null, on: None, off: None });
        put.push((0x96, 0x08, "build.next", Value::Null, "SHIFT + SMART CFX: next Build flavor"));
        put.push((0x94, 0x43, "build.release", Value::Null, "SHIFT + BEAT FX ON/OFF: Build lets go"));
        put.push((0x95, 0x43, "build.release", Value::Null, "SHIFT + BEAT FX ON/OFF: Build lets go"));
        notes.push("Build: SMART CFX turns it on, SHIFT + SMART CFX is the next flavor, then the CFX knobs; SHIFT + BEAT FX ON/OFF lets go on the beat.".into());
    } else {
        return;
    }
    for (st, d1, action, params, label) in put {
        let midi = hex(&[st, d1]);
        inputs.retain(|b| b.midi != midi);
        unmapped.retain(|u| u.midi != midi);
        seen.insert(msg_key(st, d1));
        inputs.push(Binding {
            midi,
            lsb: None,
            enc: Encoding::Button,
            layer: Layer::Any,
            deck: None,
            action: action.into(),
            params,
            label: label.into(),
            note: None,
            invert: false,
            takeover: None,
            scale: None,
            press_only: false,
        });
    }
    for b in inputs.iter_mut().filter(|b| b.label.starts_with("CFXParameterCH")) {
        b.params = json!({"build": true});
    }
}

/// rekordbox function name → (Summit action, params). None = not supported.
fn action_for(name: &str) -> Option<(&'static str, Value)> {
    let n = name.trim();
    let simple = match n {
        "PlayPause" => Some("deck.play_toggle"),
        "Cue" => Some("deck.cue"),
        "JumpToTrackStart" => Some("deck.start"),
        "Sync" => Some("deck.sync_toggle"),   // the button is BEAT SYNC on / off, as on the XDJ-AZ
        "Master" => Some("deck.master"),
        "TempoRange" => return Some(("deck.pitch_range_cycle", json!({"ranges": crate::xdjaz_map::TEMPO_RANGES}))),
        "TempoReset" => Some("deck.pitch_reset"),
        "Slip" => Some("deck.slip_toggle"),
        "SlipReverse" => Some("deck.slip_reverse"),
        "Reverse" => Some("deck.reverse_toggle"),
        "Memory" => Some("deck.memory_set"),
        "Delete" => Some("deck.memory_delete"),
        "Parameter1Left_HotCue" => return Some(("deck.call_cue", json!({"direction": -1}))),
        "Parameter1Right_HotCue" => return Some(("deck.call_cue", json!({"direction": 1}))),
        "CrossfaderAssign.A" => return Some(("deck.xf_assign", json!({"side": "a"}))),
        "CrossfaderAssign.Thru" => return Some(("deck.xf_assign", json!({"side": "thru"}))),
        "CrossfaderAssign.B" => return Some(("deck.xf_assign", json!({"side": "b"}))),
        "PartIsolatorVocal" => return Some(("deck.part_level", json!({"part": crate::fx::PART_VOCALS}))),
        "PartIsolatorDrums" => return Some(("deck.part_level", json!({"part": crate::fx::PART_DRUMS}))),
        "PartIsolatorInst" => return Some(("deck.part_level", json!({"part": crate::fx::PART_INST3}))),
        // [ctlview] The unit's pad modes, by its own names.
        "PadMode1" | "HotCue" => return Some(("app.pad_mode", json!({"mode": PAD_MODES[0]}))),
        "PadMode2" | "PadFx1" | "PadFx" => return Some(("app.pad_mode", json!({"mode": PAD_MODES[1]}))),
        "PadMode3" | "BeatJump" => return Some(("app.pad_mode", json!({"mode": PAD_MODES[2]}))),
        "PadMode4" | "Sampler" => return Some(("app.pad_mode", json!({"mode": PAD_MODES[3]}))),
        "PadMode5" | "Keyboard" | "Stems" => return Some(("app.pad_mode", json!({"mode": PAD_MODES[4]}))),
        "PadMode6" | "PadFx2" => return Some(("app.pad_mode", json!({"mode": PAD_MODES[5]}))),
        "PadMode7" | "BeatLoop" => return Some(("app.pad_mode", json!({"mode": PAD_MODES[6]}))),
        "PadMode8" | "KeyShift" => return Some(("app.pad_mode", json!({"mode": PAD_MODES[7]}))),
        "CallNext" => return Some(("deck.call_cue", json!({"direction": 1}))),
        "CallPrev" => return Some(("deck.call_cue", json!({"direction": -1}))),
        "SearchFwd" => return Some(("deck.beat_jump", json!({"beats": 1.0}))),
        "SearchRev" => return Some(("deck.beat_jump", json!({"beats": -1.0}))),
        "TrackPrev" => Some("deck.start"),
        "Zoom" => Some("app.zoom"),
        "ForwardAndLoad" => Some("app.load"),
        // [sampler]
        "SamplerVolume" => Some("sampler.volume"),
        "SamplerCue" => Some("sampler.cue_toggle"),
        "PageLeft_PadMode4" => return Some(("sampler.bank", json!({"dir": -1}))),
        "PageRight_PadMode4" => return Some(("sampler.bank", json!({"dir": 1}))),
        "MasterTempo" => Some("deck.keylock_toggle"),
        "KeySync" => Some("deck.key_sync_toggle"),
        "Quantize" => Some("deck.quantize_toggle"),
        "Vinyl" => Some("vinyl_toggle"),
        "Shift" => Some("shift"),
        "LoopIn" => Some("deck.loop_in"),
        "LoopOut" => Some("deck.loop_out"),
        "ReloopExit" => Some("deck.reloop"),
        "ActiveLoop" => Some("deck.active_loop_toggle"),
        "LoopHalf" => Some("deck.loop_halve"),
        "LoopDouble" => Some("deck.loop_double"),
        "JogTouch" => Some("deck.jog_touch"),
        "TempoSlider" => Some("deck.pitch"),
        "ChannelFader" => Some("deck.volume"),
        "Gain" => Some("deck.trim"),
        "EQHigh" => Some("deck.eq_high"),
        "EQMid" => Some("deck.eq_mid"),
        "EQLow" => Some("deck.eq_low"),
        "CrossFader" => Some("crossfader"),
        "HeadphonesMix" => Some("cue_mix"),
        "HeadphonesVolume" => Some("headphone_volume"),
        "MasterLevel" => Some("master_volume"),
        "HeadphoneCue" => Some("deck.pfl_toggle"),
        "MasterCue" | "HeadphoneCueMaster" => Some("master_cue_toggle"),
        "CrossfaderReverse" | "CrossFaderReverse" => Some("crossfader.reverse_toggle"),
        "CrossfaderCurve.Sharp" | "CrossFaderCurve.Sharp" => return Some(("crossfader.curve", json!({"curve": "sharp"}))),
        "CrossfaderCurve.Constant" | "CrossFaderCurve.Constant" => return Some(("crossfader.curve", json!({"curve": "constant"}))),
        "CrossfaderCurve.Smooth" | "CrossFaderCurve.Smooth" => return Some(("crossfader.curve", json!({"curve": "smooth"}))),
        "CrossfaderCurve.Thru" | "CrossFaderCurve.Thru" => Some("crossfader.disable_toggle"),
        "Load" => Some("app.load"),
        "Browse" => Some("app.browse"),
        "Forward" => Some("app.browse_press"),
        "Back" => Some("app.back"),
        "KeyReset" => return Some(("deck.key_shift", json!({"semitones": 0.0}))),
        "4BeatLoop" | "4BeatLoopLongPress" | "AutoLoop" => return Some(("deck.loop", json!({"beats": 4.0}))),
        "JogScratch" => return Some(("deck.jog", json!({"mode": "auto"}))),
        "JogPitchBend" | "WheelPitchBend" => return Some(("deck.jog", json!({"mode": "nudge"}))),
        "JogSearch" | "WheelSearch" => return Some(("deck.jog", json!({"mode": "seek"}))),
        _ => None,
    };
    if let Some(a) = simple {
        return Some((a, Value::Null));
    }
    // CFXParameterCH1 … → filter of that channel (global message).
    if let Some(ch) = n.strip_prefix("CFXParameterCH").and_then(|s| s.parse::<u8>().ok()) {
        return (ch >= 1).then(|| ("deck.filter", json!({"_deck": ch - 1})));
    }
    // Jump4Fwd / Jump8Prev …
    if let Some(rest) = n.strip_prefix("Jump") {
        for (suf, sign) in [("Fwd", 1.0), ("Prev", -1.0)] {
            if let Some(b) = rest.strip_suffix(suf).and_then(|s| s.parse::<f64>().ok()) {
                return Some(("deck.beat_jump", json!({"beats": sign * b})));
            }
        }
    }
    // BeatLoop4, BeatLoop1_8.
    if let Some(rest) = n.strip_prefix("BeatLoop") {
        let beats = match rest.split_once('_') {
            Some((a, b)) => a.parse::<f64>().ok().zip(b.parse::<f64>().ok()).map(|(a, b)| a / b),
            None => rest.parse::<f64>().ok(),
        };
        if let Some(b) = beats.filter(|b| *b > 0.0 && *b <= 64.0) {
            return Some(("deck.loop", json!({"beats": b})));
        }
    }
    // Pads: PAD3_HotCue, PAD3_HotCue+Shift, PAD3_PadMode1, PAD5_BeatLoop, PAD2_BeatJump, PAD1_KeyShift.
    if let Some(rest) = n.strip_prefix("PAD") {
        let (num, what) = rest.split_once('_')?;
        let pad: usize = num.parse().ok()?;
        if pad == 0 {
            return None;
        }
        let i = pad - 1;
        return match what {
            "HotCue" | "PadMode1" if i < 8 => Some(("deck.hotcue", json!({"index": i}))),
            "HotCue+Shift" | "PadMode1+Shift" if i < 8 => Some(("deck.hotcue_clear", json!({"index": i}))),
            "Sampler" | "PadMode4" if i < 16 => Some(("sampler.pad", json!({"index": i}))),
            "Sampler+Shift" | "PadMode4+Shift" if i < 16 => Some(("sampler.stop", json!({"index": i}))),
            "BeatJump" if i < 8 => Some(("deck.beat_jump", json!({"beats": PAD_JUMP_BEATS[i]}))),
            // rekordbox numbers beat-loop pads 5..12 = 1/4 … 32 beats.
            "BeatLoop" if (5..=12).contains(&pad) => Some(("deck.loop", json!({"beats": 2f64.powi(pad as i32 - 7)}))),
            "KeyShift" if i < 8 => Some(("deck.key_shift", json!({"semitones": PAD_KEY_SHIFT[i], "toggle": true}))),
            _ => None,
        };
    }
    None
}

fn encoding_for(kind: &str, action: &str) -> Option<Encoding> {
    Some(match kind {
        "Button" | "Pad" | "JogTouch" => Encoding::Button,
        "KnobSlider" | "Slider" => Encoding::Abs7,
        "KnobSliderHiRes" => Encoding::Abs14,
        "JogRotate" | "Difference" => Encoding::RelOffset,
        "Rotary" => {
            if matches!(action, "app.browse" | "app.zoom") {
                Encoding::RelTwos
            } else {
                Encoding::RelOffset
            }
        }
        _ => return None,
    })
}

/// LED state for a rekordbox function's output.
fn led_for(name: &str, kind: &str, action: Option<&(&'static str, Value)>) -> Option<(&'static str, Value)> {
    if name == "LoadedIndicator" {
        return Some(("deck.loaded", Value::Null));
    }
    // [H4] Channel & Master hardware level meter LED ladders (DDJ-FLX10/DDJ-1000/DDJ-FLX4 `ChannelLevel` B0 02..B3 02,
    // plus standard rekordbox Indicator / IndicatorHiRes meter names).
    if matches!(kind, "Indicator" | "IndicatorHiRes") {
        match name {
            "ChannelLevel" | "ChannelLevelMeter" | "DeckLevelMeter" | "LevelMeter" => {
                return Some(("deck.level", json!({"lo": 0, "hi": 127})));
            }
            "ChannelLevelL" | "ChannelLevelMeterL" | "DeckLevelMeterL" => {
                return Some(("deck.level_l", json!({"lo": 0, "hi": 127})));
            }
            "ChannelLevelR" | "ChannelLevelMeterR" | "DeckLevelMeterR" => {
                return Some(("deck.level_r", json!({"lo": 0, "hi": 127})));
            }
            "MasterLevel" | "MasterLevelMeter" | "MasterMeter" => {
                return Some(("master.level", json!({"lo": 0, "hi": 127})));
            }
            "MasterLevelL" | "MasterLevelMeterL" | "MasterMeterL" => {
                return Some(("master.level_l", json!({"lo": 0, "hi": 127})));
            }
            "MasterLevelR" | "MasterLevelMeterR" | "MasterMeterR" => {
                return Some(("master.level_r", json!({"lo": 0, "hi": 127})));
            }
            _ => {}
        }
    }
    // [ctlview] LoopState: the unit's own LOOP IN / OUT (or CALL) buttons send ½ and 2X only while this is lit. An
    // "Indicator" in rekordbox's files; not confirmed on a real unit. `only_on`: sent for a loop and cleared after it.
    if name == "GetLoopActive" {
        return Some(("deck.loop_active", json!({"only_on": true})));
    }
    if name == "DDJFX1-1State" {
        return Some(("fx.on", json!({"unit": 0})));
    }
    let (a, p) = action?;
    let s = match *a {
        "deck.play_toggle" => "deck.playing",
        "deck.cue" => "deck.at_cue",
        "deck.sync" | "deck.sync_toggle" => "deck.synced",
        "deck.slip_toggle" => "deck.slip",
        "deck.slip_reverse" | "deck.reverse_toggle" => "deck.reverse",
        "deck.pitch_reset" => "deck.pitch_off_zero",
        "deck.key_shift" => return Some(("deck.key_shift", p.clone())),
        "deck.master" => "deck.master",
        "deck.keylock_toggle" => "deck.keylock",
        "deck.key_sync_toggle" => "deck.key_sync",
        "deck.quantize_toggle" => "deck.quantize",
        "deck.pfl_toggle" => "deck.pfl",
        "master_cue_toggle" => "master_cue",
        "crossfader.reverse_toggle" => "crossfader.reverse",
        "crossfader.disable_toggle" => "crossfader.disable",
        "vinyl_toggle" => "vinyl",
        "deck.reloop" | "deck.loop_in" | "deck.loop_out" => "deck.loop_active",
        "deck.hotcue" => return Some(("deck.hotcue", p.clone())),
        "sampler.pad" => return Some(("sampler.pad", p.clone())),
        "sampler.cue_toggle" => "sampler.cue",
        "app.pad_mode" => return Some(("pad_mode", p.clone())),
        "fx.on_toggle" | "fx.on_hold" => return Some(("fx.on", p.clone())),
        "fx.tap" => return Some(("fx.tempo", Value::Null)),
        "fx.channel" => return Some(("fx.channel", p.clone())),
        "fx.part_toggle" => return Some(("fx.part", p.clone())),
        "fx.select" => return Some(("fx.kind", p.clone())),
        "fx.pad" => return Some(("fx.pad", p.clone())),
        "colour.select" => return Some(("colour.kind", p.clone())),
        "deck.stem_toggle" => return Some(("deck.stem_on", p.clone())),
        "deck.loop" => return Some(("deck.loop", p.clone())),
        _ => return None,
    };
    Some((s, Value::Null))
}

/// Convert CSV text. Never fails: what it can't read ends up in `unmapped`.
pub fn import_csv(text: &str, file: &str) -> ImportResult {
    let mut name = file.trim_end_matches(".csv").trim_end_matches(".midi").to_string();
    let mut inputs: Vec<Binding> = Vec::new();
    let mut outputs: Vec<Led> = Vec::new();
    let mut unmapped: Vec<Unmapped> = Vec::new();
    let mut seen: HashSet<u16> = HashSet::new();
    let mut seen_led: HashSet<u16> = HashSet::new();
    let mut decks = 0u8;
    let mut midi_out_interval: Option<String> = None;
    // The commented-out control rows come last: whatever an ordinary row uses stays with that row.
    let commented = text.lines().filter_map(|l| l.strip_prefix('#')).filter(|l| COMMENTED_OUT.contains(&l.split(',').next().unwrap_or("").trim()));
    for line in text.lines().chain(commented) {
        let line = line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("@file") {
            if let Some(n) = rest.split(',').nth(2).filter(|s| !s.is_empty()) {
                name = n.to_string();
            }
            continue;
        }
        if line.starts_with('#') || line.trim_matches(',').trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split(',').collect();
        if f.len() < 14 {
            continue;
        }
        let (fname, function, kind, input) = (f[0].trim(), f[1].trim(), f[2].trim(), f[3].trim());
        if fname.is_empty() {
            continue;
        }
        if kind == "Parameter" {
            if fname == "MidiOutInterval" {
                midi_out_interval = Some(f[3..].iter().find(|s| !s.trim().is_empty()).unwrap_or(&"").to_string());
            }
            continue;
        }
        let in_cols = &f[4..8];
        let out_cols = &f[9..13];
        let output = f[8].trim();
        let comment = f.get(14).map(|c| c.trim()).unwrap_or("");
        // [ctlview] "No function assigned here" (DDJ-FLX4): the unit's MASTER and HEADPHONES knobs may turn its sound
        // themselves; no document settles it. Followed unless the user says so (`UnitPrefs::leave_levels`): at worst they
        // count twice, which is quieter than expected, never louder.
        let own = comment.starts_with("No function") && matches!(fname, "MasterLevel" | "HeadphonesMix" | "HeadphonesVolume");
        let mut act = fx_action_for(fname, comment).or_else(|| action_for(fname));
        if let (true, Some((_, p))) = (own, act.as_mut()) {
            *p = json!({"unit_own": true});
        }
        // Inputs.
        let msgs = expand(input, in_cols);
        for (cd, _, _) in &msgs {
            if let Some(d) = cd {
                decks = decks.max(d + 1);
            }
        }
        if !msgs.is_empty() {
            let enc = act.as_ref().and_then(|(a, _)| encoding_for(kind, a));
            for (cd, st, d1) in msgs {
                let midi = hex(&[st, d1]);
                let key = msg_key(st, d1);
                let deck_label = cd.map(|d| format!(" {}", d + 1)).unwrap_or_default();
                let reason = match (&act, enc) {
                    (None, _) => Some(format!("no Summit function for {fname} ({kind})")),
                    (Some(_), None) => Some(format!("control type {kind} not supported")),
                    _ => None,
                };
                if let Some(reason) = reason {
                    unmapped.push(Unmapped { function: format!("{fname}{deck_label}"), midi, reason });
                    continue;
                }
                if !seen.insert(key) {
                    unmapped.push(Unmapped {
                        function: format!("{fname}{deck_label}"),
                        midi,
                        reason: "message already used by an earlier row".into(),
                    });
                    continue;
                }
                let (action, mut params) = act.clone().unwrap();
                let mut deck = cd;
                if let Some(d) = params.get("_deck").and_then(|v| v.as_u64()) {
                    deck = Some(d as u8);
                    decks = decks.max(d as u8 + 1);
                    params = Value::Null;
                }
                let info = super::map::action_info(action).unwrap();
                if info.deck && deck.is_none() {
                    unmapped.push(Unmapped { function: fname.into(), midi, reason: "deck function on a global message".into() });
                    continue;
                }
                let lsb = (enc == Some(Encoding::Abs14) && st & 0xF0 == 0xB0 && d1 < 0x20).then(|| hex(&[st, d1 + 0x20]));
                let enc = if enc == Some(Encoding::Abs14) && lsb.is_none() { Encoding::Abs7 } else { enc.unwrap() };
                inputs.push(Binding {
                    midi,
                    lsb,
                    enc,
                    layer: Layer::Any,
                    deck: if info.deck { deck } else { None },
                    action: action.into(),
                    params,
                    label: format!("{}{deck_label}", if function.is_empty() { fname } else { function }),
                    note: None,
                    invert: false,
                    takeover: None,
                    scale: None,
                    press_only: false,
                });
            }
        } else if output.is_empty() && out_cols.iter().all(|c| c.trim().is_empty()) {
            unmapped.push(Unmapped { function: fname.into(), midi: String::new(), reason: format!("no message ({kind})") });
        }
        // Outputs (LEDs).
        let outs = expand(output, out_cols);
        for (cd, _, _) in &outs {
            if let Some(d) = cd {
                decks = decks.max(d + 1);
            }
        }
        if !outs.is_empty() {
            match led_for(fname, kind, act.as_ref()) {
                Some((state, params)) => {
                    for (cd, st, d1) in outs {
                        let key = msg_key(st, d1);
                        if seen_led.insert(key) {
                            outputs.push(Led {
                                midi: hex(&[st, d1]),
                                deck: cd,
                                state: state.into(),
                                params: params.clone(),
                                on: None,
                                off: None,
                            });
                        }
                    }
                }
                None => {
                    if kind == "Indicator" || kind == "JogIndicator" || kind == "IndicatorHiRes" || kind == "JogIndicatorHiRes" {
                        unmapped.push(Unmapped {
                            function: fname.into(),
                            midi: output.to_string(),
                            reason: format!("output {kind} not driven by Summit"),
                        });
                    }
                }
            }
        }
    }
    let mut notes_fx = Vec::new();
    // [fx] With colour FX type buttons, the per-channel CFX knobs are colour FX, not the filter.
    if inputs.iter().any(|b| b.action == "colour.select") {
        for b in inputs.iter_mut().filter(|b| b.action == "deck.filter" && b.label.starts_with("CFXParameterCH")) {
            b.action = "colour.param".into();
        }
        notes_fx.push("CFX knobs drive Summit's colour FX (the type buttons choose it; pressing the lit one turns it off).".to_string());
    }
    build_controls(&name, &mut inputs, &mut outputs, &mut seen, &mut unmapped, &mut notes_fx);
    // [ctlview] DDJ-FLX4: its CH SELECT switch decides whether the Beat FX buttons send FX1 (channel 1) or FX2 (channel 2)
    // messages; its own messages (rows without a name) put the unit on that channel, and so does ON.
    if inputs.iter().any(|b| b.action == "fx.next") {
        for b in inputs.iter_mut().filter(|b| b.action == "fx.on_toggle") {
            b.params["channel"] = b.params["unit"].clone();
        }
        for (st, d1, u) in [(0x94u8, 0x10u8, 0u8), (0x94, 0x11, 1), (0x95, 0x11, 1)] {
            if seen.insert(msg_key(st, d1)) {
                inputs.push(Binding {
                    midi: hex(&[st, d1]),
                    lsb: None,
                    enc: Encoding::Button,
                    layer: Layer::Any,
                    deck: None,
                    action: "fx.channel".into(),
                    params: json!({"unit": u, "channel": u}),
                    label: format!("BEAT FX CH SELECT {}", u + 1),
                    note: None,
                    invert: false,
                    takeover: None,
                    scale: None,
                    press_only: false,
                });
            }
        }
        notes_fx.push("Beat FX on channel 1 is FX1, on channel 2 FX2 (the unit's CH SELECT switch).".to_string());
    }
    // [fx] DDJ-FLX10: rekordbox's CSV has the Beat FX ON button commented out (`#FX1-1On`, 94 47);
    // bind it as a toggle, next to the DDJ's own FX state message (94 46).
    if name.to_uppercase().contains("FLX10") {
        if seen.insert(msg_key(0x94, 0x47)) {
            inputs.push(Binding {
                midi: "94 47".into(),
                lsb: None,
                enc: Encoding::Button,
                layer: Layer::Any,
                deck: None,
                action: "fx.on_toggle".into(),
                params: json!({"unit": 0}),
                label: "FX ON (assumed: commented out in rekordbox's CSV)".into(),
                note: None,
                invert: false,
                takeover: None,
                scale: None,
                press_only: false,
            });
        }
        if seen_led.insert(msg_key(0x94, 0x47)) {
            outputs.push(Led { midi: "94 47".into(), deck: None, state: "fx.on".into(), params: json!({"unit": 0}), on: None, off: None });
        }
        notes_fx.push("DDJ-FLX10: Beat FX on FX1 (select, beat ◀▶, level/depth, ON, channel 1–4/MASTER, part select); PAD FX1/FX2 banks; KEYBOARD pad mode = stems pads; check on the unit (perform/HARDWARE_TODO.md).".to_string());
    }
    let decks = decks.max(2);
    let routing: Vec<Option<u8>> = (0..decks).map(Some).collect();
    let jog_ticks = pioneer_jog_ticks_for(&name);
    let mut notes = vec![
        format!("Imported from rekordbox's {file} (read-only). Check jogs and the tempo fader direction with the monitor."),
        format!("Jog resolution default {jog_ticks} ticks per revolution (calibrate with Measure jog if needed)."),
    ];
    if decks > 2 {
        notes.push(format!("{decks}-deck controller: decks 3 and 4 work when Summit runs 4 decks (change the routing to fold them onto A/B)."));
    }
    notes.extend(notes_fx);
    if let Some(i) = midi_out_interval {
        notes.push(format!("rekordbox paces LED output at {i} ms."));
    }
    let n_in = inputs.len();
    let n_out = outputs.len();
    let n_un = unmapped.len();
    let map = ControllerMap {
        format: FORMAT.into(),
        id: format!("rekordbox-{}", slug(&name)),
        name: name.clone(),
        source: "rekordbox".into(),
        ports: vec![name.clone()],
        decks,
        routing,
        hello: Vec::new(),
        goodbye: Vec::new(),
        options: Options { jog_ticks_per_rev: jog_ticks, ..Options::default() },
        inputs,
        outputs,
        fallbacks: Vec::new(),
        unmapped,
        notes,
    };
    ImportResult { map, mapped: n_in, leds: n_out, unmapped: n_un }
}
