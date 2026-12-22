//! Renderer: deck positions (loops, rate, extrapolation), crossfader mixing, follow-master,
//! master dimmer / blackout, DMX layout; outputs: Art-Net packet format + localhost, Enttec mock.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use perform_lighting::output::{artnet, enttec, DmxOutput};
use perform_lighting::render::DeckShow;
use perform_lighting::show::*;
use perform_lighting::{DeckInput, DeckLight, MixInput, Renderer, Settings};

#[path = "show_model.rs"]
#[allow(dead_code)]
mod common;
use common::{cue, test_venue};

fn red_show() -> Show {
    // ms timebase: 0–10 s red, 10–20 s blue fading in intensity 0 → 1
    let mut s = Show::new(ShowMeta { track_id: "red".into(), bpm: 120.0, generator: "t".into(), ..Default::default() });
    let mut b = cue(10_000.0, 20_000.0, Color::rgb(0, 0, 255));
    b.intensity = 0.0;
    b.intensity_to = Some(1.0);
    s.tracks.push(GroupTrack { group: "all".into(), cues: vec![cue(0.0, 10_000.0, Color::rgb(255, 0, 0)), b] });
    s
}

fn green_show() -> Show {
    let mut s = Show::new(ShowMeta { track_id: "green".into(), bpm: 120.0, generator: "t".into(), ..Default::default() });
    s.tracks.push(GroupTrack { group: "all".into(), cues: vec![cue(0.0, 100_000.0, Color::rgb(0, 255, 0))] });
    s
}

fn deck(pos: f64, playing: bool) -> DeckInput {
    DeckInput { loaded: true, load_gen: 1, playing, position: pos, rate: 1.0, volume: 1.0, bpm: 120.0, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() }
}

fn renderer_with(a: Option<Show>, b: Option<Show>) -> Renderer {
    let mut r = Renderer::new(test_venue(2));
    let p = |s: Show, r: &Renderer| DeckShow { show: Arc::new(r.prepare(s)), gen: Some(1) };
    r.decks[0] = a.map(|s| p(s, &r));
    r.decks[1] = b.map(|s| p(s, &r));
    r
}

#[test]
fn deck_show_at_positions_with_dmx_layout() {
    let mut r = renderer_with(Some(red_show()), None);
    let s = Settings { autoloop: None, ..Default::default() };
    let mut inp = MixInput { decks: perform_lighting::render::pad2([deck(5.0, true), DeckInput::default()]), crossfader: 0.5, published_at: 0.0 };
    let u = r.render(&inp, 0.0, &s).to_vec();
    assert_eq!(u.len(), 1);
    assert_eq!(&u[0].1[0..4], &[255, 255, 0, 0]); // fixture 1 @1: dimmer, R, G, B
    assert_eq!(&u[0].1[10..14], &[255, 255, 0, 0]); // fixture 2 @11
    assert_eq!(r.deck_light[..4], [DeckLight::Show, DeckLight::None, DeckLight::None, DeckLight::None]);
    // 15 s: blue at intensity 0.5
    inp.decks[0].position = 15.0;
    let u = r.render(&inp, 0.0, &s).to_vec();
    assert_eq!(&u[0].1[0..4], &[128, 0, 0, 255]);
    // master dimmer and blackout
    let u = r.render(&inp, 0.0, &Settings { master: 0.5, autoloop: None, ..Default::default() }).to_vec();
    assert_eq!(u[0].1[0], 64);
    let u = r.render(&inp, 0.0, &Settings { blackout: true, autoloop: None, ..Default::default() }).to_vec();
    assert_eq!(u[0].1[0], 0);
}

#[test]
fn extrapolation_rate_and_loops() {
    // snapshot at host time 100.0 says 9.9 s at rate 1.06; rendering at 100.1 → 10.006 s (blue section)
    let mut d = deck(9.9, true);
    d.rate = 1.06;
    let p = Renderer::deck_position(&d, 100.0, 100.1);
    assert!((p - 10.006).abs() < 1e-9);
    // in a loop 9.0–10.0, the same extrapolation wraps back to 9.006
    d.loop_start = 9.0;
    d.loop_end = 10.0;
    let p = Renderer::deck_position(&d, 100.0, 100.1);
    assert!((p - 9.006).abs() < 1e-9, "{p}");
    // paused decks don't move
    d.playing = false;
    assert_eq!(Renderer::deck_position(&d, 100.0, 100.1), 9.9);
    // the renderer uses it: red inside the loop, not blue past it
    let mut r = renderer_with(Some(red_show()), None);
    d.playing = true;
    let inp = MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 100.0 };
    let u = r.render(&inp, 100.1, &Settings { autoloop: None, ..Default::default() }).to_vec();
    assert_eq!(&u[0].1[0..4], &[255, 255, 0, 0]);
}

