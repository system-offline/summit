//! A robot DJ that loads real files into the whole engine, too fast and in the wrong moment: while another file is still
//! being read, onto a deck that plays, files that are no music, cut off or gone, doubles of a deck that isn't ready. When
//! things have settled, each deck has the file asked for last (or says why not), never waits for ever, and plays.
use perform_engine::engine::{Engine, OutputConfig};
use perform_engine::Command;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SR: u32 = 48_000;
const N: usize = 3;

fn env(k: &str) -> Option<u64> {
    std::env::var(k).ok().and_then(|s| s.parse().ok())
}

struct Rng(u64);
impl Rng {
    fn n(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n
    }
}

/// A 16-bit stereo WAV of `secs`, `cut` bytes missing at its end.
fn wav(path: &Path, sr: u32, secs: f64, cut: usize) {
    let n = (sr as f64 * secs) as u32;
    let mut b: Vec<u8> = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + 4 * n).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend([1u16, 2].iter().flat_map(|x| x.to_le_bytes()));
    b.extend(sr.to_le_bytes());
    b.extend((sr * 4).to_le_bytes());
    b.extend([4u16, 16].iter().flat_map(|x| x.to_le_bytes()));
    b.extend(b"data");
    b.extend((4 * n).to_le_bytes());
    for i in 0..n {
        let x = ((i as f64 * 220.0 * std::f64::consts::TAU / sr as f64).sin() * 3000.0) as i16;
        b.extend(x.to_le_bytes());
        b.extend(x.to_le_bytes());
    }
    b.truncate(b.len() - cut);
    std::fs::write(path, b).unwrap();
}

/// Name, and its length when it is music.
type Files = Vec<(PathBuf, Option<f64>)>;
struct Folder(PathBuf, Files);
impl Folder {
    fn new() -> Folder {
        let dir = std::env::temp_dir().join(format!("summit-robot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut f = Files::new();
        for (name, sr, secs) in [("short", SR, 20.0), ("long", SR, 300.0), ("cd", 44_100, 120.0), ("other", SR, 60.0)] {
            let p = dir.join(format!("{name}.wav"));
            wav(&p, sr, secs, 0);
            f.push((p, Some(secs)));
        }
        let text = dir.join("text.wav");
        std::fs::write(&text, "not music at all\n".repeat(400)).unwrap();
        let empty = dir.join("empty.mp3");
        std::fs::write(&empty, b"").unwrap();
        f.extend([(text, None), (empty, None), (dir.join("gone.flac"), None), (dir.clone(), None)]);
        Folder(dir, f)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy, Debug)]
enum Act {
    Load(u8, usize),
    Double(u8, u8),
    Play(u8),
    Pause(u8),
    Eject(u8),
    Hotcue(u8),
    Touch(u8, bool),
    Wait(u64),
}

fn script(seed: u64, files: usize) -> Vec<Act> {
    let mut r = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
    let n = 2 + r.n(7);
    (0..n)
        .map(|_| {
            let d = r.n(N) as u8;
            match r.n(16) {
                0..=6 => Act::Load(d, r.n(files)),
                7 | 8 => Act::Double(d, ((d as usize + 1 + r.n(N - 1)) % N) as u8),
                9 | 10 => Act::Play(d),
                11 => Act::Pause(d),
                12 => Act::Eject(d),
                13 => Act::Hotcue(d),
                14 => Act::Touch(d, r.n(2) == 0),
                _ => Act::Wait([1, 5, 20, 80][r.n(4)]),
            }
        })
        .collect()
}

fn play(e: &Engine, files: &Files, acts: &[Act]) -> Vec<(String, String)> {
    let mut bad = Vec::new();
    // What each deck should have: a file, nothing, or whatever (None).
    let mut want: [Option<Option<usize>>; N] = [None; N];
    for d in 0..N as u8 {
        let _ = e.command(Command::JogTouch { deck: d, down: false });
        let _ = e.command(Command::Pause { deck: d });
    }
    for a in acts {
        match *a {
            Act::Load(d, f) => {
                e.load(d, files[f].0.to_str().unwrap(), None).unwrap();
                want[d as usize] = Some(Some(f));
            }
            Act::Double(d, from) => {
                if e.instant_double(d, from).is_ok() {
                    want[d as usize] = want[from as usize];
                }
            }
            Act::Play(deck) => e.command(Command::Play { deck }).unwrap(),
            Act::Pause(deck) => e.command(Command::Pause { deck }).unwrap(),
            Act::Eject(deck) => {
                e.command(Command::Eject { deck }).unwrap();
                want[deck as usize] = Some(None);
            }
            Act::Hotcue(deck) => e.command(Command::Hotcue { deck, index: 0, action: perform_engine::HotcueAction::Trigger, seconds: None }).unwrap(),
            Act::Touch(deck, down) => e.command(Command::JogTouch { deck, down }).unwrap(),
            Act::Wait(ms) => std::thread::sleep(Duration::from_millis(ms)),
        }
    }
    for d in 0..N as u8 {
        let _ = e.command(Command::JogTouch { deck: d, down: false });
    }
    let t0 = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(30));
        let s = e.state();
        if s.decks.iter().take(N).all(|d| d.status != "loading") || t0.elapsed() > Duration::from_secs(8) {
            break;
        }
    }
    std::thread::sleep(Duration::from_millis(60));
    let s = e.state();
    for d in 0..N {
        let k = &s.decks[d];
        let tell = format!("deck {d}: status {}, path {:?}, error {:?}, duration {:.2}, position {:.2}, playing {}", k.status, k.path.as_deref().map(|p| p.rsplit('/').next().unwrap_or("")), k.error, k.duration, k.position, k.playing);
        if k.status == "loading" {
            bad.push(("a deck never waits for ever".into(), tell));
            continue;
        }
        match want[d] {
            Some(Some(f)) => {
                let (p, secs) = &files[f];
                if k.path.as_deref() != p.to_str() {
                    bad.push(("a deck has the file asked for last".into(), format!("wanted {p:?}; {tell}")));
                } else if let Some(secs) = secs {
                    if k.status != "ready" || (k.duration - secs).abs() > 0.1 {
                        bad.push(("a good file is ready, at its length".into(), format!("wanted {secs}; {tell}")));
                    }
                } else if k.status != "error" || k.error.as_deref().unwrap_or("").is_empty() {
                    bad.push(("a file that is no music says so".into(), tell));
                } else if k.playing {
                    bad.push(("a deck that says it failed doesn't play".into(), tell));
                }
            }
            Some(None) if k.playing || k.duration > 0.0 && k.status == "ready" => bad.push(("an ejected deck is empty".into(), tell)),
            _ => {}
        }
    }
    // Every deck that is ready plays when asked.
    let ready: Vec<usize> = (0..N).filter(|&d| s.decks[d].status == "ready" && s.decks[d].duration > 0.0).collect();
    for &d in &ready {
        e.command(Command::Seek { deck: d as u8, seconds: 1.0 }).unwrap();
        e.command(Command::Play { deck: d as u8 }).unwrap();
    }
    std::thread::sleep(Duration::from_millis(120));
    let s = e.state();
    for &d in &ready {
        let k = &s.decks[d];
        if !k.playing || !(1.0..3.0).contains(&k.position) {
            bad.push(("a deck that is ready plays".into(), format!("deck {d}: playing {}, position {:.3}, path {:?}", k.playing, k.position, k.path)));
        }
    }
    bad
}

