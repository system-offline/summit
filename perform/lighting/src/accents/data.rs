//! [accents] The accent data the lighting consumes, and the **adapter** from whatever the
//! analysis layer publishes (`perform/ACCENTS.md` › Data) to it.
//!
//! Everything else in `accents/` reads only `Accent` / `AccentSet`. When the analysis schema moves
//! a field, change `adapt_accent` / `adapt` here and nothing else. The adapter is tolerant on
//! purpose: aliases for field names, kinds matched by substring, groups as numbers or strings, a
//! bare array or an object with `accents` and `groups` / `signature_groups` / `summary.groups`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What kind of sound the accent is (the grammar's vocabulary; `gen.rs` maps each to a treatment).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Synth / chord / pluck stab.
    Stab,
    /// Vocal shout, chop or chant hit.
    Vocal,
    /// Orchestral or brass hit.
    OrchHit,
    /// The final hit of a snare roll.
    RollEnd,
    /// Reverse cymbal / reverse reverb swell (rises into its end).
    Swell,
    /// The peak of a riser.
    RiserPeak,
    /// Impact, boom, crash.
    Impact,
    /// Sub drop (a falling bass boom).
    SubDrop,
    /// A silence gap (the music stops, typically before a drop).
    Silence,
    /// Tape stop / pitch-down stop.
    TapeStop,
    /// Glitch / stutter edit.
    Glitch,
    /// The bass drops out for a stretch (filter cut, bass mute).
    BassOut,
    /// A recurring sound with no clearer kind.
    Signature,
    Other,
}

impl Kind {
    pub const ALL: [Kind; 14] = [Kind::Stab, Kind::Vocal, Kind::OrchHit, Kind::RollEnd, Kind::Swell, Kind::RiserPeak, Kind::Impact, Kind::SubDrop, Kind::Silence, Kind::TapeStop, Kind::Glitch, Kind::BassOut, Kind::Signature, Kind::Other];

    pub fn id(self) -> &'static str {
        match self {
            Kind::Stab => "stab",
            Kind::Vocal => "vocal",
            Kind::OrchHit => "orch_hit",
            Kind::RollEnd => "roll_end",
            Kind::Swell => "swell",
            Kind::RiserPeak => "riser_peak",
            Kind::Impact => "impact",
            Kind::SubDrop => "sub_drop",
            Kind::Silence => "silence",
            Kind::TapeStop => "tape_stop",
            Kind::Glitch => "glitch",
            Kind::BassOut => "bass_out",
            Kind::Signature => "signature",
            Kind::Other => "other",
        }
    }

    /// (EN, JA) noun for the why lines: "synth stab", "vocal shout" …
    pub fn noun(self) -> (&'static str, &'static str) {
        match self {
            Kind::Stab => ("synth stab", "シンセスタブ"),
            Kind::Vocal => ("vocal shout", "ボーカルシャウト"),
            Kind::OrchHit => ("orchestral hit", "オーケストラヒット"),
            Kind::RollEnd => ("snare-roll final hit", "スネアロールの締め"),
            Kind::Swell => ("reverse swell", "リバーススウェル"),
            Kind::RiserPeak => ("riser peak", "ライザーの頂点"),
            Kind::Impact => ("impact", "インパクト"),
            Kind::SubDrop => ("sub drop", "サブドロップ"),
            Kind::Silence => ("silence gap", "無音のギャップ"),
            Kind::TapeStop => ("tape stop", "テープストップ"),
            Kind::Glitch => ("glitch stutter", "グリッチスタッター"),
            Kind::BassOut => ("bass dropout", "ベース抜き"),
            Kind::Signature => ("signature sound", "シグネチャー音"),
            Kind::Other => ("accent", "アクセント"),
        }
    }

    /// The analysis layer's kind string → ours (substring match, most specific first).
    pub fn parse(s: &str) -> Kind {
        let s = s.to_ascii_lowercase();
        let has = |w: &str| s.contains(w);
        if has("tape") {
            Kind::TapeStop
        } else if has("bass_out") || has("bass_drop") || has("bass_cut") || has("bass_mute") {
            Kind::BassOut
        } else if has("silen") || has("gap") || has("cut_out") || has("dropout") || has("dead_stop") || s == "stop" {
            Kind::Silence
        } else if has("sub") {
            Kind::SubDrop
        } else if has("riser") || has("uplift") {
            Kind::RiserPeak
        } else if has("reverse") || has("swell") || has("rev_") {
            Kind::Swell
        } else if has("roll") {
            Kind::RollEnd
        } else if has("orch") || has("brass") || has("horn") {
            Kind::OrchHit
        } else if has("vocal") || has("vox") || has("shout") || has("chant") || has("voice") {
            Kind::Vocal
        } else if has("glitch") || has("stutter") {
            Kind::Glitch
        } else if has("stab") || has("synth") || has("chord") || has("pluck") {
            Kind::Stab
        } else if has("impact") || has("boom") || has("crash") || has("hit") {
            Kind::Impact
        } else if has("sign") || has("recur") || has("motif") {
            Kind::Signature
        } else {
            Kind::Other
        }
    }

    /// Landing kinds: the sound leads into `t_ms` (`Accent::lead_ms` long) instead of starting on it.
    pub fn lands(self) -> bool {
        matches!(self, Kind::Swell | Kind::RiserPeak | Kind::RollEnd)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Band {
    Low,
    #[default]
    Mid,
    High,
    Full,
}

impl Band {
    pub fn parse(s: &str) -> Band {
        let s = s.to_ascii_lowercase();
        if s.contains("low") || s.contains("sub") || s.contains("bass") {
            Band::Low
        } else if s.contains("high") || s.contains("air") || s.contains("treble") || s.contains("hi") {
            Band::High
        } else if s.contains("full") || s.contains("broad") || s.contains("wide") {
            Band::Full
        } else {
            Band::Mid
        }
    }
}

/// One accent marker, on the track's own timeline (deck position, ms).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Accent {
    /// The attack; for landing kinds (riser peak, reverse swell, snare-roll end) the landing moment.
    pub t_ms: f64,
    /// How long the sound lasts after `t_ms`.
    #[serde(default)]
    pub dur_ms: f64,
    /// Landing kinds: how long the lead-in ran before `t_ms` (0 = unknown).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub lead_ms: f64,
    pub kind: Kind,
    /// 0..1.
    #[serde(default = "one")]
    pub strength: f32,
    /// 0..1.
    #[serde(default = "one")]
    pub confidence: f32,
    /// Position inside its beat, 0..1, on the *analysis* grid (the lighting recomputes its own on
    /// the show's grid; this is kept for the why view).
    #[serde(default)]
    pub beat_phase: f32,
    #[serde(default)]
    pub offbeat: bool,
    #[serde(default)]
    pub band: Band,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_class: Option<u8>,
    /// Recurring-motif id (the same sound returning); -1 = none.
    #[serde(default = "minus_one")]
    pub group: i32,
    #[serde(default = "minus_one")]
    pub section_idx: i32,
}

