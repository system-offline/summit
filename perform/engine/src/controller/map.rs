//! The controller-map format (`summit.controller-map/1`): a controller mapping as data.
//!
//! One JSON document per controller. Inputs are bindings from a MIDI message to a Summit action
//! (`deck.play_toggle`, `deck.pitch`, `crossfader` …, see [`ACTIONS`]); outputs are LEDs driven by
//! engine state. The same format is written by MIDI learn, the rekordbox CSV importer and the
//! built-in maps (`maps/*.json`), and is what the Controllers screen saves, exports and imports.
//! perform/CONTROLLERS.md documents it for people.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const FORMAT: &str = "summit.controller-map/1";

/// A whole mapping.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControllerMap {
    #[serde(default = "format_default")]
    pub format: String,
    /// Stable id ("djcontrol-mix", "rekordbox-ddj-flx4", "user-…").
    pub id: String,
    pub name: String,
    /// `builtin` | `user` | `rekordbox` (imported) | `learned`.
    #[serde(default)]
    pub source: String,
    /// Port names this map is for: exact name or case-insensitive substring.
    #[serde(default)]
    pub ports: Vec<String>,
    /// Number of decks on the controller.
    #[serde(default = "two")]
    pub decks: u8,
    /// Controller deck → Summit deck (null = not used). Default: identity.
    #[serde(default)]
    pub routing: Vec<Option<u8>>,
    /// Sent on connect / on disconnect (hex messages, e.g. "B0 7F 7F").
    #[serde(default)]
    pub hello: Vec<String>,
    #[serde(default)]
    pub goodbye: Vec<String>,
    #[serde(default)]
    pub options: Options,
    #[serde(default)]
    pub inputs: Vec<Binding>,
    #[serde(default)]
    pub outputs: Vec<Led>,
    /// Messages with no binding: a description for the "why" log (`"unmapped: <label>"`).
    #[serde(default)]
    pub fallbacks: Vec<Fallback>,
    /// What the importer found but could not map (function name, message, reason).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmapped: Vec<Unmapped>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

fn format_default() -> String {
    FORMAT.into()
}
fn two() -> u8 {
    2
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Vinyl (scratch) mode at start.
    pub vinyl_default: bool,
    /// Relative jog ticks per platter revolution (the engine's jog is 248 ticks = 1.8 s).
    pub jog_ticks_per_rev: f64,
    /// Soft-takeover pickup window for absolute controls (0..1 scale); pitch uses `pitch_takeover`.
    pub takeover: f64,
    pub pitch_takeover: f64,
    /// LED values.
    pub led_on: u8,
    pub led_off: u8,
    /// Knobs without a click at the center: this far around it (0..0.5) counts as the exact center (EQ, trim,
    /// filter, color, second knobs).
    pub center_zone: f64,
}

impl Default for Options {
    fn default() -> Options {
        Options { vinyl_default: true, jog_ticks_per_rev: 248.0, takeover: 0.03, pitch_takeover: 0.05, led_on: 0x7F, led_off: 0, center_zone: 0.0 }
    }
}

/// How a control encodes its value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Encoding {
    /// Note / CC button: value > 0 = pressed.
    #[default]
    Button,
    /// 7-bit absolute (0..127).
    Abs7,
    /// 14-bit absolute: MSB on `midi`, LSB on `lsb`; applied on the LSB (MSB-only controllers detected).
    Abs14,
    /// Relative, two's complement around 0 (0x01 = +1, 0x7F = −1). Hercules, most generic encoders.
    RelTwos,
    /// Relative, offset 64 (0x41 = +1, 0x3F = −1). Pioneer jogs and encoders.
    RelOffset,
    /// Relative, sign bit 0x40 (0x01 = +1, 0x41 = −1).
    RelSign,
}

impl Encoding {
    pub fn is_relative(self) -> bool {
        matches!(self, Encoding::RelTwos | Encoding::RelOffset | Encoding::RelSign)
    }
    pub fn delta(self, v: u8) -> f64 {
        match self {
            Encoding::RelTwos => {
                if v < 0x40 {
                    v as f64
                } else {
                    v as f64 - 128.0
                }
            }
            Encoding::RelOffset => v as f64 - 64.0,
            Encoding::RelSign => {
                let m = (v & 0x3F) as f64;
                if v & 0x40 != 0 {
                    -m
                } else {
                    m
                }
            }
            _ => 0.0,
        }
    }
}

