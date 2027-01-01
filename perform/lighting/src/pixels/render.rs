//! Renderer side of pixel bars: per-deck cell evaluation, deck mix, live overrides on whole bars,
//! live triggers on top, and the per-cell DMX look. Owned by `render::Renderer` (`px` field);
//! everything early-outs when the venue has no pixel fixtures and nothing pixel is playing.

use super::effects::{self, Ctx, Frame, Px};
use super::live::PxLive;
use super::{emitted_to_look, summarize, PixelMap};
use crate::render::{PreparedShow, DECKS};
use crate::show::{Effect, Look};
use crate::venue::Venue;

/// Virtual rows single-cell fixtures sample their column with.
const VROWS: usize = 16;

pub struct RenderPx {
    pub map: PixelMap,
    deck_cells: [Vec<Look>; DECKS],
    deck_px: [bool; DECKS],
    /// Final per-cell looks (pixel fixtures, `map.range(fi)`), valid when `!uniform`.
    pub cells: Vec<Look>,
    /// True = no per-cell content this frame: every cell shows its fixture's look.
    pub uniform: bool,
    pre: Vec<Look>,
    claimed: Vec<bool>,
    frame: Box<Frame>,
    /// Per deck: (PreparedShow address, has pixel content) so the check runs once per show.
    cache: [(usize, bool); DECKS],
    pub live: PxLive,
    /// y of every cell (0..1 along its bar), same layout as `cells`.
    cell_y: Vec<f32>,
    /// [accents] single-cell fixtures whose look a pixel cue rewrote this frame (the accent
    /// overlay is mixed in again on top).
    repx: Vec<bool>,
}

fn show_has_px(show: &PreparedShow, map: &PixelMap) -> bool {
    show.compiled.show.tracks.iter().flat_map(|t| &t.cues).any(|c| match &c.effect {
        Some(Effect::Pixel(_)) | Some(Effect::Motion(_)) => true, // [motion]
        Some(Effect::Build(_)) | Some(Effect::Accent(_)) => map.has_pixels(), // [accents]
        _ => false,
    })
}

impl RenderPx {
    pub fn new(venue: &Venue) -> RenderPx {
        let map = PixelMap::new(venue);
        let n = venue.fixtures.len();
        let mut cell_y = vec![0.0; map.ncells];
        for (fi, _) in venue.fixtures.iter().enumerate() {
            let r = map.range(fi);
            let nc = r.len();
            for (k, i) in r.enumerate() {
                cell_y[i] = (k as f32 + 0.5) / nc as f32;
            }
        }
        RenderPx {
            deck_cells: std::array::from_fn(|_| vec![Look::DARK; map.ncells]),
            deck_px: [false; DECKS],
            cells: vec![Look::DARK; map.ncells],
            uniform: true,
            pre: vec![Look::DARK; n],
            claimed: vec![false; n],
            frame: Box::new(Frame::blank()),
            cache: [(0, false); DECKS],
            live: PxLive::default(),
            cell_y,
            repx: vec![false; n],
            map,
        }
    }

    /// Re-resolve against a changed venue (keeps nothing: triggers are short-lived).
    pub fn rebind(&mut self, venue: &Venue) {
        *self = RenderPx::new(venue);
    }

    /// A deck has no show / autoloop this frame.
    pub fn deck_idle(&mut self, i: usize) {
        self.deck_px[i] = false;
    }

