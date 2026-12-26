//! [audioout] Output device pick and the controller layout (master on one pair, phones on
//! another). Offline only: a Core rendered by hand and fake device lists. Nothing opens a device.
mod common;

use common::*;
use perform_engine::output::{find_device, interleave_quad, pick_poll, plan_layout, write_frame};
use perform_engine::{known_controller, Command, DeviceEntry, OutputLayout, OutputPick};

fn dev(uid: &str, name: &str, ch: u16, def: bool) -> DeviceEntry {
    DeviceEntry { uid: uid.into(), name: name.into(), channels: ch, is_default: def }
}

fn flx10() -> OutputLayout {
    let (master, phones) = known_controller("DDJ-FLX10").unwrap();
    OutputLayout::Split { master, phones }
}

fn ch(v: &[f32], stride: usize, c: usize) -> Vec<f32> {
    v.chunks_exact(stride).map(|f| f[c]).collect()
}

#[test]
fn split_render_puts_master_and_cue_on_their_own_buses() {
    let (mut core, mut h) = core();
    unity_mixer(&mut h);
    // Deck A (440 Hz) on air, not cued. Deck B (1 kHz) cued with its fader down: phones only.
    load(&mut h, 0, sine(440.0, 3.0, 0.4), None);
    load(&mut h, 1, sine(1000.0, 3.0, 0.4), None);
    for c in [
        Command::CueMix { value: 0.0 }, // phones = cue only
        Command::Volume { deck: 0, value: 1.0 },
        Command::Volume { deck: 1, value: 0.0 },
        Command::Pfl { deck: 1, on: true },
        Command::Play { deck: 0 },
        Command::Play { deck: 1 },
    ] {
        h.command(c).unwrap();
    }
    let frames = secs(1.0);
    let (mut phones, mut master) = (vec![0f32; 2 * frames], vec![0f32; 2 * frames]);
    for (p, m) in phones.chunks_mut(512).zip(master.chunks_mut(512)) {
        core.render_split(p, m);
    }
    let (m, p) = (left(&master)[4800..].to_vec(), left(&phones)[4800..].to_vec());
    assert!(rms(&m) > 0.1 && rms(&p) > 0.1, "both buses carry sound: {} {}", rms(&m), rms(&p));
    let fm = dominant_freq(&m, 300.0, 1200.0, 2.0);
    let fp = dominant_freq(&p, 300.0, 1200.0, 2.0);
    assert!((fm - 440.0).abs() < 5.0, "master is deck A: {fm} Hz");
    assert!((fp - 1000.0).abs() < 5.0, "phones are the cued deck B: {fp} Hz");

    // Onto a 4-channel controller (FLX10 layout): master on 1–2, phones on 3–4.
    let plan = plan_layout(flx10(), 4);
    assert_eq!(plan, (Some(0), Some(2)));
    let n = 2048;
    let mut quad = vec![0f32; 4 * n];
    interleave_quad(&mut quad, &phones[..2 * n], &master[..2 * n]);
    let mut dev = vec![9f32; 4 * n];
    for (f, o) in dev.chunks_exact_mut(4).enumerate() {
        write_frame(o, plan, [quad[4 * f], quad[4 * f + 1]], [quad[4 * f + 2], quad[4 * f + 3]]);
    }
    assert_eq!(ch(&dev, 4, 0), left(&master[..2 * n]));
    assert_eq!(ch(&dev, 4, 2), left(&phones[..2 * n]));
}