/// Which shift state a binding is active in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    /// Always (the controller sends a different message when shifted, or shift doesn't matter).
    #[default]
    Any,
    /// Only while the map's shift control is held.
    Shift,
    /// Only while it is not.
    Normal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    /// Message: status + data1 in hex ("91 07", "B1 08"). Note-off (8n) matches the note-on (9n).
    pub midi: String,
    /// 14-bit LSB message ("B1 28").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lsb: Option<String>,
    #[serde(default)]
    pub enc: Encoding,
    #[serde(default, skip_serializing_if = "is_any")]
    pub layer: Layer,
    /// Controller deck (routed through `routing`). None for global controls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck: Option<u8>,
    /// Summit action id (see [`ACTIONS`]); `none` = known control with no function (logged as unmapped).
    pub action: String,
    /// Action parameters (`index`, `beats`, `mode`, `semitones` …).
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
    /// What the control is, for people ("Play A", "Pad 3 B").
    #[serde(default)]
    pub label: String,
    /// Static text added to the "why" log when it fires ("shift layer").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Reverse an absolute control (1 − v), or a relative one (−delta).
    #[serde(default, skip_serializing_if = "is_false")]
    pub invert: bool,
    /// Soft takeover after the UI or sync moved the value. Default: on for absolute controls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takeover: Option<bool>,
    /// Relative controls: multiply the delta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Releases are silent (pads): no log note for a release of a `none` binding.
    #[serde(default, skip_serializing_if = "is_false")]
    pub press_only: bool,
}

fn is_any(l: &Layer) -> bool {
    *l == Layer::Any
}
fn is_false(b: &bool) -> bool {
    !*b
}

/// An LED: `midi` (status + data1) gets `on`/`off` from `state`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Led {
    pub midi: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck: Option<u8>,
    /// `vinyl`, `shift`, `deck.playing`, `deck.at_cue`, `deck.synced`, `deck.pfl`, `deck.keylock`,
    /// `deck.loaded`, `deck.hotcue` {index}, `deck.loop` {beats}, `deck.loop_active`, `deck.master`,
    /// `deck.quantize`, `deck.key_sync`; [fx] `fx.on` {unit}, `fx.channel` {unit, channel},
    /// `sampler.pad` {index}, `sampler.cue`, `pad_mode` {mode},
    /// `fx.part` {unit, part}, `fx.kind` {unit, kind}, `fx.pad` {unit, kind, beats}, `colour.kind`
    /// {kind; build: lit while Build is on with that flavor}, `build.on`, `deck.stem_on` {part}; `fx.band` {unit, band}, `fx.quantize`, `fx.tempo`, `eq.isolator`,
    /// `fx.kind_on` {unit, kind}, `fx.frozen` {unit}, `fx.steps` {unit, pattern}, `filter.character` {character}.
    ///
    /// With `lo` and `hi` in `params` it is a light that shows a value (a ring, a meter): the message's value goes
    /// from `lo` to `hi` with `fx.depth` / `fx.param` / `fx.beat` / `fx.kind_at` / `fx.channel_at` {unit},
    /// `colour.parameter`, `filter.resonance` / `.width` / `.drive`, `deck.volume`, `deck.trim`, `deck.eq_low` /
    /// `_mid` / `_high`, `deck.filter`, `colour.param`, `crossfader`, `master_volume`, `headphone_volume`, `cue_mix`,
    /// `deck.level`, `deck.level_l`, `deck.level_r`, `master.level`, `master.level_l`, `master.level_r`.
    pub state: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off: Option<u8>,
}

/// Description of messages nobody bound: `status` ("91", or "9*" for any channel), label.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fallback {
    pub status: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub press_only: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unmapped {
    pub function: String,
    #[serde(default)]
    pub midi: String,
    pub reason: String,
}

