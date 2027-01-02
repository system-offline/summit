//! The XDJ-AZ path end to end against a virtual unit (perform_xdjaz::sim): session, display,
//! mapping, LEDs and the deck-state timing the unit scrolls its waveforms from.
#![cfg(all(feature = "xdjaz", not(target_os = "android")))]

use std::time::{Duration, Instant};

use perform_engine::controller_sim::{LedState, MidiPort, Script, VirtualAzPort};
use perform_engine::perform_xdjaz::protocol::DataId;
use perform_engine::perform_xdjaz::sim::{interval_stats, position_error};
use perform_engine::{Engine, OutputConfig, Track, TrackInfo};

const SR: u32 = 44_100;

/// One virtual unit at a time: a second engine rendering in parallel skews the timing check.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn clicks(bpm: f64, secs: f64) -> Vec<f32> {
    let n = (secs * SR as f64) as usize;
    let mut v = vec![0f32; 2 * n];
    let beat = 60.0 / bpm;
    let mut t = 0.0;
    while t < secs {
        let i = (t * SR as f64) as usize;
        for k in 0..200.min(n - i) {
            let s = (1.0 - k as f32 / 200.0) * 0.5;
            v[2 * (i + k)] = s;
            v[2 * (i + k) + 1] = s;
        }
        t += beat;
    }
    v
}

fn engine() -> (Engine, VirtualAzPort) {
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    for (d, bpm) in [(0u8, 128.0), (1, 124.0)] {
        e.load_track(d, Track::from_samples(clicks(bpm, 90.0), SR, Some(bpm)), &format!("t{d}")).unwrap();
        e.set_track_info(d, TrackInfo { title: format!("Track {}", d + 1), artist: "Artist".into(), key: 9 + 12, ..Default::default() })
            .unwrap();
    }
    let az = VirtualAzPort::attach(&e).unwrap();
    assert!(az.wait_live(&e, Duration::from_secs(2)), "virtual session");
    (e, az)
}

