//! Virtual DDJ-FLX10, XDJ-AZ and DDJ-FLX4: what each physical control sends and which light bytes
//! it listens to, as tables. The bytes come from documents and other people's units, never from
//! Summit's own mapping code, so a test against them can catch our mistakes:
//!
//! - rekordbox 7's bundled MIDI tables (read-only; rows it marks `#` are handled inside rekordbox,
//!   the bytes are still what the unit sends);
//! - DDJ-FLX4: Mixxx's shipped mapping, `res/controllers/Pioneer-DDJ-FLX4.*`;
//! - DDJ-FLX10: two owners' mappings, Mixxx pull requests 15789 and 16539;
//! - XDJ-AZ: messages recorded from the user's own unit (tests/fixtures/xdjaz_batch*.txt).
//!
//! AlphaTheta's own MIDI message lists could not be read (their site refuses automated downloads;
//! none turned up for the FLX10). [`Proof`] says for every row what stands behind it.

use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Flx10,
    Az,
    Flx4,
}

/// What stands behind a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proof {
    /// Recorded from a real unit.
    Captured,
    /// rekordbox's table and an owner's mapping agree.
    TwoSources,
    /// One of them only.
    OneSource,
    /// Nobody confirms it: a reasoned guess. Check it on the unit.
    Guess,
}

/// How the deck number gets into the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Per {
    /// Added to the status byte (MIDI channel).
    Channel,
    /// Added to the second byte.
    Number,
    /// One control for the whole unit.
    One,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 7F down, 00 up.
    Button,
    /// Coarse byte here, fine byte 0x20 above it.
    Knob14,
    Knob7,
    /// Ticks around 0x40.
    Jog,
    /// Two's complement clicks.
    Encoder,
}

#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub name: &'static str,
    pub kind: Kind,
    pub per: Per,
    pub msg: [u8; 2],
    /// What it sends with SHIFT held (None: the same).
    pub shift: Option<[u8; 2]>,
    /// The same bytes light it.
    pub led: bool,
    pub proof: Proof,
}

use Kind::*;
use Per::*;
use Proof::*;

const fn r(name: &'static str, kind: Kind, per: Per, msg: u16, shift: u16, led: u8, proof: Proof) -> Row {
    Row {
        name,
        kind,
        per,
        msg: [(msg >> 8) as u8, msg as u8],
        shift: if shift == 0 { None } else { Some([(shift >> 8) as u8, shift as u8]) },
        led: led != 0,
        proof,
    }
}

