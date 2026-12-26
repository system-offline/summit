//! Track evaluation with the block rules: mask effects (`reveal`, `aperture`, `whites`) work on
//! the look underneath, `freeze` re-evaluates the tracks underneath at its frozen time, and a
//! Slow Accretion layer budget can gate cues. For shows without these, this is exactly the old
//! loop: each track's active cue overwrites the fixtures of its group (LTP).

use super::{coolness, kelvin_look, Caps, FreezeMode, Layer, LayerMask};
use crate::show::{eval_cue_masked, CompiledShow, Effect, Look};

/// Evaluate tracks `0..upto` for every fixture into `out` (fills dark first).
#[allow(clippy::too_many_arguments)]
pub(crate) fn eval_tracks(cs: &CompiledShow, groups: &[Vec<usize>], caps: &[Caps], t_ms: f64, beat: f64, out: &mut [Look], mask: LayerMask) {
    out.fill(Look::DARK);
    let t = cs.local_ms(t_ms);
    let upto = groups.len().min(cs.tracks.len());
    for ti in 0..upto {
        let fixtures = &groups[ti];
        if fixtures.is_empty() {
            continue;
        }
        let Some(c) = cs.active(ti, t) else { continue };
        if !mask.is_all() {
            let l = super::infer_layer(&c.cue);
            if (l == Layer::Strobe || l == Layer::Accent) && !mask.allows(l) {
                continue; // a gated accent is transparent: the look underneath shows
            }
        }
        let n = fixtures.len();
        match &c.cue.effect {
            Some(Effect::Freeze(fp)) => {
                let at_ms = cs.beat_offset_ms + fp.at * cs.ms_per_beat;
                let at_beat = fp.at;
                let centre = n / 2;
                for (j, &fi) in fixtures.iter().enumerate() {
                    if fi >= out.len() {
                        continue;
                    }
                    out[fi] = match fp.mode {
                        FreezeMode::Cut => Look::DARK,
                        FreezeMode::Single if j != centre => Look::DARK,
                        _ => {
                            let l = eval_fixture(cs, groups, caps, ti, fi, at_ms, at_beat, mask);
                            if fp.mode == FreezeMode::Single && l.intensity < 0.05 {
                                Look { color: kelvin_look(2700.0, caps.get(fi).copied().unwrap_or_default()), intensity: 0.2 }
                            } else {
                                l
                            }
                        }
                    };
                }
            }
            // [accents] an overlay: mixed into the look underneath, never a replacement
            Some(Effect::Accent(fx)) => {
                let x = ((t - c.start) / (c.end - c.start).max(1e-9)) as f32;
                for (j, &fi) in fixtures.iter().enumerate() {
                    if fi < out.len() {
                        out[fi] = crate::accents::fx::apply(fx, &c.cue, out[fi], x, beat, j, n, None);
                    }
                }
            }
            Some(e) if e.is_mask() => {
                for (j, &fi) in fixtures.iter().enumerate() {
                    if fi >= out.len() {
                        continue;
                    }
                    let bare = out[fi].intensity <= 0.001 && !covered(cs, groups, ti, fi, t);
                    out[fi] = apply_mask(cs, c, e, out[fi], bare, t, beat, j, n, caps.get(fi).copied().unwrap_or_default(), mask);
                }
            }
            _ => {
                for (j, &fi) in fixtures.iter().enumerate() {
                    if fi < out.len() {
                        let (j, n) = place(c, caps, fi, j, n);
                        out[fi] = eval_cue_masked(c, t, beat, j, n, mask);
                    }
                }
            }
        }
    }
    if !mask.allows(Layer::Colour) {
        for (fi, l) in out.iter_mut().enumerate() {
            if l.intensity > 0.0 {
                l.color = kelvin_look(4000.0 + 1500.0 * coolness(&l.color), caps.get(fi).copied().unwrap_or_default());
            }
        }
    }
}

/// Does any track under `upto` have a look (not a mask) on fixture `fi` right now, lit or not?
fn covered(cs: &CompiledShow, groups: &[Vec<usize>], upto: usize, fi: usize, t: f64) -> bool {
    (0..upto.min(groups.len())).any(|ti| groups[ti].contains(&fi) && cs.active(ti, t).is_some_and(|c| !c.cue.effect.as_ref().is_some_and(|e| e.is_mask() || matches!(e, Effect::Accent(_)))))
}