fn one() -> f32 {
    1.0
}
fn is_zero(x: &f64) -> bool {
    *x == 0.0
}
fn minus_one() -> i32 {
    -1
}

impl Accent {
    /// The accent's moment: where the light must land.
    pub fn moment_ms(&self) -> f64 {
        self.t_ms
    }
}

/// A recurring sound, from the analysis summary (or rebuilt from the accents' `group` ids).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GroupInfo {
    pub id: i32,
    pub kind: Kind,
    /// The analysis layer's own label, if it gives one ("off-beat synth stab").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default)]
    pub count: usize,
}

/// A track's accents, sorted by time.
#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct AccentSet {
    /// Where they came from ("analysis", "fixture:offbeat_stabs", a file name): shown in the why view.
    #[serde(default)]
    pub source: String,
    pub accents: Vec<Accent>,
    #[serde(default)]
    pub groups: Vec<GroupInfo>,
}

impl<'de> Deserialize<'de> for AccentSet {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<AccentSet, D::Error> {
        let v = Value::deserialize(d)?;
        Ok(adapt(&v))
    }
}

impl AccentSet {
    pub fn from_json(s: &str) -> Result<AccentSet, String> {
        let v: Value = serde_json::from_str(s).map_err(|e| format!("accents json: {e}"))?;
        Ok(adapt(&v))
    }

    pub fn is_empty(&self) -> bool {
        self.accents.is_empty()
    }