/// Parse "91 07" / "9107" / "0x91 0x07" → bytes.
pub fn parse_hex(s: &str) -> Result<Vec<u8>, String> {
    let clean: String = s.replace("0x", "").replace("0X", "").chars().filter(|c| !c.is_whitespace()).collect();
    if clean.len() % 2 != 0 || clean.is_empty() {
        return Err(format!("bad MIDI hex \"{s}\""));
    }
    (0..clean.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&clean[i..i + 2], 16).map_err(|_| format!("bad MIDI hex \"{s}\"")))
        .collect()
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ")
}

/// Status + data1 key; note-off folded onto note-on.
pub fn msg_key(status: u8, d1: u8) -> u16 {
    let s = if status & 0xF0 == 0x80 { 0x90 | (status & 0x0F) } else { status };
    ((s as u16) << 8) | d1 as u16
}

pub fn key_of(midi: &str) -> Result<u16, String> {
    let b = parse_hex(midi)?;
    if b[0] & 0x80 == 0 {
        return Err(format!("\"{midi}\" does not start with a status byte"));
    }
    Ok(msg_key(b[0], b.get(1).copied().unwrap_or(0)))
}

/// What kind of control an action wants (MIDI learn picks the encoding from it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    Button,
    Absolute,
    Relative,
}

/// One Summit function a control can be bound to.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct ActionInfo {
    pub id: &'static str,
    pub kind: ActionKind,
    pub deck: bool,
    /// Parameter name the action needs (index, beats, semitones, mode, surface), "" = none.
    pub param: &'static str,
    pub en: &'static str,
    pub ja: &'static str,
    /// Group for the UI list.
    pub group: &'static str,
}

const fn a(
    id: &'static str,
    kind: ActionKind,
    deck: bool,
    param: &'static str,
    group: &'static str,
    en: &'static str,
    ja: &'static str,
) -> ActionInfo {
    ActionInfo { id, kind, deck, param, en, ja, group }
}

use ActionKind::{Absolute as Ab, Button as Bt, Relative as Rl};

