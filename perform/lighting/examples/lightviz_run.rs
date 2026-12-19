//! Localhost Art-Net run for LightViz (the research PoC, in Rust): plays a SoundSwitch-imported show on
//! the MAIN venue with a fake playhead (play 60 s → seek 120 s at +8 s → rate 1.06 at +14 s → stop
//! at +20 s), sending ArtDMX to 127.0.0.1:6454 and logging every sent frame as JSONL.
//! usage: lightviz_run <SoundSwitchVenues.bin> <track.ssfile> <sent.jsonl>
use std::io::Write;
use std::time::{Duration, Instant};

use perform_lighting::output::{artnet::ArtNet, DmxOutput};
use perform_lighting::{DeckInput, DeckSource, LightingSystem, MixInput, Settings};

struct Playhead {
    t0: Instant,
}
impl Playhead {
    fn state(&self) -> (f64, f64, bool) {
        let el = self.t0.elapsed().as_secs_f64();
        if el < 8.0 {
            (60.0 + el, 1.0, true)
        } else if el < 14.0 {
            (120.0 + (el - 8.0), 1.0, true)
        } else if el < 20.0 {
            (126.0 + (el - 14.0) * 1.06, 1.06, true)
        } else {
            (126.0 + 6.0 * 1.06, 1.06, false)
        }
    }
}
impl DeckSource for Playhead {
    fn read(&mut self) -> MixInput {
        let (pos, rate, playing) = self.state();
        let d = DeckInput { loaded: true, load_gen: 1, playing, position: pos, rate, volume: 1.0, bpm: 126.0, beat_offset: 0.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 0.0 }
    }
    fn now(&mut self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }
}

struct Logged {
    inner: ArtNet,
    log: std::io::BufWriter<std::fs::File>,
    t0: Instant,
}
impl DmxOutput for Logged {
    fn name(&self) -> String {
        self.inner.name()
    }
    fn send(&mut self, u: &[(u16, [u8; 512])]) -> Result<(), String> {
        let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        let mut j = serde_json::Map::new();
        j.insert("wall".into(), wall.into());
        j.insert("el".into(), self.t0.elapsed().as_secs_f64().into());
        for (n, d) in u {
            j.insert(format!("u{n}"), d.to_vec().into());
        }
        writeln!(self.log, "{}", serde_json::Value::Object(j)).unwrap();
        self.inner.send(u)
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let b = std::fs::read(&a[1]).unwrap();
    let venue = perform_lighting::soundswitch::venues::import(&b, "MAIN", &a[1]).unwrap();
    let show = perform_lighting::soundswitch::ssfile::import_file(std::path::Path::new(&a[2]), &venue, "goodtime", 126.0).unwrap();
    let t0 = Instant::now();
    let sys = LightingSystem::start(venue, Box::new(Playhead { t0 }), Settings::default()).unwrap();
    sys.load_show(0, Some(show), None);
    let log = std::io::BufWriter::new(std::fs::File::create(&a[3]).unwrap());
    sys.set_output_boxed(Some(Box::new(Logged { inner: ArtNet::new("127.0.0.1:6454").unwrap(), log, t0 })));
    for s in 0..20 {
        std::thread::sleep(Duration::from_secs(1));
        let st = sys.status();
        println!("{s:2}s pos={:.2} fps={:.1} render={:.0}µs light={:?} err={:?}", st.positions[0], st.fps, st.render_us, st.deck_light[0], st.output_error);
    }
    drop(sys);
    println!("done in {:.1}s", t0.elapsed().as_secs_f64());
}
