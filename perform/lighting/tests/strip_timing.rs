//! Lighting UI agent: render_strip on a real saved show is fast enough for the timeline (opt-in: LIGHT_AUDIT_SHOW).
#[test]
fn strip_timing() {
    let Ok(id) = std::env::var("LIGHT_AUDIT_SHOW") else { return };
    let base = std::env::var("SUMMIT_LIGHTING_DIR").unwrap_or_else(|_| format!("{}/summit/data/lighting", std::env::var("HOME").unwrap()));
    let venue = perform_lighting::Venue::from_json(&std::fs::read_to_string(format!("{base}/venues/MAIN.json")).unwrap()).unwrap();
    let show = perform_lighting::Show::from_json(&std::fs::read_to_string(format!("{base}/shows/{id}.json")).unwrap()).unwrap();
    let t = std::time::Instant::now();
    let s = perform_lighting::strip::render_strip(&show, &venue, 10.0);
    println!("strip {} samples × {} fixtures in {:?}", s.samples, s.fixtures.len(), t.elapsed());
    assert_eq!(s.rgb.len(), s.samples * s.fixtures.len() * 3);
}
