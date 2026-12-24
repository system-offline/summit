//! [sampler] The SAMPLER pads of the three units: bytes in, commands and lights out. Simulated only.
use perform_engine::controller::rekordbox::{import_file, DEFAULT_DIR};
use perform_engine::controller::Runner;
use perform_engine::state::Snapshot;
use perform_engine::xdjaz_map::AzMapper;
use perform_engine::Command;

fn snap(bank: u8) -> Snapshot {
    let mut s = Snapshot::default();
    for d in s.decks.iter_mut() {
        d.hotcues = [f64::NAN; 8];
        d.loop_start = f64::NAN;
        d.loop_end = f64::NAN;
        d.pitch_range = 8.0;
    }
    s.sampler.bank = bank;
    s.sampler.volume = 1.0;
    s
}
/// The unit's map from the rekordbox on this Mac (read only); None where there is none.
fn unit(name: &str) -> Option<Runner> {
    let r = import_file(&std::path::Path::new(DEFAULT_DIR).join(format!("{name}.midi.csv"))).ok()?;
    r.map.validate().unwrap();
    Some(Runner::with_map(r.map))
}

#[test]
fn ddj_pads_play_and_stop_slots() {
    for (name, decks) in [("DDJ-FLX10", 4u8), ("DDJ-FLX4", 2)] {
        let Some(mut r) = unit(name) else { continue };
        for bank in [0u8, 2] {
            let s = snap(bank);
            for deck in 0..decks {
                for pad in 0..8u8 {
                    let slot = bank * 16 + (deck % 2) * 8 + pad;
                    let ch = 0x97 + 2 * deck;
                    assert_eq!(r.feed(&[ch, 0x30 + pad, 0x7F], &s), vec![Command::SamplerPad { slot, down: true, deck }], "{name} deck {deck} pad {pad}");
                    assert_eq!(r.feed(&[ch, 0x30 + pad, 0], &s), vec![Command::SamplerPad { slot, down: false, deck }]);
                    assert_eq!(r.feed(&[ch + 1, 0x30 + pad, 0x7F], &s), vec![Command::SamplerStop { slot }], "SHIFT stops");
                    assert_eq!(r.feed(&[ch + 1, 0x30 + pad, 0], &s), vec![]);
                }
            }
        }
        let mut s = snap(0);
        s.sampler.loaded = 1 << 2 | 1 << 9;
        let mut lit: Vec<_> = r.leds(&s).into_iter().filter(|l| matches!(l.0, 0x97 | 0x99) && l.1 & 0xF0 == 0x30 && l.1 < 0x38 && l.2 > 0).map(|l| (l.0, l.1)).collect();
        lit.sort();
        assert_eq!(lit, vec![(0x97, 0x32), (0x99, 0x31)], "{name}: pads with a sound are lit");
        s.sampler.playing = 1 << 2;
        s.time = 0.3;
        assert!(r.leds(&s).contains(&(0x97, 0x32, 0)), "blinks while it plays");
    }
}

#[test]
fn flx10_bank_level_and_cue() {
    let Some(mut r) = unit("DDJ-FLX10") else { return };
    assert_eq!(r.feed(&[0x90, 0x2F, 0x7F], &snap(3)), vec![Command::SamplerBank { bank: 0 }]);
    assert_eq!(r.feed(&[0x91, 0x27, 0x7F], &snap(0)), vec![Command::SamplerBank { bank: 3 }]);
    assert_eq!(r.feed(&[0x96, 0x69, 0x7F], &snap(0)), vec![Command::SamplerCue { on: true }]);
    match r.feed(&[0xB6, 0x03, 0x40, 0xB6, 0x23, 0x00], &snap(0))[..] {
        [Command::SamplerVolume { value }] => assert!((value - 0.5).abs() < 0.01),
        ref c => panic!("{c:?}"),
    }
}

