//! Where the light is: the venue as the director sees it (fixture positions, beam directions,
//! the room cameras must stay in) and the show sampled over the whole track (which fixture is
//! lit when), so shots are framed on light and scored by how much of it they hold.

use crate::edl::{Camera, Score, Shot};
use crate::{v, V3};
use perform_lighting::render::PreparedShow;
use perform_lighting::{Look, Show, Venue};

/// The visualizer's room (`VizScene.buildRoom`): the renderer's world.
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub half_width: f64,
    pub back: f64,
    pub front: f64,
    pub ceiling: f64,
}

impl Default for Room {
    fn default() -> Room {
        Room { half_width: 9.0, back: -3.2, front: 16.0, ceiling: 4.8 }
    }
}

#[derive(Clone, Debug)]
pub struct Fx {
    pub id: u32,
    pub kind: String,
    pub pos: V3,
    /// Unit beam direction at rest.
    pub aim: V3,
    /// Half the beam's cone angle, radians.
    pub half_angle: f64,
}

/// A point that glows when its fixture is lit: the lens, and stations along the beam in haze.
#[derive(Clone, Debug)]
pub struct LightPoint {
    pub fixture: usize,
    pub pos: V3,
    /// Weights of one fixture's points sum to 1.
    pub weight: f64,
}

#[derive(Clone, Debug)]
pub struct Stage {
    pub name: String,
    pub fixtures: Vec<Fx>,
    pub points: Vec<LightPoint>,
    pub room: Room,
    /// Middle of the rig on the floor (x, 0, z).
    pub center: V3,
    /// Half the rig's width, metres.
    pub half_width: f64,
    /// z of the front row (the fixtures nearest the audience) and of the 180° line behind the rig.
    pub front_z: f64,
    pub line_z: f64,
}

impl Stage {
    pub fn from_venue(venue: &Venue) -> Stage {
        let room = Room::default();
        let n = venue.fixtures.len().max(1);
        let fixtures: Vec<Fx> = venue
            .fixtures
            .iter()
            .enumerate()
            .map(|(i, f)| {
                // unplaced fixtures: a row across the stage, like the visualizer's fallback
                let p = f.position.map(|p| [p[0] as f64, p[1] as f64, p[2] as f64]).unwrap_or([(i as f64 - (n as f64 - 1.0) / 2.0) * 1.0, 0.0, 2.0]);
                let truss = f.mount.as_deref() == Some("truss") || (f.mount.is_none() && p[1] > 2.0);
                let aim = match f.aim {
                    Some(a) if v::len([a[0] as f64, a[1] as f64, a[2] as f64]) > 0.01 => v::norm([a[0] as f64, a[1] as f64, a[2] as f64]),
                    _ => match f.kind.as_str() {
                        "bar" => [0.0, 0.0, 1.0],
                        "mover" | "effect" => {
                            if truss {
                                [0.0, -1.0, 0.0]
                            } else {
                                [0.0, 1.0, 0.0]
                            }
                        }
                        // uplighters: up, leaning back over the booth, fanned out (VizScene.defaultAim)
                        _ => v::norm([p[0] * 0.045, 1.0, -0.32]),
                    },
                };
                let half_angle = match f.beam_angle {
                    Some(a) if a > 0.0 => (a as f64 / 2.0).to_radians(),
                    _ => (if f.kind == "mover" { 7.0f64 } else { 15.0 }).to_radians(),
                };
                Fx { id: f.id, kind: f.kind.clone(), pos: p, aim, half_angle }
            })
            .collect();
        let mut points = Vec::new();
        for (i, f) in fixtures.iter().enumerate() {
            if f.kind == "bar" {
                for dx in [-0.4, 0.0, 0.4] {
                    points.push(LightPoint { fixture: i, pos: v::add(f.pos, [dx, 0.15, 0.0]), weight: 1.0 / 3.0 });
                }
            } else {
                let lens = v::add(f.pos, [0.0, 0.2, 0.0]);
                points.push(LightPoint { fixture: i, pos: lens, weight: 0.4 });
                for d in [1.0, 2.0, 3.2] {
                    let mut p = v::add(lens, v::mul(f.aim, d));
                    p[1] = p[1].clamp(0.05, room.ceiling - 0.05);
                    points.push(LightPoint { fixture: i, pos: p, weight: 0.2 });
                }
            }
        }
        let xs: Vec<f64> = fixtures.iter().map(|f| f.pos[0]).collect();
        let zs: Vec<f64> = fixtures.iter().map(|f| f.pos[2]).collect();
        let ((x0, x1), (z0, z1)) = if fixtures.is_empty() { ((-3.0, 3.0), (0.5, 2.0)) } else { (minmax(&xs), minmax(&zs)) };
        Stage {
            name: venue.name.clone(),
            fixtures,
            points,
            room,
            center: [(x0 + x1) / 2.0, 0.0, (z0 + z1) / 2.0],
            half_width: ((x1 - x0) / 2.0).max(1.5),
            front_z: z1,
            line_z: z0 - 0.3,
        }
    }

