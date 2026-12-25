//! Hercules DJControl MIX map: MIDI bytes → Commands, plus LED feedback. Pure logic (no I/O),
//! so it is unit-tested row by row against the table in DESIGN.md.

use std::collections::{HashMap, VecDeque};

use crate::command::{Command, HeadphoneMode, HotcueAction, JogMode};
use crate::state::{MidiLogEntry, Snapshot};

pub const LOG_LEN: usize = 50;
pub const LOOP_PAD_BEATS: [f64; 4] = [1.0, 2.0, 4.0, 8.0];
pub const LED_ON: u8 = 0x7F;
/// Sent on connect: the controller reports every knob and fader position.
pub const HELLO: [u8; 3] = [0xB0, 0x7F, 0x7F];
/// Sent on exit: all LEDs off.
pub const GOODBYE: [u8; 3] = [0xB0, 0x7F, 0x00];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ctl {
    Pitch(u8),
    Volume(u8),
    EqLow(u8),
    Filter(u8),
    Crossfader,
    Master,
    Headphone,
}

#[derive(Default, Clone, Copy, Debug)]
struct Takeover {
    last_hw: Option<f64>,
    needs_pickup: bool,
}

#[derive(Default)]
pub struct Mapper {
    pub shift: bool,
    pub vinyl: bool,
    touch: [bool; 2],
    pitch_msb: [Option<u8>; 2],
    last_pitch_was_msb: [bool; 2],
    msb_only: [bool; 2],
    takeover: HashMap<Ctl, Takeover>,
    running_status: Option<u8>,
    partial: Vec<u8>,
    pub log: VecDeque<MidiLogEntry>,
    leds_sent: HashMap<(u8, u8), u8>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ")
}

fn data_len(status: u8) -> usize {
    match status & 0xF0 {
        0xC0 | 0xD0 => 1,
        _ => 2,
    }
}

/// Relative encoder value → signed ticks (0x01 = +1 clockwise, 0x7F = −1).
pub fn relative(v: u8) -> f64 {
    if v < 0x40 {
        v as f64
    } else {
        v as f64 - 128.0
    }
}

impl Mapper {
    pub fn new() -> Mapper {
        Mapper { vinyl: true, ..Default::default() }
    }

    /// Fresh connection: the controller's next position dump is taken as-is.
    pub fn reset_connection(&mut self) {
        self.takeover.clear();
        self.pitch_msb = [None; 2];
        self.last_pitch_was_msb = [false; 2];
        self.msb_only = [false; 2];
        self.running_status = None;
        self.partial.clear();
        self.leds_sent.clear();
        self.shift = false;
        self.touch = [false; 2];
    }

    /// Something other than the controller changed a value the controller also owns (the UI, or
    /// sync moving the tempo): the hardware control must pass through the new value before it
    /// takes effect again (soft takeover).
    pub fn note_external(&mut self, cmd: &Command) {
        let ctl = match *cmd {
            Command::Pitch { deck, .. } | Command::Sync { deck } => Some(Ctl::Pitch(deck)),
            Command::Volume { deck, .. } => Some(Ctl::Volume(deck)),
            Command::Eq { deck, band: crate::command::EqBand::Low, .. } => Some(Ctl::EqLow(deck)),
            Command::Filter { deck, .. } => Some(Ctl::Filter(deck)),
            Command::Crossfader { .. } => Some(Ctl::Crossfader),
            Command::MasterVolume { .. } => Some(Ctl::Master),
            Command::HeadphoneVolume { .. } => Some(Ctl::Headphone),
            _ => None,
        };
        if let Some(c) = ctl {
            let t = self.takeover.entry(c).or_default();
            if t.last_hw.is_some() {
                t.needs_pickup = true;
            }
        }
    }

