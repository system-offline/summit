//! The render, bit for bit: 1 / 4 / 8 decks with everything on, without key lock, and plain, over 4000
//! callbacks of moving controls. Any change to what the engine plays fails here, so it is noticed; if
//! it is meant, print the new values with `SUMMIT_BLESS=1 cargo test --profile fasttest -p
//! perform_engine --test render_identical -- --nocapture` and say why in the commit.
//! (Values are for Apple silicon; elsewhere the maths library may round differently.)
mod common;
#[allow(dead_code)]
mod perf_rig;
use perf_rig::*;

fn hash(decks: usize, l: Load) -> u64 {
    let mut rig = Rig::with(decks, l);
    let mut out = vec![0f32; 256];
    let mut h = 0xcbf29ce484222325u64;
    for _ in 0..4000 {
        rig.twiddle();
        rig.callback(&mut out);
        rig.gc();
        for x in &out {
            h = (h ^ x.to_bits() as u64).wrapping_mul(0x100000001b3);
        }
    }
    h
}

#[test]
#[cfg(all(target_arch = "aarch64", target_vendor = "apple"))]
fn the_render_is_bit_identical() {
    let plain = Load { limiter: false, ..FULL };
    let cases = [
        ("1 deck", 1, plain, 0xd8e63660f6503019u64),
        ("4 decks", 4, plain, 0x0e3c65a9753eefe0),
        ("8 decks", 8, plain, 0x7eb3dcc91569bf81),
        ("4 decks, no key lock", 4, Load { keylock: false, ..plain }, 0x8a8eaece48b017bc),
        ("2 decks, nothing moving, no FX", 2, Load { twiddle: false, fx: false, ..plain }, 0x3319d863da97f618),
        ("4 decks through the limiter", 4, FULL, 0x5952a6aae4cd5af4),
    ];
    let bless = std::env::var_os("SUMMIT_BLESS").is_some();
    let mut wrong = vec![];
    for (name, decks, l, want) in cases {
        let got = hash(decks, l);
        assert_eq!(got, hash(decks, l), "{name}: not repeatable");
        println!("[render] {name}: 0x{got:016x}");
        if got != want {
            wrong.push(format!("{name}: 0x{got:016x}, was 0x{want:016x}"));
        }
    }
    assert!(bless || wrong.is_empty(), "the sound changed:\n{}", wrong.join("\n"));
}