#[allow(clippy::too_many_arguments)]
fn apply_mask(cs: &CompiledShow, c: &crate::show::CCue, e: &Effect, under: Look, bare: bool, t: f64, beat: f64, j: usize, n: usize, caps: Caps, mask: LayerMask) -> Look {
    let _ = cs;
    match e {
        Effect::Whites(w) => {
            if under.intensity <= 0.0 {
                return under;
            }
            let k = w.kelvin_for(&under.color);
            // the cue's own envelope / intensity scale the effect's depth (fades in and out)
            let own = eval_cue_masked(c, t, beat, j, n, mask);
            let depth = own.intensity.clamp(0.0, 1.0);
            let wc = kelvin_look(k, caps);
            let mut col = under.color;
            for i in 0..6 {
                col[i] += (wc[i] - col[i]) * depth;
            }
            Look { color: col, intensity: under.intensity }
        }
        // [blocks2] Timbre Light: curves texture the look underneath (grain, temperature, level)
        Effect::Envelope(ep) => {
            let own = eval_cue_masked(c, t, beat, j, n, mask);
            crate::blocks2::envelope_mask(ep, under, own.intensity, t, (t - c.bo) / c.mpb.max(1e-9), j, caps)
        }
        _ => {
            // reveal / aperture: scale what's underneath, or show the cue's own colour where no cue is (a
            // dark moment of the look underneath stays dark: it flashed the mask's white between the moves)
            let own = eval_cue_masked(c, t, beat, j, n, mask);
            if !bare {
                let x = ((t - c.start) / (c.end - c.start).max(1e-9)).clamp(0.0, 1.0) as f32;
                let (m, g) = match e {
                    Effect::Reveal(r) => (super::reveal_level(r, x, j, n), 1.0),
                    Effect::Aperture(a) => super::aperture_level(a, x, (c.end - t) / c.mpb.max(1e-9), j, n),
                    _ => (1.0, 1.0),
                };
                Look { color: under.color, intensity: (under.intensity * m * g).min(1.0) }
            } else {
                own
            }
        }
    }
}

/// [restraint] A held-back build goes by stage position, everything else by place in the group.
fn place(c: &crate::show::CCue, caps: &[Caps], fi: usize, j: usize, n: usize) -> (usize, usize) {
    match &c.cue.effect {
        Some(Effect::Build(bp)) => crate::build::place(bp, caps.get(fi).and_then(|c| c.stage), j, n),
        _ => (j, n),
    }
}

/// One fixture through tracks `0..upto` (the frozen look under a `freeze` cue).
#[allow(clippy::too_many_arguments)]
pub(crate) fn eval_fixture(cs: &CompiledShow, groups: &[Vec<usize>], caps: &[Caps], upto: usize, fi: usize, t_ms: f64, beat: f64, mask: LayerMask) -> Look {
    let t = cs.local_ms(t_ms);
    let mut out = Look::DARK;
    for ti in 0..upto.min(groups.len()) {
        let Some(j) = groups[ti].iter().position(|&x| x == fi) else { continue };
        let n = groups[ti].len();
        let Some(c) = cs.active(ti, t) else { continue };
        match &c.cue.effect {
            Some(Effect::Freeze(_)) => {} // nested freezes: keep what's underneath
            Some(Effect::Accent(fx)) => out = crate::accents::fx::apply(fx, &c.cue, out, ((t - c.start) / (c.end - c.start).max(1e-9)) as f32, beat, j, n, None), // [accents]
            Some(e) if e.is_mask() => out = apply_mask(cs, c, e, out, out.intensity <= 0.001 && !covered(cs, groups, ti, fi, t), t, beat, j, n, caps.get(fi).copied().unwrap_or_default(), mask),
            _ => {
                let (j, n) = place(c, caps, fi, j, n);
                out = eval_cue_masked(c, t, beat, j, n, mask)
            }
        }
    }
    out
}