    /// After the deck's show was evaluated into `looks` (fixture level): per-cell content for
    /// pixel fixtures under pixel / Build cues, and column samples for single-cell fixtures
    /// under pixel cues. `beat` = the deck's (chase-mapped) grid beat.
    pub fn eval_deck(&mut self, i: usize, show: &PreparedShow, t_ms: f64, beat: f64, looks: &mut [Look]) {
        let key = show as *const PreparedShow as usize;
        if self.cache[i].0 != key {
            self.cache[i] = (key, show_has_px(show, &self.map));
        }
        if !self.cache[i].1 {
            self.deck_px[i] = false;
            return;
        }
        self.deck_px[i] = true;
        let cs = &show.compiled;
        let t = cs.local_ms(t_ms);
        let cells = &mut self.deck_cells[i];
        cells.fill(Look::DARK);
        self.claimed.fill(false);
        let ntr = show.groups.len().min(cs.tracks.len());
        // [accents] active accent overlays (they sit above everything): they don't claim a
        // fixture; the cells underneath are built from the look *below* them, then the overlay
        // is mixed in per cell (a dash is a band of segments, a swell climbs the bar)
        let mut ov = [usize::MAX; 6];
        let mut nov = 0;
        for ti in 0..ntr {
            if nov < ov.len() && !show.groups[ti].is_empty() && cs.active(ti, t).is_some_and(|c| matches!(c.cue.effect, Some(Effect::Accent(_)))) {
                ov[nov] = ti;
                nov += 1;
            }
        }
        if nov > 0 {
            self.repx.fill(false);
        }
        for ti in (0..ntr).rev() {
            let fixtures = &show.groups[ti];
            if fixtures.is_empty() {
                continue;
            }
            let Some(c) = cs.active(ti, t) else { continue };
            let n = fixtures.len();
            match &c.cue.effect {
                Some(Effect::Accent(_)) => continue, // [accents]
                Some(Effect::Pixel(fx)) => {
                    let mpb = c.mpb.max(1e-6);
                    let ctx = Ctx { b: ((t - c.start) / mpb) as f32, len: ((c.end - c.start) / mpb) as f32, beat };
                    let nrow = fixtures.iter().map(|&fi| self.map.range(fi).len()).max().unwrap_or(0);
                    let nrow = if nrow > 1 { nrow } else { VROWS };
                    let base0 = super::raw(|| crate::show::eval_cue(c, t, beat, 0, n));
                    effects::prepare_into(&mut self.frame, fx, &ctx, &base0, n, nrow);
                    for (j, &fi) in fixtures.iter().enumerate() {
                        if fi >= looks.len() || self.claimed[fi] {
                            continue;
                        }
                        self.claimed[fi] = true;
                        let base = super::raw(|| crate::show::eval_cue(c, t, beat, j, n));
                        let x = col_x(&self.map, fi, j, n);
                        let r = self.map.range(fi);
                        if r.len() > 1 {
                            let nc = r.len();
                            for (k, ci) in r.clone().enumerate() {
                                let px = Px { x, y: (k as f32 + 0.5) / nc as f32, col: j as u16, ncol: n as u16, row: k as u16, nrow: nc as u16 };
                                cells[ci] = emitted_to_look(effects::sample(fx, &self.frame, &px), &base);
                            }
                            looks[fi] = summarize(&cells[r]);
                        } else {
                            looks[fi] = emitted_to_look(column_mean(fx, &self.frame, x, j, n), &base);
                            if nov > 0 {
                                self.repx[fi] = true; // [accents]
                            }
                        }
                    }
                }
                // [motion] the cells of a pixel bar draw the motion at their own height; every fixture
                // sits at its plan position (single-cell ones are redrawn only when that differs
                // from their place in the group)
                Some(Effect::Motion(fx)) => {
                    for (j, &fi) in fixtures.iter().enumerate() {
                        if fi >= looks.len() || self.claimed[fi] {
                            continue;
                        }
                        self.claimed[fi] = true;
                        let x = col_x(&self.map, fi, j, n);
                        let r = self.map.range(fi);
                        if r.len() > 1 {
                            let base = super::raw(|| crate::show::eval_cue(c, t, beat, j, n));
                            // what sits on top of the cue at fixture level (section levels) carries over
                            let own = crate::show::eval_cue(c, t, beat, j, n);
                            let k = if nov == 0 && own.intensity > 1e-3 { (looks[fi].intensity / own.intensity).min(1.5) } else { 1.0 };
                            let nc = r.len();
                            for (row, ci) in r.clone().enumerate() {
                                let (col, l) = crate::motion::look(fx, beat, x, Some((row as f32 + 0.5) / nc as f32), base.color);
                                cells[ci] = Look { color: col, intensity: (base.intensity * l * k).clamp(0.0, 1.0) };
                            }
                            looks[fi] = summarize(&cells[r]);
                        } else if (x - crate::motion::index_x(j, n)).abs() > 0.02 {
                            let base = super::raw(|| crate::show::eval_cue(c, t, beat, j, n));
                            let (col, l) = crate::motion::look(fx, beat, x, None, base.color);
                            looks[fi] = Look { color: col, intensity: (base.intensity * l).clamp(0.0, 1.0) };
                            if nov > 0 {
                                self.repx[fi] = true;
                            }
                        }
                    }
                }
                Some(Effect::Build(bp)) => {
                    let ph = crate::build::cue_phase(bp, c.start, c.end, t, c.mpb);
                    for &fi in fixtures.iter() {
                        if fi >= looks.len() || self.claimed[fi] {
                            continue;
                        }
                        self.claimed[fi] = true;
                        let r = self.map.range(fi);
                        if r.len() > 1 {
                            let cellh = 1.0 / r.len() as f32;
                            for ci in r {
                                cells[ci] = match ph {
                                    crate::build::CuePhase::Build { p, .. } => {
                                        let l = effects::build_meter(&looks[fi], p, beat, self.cell_y[ci], cellh);
                                        // [restraint] no white crest either
                                        if bp.held_back { Look { color: looks[fi].color, ..l } } else { l }
                                    }
                                    crate::build::CuePhase::Hit(_) => looks[fi],
                                };
                            }
                        }
                    }
                }
                _ => {
                    for &fi in fixtures.iter() {
                        if fi >= looks.len() || self.claimed[fi] {
                            continue;
                        }
                        self.claimed[fi] = true;
                        let r = self.map.range(fi);
                        if r.len() > 1 {
                            // [accents] under an overlay: the look below it (the overlay comes per cell)
                            let under = if nov > 0 { crate::blocks::eval::eval_fixture(cs, &show.groups, &show.caps, ov[0], fi, t, beat, crate::blocks::LayerMask::ALL) } else { looks[fi] };
                            cells[r].fill(under);
                        }
                    }
                }
            }
        }
        // [accents] the overlays, bottom to top, per cell
        for &ti in &ov[..nov] {
            let Some(c) = cs.active(ti, t) else { continue };
            let Some(Effect::Accent(fx)) = &c.cue.effect else { continue };
            let fixtures = &show.groups[ti];
            let n = fixtures.len();
            let x = ((t - c.start) / (c.end - c.start).max(1e-9)) as f32;
            for (j, &fi) in fixtures.iter().enumerate() {
                if fi >= looks.len() {
                    continue;
                }
                let r = self.map.range(fi);
                if r.len() > 1 {
                    let nc = r.len();
                    for (k, ci) in r.clone().enumerate() {
                        cells[ci] = crate::accents::fx::apply(fx, &c.cue, cells[ci], x, beat, j, n, Some((k as f32 + 0.5) / nc as f32));
                    }
                    looks[fi] = summarize(&cells[r]);
                } else if self.repx[fi] {
                    looks[fi] = crate::accents::fx::apply(fx, &c.cue, looks[fi], x, beat, j, n, None);
                }
            }
        }
    }

