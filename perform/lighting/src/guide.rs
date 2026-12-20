//! [guide] The effects guide: what each effect looks like on the rig, what in the music triggers it,
//! which setting turns it on or off, how often it shows up in the user's saved shows. One data file
//! (`guide/effects.json`) feeds both the app's Effects Guide window (Help › Effects Guide…) and
//! perform/LIGHTING_EFFECTS_GUIDE.md ([`markdown`]); `tests/effects_guide.rs` checks that every
//! motif family / shape / variation, motion move, idea, style and generator setting has an entry
//! and that the Markdown is current. Rendered strips: `guide/strips/<id>.png`
//! (`cargo run --example effects_guide -- strips`); saved-show counts: `guide/tally.json`
//! (`… -- tally <shows dir>`, read only).

use serde::{Deserialize, Serialize};

/// The guide's data file (the same bytes the app reads).
pub const DATA: &str = include_str!("../guide/effects.json");

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Guide {
    pub sections: Vec<GuideSection>,
    pub entries: Vec<Entry>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GuideSection {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub intro: String,
}

/// The code id an entry documents.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CodeRef {
    pub kind: String,
    pub key: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub section: String,
    pub name: String,
    pub code: CodeRef,
    pub summary: String,
    #[serde(default)]
    pub looks: String,
    #[serde(default)]
    pub triggers: Vec<String>,
    #[serde(default)]
    pub controls: Vec<String>,
    #[serde(default)]
    pub interactions: Vec<String>,
    #[serde(default)]
    pub opt_in: bool,
    /// Matchers for the saved-show count (`tally`).
    #[serde(default)]
    pub tally: Vec<String>,
    /// How to render its strip (the `effects_guide` example), or null.
    #[serde(default)]
    pub visual: Option<serde_json::Value>,
}

/// Saved-show counts (`guide/tally.json`): generated shows that contain each entry.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Tally {
    /// "2026-12-20".
    pub date: String,
    /// Generated (not imported) shows looked at.
    pub shows: usize,
    pub counts: std::collections::BTreeMap<String, usize>,
}

pub fn load() -> Guide {
    serde_json::from_str(DATA).expect("guide/effects.json")
}

/// The guide as on disk now (the build tools; `load` is the compiled-in copy).
pub fn load_file() -> Guide {
    serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/guide/effects.json")).expect("guide/effects.json")).expect("guide/effects.json")
}

