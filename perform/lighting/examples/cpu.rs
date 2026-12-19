//! CPU cost of lighting on vs off (process CPU time over a window, getrusage).
//! usage: cpu <SoundSwitchVenues.bin> [seconds]
use std::time::{Duration, Instant};

use perform_lighting::output::artnet::ArtNet;
use perform_lighting::{DeckInput, DeckSource, LightingSystem, MixInput, Settings};

fn cpu_s() -> f64 {
    let mut r: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut r) };
    let tv = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 * 1e-6;
    tv(r.ru_utime) + tv(r.ru_stime)
}

struct Fake(Instant);
impl DeckSource for Fake {
    fn read(&mut self) -> MixInput {
        let t = self.0.elapsed().as_secs_f64();
        let d = |p: f64| DeckInput { loaded: true, load_gen: 1, playing: true, position: p, rate: 1.0, volume: 1.0, bpm: 126.0, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        MixInput { decks: perform_lighting::render::pad2([d(t), d(t + 30.0)]), crossfader: 0.5, published_at: 0.0 }
    }
    fn now(&mut self) -> f64 {
        self.0.elapsed().as_secs_f64()
    }
}

fn measure(label: &str, secs: f64) {
    let (w0, c0) = (Instant::now(), cpu_s());
    std::thread::sleep(Duration::from_secs_f64(secs));
    let (w, c) = (w0.elapsed().as_secs_f64(), cpu_s() - c0);
    println!("{label:44} cpu {:7.3} ms/s = {:.3} % of one core", c / w * 1000.0, c / w * 100.0);
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let secs: f64 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(5.0);
    let b = std::fs::read(&a[1]).unwrap();
    let venue = perform_lighting::soundswitch::venues::import(&b, "MAIN", &a[1]).unwrap();
    measure("off (never enabled)", secs);
    let sys = LightingSystem::start(venue.clone(), Box::new(Fake(Instant::now())), Settings::default()).unwrap();
    measure("on: 2 decks autoloop, no output", secs);
    // Art-Net to a closed local port (nothing listens): measures the send path without reaching anything
    sys.set_output_boxed(Some(Box::new(ArtNet::new("127.0.0.1:9").unwrap())));
    measure("on: 2 decks autoloop, Art-Net (2 universes)", secs);
    println!("render+send per frame: {:.1} µs, fps {:.1}", sys.status().render_us, sys.status().fps);
    // live layer busy: a manual build (chase, strobe ramp, movement) + a colour override + a scene
    use perform_lighting::live::{LiveCmd, Override, OverrideKind};
    sys.send(LiveCmd::Press(Override::new("b", OverrideKind::Build { bars: 0, until_drop: false, manual: true, params: Default::default() })));
    sys.send(LiveCmd::Press(Override::new("c", OverrideKind::Color { color: perform_lighting::show::Color::rgb(0, 0, 255) })));
    sys.send(LiveCmd::SceneGo { scene: perform_lighting::Scene::solid("s", "S", "all", perform_lighting::show::Color::rgb(255, 0, 0), 1.0), fade_ms: 0.0 });
    measure("on: + build, colour override, scene (live)", secs);
    println!("render+send per frame: {:.1} µs, fps {:.1}", sys.status().render_us, sys.status().fps);
    drop(sys);
    measure("off again (disabled)", secs);
}