    /// Mix the decks' cells with the same rule as fixture looks (weights `w`); `scratch` are the
    /// decks' fixture looks (a deck without cell content shows its fixture look in every cell).
    pub fn mix(&mut self, blend: &crate::mix::Blend, shares: &crate::mix::Shares, share: f32, scratch: &[Vec<Look>; DECKS]) {
        let any = (0..DECKS).any(|i| self.deck_px[i] && blend.w[i] > 0.0);
        if !any || !self.map.has_pixels() {
            self.uniform = true;
            return;
        }
        self.uniform = false;
        for (fi, fc) in self.map.fx.iter().enumerate() {
            if fc.cells <= 1 {
                continue;
            }
            let own = shares.own(fi, share);
            for ci in fc.cell0 as usize..fc.cell0 as usize + fc.cells as usize {
                let (px, cells) = (&self.deck_px, &self.deck_cells);
                self.cells[ci] = blend.mix(own, |i| if px[i] { cells[i][ci] } else { scratch[i][fi] });
            }
        }
    }

    /// [mixlight] `mix` for a single show on deck 0 at full (samplers, demos): `looks` are its fixture looks.
    pub fn mix_one(&mut self, looks: &[Look]) {
        if !self.deck_px[0] || !self.map.has_pixels() {
            self.uniform = true;
            return;
        }
        self.uniform = false;
        for fc in self.map.fx.iter() {
            if fc.cells > 1 {
                let r = fc.cell0 as usize..fc.cell0 as usize + fc.cells as usize;
                self.cells[r.clone()].copy_from_slice(&self.deck_cells[0][r]);
            }
        }
        let _ = looks;
    }

    /// Fixture looks before the live layer and master (to carry their changes onto the cells).
    pub fn before_live(&mut self, looks: &[Look]) {
        if !self.uniform {
            let n = self.pre.len().min(looks.len());
            self.pre[..n].copy_from_slice(&looks[..n]);
        }
    }