/// Every action the runner understands. The Controllers screen lists these for MIDI learn.
pub const ACTIONS: &[ActionInfo] = &[
    a("deck.play_toggle", Bt, true, "", "transport", "Play / pause", "再生/一時停止"),
    a("deck.play", Bt, true, "", "transport", "Play", "再生"),
    a("deck.pause", Bt, true, "", "transport", "Pause", "一時停止"),
    a("deck.cue", Bt, true, "", "transport", "Cue", "キュー"),
    a("deck.start", Bt, true, "", "transport", "Back to start", "先頭へ"),
    a("deck.eject", Bt, true, "", "transport", "Eject", "イジェクト"),
    a("deck.sync", Bt, true, "", "tempo", "Sync", "シンク"),
    a("deck.sync_toggle", Bt, true, "", "tempo", "Beat sync on/off", "ビートシンク オン/オフ"),
    a("deck.master", Bt, true, "", "tempo", "Tempo master", "マスター"),
    a("deck.keylock_toggle", Bt, true, "", "tempo", "Keylock on/off", "キーロック"),
    a("deck.key_sync_toggle", Bt, true, "", "tempo", "Key sync on/off", "キーシンク"),
    a("deck.pitch_range_cycle", Bt, true, "", "tempo", "Tempo range", "テンポレンジ"),
    a("deck.pitch", Ab, true, "", "tempo", "Tempo fader", "テンポフェーダー"),
    a("deck.key_shift", Bt, true, "semitones", "tempo", "Key shift", "キーシフト"),
    a("deck.jog", Rl, true, "mode", "jog", "Jog wheel", "ジョグ"),
    a("deck.jog_touch", Bt, true, "", "jog", "Jog touch", "ジョグタッチ"),
    a("vinyl_toggle", Bt, false, "", "jog", "Vinyl (scratch) mode", "バイナルモード"),
    a("deck.hotcue", Bt, true, "index", "cues", "Hot cue (set / play)", "ホットキュー"),
    a("deck.hotcue_clear", Bt, true, "index", "cues", "Delete hot cue", "ホットキュー削除"),
    a("deck.loop", Bt, true, "beats", "loops", "Beat loop", "ビートループ"),
    a("deck.loop_in", Bt, true, "", "loops", "Loop in", "ループイン"),
    a("deck.loop_out", Bt, true, "", "loops", "Loop out", "ループアウト"),
    a("deck.reloop", Bt, true, "", "loops", "Reloop / exit", "リループ/解除"),
    a("deck.active_loop_toggle", Bt, true, "", "loops", "Active loop", "アクティブループ"),
    a("deck.loop_halve", Bt, true, "", "loops", "Loop ½", "ループ ½"),
    a("deck.loop_double", Bt, true, "", "loops", "Loop ×2", "ループ ×2"),
    a("deck.beat_jump", Bt, true, "beats", "loops", "Beat jump", "ビートジャンプ"),
    a("deck.quantize_toggle", Bt, true, "", "loops", "Quantize", "クオンタイズ"),
    a("deck.volume", Ab, true, "", "mixer", "Channel fader", "チャンネルフェーダー"),
    a("deck.trim", Ab, true, "", "mixer", "Trim (on top of the automatic gain)", "トリム"),
    a("deck.eq_high", Ab, true, "", "mixer", "EQ high", "EQ ハイ"),
    a("deck.eq_mid", Ab, true, "", "mixer", "EQ mid", "EQ ミッド"),
    a("deck.eq_low", Ab, true, "", "mixer", "EQ low", "EQ ロー"),
    a("deck.filter", Ab, true, "", "mixer", "Filter", "フィルター"),
    a("deck.pfl_toggle", Bt, true, "", "mixer", "Headphone cue", "ヘッドホンキュー"),
    a("crossfader", Ab, false, "", "mixer", "Crossfader", "クロスフェーダー"),
    a("master_volume", Ab, false, "", "mixer", "Master level", "マスターレベル"),
    a("headphone_volume", Ab, false, "", "mixer", "Headphone level", "ヘッドホンレベル"),
    a("cue_mix", Ab, false, "", "mixer", "Headphone mix", "ヘッドホンミックス"),
    a("headphone_mode_toggle", Bt, false, "", "mixer", "Headphone blend / split", "ヘッドホン ブレンド/スプリット"),
    a("master_cue_toggle", Bt, false, "", "mixer", "Master headphone cue", ""),
    a("crossfader.curve", Bt, false, "curve", "mixer", "Crossfader curve (sharp / constant / smooth)", ""),
    a("crossfader.reverse_toggle", Bt, false, "", "mixer", "Crossfader reverse (hamster)", ""),
    a("crossfader.disable_toggle", Bt, false, "", "mixer", "Crossfader disable (thru)", ""),
    a("fader.curve", Bt, false, "curve", "mixer", "Channel fader curve (fast / linear / smooth)", ""),
    // [fx] Beat FX, stem FX, colour FX, stem buttons.
    a("fx.on_toggle", Bt, false, "unit", "fx", "Beat FX on/off", "ビートFX オン/オフ"),
    a("fx.on_hold", Bt, false, "unit", "fx", "Beat FX on while held", "ビートFX（押している間）"),
    a("fx.select", Bt, false, "kind", "fx", "Beat FX type", "ビートFX 種類"),
    a("fx.beat_down", Bt, false, "unit", "fx", "Beat FX beat ◀", "ビートFX ビート ◀"),
    a("fx.beat_up", Bt, false, "unit", "fx", "Beat FX beat ▶", "ビートFX ビート ▶"),
    a("fx.depth", Ab, false, "unit", "fx", "Beat FX level/depth", "ビートFX レベル/デプス"),
    a("fx.channel", Bt, false, "channel", "fx", "Beat FX channel select", "ビートFX チャンネル選択"),
    a("fx.part_toggle", Bt, false, "part", "fx", "Stem FX part (vocal / drums / inst)", "ステムFX パート"),
    a("fx.pad", Bt, true, "kind", "fx", "Pad FX (while held)", "パッドFX（押している間）"),
    a("fx.param", Ab, false, "unit", "fx", "Beat FX second knob", ""),
    a("fx.xpad", Ab, false, "unit", "fx", "X-PAD slide (beat)", ""),
    a("fx.xpad_touch", Bt, false, "unit", "fx", "X-PAD touch (plays while held)", ""),
    a("fx.band_toggle", Bt, false, "band", "fx", "Beat FX range: low / mid / hi", ""),
    a("fx.quantize_toggle", Bt, false, "", "fx", "Beat FX quantize", ""),
    a("fx.tap", Bt, false, "", "fx", "Beat FX tempo: tap", ""),
    a("fx.tempo_auto", Bt, false, "", "fx", "Beat FX tempo: auto (the track's)", ""),
    a("colour.parameter", Ab, false, "", "fx", "Color FX parameter", ""),
    a("colour.select", Bt, false, "kind", "fx", "Colour FX type", "カラーFX 種類"),
    a("colour.param", Ab, true, "", "fx", "Colour FX knob", "カラーFX つまみ"),
    // [build] `build: true` on a colour or filter knob: it turns Build while that is on.
    a("build.select", Bt, false, "kind", "fx", "Build on, with this flavor", ""),
    a("build.toggle", Bt, false, "", "fx", "Knobs: color or Build", ""),
    a("build.next", Bt, false, "", "fx", "Next Build flavor", ""),
    a("build.release", Bt, false, "", "fx", "Build: let go on the beat", ""),
    // [units] The rest of the effects, for a side box beside the controller.
    a("fx.kind_step", Rl, false, "unit", "fx", "Beat FX type (endless knob)", ""),
    a("fx.beat_step", Rl, false, "unit", "fx", "Beat FX beat (endless knob)", ""),
    a("fx.channel_step", Rl, false, "unit", "fx", "Beat FX channel (endless knob)", ""),
    a("fx.kind_pick", Ab, false, "unit", "fx", "Beat FX type (normal knob)", ""),
    a("fx.beat_pick", Ab, false, "unit", "fx", "Beat FX beat (normal knob)", ""),
    a("fx.channel_pick", Ab, false, "unit", "fx", "Beat FX channel (normal knob)", ""),
    a("filter.resonance", Ab, false, "", "fx", "Filter resonance", ""),
    a("filter.width", Ab, false, "", "fx", "Filter width", ""),
    a("filter.drive", Ab, false, "", "fx", "Filter drive", ""),
    a("fx.kind_toggle", Bt, false, "kind", "fx", "Beat FX with one effect on/off (Pump, Gate …)", ""),
    a("fx.freeze_hold", Bt, false, "unit", "fx", "Reverb freeze (while held)", ""),
    a("fx.steps", Bt, false, "pattern", "fx", "Step gate pattern", ""),
    a("fx.steps_pick", Ab, false, "unit", "fx", "Step gate pattern (normal knob)", ""),
    a("filter.character", Bt, false, "character", "fx", "Filter type", ""),
    a("filter.character_pick", Ab, false, "", "fx", "Filter type (normal knob)", ""),
    a("eq.isolator_toggle", Bt, false, "", "mixer", "EQ / Isolator", ""),
    a("deck.stem_toggle", Bt, true, "part", "stems", "Stem mute", "ステム ミュート"),
    a("deck.stem_solo", Bt, true, "part", "stems", "Stem solo", "ステム ソロ"),
    a("deck.stem_reset", Bt, true, "", "stems", "All stems back", "全ステムを戻す"),
    // [ctlview] Pioneer controls the first maps left out.
    a("deck.slip_toggle", Bt, true, "", "loops", "Slip on/off", ""),
    a("deck.slip_reverse", Bt, true, "", "transport", "Slip reverse (while held)", ""),
    a("deck.reverse_toggle", Bt, true, "", "transport", "Reverse on/off", ""),
    a("deck.pitch_reset", Bt, true, "", "tempo", "Tempo reset", ""),
    a("deck.memory_set", Bt, true, "", "cues", "Store memory cue", ""),
    a("deck.memory_delete", Bt, true, "", "cues", "Delete memory cue", ""),
    a("deck.call_cue", Bt, true, "direction", "cues", "Call memory cue", ""),
    a("deck.xf_assign", Bt, true, "side", "mixer", "Crossfader side (A / THRU / B)", ""),
    a("deck.part_level", Ab, true, "part", "stems", "Stem level", ""),
    a("fx.next", Bt, false, "unit", "fx", "Next beat FX", ""),
    a("fx.previous", Bt, false, "unit", "fx", "Previous beat FX", ""),
    a("app.zoom", Rl, false, "", "browser", "Waveform zoom", ""),
    // [sampler] Left decks play slots 1–8 of the bank, right decks 9–16.
    a("sampler.pad", Bt, true, "index", "sampler", "Sampler pad", ""),
    a("sampler.stop", Bt, true, "index", "sampler", "Stop sampler pad", ""),
    a("sampler.bank", Bt, false, "dir", "sampler", "Sampler bank (previous / next)", ""),
    a("sampler.volume", Ab, false, "", "sampler", "Sampler level", ""),
    a("sampler.cue_toggle", Bt, false, "", "sampler", "Sampler headphone cue", ""),
    a("shift", Bt, false, "", "controller", "Shift", "シフト"),
    a("app.load", Bt, true, "", "browser", "Load selected track", "選択曲をロード"),
    a("app.browse", Rl, false, "", "browser", "Browse", "ブラウズ"),
    a("app.browse_press", Bt, false, "", "browser", "Browse press", "ブラウズ決定"),
    // [ctlview] The unit's pad mode button ({mode}): the app shows those pads.
    a("app.pad_mode", Bt, true, "mode", "controller", "Pad mode", ""),
    a("app.back", Bt, false, "", "browser", "Back", "戻る"),
    a("ignore", Bt, false, "", "controller", "Ignore (note only)", "無視"),
    a("none", Bt, false, "", "controller", "No function", "機能なし"),
];

