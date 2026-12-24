//! The data-driven DJControl MIX map behaves exactly like the hand-written `midi::Mapper` it
//! replaced: same commands, same "why" notes, same LED bytes, same shift/vinyl state, over
//! hundreds of thousands of random messages (every status/data1 the controller can send plus
//! noise, running status, note-offs, split packets) and random engine states.
use perform_engine::controller::Runner;
use perform_engine::midi::Mapper;
use perform_engine::state::Snapshot;
use perform_engine::Command;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.below(v.len() as u64) as usize]
    }
}

fn snap() -> Snapshot {
    let mut s = Snapshot::default();
    for d in s.decks.iter_mut() {
        d.hotcues = [f64::NAN; 8];
        d.volume = 1.0;
        d.eq = [0.5; 3];
        d.filter = 0.5;
        d.pitch_range = 8.0;
        d.rate = 1.0;
        d.loop_start = f64::NAN;
        d.loop_end = f64::NAN;
    }
    s.crossfader = 0.5;
    s.master_volume = 0.8;
    s.headphone_volume = 0.8;
    s.cue_mix = 0.5;
    s
}

fn mutate(r: &mut Rng, s: &mut Snapshot) {
    let d = r.below(2) as usize;
    let ds = &mut s.decks[d];
    match r.below(12) {
        0 => ds.playing = !ds.playing,
        1 => ds.pfl = !ds.pfl,
        2 => ds.keylock = !ds.keylock,
        3 => ds.synced = !ds.synced,
        4 => ds.hotcues[r.below(8) as usize] = if r.below(2) == 0 { f64::NAN } else { 1.5 },
        5 => ds.loop_beats = r.pick(&[0.0, 1.0, 2.0, 4.0, 8.0, 16.0]),
        6 => ds.pitch = r.below(201) as f64 / 100.0 - 1.0,
        7 => ds.volume = r.below(128) as f64 / 127.0,
        8 => {
            ds.loaded = r.below(2) == 0;
            ds.position = r.pick(&[0.0, 0.01, 3.0]);
            ds.cue_point = r.pick(&[0.0, 3.0]);
        }
        9 => s.split = !s.split,
        10 => s.crossfader = r.below(128) as f64 / 127.0,
        _ => ds.filter = r.below(128) as f64 / 127.0,
    }
}

fn message(r: &mut Rng) -> Vec<u8> {
    // Statuses the DJControl sends (and their note-offs), plus others for the fallbacks.
    let statuses = [
        0x90, 0x91, 0x92, 0x94, 0x95, 0x96, 0x97, 0x80, 0x81, 0x82, 0x84, 0x85, 0x86, 0x87, 0xB0, 0xB1, 0xB2, 0xB4,
        0xB5, 0x93, 0xB3, 0xB6, 0x9F, 0xE1, 0xC1, 0xA1,
    ];
    let st = r.pick(&statuses);
    let d1s = [
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x10, 0x11, 0x13, 0x20, 0x23, 0x28,
        0x30, 0x31, 0x32, 0x33, 0x34, 0x7F, 0x45,
    ];
    let d1 = r.pick(&d1s);
    let d2 = match r.below(6) {
        0 => 0,
        1 => 0x7F,
        2 => 0x01,
        3 => 0x40,
        _ => r.below(128) as u8,
    };
    if st & 0xF0 == 0xC0 {
        vec![st, d1]
    } else {
        vec![st, d1, d2]
    }
}

#[test]
fn runner_matches_mapper() {
    for seed in 1..=40u64 {
        let mut r = Rng(0x9E37_79B9_7F4A_7C15 ^ seed.wrapping_mul(0x1234_5678_9ABC));
        let mut old = Mapper::new();
        let mut new = Runner::new();
        let mut s = snap();
        let mut total = 0;
        for step in 0..8000 {
            if r.below(5) == 0 {
                mutate(&mut r, &mut s);
            }
            if r.below(200) == 0 {
                let c = r.pick(&[
                    Command::Volume { deck: 0, value: 0.3 },
                    Command::Pitch { deck: 1, value: 0.2 },
                    Command::Crossfader { value: 0.9 },
                    Command::Sync { deck: 0 },
                    Command::Filter { deck: 1, value: 0.1 },
                ]);
                old.note_external(&c);
                new.note_external(&c);
            }
            if r.below(1500) == 0 {
                old.reset_connection();
                new.reset_connection();
            }
            // A burst: sometimes running status (drop the status byte), sometimes split.
            let mut bytes = message(&mut r);
            if r.below(4) == 0 {
                let m2 = message(&mut r);
                if m2[0] == bytes[0] {
                    bytes.extend_from_slice(&m2[1..]);
                } else {
                    bytes.extend_from_slice(&m2);
                }
            }
            if r.below(30) == 0 {
                bytes.insert(1, 0xF8); // realtime in the middle
            }
            let cut = if r.below(5) == 0 { r.below(bytes.len() as u64) as usize } else { bytes.len() };
            let a = [old.feed(&bytes[..cut], &s), old.feed(&bytes[cut..], &s)].concat();
            let b = [new.feed(&bytes[..cut], &s), new.feed(&bytes[cut..], &s)].concat();
            // [units] The old one left the platter held when vinyl mode was switched off under the hand; now every
            // press that went out is let go.
            let let_go = |c: &Command| matches!(c, Command::JogTouch { down: false, .. } | Command::Cue { down: false, .. });
            if a != b && b.iter().filter(|c| !a.contains(c)).all(let_go) && a.iter().all(|c| b.contains(c)) {
                continue;
            }
            assert_eq!(a, b, "seed {seed} step {step}: {bytes:02X?}");
            let (la, lb) = (old.log.back(), new.log.back());
            if let (Some(la), Some(lb)) = (la, lb) {
                assert_eq!(la.bytes, lb.bytes, "seed {seed} step {step}");
                assert_eq!(la.note, lb.note, "seed {seed} step {step}: {bytes:02X?}");
                assert_eq!(la.command, lb.command);
            }
            assert_eq!(old.log.len(), new.log.len());
            assert_eq!((old.shift, old.vinyl), (new.shift, new.vinyl), "seed {seed} step {step}");
            if r.below(10) == 0 {
                let force = r.below(20) == 0;
                assert_eq!(old.led_updates(&s, force), new.led_updates(&s, force), "LEDs, seed {seed} step {step}");
            }
            total += a.len();
        }
        assert!(total > 400, "the fuzz produced commands ({total})");
    }
}

#[test]
fn full_led_refresh_is_identical() {
    let mut r = Rng(7);
    let mut s = snap();
    let old = Mapper::new();
    let new = Runner::new();
    for _ in 0..2000 {
        mutate(&mut r, &mut s);
        assert_eq!(old.leds(&s), new.leds(&s));
    }
}