    /// After live overrides and master: whole-bar changes onto the cells (intensity ratio, colour
    /// override), the live Build as a fill meter, live pixel triggers on top; fixture looks of
    /// pixel fixtures become their cells' summary (the dimmer).
    pub fn finish(
        &mut self,
        looks: &mut [Look],
        clock: crate::live::Clock,
        now: f64,
        master: f32,
        build: Option<f32>,
        active_scheme: Option<(&crate::schemes::Scheme, &[crate::schemes::Realised], &[usize], f32)>,
    ) {
        self.live.advance(now, clock.bpm);
        if self.uniform && self.live.is_empty() && build.is_none() {
            return;
        }
        let has_px = self.map.has_pixels();
        if has_px {
            for (fi, fc) in self.map.fx.iter().enumerate() {
                if fc.cells <= 1 || fi >= looks.len() {
                    continue;
                }
                let r = fc.cell0 as usize..fc.cell0 as usize + fc.cells as usize;
                let fin = looks[fi];
                if self.uniform {
                    self.cells[r].fill(fin);
                    continue;
                }
                let pre = self.pre[fi];
                if pre.intensity > 1e-4 {
                    let ratio = fin.intensity / pre.intensity;
                    if let Some((s, realised, _, e)) = active_scheme.filter(|(_, _, fxs, _)| fxs.contains(&fi)) {
                        if let Some(real) = realised.get(fi) {
                            let expected = crate::live::blend(
                                pre,
                                Look { color: crate::schemes::remap(&pre, s, real), intensity: pre.intensity * crate::live::glow(&pre.color) },
                                e,
                            );
                            let higher_recolour = (0..6).any(|k| (fin.color[k] - expected.color[k]).abs() > 2.0);
                            for c in &mut self.cells[r] {
                                c.intensity = (c.intensity * ratio).min(1.0);
                                if higher_recolour {
                                    c.color = fin.color;
                                } else {
                                    let mc = crate::schemes::remap(c, s, real);
                                    for k in 0..6 {
                                        c.color[k] += (mc[k] - c.color[k]) * e;
                                    }
                                }
                            }
                            continue;
                        }
                    }
                    let recolour = (0..6).any(|k| (fin.color[k] - pre.color[k]).abs() > 2.0);
                    for c in &mut self.cells[r] {
                        c.intensity = (c.intensity * ratio).min(1.0);
                        if recolour {
                            c.color = fin.color;
                        }
                    }
                } else {
                    self.cells[r].fill(fin);
                }
            }
            if let Some(p) = build {
                for (fi, fc) in self.map.fx.iter().enumerate() {
                    if fc.cells <= 1 || fi >= looks.len() {
                        continue;
                    }
                    let cellh = 1.0 / fc.cells as f32;
                    for ci in fc.cell0 as usize..fc.cell0 as usize + fc.cells as usize {
                        self.cells[ci] = effects::build_meter(&self.cells[ci], p, clock.beat, self.cell_y[ci], cellh);
                    }
                }
            }
        }
        self.uniform = false;
        if !self.live.is_empty() {
            self.live.render(&self.map, &mut self.frame, looks, &mut self.cells, clock, master);
        }
        if has_px {
            for (fi, fc) in self.map.fx.iter().enumerate() {
                if fc.cells > 1 && fi < looks.len() {
                    looks[fi] = summarize(&self.cells[fc.cell0 as usize..fc.cell0 as usize + fc.cells as usize]);
                }
            }
        }
    }

    /// The look one DMX colour channel of fixture `fi`, cell `cell` should use: the cell's colour
    /// scaled relative to the fixture look `l` (whose intensity drives the dimmer / scale).
    #[inline]
    pub fn cell_look(&self, fi: usize, cell: u16, l: Look) -> Look {
        if self.uniform {
            return l;
        }
        let Some(fc) = self.map.fx.get(fi) else { return l };
        if fc.cells <= 1 || cell >= fc.cells {
            return l;
        }
        let c = self.cells[fc.cell0 as usize + cell as usize];
        if l.intensity <= 1e-6 {
            return Look { color: [0.0; 6], intensity: l.intensity };
        }
        let k = c.intensity / l.intensity;
        let mut col = c.color;
        for v in col.iter_mut() {
            *v *= k;
        }
        Look { color: col, intensity: l.intensity }
    }

