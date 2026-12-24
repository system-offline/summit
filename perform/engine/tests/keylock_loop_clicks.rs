//! Loops under key lock on up to six decks: every pass is crossfaded, whatever frame the seam falls on
//! and wherever the loop lies between what is heard and what the stretcher has read. (A seam on the
//! last frame of a 64-frame chunk used to be spliced hard, and a loop set just ahead of the playhead, its
//! end already read, sent the read head back on every frame.)
mod common;
use common::*;
use perform_engine::Command as C;

#[test]
fn no_seam_clicks_on_any_deck() {
    let mut worst = (0f32, String::new());
    for decks in [1u8, 2, 3, 6] {
        for beats in [1.0, 0.25, 0.03125] {
            for p in [0.0, 0.3] {
                let (mut c, mut h) = core();
                unity_mixer(&mut h);
                for d in 0..decks {
                    load(&mut h, d, sine(61.0 + 23.7 * d as f64, 8.0, 0.14), Some(120.0));
                    for m in [
                        C::Volume { deck: d, value: 1.0 },
                        C::Keylock { deck: d, on: true },
                        C::Pitch { deck: d, value: p },
                        C::Seek { deck: d, seconds: 0.31 + 0.017 * d as f64 },
                        C::Play { deck: d },
                    ] {
                        h.command(m).unwrap();
                    }
                }
                render(&mut c, 256 * 200);
                for d in 0..decks {
                    h.command(C::Loop { deck: d, beats }).unwrap();
                }
                let y = left(&render(&mut c, 256 * 100));
                // 4th difference: a click; the tones themselves are below -140 dBFS here.
                let m = y.windows(5).map(|w| ((w[0] + w[4] - 4.0 * (w[1] + w[3]) + 6.0 * w[2]) / 16.0).abs()).fold(0f32, f32::max);
                if m > worst.0 {
                    worst = (m, format!("{decks} decks, {beats} beats, pitch {p}"));
                }
            }
        }
    }
    let db = 20.0 * worst.0.log10();
    println!("[click] loops under key lock: worst {db:.1} dBFS ({})", worst.1);
    assert!(db < -70.0, "{db:.1} dBFS: {}", worst.1);
}