pub const FLX10: &[Row] = &[
    r("play", Button, Channel, 0x900B, 0x9047, 1, TwoSources),
    r("cue", Button, Channel, 0x900C, 0x9048, 1, TwoSources),
    r("sync", Button, Channel, 0x9058, 0x905C, 1, TwoSources),
    r("key_sync", Button, Channel, 0x9065, 0x9064, 1, TwoSources),
    r("quantize", Button, Channel, 0x9035, 0x9068, 1, TwoSources),
    r("slip", Button, Channel, 0x9040, 0x9017, 1, TwoSources),
    r("slip_reverse", Button, Channel, 0x9015, 0x9038, 1, TwoSources),
    r("tempo_reset", Button, Channel, 0x9041, 0x9060, 1, TwoSources),
    r("loop_in", Button, Channel, 0x9010, 0x904C, 1, TwoSources),
    r("loop_out", Button, Channel, 0x9011, 0x904D, 1, TwoSources),
    // IN and OUT send these while the unit has been told a loop runs (9F 04+deck).
    r("loop_half", Button, Channel, 0x9012, 0, 0, OneSource),
    r("loop_double", Button, Channel, 0x9013, 0, 0, OneSource),
    r("loop_4", Button, Channel, 0x9014, 0x9050, 1, TwoSources),
    r("jump_back", Button, Channel, 0x905E, 0x9061, 0, TwoSources),
    r("jump_fwd", Button, Channel, 0x905F, 0x9062, 0, TwoSources),
    r("call_left", Button, Channel, 0x9051, 0x903D, 0, TwoSources),
    r("call_right", Button, Channel, 0x9053, 0x903E, 0, TwoSources),
    r("part_drums", Button, Channel, 0x900D, 0, 1, TwoSources),
    r("part_vocal", Button, Channel, 0x900E, 0, 1, TwoSources),
    r("part_inst", Button, Channel, 0x900F, 0, 1, TwoSources),
    r("shift", Button, Channel, 0x903F, 0, 0, TwoSources),
    r("touch", Button, Channel, 0x9036, 0x9067, 0, TwoSources),
    r("jog_top", Jog, Channel, 0xB022, 0xB01F, 0, TwoSources),
    r("jog_side", Jog, Channel, 0xB021, 0xB026, 0, TwoSources),
    r("tempo", Knob14, Channel, 0xB000, 0xB005, 0, TwoSources),
    r("trim", Knob14, Channel, 0xB004, 0, 0, TwoSources),
    r("eq_high", Knob14, Channel, 0xB007, 0, 0, TwoSources),
    r("eq_mid", Knob14, Channel, 0xB00B, 0, 0, TwoSources),
    r("eq_low", Knob14, Channel, 0xB00F, 0, 0, TwoSources),
    r("fader", Knob14, Channel, 0xB013, 0, 0, TwoSources),
    r("pfl", Button, Channel, 0x9054, 0x9039, 1, TwoSources),
    r("xf_a", Button, Channel, 0x9016, 0, 0, TwoSources),
    r("xf_thru", Button, Channel, 0x901D, 0, 0, TwoSources),
    r("xf_b", Button, Channel, 0x9018, 0, 0, TwoSources),
    r("crossfader", Knob14, One, 0xB61F, 0, 0, TwoSources),
    r("colour", Knob14, Number, 0xB617, 0, 0, TwoSources),
    r("colour_space", Button, One, 0x9600, 0x9608, 1, TwoSources),
    r("colour_echo", Button, One, 0x9601, 0x9609, 1, TwoSources),
    r("colour_crush", Button, One, 0x9602, 0x960A, 1, TwoSources),
    r("colour_pitch", Button, One, 0x9603, 0x960B, 1, TwoSources),
    r("colour_noise", Button, One, 0x9604, 0x960C, 1, TwoSources),
    r("colour_filter", Button, One, 0x9605, 0x960D, 1, TwoSources),
    r("fx_vocal", Button, One, 0x961B, 0x961E, 1, TwoSources),
    r("fx_drums", Button, One, 0x961C, 0x961F, 1, TwoSources),
    r("fx_inst", Button, One, 0x961D, 0x9620, 1, TwoSources),
    r("fx_kind", Button, Number, 0x9420, 0, 0, TwoSources),
    r("fx_channel", Button, Number, 0x9410, 0, 0, TwoSources),
    r("fx_beat_down", Button, One, 0x944A, 0x9466, 0, OneSource),
    r("fx_beat_up", Button, One, 0x944B, 0x946B, 0, OneSource),
    r("fx_depth", Knob14, One, 0xB402, 0, 0, TwoSources),
    r("fx_on", Button, One, 0x9447, 0x9443, 1, TwoSources),
    r("mode_1", Button, Channel, 0x901B, 0x9069, 1, TwoSources),
    r("mode_2", Button, Channel, 0x901E, 0x906B, 1, OneSource),
    r("mode_3", Button, Channel, 0x9020, 0x906D, 1, OneSource),
    r("mode_4", Button, Channel, 0x9022, 0x906F, 1, OneSource),
    r("deck_select", Button, Channel, 0x9072, 0, 0, OneSource),
    r("load", Button, Number, 0x9646, 0, 0, TwoSources),
    r("browse", Encoder, One, 0xB640, 0xB664, 0, TwoSources),
    r("back", Button, One, 0x9665, 0x9666, 0, TwoSources),
    r("master_level", Knob14, One, 0xB608, 0, 0, TwoSources),
    r("phones_mix", Knob14, One, 0xB60C, 0, 0, TwoSources),
    r("phones_level", Knob14, One, 0xB60D, 0, 0, TwoSources),
];

