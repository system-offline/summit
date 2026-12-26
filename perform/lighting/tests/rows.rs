//! [rows] The Generate sheet's Effects rows really gate their lights: generate with a row Off and
//! none of its cue kinds (or timeline lanes) appear; every light comes from at most one row family
//! (a move drawn on the bars counts for both Sweeps & moves and Along the bars).
use std::collections::BTreeSet;
use std::sync::OnceLock;

use perform_lighting::accents::fixture;
use perform_lighting::analysis::{analyse_pcm_v3 as analyse_pcm, Analysis};
use perform_lighting::generate::{generate_with, GenParams, STYLES};
use perform_lighting::ideas::IdeaParams;
use perform_lighting::motion::BarMode;
use perform_lighting::rows::{row_of_lane, rows_of, EffectRows, Row};
use perform_lighting::{Effect, Show};

fn story() -> &'static Analysis {
    static A: OnceLock<Analysis> = OnceLock::new();
    A.get_or_init(|| {
        let sr = 22050;
        let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
        analyse_pcm(&pcm, sr, bpm, off)
    })
}

/// Every row On (accents with a marker set), so each row has something to switch off.
fn all_on(style: &str, seed: u64) -> GenParams {
    let mut p = GenParams::preset(style);
    p.seed = seed;
    p.movement = p.movement.max(0.6);
    let mut r = EffectRows::default();
    for row in Row::ALL {
        r.set(row, "on");
    }
    p.rows = Some(r);
    p.accents.set = Some(fixture::offbeat_stabs(story(), 7));
    p
}

fn rows_in(p: &GenParams, s: &Show) -> BTreeSet<Row> {
    let mut out = BTreeSet::new();
    for t in &s.tracks {
        for c in &t.cues {
            out.extend(rows_of(&t.group, &p.secondary_group, c));
        }
    }
    out.extend(s.blocks.iter().filter_map(|b| row_of_lane(&b.block)));
    out
}

#[test]
fn every_row_off_gates_its_lights() {
    let a = story();
    let mut seen: BTreeSet<Row> = BTreeSet::new();
    for st in STYLES {
        for seed in 1..=3 {
            let base = all_on(st, seed);
            // not vacuous: each row On on its own (the rest Auto) brings its lights
            for row in Row::ALL {
                let mut q = base.clone();
                let mut r = EffectRows::default();
                r.set(row, "on");
                q.rows = Some(r);
                if rows_in(&q, &generate_with(a, &q)).contains(&row) {
                    seen.insert(row);
                }
            }
            for row in Row::ALL {
                let mut p = base.clone();
                p.rows.as_mut().unwrap().set(row, "off");
                let s = generate_with(a, &p);
                let got = rows_in(&p, &s);
                if got.contains(&row) {
                    let cues: Vec<String> = s.tracks.iter().flat_map(|t| t.cues.iter().map(move |c| (t, c))).filter(|(t, c)| rows_of(&t.group, &p.secondary_group, c).contains(&row)).take(3).map(|(t, c)| format!("{} {:.0}-{:.0} {:?}", t.group, c.start, c.end, c.effect)).collect();
                    let lanes: Vec<&str> = s.blocks.iter().filter(|b| row_of_lane(&b.block) == Some(row)).map(|b| b.block.as_str()).collect();
                    panic!("{st} seed {seed}: {} is Off but its lights are in the show: {cues:?} lanes {lanes:?}", row.name());
                }
            }
        }
    }
    // the rows' lights do show up when they are On. Not Chases: with club the only style, Chases On alone picks
    // mirror-pair sweeps (the Moves row); only the retired Party preset's chase bonus made a chase motif win.
    for row in [Row::Pulses, Row::Moves, Row::Bars, Row::Builds, Row::Blackout, Row::Accents, Row::Moments] {
        assert!(seen.contains(&row), "{} never appeared with its row On", row.name());
    }
}

