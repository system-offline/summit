//! Pro DJ Link listener with synthetic packets (no CDJs available): parsing, player state,
//! the lighting deck source, track matching, real sockets on loopback, and passivity.
use perform_prodjlink::link::Link;
use perform_prodjlink::listener::DeckAssign;
use perform_prodjlink::matcher::{rank, Candidate, Query};
use perform_prodjlink::packet::{parse, synth, Packet, Reject, PORT_ANNOUNCE, PORT_BEAT, PORT_STATUS};
use perform_prodjlink::source::deck_input;
use perform_prodjlink::Listener;

#[test]
fn parses_every_packet_type() {
    match parse(PORT_ANNOUNCE, &synth::keep_alive("CDJ-3000", 2, 1, [192, 168, 1, 12])).unwrap() {
        Packet::KeepAlive(k) => {
            assert_eq!((k.name.as_str(), k.device, k.device_type, k.ip.as_str()), ("CDJ-3000", 2, 1, "192.168.1.12"));
            assert_eq!(k.mac, "c8:3d:fc:00:00:02");
        }
        p => panic!("{p:?}"),
    }
    match parse(PORT_BEAT, &synth::beat("CDJ-2000NXS2", 3, 124.0, 1.02, 3)).unwrap() {
        Packet::Beat(b) => {
            assert_eq!((b.device, b.beat_in_bar), (3, 3));
            assert!((b.bpm - 124.0).abs() < 1e-9 && (b.pitch - 1.02).abs() < 1e-6, "{b:?}");
            assert_eq!(b.next_beat_ms, (60_000.0 / (124.0 * 1.02)) as u32);
        }
        p => panic!("{p:?}"),
    }
    match parse(PORT_BEAT, &synth::abs_position(1, 312, 61_500, -2.5, 121.9)).unwrap() {
        Packet::AbsPosition(a) => {
            assert_eq!((a.device, a.track_length_s, a.playhead_ms), (1, 312, 61_500));
            assert!((a.pitch_pct + 2.5).abs() < 1e-9 && (a.effective_bpm - 121.9).abs() < 1e-9);
        }
        p => panic!("{p:?}"),
    }
    match parse(PORT_BEAT, &synth::on_air(33, [true, false, true, false])).unwrap() {
        Packet::OnAir(o) => assert_eq!(o.channels, vec![true, false, true, false]),
        p => panic!("{p:?}"),
    }
    match parse(PORT_STATUS, &synth::status(2, 4711, true, true, 128.0, 1.0, 33)).unwrap() {
        Packet::Status(s) => {
            assert_eq!((s.device, s.rekordbox_id, s.playing, s.on_air, s.beat, s.beat_in_bar), (2, 4711, true, true, Some(33), 1));
            assert_eq!(s.bpm, Some(128.0));
        }
        p => panic!("{p:?}"),
    }
    // Not Pro DJ Link, and a truncated (or re-formatted, e.g. encrypted) beat packet.
    assert_eq!(parse(PORT_BEAT, b"hello world, not a cdj"), Err(Reject::NotProDjLink));
    let mut short = synth::beat("CDJ", 1, 120.0, 1.0, 1);
    short.truncate(0x40);
    assert!(matches!(parse(PORT_BEAT, &short), Err(Reject::Short { kind: 0x28, .. })));
    // Unknown types are counted, not errors.
    let mut other = synth::beat("CDJ", 1, 120.0, 1.0, 1);
    other[0x0a] = 0x2a;
    assert!(matches!(parse(PORT_BEAT, &other), Ok(Packet::Other { kind: 0x2a, .. })));
}

#[test]
fn follows_players_from_beats() {
    let mut l = Link::new();
    l.ingest(PORT_ANNOUNCE, &synth::keep_alive("CDJ-2000NXS2", 1, 1, [10, 0, 0, 1]), 0.0).unwrap();
    l.ingest(PORT_ANNOUNCE, &synth::keep_alive("DJM-900NXS2", 33, 2, [10, 0, 0, 33]), 0.0).unwrap();
    assert_eq!(l.devices.len(), 2);
    assert_eq!(l.devices[&33].kind, "mixer");
    // 120 BPM at +0 %: a beat every 0.5 s, bars 1..4.
    let mut t = 1.0;
    for i in 0..9u8 {
        l.ingest(PORT_BEAT, &synth::beat("CDJ-2000NXS2", 1, 120.0, 1.0, i % 4 + 1), t).unwrap();
        t += 0.5;
    }
    let p = &l.players[&1];
    assert!(p.playing && p.playing_source == "beats");
    assert_eq!((p.beats_seen, p.beat_in_bar), (9, 1));
    // Lighting deck: a beat clock at the track tempo, bar-aligned.
    let d = deck_input(p, &DeckAssign::default(), t - 0.5 + 0.25);
    assert!(d.loaded && d.playing);
    assert_eq!(d.bpm, 120.0);
    assert!((d.position - (8.0 + 0.5) * 0.5).abs() < 1e-9, "{}", d.position); // beat 9 = bar 3 beat 1 → 8 beats + ½
    // Beats stop → stopped after 2.5 beats.
    l.tick(t + 2.0);
    assert!(!l.players[&1].playing);
    // Mixer says channel 1 is off air → volume 0.
    l.ingest(PORT_BEAT, &synth::on_air(33, [false, true, false, false]), t + 2.1).unwrap();
    assert_eq!(l.players[&1].on_air, Some(false));
    assert_eq!(deck_input(&l.players[&1], &DeckAssign::default(), t + 2.2).volume, 0.0);
    // Devices age out.
    l.tick(t + 30.0);
    assert!(l.devices.is_empty() && l.players.is_empty());
}