fn hunt(from: u64, runs: u64) -> BTreeMap<String, (usize, u64, String)> {
    let folder = Folder::new();
    let files = &folder.1;
    let threads = env("ROBOT_THREADS").unwrap_or(4);
    let mut all = BTreeMap::new();
    std::thread::scope(|sc| {
        let jobs: Vec<_> = (0..threads)
            .map(|t| {
                sc.spawn(move || {
                    let e = Engine::new(OutputConfig::null(SR)).unwrap();
                    (from + t..from + runs).step_by(threads as usize).map(|seed| (seed, play(&e, files, &script(seed, files.len())))).collect::<Vec<_>>()
                })
            })
            .collect();
        for (seed, bad) in jobs.into_iter().flat_map(|j| j.join().unwrap()) {
            for (k, why) in bad {
                all.entry(k).or_insert((0, seed, why)).0 += 1;
            }
        }
    });
    all
}

fn tell(found: BTreeMap<String, (usize, u64, String)>) -> String {
    found.into_iter().map(|(k, (n, seed, why))| format!("{k}  [{n}, seed {seed}]\n    {why}\n    {:?}", script(seed, 8))).collect::<Vec<_>>().join("\n")
}

#[test]
fn every_deck_has_the_file_asked_for_last() {
    let found = hunt(1, 60);
    assert!(found.is_empty(), "{}", tell(found));
}

#[test]
#[ignore = "long: the hunt itself"]
fn a_long_night_of_loading() {
    let runs = env("ROBOT_RUNS").unwrap_or(400);
    let t0 = Instant::now();
    let found = hunt(env("ROBOT_FROM").unwrap_or(1000), runs);
    println!("[loads] {runs} sets in {:.1} s, {} kinds\n{}", t0.elapsed().as_secs_f64(), found.len(), tell(found));
}
