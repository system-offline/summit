//! [accents] Synthetic accent sets with the analysis layer's shape: for tests, the evidence
//! renders, and as a stand-in until the analysis branch detects accents itself.

use super::data::{Accent, AccentSet, Band, GroupInfo, Kind};
use crate::analysis::Analysis;
use crate::show::SectionKind;

fn h01(a: u64, b: u64) -> f32 {
    let mut x = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

fn accent(t_ms: f64, dur_ms: f64, kind: Kind, strength: f32, phase: f32, band: Band, pc: Option<u8>, group: i32, si: usize) -> Accent {
    let ph = phase.rem_euclid(1.0);
    // landing kinds carry their length as the lead-in before `t_ms`
    let (dur_ms, lead_ms) = if kind.lands() { (0.0, dur_ms) } else { (dur_ms, 0.0) };
    Accent { t_ms, dur_ms, lead_ms, kind, strength, confidence: 0.9, beat_phase: ph, offbeat: ph > 0.12 && ph < 0.88, band, pitch_class: pc, group, section_idx: si as i32 }
}

/// "Off-beat stabs": the stand-in for a track like Nimino's "I Only Smoke When I Drink".
///
/// - group 0: a synth stab on the "a" of 1 and the "and" of 3 of every bar (beat positions 0.75
///   and 2.5), two pitches, from the first groove to the end of the last drop, each a few ms off
///   the 16th grid (played, not programmed);
/// - group 1: a vocal chop on the "and" of 4 every second bar in the drops;
/// - one-offs: a silence gap on the last beat before each drop, the snare roll's final hit just
///   before it, a riser peak and an impact on the drop, a reverse swell and a sub drop into each
///   break, an orchestral hit and a glitch stutter in the second drop, a vocal shout in the
///   first, and a tape stop at the end.
pub fn offbeat_stabs(a: &Analysis, seed: u64) -> AccentSet {
    let mpb = a.beat_period() * 1000.0;
    // beat 0 of the show: the first downbeat
    let b0 = a.beat_offset_ms;
    let at = |beat: f64| b0 + beat * mpb;
    let bar_of = |s: f64| (((s * 1000.0 - b0) / (4.0 * mpb)).round()) as i64;
    let mut v: Vec<Accent> = vec![];
    let mut drops = 0;
    for (si, s) in a.sections.iter().enumerate() {
        let (bar_a, bar_b) = (bar_of(s.start), bar_of(s.end));
        let groove = matches!(s.kind, SectionKind::Verse | SectionKind::Drop | SectionKind::Chorus | SectionKind::Bridge);
        if groove {
            for bar in bar_a..bar_b {
                for (k, pos) in [0.75f64, 2.5].iter().enumerate() {
                    let id = (bar as u64) * 2 + k as u64;
                    // 4–12 ms late, like a played part
                    let late = 4.0 + 8.0 * h01(seed, id) as f64;
                    let strength = 0.6 + 0.35 * h01(seed ^ 0x51, id);
                    let pc = if (bar + k as i64) % 2 == 0 { 9 } else { 4 };
                    v.push(accent(at(bar as f64 * 4.0 + pos) + late, 140.0, Kind::Stab, strength, *pos as f32, Band::High, Some(pc), 0, si));
                }
            }
        }
        if matches!(s.kind, SectionKind::Drop | SectionKind::Chorus) {
            drops += 1;
            for bar in (bar_a..bar_b).step_by(2) {
                v.push(accent(at(bar as f64 * 4.0 + 3.5) + 6.0, 180.0, Kind::Vocal, 0.55 + 0.2 * h01(seed ^ 0x77, bar as u64), 0.5, Band::Mid, None, 1, si));
            }
            let d = bar_a as f64 * 4.0;
            v.push(accent(at(d - 1.0), mpb, Kind::Silence, 0.9, 0.0, Band::Full, None, -1, si));
            v.push(accent(at(d - 1.25), 2.0 * mpb, Kind::RollEnd, 0.85, 0.75, Band::Mid, None, -1, si));
            v.push(accent(at(d), 8.0 * mpb, Kind::RiserPeak, 0.8, 0.0, Band::High, None, -1, si));
            v.push(accent(at(d), 400.0, Kind::Impact, 0.95, 0.0, Band::Full, None, -1, si));
            if drops == 1 && bar_b - bar_a >= 6 {
                v.push(accent(at(d + 4.0 * 4.0 + 1.5) + 9.0, 260.0, Kind::Vocal, 0.9, 0.5, Band::Mid, None, -1, si));
            }
            if drops == 2 && bar_b - bar_a >= 6 {
                v.push(accent(at(d + 2.0 * 4.0 + 1.25), 500.0, Kind::OrchHit, 0.9, 0.25, Band::Mid, Some(2), -1, si));
                v.push(accent(at(d + 5.0 * 4.0 + 2.0), 2.0 * mpb, Kind::Glitch, 0.8, 0.0, Band::Full, None, -1, si));
            }
        }
        if s.kind == SectionKind::Break {
            let d = bar_a as f64 * 4.0;
            v.push(accent(at(d), 2.0 * mpb, Kind::Swell, 0.75, 0.0, Band::High, None, -1, si));
            v.push(accent(at(d + 8.0), 4.0 * mpb, Kind::BassOut, 0.7, 0.0, Band::Low, None, -1, si));
            v.push(accent(at(d) + 15.0, 2.0 * mpb, Kind::SubDrop, 0.8, 0.0, Band::Low, None, -1, si));
        }
        if s.kind == SectionKind::Outro {
            let d = bar_b as f64 * 4.0;
            v.push(accent(at(d - 2.0), 2.0 * mpb, Kind::TapeStop, 0.85, 0.0, Band::Full, None, -1, si));
        }
    }
    let groups = vec![GroupInfo { id: 0, kind: Kind::Stab, label: String::new(), count: 0 }, GroupInfo { id: 1, kind: Kind::Vocal, label: String::new(), count: 0 }];
    AccentSet { source: "fixture:offbeat_stabs".into(), accents: v, groups }.normalise()
}

/// Only the signature stabs of `offbeat_stabs` (the simplest case: one recurring sound).
pub fn stabs_only(a: &Analysis, seed: u64) -> AccentSet {
    let mut s = offbeat_stabs(a, seed);
    s.accents.retain(|x| x.group == 0);
    s.source = "fixture:stabs_only".into();
    s.normalise()
}

/// A stress set: an accent every 16th for the whole track, all one group (strobe soup if the
/// caps failed).
pub fn dense(a: &Analysis) -> AccentSet {
    let mpb = a.beat_period() * 1000.0;
    let n = (a.duration * 1000.0 / (mpb / 4.0)) as usize;
    let v = (0..n).map(|i| accent(a.beat_offset_ms + i as f64 * mpb / 4.0, 60.0, Kind::Stab, 0.5 + 0.5 * h01(3, i as u64), (i % 4) as f32 * 0.25, Band::Mid, None, 0, 0)).collect();
    AccentSet { source: "fixture:dense".into(), accents: v, groups: vec![] }.normalise()
}