#[test]
fn layout_plan_drops_pairs_that_dont_fit() {
    let split = |m, p| OutputLayout::Split { master: m, phones: p };
    assert_eq!(plan_layout(OutputLayout::Stereo, 2), (None, Some(0)));
    assert_eq!(plan_layout(OutputLayout::Stereo, 8), (None, Some(0)));
    assert_eq!(plan_layout(split(0, 2), 6), (Some(0), Some(2)));
    assert_eq!(plan_layout(split(2, 4), 6), (Some(2), Some(4)));
    // Phones pair 5–6 on a 4-channel device: dropped, master stays.
    assert_eq!(plan_layout(split(0, 4), 4), (Some(0), None));
    // Master off the end, phones fit.
    assert_eq!(plan_layout(split(6, 0), 4), (None, Some(0)));
    // A stereo device with a controller layout: the headphone mix on 1–2, never silence.
    assert_eq!(plan_layout(split(0, 2), 2), (None, Some(0)));
    // The same pair twice: master wins.
    assert_eq!(plan_layout(split(0, 0), 4), (Some(0), None));

    // Out-of-range pairs never write past the frame; unused channels are zero.
    let mut o = [7f32; 6];
    write_frame(&mut o, plan_layout(split(2, 4), 6), [0.5, 0.6], [0.1, 0.2]);
    assert_eq!(o, [0.0, 0.0, 0.1, 0.2, 0.5, 0.6]);
    let mut o = [7f32; 4];
    write_frame(&mut o, plan_layout(split(0, 4), 4), [0.5, 0.6], [0.1, 0.2]);
    assert_eq!(o, [0.1, 0.2, 0.0, 0.0]);
    let mut mono = [7f32; 1];
    write_frame(&mut mono, (None, Some(0)), [0.5, 0.7], [0.1, 0.2]);
    assert!((mono[0] - 0.6).abs() < 1e-6);
}

#[test]
fn known_controllers_are_recognized_by_name() {
    assert_eq!(known_controller("DDJ-FLX10"), Some((0, 2)));
    assert_eq!(known_controller("Pioneer ddj-flx10 Audio"), Some((0, 2)));
    assert_eq!(known_controller("DDJ-FLX4"), None);
    assert_eq!(known_controller("MacBook Pro Speakers"), None);
}

#[test]
fn pick_finds_by_uid_then_name_and_falls_back_and_returns() {
    let mac = dev("BuiltInSpeakerDevice", "MacBook Pro Speakers", 2, true);
    let ctl = dev("AppleUSBAudioEngine:Pioneer:DDJ-FLX10:1234:1", "DDJ-FLX10", 4, false);
    let both = vec![mac.clone(), ctl.clone()];
    let only_mac = vec![mac.clone()];

    let by_uid = OutputPick { device: Some(ctl.uid.clone()), layout: flx10() };
    let by_name = OutputPick { device: Some("ddj-flx10".into()), layout: flx10() };
    let system = OutputPick::default();
    assert_eq!(find_device(&by_uid, &both), Some(&ctl));
    assert_eq!(find_device(&by_name, &both), Some(&ctl));
    assert_eq!(find_device(&system, &both), None, "no pick = the system default");
    assert_eq!(find_device(&by_uid, &only_mac), None);

    // Live on the controller, it vanishes → reopen (onto the default, as a fallback).
    let r = pick_poll(&by_uid, &only_mac, Some(&ctl.uid), false);
    assert!(r.as_deref().is_some_and(|s| s.contains("disconnected")), "{r:?}");
    // [sw-bugs] An empty list is a failed enumeration, not an unplug: the live stream plays on.
    assert_eq!(pick_poll(&by_uid, &[], Some(&ctl.uid), false), None);
    // On the fallback and still missing → stay put.
    assert_eq!(pick_poll(&by_uid, &only_mac, Some(&mac.uid), true), None);
    // On the fallback, it's back → reopen onto it.
    let r = pick_poll(&by_uid, &both, Some(&mac.uid), true);
    assert!(r.as_deref().is_some_and(|s| s.contains("back")), "{r:?}");
    // Live on it and present → nothing.
    assert_eq!(pick_poll(&by_uid, &both, Some(&ctl.uid), false), None);
    // Following the system default → the pick poll never reopens.
    assert_eq!(pick_poll(&system, &only_mac, Some(&mac.uid), false), None);
}

/// The system default is DJ gear Summit doesn't know: the room must not get the headphone mix.
#[test]
fn dj_gear_as_the_system_default_keeps_the_headphones_apart() {
    use perform_engine::output::default_layout;
    let split = OutputLayout::Split { master: 0, phones: 2 };
    assert_eq!(default_layout("DDJ-FLX4", 4), split);
    assert_eq!(default_layout("DDJ-FLX10", 4), split);
    assert_eq!(default_layout("DDJ-200", 2), OutputLayout::Stereo);
    assert_eq!(default_layout("MacBook Pro Speakers", 2), OutputLayout::Stereo);
    assert_eq!(default_layout("BlackHole 16ch", 16), OutputLayout::Stereo);
}