fn wait(e: &Engine, what: &str, f: impl Fn(&perform_engine::State) -> bool) {
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end {
        if f(&e.state()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn virtual_az_session_mapping_display_and_timing() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (e, mut az) = engine();
    // Display: both decks fully loaded on the unit.
    std::thread::sleep(Duration::from_millis(300));
    {
        let l = az.sim.lock();
        l.items().expect("fragments well formed");
        assert_eq!(l.text(1, DataId::Title).as_deref(), Some("Track 1"));
        assert_eq!(l.text(2, DataId::Title).as_deref(), Some("Track 2"));
        assert_eq!(l.text(1, DataId::KeyText).as_deref(), Some("8A"));
        assert!(l.missing_deck_items(1, false).is_empty(), "{:?}", l.missing_deck_items(1, false));
        assert_eq!(l.deck_bpm(2), Some(124.0));
    }

    // PLAY deck 1, BEAT SYNC deck 2 (a tap: press + release together), PLAY deck 2.
    Script::new()
        .at(0.0, &[0x90, 0x00, 0x7F])
        .at(0.0, &[0x90, 0x00, 0x00])
        .at(0.1, &[0x91, 0x1F, 0x7F])
        .at(0.1, &[0x91, 0x1F, 0x00])
        .at(0.2, &[0x91, 0x00, 0x7F])
        .at(0.2, &[0x91, 0x00, 0x00])
        .play(&mut az, true, |_| {});
    wait(&e, "deck 1 playing, deck 2 synced", |s| s.decks[0].playing && s.decks[1].playing && s.decks[1].synced);
    let s = e.state();
    assert_eq!(s.master, Some(0));
    let eff = s.decks[1].bpm.unwrap() * (1.0 + s.decks[1].pitch * s.decks[1].pitch_range / 100.0);
    assert!((eff - 128.0).abs() < 0.05, "deck 2 at the master tempo: bpm {:?} pitch {} eff {eff}", s.decks[1].bpm, s.decks[1].pitch);

    // Deck-state timing while playing: rekordbox's 8 ms, steady, and positions advancing with
    // wall time (what makes the unit's waveform scroll smoothly).
    let since = Instant::now();
    std::thread::sleep(Duration::from_secs(2));
    {
        let l = az.sim.lock();
        let (n, mean, p99, max) = interval_stats(&l.control_times(Some(since)), 8.0);
        eprintln!("0x21: {n} intervals, mean {mean:.2} ms, p99 dev {p99:.2} ms, max {max:.2} ms");
        assert!(n > 200, "{n}");
        assert!((mean - 8.0).abs() < 0.5, "mean {mean}");
        assert!(p99 < 4.0, "p99 jitter {p99}");
        let t1 = l.deck_times(1, since);
        let (pe99, pemax) = position_error(&t1, 1.0);
        eprintln!("deck 1 shown time vs wall: p99 {pe99:.2} ms, max {pemax:.2} ms");
        assert!(t1.windows(2).all(|w| w[1].1 >= w[0].1), "monotonic");
        assert!(pe99 < 4.0, "position p99 error {pe99}");
        // No heavy data resent while playing (waveforms, artwork): only 0x21.
        let other = l.hid_out.iter().filter(|(t, r)| *t >= since && r[1] != DataId::Control as u8).count();
        assert_eq!(other, 0, "display data resent while playing");
        let (_, kmean, _, _) = interval_stats(&l.keepalives(), 200.0);
        assert!((kmean - 200.0).abs() < 15.0, "keep-alive {kmean}");
    }

    // LEDs follow the engine.
    std::thread::sleep(Duration::from_millis(100));
    let mut leds = LedState::default();
    leds.apply(&az.take_output());
    assert!(leds.lit(0x90, 0x00), "deck 1 PLAY lit");
    assert!(leds.lit(0x91, 0x1F), "deck 2 SYNC lit");
    assert!(leds.lit(0x90, 0x1E), "deck 1 MASTER lit");
    assert!(!leds.lit(0x91, 0x1E), "deck 2 MASTER off");

    // MASTER on deck 2, loop in/out on deck 1, then the captured batches replayed fast:
    // nothing panics and the controller log explains every message.
    Script::new()
        .at(0.0, &[0x91, 0x1E, 0x7F])
        .at(0.0, &[0x91, 0x1E, 0x00])
        .at(0.0, &[0x90, 0x06, 0x7F])
        .at(0.0, &[0x90, 0x06, 0x00])
        .at(0.5, &[0x90, 0x07, 0x7F])
        .at(0.5, &[0x90, 0x07, 0x00])
        .play(&mut az, true, |_| {});
    wait(&e, "master on deck 2 and a loop on deck 1", |s| s.master == Some(1) && s.decks[0].loop_.is_some());

    for f in ["xdjaz_batch1.txt", "xdjaz_batch2.txt", "xdjaz_batch3.txt"] {
        let text = std::fs::read_to_string(format!("{}/tests/fixtures/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let script = Script::from_capture(&text, 0.0, f64::MAX);
        assert!(script.steps.len() > 50, "{f}");
        for chunk in script.steps.chunks(64) {
            for st in chunk {
                az.send(&st.bytes);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    std::thread::sleep(Duration::from_millis(100));
    let st = e.xdjaz_state();
    assert!(st.live);
    assert!(!st.recent.is_empty());
    assert!(st.recent.iter().all(|r| r.command.is_some() || r.note.is_some() || r.bytes.ends_with("00")), "{:?}",
        st.recent.iter().find(|r| r.command.is_none() && r.note.is_none() && !r.bytes.ends_with("00")));
}

#[test]
fn virtual_az_unplug_and_replug() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (e, az) = engine();
    az.sim.set_unplugged(true);
    let end = Instant::now() + Duration::from_secs(6);
    while e.xdjaz_state().live && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!e.xdjaz_state().live, "session dropped after unplug");
    let n = az.sim.lock().hid_out.len();
    az.sim.set_unplugged(false);
    assert!(az.wait_live(&e, Duration::from_secs(6)), "reconnected");
    std::thread::sleep(Duration::from_millis(300));
    let l = az.sim.lock();
    assert!(l.hid_out.len() > n + 20, "decks resent");
    assert_eq!(l.text(1, DataId::Title).as_deref(), Some("Track 1"));
}

#[test]
fn virtual_az_slip_memory_needle_double_and_decks_3_4() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (e, mut az) = engine();
    // Decks 3/4: loaded through the engine, driven from channels 2/3, shown on the unit.
    e.load_track(2, Track::from_samples(clicks(126.0, 60.0), SR, Some(126.0)), "t2").unwrap();
    e.set_track_info(2, TrackInfo { title: "Track 3".into(), ..Default::default() }).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(az.sim.lock().text(3, DataId::Title).as_deref(), Some("Track 3"));
    Script::new().at(0.0, &[0x92, 0x00, 0x7F]).at(0.0, &[0x92, 0x00, 0x00]).play(&mut az, true, |_| {});
    wait(&e, "deck 3 playing", |s| s.decks[2].playing);

    // Needle search: refused on playing deck 3 (needle lock), works on paused deck 1.
    let p3 = e.state().decks[2].position;
    Script::new().at(0.0, &[0xB2, 0x1C, 0x7F]).at(0.0, &[0xB2, 0x3C, 0x7F]).play(&mut az, true, |_| {});
    std::thread::sleep(Duration::from_millis(100));
    assert!(e.state().decks[2].position < p3 + 1.0, "needle lock while playing");
    assert!(e.xdjaz_state().recent.iter().any(|r| r.note.as_deref() == Some("needle search: pause first (needle lock)")));
    Script::new().at(0.0, &[0xB0, 0x1C, 0x40]).at(0.0, &[0xB0, 0x3C, 0x00]).play(&mut az, true, |_| {});
    wait(&e, "needle search to the middle", |s| (s.decks[0].position - 45.0).abs() < 0.5);
    Script::new().at(0.0, &[0x92, 0x00, 0x7F]).play(&mut az, true, |_| {}); // pause deck 3
    wait(&e, "deck 3 paused", |s| !s.decks[2].playing);

    // Memory cues: MEMORY at two cue points, CALL ◄ goes back to the first.
    for (t, _) in [(10.0, 0), (20.0, 1)] {
        e.command(perform_engine::Command::Seek { deck: 0, seconds: t }).unwrap();
        Script::new()
            .at(0.0, &[0x90, 0x01, 0x7F])
            .at(0.0, &[0x90, 0x01, 0x00])
            .at(0.05, &[0x90, 0x0A, 0x7F])
            .at(0.05, &[0x90, 0x0A, 0x00])
            .play(&mut az, true, |_| {});
        std::thread::sleep(Duration::from_millis(80));
    }
    wait(&e, "two memory cues", |s| s.decks[0].memory_cues.len() == 2);
    Script::new().at(0.0, &[0x90, 0x0C, 0x7F]).play(&mut az, true, |_| {});
    wait(&e, "call ◄ to 10 s", |s| (s.decks[0].cue_point - 10.0).abs() < 0.01);

    // Slip: SLIP button, LED follows.
    Script::new().at(0.0, &[0x90, 0x2C, 0x7F]).play(&mut az, true, |_| {});
    wait(&e, "slip on", |s| s.decks[0].slip);
    std::thread::sleep(Duration::from_millis(60));
    let mut leds = LedState::default();
    leds.apply(&az.take_output());
    assert!(leds.lit(0x90, 0x2C), "SLIP lit");

    // Instant double: hold BEAT SYNC on deck 2 (paused) while deck 1 plays → deck 2 = deck 1.
    Script::new().at(0.0, &[0x90, 0x00, 0x7F]).at(0.3, &[0x91, 0x47, 0x7F]).play(&mut az, true, |_| {});
    wait(&e, "deck 2 doubled", |s| s.decks[1].playing && s.decks[1].path.as_deref() == Some("t0"));
    let s = e.state();
    assert!((s.decks[0].position - s.decks[1].position).abs() < 0.02, "{} vs {}", s.decks[0].position, s.decks[1].position);
    let ev = e.take_controller_events();
    assert!(ev.contains(&perform_engine::CtlEvent::InstantDouble { deck: 1, from: 0 }), "{ev:?}");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(az.sim.lock().text(2, DataId::Title).as_deref(), Some("Track 1"), "deck 2 screen shows the double");
}

#[test]
fn virtual_az_sends_dump_sysex_and_browser_display() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (e, az) = engine();
    {
        let l = az.sim.lock();
        let sent_dump = l.midi_out.iter().any(|(_, b)| b.as_slice() == perform_engine::perform_xdjaz::protocol::DUMP_SYSEX);
        assert!(sent_dump, "DUMP_SYSEX should be sent when session starts");
    }
    let jpeg = vec![0xFF, 0xD8, 0x01, 0x02, 0x03];
    e.set_xdjaz_browser(perform_engine::xdjaz_map::AzBrowser {
        title: "Warmup".into(),
        rows: vec![
            perform_engine::xdjaz_map::AzBrowserRow {
                text: "First Track".into(),
                bpm: Some(128.0),
                key: 9 + 12,
                selected: true,
                folder: false,
            },
            perform_engine::xdjaz_map::AzBrowserRow {
                text: "Crate".into(),
                bpm: None,
                key: -1,
                selected: false,
                folder: true,
            },
        ],
        detail: Some(perform_engine::xdjaz_map::AzBrowserDetail {
            title: "First Track".into(),
            artist: "DJ Test".into(),
            album: "EP".into(),
            genre: "House".into(),
            duration_s: 245,
            bpm: Some(128.0),
            key_text: "8A".into(),
            rating: 5,
            color_id: 1,
        }),
        art_jpeg: jpeg.clone(),
    });
    std::thread::sleep(Duration::from_millis(250));
    let l = az.sim.lock();
    let browse = l.browse_payload().expect("0x2a Browse payload received");
    assert_eq!(browse[0], 0x00); // title row
    let detail = l.detailed_browse_payload().expect("0x3a DetailedBrowse payload received");
    assert_eq!(detail[0], 0x00); // field 0 title
    let art = l.album_art_payload().expect("0x2b AlbumArt payload received");
    assert_eq!(&art[..2], &(jpeg.len() as u16).to_le_bytes());
    assert_eq!(&art[2..2 + jpeg.len()], jpeg.as_slice());
}

#[test]
fn external_mixer_stems_are_strictly_isolated() {
    use perform_engine::Command;
    let n = SR as usize / 2; // 0.5 s
    let sine = |freq: f32| -> Vec<f32> {
        let mut v = vec![0f32; 2 * n];
        for i in 0..n {
            let s = (2.0 * std::f32::consts::PI * freq * i as f32 / SR as f32).sin() * 0.5;
            v[2 * i] = s;
            v[2 * i + 1] = s;
        }
        v
    };
    let (mut core, mut h) = perform_engine::core::Core::new(SR);
    core.set_bypass_fx(true);
    let t0 = std::sync::Arc::new(Track::from_samples(sine(220.0), SR, None));
    let t1 = std::sync::Arc::new(Track::from_samples(sine(880.0), SR, None));
    h.send(perform_engine::core::Msg::Load { deck: 0, track: t0, gen: 1 }).unwrap();
    h.send(perform_engine::core::Msg::Load { deck: 1, track: t1, gen: 2 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    let mut mix = vec![0f32; 2 * 512];
    let mut s0 = vec![0f32; 2 * 512];
    let mut s1 = vec![0f32; 2 * 512];
    for _ in 0..4 {
        let mut slices = [&mut s0[..], &mut s1[..]];
        core.render_with_stems(&mut mix, Some(&mut slices));
    }
    let peak = |b: &[f32]| b.iter().copied().map(f32::abs).fold(0.0f32, f32::max);
    assert!(peak(&s0) > 0.1, "deck 0 stem should carry deck 0 audio");
    assert_eq!(peak(&s1), 0.0, "deck 1 stem must stay silent when only deck 0 plays");

    // Now start deck 1 and confirm both stems have signal and differ cleanly.
    h.command(Command::Play { deck: 1 }).unwrap();
    for _ in 0..4 {
        let mut slices = [&mut s0[..], &mut s1[..]];
        core.render_with_stems(&mut mix, Some(&mut slices));
    }
    assert!(peak(&s0) > 0.1 && peak(&s1) > 0.1);
    let diff: f32 = s0.iter().zip(&s1).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(diff > 0.2, "deck 0 and deck 1 stems must stay distinct");
}

#[test]
fn virtual_az_tempo_range_flags_and_loops() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (e, mut az) = engine();
    std::thread::sleep(Duration::from_millis(200));

    // Initial deck 1 range is Summit's 8%, mapped to Pct6 (1).
    assert_eq!(az.sim.lock().deck_tempo_range(1), Some(1));
    assert_eq!(az.sim.lock().deck_play_status(1), Some(3), "loaded deck starts cued");

    // TEMPO RANGE (0x10) cycles 8% (1) -> 10% (2) -> 16% (3) -> WIDE (4) -> 6% (1).
    for want in [2u8, 3, 4, 1] {
        Script::new()
            .at(0.0, &[0x90, 0x10, 0x7F])
            .at(0.0, &[0x90, 0x10, 0x00])
            .play(&mut az, true, |_| {});
        let end = Instant::now() + Duration::from_secs(2);
        while az.sim.lock().deck_tempo_range(1) != Some(want) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(az.sim.lock().deck_tempo_range(1), Some(want), "0x21 tempo range after press");
    }

    // Tempo fader (+3.0% on ±6% range => ~0.5 => v14 = 12287 = 0x5F << 7 | 0x7F).
    Script::new()
        .at(0.0, &[0xB0, 0x00, 0x60])
        .at(0.0, &[0xB0, 0x20, 0x00])
        .play(&mut az, true, |_| {});
    let end = Instant::now() + Duration::from_secs(2);
    while az.sim.lock().deck_tempo_pct(1).unwrap_or(0.0).abs() < 2.0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    let pct = az.sim.lock().deck_tempo_pct(1).expect("tempo pct");
    assert!((pct - 3.0).abs() < 0.25, "expected ~+3.0%, got {pct}");

    // Flags: MASTER TEMPO (0x11), QUANTIZE (0x1A), SLIP (0x2C), MASTER (0x1E), SYNC (0x1F), PLAY (0x00).
    let mt_before = e.state().decks[0].keylock;
    let q_before = e.state().decks[0].quantize;
    Script::new()
        .at(0.0, &[0x90, 0x11, 0x7F])
        .at(0.0, &[0x90, 0x1A, 0x7F])
        .at(0.0, &[0x90, 0x2C, 0x7F])
        .at(0.0, &[0x90, 0x1E, 0x7F])
        .at(0.0, &[0x90, 0x1F, 0x7F])
        .at(0.0, &[0x90, 0x00, 0x7F])
        .play(&mut az, true, |_| {});
    wait(&e, "deck 1 flags and playing", |s| {
        s.decks[0].keylock != mt_before
            && s.decks[0].quantize != q_before
            && s.decks[0].slip
            && s.master == Some(0)
            && s.decks[0].synced
            && s.decks[0].playing
    });
    std::thread::sleep(Duration::from_millis(120));
    {
        let l = az.sim.lock();
        assert_eq!(l.deck_play_status(1), Some(1), "playing status in 0x21");
        assert_eq!(l.deck_master_tempo(1), Some(!mt_before), "master tempo in 0x21");
        assert_eq!(l.deck_flags(1), Some((true, 1, !q_before, false, true)), "flags in 0x21");
    }

    // Manual loop: LOOP IN sets mark & blinks 0x06, LOOP OUT activates loop in 0x21.
    let _ = az.take_output();
    Script::new()
        .at(0.0, &[0x90, 0x06, 0x7F])
        .at(0.0, &[0x90, 0x06, 0x00])
        .play(&mut az, true, |_| {});
    let mut saw_in_on = false;
    let mut saw_in_off = false;
    let blink_end = Instant::now() + Duration::from_millis(1200);
    let mut leds = LedState::default();
    while Instant::now() < blink_end && !(saw_in_on && saw_in_off) {
        leds.apply(&az.take_output());
        if leds.lit(0x90, 0x06) {
            saw_in_on = true;
        } else {
            saw_in_off = true;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(saw_in_on, "0x06 LED should light while loop in is marked");
    assert!(saw_in_off, "0x06 LED should blink while loop in is marked");

    // Complete loop with LOOP OUT after 0.6s.
    std::thread::sleep(Duration::from_millis(200));
    Script::new()
        .at(0.0, &[0x90, 0x07, 0x7F])
        .at(0.0, &[0x90, 0x07, 0x00])
        .play(&mut az, true, |_| {});
    wait(&e, "manual loop active", |s| s.decks[0].loop_.is_some());
    std::thread::sleep(Duration::from_millis(80));
    let (active, _code, in_ms, out_ms) = az.sim.lock().deck_loop(1).expect("0x21 loop state");
    assert!(active && out_ms > in_ms, "active={active} in={in_ms} out={out_ms}");

    // Exit manual loop, start 4-beat loop via 0x43, halve via 0x43 (1/2X) keeping 0x06 lit, double via 0x44 (2X), exit via 0x08.
    Script::new()
        .at(0.0, &[0x90, 0x08, 0x7F])
        .at(0.0, &[0x90, 0x08, 0x00])
        .play(&mut az, true, |_| {});
    wait(&e, "loop exited", |s| s.decks[0].loop_.is_none());

    Script::new()
        .at(0.0, &[0x90, 0x43, 0x7F])
        .at(0.0, &[0x90, 0x43, 0x00])
        .play(&mut az, true, |_| {});
    wait(&e, "4-beat loop active", |s| s.decks[0].loop_.is_some_and(|l| (l.beats - 4.0).abs() < 1e-6));
    std::thread::sleep(Duration::from_millis(80));
    leds.apply(&az.take_output());
    assert!(leds.lit(0x90, 0x06), "0x06 lit on 4-beat loop");
    assert_eq!(az.sim.lock().deck_loop(1).map(|l| (l.0, l.1)), Some((true, 0x0e)), "4-beat code 0x0e in 0x21");

    Script::new()
        .at(0.0, &[0x90, 0x43, 0x7F])
        .at(0.0, &[0x90, 0x43, 0x00])
        .play(&mut az, true, |_| {});
    wait(&e, "halved to 2-beat loop", |s| s.decks[0].loop_.is_some_and(|l| (l.beats - 2.0).abs() < 1e-6));
    std::thread::sleep(Duration::from_millis(80));
    leds.apply(&az.take_output());
    assert!(leds.lit(0x90, 0x06), "0x06 MUST stay lit after halving 4-beat loop");
    assert_eq!(az.sim.lock().deck_loop(1).map(|l| (l.0, l.1)), Some((true, 0x0d)), "2-beat code 0x0d in 0x21");

    Script::new()
        .at(0.0, &[0x90, 0x44, 0x7F])
        .at(0.0, &[0x90, 0x44, 0x00])
        .play(&mut az, true, |_| {});
    wait(&e, "doubled to 4-beat loop", |s| s.decks[0].loop_.is_some_and(|l| (l.beats - 4.0).abs() < 1e-6));
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(az.sim.lock().deck_loop(1).map(|l| (l.0, l.1)), Some((true, 0x0e)), "4-beat code 0x0e after 2X");

    Script::new()
        .at(0.0, &[0x90, 0x08, 0x7F])
        .at(0.0, &[0x90, 0x08, 0x00])
        .play(&mut az, true, |_| {});
    wait(&e, "loop exited via 0x08", |s| s.decks[0].loop_.is_none());
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(az.sim.lock().deck_loop(1).map(|l| (l.0, l.1)), Some((false, 0x00)), "loop cleared in 0x21");
}

#[test]
fn virtual_az_practice_mode_hides_and_restores_waveforms_and_bpm() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    let mut t1 = Track::from_samples(clicks(128.0, 10.0), SR, Some(128.0));
    t1.waveform = (0..1500).flat_map(|_| [200u8, 140, 80]).collect();
    e.load_track(0, t1, "t1").unwrap();
    e.set_track_info(0, TrackInfo { title: "Track 1".into(), artist: "Artist".into(), key: 9 + 12, ..Default::default() })
        .unwrap();
    let az = VirtualAzPort::attach(&e).unwrap();
    assert!(az.wait_live(&e, Duration::from_secs(2)), "virtual session");

    let wait_detail = |deck: u8, want_count: u32, label: &str| {
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            let l = az.sim.lock();
            if let Ok(items) = l.items() {
                if let Some(item) = items.get(&(deck, DataId::Detail as u8)) {
                    if item.payload.len() >= 4 && u32::from_le_bytes(item.payload[..4].try_into().unwrap()) == want_count {
                        return;
                    }
                }
            }
            drop(l);
            std::thread::sleep(Duration::from_millis(15));
        }
        panic!("timed out waiting for {label}");
    };

    wait_detail(1, 1500, "initial deck 1 detail waveform");
    {
        let l = az.sim.lock();
        assert!((l.deck_bpm(1).unwrap_or(0.0) - 128.0).abs() < 0.01);
        assert_eq!(l.text(1, DataId::BpmText).as_deref(), Some("12800"));
        let items = l.items().unwrap();
        let ov = &items[&(1, DataId::Overview as u8)].payload;
        assert_eq!(ov[0], 0x80);
        assert!(ov[1..1 + perform_engine::perform_xdjaz::protocol::OVERVIEW_COLS * 7].iter().any(|&b| b != 0));
        let gr = &items[&(1, DataId::Grid as u8)].payload;
        assert!(u16::from_le_bytes(gr[..2].try_into().unwrap()) > 0);
    }

    let playhead_before = az.sim.lock().deck_time_ms(1).expect("deck 1 playhead");
    e.set_xdjaz_practice_mode(true);
    wait_detail(1, 0, "practice mode blank detail on deck 1");
    std::thread::sleep(Duration::from_millis(40));
    {
        let l = az.sim.lock();
        assert_eq!(l.deck_time_ms(1), Some(playhead_before), "0x21 playhead unchanged when enabling practice mode");
        assert_eq!(l.deck_bpm(1), Some(0.0));
        assert_eq!(l.text(1, DataId::BpmText).as_deref(), Some(""));
        let items = l.items().unwrap();
        let ov = &items[&(1, DataId::Overview as u8)].payload;
        assert_eq!(ov[0], 0x80);
        assert!(ov[1..1 + perform_engine::perform_xdjaz::protocol::OVERVIEW_COLS * 7].iter().any(|&b| b != 0), "overview stays visible in practice mode");
        let dt = &items[&(1, DataId::Detail as u8)].payload;
        assert_eq!(u32::from_le_bytes(dt[..4].try_into().unwrap()), 0);
        let gr = &items[&(1, DataId::Grid as u8)].payload;
        assert_eq!(u16::from_le_bytes(gr[..2].try_into().unwrap()), 0);
    }

    e.set_xdjaz_practice_mode(false);
    wait_detail(1, 1500, "restored deck 1 detail waveform");
    std::thread::sleep(Duration::from_millis(40));
    {
        let l = az.sim.lock();
        assert_eq!(l.deck_time_ms(1), Some(playhead_before), "0x21 playhead unchanged when disabling practice mode");
        assert!((l.deck_bpm(1).unwrap_or(0.0) - 128.0).abs() < 0.01);
        assert_eq!(l.text(1, DataId::BpmText).as_deref(), Some("12800"));
        let items = l.items().unwrap();
        let ov = &items[&(1, DataId::Overview as u8)].payload;
        assert!(ov[1..1 + perform_engine::perform_xdjaz::protocol::OVERVIEW_COLS * 7].iter().any(|&b| b != 0));
        let gr = &items[&(1, DataId::Grid as u8)].payload;
        assert!(u16::from_le_bytes(gr[..2].try_into().unwrap()) > 0);
    }

    // Loading a new track onto deck 2 while practice mode is active blanks immediately.
    e.set_xdjaz_practice_mode(true);
    wait_detail(1, 0, "practice mode re-enabled on deck 1");
    let mut t2 = Track::from_samples(clicks(124.0, 10.0), SR, Some(124.0));
    t2.waveform = (0..1500).flat_map(|_| [180u8, 120, 60]).collect();
    e.load_track(1, t2, "t2").unwrap();
    e.set_track_info(1, TrackInfo { title: "Track 2".into(), artist: "Artist".into(), key: 9 + 12, ..Default::default() })
        .unwrap();
    wait_detail(2, 0, "deck 2 loaded blank in practice mode");
    std::thread::sleep(Duration::from_millis(40));
    {
        let l = az.sim.lock();
        assert_eq!(l.deck_bpm(2), Some(0.0));
        assert_eq!(l.text(2, DataId::BpmText).as_deref(), Some(""));
        let items = l.items().unwrap();
        let ov = &items[&(2, DataId::Overview as u8)].payload;
        assert_eq!(ov[0], 0x80);
        assert!(ov[1..1 + perform_engine::perform_xdjaz::protocol::OVERVIEW_COLS * 7].iter().any(|&b| b != 0), "deck 2 overview stays visible in practice mode");
        let gr = &items[&(2, DataId::Grid as u8)].payload;
        assert_eq!(u16::from_le_bytes(gr[..2].try_into().unwrap()), 0);
    }
}

#[test]
fn virtual_az_clears_deck_artwork_when_next_track_has_no_art() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    let t1 = Track::from_samples(clicks(128.0, 10.0), SR, Some(128.0));
    e.load_track(0, t1, "t1").unwrap();
    e.set_track_info(
        0,
        TrackInfo { title: "Track 1".into(), artist: "Artist".into(), artwork_jpeg: vec![0xff, 0xd8, 1, 2, 3, 4], ..Default::default() },
    )
    .unwrap();
    let az = VirtualAzPort::attach(&e).unwrap();
    assert!(az.wait_live(&e, Duration::from_secs(2)), "virtual session");

    let wait_art = |prefix: &[u8], label: &str| {
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            let l = az.sim.lock();
            if let Ok(items) = l.items() {
                if let Some(item) = items.get(&(1, DataId::LargeArt as u8)) {
                    if item.payload.starts_with(prefix) {
                        return;
                    }
                }
            }
            drop(l);
            std::thread::sleep(Duration::from_millis(15));
        }
        panic!("timed out waiting for {label}");
    };

    wait_art(&[6, 0, 0, 0xff, 0xd8, 1, 2, 3, 4], "track 1 art");

    let t2 = Track::from_samples(clicks(124.0, 10.0), SR, Some(124.0));
    e.load_track(0, t2, "t2").unwrap();
    e.set_track_info(0, TrackInfo { title: "Track 2".into(), artist: "Artist".into(), artwork_jpeg: Vec::new(), ..Default::default() })
        .unwrap();
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end {
        if az.sim.lock().text(1, DataId::Title).as_deref() == Some("Track 2") {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(az.sim.lock().text(1, DataId::Title).as_deref(), Some("Track 2"));
    wait_art(&[0, 0, 0], "cleared art on track 2 load");

    e.set_track_info(
        0,
        TrackInfo { title: "Track 2".into(), artist: "Artist".into(), artwork_jpeg: vec![0xff, 0xd8, 9, 8], ..Default::default() },
    )
    .unwrap();
    wait_art(&[4, 0, 0, 0xff, 0xd8, 9, 8], "incremental track 2 art");

    e.set_track_info(0, TrackInfo { title: "Track 2".into(), artist: "Artist".into(), artwork_jpeg: Vec::new(), ..Default::default() })
        .unwrap();
    wait_art(&[0, 0, 0], "cleared art on incremental empty update");
}

#[test]
fn virtual_az_sends_and_updates_hot_cues_on_waveform_display() {
    use perform_engine::{Command, HotcueAction};
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    let t1 = Track::from_samples(clicks(128.0, 10.0), SR, Some(128.0));
    e.load_track(0, t1, "t1").unwrap();
    e.set_track_info(0, TrackInfo { title: "Track 1".into(), artist: "Artist".into(), ..Default::default() }).unwrap();
    let az = VirtualAzPort::attach(&e).unwrap();
    assert!(az.wait_live(&e, Duration::from_secs(2)), "virtual session");

    e.command(Command::Seek { deck: 0, seconds: 1.5 }).unwrap();
    wait(&e, "seek to 1.5s", |s| (s.decks[0].position - 1.5).abs() < 0.02);
    std::thread::sleep(Duration::from_millis(40));

    let hc_colors = perform_engine::xdjaz_spec::HOT_CUE_COLORS;
    let wait_hc = |check: &dyn Fn(&[u8]) -> bool, label: &str| {
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            let l = az.sim.lock();
            if let Ok(items) = l.items() {
                if let Some(item) = items.get(&(1, DataId::HotCues as u8)) {
                    if item.payload.len() >= 52 && check(&item.payload) {
                        return;
                    }
                }
            }
            drop(l);
            std::thread::sleep(Duration::from_millis(15));
        }
        panic!("timed out waiting for {label}");
    };

    e.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Set, seconds: Some(2.5) }).unwrap();
    e.command(Command::Hotcue { deck: 0, index: 3, action: HotcueAction::Set, seconds: Some(6.125) }).unwrap();

    let want_0 = [1, hc_colors[0], 0, 2, 0xf4, 0x01];
    let want_3 = [1, hc_colors[3], 0, 6, 0x7d, 0x00];
    wait_hc(
        &|p| p[4..10] == want_0 && p[10..16] == [0; 6] && p[22..28] == want_3,
        "hot cues A and D on 0x30",
    );
    let pos_ms = az.sim.lock().deck_time_ms(1).expect("deck 1 playhead");
    assert!((pos_ms - 1500).abs() < 40, "0x30 update preserved playhead: {pos_ms}");

    e.command(Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Clear, seconds: None }).unwrap();
    wait_hc(
        &|p| p[4..10] == [0; 6] && p[22..28] == want_3,
        "hot cue A cleared on 0x30",
    );

    let t2 = Track::from_samples(clicks(120.0, 10.0), SR, Some(120.0));
    e.load_track(0, t2, "t2").unwrap();
    e.set_track_info(0, TrackInfo { title: "Track 2".into(), artist: "Artist".into(), ..Default::default() }).unwrap();
    wait_hc(&|p| p[4..52].iter().all(|&b| b == 0), "all hot cues cleared on new track load");
}

