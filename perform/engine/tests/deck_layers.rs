//! P7: DECK 1/3 or 2/4 pressed, or the pads put in another mode, while a button is held. The release reaches what the press
//! reached, whichever message it comes as, and a release that never comes ends with the next press of the same button.
use perform_engine::controller::rekordbox::import_csv;
use perform_engine::controller::Runner;
use perform_engine::state::Snapshot;
use perform_engine::xdjaz_map::AzMapper;
use perform_engine::Command::{self, *};

const CSV: &str = "@file,1,LAYERS
#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment
Cue,Cue,Button,900C,0,1,2,3,900C,0,1,2,3,Fast,
JumpToTrackStart,Cue+Shift,Button,9048,0,1,2,3,,,,,,Fast,
SlipReverse,SlipReverse,Button,9015,0,1,2,3,,,,,,Fast,
JogTouch,JogTouch,JogTouch,9036,0,1,2,3,,,,,,RO,
Shift,Shift,Button,903F,0,1,2,3,,,,,,RO,
PAD1_PadMode1,PAD1_PadMode1,Pad,9000,7,9,11,13,,,,,,Fast,
PAD1_PadMode2,PAD1_PadMode2,Pad,9010,7,9,11,13,,,,,,Fast,
PadMode1,PadMode1,Button,901B,0,1,2,3,,,,,,Fast,
PadMode2,PadMode2,Button,901E,0,1,2,3,,,,,,Fast,
";

fn runner() -> Runner {
    let mut r = Runner::with_map(import_csv(CSV, "LAYERS.midi.csv").map);
    r.live = true;
    r
}
fn snap() -> Snapshot {
    let mut s = Snapshot::default();
    s.decks.iter_mut().for_each(|d| d.loaded = true);
    s
}

#[test]
fn a_release_on_the_other_layer_reaches_the_deck_that_was_pressed() {
    let s = snap();
    for d in 0..4u8 {
        let o = d ^ 2;
        // CUE and the platter: down on one deck, up on the one that shares its place.
        let mut r = runner();
        for (note, down, up) in [(0x0C, Cue { deck: d, down: true }, Cue { deck: d, down: false }), (0x36, JogTouch { deck: d, down: true }, JogTouch { deck: d, down: false })] {
            assert_eq!(r.feed(&[0x90 | d, note, 127], &s), [down]);
            r.feed(&[0x90 | o, 0x72, 127], &s);
            assert_eq!(r.feed(&[0x90 | o, note, 0], &s), [up], "deck {d}");
        }
        assert!(r.let_go().is_empty(), "nothing is held any more");
        // CUE with SHIFT pressed as well meanwhile.
        r.feed(&[0x90 | d, 0x0C, 127, 0x90 | o, 0x3F, 127], &s);
        assert_eq!(r.feed(&[0x90 | o, 0x48, 0], &s), [Cue { deck: d, down: false }]);
        r.feed(&[0x90 | o, 0x3F, 0], &s);
        assert!(r.let_go().is_empty() && !r.shift);
    }
}

#[test]
fn a_release_on_its_own_channel_is_as_ever_and_the_decks_beside_are_not_touched() {
    let (s, mut r) = (snap(), runner());
    r.feed(&[0x90, 0x0C, 127, 0x91, 0x0C, 127], &s);
    assert_eq!(r.feed(&[0x91, 0x0C, 0], &s), [Cue { deck: 1, down: false }]);
    assert_eq!(r.feed(&[0x90, 0x0C, 0], &s), [Cue { deck: 0, down: false }]);
    // Up for nothing: only that deck's own (harmless) release.
    assert_eq!(r.feed(&[0x92, 0x0C, 0], &s), [Cue { deck: 2, down: false }]);
}

#[test]
fn a_release_that_never_comes_ends_with_the_next_press() {
    let (s, mut r) = (snap(), runner());
    r.feed(&[0x90, 0x0C, 127], &s);
    assert_eq!(r.feed(&[0x92, 0x0C, 127], &s), [Cue { deck: 0, down: false }, Cue { deck: 2, down: true }]);
    assert_eq!(r.feed(&[0x92, 0x0C, 0], &s), [Cue { deck: 2, down: false }]);
    assert!(r.let_go().is_empty());
}

fn fx(c: &[Command]) -> Option<(u8, bool)> {
    c.iter().rev().find_map(|c| match c { FxPad { deck, down, .. } => Some((*deck, *down)), _ => None })
}

#[test]
fn pads_let_go_through_a_deck_switch_and_a_mode_change() {
    let s = snap();
    let mut r = runner();
    assert_eq!(fx(&r.feed(&[0x97, 0x10, 127], &s)), Some((0, true)));
    assert_eq!(fx(&r.feed(&[0x9B, 0x10, 0], &s)), Some((0, false)), "up on deck 3");
    // And the pads in another mode by then as well.
    r.feed(&[0x97, 0x10, 127], &s);
    r.feed(&[0x92, 0x1B, 127, 0x92, 0x1B, 0], &s);
    assert_eq!(fx(&r.feed(&[0x9B, 0x00, 0], &s)), Some((0, false)), "up on deck 3, in HOT CUE");
    r.feed(&[0x99, 0x10, 127], &s);
    r.feed(&[0x91, 0x1B, 127, 0x91, 0x1B, 0], &s);
    assert_eq!(fx(&r.feed(&[0x99, 0x00, 0], &s)), Some((1, false)), "up in HOT CUE");
    assert!(r.let_go().is_empty());
}

#[test]
fn the_xdj_az_too() {
    let s = snap();
    let mut m = AzMapper::default();
    m.vinyl = [true; 4];
    for d in 0..4u8 {
        let o = d ^ 2;
        for (note, down, up) in [(0x01, Cue { deck: d, down: true }, Cue { deck: d, down: false }), (0x20, JogTouch { deck: d, down: true }, JogTouch { deck: d, down: false })] {
            assert_eq!(m.feed(&[0x90 | d, note, 127], &s), [down]);
            assert_eq!(m.feed(&[0x90 | o, note, 0], &s), [up], "deck {d}");
            // The release never came: the next press ends it.
            m.feed(&[0x90 | d, note, 127], &s);
            assert_eq!(m.feed(&[0x90 | o, note, 127], &s)[0], up);
            m.feed(&[0x90 | o, note, 0], &s);
        }
        m.feed(&[0x90 | d, 0x3F, 127, 0x90 | o, 0x3F, 0], &s);
        assert_eq!(m.shift, [false; 4], "SHIFT");
        // PAD FX, pad 1.
        assert_eq!(fx(&m.feed(&[0x95 + d, 0x04, 127], &s)), Some((d, true)));
        assert_eq!(fx(&m.feed(&[0x95 + o, 0x00, 0], &s)), Some((d, false)));
        assert!(m.let_go().is_empty());
    }
}
