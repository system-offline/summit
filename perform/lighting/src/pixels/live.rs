//! Live pixel triggers: one-shot or held pixel patterns fired from the UI / a control surface
//! (`pixel.trigger` in pe_light_call), laid on top of whatever plays (lighten blend), on the live
//! beat clock. They survive deck changes; they end by themselves (`beats`) or on release.

use serde::{Deserialize, Serialize};

use super::effects::{self, Ctx, Frame, Px};
use super::render::{col_x, column_mean};
use super::{emitted_to_look, Pattern, PixelFx, PixelMap, PxEvents};
use crate::show::{Color, Look};
use crate::venue::Venue;

fn bars() -> Vec<String> {
    vec!["bars".into()]
}
fn one() -> f32 {
    1.0
}

/// A live trigger (`pixel.trigger {…}`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PxTrigger {
    pub id: String,
    pub fx: PixelFx,
    /// Length in beats; 0 = the pattern's default (`hold` = until released).
    #[serde(default)]
    pub beats: f32,
    /// Venue groups it covers ("bars", "wedges", "all").
    #[serde(default = "bars")]
    pub groups: Vec<String>,
    #[serde(default = "one")]
    pub level: f32,
    /// Stay until released (a pad held down / latched).
    #[serde(default)]
    pub hold: bool,
    /// Colour when `fx.colors` is empty (default white-ish accent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

impl PxTrigger {
    /// The signature live triggers with their defaults: "shockwave", "waterfall", "bounce", …
    pub fn signature(pattern: Pattern) -> PxTrigger {
        let mut fx = PixelFx::preset(pattern);
        let (beats, groups) = match pattern {
            Pattern::Shockwave => {
                // one ring now (no kick list: a single ring at the press)
                fx.events = Some(PxEvents { kicks: vec![0.0], ..Default::default() });
                fx.decay = 1.0;
                (2.5, vec!["all".to_string()])
            }
            Pattern::Waterfall => (8.0, bars()),
            Pattern::Bounce => (8.0, bars()),
            Pattern::Lightning => {
                fx.events = Some(PxEvents { impacts: vec![0.0], ..Default::default() });
                (1.5, vec!["all".to_string()])
            }
            Pattern::Sparks => {
                fx.events = Some(PxEvents { snares: vec![0.0], ..Default::default() });
                (1.0, bars())
            }
            p => (super::default_len(p), bars()),
        };
        PxTrigger { id: pattern.name().into(), fx, beats, groups, level: 1.0, hold: false, color: None }
    }
}

/// Commands for the render thread (`LiveCmd::Pixel`).
#[derive(Clone, Debug, PartialEq)]
pub enum PixelCmd {
    Trigger(PxTrigger),
    Release(String),
    ReleaseAll,
}

/// One running trigger, as `pixel.status` reports it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct PxStatus {
    pub id: String,
    pub pattern: String,
    /// 0..1 through its length (0 while held).
    pub progress: f32,
    pub level: f32,
    pub releasing: bool,
}

struct Active {
    t: PxTrigger,
    b: f32,
    len: f32,
    level: f32,
    releasing: bool,
    /// (fixture index, index in its group, group size)
    fixtures: Vec<(usize, usize, usize)>,
}

#[derive(Default)]
pub struct PxLive {
    act: Vec<Active>,
    last_now: Option<f64>,
    dt: f64,
    bpm: f64,
}

impl PxLive {
    pub fn is_empty(&self) -> bool {
        self.act.is_empty()
    }

    pub fn command(&mut self, cmd: PixelCmd, venue: &Venue) {
        match cmd {
            PixelCmd::Trigger(t) => {
                self.act.retain(|a| a.t.id != t.id);
                let mut fixtures = vec![];
                for g in &t.groups {
                    let r = venue.resolve_group(g);
                    let n = r.len();
                    for (j, fi) in r.into_iter().enumerate() {
                        if !fixtures.iter().any(|&(f, _, _)| f == fi) {
                            fixtures.push((fi, j, n));
                        }
                    }
                }
                let len = if t.hold { 0.0 } else if t.beats > 0.0 { t.beats } else { super::default_len(t.fx.pattern) };
                let level = t.level.clamp(0.0, 1.0);
                self.act.push(Active { t, b: 0.0, len, level, releasing: false, fixtures });
            }
            PixelCmd::Release(id) => {
                for a in self.act.iter_mut().filter(|a| a.t.id == id) {
                    a.releasing = true;
                }
            }
            PixelCmd::ReleaseAll => {
                for a in self.act.iter_mut() {
                    a.releasing = true;
                }
            }
        }
    }