    /// Sort, drop junk, and (re)build the group table from the accents.
    pub fn normalise(mut self) -> AccentSet {
        self.accents.retain(|a| a.t_ms.is_finite() && a.dur_ms.is_finite() && a.t_ms >= 0.0);
        for a in &mut self.accents {
            a.dur_ms = a.dur_ms.max(0.0);
            a.lead_ms = if a.lead_ms.is_finite() { a.lead_ms.max(0.0) } else { 0.0 };
            a.strength = if a.strength.is_finite() { a.strength.clamp(0.0, 1.0) } else { 0.0 };
            a.confidence = if a.confidence.is_finite() { a.confidence.clamp(0.0, 1.0) } else { 0.0 };
        }
        self.accents.sort_by(|x, y| x.t_ms.total_cmp(&y.t_ms).then(x.kind.cmp(&y.kind)));
        // counts are always ours (what is really in the list); labels and kinds from the summary
        let mut ids: Vec<i32> = self.accents.iter().map(|a| a.group).filter(|g| *g >= 0).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut groups = vec![];
        for id in ids {
            let members: Vec<&Accent> = self.accents.iter().filter(|a| a.group == id).collect();
            let given = self.groups.iter().find(|g| g.id == id);
            // the most common kind among the members (ties: the summary's, then enum order)
            let mut best = (given.map(|g| g.kind).unwrap_or(Kind::Other), 0usize);
            for k in Kind::ALL {
                let c = members.iter().filter(|a| a.kind == k).count();
                if c > best.1 {
                    best = (k, c);
                }
            }
            groups.push(GroupInfo { id, kind: best.0, label: given.map(|g| g.label.clone()).unwrap_or_default(), count: members.len() });
        }
        self.groups = groups;
        self
    }
}

// ------------------------------------------------------------------ the adapter

fn num(v: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|k| v.get(*k)).and_then(|x| x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse().ok())))
}

fn text<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| v.get(*k)).and_then(|x| x.as_str())
}

/// A group id as given (number, or a string hashed to a stable non-negative id).
fn group_id(v: Option<&Value>) -> i32 {
    match v {
        Some(Value::Number(n)) => n.as_i64().map(|x| if x < 0 { -1 } else { (x & 0x3fff_ffff) as i32 }).unwrap_or(-1),
        Some(Value::String(s)) if !s.is_empty() => {
            if let Ok(x) = s.parse::<i64>() {
                return if x < 0 { -1 } else { (x & 0x3fff_ffff) as i32 };
            }
            // the analysis layer's ids: "A" (the most frequent), "B", …
            if let [c] = s.as_bytes() {
                if c.is_ascii_alphabetic() {
                    return (c.to_ascii_uppercase() - b'A') as i32;
                }
            }
            let mut h: u32 = 2166136261;
            for b in s.bytes() {
                h = (h ^ b as u32).wrapping_mul(16777619);
            }
            (h & 0x3fff_ffff) as i32
        }
        _ => -1,
    }
}

fn adapt_accent(v: &Value) -> Option<Accent> {
    let t_ms = num(v, &["t_ms", "time_ms", "ms"]).or_else(|| num(v, &["t", "t_s", "time", "time_s"]).map(|s| s * 1000.0))?;
    let dur_ms = num(v, &["dur_ms", "duration_ms", "len_ms"]).or_else(|| num(v, &["dur", "dur_s", "duration"]).map(|s| s * 1000.0)).unwrap_or(0.0);
    let kind = text(v, &["kind", "type", "class"]).map(Kind::parse).unwrap_or(Kind::Other);
    let beat_phase = num(v, &["beat_phase", "phase"]).unwrap_or(0.0) as f32;
    let offbeat = v.get("offbeat").or_else(|| v.get("off_beat")).and_then(|x| x.as_bool()).unwrap_or_else(|| {
        let ph = beat_phase.rem_euclid(1.0);
        ph > 0.12 && ph < 0.88
    });
    let band = match v.get("band") {
        Some(Value::String(s)) => Band::parse(s),
        Some(Value::Number(n)) => match n.as_i64().unwrap_or(1) {
            0 => Band::Low,
            1 => Band::Mid,
            2 => Band::High,
            _ => Band::Full,
        },
        _ => Band::Mid,
    };
    let pitch_class = num(v, &["pitch_class", "pc", "pitch"]).filter(|x| *x >= 0.0).map(|x| (x as i64).rem_euclid(12) as u8);
    Some(Accent {
        t_ms,
        dur_ms,
        lead_ms: num(v, &["lead_ms", "lead_in_ms"]).or_else(|| num(v, &["lead", "lead_s"]).map(|s| s * 1000.0)).unwrap_or(0.0),
        kind,
        strength: num(v, &["strength", "salience", "level"]).unwrap_or(1.0) as f32,
        // a crash is lit like an impact but the analysis layer rates the kind weak: discounted here
        confidence: num(v, &["confidence", "conf", "prob"]).unwrap_or(1.0) as f32 * if text(v, &["kind", "type", "class"]).is_some_and(|k| k.to_ascii_lowercase().contains("crash")) { 0.6 } else { 1.0 },
        beat_phase,
        offbeat,
        band,
        pitch_class,
        group: group_id(v.get("group").or_else(|| v.get("group_id")).or_else(|| v.get("motif"))),
        section_idx: num(v, &["section_idx", "section"]).map(|x| x as i32).unwrap_or(-1),
    })
}

