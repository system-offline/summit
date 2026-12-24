//! [perf] The key-lock stretcher computes its next block ahead of time, from input it is told before it
//! gets it (`Deck::stretch_ahead`): told right, wrong or nothing, what it plays is the same bit for bit.
#![cfg(feature = "keylock")]
mod common;
#[allow(dead_code)]
mod perf_rig;
use perf_rig::music;
use signalsmith_stretch::Stretch;

#[derive(Clone, Copy, PartialEq)]
enum Told {
    Nothing,
    Right,
    /// Now and then a wrong sample, a wrong block position, or a tempo that then changes.
    Wrong,
}

/// 4 s of `x` at `tempo` in `m`-frame calls.
fn play(x: &[f32], tempo: f64, semitones: f32, m: usize, told: Told) -> Vec<f32> {
    let mut st = Stretch::preset_default(2, 48000);
    st.set_transpose_factor_semitones(semitones, None);
    let mut head = 9600;
    st.seek(&x[..2 * head], tempo);
    let (mut frac, mut out, mut o) = (0.0f64, vec![], vec![0f32; 2 * m]);
    let mut seed = 7u32;
    let mut dice = |n: u32| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 16) % n
    };
    for k in 0..4 * 48000 / m {
        // (The tempo moves now and then, unannounced.)
        let tempo = if (k / 40) % 5 == 4 { tempo * 1.004 } else { tempo };
        let step = |frac: f64| ((frac + m as f64 * tempo) as usize, (frac + m as f64 * tempo).fract());
        let (n, f) = step(frac);
        frac = f;
        st.process(&x[2 * head..2 * (head + n)], &mut o);
        out.extend_from_slice(&o);
        head += n;
        let (true, Some(mut left)) = (told != Told::Nothing, st.frames_to_block()) else { continue };
        let calls = left / m + 1;
        let (mut f, mut input) = (frac, 0);
        while left >= m {
            let (n, g) = step(f);
            (f, input, left) = (g, input + n, left - m);
        }
        input += (left as f32 * step(f).0 as f32 / m as f32).round() as usize;
        if told == Told::Wrong && dice(12) == 0 {
            input += dice(3) as usize;
        }
        let Some((from, n)) = st.ahead_wanted(input, calls) else { continue };
        let mut buf = x[2 * (head + from)..2 * (head + from + n)].to_vec();
        if told == Told::Wrong && n > 0 && dice(3) == 0 {
            buf[dice(2 * n as u32) as usize] += 1e-3;
        }
        st.work_ahead(&buf, calls);
    }
    out
}

#[test]
fn working_ahead_never_changes_a_bit() {
    let (x, _) = music(5);
    for (tempo, semitones, m) in [(1.03, 0.0, 64), (1.0, 0.0, 64), (0.94, 0.0, 128), (1.03, 1.0, 64), (1.2, -3.0, 32), (1.0, 2.0, 64)] {
        let plain = play(&x, tempo, semitones, m, Told::Nothing);
        assert!(plain.iter().any(|v| v.abs() > 0.01), "it plays");
        for told in [Told::Right, Told::Wrong] {
            let y = play(&x, tempo, semitones, m, told);
            let same = plain.iter().zip(&y).all(|(a, b)| a.to_bits() == b.to_bits());
            assert!(same, "tempo {tempo}, {semitones} st, {m} frames, told {}: the output changed", if told == Told::Right { "right" } else { "wrong" });
        }
    }
}

/// Told right, no call is much more work than the others: the block due in it is already there.
#[test]
fn the_burst_is_gone() {
    if cfg!(debug_assertions) {
        return;
    }
    let (x, _) = music(5);
    let worst = |told: bool| {
        let mut st = Stretch::preset_default(2, 48000);
        st.seek(&x[..2 * 9600], 1.0);
        let (mut head, mut o, mut t) = (9600, vec![0f32; 128], vec![]);
        for _ in 0..3000 {
            let c0 = perf_rig::cpu_us();
            st.process(&x[2 * head..2 * (head + 64)], &mut o);
            head += 64;
            if let (true, Some(left)) = (told, st.frames_to_block()) {
                let calls = left / 64 + 1;
                if let Some((from, n)) = st.ahead_wanted(left, calls) {
                    st.work_ahead(&x[2 * (head + from)..2 * (head + from + n)], calls);
                }
            }
            t.push(perf_rig::cpu_us() - c0);
        }
        t.sort_by(|a, b| a.total_cmp(b));
        t[t.len() * 98 / 100] // (one call in 22.5 has the block)
    };
    let (burst, spread) = (worst(false), worst(true));
    println!("[perf] stretcher, 64-frame calls, p98: all at once {burst:.0} µs, worked ahead {spread:.0} µs");
    assert!(spread < 0.4 * burst, "the block isn't spread: {spread:.0} µs of {burst:.0}");
}