    /// Advance the triggers' beat clocks (once per frame).
    pub fn advance(&mut self, now: f64, bpm: f64) {
        self.dt = self.last_now.map(|t| (now - t).clamp(0.0, 0.25)).unwrap_or(0.0);
        self.last_now = Some(now);
        self.bpm = if bpm > 0.0 { bpm } else { 120.0 };
        if self.act.is_empty() {
            return;
        }
        let db = (self.dt * self.bpm / 60.0) as f32;
        let dt = self.dt as f32;
        for a in self.act.iter_mut() {
            a.b += db;
            if a.releasing {
                a.level -= dt / 0.25;
            }
        }
        self.act.retain(|a| a.level > 0.0 && (a.len <= 0.0 || a.b < a.len));
    }

    pub fn status(&self) -> Vec<PxStatus> {
        self.act
            .iter()
            .map(|a| PxStatus { id: a.t.id.clone(), pattern: a.t.fx.pattern.name().into(), progress: if a.len > 0.0 { a.b / a.len } else { 0.0 }, level: a.level, releasing: a.releasing })
            .collect()
    }

    /// Lay the triggers over `looks` / `cells` (lighten), scaled by `master`.
    pub fn render(&self, map: &PixelMap, frame: &mut Frame, looks: &mut [Look], cells: &mut [Look], clock: crate::live::Clock, master: f32) {
        for a in &self.act {
            // envelope: last 15 % of a timed trigger fades out
            let mut env = a.level;
            if a.len > 0.0 {
                let left = (a.len - a.b) / (a.len * 0.15).max(1e-3);
                env *= left.clamp(0.0, 1.0);
            }
            env *= master;
            if env <= 0.0 {
                continue;
            }
            let c = a.t.color.unwrap_or(Color::rgb(255, 255, 255));
            let base = Look { color: c.to_f(), intensity: env };
            let n = a.fixtures.iter().map(|f| f.2).max().unwrap_or(1);
            let nrow = a.fixtures.iter().map(|f| map.range(f.0).len()).max().unwrap_or(0);
            let nrow = if nrow > 1 { nrow } else { 16 };
            let ctx = Ctx { b: a.b, len: a.len, beat: clock.beat };
            effects::prepare_into(frame, &a.t.fx, &ctx, &base, n, nrow);
            for &(fi, j, n) in &a.fixtures {
                if fi >= looks.len() {
                    continue;
                }
                let x = col_x(map, fi, j, n);
                let r = map.range(fi);
                if r.len() > 1 {
                    let nc = r.len();
                    for (k, ci) in r.enumerate() {
                        let px = Px { x, y: (k as f32 + 0.5) / nc as f32, col: j as u16, ncol: n as u16, row: k as u16, nrow: nc as u16 };
                        let l = emitted_to_look(effects::sample(&a.t.fx, frame, &px), &base);
                        cells[ci] = lighten(cells[ci], l);
                    }
                } else {
                    let l = emitted_to_look(column_mean(&a.t.fx, frame, x, j, n), &base);
                    looks[fi] = lighten(looks[fi], l);
                }
            }
        }
    }
}

/// Per-channel max of the emitted light of two looks.
pub fn lighten(a: Look, b: Look) -> Look {
    if b.intensity <= 0.0 {
        return a;
    }
    if a.intensity <= 0.0 {
        return b;
    }
    let mut e = [0.0f32; 6];
    let mut m = 0.0f32;
    for k in 0..6 {
        e[k] = (a.color[k] * a.intensity).max(b.color[k] * b.intensity);
        m = m.max(e[k]);
    }
    if m <= 0.0 {
        return Look::DARK;
    }
    let inten = (m / 255.0).min(1.0);
    let k = 255.0 / m;
    let mut col = [0.0f32; 6];
    for i in 0..6 {
        col[i] = e[i] * k;
    }
    Look { color: col, intensity: inten }
}
