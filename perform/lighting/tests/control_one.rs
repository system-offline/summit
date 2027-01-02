//! Control One driver against a mock USB transport only. Nothing here touches real USB.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use perform_lighting::output::control_one::*;
use perform_lighting::output::DmxOutput;

#[derive(Default)]
struct Bus {
    /// Each connect() pops the next scripted result (empty → NotFound).
    connects: Vec<Result<Model, UsbError>>,
    /// Packets written, with the timeout used.
    writes: Vec<(Vec<u8>, Duration)>,
    /// Fail every write with this error while set.
    fail: Option<UsbError>,
    /// Links currently open (claimed interfaces).
    open_links: i32,
    connect_calls: u32,
}

#[derive(Clone, Default)]
struct Mock(Arc<Mutex<Bus>>);

struct Link(Mock);
impl UsbLink for Link {
    fn bulk_out(&mut self, data: &[u8], timeout: Duration) -> Result<(), UsbError> {
        let mut b = self.0 .0.lock().unwrap();
        if let Some(e) = b.fail.clone() {
            return Err(e);
        }
        b.writes.push((data.to_vec(), timeout));
        Ok(())
    }
    fn describe(&self) -> String {
        "mock Control One".into()
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        self.0 .0.lock().unwrap().open_links -= 1;
    }
}

impl UsbConnector for Mock {
    fn connect(&mut self) -> Result<(Box<dyn UsbLink>, Model), UsbError> {
        let mut b = self.0.lock().unwrap();
        b.connect_calls += 1;
        let r = if b.connects.is_empty() { Err(UsbError::NotFound) } else { b.connects.remove(0) };
        match r {
            Ok(m) => {
                b.open_links += 1;
                Ok((Box::new(Link(self.clone())), m))
            }
            Err(e) => Err(e),
        }
    }
}