#[test]
fn beat_effects_follow_rate_changes() {
    // a chase stepping per beat: at a higher rate the position (track time) advances faster, so the
    // pattern stays locked to the music — evaluation is purely a function of track position.
    let mut s = Show::new(ShowMeta { track_id: "c".into(), bpm: 120.0, generator: "t".into(), ..Default::default() });
    s.timebase = Timebase::Beats;
    let mut c = cue(0.0, 64.0, Color::BLACK);
    c.effect = Some(Effect::Chase { colors: vec![Color::rgb(10, 0, 0), Color::rgb(20, 0, 0)], step_beats: 1.0, spread: 0.0, direction: Direction::Forward, fade: 0.0 });
    s.tracks.push(GroupTrack { group: "all".into(), cues: vec![c] });
    let mut r = renderer_with(Some(s), None);
    let st = Settings { autoloop: None, ..Default::default() };
    let mut d = deck(0.25, true);
    let at = |r: &mut Renderer, d: DeckInput| r.render(&MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 0.0 }, 0.0, &st)[0].1[1];
    assert_eq!(at(&mut r, d), 10); // beat 0.5
    d.position = 0.75; // beat 1.5
    d.rate = 1.5;
    assert_eq!(at(&mut r, d), 20);
}

#[test]
fn crossfader_mixing_and_follow_master() {
    // [mixlight] these are the optional modes now ("Faders" and "Loudest"); the default follows the
    // mix by itself (tests/mix.rs)
    use perform_lighting::FollowMode;
    let mut r = renderer_with(Some(red_show()), Some(green_show()));
    let s = Settings { follow: FollowMode::Faders, autoloop: None, ..Default::default() };
    let mut inp = MixInput { decks: perform_lighting::render::pad2([deck(5.0, true), deck(5.0, true)]), crossfader: 0.0, published_at: 0.0 };
    // hard left: only A (red)
    let u = r.render(&inp, 0.0, &s).to_vec();
    assert_eq!(&u[0].1[0..4], &[255, 255, 0, 0]);
    assert_eq!(r.weights[..4], [1.0, 0.0, 0.0, 0.0]);
    // hard right: only B (green)
    inp.crossfader = 1.0;
    let u = r.render(&inp, 0.0, &s).to_vec();
    assert_eq!(&u[0].1[0..4], &[255, 0, 255, 0]);
    // centre: both full → colours average, intensity HTP-clamped to 1
    inp.crossfader = 0.5;
    let u = r.render(&inp, 0.0, &s).to_vec();
    assert_eq!(&u[0].1[0..4], &[255, 128, 128, 0]);
    // 3/4 towards B: A at cos(π/4) = 0.707, B full; colour weighted by contribution
    inp.crossfader = 0.75;
    let u = r.render(&inp, 0.0, &s).to_vec();
    let wa = (std::f64::consts::PI / 4.0).cos();
    assert!((r.weights[0] as f64 - wa).abs() < 1e-6);
    assert_eq!(u[0].1[1], (255.0 * wa / (1.0 + wa)).round() as u8);
    // volume: A fader at 0.5 → gain 0.25
    inp.crossfader = 0.0;
    inp.decks[0].volume = 0.5;
    let u = r.render(&inp, 0.0, &s).to_vec();
    assert_eq!(u[0].1[0], 64);
    // follow master: centre, A at 0.5 volume, B full → only B
    inp.crossfader = 0.5;
    let fm = Settings { follow: FollowMode::Loudest, autoloop: None, ..Default::default() };
    let u = r.render(&inp, 0.0, &fm).to_vec();
    assert_eq!(&u[0].1[0..4], &[255, 0, 255, 0]);
    assert_eq!(r.weights[..4], [0.0, 1.0, 0.0, 0.0]);
    // paused decks don't light while the other deck plays
    inp.decks[1].playing = false;
    inp.decks[0].volume = 1.0;
    let u = r.render(&inp, 0.0, &s).to_vec();
    assert_eq!(&u[0].1[0..4], &[255, 255, 0, 0]);
}

#[test]
fn autoloop_on_decks_without_show_and_rebinding_on_new_track() {
    let mut r = renderer_with(None, None);
    let inp = MixInput { decks: perform_lighting::render::pad2([deck(3.0, true), DeckInput::default()]), crossfader: 0.5, published_at: 0.0 };
    r.render(&inp, 0.0, &Settings::default());
    assert_eq!(r.deck_light[0], DeckLight::Autoloop);
    assert!(r.looks.iter().any(|l| l.intensity > 0.0));
    // a show bound to load gen 1 is dropped when the deck loads another track (gen 2)
    let p = DeckShow { show: Arc::new(r.prepare(red_show())), gen: None };
    r.decks[0] = Some(p);
    r.render(&inp, 0.0, &Settings::default());
    assert_eq!(r.deck_light[0], DeckLight::Show);
    let mut inp2 = inp;
    inp2.decks[0].load_gen = 2;
    r.render(&inp2, 0.0, &Settings::default());
    assert_eq!(r.deck_light[0], DeckLight::Autoloop);
    assert!(r.decks[0].is_none());
}