    /// Per-cell looks for every venue fixture (`max(1, cells)` each, venue order) into `out`:
    /// the visualizer's layout. Single-cell fixtures and uniform frames repeat the fixture look.
    pub fn cells_into(&self, venue: &Venue, looks: &[Look], out: &mut Vec<Look>) {
        out.clear();
        for (fi, f) in venue.fixtures.iter().enumerate() {
            let l = looks.get(fi).copied().unwrap_or(Look::DARK);
            let n = f.cells.max(1) as usize;
            let r = self.map.range(fi);
            if !self.uniform && r.len() == n {
                out.extend_from_slice(&self.cells[r]);
            } else {
                for _ in 0..n {
                    out.push(l);
                }
            }
        }
    }
}

/// x of fixture `fi` on the canvas (its stage position), else its place in the group.
pub fn col_x(map: &PixelMap, fi: usize, j: usize, n: usize) -> f32 {
    match map.fx.get(fi) {
        Some(c) if c.x.is_finite() => c.x,
        _ => {
            if n > 1 {
                j as f32 / (n - 1) as f32
            } else {
                0.5
            }
        }
    }
}

/// A single-cell fixture's view of a pixel pattern: the mean of its column.
pub fn column_mean(fx: &super::PixelFx, frame: &Frame, x: f32, j: usize, n: usize) -> [f32; 3] {
    let mut e = [0.0f32; 3];
    // every row: with only a few of them a falling segment blinked on and off as it passed each one
    for r in 0..VROWS {
        let px = Px { x, y: (r as f32 + 0.5) / VROWS as f32, col: j as u16, ncol: n as u16, row: r as u16, nrow: VROWS as u16 };
        let s = effects::sample(fx, frame, &px);
        for k in 0..3 {
            e[k] += s[k] / VROWS as f32;
        }
    }
    // a column mean is dim compared with the brightest cell: lift it so wedges read
    for v in e.iter_mut() {
        *v = (*v * 1.6).min(1.0);
    }
    e
}

// ---- [energy] the Low variant of a deck's show, blended into the deck's looks and cells (`energy/live.rs`)

/// [energy] Scratch the energy layer keeps per deck for [`RenderPx::energy_blend`].
#[derive(Default)]
pub struct EnergyPx {
    cells: Vec<Look>,
    cache: (usize, bool),
}

fn energy_lerp(a: Look, b: Look, m: f32) -> Look {
    let (ka, kb) = (a.intensity * (1.0 - m), b.intensity * m);
    let k = ka + kb;
    if k <= 1e-6 {
        return Look { color: if m < 0.5 { a.color } else { b.color }, intensity: 0.0 };
    }
    let mut color = [0.0f32; 6];
    for c in 0..6 {
        color[c] = (a.color[c] * ka + b.color[c] * kb) / k;
    }
    Look { color, intensity: k }
}

impl RenderPx {
    /// [energy] Deck `i` was just evaluated from its (High) show into `looks` and its cells. Evaluate
    /// `low` at the same time and blend: `mix` 0 = the High as it is … 1 = the Low alone.
    #[allow(clippy::too_many_arguments)]
    pub fn energy_blend(&mut self, i: usize, low: &PreparedShow, t_ms: f64, beat: f64, mask: crate::blocks::LayerMask, looks: &mut [Look], low_looks: &mut [Look], mix: f32, sp: &mut EnergyPx) {
        let hi_px = self.deck_px[i];
        if hi_px {
            sp.cells.clear();
            sp.cells.extend_from_slice(&self.deck_cells[i]);
        }
        low.eval_masked(t_ms, beat, low_looks, mask);
        std::mem::swap(&mut self.cache[i], &mut sp.cache);
        self.eval_deck(i, low, t_ms, beat, low_looks);
        std::mem::swap(&mut self.cache[i], &mut sp.cache);
        let lo_px = self.deck_px[i];
        if hi_px || lo_px {
            for (fi, fc) in self.map.fx.iter().enumerate() {
                if fc.cells <= 1 || fi >= looks.len() {
                    continue;
                }
                for ci in fc.cell0 as usize..fc.cell0 as usize + fc.cells as usize {
                    let h = if hi_px { sp.cells[ci] } else { looks[fi] };
                    let l = if lo_px { self.deck_cells[i][ci] } else { low_looks[fi] };
                    self.deck_cells[i][ci] = energy_lerp(h, l, mix);
                }
            }
            self.deck_px[i] = true;
        }
        let n = looks.len().min(low_looks.len());
        for f in 0..n {
            looks[f] = energy_lerp(looks[f], low_looks[f], mix);
        }
    }

