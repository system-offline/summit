//! P86: a color set file that can't be read is kept, not written over by the next save.
use perform_lighting::colorsets::store;

#[test]
fn a_damaged_file_is_kept() {
    let d = std::env::temp_dir().join(format!("summit-colorsets-{}", std::process::id()));
    std::env::set_var("SUMMIT_LIGHTING_DIR", &d);
    assert_eq!(store::sets_damage(), None, "no file yet is no damage");
    let p = store::sets_path();
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    for (bad, kept) in [("{\"sets\": [ my sets", "colorsets.damaged.json"), ("again", "colorsets.damaged-2.json")] {
        std::fs::write(&p, bad).unwrap();
        assert!(store::sets_damage().is_some());
        let sets = store::load_sets();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), bad, "reading leaves it");
        store::save_sets(&sets).unwrap();
        assert_eq!(std::fs::read_to_string(p.with_file_name(kept)).unwrap(), bad);
        assert_eq!(store::sets_damage(), None);
        assert_eq!(store::load_sets().len(), sets.len());
    }
    // It can't be moved aside: nothing is saved.
    std::fs::write(&p, "third").unwrap();
    let ro = |on: bool| {
        let mut m = std::fs::metadata(p.parent().unwrap()).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut m, if on { 0o500 } else { 0o700 });
        std::fs::set_permissions(p.parent().unwrap(), m).unwrap();
    };
    ro(true);
    let r = store::save_sets(&store::load_sets());
    ro(false);
    assert!(r.is_err());
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "third");
    let _ = std::fs::remove_dir_all(&d);
}