#[test]
fn absolute_position_and_status() {
    let mut l = Link::new();
    l.ingest(PORT_BEAT, &synth::abs_position(2, 300, 10_000, 0.0, 124.0), 1.0).unwrap();
    l.ingest(PORT_BEAT, &synth::abs_position(2, 300, 10_030, 0.0, 124.0), 1.03).unwrap();
    let p = &l.players[&2];
    assert!(p.playing && p.playing_source == "position");
    assert_eq!(p.track_length, Some(300.0));
    assert!((p.bpm - 124.0).abs() < 1e-9);
    // Matched Summit track: its grid offset goes to the lighting deck; position is extrapolated.
    let a = DeckAssign { track_id: Some("abc".into()), bpm: Some(124.0), beat_offset: Some(0.12), ..Default::default() };
    let d = deck_input(p, &a, 1.53);
    assert!((d.position - 10.53).abs() < 1e-9 && d.beat_offset == 0.12);
    // A new track (other length) bumps the generation, so the lighting reloads its show.
    let g = p.track_gen;
    l.ingest(PORT_BEAT, &synth::abs_position(2, 215, 0, 0.0, 128.0), 2.0).unwrap();
    assert_eq!(l.players[&2].track_gen, g + 1);
    // Status packets, when they arrive, are authoritative for play / on-air / identity.
    l.ingest(PORT_STATUS, &synth::status(2, 99, false, true, 128.0, 1.0, 1), 2.1).unwrap();
    let p = &l.players[&2];
    assert!(!p.playing && p.playing_source == "status" && p.on_air == Some(true) && p.rekordbox_id == Some(99));
    l.ingest(PORT_STATUS, &synth::status(2, 100, true, true, 128.0, 1.0, 1), 2.2).unwrap();
    assert_eq!(l.players[&2].track_gen, g + 2);
    assert_eq!(l.counters.status, 2);
}

#[test]
fn matches_library_tracks_by_length_and_tempo() {
    let c = |id: &str, title: &str, d: f64, b: f64| Candidate { id: id.into(), title: title.into(), artist: String::new(), duration: d, bpm: b };
    let lib = vec![
        c("a", "Track A", 312.4, 124.0),
        c("b", "Track B", 312.0, 128.0),
        c("c", "Track C", 250.0, 124.0),
        c("d", "Track D", 311.6, 124.0),
    ];
    // CDJ-3000 reports whole seconds: 312 s, 124 BPM → a and d both fit; title decides.
    let r = rank(&Query { duration: Some(312.0), bpm: Some(124.0), ..Default::default() }, &lib, 5);
    assert!(!r.confident, "{r:?}");
    assert_eq!(r.candidates.len(), 3);
    let r = rank(&Query { duration: Some(312.0), bpm: Some(124.0), title: Some("track a".into()), ..Default::default() }, &lib, 5);
    assert!(r.confident);
    assert_eq!(r.best.unwrap().id, "a");
    // Unique length + tempo is confident on its own.
    let r = rank(&Query { duration: Some(250.0), bpm: Some(124.0), ..Default::default() }, &lib, 5);
    assert!(r.confident && r.best.as_ref().unwrap().id == "c", "{r:?}");
    // BPM only (older players): never confident.
    let r = rank(&Query { bpm: Some(124.0), ..Default::default() }, &lib, 5);
    assert!(!r.confident);
    // Nothing fits.
    let r = rank(&Query { duration: Some(100.0), bpm: Some(90.0), ..Default::default() }, &lib, 5);
    assert!(r.best.is_none() && r.note.is_some());
}