pub fn tally_file() -> Tally {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/guide/tally.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn tally() -> Tally {
    serde_json::from_str(include_str!("../guide/tally.json")).unwrap_or_default()
}

/// Does a saved show (as JSON) contain this matcher?
pub fn matches(show: &serde_json::Value, m: &str) -> bool {
    let (k, v) = m.split_once(':').unwrap_or((m, ""));
    let s = |x: &serde_json::Value| x.as_str().map(str::to_string);
    let cues = || show["tracks"].as_array().into_iter().flatten().flat_map(|t| t["cues"].as_array().into_iter().flatten());
    match k {
        "block" => show["blocks"].as_array().is_some_and(|b| b.iter().any(|x| s(&x["block"]).as_deref() == Some(v))),
        "motif_family" => s(&show["motif"]["family"]).as_deref() == Some(v),
        "motif_shape" => s(&show["motif"]["shape"]).as_deref() == Some(v),
        "var" => show["motif"]["sections"].as_array().is_some_and(|x| x.iter().any(|x| s(&x["kind"]).as_deref() == Some(v))),
        "motion" => cues().any(|c| s(&c["effect"]["type"]).as_deref() == Some("motion") && s(&c["effect"]["shape"]).as_deref() == Some(v)),
        "effect" => cues().any(|c| s(&c["effect"]["type"]).as_deref() == Some(v)),
        "strobe" => cues().any(|c| !c["strobe"].is_null()),
        "style" => s(&show["meta"]["style"]).as_deref() == Some(v),
        "param" => {
            let mut x = &show["params"];
            for p in v.split('.') {
                x = &x[p];
            }
            match x {
                serde_json::Value::Bool(b) => *b,
                serde_json::Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
                serde_json::Value::String(t) => !t.is_empty() && t != "off",
                serde_json::Value::Array(a) => !a.is_empty(),
                serde_json::Value::Object(o) => !o.is_empty(),
                serde_json::Value::Null => false,
            }
        }
        _ => false,
    }
}

/// A generated show (not an imported SoundSwitch script)?
pub fn is_generated(show: &serde_json::Value) -> bool {
    show["meta"]["generator"].as_str().is_some_and(|g| g == crate::generate::GENERATOR) && show["meta"]["style"].as_str() != Some("soundswitch")
}

/// The ids the code defines, per `code.kind`, that need an entry. The `match`es are exhaustive on
/// purpose: a new motif family, shape or variation stops compiling here until it is listed.
pub fn code_ids() -> Vec<(&'static str, String)> {
    use crate::motif::{Family, Shape, VarKind};
    let mut out: Vec<(&'static str, String)> = vec![];
    for f in [Family::Chase, Family::Pulse, Family::Run, Family::Alternate, Family::Wash] {
        match f {
            Family::Chase | Family::Pulse | Family::Run | Family::Alternate | Family::Wash => out.push(("motif_family", f.id().into())),
        }
    }
    for s in [Shape::Linear, Shape::CentreOut, Shape::EdgesIn] {
        match s {
            Shape::Linear | Shape::CentreOut | Shape::EdgesIn => out.push(("motif_shape", crate::motif::shape_id(s).into())),
        }
    }
    for v in [VarKind::Dark, VarKind::Sparse, VarKind::Groove, VarKind::Develop, VarKind::Statement, VarKind::Escalated, VarKind::Afterimage, VarKind::Resolve] {
        match v {
            VarKind::Dark | VarKind::Sparse | VarKind::Groove | VarKind::Develop | VarKind::Statement | VarKind::Escalated | VarKind::Afterimage | VarKind::Resolve => {
                out.push(("variation", serde_json::to_value(v).unwrap().as_str().unwrap().into()))
            }
        }
    }
    for m in crate::motion::gen::Move::ALL {
        out.push(("motion_move", m.id().into()));
    }
    for i in crate::ideas::all() {
        out.push(("idea", i.id.into()));
    }
    for s in crate::generate::STYLES {
        out.push(("style", (*s).into()));
    }
    if let serde_json::Value::Object(o) = serde_json::to_value(crate::generate::GenParams::default()).unwrap() {
        for k in o.keys() {
            if !INTERNAL_PARAMS.contains(&k.as_str()) {
                out.push(("setting", k.clone()));
            }
        }
    }
    out
}

/// `GenParams` fields that aren't a user-facing effect choice (plumbing, set memory, the venue).
pub const INTERNAL_PARAMS: &[&str] = &["primary_group", "secondary_group", "genre", "custom_colors", "energy", "blocks", "blocks2", "scheme_params", "locks", "pixels"];

/// The guide as Markdown (perform/LIGHTING_EFFECTS_GUIDE.md). `img` = path prefix of the strips.
pub fn markdown(g: &Guide, t: &Tally, img: &str) -> String {
    let mut o = String::new();
    o.push_str("# Lighting effects guide\n\n");
    o.push_str("<!-- Generated from perform/lighting/guide/effects.json by `cargo run -p perform_lighting --example effects_guide -- md`. Do not edit by hand: edit the JSON (the app's Help › Effects Guide reads the same file). -->\n\n");
    o.push_str("What each effect looks like on the rig, what in the music makes the generator use it, which setting turns it on or off, and how often it appears in your saved shows. The rig: **wedges** = the 10 front fixtures (the primary group), **bars** = the 5 bars (the secondary group), **pixel bars** = the bars in 53-ch mode (16 segments each). Strips: 16 frames, left to right then the second row, the pixel bars above the wedges.\n\n");
    if t.shows > 0 {
        o.push_str(&format!("Counts are of your {} generated shows on {} (SoundSwitch imports not counted).\n\n", t.shows, t.date));
    }
    for s in &g.sections {
        o.push_str(&format!("- [{}](#{})\n", s.title, anchor(&s.title)));
    }
    o.push('\n');
    for s in &g.sections {
        o.push_str(&format!("## {}\n\n", s.title));
        if !s.intro.is_empty() {
            o.push_str(&format!("{}\n\n", s.intro));
        }
        for e in g.entries.iter().filter(|e| e.section == s.id) {
            o.push_str(&format!("### {}\n\n", e.name));
            o.push_str(&format!("{}{}\n\n", e.summary, if e.opt_in { " *Opt-in: Auto never picks it; add it with + in the Ideas row.*" } else { "" }));
            if e.visual.is_some() {
                o.push_str(&format!("![{}]({img}{}.png)\n\n", e.name, e.id));
            }
            if !e.looks.is_empty() {
                o.push_str(&format!("**On the rig.** {}\n\n", e.looks));
            }
            let list = |o: &mut String, h: &str, v: &[String]| {
                if !v.is_empty() {
                    o.push_str(&format!("**{h}**\n\n"));
                    for x in v {
                        o.push_str(&format!("- {x}\n"));
                    }
                    o.push('\n');
                }
            };
            list(&mut o, "What triggers it", &e.triggers);
            list(&mut o, "How you control it", &e.controls);
            list(&mut o, "Interactions", &e.interactions);
            if let Some(line) = seen(e, t) {
                o.push_str(&format!("**In your shows.** {line}\n\n"));
            }
            o.push_str(&format!("<sub>`{}` · {} `{}`</sub>\n\n", e.id, e.code.kind, e.code.key));
        }
    }
    o
}

/// "In 29 of 65 generated shows (45 %)".
pub fn seen(e: &Entry, t: &Tally) -> Option<String> {
    if e.tally.is_empty() || t.shows == 0 {
        return None;
    }
    let n = *t.counts.get(&e.id)?;
    Some(format!("In {n} of {} generated shows ({:.0} %).", t.shows, 100.0 * n as f32 / t.shows as f32))
}

fn anchor(t: &str) -> String {
    t.to_lowercase().chars().filter_map(|c| if c.is_alphanumeric() { Some(c) } else if c == ' ' || c == '-' { Some('-') } else { None }).collect()
}