pub const FLX4: &[Row] = &[
    r("play", Button, Channel, 0x900B, 0x900E, 1, TwoSources),
    r("cue", Button, Channel, 0x900C, 0x9048, 1, TwoSources),
    r("sync", Button, Channel, 0x9058, 0x9060, 1, TwoSources),
    r("master", Button, Channel, 0x905C, 0, 0, TwoSources), // SYNC held
    r("loop_in", Button, Channel, 0x9010, 0x904C, 1, TwoSources),
    r("loop_out", Button, Channel, 0x9011, 0x904E, 1, TwoSources),
    r("loop_4", Button, Channel, 0x904D, 0x9050, 1, TwoSources),
    r("call_left", Button, Channel, 0x9051, 0x903E, 0, TwoSources),
    r("call_right", Button, Channel, 0x9053, 0x903D, 0, TwoSources),
    // ◄ and ► send these while the unit has been told a loop runs (9F 04+deck).
    r("loop_half", Button, Channel, 0x9012, 0, 0, OneSource),
    r("loop_double", Button, Channel, 0x9013, 0, 0, OneSource),
    r("shift", Button, Channel, 0x903F, 0, 0, TwoSources),
    r("touch", Button, Channel, 0x9036, 0x9067, 0, TwoSources),
    r("jog_top", Jog, Channel, 0xB022, 0xB029, 0, TwoSources),
    r("jog_side", Jog, Channel, 0xB021, 0, 0, TwoSources),
    r("tempo", Knob14, Channel, 0xB000, 0xB005, 0, TwoSources),
    r("trim", Knob14, Channel, 0xB004, 0, 0, TwoSources),
    r("eq_high", Knob14, Channel, 0xB007, 0, 0, TwoSources),
    r("eq_mid", Knob14, Channel, 0xB00B, 0, 0, TwoSources),
    r("eq_low", Knob14, Channel, 0xB00F, 0, 0, TwoSources),
    r("fader", Knob14, Channel, 0xB013, 0, 0, TwoSources),
    r("pfl", Button, Channel, 0x9054, 0x9068, 1, TwoSources),
    r("crossfader", Knob14, One, 0xB61F, 0, 0, TwoSources),
    r("colour", Knob14, Number, 0xB617, 0, 0, TwoSources),
    r("smart_cfx", Button, One, 0x9600, 0x9608, 1, OneSource),
    r("smart_fader", Button, One, 0x9601, 0, 1, OneSource),
    r("fx_select", Button, One, 0x9463, 0x9464, 0, TwoSources),
    // Slide switch 1 / 2 / 1&2: 94 10 for CH1, 95 11 for CH2.
    r("fx_ch1", Button, One, 0x9410, 0, 0, TwoSources),
    r("fx_ch2", Button, One, 0x9511, 0, 0, OneSource),
    r("fx_beat_down", Button, One, 0x944A, 0x9466, 0, TwoSources),
    r("fx_beat_up", Button, One, 0x944B, 0x946B, 0, TwoSources),
    r("fx_depth", Knob14, One, 0xB402, 0, 0, TwoSources),
    r("fx_on", Button, One, 0x9447, 0x9443, 1, TwoSources), // switch at 1; at 2: 95 47
    r("fx_on_ch2", Button, One, 0x9547, 0x9543, 1, TwoSources),
    r("mode_1", Button, Channel, 0x901B, 0x9069, 1, TwoSources),
    r("mode_2", Button, Channel, 0x901E, 0x906B, 1, TwoSources),
    r("mode_3", Button, Channel, 0x9020, 0x906D, 1, TwoSources),
    r("mode_4", Button, Channel, 0x9022, 0x906F, 1, TwoSources),
    r("load", Button, Number, 0x9646, 0, 0, TwoSources),
    r("browse", Encoder, One, 0xB640, 0xB664, 0, TwoSources),
    r("browse_press", Button, One, 0x9641, 0x9642, 0, TwoSources),
    r("phones_mix", Knob14, One, 0xB60C, 0, 0, TwoSources),
    r("phones_level", Knob14, One, 0xB60D, 0, 0, OneSource),
    r("master_level", Knob14, One, 0xB608, 0, 0, OneSource),
];