fn wait_until(f: impl Fn() -> bool, ms: u64) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(ms) {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

fn universes(a: u8, b: u8) -> Vec<(u16, [u8; 512])> {
    let mut u0 = [0u8; 512];
    u0[0] = a;
    u0[511] = 7;
    let mut u1 = [0u8; 512];
    u1[0] = b;
    vec![(0, u0), (1, u1), (5, [9; 512])]
}

#[test]
fn packet_formats() {
    let mut buf = vec![];
    control_packet(&mut buf, Model::ControlOne.init_items());
    assert_eq!(buf, vec![0x73, 0x54, 0x52, 0x74, 0x02, 0x00, 0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x01, 0x00]);
    control_packet(&mut buf, Model::MicroDmx.init_items());
    assert_eq!(&buf[8..], &[0, 0, 1, 0, 1, 0, 0xFF, 0xFF]);
    let mut d = [0u8; 512];
    d[0] = 0xAB;
    d[511] = 0xCD;
    dmx_frame(&mut buf, 1, &d);
    assert_eq!(buf.len(), 522);
    assert_eq!(&buf[..10], &[0x73, 0x54, 0x52, 0x74, 0x01, 0x00, 0x02, 0x02, 0x01, 0x00]);
    assert_eq!((buf[10], buf[521]), (0xAB, 0xCD));
    assert_eq!(Model::from_ids(0x15E4, 0x0054), Some(Model::ControlOne));
    assert_eq!(Model::from_ids(0x15E4, 0x0053), Some(Model::MicroDmx));
    assert_eq!(Model::from_ids(0x15E4, 0x005A), Some(Model::MicroDmx));
    assert_eq!(Model::from_ids(0x0403, 0x6001), None);
}

#[test]
fn opens_inits_then_streams_both_universes_at_40hz() {
    let mock = Mock::default();
    mock.0.lock().unwrap().connects.push(Ok(Model::ControlOne));
    let mut out = ControlOne::with_connector(Box::new(mock.clone())).unwrap();
    assert!(wait_until(|| out.status().state == LinkState::Connected, 500));
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(1000) {
        out.send(&universes(200, 100)).unwrap();
        std::thread::sleep(Duration::from_millis(22));
    }
    let b = mock.0.lock().unwrap();
    // first packet: the jack-mode control packet
    assert_eq!(&b.writes[0].0[..6], &[0x73, 0x54, 0x52, 0x74, 0x02, 0x00]);
    let frames: Vec<&Vec<u8>> = b.writes[1..].iter().map(|w| &w.0).collect();
    assert!(frames.iter().all(|f| f.len() == 522 && f[4] == 1));
    assert!(b.writes.iter().all(|w| w.1 == Duration::from_millis(100)), "100 ms write timeout");
    let u0 = frames.iter().filter(|f| f[8] == 0).count();
    let u1 = frames.iter().filter(|f| f[8] == 1).count();
    assert!((36..=44).contains(&u0), "≈40 Hz per universe, got {u0}");
    assert_eq!(u0, u1, "universes alternate 0, 1");
    assert!(frames.iter().all(|f| f[8] <= 1), "only DMX 1 and 2 (venue universe 5 ignored)");
    let last0 = frames.iter().rev().find(|f| f[8] == 0).unwrap();
    assert_eq!((last0[10], last0[521]), (200, 7));
    let last1 = frames.iter().rev().find(|f| f[8] == 1).unwrap();
    assert_eq!(last1[10], 100);
}

#[test]
fn busy_interface_says_quit_soundswitch_then_connects_when_free() {
    let mock = Mock::default();
    {
        let mut b = mock.0.lock().unwrap();
        b.connects.push(Err(UsbError::Busy));
        b.connects.push(Ok(Model::ControlOne));
    }
    let mut out = ControlOne::with_connector(Box::new(mock.clone())).unwrap();
    assert!(wait_until(|| out.status().state == LinkState::Error, 300));
    let st = out.status();
    assert!(st.message.contains("quit SoundSwitch"), "{}", st.message);
    let err = out.send(&universes(1, 1)).unwrap_err();
    assert!(err.contains("SoundSwitch"), "the renderer reports it as the output error: {err}");
    // retried after ~1 s, then connected
    assert!(wait_until(|| out.status().state == LinkState::Connected, 1600));
    assert!(out.send(&universes(1, 1)).is_ok());
    assert_eq!(mock.0.lock().unwrap().connect_calls, 2);
}

#[test]
fn unplug_releases_and_hotplug_reconnects() {
    let mock = Mock::default();
    mock.0.lock().unwrap().connects.push(Ok(Model::ControlOne));
    let mut out = ControlOne::with_connector(Box::new(mock.clone())).unwrap();
    out.send(&universes(50, 60)).unwrap_or(());
    assert!(wait_until(|| out.status().frames_sent > 4, 500));
    // unplug
    mock.0.lock().unwrap().fail = Some(UsbError::Disconnected);
    assert!(wait_until(|| out.status().state != LinkState::Connected, 300));
    assert!(out.status().message.contains("disconnected"));
    assert!(wait_until(|| mock.0.lock().unwrap().open_links == 0, 300), "interface released on error");
    // while unplugged, scans find nothing (NotFound) → "not connected"
    assert!(wait_until(|| out.status().message.contains("not connected"), 1500));
    // plug back in
    {
        let mut b = mock.0.lock().unwrap();
        b.fail = None;
        b.writes.clear();
        b.connects.push(Ok(Model::ControlOne));
    }
    assert!(wait_until(|| out.status().state == LinkState::Connected, 1600));
    assert_eq!(out.status().connects, 2);
    assert!(wait_until(|| mock.0.lock().unwrap().writes.len() > 2, 300));
    let b = mock.0.lock().unwrap();
    assert_eq!(b.writes[0].0[4], 2, "control packet re-sent after reconnect");
}

#[test]
fn drop_sends_blackout_releases_and_joins() {
    let mock = Mock::default();
    mock.0.lock().unwrap().connects.push(Ok(Model::ControlOne));
    let mut out = ControlOne::with_connector(Box::new(mock.clone())).unwrap();
    assert!(wait_until(|| out.status().state == LinkState::Connected, 500));
    out.send(&universes(255, 255)).unwrap();
    std::thread::sleep(Duration::from_millis(60));
    // what LightingSystem does on disable / output change: blackout, then drop
    out.blackout(&[0, 1]);
    let t0 = Instant::now();
    drop(out);
    assert!(t0.elapsed() < Duration::from_millis(150), "joined promptly");
    let b = mock.0.lock().unwrap();
    assert_eq!(b.open_links, 0, "interface released");
    let tail: Vec<&Vec<u8>> = b.writes.iter().rev().take(2).map(|w| &w.0).collect();
    assert!(tail.iter().all(|f| f.len() == 522 && f[10..].iter().all(|x| *x == 0)), "last frames are blackout");
}

#[test]
fn micro_dmx_sends_one_universe() {
    let mock = Mock::default();
    mock.0.lock().unwrap().connects.push(Ok(Model::MicroDmx));
    let mut out = ControlOne::with_connector(Box::new(mock.clone())).unwrap();
    assert!(wait_until(|| out.status().state == LinkState::Connected, 500));
    out.send(&universes(9, 9)).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    drop(out);
    let b = mock.0.lock().unwrap();
    assert_eq!(&b.writes[0].0[8..], &[0, 0, 1, 0, 1, 0, 0xFF, 0xFF]);
    assert!(b.writes[1..].iter().all(|w| w.0[8] == 0));
}

#[test]
fn in_a_lighting_system_errors_surface_in_status() {
    use perform_lighting::{DeckInput, DeckSource, LightingSystem, MixInput, Settings};
    struct Idle;
    impl DeckSource for Idle {
        fn read(&mut self) -> MixInput {
            MixInput { decks: perform_lighting::render::pad2([DeckInput::default(); 2]), crossfader: 0.5, published_at: 0.0 }
        }
        fn now(&mut self) -> f64 {
            0.0
        }
    }
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    let v = perform_lighting::soundswitch::venues::import(&b, "MAIN", "test").unwrap();
    let mock = Mock::default();
    mock.0.lock().unwrap().connects.push(Err(UsbError::Busy));
    let sys = LightingSystem::start(v, Box::new(Idle), Settings::default()).unwrap();
    sys.set_output_boxed(Some(Box::new(ControlOne::with_connector(Box::new(mock.clone())).unwrap())));
    assert!(wait_until(|| sys.status().output_error.as_deref().map(|e| e.contains("quit SoundSwitch")).unwrap_or(false), 1000));
    drop(sys);
    assert_eq!(mock.0.lock().unwrap().open_links, 0);
}

/// P22: whether it can take over is known before the running output is let go.
#[test]
fn the_first_try_is_answered() {
    let bus = Arc::new(Mutex::new(Bus::default()));
    let c = ControlOne::with_connector(Box::new(Mock(bus.clone()))).unwrap();
    let t0 = Instant::now();
    assert!(!c.first_try(Duration::from_secs(5)).unwrap_err().is_empty());
    assert!(t0.elapsed() < Duration::from_secs(2), "it doesn't wait for the time to run out");
    drop(c);
    bus.lock().unwrap().connects = vec![Ok(Model::ControlOne)];
    let c = ControlOne::with_connector(Box::new(Mock(bus.clone()))).unwrap();
    assert_eq!(c.first_try(Duration::from_secs(5)), Ok(()));
}