#[test]
fn xdj_az_pads() {
    let mut m = AzMapper::new();
    let s = snap(1);
    m.feed(&[0x92, 0x29, 0x7F, 0x92, 0x29, 0], &s); // SAMPLER on deck 3
    for pad in 0..8u8 {
        let (ch, n) = (if pad < 4 { 0x97 } else { 0x9B }, (pad % 4) * 0x13 + 0x11);
        assert_eq!(m.feed(&[ch, n, 0x7F], &s), vec![Command::SamplerPad { slot: 16 + pad, down: true, deck: 2 }]);
        assert_eq!(m.feed(&[ch, n, 0], &s), vec![Command::SamplerPad { slot: 16 + pad, down: false, deck: 2 }]);
        assert_eq!(m.feed(&[ch, n + 1, 0x7F, ch, n + 1, 0], &s), vec![Command::SamplerStop { slot: 16 + pad }]);
    }
    let mut s = snap(1);
    s.sampler.loaded = 1 << 21; // bank 2, slot 6 = deck 3's pad 6
    let leds = m.leds(&s, false);
    assert!(leds.contains(&(0x9B, 0x13 + 0x11, 0x7F)) && leds.contains(&(0x97, 0x11, 0)));
}

/// The bank changes while a pad is held: letting go releases the slot it started.
#[test]
fn a_held_pad_keeps_its_slot() {
    let mut m = AzMapper::new();
    m.feed(&[0x95, 0x11, 0x7F], &snap(0));
    assert_eq!(m.feed(&[0x95, 0x11, 0], &snap(1)), vec![Command::SamplerPad { slot: 0, down: false, deck: 0 }]);
    let Some(mut r) = unit("DDJ-FLX4") else { return };
    r.feed(&[0x97, 0x30, 0x7F], &snap(0));
    assert_eq!(r.feed(&[0x97, 0x30, 0], &snap(1)), vec![Command::SamplerPad { slot: 0, down: false, deck: 0 }]);
}

/// Unplugged with a finger on a pad: a Hold sound stops.
#[test]
fn an_unplugged_az_lets_its_pads_go() {
    let mut m = AzMapper::new();
    m.feed(&[0x95, 0x11, 0x7F, 0x97, 0x12 + 0x12, 0x7F], &snap(1));
    assert_eq!(m.let_go()[0], Command::SamplerPad { slot: 16, down: false, deck: 0 });
    assert_eq!(m.let_go(), vec![]);
}

/// Unplugged in the middle of a build held on a pad: the track comes back.
#[test]
fn an_unplugged_az_lets_its_build_go() {
    let mut m = AzMapper::new();
    let s = snap(0);
    let on = |c: &[Command]| c.iter().any(|c| matches!(c, Command::BuildHold { .. }));
    // SHIFT + pad 1 in PAD FX mode, found by trying the modes' buttons.
    let hit = (0u8..0x7F).find(|&b| {
        m.reset_connection();
        m.feed(&[0x90, b, 0x7F, 0x90, b, 0], &s);
        [0x95u8, 0x96].iter().any(|&ch| (0..0x7F).any(|n| on(&m.feed(&[ch, n, 0x7F], &s))))
    });
    assert!(hit.is_some(), "no pad builds");
    assert!(m.let_go().iter().any(|c| matches!(c, Command::BuildRelease { .. })));
    assert_eq!(m.let_go(), vec![]);
}

/// SHIFT pressed while a button with another job on SHIFT is held: letting go still lets go.
#[test]
fn shift_in_the_middle_of_a_hold() {
    let map = serde_json::from_value(serde_json::json!({
        "id": "t", "name": "t", "ports": ["t"], "inputs": [
            {"midi": "9001", "action": "shift"},
            {"midi": "9002", "action": "deck.cue", "deck": 0, "layer": "normal"},
            {"midi": "9002", "action": "deck.play", "deck": 0, "layer": "shift"},
        ]
    }));
    let s = snap(0);
    let up = Command::Cue { deck: 0, down: false };
    let mut r = Runner::with_map(map.unwrap());
    assert_eq!(r.feed(&[0x90, 2, 127], &s), vec![Command::Cue { deck: 0, down: true }]);
    r.feed(&[0x90, 1, 127], &s);
    assert_eq!(r.feed(&[0x90, 2, 0], &s), vec![up]);
    // Unplugged with SHIFT pressed before the button's release.
    r.feed(&[0x90, 1, 0, 0x90, 2, 127, 0x90, 1, 127], &s);
    assert_eq!(r.let_go(), vec![up]);
}