/// XDJ-AZ in software-control mode. Its mixer (faders, EQ, crossfader, Beat FX, Sound Color FX)
/// works on the unit's own audio; of it only the fader positions are reported.
pub const AZ: &[Row] = &[
    r("play", Button, Channel, 0x9000, 0, 1, Captured),
    r("cue", Button, Channel, 0x9001, 0, 1, Captured),
    r("sync", Button, Channel, 0x901F, 0, 1, Captured),
    r("instant_double", Button, Channel, 0x9047, 0, 0, Captured), // SYNC held
    r("master", Button, Channel, 0x901E, 0, 1, Captured),
    r("key_sync", Button, Channel, 0x9014, 0, 1, Captured),
    r("keylock", Button, Channel, 0x9011, 0, 1, Captured),
    r("tempo_range", Button, Channel, 0x9010, 0, 0, Captured),
    r("tempo_reset", Button, Channel, 0x9013, 0, 1, OneSource),
    r("vinyl", Button, Channel, 0x9012, 0, 1, Captured),
    r("quantize", Button, Channel, 0x901A, 0, 1, Captured),
    r("slip", Button, Channel, 0x902C, 0, 1, Captured),
    r("search_fwd", Button, Channel, 0x9002, 0, 0, Captured),
    r("search_back", Button, Channel, 0x9003, 0, 0, Captured),
    r("track_next", Button, Channel, 0x9004, 0, 0, Captured),
    r("track_prev", Button, Channel, 0x9005, 0, 0, Captured),
    r("loop_in", Button, Channel, 0x9006, 0, 1, Captured),
    r("loop_in_held", Button, Channel, 0x9045, 0, 0, OneSource),
    r("loop_out", Button, Channel, 0x9007, 0, 1, Captured),
    r("reloop", Button, Channel, 0x9008, 0, 1, OneSource),
    r("loop_4", Button, Channel, 0x9043, 0, 0, Captured),
    r("loop_8", Button, Channel, 0x9044, 0, 0, Captured),
    r("jump_fwd", Button, Channel, 0x9016, 0x9017, 0, Captured),
    r("jump_back", Button, Channel, 0x9018, 0x9019, 0, Captured),
    r("call_right", Button, Channel, 0x900B, 0, 0, OneSource),
    r("call_left", Button, Channel, 0x900C, 0, 0, OneSource),
    r("memory", Button, Channel, 0x900A, 0, 0, OneSource),
    r("memory_delete", Button, Channel, 0x900D, 0, 0, OneSource),
    r("shift", Button, Channel, 0x903F, 0, 0, Captured),
    r("touch", Button, Channel, 0x9020, 0x9048, 0, Captured),
    r("jog_top", Jog, Channel, 0xB022, 0xB029, 0, Captured),
    r("jog_side", Jog, Channel, 0xB021, 0xB026, 0, Captured),
    r("tempo", Knob14, Channel, 0xB000, 0, 0, Captured),
    r("needle", Knob14, Channel, 0xB01C, 0, 0, OneSource),
    r("mode_1", Button, Channel, 0x9022, 0x9026, 1, Captured), // HOT CUE / KEYBOARD
    r("mode_2", Button, Channel, 0x9023, 0x9027, 1, Captured), // BEAT LOOP / TRACK SEPARATION
    r("mode_3", Button, Channel, 0x9024, 0x9028, 1, OneSource), // PAD FX (SLIP LOOP) / KEY SHIFT
    r("mode_4", Button, Channel, 0x9025, 0x9029, 1, Captured), // BEAT JUMP / SAMPLER
    r("load", Button, Channel, 0x9051, 0, 0, Captured),
    r("crossfader", Knob7, One, 0xB40B, 0, 0, OneSource),
    r("fader", Knob7, Number, 0xB411, 0, 0, OneSource),
];