#[test]
fn listens_on_real_sockets() {
    // Test ports (not 5000x), loopback only. The test sends; the listener only receives.
    let ports = vec![51200u16, 51201, 51202];
    let l = Listener::start(Some(ports.clone())).unwrap();
    // A second listener on the same ports also binds (SO_REUSEPORT: coexists with rekordbox).
    let l2 = Listener::start(Some(ports.clone())).unwrap();
    assert_eq!(l2.shared.bound.lock().unwrap().len(), 3);
    drop(l2);
    let tx = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    tx.send_to(&synth::keep_alive("XDJ-AZ", 1, 1, [127, 0, 0, 1]), ("127.0.0.1", ports[0])).unwrap();
    for i in 0..4u8 {
        tx.send_to(&synth::beat("XDJ-AZ", 1, 126.0, 1.0, i + 1), ("127.0.0.1", ports[1])).unwrap();
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        let s = l.state();
        if s["players"].as_array().is_some_and(|p| p.len() == 1) && s["counters"]["beat"] == 4 {
            assert_eq!(s["devices"][0]["name"], "XDJ-AZ");
            assert_eq!(s["players"][0]["bpm"], 126.0);
            assert_eq!(s["deck_players"][0], 1);
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{s}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // Simulation path: same as received.
    l.inject(PORT_BEAT, &synth::beat("CDJ-3000", 2, 128.0, 1.0, 1));
    assert_eq!(l.state()["players"].as_array().unwrap().len(), 2);
    drop(l); // joins its threads
}

#[test]
fn listener_never_transmits() {
    let src = include_str!("../src/listener.rs").to_string() + include_str!("../src/link.rs") + include_str!("../src/source.rs");
    for forbidden in ["send_to(", ".send(", "sendto", "connect("] {
        assert!(!src.contains(forbidden), "listener source contains {forbidden}");
    }
}

/// D155: a match is about one track; the next one on that player is not it, also after the player was away.
#[test]
fn a_match_ends_with_its_track() {
    let mut l = Link::new();
    let on = |l: &mut Link, len: u32, t: f64| l.ingest(PORT_BEAT, &synth::abs_position(1, len, 1000, 0.0, 124.0), t).unwrap();
    on(&mut l, 300, 1.0);
    let a = DeckAssign { track_id: Some("one".into()), bpm: Some(124.0), beat_offset: Some(0.12), matched: Some((1, l.players[&1].track_gen)), ..Default::default() };
    let offset = |l: &Link| deck_input(&l.players[&1], &a, 2.0).beat_offset;
    assert_eq!(offset(&l), 0.12);
    // pressing CUE (the position jumps back) is no new track
    l.ingest(PORT_BEAT, &synth::abs_position(1, 300, 0, 0.0, 124.0), 1.5).unwrap();
    assert_eq!(offset(&l), 0.12);
    on(&mut l, 215, 2.0);
    assert!(!a.holds_for(1, l.players[&1].track_gen));
    assert_eq!(offset(&l), 0.0, "the next track doesn't get the old one's grid");
    assert!(!a.holds_for(2, 0), "nor does another player");
    // switched off and on: the same track is still matched, another one isn't
    for (len, same) in [(300, true), (215, false)] {
        let mut l = Link::new();
        on(&mut l, 300, 1.0);
        let gen = l.players[&1].track_gen;
        l.tick(20.0);
        assert!(l.players.is_empty());
        on(&mut l, len, 21.0);
        assert_eq!(l.players[&1].track_gen == gen, same, "{len}");
    }
}

/// D156: a paused older CDJ only sends keep-alives; it keeps its place, and the other player its lighting deck.
#[test]
fn a_paused_player_keeps_its_deck() {
    let sh = perform_prodjlink::Shared::new();
    let mut t = 0.0;
    while t < 20.0 {
        let mut l = sh.link.lock().unwrap();
        for n in 1..=2u8 {
            l.ingest(PORT_ANNOUNCE, &synth::keep_alive("CDJ-2000NXS2", n, 1, [10, 0, 0, n]), t).unwrap();
            if n == 2 || t < 5.0 {
                l.ingest(PORT_BEAT, &synth::beat("CDJ-2000NXS2", n, 120.0, 1.0, 1), t).unwrap();
            }
        }
        l.tick(t);
        t += 0.5;
    }
    assert_eq!(sh.deck_players()[..2], [Some(1), Some(2)]);
    assert!(!sh.link.lock().unwrap().players[&1].playing);
    // unplugged: gone
    sh.link.lock().unwrap().tick(t + 10.0);
    assert_eq!(sh.deck_players()[0], None);
}

/// L54
#[test]
fn a_mixers_beats_are_not_a_player() {
    let mut l = Link::new();
    l.ingest(PORT_BEAT, &synth::beat("DJM-900NXS2", 33, 128.0, 1.0, 1), 0.0).unwrap();
    assert!(l.players.is_empty());
    l.ingest(PORT_ANNOUNCE, &synth::keep_alive("XYZ MIXER", 34, 2, [10, 0, 0, 34]), 0.1).unwrap();
    l.ingest(PORT_BEAT, &synth::beat("XYZ MIXER", 34, 128.0, 1.0, 1), 0.2).unwrap();
    assert!(l.players.is_empty());
}
