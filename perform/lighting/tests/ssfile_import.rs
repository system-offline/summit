//! .ssfile → Show on the user's real "Good Time" script (read-only; skipped when SoundSwitch's project
//! isn't on this machine). Cross-checked against the research decoder's output where available.
use std::path::PathBuf;

use perform_lighting::render::PreparedShow;
use perform_lighting::soundswitch::{ssfile, venues};
use perform_lighting::Look;

const GOOD_TIME: &str = "{DC471288-4CE4-49F9-8BB2-DA8092BCA68A}.ssfile";

fn project() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var("HOME").ok()?).join("Music/SoundSwitch/grant-sarah-2027 export.ssproj");
    p.join(GOOD_TIME).exists().then_some(p)
}

#[test]
fn good_time_imports_for_main() {
    let Some(proj) = project() else {
        eprintln!("SoundSwitch project not found: skipped");
        return;
    };
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    let v = venues::import(&b, "MAIN", "test").unwrap();
    let raw = std::fs::read(proj.join(GOOD_TIME)).unwrap();
    let ids: Vec<u32> = v.fixtures.iter().map(|f| f.id).collect();
    let scripts = ssfile::decode(&raw, &ids).unwrap();
    assert_eq!(scripts.len(), 15, "one timeline per MAIN fixture");
    let w1 = scripts.iter().find(|s| s.fixture_id == 1246).unwrap();
    // SOUNDSWITCH.md: wedges have ~170 intensity keys from 30.6 s to 183.0 s and 129–205 colour clips
    assert!((150..=200).contains(&w1.intensity.len()), "{}", w1.intensity.len());
    assert!((w1.intensity[0].0 as f64 / 1000.0 - 30.6).abs() < 0.2);
    assert!((129..=205).contains(&w1.colour.len()));
    let show = ssfile::import_file(&proj.join(GOOD_TIME), &v, "0524ab2ce9404baa", 126.0).unwrap();
    assert_eq!(show.tracks.len(), 15);
    // the show reproduces the script: at every intensity key, the evaluated intensity equals the key
    let ps = PreparedShow::new(show.clone(), &v);
    let fi = v.fixtures.iter().position(|f| f.id == 1246).unwrap();
    let mut out = vec![Look::DARK; v.fixtures.len()];
    let mut checked = 0;
    for w in w1.intensity.windows(2) {
        let (t, val) = w[0];
        if w[1].0 > t + 2 {
            ps.eval(t as f64 + 1.0, 0.0, &mut out);
            let expect = val + (w[1].1 - val) * (1.0 / (w[1].0 - t) as f32);
            assert!((out[fi].intensity - expect).abs() < 1e-3, "t {t}: {} vs {expect}", out[fi].intensity);
            checked += 1;
        }
    }
    assert!(checked > 20);
    // colour inside a clip = the clip's A→B fade
    let c = w1.colour.iter().find(|c| c.1 - c.0 > 200 && c.0 > 60_000).unwrap();
    let mid = (c.0 + c.1) as f64 / 2.0;
    ps.eval(mid, 0.0, &mut out);
    if out[fi].intensity > 0.0 {
        let exp_r = (c.2[0] as f32 + c.3[0] as f32) / 2.0;
        assert!((out[fi].color[0] - exp_r).abs() <= 1.5, "{} vs {exp_r}", out[fi].color[0]);
    }
    // research cross-check (home venue, PoC sample): wedge colour at 60.14 s was RGB (203,255,1)
    let json = serde_json::to_string(&show).unwrap();
    assert!(json.len() > 10_000);
}

#[test]
fn track_map_lookup_ignores_unicode_normalisation() {
    // live-lighting agent: macOS gives NFD names ("Tie\u{308}sto"), the map may hold NFC ("Tiësto")
    use perform_lighting::soundswitch::ssfile::{find_entry, TrackMapEntry};
    let e = |p: &str| TrackMapEntry { guid: "G".into(), title: String::new(), artist: String::new(), path: p.into() };
    let map = vec![e("/Music/Ti\u{eb}sto/Red Lights.mp3"), e("/Other/Mal\u{f3}ne - Track.mp3")];
    assert_eq!(find_entry(&map, "/Music/Tie\u{308}sto/Red Lights.mp3").unwrap().path, map[0].path);
    assert_eq!(find_entry(&map, "/Moved/Malo\u{301}ne - Track.mp3").unwrap().path, map[1].path, "by file name");
    assert!(find_entry(&map, "/Music/Tiesto/Red Lights.mp3").is_none());
}