    /// Feed raw bytes (any number of messages, running status allowed). Returns the commands.
    pub fn feed(&mut self, bytes: &[u8], snap: &Snapshot) -> Vec<Command> {
        let mut out = Vec::new();
        for &b in bytes {
            if b >= 0xF8 {
                continue; // realtime
            }
            if b >= 0xF0 {
                // sysex / system common: not used by this controller
                self.running_status = None;
                self.partial.clear();
                continue;
            }
            if b & 0x80 != 0 {
                self.running_status = Some(b);
                self.partial.clear();
                self.partial.push(b);
                continue;
            }
            let Some(st) = self.running_status else { continue };
            if self.partial.is_empty() {
                self.partial.push(st);
            }
            self.partial.push(b);
            if self.partial.len() == 1 + data_len(st) {
                let msg = std::mem::take(&mut self.partial);
                let (cmd, note) = self.map(&msg, snap);
                self.push_log(&msg, cmd.as_ref(), note);
                if let Some(c) = cmd {
                    out.push(c);
                }
            }
        }
        out
    }

    fn push_log(&mut self, msg: &[u8], cmd: Option<&Command>, note: Option<String>) {
        if self.log.len() >= LOG_LEN {
            self.log.pop_front();
        }
        self.log.push_back(MidiLogEntry {
            bytes: hex(msg),
            command: cmd.and_then(|c| serde_json::to_value(c).ok()),
            note,
        });
    }

    fn absolute(&mut self, ctl: Ctl, hw: f64, engine: f64, thr: f64) -> Result<(), String> {
        let t = self.takeover.entry(ctl).or_default();
        let accept = if !t.needs_pickup {
            true
        } else {
            let near = (hw - engine).abs() <= thr;
            let crossed = t
                .last_hw
                .map(|p| (p - engine).signum() != (hw - engine).signum())
                .unwrap_or(false);
            near || crossed
        };
        t.last_hw = Some(hw);
        if accept {
            t.needs_pickup = false;
            Ok(())
        } else {
            Err(format!("soft takeover: waiting (control {hw:.3}, engine {engine:.3})"))
        }
    }