    /// The box camera positions stay in: the room, a little off every surface.
    pub fn camera_bounds(&self) -> [V3; 2] {
        let r = &self.room;
        [crate::r3v([-r.half_width + 0.4, 0.15, r.back + 0.3]), crate::r3v([r.half_width - 0.4, r.ceiling - 0.2, r.front - 0.4])]
    }

    pub fn clamp(&self, p: V3) -> V3 {
        let [lo, hi] = self.camera_bounds();
        [p[0].clamp(lo[0], hi[0]), p[1].clamp(lo[1], hi[1]), p[2].clamp(lo[2], hi[2])]
    }

    /// "10 wedge uplighters · 5 LED bars".
    pub fn summary(&self, venue: &Venue) -> String {
        let label = |kind: &str, cells: u16, n: usize| -> String {
            let (one, many) = match kind {
                "wedge" => ("wedge uplighter", "wedge uplighters"),
                "bar" if cells > 1 => ("pixel bar", "pixel bars"),
                "bar" => ("LED bar", "LED bars"),
                "par" => ("par", "pars"),
                "mover" => ("moving head", "moving heads"),
                "effect" => ("effect light", "effect lights"),
                _ => ("fixture", "fixtures"),
            };
            format!("{n} {}", if n == 1 { one } else { many })
        };
        let mut groups: Vec<(String, u16, usize)> = Vec::new();
        for f in &venue.fixtures {
            let kind = match f.kind.as_str() {
                k @ ("wedge" | "bar" | "par" | "mover" | "effect") => k,
                _ => "other",
            };
            match groups.iter_mut().find(|g| g.0 == kind) {
                Some(g) => {
                    g.2 += 1;
                    g.1 = g.1.max(f.cells);
                }
                None => groups.push((kind.to_string(), f.cells, 1)),
            }
        }
        groups.iter().map(|(k, c, n)| label(k, *c, *n)).collect::<Vec<_>>().join(" · ")
    }
}

fn minmax(s: &[f64]) -> (f64, f64) {
    (s.iter().cloned().fold(f64::INFINITY, f64::min), s.iter().cloned().fold(f64::NEG_INFINITY, f64::max))
}

/// Sample step of the light field, seconds (50 Hz: finer than the 44 Hz DMX frame).
pub const FIELD_DT: f64 = 0.02;

/// The show evaluated over the whole track: brightness per fixture and the rig's mean colour.
pub struct LightField {
    n_fix: usize,
    /// `lum[step · n_fix + fixture]`, 0..1.
    lum: Vec<f32>,
    /// Mean r, g, b of the rig per step, weighted by brightness, 0..1.
    rgb: Vec<[f32; 3]>,
    steps: usize,
}

impl LightField {
    /// Evaluate `show` on `venue` every 20 ms (the renderer's own evaluator, so the director sees
    /// exactly what the film will show; pixel-cell detail is averaged away).
    pub fn new(show: &Show, venue: &Venue, duration_s: f64) -> LightField {
        let prep = PreparedShow::new(show.clone(), venue);
        let n_fix = venue.fixtures.len();
        let steps = (duration_s / FIELD_DT).ceil().max(1.0) as usize + 1;
        let mut lum = vec![0.0f32; steps * n_fix];
        let mut rgb = vec![[0.0f32; 3]; steps];
        let mut looks = vec![Look::DARK; n_fix];
        for s in 0..steps {
            let t_ms = s as f64 * FIELD_DT * 1000.0;
            looks.iter_mut().for_each(|l| *l = Look::DARK);
            prep.eval(t_ms, prep.compiled.beat_at(t_ms), &mut looks);
            let (mut c, mut w) = ([0.0f32; 3], 0.0f32);
            for (i, l) in looks.iter().enumerate() {
                let peak = l.color.iter().cloned().fold(0.0f32, f32::max) / 255.0;
                let x = (l.intensity * peak).clamp(0.0, 1.0);
                lum[s * n_fix + i] = x;
                // white / amber / uv emitters fold into the visible colour
                let (wh, am, uv) = (l.color[3], l.color[4], l.color[5]);
                let col = [(l.color[0] + wh + am + 0.4 * uv).min(255.0), (l.color[1] + wh + 0.6 * am).min(255.0), (l.color[2] + wh + uv).min(255.0)];
                for k in 0..3 {
                    c[k] += col[k] / 255.0 * l.intensity;
                }
                w += l.intensity;
            }
            if w > 1e-4 {
                rgb[s] = [c[0] / w, c[1] / w, c[2] / w];
            }
        }
        LightField { n_fix, lum, rgb, steps }
    }