#[test]
fn artnet_packet_format() {
    let mut data = [0u8; 512];
    data[0] = 7;
    data[511] = 9;
    let mut buf = vec![];
    artnet::artdmx(&mut buf, 42, 1, &data);
    assert_eq!(buf.len(), 18 + 512);
    assert_eq!(&buf[0..8], b"Art-Net\0");
    assert_eq!(&buf[8..10], &[0x00, 0x50]); // OpDmx little-endian
    assert_eq!(&buf[10..12], &[0, 14]); // protocol version big-endian
    assert_eq!(buf[12], 42); // sequence
    assert_eq!(buf[13], 0); // physical
    assert_eq!(&buf[14..16], &[1, 0]); // universe little-endian
    assert_eq!(&buf[16..18], &[0x02, 0x00]); // length 512 big-endian
    assert_eq!(buf[18], 7);
    assert_eq!(buf[529], 9);
}

#[test]
fn artnet_sends_to_localhost() {
    let rx = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    rx.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
    let port = rx.local_addr().unwrap().port();
    let mut out = artnet::ArtNet::new(&format!("127.0.0.1:{port}")).unwrap();
    let mut u = [0u8; 512];
    u[3] = 200;
    out.send(&[(0, u), (1, [1u8; 512])]).unwrap();
    let mut buf = [0u8; 600];
    let (n, _) = rx.recv_from(&mut buf).unwrap();
    assert_eq!(n, 530);
    assert_eq!((buf[12], buf[14], buf[18 + 3]), (1, 0, 200));
    let (n, _) = rx.recv_from(&mut buf).unwrap();
    assert_eq!((n, buf[14], buf[18]), (530, 1, 1));
}

#[derive(Clone, Default)]
struct MockSerial(Arc<Mutex<Vec<Vec<u8>>>>);
impl enttec::SerialIo for MockSerial {
    fn write_all(&mut self, b: &[u8]) -> std::io::Result<()> {
        self.0.lock().unwrap().push(b.to_vec());
        Ok(())
    }
}

#[test]
fn enttec_usb_pro_framing_on_a_mock_port() {
    let mock = MockSerial::default();
    let mut out = enttec::Enttec::with_io("/dev/mock", 1, Box::new(mock.clone()));
    let mut u1 = [0u8; 512];
    u1[0] = 255;
    u1[511] = 3;
    out.send(&[(0, [9u8; 512]), (1, u1)]).unwrap();
    for _ in 0..500 {
        if !mock.0.lock().unwrap().is_empty() { break; }
        std::thread::sleep(Duration::from_millis(2)); // [rig] written on the port's own thread
    }
    let w = mock.0.lock().unwrap();
    assert_eq!(w.len(), 1, "only the configured universe is sent");
    let f = &w[0];
    assert_eq!(f.len(), 5 + 512 + 1);
    assert_eq!(&f[0..5], &[0x7E, 6, 0x01, 0x02, 0x00]); // start, label 6, len 513 LE, start code
    assert_eq!(f[5], 255);
    assert_eq!(f[516], 3);
    assert_eq!(f[517], 0xE7);
}

/// [rig] A port that hangs or is gone never holds up the render thread; it is reopened on its own thread, and the
/// error clears once frames go out again.
#[test]
fn enttec_reconnects_off_the_render_thread() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Dead;
    impl enttec::SerialIo for Dead {
        fn write_all(&mut self, _: &[u8]) -> std::io::Result<()> {
            Err(std::io::Error::other("unplugged"))
        }
    }
    let mock = MockSerial::default();
    let opens = Arc::new(AtomicUsize::new(0));
    let (m, o) = (mock.clone(), opens.clone());
    let me = std::thread::current().id();
    let mut out = enttec::Enttec::with_opener("/dev/mock", 0, Some(Box::new(Dead)), Box::new(move || {
        assert_ne!(std::thread::current().id(), me, "reopened on the sending thread");
        std::thread::sleep(Duration::from_millis(300)); // a slow driver
        o.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(m.clone()))
    }));
    let (t0, mut worst, mut failed, mut recovered) = (Instant::now(), Duration::ZERO, false, false);
    while t0.elapsed() < Duration::from_secs(5) && !recovered {
        let t = Instant::now();
        let r = out.send(&[(0, [7u8; 512])]);
        worst = worst.max(t.elapsed());
        failed |= r.is_err();
        recovered = failed && r.is_ok();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(failed && recovered, "failed {failed}, recovered {recovered}");
    assert_eq!(opens.load(Ordering::SeqCst), 1);
    assert!(worst < Duration::from_millis(100), "send waited {worst:?} for the port");
    out.blackout(&[0]);
    drop(out);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(mock.0.lock().unwrap().last().unwrap()[5], 0, "the rig is left dark");
}
