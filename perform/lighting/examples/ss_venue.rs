//! Print a SoundSwitch venue as Summit venue JSON: `ss_venue <SoundSwitchVenues.bin> [MAIN] [--save]`.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let b = std::fs::read(&a[1]).expect("read");
    println!("venues: {:?}", perform_lighting::soundswitch::venues::list(&b));
    let name = a.get(2).map(|s| s.as_str()).unwrap_or("MAIN");
    let v = perform_lighting::soundswitch::venues::import(&b, name, &a[1]).unwrap();
    for f in &v.fixtures {
        println!("{:5} {:36} {:6} {:7} u{} @{:3} {}ch {:?}", f.id, f.name, f.kind, f.mode, f.universe, f.address, f.footprint(),
            f.channels.iter().map(|c| format!("{}:{:?}", c.offset, c.kind)).collect::<Vec<_>>());
    }
    println!("groups {:?}\nnotes {:?}\ncheck {:?}", v.groups, v.notes, v.check());
    if a.iter().any(|x| x == "--save") { println!("saved {:?}", v.save()); }
}