/// What the pads do, under the labels printed on the units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pads {
    HotCue,
    PadFx,
    PadFx2,
    BeatJump,
    BeatLoop,
    Sampler,
    KeyShift,
    /// KEYBOARD on the DDJs (Summit: stems), TRACK SEPARATION on the AZ.
    Stems,
    Keyboard,
}

/// A virtual unit: the buttons' memory a real one has (pad mode, SHIFT, where knobs stand) and the
/// lights it was last sent.
pub struct Unit {
    pub model: Model,
    pub shift: bool,
    pub pads: [Pads; 4],
    pub lights: HashMap<(u8, u8), u8>,
    /// Where every knob and fader really stands (0..1), by (name, deck).
    pub stands: HashMap<(&'static str, u8), f64>,
    /// Light bytes that arrive in the first moments after plugging in are lost (seconds; an
    /// FLX10 owner measured it: Mixxx PR 16539, `LED_REFRESH_DELAY_MS`).
    pub deaf_for: f64,
    pub lost: usize,
    /// Pad presses under way: the release goes out on the message of the press.
    pads_down: HashMap<(u8, u8), [u8; 2]>,
    buttons_down: HashMap<(&'static str, u8), [u8; 2]>,
}

impl Unit {
    pub fn new(model: Model) -> Unit {
        let mut u = Unit {
            model,
            shift: false,
            pads: [Pads::HotCue; 4],
            lights: HashMap::new(),
            stands: HashMap::new(),
            deaf_for: if model == Model::Az { 0.0 } else { 1.0 },
            lost: 0,
            pads_down: HashMap::new(),
            buttons_down: HashMap::new(),
        };
        for row in u.rows() {
            if matches!(row.kind, Knob14 | Knob7) {
                let at = match row.name {
                    "fader" | "master_level" | "phones_level" => 1.0,
                    _ => 0.5,
                };
                for d in 0..4 {
                    u.stands.insert((row.name, d), at);
                }
            }
        }
        u
    }

    pub fn rows(&self) -> &'static [Row] {
        match self.model {
            Model::Flx10 => FLX10,
            Model::Az => AZ,
            Model::Flx4 => FLX4,
        }
    }

    pub fn name(&self) -> &'static str {
        match self.model {
            Model::Flx10 => "DDJ-FLX10",
            Model::Az => "XDJ-AZ",
            Model::Flx4 => "DDJ-FLX4",
        }
    }

    pub fn decks(&self) -> u8 {
        if self.model == Model::Flx4 { 2 } else { 4 }
    }

    /// Jog ticks per turn. AZ: measured. FLX4: Mixxx. FLX10: an owner's tuning by ear (guess).
    pub fn jog_ticks(&self) -> f64 {
        match self.model {
            Model::Az => 3240.0,
            Model::Flx4 => 720.0,
            Model::Flx10 => 1500.0,
        }
    }