    /// Map one complete message.
    pub fn map(&mut self, msg: &[u8], snap: &Snapshot) -> (Option<Command>, Option<String>) {
        let status = msg[0];
        let d1 = msg.get(1).copied().unwrap_or(0);
        let mut d2 = msg.get(2).copied().unwrap_or(0);
        let kind = status & 0xF0;
        let ch = status & 0x0F;
        if kind == 0x80 {
            d2 = 0; // note off
        }
        let press = d2 > 0;
        let unmapped = |what: &str| (None, Some(format!("unmapped: {what}")));
        match kind {
            0x80 | 0x90 => match ch {
                0x0 => {
                    if d1 == 0x03 {
                        self.shift = d2 >= 0x40;
                        (None, Some(format!("shift {}", if self.shift { "held" } else { "released" })))
                    } else {
                        unmapped("note on channel 1")
                    }
                }
                0x1 | 0x2 => {
                    let deck = ch - 1;
                    match d1 {
                        0x03 if ch == 1 => {
                            if press {
                                self.vinyl = !self.vinyl;
                                (None, Some(format!("vinyl (scratch) mode {}", if self.vinyl { "on" } else { "off" })))
                            } else {
                                (None, None)
                            }
                        }
                        0x07 => {
                            if press {
                                (Some(Command::TogglePlay { deck }), None)
                            } else {
                                (None, None)
                            }
                        }
                        0x06 => (Some(Command::Cue { deck, down: press }), None),
                        0x05 => {
                            if press {
                                let c = Command::Sync { deck };
                                self.note_external(&c);
                                (Some(c), None)
                            } else {
                                (None, None)
                            }
                        }
                        0x0C => {
                            if press {
                                (Some(Command::Pfl { deck, on: !snap.decks[deck as usize].pfl }), None)
                            } else {
                                (None, None)
                            }
                        }
                        0x08 => {
                            self.touch[deck as usize] = press;
                            if self.vinyl {
                                (Some(Command::JogTouch { deck, down: press }), None)
                            } else {
                                (None, Some("jog touch ignored: vinyl mode off".into()))
                            }
                        }
                        _ => unmapped("deck button"),
                    }
                }
                0x4 | 0x5 => {
                    let deck = ch - 4;
                    let note = Some("shift layer".to_string());
                    match d1 {
                        0x07 => {
                            if press {
                                (Some(Command::TogglePlay { deck }), note)
                            } else {
                                (None, None)
                            }
                        }
                        0x06 => {
                            if press {
                                (Some(Command::Seek { deck, seconds: 0.0 }), Some("shift + cue: back to start".into()))
                            } else {
                                (None, None)
                            }
                        }
                        0x05 => {
                            if press {
                                (
                                    Some(Command::Keylock { deck, on: !snap.decks[deck as usize].keylock }),
                                    Some("shift + sync: keylock".into()),
                                )
                            } else {
                                (None, None)
                            }
                        }
                        0x0C => {
                            if press {
                                let mode = if snap.split { HeadphoneMode::Blend } else { HeadphoneMode::Split };
                                (Some(Command::HeadphoneMode { mode }), Some("shift + PFL: headphone mode".into()))
                            } else {
                                (None, None)
                            }
                        }
                        0x08 => {
                            self.touch[deck as usize] = press;
                            if self.vinyl {
                                (Some(Command::JogTouch { deck, down: press }), note)
                            } else {
                                (None, Some("jog touch ignored: vinyl mode off".into()))
                            }
                        }
                        _ => unmapped("shifted deck button"),
                    }
                }
                0x6 | 0x7 => {
                    let deck = ch - 6;
                    let ds = &snap.decks[deck as usize];
                    if !press {
                        return if (0x00..=0x03).contains(&d1) {
                            (Some(Command::Hotcue { deck, index: d1, action: HotcueAction::Release, seconds: None }), None)
                        } else {
                            (None, None)
                        };
                    }
                    match d1 {
                        0x00..=0x03 => {
                            let index = d1;
                            let set = !ds.hotcues[index as usize].is_nan();
                            let action = if set { HotcueAction::Trigger } else { HotcueAction::Set };
                            (Some(Command::Hotcue { deck, index, action, seconds: None }), None)
                        }
                        0x08..=0x0B => (
                            Some(Command::Hotcue { deck, index: d1 - 0x08, action: HotcueAction::Clear, seconds: None }),
                            Some("shift + pad: clear hot cue".into()),
                        ),
                        0x30..=0x33 => {
                            let beats = LOOP_PAD_BEATS[(d1 - 0x30) as usize];
                            if ds.loop_beats == beats {
                                (Some(Command::Loop { deck, beats: 0.0 }), Some("same loop pad: exit loop".into()))
                            } else {
                                (Some(Command::Loop { deck, beats }), None)
                            }
                        }
                        0x20..=0x23 => unmapped("FX pad"),
                        0x10..=0x13 => unmapped("sampler pad"),
                        _ => unmapped("pad"),
                    }
                }
                _ => unmapped("note"),
            },
            0xB0 => match ch {
                0x0 => {
                    let v = d2 as f64 / 127.0;
                    let (ctl, cmd, engine) = match d1 {
                        0x00 => (Ctl::Crossfader, Command::Crossfader { value: v }, snap.crossfader),
                        0x03 => (Ctl::Master, Command::MasterVolume { value: v }, snap.master_volume),
                        0x04 => (Ctl::Headphone, Command::HeadphoneVolume { value: v }, snap.headphone_volume),
                        0x7F => return (None, Some("controller status".into())),
                        _ => return unmapped("mixer CC"),
                    };
                    match self.absolute(ctl, v, engine, 0.03) {
                        Ok(()) => (Some(cmd), None),
                        Err(n) => (None, Some(n)),
                    }
                }
                0x1 | 0x2 | 0x4 | 0x5 => {
                    let shifted = ch >= 4;
                    let deck = if shifted { ch - 4 } else { ch - 1 };
                    let ds = &snap.decks[deck as usize];
                    let v = d2 as f64 / 127.0;
                    match d1 {
                        0x0A | 0x09 => {
                            let delta = relative(d2);
                            let mode = if shifted {
                                JogMode::Seek
                            } else if d1 == 0x0A && self.vinyl && self.touch[deck as usize] {
                                JogMode::Scratch
                            } else {
                                JogMode::Nudge
                            };
                            (Some(Command::Jog { deck, delta, mode }), if shifted { Some("shift + jog: seek".into()) } else { None })
                        }
                        0x08 => {
                            let i = deck as usize;
                            if self.last_pitch_was_msb[i] {
                                self.msb_only[i] = true;
                            }
                            self.last_pitch_was_msb[i] = true;
                            self.pitch_msb[i] = Some(d2);
                            if self.msb_only[i] {
                                self.pitch_14(deck, (d2 as u16) << 7, ds.pitch)
                            } else {
                                (None, Some("pitch MSB (waiting for LSB)".into()))
                            }
                        }
                        0x28 => {
                            let i = deck as usize;
                            self.last_pitch_was_msb[i] = false;
                            self.msb_only[i] = false;
                            match self.pitch_msb[i] {
                                Some(msb) => self.pitch_14(deck, ((msb as u16) << 7) | d2 as u16, ds.pitch),
                                None => (None, Some("pitch LSB before any MSB".into())),
                            }
                        }
                        0x00 => match self.absolute(Ctl::Volume(deck), v, ds.volume, 0.03) {
                            Ok(()) => (Some(Command::Volume { deck, value: v }), None),
                            Err(n) => (None, Some(n)),
                        },
                        0x02 => match self.absolute(Ctl::EqLow(deck), v, ds.eq[0], 0.03) {
                            Ok(()) => (Some(Command::Eq { deck, band: crate::command::EqBand::Low, value: v }), None),
                            Err(n) => (None, Some(n)),
                        },
                        0x01 => match self.absolute(Ctl::Filter(deck), v, ds.filter, 0.03) {
                            Ok(()) => (Some(Command::Filter { deck, value: v }), None),
                            Err(n) => (None, Some(n)),
                        },
                        _ => unmapped("deck CC"),
                    }
                }
                _ => unmapped("CC"),
            },
            _ => unmapped("message"),
        }
    }

