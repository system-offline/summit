//! Lighting off = nothing left: the render thread is joined, outputs closed (blackout sent first).
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use perform_lighting::output::DmxOutput;
use perform_lighting::system::RENDER_THREADS;
use perform_lighting::{DeckInput, DeckSource, LightingSystem, MixInput, Settings, Venue};

struct Fake(Instant);
impl DeckSource for Fake {
    fn read(&mut self) -> MixInput {
        let t = self.0.elapsed().as_secs_f64();
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: t, rate: 1.0, volume: 1.0, bpm: 124.0, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 0.0 }
    }
    fn now(&mut self) -> f64 {
        self.0.elapsed().as_secs_f64()
    }
}

#[derive(Clone, Default)]
struct Probe(Arc<Mutex<(u64, Vec<u8>, bool)>>);
struct ProbeOut(Probe);
impl DmxOutput for ProbeOut {
    fn name(&self) -> String {
        "probe".into()
    }
    fn send(&mut self, u: &[(u16, [u8; 512])]) -> Result<(), String> {
        let mut p = self.0 .0.lock().unwrap();
        p.0 += 1;
        p.1 = u[0].1.to_vec();
        Ok(())
    }
}
impl Drop for ProbeOut {
    fn drop(&mut self) {
        self.0 .0.lock().unwrap().2 = true;
    }
}

fn venue() -> Venue {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    perform_lighting::soundswitch::venues::import(&b, "MAIN", "test").unwrap()
}

fn thread_count() -> usize {
    // macOS: count this process's threads
    let out = std::process::Command::new("ps").args(["-M", "-p", &std::process::id().to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().count().saturating_sub(1)
}

#[test]
fn enable_renders_at_44hz_and_disable_joins_everything() {
    let before = thread_count();
    let probe = Probe::default();
    let mut sys = Some(LightingSystem::start(venue(), Box::new(Fake(Instant::now())), Settings::default()).unwrap());
    sys.as_ref().unwrap().set_output_boxed(Some(Box::new(ProbeOut(probe.clone()))));
    assert_eq!(RENDER_THREADS.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(thread_count(), before + 1);
    std::thread::sleep(Duration::from_millis(1100));
    let st = sys.as_ref().unwrap().status();
    assert!(st.running);
    assert!((st.fps - 44.0).abs() < 2.0, "fps {}", st.fps);
    assert!(probe.0.lock().unwrap().0 > 30);
    assert!(probe.0.lock().unwrap().1.iter().any(|b| *b > 0), "autoloop lights something");
    // off
    let t0 = Instant::now();
    sys = None;
    let took = t0.elapsed();
    assert!(sys.is_none());
    assert!(took < Duration::from_millis(100), "disable took {took:?}");
    assert_eq!(RENDER_THREADS.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(thread_count(), before);
    let p = probe.0.lock().unwrap();
    assert!(p.2, "output dropped (socket/port closed)");
    assert!(p.1.iter().all(|b| *b == 0), "blackout sent before closing");
}