    pub fn duration(&self) -> f64 {
        (self.steps - 1) as f64 * FIELD_DT
    }
    pub fn fixtures(&self) -> usize {
        self.n_fix
    }
    fn step(&self, t: f64) -> usize {
        ((t / FIELD_DT).round().max(0.0) as usize).min(self.steps - 1)
    }
    /// Brightness per fixture at track time `t` (seconds).
    pub fn lum_at(&self, t: f64) -> &[f32] {
        let s = self.step(t);
        &self.lum[s * self.n_fix..(s + 1) * self.n_fix]
    }
    pub fn rgb_at(&self, t: f64) -> [f32; 3] {
        self.rgb[self.step(t)]
    }
    /// Mean brightness per fixture over a window.
    pub fn mean_window(&self, a: f64, b: f64) -> Vec<f32> {
        let (i, j) = (self.step(a), self.step(b).max(self.step(a) + 1).min(self.steps));
        let mut out = vec![0.0f32; self.n_fix];
        for s in i..j {
            for f in 0..self.n_fix {
                out[f] += self.lum[s * self.n_fix + f];
            }
        }
        let n = (j - i).max(1) as f32;
        out.iter_mut().for_each(|x| *x /= n);
        out
    }
    /// Mean brightness of the whole rig over a window, 0..1.
    pub fn total_window(&self, a: f64, b: f64) -> f32 {
        if self.n_fix == 0 {
            return 0.0;
        }
        self.mean_window(a, b).iter().sum::<f32>() / self.n_fix as f32
    }
    /// How much the rig flickers and moves over a window: mean change per 20 ms step per fixture
    /// (a quarter-beat strobe scores ≈ 0.2 and up; a held wash 0).
    pub fn activity_window(&self, a: f64, b: f64) -> f32 {
        if self.n_fix == 0 {
            return 0.0;
        }
        let (i, j) = (self.step(a), self.step(b).min(self.steps - 1));
        if j <= i {
            return 0.0;
        }
        let mut sum = 0.0f32;
        for s in i..j {
            for f in 0..self.n_fix {
                sum += (self.lum[(s + 1) * self.n_fix + f] - self.lum[s * self.n_fix + f]).abs();
            }
        }
        sum / ((j - i) * self.n_fix) as f32
    }

    /// The x of the light's centre of mass over a window (metres), else the stage centre.
    pub fn centroid_x(&self, stage: &Stage, lit: &[f32]) -> f64 {
        let w: f64 = lit.iter().map(|x| *x as f64).sum();
        if w < 1e-3 {
            return stage.center[0];
        }
        stage.fixtures.iter().zip(lit).map(|(f, l)| f.pos[0] * *l as f64).sum::<f64>() / w
    }
}

/// How much of a point is in frame: 1 well inside, fading to 0 at the frame edge.
fn in_frame(cam: &Camera, p: V3, aspect: f64) -> (f64, f64) {
    match cam.project(p, aspect) {
        Some((x, y, z)) => {
            let m = x.abs().max(y.abs());
            let vis = if m <= 0.85 { 1.0 } else { ((1.0 - m) / 0.15).clamp(0.0, 1.0) };
            (vis, z)
        }
        None => (0.0, 1.0),
    }
}

/// Visual interest of a shot: sample the show across it and measure the light inside the frame.
pub fn score_shot(shot: &Shot, field: &LightField, stage: &Stage, aspect: f64) -> Score {
    const N: usize = 9;
    let (mut interest, mut coverage, mut lit_n, mut seen_n) = (0.0, 0.0, 0usize, 0usize);
    let nf = stage.fixtures.len().max(1) as f64;
    for i in 0..N {
        let t = shot.out_start_ms + shot.duration_ms() * (i as f64 + 0.5) / N as f64;
        let cam = shot.camera_at(t);
        // a strobe's dark half must not read as "nothing there": look at the brightest of a short window
        let ts = shot.show_ms_at(t) / 1000.0;
        let lum: Vec<f32> = (0..field.fixtures())
            .map(|f| [-0.06, -0.02, 0.02, 0.06].iter().map(|d| field.lum_at(ts + d)[f]).fold(0.0f32, f32::max))
            .collect();
        let total: f64 = lum.iter().map(|x| *x as f64).sum();
        let (mut inside, mut weighted) = (0.0, 0.0);
        for p in &stage.points {
            let l = lum.get(p.fixture).copied().unwrap_or(0.0) as f64;
            if l <= 0.0 {
                continue;
            }
            let (vis, z) = in_frame(&cam, p.pos, aspect);
            let size = ((cam.focal_mm / 24.0) * (6.0 / z)).clamp(0.3, 3.0);
            inside += l * p.weight * vis;
            weighted += l * p.weight * vis * size;
        }
        interest += weighted / nf;
        if total > 0.05 {
            lit_n += 1;
            coverage += inside / total;
            if inside > 0.02 {
                seen_n += 1;
            }
        }
    }
    Score {
        interest: crate::r3(interest / N as f64),
        coverage: crate::r3(if lit_n > 0 { coverage / lit_n as f64 } else { 0.0 }),
        lit_seen: crate::r3(if lit_n > 0 { seen_n as f64 / lit_n as f64 } else { 1.0 }),
    }
}