    /// 14-bit pitch (0..16383) → pitch −1..1. Fader top (0) = −1 = slower, CDJ convention.
    fn pitch_14(&mut self, deck: u8, v14: u16, engine: f64) -> (Option<Command>, Option<String>) {
        let value = (v14 as f64 / 16383.0) * 2.0 - 1.0;
        match self.absolute(Ctl::Pitch(deck), value, engine, 0.05) {
            Ok(()) => (Some(Command::Pitch { deck, value }), None),
            Err(n) => (None, Some(n)),
        }
    }

    /// LEDs as they should be now: (status, note, value).
    pub fn leds(&self, snap: &Snapshot) -> Vec<(u8, u8, u8)> {
        let on = |b: bool| if b { LED_ON } else { 0 };
        let mut v = Vec::with_capacity(24);
        v.push((0x91, 0x03, on(self.vinyl)));
        for d in 0..2u8 {
            let s = &snap.decks[d as usize];
            let st = 0x91 + d;
            let at_cue = s.loaded && (s.position - s.cue_point).abs() < 0.02;
            v.push((st, 0x07, on(s.playing)));
            v.push((st, 0x06, on(at_cue && !s.playing)));
            v.push((st, 0x05, on(s.synced)));
            v.push((st, 0x0C, on(s.pfl)));
            let pads = 0x96 + d;
            for i in 0..4u8 {
                v.push((pads, i, on(!s.hotcues[i as usize].is_nan())));
                v.push((pads, 0x30 + i, on(s.loop_beats == LOOP_PAD_BEATS[i as usize])));
            }
        }
        v
    }

    /// Bytes for LEDs that changed since last time (all of them when `force`).
    pub fn led_updates(&mut self, snap: &Snapshot, force: bool) -> Vec<u8> {
        let mut out = Vec::new();
        for (st, note, val) in self.leds(snap) {
            if force || self.leds_sent.get(&(st, note)) != Some(&val) {
                out.extend_from_slice(&[st, note, val]);
                self.leds_sent.insert((st, note), val);
            }
        }
        out
    }
}