#[test]
fn along_the_bars_off_lights_every_bar_whole() {
    let a = story();
    for st in STYLES {
        let mut p = all_on(st, 2);
        p.rows.as_mut().unwrap().bars = "off".into();
        let s = generate_with(a, &p);
        for t in &s.tracks {
            for c in &t.cues {
                match &c.effect {
                    Some(Effect::Motion(m)) => assert!(m.bars == BarMode::Across, "{st}: a move drawn along the bars ({:?})", m.bars),
                    Some(Effect::Pixel(_)) => panic!("{st}: a pixel pattern with Along the bars Off"),
                    _ => {}
                }
            }
        }
        assert!(!s.blocks.iter().any(|b| b.block.starts_with("pixel")), "{st}: a pixel lane");
    }
}

#[test]
fn switched_off_moves_stay_off_in_the_phrase_end_fills() {
    // the user switched Comet off and still saw comets on the last bar of each phrase
    let a = story();
    for st in STYLES {
        for seed in 1..=4 {
            let mut p = GenParams::preset(st);
            p.seed = seed;
            p.movement = 0.8;
            p.ideas = IdeaParams::auto();
            // the comet shape is also drawn by Call & response and the build roll on a sweeping motif: those off too
            p.motion.off = vec!["comet".into(), "answer".into(), "roll".into()];
            let s = generate_with(a, &p);
            for c in s.tracks.iter().flat_map(|t| &t.cues) {
                if let Some(Effect::Motion(m)) = &c.effect {
                    let id = serde_json::to_value(m.shape).unwrap();
                    assert!(id != "comet", "{st} seed {seed}: a comet with Comet switched off, at beat {}", c.start);
                }
            }
            assert!(!s.blocks.iter().any(|b| b.block == "motion_comet"), "{st} seed {seed}: a comet lane");
        }
    }
}

#[test]
fn rows_on_auto_play_the_feel_as_before() {
    // the controls map onto the generator; they don't change its choices
    let a = story();
    for st in STYLES {
        let mut old = GenParams::preset(st);
        old.ideas = IdeaParams::auto();
        old.accents.mode = "off".into();
        let mut new = old.clone();
        new.rows = Some(EffectRows::default());
        let (x, y) = (generate_with(a, &old), generate_with(a, &new));
        assert_eq!(x.tracks, y.tracks, "{st}: Auto rows changed the show");
        assert_eq!(x.blocks, y.blocks, "{st}: Auto rows changed the lanes");
    }
}

#[test]
fn old_params_without_rows_still_load_and_generate() {
    // a show saved before the rows: its params JSON parses and regenerates as it always did
    let json = r#"{"style":"club","seed":7,"palette":"cool","movement":0.9,"spatial":{"pixel_fx":"off"},"motion":{"mode":"auto","off":["wave","comet"]},"ideas":{"mode":"manual","boldness":0.5}}"#;
    let (p, err) = GenParams::parse(json);
    assert!(err.is_none(), "{err:?}");
    assert!(p.rows.is_none());
    let s = generate_with(story(), &p);
    assert!(!s.tracks.is_empty());
    // the stored params round-trip without growing a rows field
    let back = serde_json::to_string(s.params.as_ref().unwrap()).unwrap();
    assert!(!back.contains("\"rows\""), "{back}");
}

#[test]
fn the_sheet_preview_draws_the_rig() {
    let t = std::time::Instant::now();
    let v = perform_lighting::rows::preview(&GenParams::preset("club"), "drop", 16);
    let fr = v["frames"].as_array().expect("frames");
    assert_eq!(fr.len(), 16, "{v}");
    assert_eq!(fr[0]["wedges"].as_array().unwrap().len(), 10);
    assert_eq!(fr[0]["bars"].as_array().unwrap().len(), 5);
    let lit = fr.iter().any(|f| f["wedges"].as_array().unwrap().iter().any(|c| c.as_array().unwrap().iter().any(|x| x.as_f64().unwrap() > 0.05)));
    assert!(lit, "the drop preview is all dark: {v}");
    println!("preview in {:?}", t.elapsed());
}