    /// [energy] Scale deck `i`'s looks and cells (the moment before a deck's Low is ready).
    pub fn energy_scale(&mut self, i: usize, looks: &mut [Look], k: f32) {
        for l in looks.iter_mut() {
            l.intensity *= k;
        }
        if self.deck_px[i] {
            for c in self.deck_cells[i].iter_mut() {
                c.intensity *= k;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Motion;
    use crate::live::{Clock, Live, Override, OverrideKind};
    use crate::schemes::SchemeKind;
    use crate::venue::{Channel, ChannelKind, Fixture, Venue};

    fn bar_venue(cells: u16) -> Venue {
        let mut channels = Vec::new();
        for c in 0..cells {
            channels.push(Channel { offset: c * 3, kind: ChannelKind::Red, name: String::new(), cell: c, default: 0 });
            channels.push(Channel { offset: c * 3 + 1, kind: ChannelKind::Green, name: String::new(), cell: c, default: 0 });
            channels.push(Channel { offset: c * 3 + 2, kind: ChannelKind::Blue, name: String::new(), cell: c, default: 0 });
        }
        Venue {
            version: 1,
            name: "test".into(),
            source: String::new(),
            fixtures: vec![Fixture {
                id: 1,
                name: "Bar 1".into(),
                kind: "bar".into(),
                profile: String::new(),
                maker: String::new(),
                mode: String::new(),
                universe: 0,
                address: 1,
                channels,
                cells,
                position: None,
                beam_angle: None,
                aim: None,
                mount: None,
                profile_id: None,
                flip: false,
            }],
            groups: vec![],
            notes: vec![],
        }
    }

    #[test]
    fn scheme_override_preserves_distinct_pixel_bar_cells() {
        let venue = bar_venue(4);
        let mut px = RenderPx::new(&venue);
        let mut live = Live::new(1, &venue);
        let s = crate::schemes::LIBRARY.iter().find(|s| s.kind == SchemeKind::Complementary).unwrap();
        live.press(
            Override {
                id: "scheme".into(),
                kind: OverrideKind::Scheme { scheme: s.id.into(), params: None, realised: vec![] },
                groups: vec![],
                priority: Some(12),
                fade_in_ms: 0.0,
                fade_out_ms: 0.0,
                latched: true,
            },
            &venue,
            0.0,
        );
        let c_a = Look { color: [0.0, 255.0, 255.0, 0.0, 0.0, 0.0], intensity: 1.0 };
        let c_b = Look { color: [255.0, 0.0, 200.0, 0.0, 0.0, 0.0], intensity: 1.0 };
        px.cells = vec![c_a, c_a, c_b, c_b];
        px.uniform = false;
        let mut looks = vec![summarize(&px.cells)];
        px.before_live(&looks);
        let mut motion = vec![Motion::NONE];
        live.apply(&mut looks, 0.0, Clock { beat: 0.0, bpm: 120.0, deck: 0 }, 0.0, None, &venue, &[false], &mut motion);
        px.finish(&mut looks, Clock { beat: 0.0, bpm: 120.0, deck: 0 }, 0.0, 1.0, None, live.active_scheme());
        let diff = (0..6).map(|k| (px.cells[0].color[k] - px.cells[2].color[k]).abs()).fold(0.0f32, f32::max);
        assert!(diff > 5.0, "expected distinct per-cell colors under scheme {}, got {:?} vs {:?}", s.id, px.cells[0].color, px.cells[2].color);

        live.press(
            Override {
                id: "flash_color".into(),
                kind: OverrideKind::Color { color: crate::show::Color { r: 255, g: 255, b: 0, w: 0, a: 0, uv: 0 } },
                groups: vec![],
                priority: Some(60),
                fade_in_ms: 0.0,
                fade_out_ms: 0.0,
                latched: true,
            },
            &venue,
            0.01,
        );
        px.cells = vec![c_a, c_a, c_b, c_b];
        px.uniform = false;
        let mut looks2 = vec![summarize(&px.cells)];
        px.before_live(&looks2);
        live.apply(&mut looks2, 0.01, Clock { beat: 0.0, bpm: 120.0, deck: 0 }, 0.0, None, &venue, &[false], &mut motion);
        px.finish(&mut looks2, Clock { beat: 0.0, bpm: 120.0, deck: 0 }, 0.01, 1.0, None, live.active_scheme());
        let diff2 = (0..6).map(|k| (px.cells[0].color[k] - px.cells[2].color[k]).abs()).fold(0.0f32, f32::max);
        assert!(diff2 < 1.0, "higher-priority override should flatten cells, got {:?} vs {:?}", px.cells[0].color, px.cells[2].color);
    }
}
