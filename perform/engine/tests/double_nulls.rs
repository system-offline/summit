//! An instant double is the same signal as its source, sample for sample, with key lock off and on.
mod common;
use common::*;
use perform_engine::core::Msg;
use perform_engine::Command as C;

/// Decks 1 and 2 (doubled from 1 while it plays) summed, against twice deck 1: (null, level) in dB.
fn doubled(keylock: bool, pitch: f64, looped: bool, late: usize) -> (f64, f64) {
    let mut s = 1u32;
    let mut z = 0f32;
    let x: Vec<f32> = (0..secs(8.0))
        .flat_map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            z += 0.3 * (s as i32 as f32 / 2147483648.0 * 0.3 - z);
            [z, z]
        })
        .collect();
    let run = |double: bool| {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        let t = load(&mut h, 0, x.clone(), Some(120.0));
        for d in 0..2 {
            h.command(C::Volume { deck: d, value: 1.0 }).unwrap();
        }
        render(&mut c, 256);
        h.command(C::Keylock { deck: 0, on: keylock }).unwrap();
        h.command(C::Pitch { deck: 0, value: pitch }).unwrap();
        h.command(C::Play { deck: 0 }).unwrap();
        render(&mut c, 256 * (400 + late));
        if looped {
            // On the beat. (Of a loop off the grid the double is a copy to some −40 to −90 dB, as with LOOP IN / OUT before.)
            h.command(C::Quantize { deck: 0, on: true }).unwrap();
            h.command(C::Loop { deck: 0, beats: 1.0 }).unwrap();
            render(&mut c, 256 * 60);
        }
        if double {
            h.send(Msg::Double { deck: 1, from: 0, track: t.clone(), gen: 9 }).unwrap();
        }
        render(&mut c, 256 * 4);
        left(&render(&mut c, secs(2.5)))
    };
    let (one, two) = (run(false), run(true));
    let p: f64 = one.iter().map(|&a| 4.0 * (a as f64).powi(2)).sum();
    let q: f64 = two.iter().map(|&b| (b as f64).powi(2)).sum();
    let e: f64 = one.iter().zip(&two).map(|(&a, &b)| (b as f64 - 2.0 * a as f64).powi(2)).sum();
    (10.0 * (e / p).max(1e-20).log10(), 10.0 * (q / p).log10())
}

#[test]
fn a_double_is_the_same_signal() {
    let mut bad = vec![];
    for keylock in [false, true] {
        for pitch in [0.0, 0.3, 1.0, -0.6] {
            for (looped, late) in [(false, 0), (false, 13), (true, 5)] {
                let (null, level) = doubled(keylock, pitch, looped, late);
                println!("[double] key lock {keylock}, pitch {:+.1} %, loop {looped}: null {null:.1} dB, sum {level:+.2} dB", pitch * 8.0);
                if null > -90.0 {
                    bad.push((keylock, pitch, looped, null));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:.1?}");
}

/// The callback the double lands in (128 frames, thread CPU time): `-- --ignored --nocapture`.
#[test]
#[ignore]
fn cost() {
    let cpu = || {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
        ts.tv_sec as f64 * 1e6 + ts.tv_nsec as f64 * 1e-3
    };
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    let t = load(&mut h, 0, sine(220.0, 60.0, 0.5), Some(120.0));
    h.command(C::Keylock { deck: 0, on: true }).unwrap();
    h.command(C::Pitch { deck: 0, value: 0.4 }).unwrap();
    h.command(C::Play { deck: 0 }).unwrap();
    let mut out = [0f32; 256];
    let mut v: Vec<f64> = vec![];
    for i in 0..41u64 {
        h.command(C::Eject { deck: 1 }).unwrap();
        render(&mut c, 256 * 40 + 128 * (i as usize % 11));
        h.send(Msg::Double { deck: 1, from: 0, track: t.clone(), gen: 100 + i }).unwrap();
        let t0 = cpu();
        c.render(&mut out);
        v.push(cpu() - t0);
        h.collect_garbage();
    }
    v.sort_by(f64::total_cmp);
    println!("[double] the callback of a double: median {:.0} us, worst {:.0} us", v[20], v[40]);
}