#[test]
fn virtual_az_post_attach_bn64_resyncs_all_4_decks_displays_and_hotcue_pads() {
    use perform_engine::{Command, HotcueAction};
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    for d in 0u8..4 {
        e.load_track(d, Track::from_samples(clicks(124.0 + d as f64, 15.0), SR, Some(124.0 + d as f64)), &format!("t{d}")).unwrap();
        e.set_track_info(d, TrackInfo { title: format!("DeckTrack {}", d + 1), artist: "Artist".into(), ..Default::default() }).unwrap();
        e.command(Command::Hotcue { deck: d, index: 0, action: HotcueAction::Set, seconds: Some(1.0 + d as f64) }).unwrap();
    }
    let mut az = VirtualAzPort::attach(&e).unwrap();
    assert!(az.wait_live(&e, Duration::from_secs(2)), "virtual session");
    // Wait past session-live's 1 s relight_at timer so no background relight can mask Bn 64 handling.
    std::thread::sleep(Duration::from_millis(1300));
    let _ = az.take_output();
    std::thread::sleep(Duration::from_millis(60));
    let mut idle_leds = LedState::default();
    idle_leds.apply(&az.take_output());
    assert!(
        (0u8..4).all(|d| !idle_leds.0.contains_key(&(0x95 + d, 0x00)) && !idle_leds.0.contains_key(&(0x9D, d))),
        "LEDs should be settled before Bn 64 test: {:?}",
        idle_leds.0
    );
    let hid_before = az.sim.lock().hid_out.len();

    // Start deck 4 playing so we also prove Bn 64 does not stall/reload an active playing deck.
    e.command(Command::Play { deck: 3 }).unwrap();
    wait(&e, "deck 4 playing", |s| s.decks[3].playing);

    // Send Bn 64 7F for all 4 decks (what the XDJ-AZ sends when attaching in SOURCE > SOFTWARE CONTROL).
    Script::new()
        .at(0.0, &[0xB0, 0x64, 0x7F])
        .at(0.02, &[0xB1, 0x64, 0x7F])
        .at(0.04, &[0xB2, 0x64, 0x7F])
        .at(0.06, &[0xB3, 0x64, 0x7F])
        .play(&mut az, true, |_| {});

    // Verify LEDs resync immediately (< 500 ms) well before the 1 s debounced display timer.
    let hc_a = perform_engine::xdjaz_spec::HOT_CUE_COLORS[0];
    let mode_on = perform_engine::xdjaz_spec::MODE_PRIMARY_ON;
    let load_def = perform_engine::xdjaz_spec::LOAD_DEFAULT;
    let mut leds = LedState::default();
    let led_end = Instant::now() + Duration::from_millis(500);
    loop {
        leds.apply(&az.take_output());
        let leds_ok = (0u8..4).all(|d| {
            leds.0.get(&(0x95 + d, 0x00)) == Some(&hc_a)
                && leds.0.get(&(0x9D, d)) == Some(&0x7F)
                && leds.0.get(&(0x90 + d, 0x51)) == Some(&load_def)
                && leds.0.get(&(0x90 + d, 0x22)) == Some(&mode_on)
        });
        if leds_ok {
            break;
        }
        if Instant::now() >= led_end {
            panic!("timed out waiting for immediate Bn 64 LED resync: {:?}", leds.0);
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    // Wait for the 1 s debounced display timer: paused decks 1..3 resend Title + HotCues; playing deck 4 does not reload.
    let end = Instant::now() + Duration::from_secs(2);
    loop {
        let l = az.sim.lock();
        let resent_title = (1u8..=3).all(|dk| {
            l.hid_out[hid_before..].iter().any(|(_, r)| (r[0] >> 4) == dk && r[1] == DataId::Title as u8)
        });
        let resent_hc = (1u8..=3).all(|dk| {
            l.hid_out[hid_before..].iter().any(|(_, r)| (r[0] >> 4) == dk && r[1] == DataId::HotCues as u8)
        });
        let deck4_reloaded = l.hid_out[hid_before..].iter().any(|(_, r)| (r[0] >> 4) == 4 && r[1] == DataId::Title as u8);
        drop(l);
        assert!(!deck4_reloaded, "Bn 64 must not re-upload HID track data onto playing deck 4");
        if resent_title && resent_hc {
            break;
        }
        if Instant::now() >= end {
            panic!("timed out waiting for Bn 64 display resync: title={resent_title} hc={resent_hc}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn virtual_az_4_deck_load_buttons_and_rapid_reload_reemits_hotcue_pads() {
    use perform_engine::{Command, CtlEvent, HotcueAction};
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    for d in 0u8..4 {
        e.load_track(d, Track::from_samples(clicks(125.0, 15.0), SR, Some(125.0)), &format!("a{d}")).unwrap();
        e.set_track_info(d, TrackInfo { title: format!("First {}", d + 1), ..Default::default() }).unwrap();
        e.command(Command::Hotcue { deck: d, index: 0, action: HotcueAction::Set, seconds: Some(2.0) }).unwrap();
    }
    let mut az = VirtualAzPort::attach(&e).unwrap();
    assert!(az.wait_live(&e, Duration::from_secs(2)), "virtual session");
    // Wait past session-live's 1 s relight_at timer so no background relight masks reload or mode-press LED refreshes.
    std::thread::sleep(Duration::from_millis(1300));
    let _ = az.take_output();
    std::thread::sleep(Duration::from_millis(60));
    let mut idle_leds = LedState::default();
    idle_leds.apply(&az.take_output());
    assert!(
        (0u8..4).all(|d| !idle_leds.0.contains_key(&(0x95 + d, 0x00)) && !idle_leds.0.contains_key(&(0x9D, d))),
        "LEDs should be settled before reload test: {:?}",
        idle_leds.0
    );

    // 1. All 4 hardware LOAD buttons emit CtlEvent::Load { deck: 0..3 }.
    Script::new()
        .at(0.0, &[0x90, 0x51, 0x7F])
        .at(0.01, &[0x91, 0x51, 0x7F])
        .at(0.02, &[0x92, 0x51, 0x7F])
        .at(0.03, &[0x93, 0x51, 0x7F])
        .play(&mut az, true, |_| {});
    let end = Instant::now() + Duration::from_secs(2);
    let mut got_loads = Vec::new();
    while Instant::now() < end && got_loads.len() < 4 {
        for ev in e.take_controller_events() {
            if let CtlEvent::Load { deck } = ev {
                got_loads.push(deck);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    got_loads.sort_unstable();
    assert_eq!(got_loads, vec![0, 1, 2, 3], "expected LOAD events for all 4 decks");

    // 2. Rapid track reload (< 20 ms) restoring identical Hot Cue slot A still re-emits pad + LoadedIndicator LEDs.
    let hc_a = perform_engine::xdjaz_spec::HOT_CUE_COLORS[0];
    let mode_on = perform_engine::xdjaz_spec::MODE_PRIMARY_ON;
    for d in 0u8..4 {
        e.load_track(d, Track::from_samples(clicks(128.0, 15.0), SR, Some(128.0)), &format!("b{d}")).unwrap();
        e.command(Command::Hotcue { deck: d, index: 0, action: HotcueAction::Set, seconds: Some(2.0) }).unwrap();
        e.set_track_info(d, TrackInfo { title: format!("Second {}", d + 1), ..Default::default() }).unwrap();
    }
    let end = Instant::now() + Duration::from_millis(600);
    let mut leds = LedState::default();
    loop {
        leds.apply(&az.take_output());
        let ok = (0u8..4).all(|d| {
            leds.0.get(&(0x95 + d, 0x00)) == Some(&hc_a) && leds.0.get(&(0x9D, d)) == Some(&0x7F)
        });
        if ok {
            break;
        }
        if Instant::now() >= end {
            panic!("rapid reload did not re-emit hot cue pad / LoadedIndicator LEDs for all 4 decks");
        }
        std::thread::sleep(Duration::from_millis(15));
    }

    // 3. Re-pressing Hot Cue mode (91 22 7F) re-emits mode button + Deck 2 Hot Cue pad A LEDs.
    std::thread::sleep(Duration::from_millis(60));
    let _ = az.take_output();
    Script::new().at(0.0, &[0x91, 0x22, 0x7F]).play(&mut az, true, |_| {});
    let end = Instant::now() + Duration::from_millis(500);
    let mut mode_leds = LedState::default();
    loop {
        mode_leds.apply(&az.take_output());
        if mode_leds.0.get(&(0x91, 0x22)) == Some(&mode_on) && mode_leds.0.get(&(0x96, 0x00)) == Some(&hc_a) {
            break;
        }
        if Instant::now() >= end {
            panic!("re-pressing 91 22 did not re-emit Deck 2 Hot Cue mode / pad A LEDs");
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn virtual_az_practice_mode_across_reconnect_bn64_and_decks_3_4() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    e.set_xdjaz_practice_mode(true);
    for d in 0u8..4 {
        e.load_track(d, Track::from_samples(clicks(126.0 + d as f64, 10.0), SR, Some(126.0 + d as f64)), &format!("p{d}")).unwrap();
        e.set_track_info(d, TrackInfo { title: format!("Prac {}", d + 1), ..Default::default() }).unwrap();
    }
    let mut az = VirtualAzPort::attach(&e).unwrap();
    assert!(az.wait_live(&e, Duration::from_secs(2)), "virtual session");

    let sim = az.sim.clone();
    let wait_practice = |blank: bool, label: &str| {
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            let l = sim.lock();
            if let Ok(items) = l.items() {
                let all_ok = (1u8..=4).all(|dk| {
                    let bpm_ok = if blank {
                        l.text(dk, DataId::BpmText).as_deref() == Some("") && l.deck_bpm(dk) == Some(0.0)
                    } else {
                        l.text(dk, DataId::BpmText).as_deref().is_some_and(|t| !t.is_empty())
                            && l.deck_bpm(dk).is_some_and(|b| b > 100.0)
                    };
                    let dt_ok = items.get(&(dk, DataId::Detail as u8)).is_some_and(|it| {
                        let cnt = u32::from_le_bytes(it.payload[..4].try_into().unwrap_or([0; 4]));
                        if blank { cnt == 0 } else { cnt > 0 }
                    });
                    let gr_ok = items.get(&(dk, DataId::Grid as u8)).is_some_and(|it| {
                        let cnt = u16::from_le_bytes(it.payload[..2].try_into().unwrap_or([0; 2]));
                        if blank { cnt == 0 } else { cnt > 0 }
                    });
                    let ov_ok = items.get(&(dk, DataId::Overview as u8)).is_some_and(|it| it.payload.first() == Some(&0x80));
                    bpm_ok && dt_ok && gr_ok && ov_ok
                });
                if all_ok {
                    return;
                }
            }
            drop(l);
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("timed out waiting for {label}");
    };

    wait_practice(true, "initial practice mode on decks 1-4");

    // Send Bn 64 attach on decks 3 and 4; practice mode must remain enforced.
    Script::new().at(0.0, &[0xB2, 0x64, 0x7F]).at(0.01, &[0xB3, 0x64, 0x7F]).play(&mut az, true, |_| {});
    std::thread::sleep(Duration::from_millis(1200));
    wait_practice(true, "practice mode preserved after Bn 64 on decks 3-4");

    // Simulate unplug + reconnect: practice mode must remain enforced across the new session.
    az.sim.lock().unplugged = true;
    std::thread::sleep(Duration::from_millis(250));
    az.sim.lock().unplugged = false;
    assert!(az.wait_live(&e, Duration::from_secs(3)), "reconnected virtual session");
    std::thread::sleep(Duration::from_millis(400));
    wait_practice(true, "practice mode preserved after unplug/reconnect");

    // Disable practice mode: BPM, detail, and grid restore on all 4 decks.
    e.set_xdjaz_practice_mode(false);
    wait_practice(false, "practice mode disabled and decks 1-4 restored");
}

#[test]
fn virtual_az_emits_play_status_and_beat_notify_sysex() {
    use perform_engine::Command;
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = Engine::new(OutputConfig::null(SR)).unwrap();
    e.load_track(0, Track::from_samples(clicks(120.0, 10.0), SR, Some(120.0)), "sysex0").unwrap();
    e.set_track_info(0, TrackInfo { title: "SysEx".into(), ..Default::default() }).unwrap();
    let az = VirtualAzPort::attach(&e).unwrap();
    assert!(az.wait_live(&e, Duration::from_secs(2)), "virtual session");
    std::thread::sleep(Duration::from_millis(200));
    let start_idx = az.sim.lock().midi_out.len();

    e.command(Command::Play { deck: 0 }).unwrap();
    let end = Instant::now() + Duration::from_secs(2);
    let mut saw_0x31 = false;
    let mut saw_0x32 = false;
    let hdr = [0xF0, 0x00, 0x40, 0x05, 0x00, 0x00, 0x04, 0x0B];
    while Instant::now() < end && (!saw_0x31 || !saw_0x32) {
        let l = az.sim.lock();
        for (_, frame) in &l.midi_out[start_idx.min(l.midi_out.len())..] {
            if frame.len() >= 10 && frame[..8] == hdr {
                if frame[9] == 0x31 && frame.len() == 25 {
                    // Verify Q4.20 tempo at 1.0x == 0x100000 (nibbles [1, 0, 0, 0, 0, 0]).
                    if frame[12..18] == [1, 0, 0, 0, 0, 0] {
                        saw_0x31 = true;
                    }
                } else if frame[9] == 0x32 && frame.len() == 36 {
                    saw_0x32 = true;
                }
            }
        }
        drop(l);
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(saw_0x31, "expected 25-byte 0x31 play-status SysEx with Q4.20 1.0x tempo during playback");
    assert!(saw_0x32, "expected 36-byte 0x32 beat-notify SysEx during playback");

    // Ejecting a playing deck must emit 0x31 PlayStatus::Unloaded (0).
    let eject_idx = az.sim.lock().midi_out.len();
    e.command(Command::Eject { deck: 0 }).unwrap();
    let end2 = Instant::now() + Duration::from_secs(2);
    let mut saw_unloaded = false;
    while Instant::now() < end2 && !saw_unloaded {
        let l = az.sim.lock();
        for (_, frame) in &l.midi_out[eject_idx.min(l.midi_out.len())..] {
            if frame.len() == 25 && frame[..8] == hdr && frame[9] == 0x31 && frame[10] == 0 && frame[11] == 0 {
                saw_unloaded = true;
            }
        }
        drop(l);
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(saw_unloaded, "expected 0x31 Unloaded SysEx after ejecting deck 1");
}