    pub fn row(&self, name: &str) -> Option<&'static Row> {
        self.rows().iter().find(|r| r.name == name)
    }

    pub fn has(&self, name: &str) -> bool {
        self.row(name).is_some()
    }

    fn place(&self, row: &Row, deck: u8, m: [u8; 2]) -> [u8; 2] {
        match row.per {
            Channel => [m[0] | deck, m[1]],
            Number => [m[0], m[1] + deck],
            One => m,
        }
    }

    /// The control's message now (SHIFT counts). Panics on a control the unit doesn't have: a
    /// script that asks for one is wrong.
    pub fn message(&self, name: &str, deck: u8) -> [u8; 2] {
        let row = self.row(name).unwrap_or_else(|| panic!("the {} has no \"{name}\"", self.name()));
        self.place(row, deck, if self.shift { row.shift.unwrap_or(row.msg) } else { row.msg })
    }

    pub fn button(&mut self, name: &str, deck: u8, down: bool) -> Vec<u8> {
        let row = self.row(name).unwrap_or_else(|| panic!("the {} has no \"{name}\"", self.name()));
        // With a loop running (and the unit told so) IN / OUT, on the FLX4 ◄ / ►, halve and double.
        let told = self.lights.get(&(0x9F, 4 + deck)).is_some_and(|v| *v > 0);
        let name2 = match (self.model, name) {
            (Model::Flx10, "loop_in") | (Model::Flx4, "call_left") if told && !self.shift => "loop_half",
            (Model::Flx10, "loop_out") | (Model::Flx4, "call_right") if told && !self.shift => "loop_double",
            _ => name,
        };
        let m = if down {
            let m = self.message(name2, deck);
            self.buttons_down.insert((row.name, deck), m);
            m
        } else {
            match self.buttons_down.remove(&(row.name, deck)) {
                Some(m) => m,
                None => return Vec::new(),
            }
        };
        if name == "shift" {
            self.shift = down;
        }
        if down {
            if let Some(n) = name.strip_prefix("mode_") {
                self.pads[deck as usize] = self.mode(n.as_bytes()[0] - b'0', self.shift);
            }
        }
        vec![m[0], m[1], if down { 0x7F } else { 0 }]
    }

    fn mode(&self, n: u8, shift: bool) -> Pads {
        if self.model == Model::Az {
            match (n, shift) {
                (1, false) => Pads::HotCue,
                (1, true) => Pads::Keyboard,
                (2, false) => Pads::BeatLoop,
                (2, true) => Pads::Stems,
                (3, false) => Pads::PadFx,
                (3, true) => Pads::KeyShift,
                (4, false) => Pads::BeatJump,
                _ => Pads::Sampler,
            }
        } else {
            match (n, shift) {
                (1, false) => Pads::HotCue,
                (1, true) => Pads::Stems,
                (2, false) => Pads::PadFx,
                (2, true) => Pads::PadFx2,
                (3, false) => Pads::BeatJump,
                (3, true) => Pads::BeatLoop,
                (4, false) => Pads::Sampler,
                _ => Pads::KeyShift,
            }
        }
    }

    /// The mode button (1..4) and whether SHIFT is needed for `p`.
    pub fn mode_button(&self, p: Pads) -> Option<(u8, bool)> {
        (1..=4).flat_map(|n| [(n, false), (n, true)]).find(|&(n, s)| self.mode(n, s) == p)
    }

    /// Bytes of pad 0..7 in the mode it is in.
    pub fn pad_message(&self, deck: u8, pad: u8, shift: bool) -> [u8; 2] {
        let p = self.pads[deck as usize];
        if self.model == Model::Az {
            // Pads 1–4 on channels 6–9, 5–8 on 10–13, 0x13 notes apart; SHIFT is the next note.
            let off = match p {
                Pads::HotCue => 0x00,
                Pads::BeatLoop => 0x02,
                Pads::PadFx => 0x04,
                Pads::PadFx2 => 0x06,
                Pads::BeatJump => 0x09,
                Pads::Keyboard => 0x0B,
                Pads::Stems => 0x0D,
                Pads::KeyShift => 0x0F,
                Pads::Sampler => 0x11,
            };
            [0x90 | (if pad < 4 { 5 } else { 9 } + deck), (pad % 4) * 0x13 + off + shift as u8]
        } else {
            let n = match p {
                Pads::HotCue => 0,
                Pads::PadFx => 1,
                Pads::BeatJump => 2,
                Pads::Sampler => 3,
                Pads::Stems | Pads::Keyboard => 4,
                Pads::PadFx2 => 5,
                Pads::BeatLoop => 6,
                Pads::KeyShift => 7,
            };
            [0x90 | (7 + 2 * deck + shift as u8), n * 0x10 + pad]
        }
    }

    pub fn pad(&mut self, deck: u8, pad: u8, down: bool) -> Vec<u8> {
        let m = if down {
            if self.pads_down.contains_key(&(deck, pad)) {
                return Vec::new(); // it is down already
            }
            let m = self.pad_message(deck, pad, self.shift);
            self.pads_down.insert((deck, pad), m);
            m
        } else {
            match self.pads_down.remove(&(deck, pad)) {
                Some(m) => m,
                None => return Vec::new(),
            }
        };
        vec![m[0], m[1], if down { 0x7F } else { 0 }]
    }

    /// Move a knob or fader: the bytes of its new place.
    pub fn knob(&mut self, name: &str, deck: u8, to: f64) -> Vec<u8> {
        let row = self.row(name).unwrap_or_else(|| panic!("the {} has no \"{name}\"", self.name()));
        self.stands.insert((row.name, deck), to);
        let m = self.message(name, deck);
        if row.kind == Knob14 {
            let v = (to.clamp(0.0, 1.0) * 16383.0).round() as u16;
            vec![m[0], m[1], (v >> 7) as u8, m[0], m[1] + 0x20, (v & 0x7F) as u8]
        } else {
            vec![m[0], m[1], (to.clamp(0.0, 1.0) * 127.0).round() as u8]
        }
    }

    pub fn stands(&self, name: &str, deck: u8) -> f64 {
        let row = self.row(name).unwrap_or_else(|| panic!("the {} has no \"{name}\"", self.name()));
        self.stands[&(row.name, deck)]
    }

    /// `ticks` of the jog in one report: the AZ splits them over several messages of 1 to 4
    /// (recorded: 6 messages every 7 ms); the DDJs are taken to send one (a guess).
    pub fn jog(&self, name: &str, deck: u8, ticks: i32) -> Vec<u8> {
        let m = self.message(name, deck);
        let most = if self.model == Model::Az { 4 } else { 63 };
        let (mut left, mut v) = (ticks, Vec::new());
        while left != 0 {
            let n = left.clamp(-most, most);
            v.extend_from_slice(&[m[0], m[1], (64 + n) as u8]);
            left -= n;
        }
        v
    }

    /// Light bytes from the software, `since_plug` seconds after plugging in.
    pub fn receive(&mut self, bytes: &[u8], since_plug: f64) {
        for m in bytes.chunks_exact(3) {
            if since_plug < self.deaf_for {
                self.lost += 1;
            } else {
                self.lights.insert((m[0], m[1]), m[2]);
            }
        }
    }

    /// Is the control's light on? None: it was never told.
    pub fn light(&self, name: &str, deck: u8) -> Option<bool> {
        let row = self.row(name)?;
        let m = self.place(row, deck, row.msg);
        self.lights.get(&(m[0], m[1])).map(|v| *v > 0)
    }

    /// The bytes of a control's light.
    pub fn place_of(&self, name: &str, deck: u8) -> [u8; 2] {
        let row = self.row(name).expect("no such control");
        self.place(row, deck, row.msg)
    }

    pub fn pad_light(&self, deck: u8, pad: u8) -> Option<bool> {
        let m = self.pad_message(deck, pad, false);
        self.lights.get(&(m[0], m[1])).map(|v| *v > 0)
    }

    /// Pulled out: lights dark, nothing is held any more (the hands let go of a dead unit, and the
    /// releases never reach the computer).
    pub fn unplug(&mut self) {
        self.lights.clear();
        self.shift = false;
        self.pads_down.clear();
        self.buttons_down.clear();
    }

    /// What it says by itself when it comes up. The AZ sends each deck's pad mode and tempo fader
    /// (recorded). The DDJs only answer a query Summit doesn't send (FLX4: Mixxx; FLX10: guess).
    pub fn hello(&mut self) -> Vec<u8> {
        self.pads = [Pads::HotCue; 4];
        let mut v = Vec::new();
        if self.model == Model::Az {
            for d in 0..2 {
                v.extend_from_slice(&[0x90 | d, 0x22, 0x7F, 0x90 | d, 0x22, 0x00]);
                let at = self.stands("tempo", d);
                v.extend(self.knob("tempo", d, at));
            }
        }
        v
    }
}
