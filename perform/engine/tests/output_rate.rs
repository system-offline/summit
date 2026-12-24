//! [audit] A controller plugged in after Summit started: the engine starts at the rate that device had when it was
//! last live, so its 44.1 kHz needs no second conversion. Fake devices only; alone in its file because the
//! "initial pick" is one per process.
use std::time::{Duration, Instant};

use perform_engine::output_fake::{FakeDevice, FakeRig};
use perform_engine::{Engine, OutputConfig, OutputLayout, OutputPick};

const MAC: &str = "BuiltInSpeakerDevice";
const FLX: &str = "AppleUSBAudioEngine:Pioneer:DDJ-FLX10:1";

fn flx() -> FakeDevice {
    let mut d = FakeDevice::new(FLX, "DDJ-FLX10", 4);
    d.rate = 44_100;
    d
}

fn start(rig: &std::sync::Arc<FakeRig>, seen: u32) -> Engine {
    perform_engine::output::set_initial_pick(OutputPick { device: Some(FLX.into()), layout: OutputLayout::Split { master: 0, phones: 2 } });
    perform_engine::output::set_initial_pick_rate(seen);
    let c = OutputConfig { device: perform_engine::engine::OutputDevice::Fake(rig.clone()), sample_rate: None, buffer_frames: Some(256), midi_autoconnect: false };
    Engine::new(c).unwrap()
}

fn wait_on(e: &Engine, uid: &str) -> perform_engine::state::OutputState {
    let t0 = Instant::now();
    loop {
        let o = e.state().output;
        if o.uid.as_deref() == Some(uid) {
            return o;
        }
        assert!(t0.elapsed() < Duration::from_secs(5), "timed out waiting for {uid}: {o:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_engine_starts_at_the_absent_controllers_rate() {
    // Never seen: the Mac's 48 kHz, and the controller is converted to once it arrives.
    let rig = FakeRig::new(vec![FakeDevice::new(MAC, "MacBook Pro Speakers", 2)]);
    let e = start(&rig, 0);
    assert_eq!(e.sample_rate(), 48_000);
    assert!(!wait_on(&e, MAC).resampling);
    rig.plug(flx());
    assert!(wait_on(&e, FLX).resampling);
    drop(e);

    // Seen at 44.1 kHz before: the engine starts there. The Mac's speakers are converted to meanwhile;
    // the controller, once plugged in, is not.
    let rig = FakeRig::new(vec![FakeDevice::new(MAC, "MacBook Pro Speakers", 2)]);
    let e = start(&rig, 44_100);
    assert_eq!(e.sample_rate(), 44_100);
    assert!(wait_on(&e, MAC).resampling);
    rig.plug(flx());
    let o = wait_on(&e, FLX);
    assert!(!o.resampling, "{o:?}");
    assert_eq!(o.device_sample_rate, Some(44_100));
    drop(e);

    // Connected at the start: its own rate, whatever was remembered.
    let rig = FakeRig::new(vec![FakeDevice::new(MAC, "MacBook Pro Speakers", 2), flx()]);
    let e = start(&rig, 96_000);
    assert_eq!(e.sample_rate(), 44_100);
    assert!(!wait_on(&e, FLX).resampling);
    drop(e);

    // The system default picked: the remembered rate plays no part.
    perform_engine::output::set_initial_pick(OutputPick { device: None, layout: OutputLayout::Stereo });
    perform_engine::output::set_initial_pick_rate(44_100);
    let c = OutputConfig { device: perform_engine::engine::OutputDevice::Fake(rig.clone()), sample_rate: None, buffer_frames: Some(256), midi_autoconnect: false };
    assert_eq!(Engine::new(c).unwrap().sample_rate(), 48_000);
}
