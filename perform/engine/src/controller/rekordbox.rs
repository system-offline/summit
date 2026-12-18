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
/// Pioneer DDJ jog resolution assumed until checked with the monitor (Mixxx uses 720 for DDJ-400).
pub const PIONEER_JOG_TICKS: f64 = 720.0;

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

/// rekordbox function name → (Summit action, params). None = not supported.
fn action_for(name: &str) -> Option<(&'static str, Value)> {
    let n = name.trim();
    let simple = match n {
        "PlayPause" => Some("deck.play_toggle"),
        "Cue" => Some("deck.cue"),
        "JumpToTrackStart" => Some("deck.start"),
        "Sync" => Some("deck.sync"),
        "Master" => Some("deck.master"),
        "TempoRange" => Some("deck.pitch_range_cycle"),
        "MasterTempo" => Some("deck.keylock_toggle"),
        "KeySync" => Some("deck.key_sync_toggle"),
        "Quantize" => Some("deck.quantize_toggle"),
        "Vinyl" => Some("vinyl_toggle"),
        "Shift" => Some("shift"),
        "LoopIn" => Some("deck.loop_in"),
        "LoopOut" => Some("deck.loop_out"),
        "ReloopExit" | "ActiveLoop" => Some("deck.reloop"),
        "LoopHalf" => Some("deck.loop_halve"),
        "LoopDouble" => Some("deck.loop_double"),
        "JogTouch" => Some("deck.jog_touch"),
        "TempoSlider" => Some("deck.pitch"),
        "ChannelFader" => Some("deck.volume"),
        "EQHigh" => Some("deck.eq_high"),
        "EQMid" => Some("deck.eq_mid"),
        "EQLow" => Some("deck.eq_low"),
        "CrossFader" => Some("crossfader"),
        "HeadphonesMix" => Some("cue_mix"),
        "HeadphonesVolume" => Some("headphone_volume"),
        "MasterLevel" => Some("master_volume"),
        "HeadphoneCue" => Some("deck.pfl_toggle"),
        "Load" => Some("app.load"),
        "Browse" => Some("app.browse"),
        "Forward" => Some("app.browse_press"),
        "Back" => Some("app.back"),
        "KeyReset" => return Some(("deck.key_shift", json!({"semitones": 0.0}))),
        "4BeatLoop" | "AutoLoop" => return Some(("deck.loop", json!({"beats": 4.0}))),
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
            "BeatJump" if i < 8 => Some(("deck.beat_jump", json!({"beats": PAD_JUMP_BEATS[i]}))),
            // rekordbox numbers beat-loop pads 5..12 = 1/4 … 32 beats.
            "BeatLoop" if (5..=12).contains(&pad) => Some(("deck.loop", json!({"beats": 2f64.powi(pad as i32 - 7)}))),
            "KeyShift" if i < 8 => Some(("deck.key_shift", json!({"semitones": PAD_KEY_SHIFT[i]}))),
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
            if action == "app.browse" {
                Encoding::RelTwos
            } else {
                Encoding::RelOffset
            }
        }
        _ => return None,
    })
}

/// LED state for a rekordbox function's output.
fn led_for(name: &str, action: Option<&(&'static str, Value)>) -> Option<(&'static str, Value)> {
    if name == "LoadedIndicator" {
        return Some(("deck.loaded", Value::Null));
    }
    let (a, p) = action?;
    let s = match *a {
        "deck.play_toggle" => "deck.playing",
        "deck.cue" => "deck.at_cue",
        "deck.sync" => "deck.synced",
        "deck.master" => "deck.master",
        "deck.keylock_toggle" => "deck.keylock",
        "deck.key_sync_toggle" => "deck.key_sync",
        "deck.quantize_toggle" => "deck.quantize",
        "deck.pfl_toggle" => "deck.pfl",
        "vinyl_toggle" => "vinyl",
        "deck.reloop" | "deck.loop_in" | "deck.loop_out" => "deck.loop_active",
        "deck.hotcue" => return Some(("deck.hotcue", p.clone())),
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
    for line in text.lines() {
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
        let act = action_for(fname);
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
        if !outs.is_empty() {
            match led_for(fname, act.as_ref()) {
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
    let decks = decks.max(2);
    let routing: Vec<Option<u8>> = (0..decks).map(Some).collect();
    let mut notes = vec![
        format!("Imported from rekordbox's {file} (read-only). Check jogs and the tempo fader direction with the monitor."),
        format!("Jog resolution assumed {PIONEER_JOG_TICKS} ticks per revolution."),
    ];
    if decks > 2 {
        notes.push(format!("{decks}-deck controller: decks 3 and 4 work when Summit runs 4 decks (change the routing to fold them onto A/B)."));
    }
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
        options: Options { jog_ticks_per_rev: PIONEER_JOG_TICKS, ..Options::default() },
        inputs,
        outputs,
        fallbacks: Vec::new(),
        unmapped,
        notes,
    };
    ImportResult { map, mapped: n_in, leds: n_out, unmapped: n_un }
}
