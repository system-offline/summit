//! MAIN venue import from a copy of the user's SoundSwitchVenues.bin (tests/data, read-only copy).
use perform_lighting::soundswitch::venues;
use perform_lighting::{ChannelKind, Venue};

fn main_venue() -> Venue {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    venues::import(&b, "MAIN", "test").unwrap()
}

#[test]
fn lists_venues() {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    assert_eq!(venues::list(&b).unwrap(), vec!["MAIN", "home"]);
}

#[test]
fn main_has_10_wedges_and_5_bars_at_the_researched_addresses() {
    let v = main_venue();
    assert_eq!(v.fixtures.len(), 15);
    let wedges: Vec<_> = v.fixtures.iter().filter(|f| f.kind == "wedge").collect();
    let bars: Vec<_> = v.fixtures.iter().filter(|f| f.kind == "bar").collect();
    assert_eq!(wedges.len(), 10);
    assert_eq!(bars.len(), 5);
    // SOUNDSWITCH.md: Rockwedges 1246–1255 on universe 1 at 1, 11, 21 …; bars 1400–1404 on universe 0
    for (k, w) in wedges.iter().enumerate() {
        assert_eq!(w.id, 1246 + k as u32);
        assert_eq!((w.universe, w.address), (1, 1 + 10 * k as u16));
        assert_eq!(w.footprint(), 10);
        let kinds: Vec<ChannelKind> = w.channels.iter().map(|c| c.kind).collect();
        use ChannelKind::*;
        assert_eq!(kinds, vec![Intensity, Red, Green, Blue, White, Amber, Uv, Strobe, Function, FunctionSpeed]);
    }
    let mut addrs: Vec<(u32, u16)> = bars.iter().map(|b| (b.id, b.address)).collect();
    addrs.sort();
    assert_eq!(addrs, vec![(1400, 268), (1401, 260), (1402, 207), (1403, 154), (1404, 101)]);
    for b in &bars {
        assert_eq!(b.universe, 0);
        assert_eq!(b.footprint(), 8);
        assert_eq!(b.channels[0].kind, ChannelKind::Intensity);
        assert_eq!(b.channels[7].kind, ChannelKind::Strobe);
    }
    assert!(v.check().is_empty(), "{:?}", v.check());
    // groups: wedges in order, bars left → right by name
    assert_eq!(v.resolve_group("wedges").len(), 10);
    let bar_order: Vec<u32> = v.groups.iter().find(|g| g.name == "bars").unwrap().fixtures.clone();
    assert_eq!(bar_order, vec![1404, 1403, 1400, 1401, 1402]);
    assert_eq!(v.resolve_group("all").len(), 15);
    assert_eq!(v.resolve_group("fixture:1250").len(), 1);
}

#[test]
fn venue_json_round_trip() {
    let v = main_venue();
    let j = v.to_json_pretty();
    assert_eq!(Venue::from_json(&j).unwrap(), v);
}