pub fn action_info(id: &str) -> Option<&'static ActionInfo> {
    ACTIONS.iter().find(|a| a.id == id)
}

impl ControllerMap {
    pub fn from_json(s: &str) -> Result<ControllerMap, String> {
        let m: ControllerMap = serde_json::from_str(s).map_err(|e| format!("bad controller map: {e}"))?;
        m.validate()?;
        Ok(m)
    }

    pub fn to_json_pretty(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Checks every message parses and every action exists.
    pub fn validate(&self) -> Result<(), String> {
        if !self.format.starts_with("summit.controller-map/") {
            return Err(format!("unknown format \"{}\"", self.format));
        }
        for b in &self.inputs {
            key_of(&b.midi)?;
            if let Some(l) = &b.lsb {
                key_of(l)?;
            }
            if action_info(&b.action).is_none() {
                return Err(format!("unknown action \"{}\" ({})", b.action, b.midi));
            }
        }
        for l in &self.outputs {
            key_of(&l.midi)?;
        }
        for h in self.hello.iter().chain(&self.goodbye) {
            parse_hex(h)?;
        }
        Ok(())
    }

    /// Controller deck → Summit deck.
    pub fn route(&self, deck: u8) -> Option<u8> {
        if self.routing.is_empty() {
            return Some(deck); // identity; the runner drops decks the engine doesn't have
        }
        self.routing.get(deck as usize).copied().flatten()
    }

    pub fn matches_port(&self, port: &str) -> bool {
        let p = port.to_lowercase();
        self.ports.iter().any(|m| port == m || p.contains(&m.to_lowercase()))
    }
}

/// The built-in maps (checked in, reviewed).
pub fn builtin_maps() -> Vec<ControllerMap> {
    vec![djcontrol_mix(), akai_midimix()]
}

/// Hercules DJControl MIX (perform/DESIGN.md table), the engine's default map.
pub fn djcontrol_mix() -> ControllerMap {
    static JSON: &str = include_str!("maps/djcontrol_mix.json");
    ControllerMap::from_json(JSON).expect("built-in DJControl MIX map")
}

/// [units] Akai MIDImix as the box beside the main controller: decks E and F, the second FX unit, second knobs.
pub fn akai_midimix() -> ControllerMap {
    static JSON: &str = include_str!("maps/akai_midimix.json");
    ControllerMap::from_json(JSON).expect("built-in MIDImix map")
}
