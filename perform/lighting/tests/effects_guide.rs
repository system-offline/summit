//! [guide] The effects guide (src/guide.rs, guide/effects.json): every effect in the code has an
//! entry (new ones can't ship undocumented), entries are well formed, the Markdown is current and
//! every entry with a visual has its strip.
use std::collections::BTreeSet;

use perform_lighting::guide::{self, code_ids};

#[test]
fn every_effect_in_the_code_has_a_guide_entry() {
    let g = guide::load();
    let have: BTreeSet<(String, String)> = g.entries.iter().map(|e| (e.code.kind.clone(), e.code.key.clone())).collect();
    let mut missing = vec![];
    for (kind, key) in code_ids() {
        // a setting entry may document a field or one of its sub-fields ("spatial.pixel_fx")
        let ok = have.contains(&(kind.to_string(), key.clone())) || (kind == "setting" && have.iter().any(|(k, x)| k == "setting" && x.starts_with(&format!("{key}."))));
        if !ok {
            missing.push(format!("{kind}:{key}"));
        }
    }
    assert!(missing.is_empty(), "add guide/effects.json entries for: {missing:?}");
}

#[test]
fn entries_are_well_formed() {
    let g = guide::load();
    let sections: BTreeSet<&str> = g.sections.iter().map(|s| s.id.as_str()).collect();
    let mut ids = BTreeSet::new();
    for e in &g.entries {
        assert!(ids.insert(e.id.clone()), "duplicate id {}", e.id);
        assert!(sections.contains(e.section.as_str()), "{}: unknown section {}", e.id, e.section);
        assert!(!e.name.is_empty() && !e.summary.is_empty(), "{}", e.id);
        assert!(!e.looks.is_empty() || e.section == "settings" || e.section == "styles" || e.section == "energy" || e.section == "colour", "{}: no looks", e.id);
        for m in &e.tally {
            let k = m.split(':').next().unwrap();
            assert!(["block", "motif_family", "motif_shape", "var", "motion", "effect", "strobe", "param", "style"].contains(&k), "{}: unknown tally matcher {m}", e.id);
        }
        if let Some(v) = &e.visual {
            assert!(["motif", "move", "show"].contains(&v["kind"].as_str().unwrap_or("")), "{}: visual {v}", e.id);
        }
        // English only
        assert!(!format!("{e:?}").chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c)), "{}: Japanese text", e.id);
    }
    for s in &g.sections {
        assert!(g.entries.iter().any(|e| e.section == s.id), "empty section {}", s.id);
    }
}

#[test]
fn markdown_and_strips_are_current() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let md = guide::markdown(&guide::load(), &guide::tally(), "lighting/guide/strips/");
    let on_disk = std::fs::read_to_string(root.join("../LIGHTING_EFFECTS_GUIDE.md")).unwrap_or_default();
    assert!(md == on_disk, "perform/LIGHTING_EFFECTS_GUIDE.md is stale: cargo run -p perform_lighting --release --example effects_guide -- md");
    for e in guide::load().entries.iter().filter(|e| e.visual.is_some()) {
        assert!(root.join(format!("guide/strips/{}.png", e.id)).exists(), "no strip for {}: … --example effects_guide -- strips {}", e.id, e.id);
    }
}

#[test]
fn tally_matchers_read_saved_shows() {
    let s: serde_json::Value = serde_json::json!({
        "meta": {"generator": perform_lighting::generate::GENERATOR, "style": "club"},
        "motif": {"family": "chase", "shape": "linear", "sections": [{"kind": "statement"}]},
        "blocks": [{"block": "freeze", "start": 0, "end": 4}],
        "params": {"strobe": 0.5, "dark_intro": false},
        "tracks": [{"group": "wedges", "cues": [{"start": 0, "end": 1, "effect": {"type": "motion", "shape": "comet"}, "strobe": {"rate": 8}}]}]
    });
    assert!(guide::is_generated(&s));
    for m in ["block:freeze", "motif_family:chase", "motif_shape:linear", "var:statement", "motion:comet", "effect:motion", "strobe", "style:club", "param:strobe"] {
        assert!(guide::matches(&s, m), "{m}");
    }
    for m in ["block:zoetrope", "motif_family:pulse", "motion:bounce", "param:dark_intro", "var:dark"] {
        assert!(!guide::matches(&s, m), "{m}");
    }
}
