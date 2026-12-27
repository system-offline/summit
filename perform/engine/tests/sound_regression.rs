//! [perf] Sound regression: fingerprints of renders through every beat FX type, every colour FX,
//! stems (mutes, levels, stem FX), key lock (tempo + key shift) and plain varispeed, against a
//! blessed baseline (tests/fixtures/sound_regression.json). Optimisations must not change the
//! sound silently:
//! - bit-exact: the render's FNV-1a hash matches; otherwise
//! - within tolerance: every 10 ms window's RMS (per channel) within 0.01 dB of the baseline,
//!   windows under −120 dBFS ignored (flush-to-zero only touches values under −758 dBFS).
//! Re-bless after an intended change: `SUMMIT_BLESS=1 cargo test --profile fasttest -p perform_engine --test sound_regression`.
mod common;
mod perf_rig;
use std::collections::BTreeMap;
use std::sync::Arc;

use common::*;
use perf_rig::music;
use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::fx::{ColourKind, FxKind, MASTER, PART_DRUMS, PART_VOCALS};
use perform_engine::stems::{StemAction, StemSet};
use perform_engine::Command;

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sound_regression.json");

struct Case {
    name: String,
    cmds: Vec<Command>,
    stems: bool,
}

fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    for k in FxKind::ALL {
        v.push(Case {
            name: format!("beatfx_{k:?}"),
            cmds: vec![
                Command::FxSelect { unit: 0, kind: k },
                Command::FxChannel { unit: 0, channel: MASTER },
                Command::FxDepth { unit: 0, value: 0.7 },
                Command::FxOn { unit: 0, on: true },
            ],
            stems: false,
        });
    }
    for k in ColourKind::ALL {
        v.push(Case { name: format!("colour_{k:?}"), cmds: vec![Command::ColourSelect { kind: k }, Command::Colour { deck: 0, value: 0.8 }], stems: false });
    }
    v.push(Case {
        name: "stems_mutes_levels_stemfx".into(),
        cmds: vec![
            Command::Stem { deck: 0, stem: 0, action: StemAction::Off, level: None },
            Command::Stem { deck: 0, stem: 2, action: StemAction::On, level: Some(0.5) },
            Command::FxSelect { unit: 1, kind: FxKind::Echo },
            Command::FxChannel { unit: 1, channel: 0 },
            Command::FxPart { unit: 1, part: PART_DRUMS },
            Command::FxOn { unit: 1, on: true },
        ],
        stems: true,
    });
    v.push(Case {
        name: "keylock_tempo_keyshift_stemfx".into(),
        cmds: vec![
            Command::PitchRange { deck: 0, percent: 8.0 },
            Command::Keylock { deck: 0, on: true },
            Command::Pitch { deck: 0, value: 0.04 },
            Command::KeyShift { deck: 0, semitones: -2.0 },
            Command::FxSelect { unit: 2, kind: FxKind::Roll },
            Command::FxChannel { unit: 2, channel: 0 },
            Command::FxPart { unit: 2, part: PART_VOCALS },
            Command::FxOn { unit: 2, on: true },
        ],
        stems: true,
    });
    v.push(Case {
        name: "varispeed_pitch".into(),
        cmds: vec![Command::PitchRange { deck: 0, percent: 8.0 }, Command::Pitch { deck: 0, value: -0.06 }],
        stems: false,
    });
    v.push(Case {
        name: "eq_filter_mixer".into(),
        cmds: vec![
            Command::Eq { deck: 0, band: perform_engine::EqBand::Low, value: 0.2 },
            Command::Eq { deck: 0, band: perform_engine::EqBand::High, value: 0.9 },
            Command::Filter { deck: 0, value: 0.3 },
            Command::Volume { deck: 0, value: 0.7 },
        ],
        stems: false,
    });
    v
}

/// Render one case: 1.5 s, deck 1 playing pseudo-music; returns the output after 0.25 s.
pub fn render_case(c: &Case, ftz: bool) -> Vec<f32> {
    let (mut core, mut h): (Core, CoreHandle) = common::core();
    core.set_flush_to_zero(ftz);
    unity_mixer(&mut h);
    let (mix, st) = music(11);
    load(&mut h, 0, mix, Some(126.0));
    render(&mut core, 256);
    if c.stems {
        let set = Arc::new(StemSet::from_f32([&st[0], &st[1], &st[2]], SR, "t"));
        h.send(Msg::Stems { deck: 0, gen: 1, set }).unwrap();
        render(&mut core, 256);
    }
    for cmd in &c.cmds {
        h.command(*cmd).unwrap();
    }
    h.command(Command::Play { deck: 0 }).unwrap();
    let out = render(&mut core, secs(1.5));
    out[2 * secs(0.25)..].to_vec()
}

fn fnv(x: &[f32]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for v in x {
        for b in v.to_bits().to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    format!("{h:016x}")
}

fn windows_db(x: &[f32]) -> Vec<[f32; 2]> {
    let w = secs(0.01);
    x.chunks(2 * w)
        .map(|c| {
            let mut s = [0f64; 2];
            for f in c.chunks(2) {
                s[0] += (f[0] as f64).powi(2);
                s[1] += (f[1] as f64).powi(2);
            }
            let n = (c.len() / 2).max(1) as f64;
            [(10.0 * (s[0] / n).max(1e-30).log10()) as f32, (10.0 * (s[1] / n).max(1e-30).log10()) as f32]
        })
        .collect()
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Print {
    hash: String,
    rms_db: Vec<[f32; 2]>,
}

#[test]
fn sound_matches_the_blessed_baseline() {
    let bless = std::env::var_os("SUMMIT_BLESS").is_some();
    let mut got = BTreeMap::new();
    for c in cases() {
        // The baseline is the IEEE path (flush-to-zero off): the engine's default (on) must match it.
        let x = render_case(&c, !bless);
        got.insert(c.name.clone(), Print { hash: fnv(&x), rms_db: windows_db(&x) });
    }
    if bless {
        std::fs::write(FIXTURE, serde_json::to_string(&got).unwrap()).unwrap();
        println!("[perf] blessed {} cases into {FIXTURE}", got.len());
        return;
    }
    let base: BTreeMap<String, Print> = serde_json::from_str(&std::fs::read_to_string(FIXTURE).expect("baseline")).unwrap();
    let mut exact = 0;
    let mut worst = (String::new(), 0f32);
    for (name, p) in &got {
        let b = base.get(name).unwrap_or_else(|| panic!("no baseline for {name}: re-bless"));
        if b.hash == p.hash {
            exact += 1;
            continue;
        }
        assert_eq!(b.rms_db.len(), p.rms_db.len(), "{name}: length");
        for (i, (x, y)) in p.rms_db.iter().zip(&b.rms_db).enumerate() {
            for ch in 0..2 {
                if y[ch] < -120.0 && x[ch] < -120.0 {
                    continue;
                }
                let d = (x[ch] - y[ch]).abs();
                if d > worst.1 {
                    worst = (format!("{name} window {i} ch {ch}"), d);
                }
            }
        }
    }
    println!("[perf] sound regression: {exact}/{} bit-exact, worst window deviation {:.5} dB ({})", got.len(), worst.1, worst.0);
    assert!(worst.1 < 0.01, "sound changed: {:.4} dB at {}", worst.1, worst.0);
}