/// Any accepted JSON shape → `AccentSet` (normalised). Unknown / broken entries are skipped.
pub fn adapt(v: &Value) -> AccentSet {
    let list = v.as_array().or_else(|| v.get("accents").and_then(|x| x.as_array())).or_else(|| v.get("markers").and_then(|x| x.as_array()));
    let accents: Vec<Accent> = list.map(|l| l.iter().filter_map(adapt_accent).collect()).unwrap_or_default();
    let glist = v
        .get("groups")
        .or_else(|| v.get("signature_groups"))
        .or_else(|| v.get("signatures"))
        .or_else(|| v.get("summary").and_then(|s| s.get("signature").or_else(|| s.get("groups")).or_else(|| s.get("signature_groups")).or_else(|| s.get("signatures"))))
        .and_then(|x| x.as_array());
    let groups: Vec<GroupInfo> = glist
        .map(|l| {
            l.iter()
                .filter_map(|g| {
                    let id = group_id(g.get("id").or_else(|| g.get("group")).or_else(|| g.get("group_id")));
                    (id >= 0).then(|| GroupInfo {
                        id,
                        kind: text(g, &["kind", "type", "class"]).map(Kind::parse).unwrap_or(Kind::Other),
                        label: text(g, &["label", "name", "description"]).unwrap_or("").to_string(),
                        count: num(g, &["count", "n"]).unwrap_or(0.0) as usize,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let source = text(v, &["source"]).unwrap_or("").to_string();
    AccentSet { source, accents, groups }.normalise()
}

/// `<lighting data>/accents/<track_id>.json`: where a set for a track is looked up until the
/// analysis carries its accents itself (then `super::resolve` reads them from there).
pub fn sidecar_path(track_id: &str) -> std::path::PathBuf {
    crate::data_dir().join("accents").join(format!("{}.json", crate::show::sanitize(track_id)))
}

pub fn load_sidecar(track_id: &str) -> Option<AccentSet> {
    if track_id.is_empty() {
        return None;
    }
    let s = std::fs::read_to_string(sidecar_path(track_id)).ok()?;
    let mut set = AccentSet::from_json(&s).ok()?;
    if set.source.is_empty() {
        set.source = "analysis".into();
    }
    (!set.is_empty()).then_some(set)
}

/// Store a track's accents beside its analysis (what the app does with the analysis layer's
/// `accents.get` result before it generates).
pub fn save_sidecar(track_id: &str, set: &AccentSet) -> Result<std::path::PathBuf, String> {
    if track_id.is_empty() {
        return Err("no track id".into());
    }
    let p = sidecar_path(track_id);
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    crate::write_atomic(&p, serde_json::to_string(set).map_err(|e| e.to_string())?.as_bytes())?;
    Ok(p)
}

pub fn remove_sidecar(track_id: &str) -> bool {
    std::fs::remove_file(sidecar_path(track_id)).is_ok()
}

/// The legend for the timeline lane: every kind with its names and tick colour.
pub fn legend() -> Value {
    let colour = |k: Kind| match k {
        Kind::Stab => "#00D8FF",
        Kind::Vocal => "#FF7AB6",
        Kind::OrchHit => "#FFC53D",
        Kind::RollEnd => "#FF8A3D",
        Kind::Swell => "#B58CFF",
        Kind::RiserPeak => "#7FB2FF",
        Kind::Impact => "#FF5A4F",
        Kind::SubDrop => "#4F6BFF",
        Kind::Silence => "#9AA0A6",
        Kind::TapeStop => "#C49A6C",
        Kind::Glitch => "#5BE38A",
        Kind::BassOut => "#6E7BD9",
        Kind::Signature => "#2FD3C0",
        Kind::Other => "#8A8F98",
    };
    Value::Array(
        Kind::ALL
            .iter()
            .map(|k| {
                let (en, ja) = k.noun();
                let (hen, hja) = super::select::Treatment::for_kind(*k).words();
                serde_json::json!({"kind": k.id(), "name": en, "name_ja": ja, "color": colour(*k), "light": hen.replace("{c}", "the accent colour"), "light_ja": hja.replace("{c}", "アクセント色")})
            })
            .collect(),
    )
}
