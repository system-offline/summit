//! The EDL: schema (serde), the reference camera evaluator, and validation.
//! The format is specified in `perform/video/EDL.md`; this file is its executable definition.
//! The renderer ports `Shot::camera_at` / `Shot::show_ms_at` (≈ 120 lines) and checks itself against
//! `testdata/camera_vectors.json`.

use crate::{v, V3};
use serde::{Deserialize, Serialize};

pub const EDL_VERSION: u32 = 1;

/// Full-frame sensor width (mm): `tan(hfov / 2) = SENSOR_W / (2 · focal_mm)`. The vertical field of
/// view follows from the output aspect (the sensor is cropped top and bottom, never stretched).
pub const SENSOR_W_MM: f64 = 36.0;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Edl {
    pub edl_version: u32,
    pub generator: Generator,
    pub track: TrackInfo,
    pub venue: VenueInfo,
    pub program: Program,
    /// The film's look (renderer dials; 1 = the renderer's default amount).
    #[serde(default)]
    pub look: Look,
    pub shots: Vec<Shot>,
    #[serde(default)]
    pub overlays: Vec<Overlay>,
    /// Director's notes: what was relaxed, what the timeline was built from.
    #[serde(default)]
    pub notes: Vec<String>,
}

/// Renderer look dials. Per shot (`Shot::look`) they replace the film's for that shot and blend
/// across dissolves.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Look {
    /// Haze density multiplier.
    pub haze: f64,
    /// Exposure offset, stops.
    pub exposure: f64,
    /// Crowd amount, 0 = empty room.
    pub crowd: f64,
    /// Floor reflectivity, 0 = matt.
    pub wet_floor: f64,
}

impl Default for Look {
    fn default() -> Look {
        Look { haze: 1.0, exposure: 0.0, crowd: 1.0, wet_floor: 0.6 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Generator {
    pub name: String,
    pub version: String,
    /// "festival" | "club" | "architectural" | "hype".
    pub style: String,
    pub seed: u64,
    /// "full" | "highlight".
    pub cut: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TrackInfo {
    pub track_id: String,
    pub title: String,
    pub duration_ms: f64,
    pub bpm: f64,
    /// Track time of a downbeat (bar line), ms. Beat `b` is at `beat_offset_ms + b · 60000 / bpm`.
    pub beat_offset_ms: f64,
    pub beats_per_bar: u32,
    /// Where the musical structure came from: "analysis" | "show-sections" | "light".
    pub structure_from: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct VenueInfo {
    pub name: String,
    pub fixtures: usize,
    /// "10 wedge uplighters · 5 LED bars".
    pub summary: String,
    /// What the cameras frame by default: the middle of the light, metres.
    pub subject: V3,
    /// The 180° line: the rig's axis runs along x at this z. Cameras with z above it are on the
    /// audience side.
    pub line_z: f64,
    /// The box every camera position stays inside: [min x, min y, min z], [max x, max y, max z].
    pub camera_bounds: [V3; 2],
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Program {
    /// Length of the video, ms (program time starts at 0).
    pub duration_ms: f64,
    /// Width / height the shots were framed for.
    pub aspect: f64,
    /// The audio: pieces of the track, back to back in program time, always at speed 1.
    pub audio: Vec<AudioSegment>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AudioSegment {
    pub out_start_ms: f64,
    pub src_start_ms: f64,
    pub src_end_ms: f64,
    /// Gain ramps inside the segment (equal-power when two segments meet).
    #[serde(default)]
    pub fade_in_ms: f64,
    #[serde(default)]
    pub fade_out_ms: f64,
    #[serde(default)]
    pub why: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RigKind {
    Static,
    Dolly,
    Crane,
    Orbit,
    Handheld,
    Drone,
    /// Tied to one fixture (`rig.fixture`): lens macro or a ride along its beam.
    BeamFollow,
}

impl RigKind {
    /// Peak camera speed this rig may reach, m/s (a real grip could do it; faster reads as CG).
    pub fn max_speed(self) -> f64 {
        match self {
            RigKind::Static => 0.02,
            RigKind::Dolly => 3.0,
            RigKind::Crane => 2.5,
            RigKind::Orbit => 3.5,
            RigKind::Handheld => 2.0,
            RigKind::Drone => 6.0,
            RigKind::BeamFollow => 2.5,
        }
    }
}

/// Peak rotation of the view direction, degrees per second (whips are transitions, not moves).
pub const MAX_PAN_DEG_S: f64 = 90.0;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Rig {
    pub kind: RigKind,
    /// Venue fixture id the shot is about (beam_follow; also set on rack focus).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixture: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shake: Option<Shake>,
    /// Optional dressing in front of the lens: "crowd" = out-of-focus silhouettes of heads and
    /// raised hands along the bottom of the frame. The renderer may ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreground: Option<String>,
}

/// Handheld life: a sum of two sines per axis (exact, so every implementation shakes alike).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Shake {
    pub pos_amp_m: f64,
    pub rot_amp_deg: f64,
    pub freq_hz: f64,
    /// Phases (radians) for position x, y, z and look-at x, y, z.
    pub phases: [f64; 6],
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PathKind {
    /// Straight lines between keys.
    Linear,
    /// Uniform Catmull-Rom through the keys (ends doubled).
    Spline,
}

/// A point on the camera path, at path progress `u` (0 = start of the move, 1 = end).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Key {
    pub u: f64,
    pub pos: V3,
    pub look_at: V3,
    /// 35 mm full-frame equivalent.
    pub focal_mm: f64,
    /// f-number.
    pub aperture: f64,
    /// Distance of the plane in focus from the camera, metres.
    pub focus_m: f64,
    /// Roll about the view axis, degrees (+ = the horizon turns clockwise in the picture).
    #[serde(default)]
    pub roll_deg: f64,
}

/// The timing curve: at program time `t_ms` the move has progressed to `u`. Keys sit on the beat
/// grid; between keys the curve is a monotone cubic (see `timing_u`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TimingKey {
    pub t_ms: f64,
    pub u: f64,
    /// Track beat (fractional, from `beat_offset_ms`) this key is locked to.
    pub beat: f64,
    /// True: the move is at rest here (zero velocity). Else the velocity is automatic.
    #[serde(default, skip_serializing_if = "is_false")]
    pub rest: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Speed ramp: at program time `t_ms` the light show is evaluated at track time `show_ms`
/// (piecewise linear between keys). Audio is never warped.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct WarpKey {
    pub t_ms: f64,
    pub show_ms: f64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    Cut,
    /// Same framing, different subject, hard cut (exempt from the 30° rule by design).
    MatchCut,
    Dissolve,
    /// Hard cut at the peak of a white-out: attack over the last quarter of `duration_ms` before
    /// the cut, decay over three quarters after it.
    FlashWhite,
    DipBlack,
    /// Motion-blurred swish across the cut.
    Whip,
    FadeIn,
    FadeOut,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Transition {
    pub kind: TransitionKind,
    #[serde(default)]
    pub duration_ms: f64,
}

impl Transition {
    pub fn cut() -> Transition {
        Transition { kind: TransitionKind::Cut, duration_ms: 0.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Score {
    /// Light in frame, weighted by how large it reads (0 = nothing, ~1 = the whole rig, wide).
    pub interest: f64,
    /// Share of the lit rig that is in frame, 0..1.
    pub coverage: f64,
    /// Share of the moments with light on in which some of it is in frame, 0..1.
    pub lit_seen: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Shot {
    pub id: u32,
    /// Shot vocabulary name ("crane_rise", "low_beam", …; DIRECTION.md).
    pub name: String,
    /// "wide" | "medium" | "close" | "macro".
    pub size: String,
    /// Program time, ms. Shots are back to back: `out_end_ms` of one is `out_start_ms` of the next.
    pub out_start_ms: f64,
    pub out_end_ms: f64,
    /// Track time heard under the shot, ms (`src_end − src_start = out_end − out_start`).
    pub src_start_ms: f64,
    pub src_end_ms: f64,
    /// Track beats (fractional) at the shot's start and end.
    pub start_beat: f64,
    pub end_beat: f64,
    /// Section of the song ("intro", "build", "drop", …) and its energy 0..1.
    pub section: String,
    pub energy: f64,
    pub rig: Rig,
    pub path: PathKind,
    pub keys: Vec<Key>,
    /// The profile the timing curve was sampled from ("in_out_sine", "in_quad", "out_expo",
    /// "linear", "hold"), for people; the renderer uses `timing`.
    pub ease: String,
    pub timing: Vec<TimingKey>,
    /// Empty: the show runs in sync (`show_ms = src_start + (t − out_start)`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub show_time: Vec<WarpKey>,
    pub transition_in: Transition,
    pub transition_out: Transition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
    /// The musical reason for this shot, for the inspect view.
    pub why: String,
    #[serde(default)]
    pub score: Score,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Overlay {
    /// "title" | "lower_third" | "end_card".
    pub kind: String,
    pub start_ms: f64,
    pub end_ms: f64,
    pub text: String,
    #[serde(default)]
    pub subtext: String,
    /// "center" | "lower_left".
    pub position: String,
    /// Fade in and out, ms.
    pub fade_ms: f64,
}

/// A camera at one instant: what the renderer needs per frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub pos: V3,
    pub look_at: V3,
    pub focal_mm: f64,
    pub aperture: f64,
    pub focus_m: f64,
    pub roll_deg: f64,
}

impl Camera {
    /// Orthonormal basis (right, up, forward) with roll applied. EDL.md "Camera basis".
    pub fn basis(&self) -> (V3, V3, V3) {
        let f = v::norm(v::sub(self.look_at, self.pos));
        let hint = if f[1].abs() > 0.999 { [0.0, 0.0, -1.0] } else { [0.0, 1.0, 0.0] };
        let r = v::norm(v::cross(f, hint));
        let u = v::cross(r, f);
        let (s, c) = self.roll_deg.to_radians().sin_cos();
        let r2 = v::add(v::mul(r, c), v::mul(u, s));
        let u2 = v::add(v::mul(r, -s), v::mul(u, c));
        (r2, u2, f)
    }

    /// Project a point: normalised frame coordinates (−1..1 inside the frame, x right, y up) and
    /// the depth along the view axis. None behind the camera.
    pub fn project(&self, p: V3, aspect: f64) -> Option<(f64, f64, f64)> {
        let (r, u, f) = self.basis();
        let d = v::sub(p, self.pos);
        let z = v::dot(d, f);
        if z < 0.05 {
            return None;
        }
        let tx = SENSOR_W_MM / (2.0 * self.focal_mm);
        let ty = tx / aspect;
        Some((v::dot(d, r) / z / tx, v::dot(d, u) / z / ty, z))
    }
}

/// Monotone cubic (Fritsch–Carlson) through the timing keys; clamped outside. EDL.md "Timing".
pub fn timing_u(keys: &[TimingKey], t_ms: f64) -> f64 {
    let n = keys.len();
    if n == 0 {
        return 0.0;
    }
    if n == 1 || t_ms <= keys[0].t_ms {
        return keys[0].u;
    }
    if t_ms >= keys[n - 1].t_ms {
        return keys[n - 1].u;
    }
    let mut i = 0;
    while i + 2 < n && t_ms >= keys[i + 1].t_ms {
        i += 1;
    }
    let slope = |j: usize| (keys[j + 1].u - keys[j].u) / (keys[j + 1].t_ms - keys[j].t_ms);
    let tangent = |j: usize| -> f64 {
        if keys[j].rest {
            return 0.0;
        }
        if j == 0 {
            return slope(0);
        }
        if j == n - 1 {
            return slope(n - 2);
        }
        let (d0, d1) = (slope(j - 1), slope(j));
        if d0 * d1 <= 0.0 {
            return 0.0;
        }
        let (h0, h1) = (keys[j].t_ms - keys[j - 1].t_ms, keys[j + 1].t_ms - keys[j].t_ms);
        let (w1, w2) = (2.0 * h1 + h0, h1 + 2.0 * h0);
        (w1 + w2) / (w1 / d0 + w2 / d1)
    };
    let h = keys[i + 1].t_ms - keys[i].t_ms;
    let x = (t_ms - keys[i].t_ms) / h;
    let (m0, m1) = (tangent(i), tangent(i + 1));
    let (x2, x3) = (x * x, x * x * x);
    let u = (2.0 * x3 - 3.0 * x2 + 1.0) * keys[i].u + (x3 - 2.0 * x2 + x) * h * m0 + (-2.0 * x3 + 3.0 * x2) * keys[i + 1].u + (x3 - x2) * h * m1;
    let (lo, hi) = (keys[i].u.min(keys[i + 1].u), keys[i].u.max(keys[i + 1].u));
    u.clamp(lo, hi)
}

fn catmull(p0: f64, p1: f64, p2: f64, p3: f64, s: f64) -> f64 {
    0.5 * (2.0 * p1 + (-p0 + p2) * s + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * s * s + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * s * s * s)
}

/// The camera path at progress `u` (no shake). EDL.md "Path".
pub fn path_at(keys: &[Key], path: PathKind, u: f64) -> Camera {
    let cam = |k: &Key| Camera { pos: k.pos, look_at: k.look_at, focal_mm: k.focal_mm, aperture: k.aperture, focus_m: k.focus_m, roll_deg: k.roll_deg };
    let n = keys.len();
    if n == 1 || u <= keys[0].u {
        return cam(&keys[0]);
    }
    if u >= keys[n - 1].u {
        return cam(&keys[n - 1]);
    }
    let mut k = 0;
    while k + 2 < n && u >= keys[k + 1].u {
        k += 1;
    }
    let (a, b) = (&keys[k], &keys[k + 1]);
    let s = ((u - a.u) / (b.u - a.u)).clamp(0.0, 1.0);
    let (pos, look_at) = match path {
        PathKind::Linear => (v::lerp(a.pos, b.pos, s), v::lerp(a.look_at, b.look_at, s)),
        PathKind::Spline => {
            let p = &keys[k.saturating_sub(1)];
            let q = &keys[(k + 2).min(n - 1)];
            let mut pos = [0.0; 3];
            let mut look = [0.0; 3];
            for i in 0..3 {
                pos[i] = catmull(p.pos[i], a.pos[i], b.pos[i], q.pos[i], s);
                look[i] = catmull(p.look_at[i], a.look_at[i], b.look_at[i], q.look_at[i], s);
            }
            (pos, look)
        }
    };
    let l = |x: f64, y: f64| x + (y - x) * s;
    Camera { pos, look_at, focal_mm: l(a.focal_mm, b.focal_mm), aperture: l(a.aperture, b.aperture), focus_m: l(a.focus_m, b.focus_m), roll_deg: l(a.roll_deg, b.roll_deg) }
}

fn shake_wave(freq: f64, phase: f64, tau: f64) -> f64 {
    let w = std::f64::consts::TAU * freq * tau;
    ((w + phase).sin() + 0.5 * (2.17 * w + 1.3 * phase + 1.0).sin()) / 1.5
}

impl Shot {
    pub fn duration_ms(&self) -> f64 {
        self.out_end_ms - self.out_start_ms
    }

    /// The camera at program time `t_ms` (may lie outside the shot during a dissolve: the timing
    /// clamps, the shake goes on). This is the reference the renderer must match.
    pub fn camera_at(&self, t_ms: f64) -> Camera {
        let u = timing_u(&self.timing, t_ms);
        let mut c = path_at(&self.keys, self.path, u);
        if let Some(sh) = &self.rig.shake {
            let tau = t_ms / 1000.0;
            let reach = v::len(v::sub(c.look_at, c.pos)) * sh.rot_amp_deg.to_radians().tan();
            for i in 0..3 {
                c.pos[i] += sh.pos_amp_m * shake_wave(sh.freq_hz, sh.phases[i], tau);
                c.look_at[i] += reach * shake_wave(sh.freq_hz, sh.phases[i + 3], tau);
            }
        }
        c
    }

    /// Track time (ms) at which the light show is evaluated at program time `t_ms`.
    pub fn show_ms_at(&self, t_ms: f64) -> f64 {
        let k = &self.show_time;
        if k.is_empty() {
            return self.src_start_ms + (t_ms - self.out_start_ms);
        }
        if t_ms <= k[0].t_ms {
            return k[0].show_ms + (t_ms - k[0].t_ms);
        }
        let n = k.len();
        if t_ms >= k[n - 1].t_ms {
            return k[n - 1].show_ms + (t_ms - k[n - 1].t_ms);
        }
        let mut i = 0;
        while i + 2 < n && t_ms >= k[i + 1].t_ms {
            i += 1;
        }
        let x = (t_ms - k[i].t_ms) / (k[i + 1].t_ms - k[i].t_ms);
        k[i].show_ms + (k[i + 1].show_ms - k[i].show_ms) * x
    }

    /// Peak linear (m/s) and view-direction (deg/s) speed of the move, shake excluded.
    pub fn peak_speed(&self) -> (f64, f64) {
        let n = ((self.duration_ms() / 20.0).ceil() as usize).clamp(8, 600);
        let dt = self.duration_ms() / n as f64;
        let cam = |i: usize| path_at(&self.keys, self.path, timing_u(&self.timing, self.out_start_ms + dt * i as f64));
        let (mut lin, mut ang) = (0.0f64, 0.0f64);
        let mut prev = cam(0);
        for i in 1..=n {
            let c = cam(i);
            lin = lin.max(v::len(v::sub(c.pos, prev.pos)) / (dt / 1000.0));
            let (a, b) = (v::norm(v::sub(prev.look_at, prev.pos)), v::norm(v::sub(c.look_at, c.pos)));
            ang = ang.max(v::dot(a, b).clamp(-1.0, 1.0).acos().to_degrees() / (dt / 1000.0));
            prev = c;
        }
        (lin, ang)
    }
}

impl Edl {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("edl serialises")
    }

    pub fn from_json(s: &str) -> Result<Edl, String> {
        let e: Edl = serde_json::from_str(s).map_err(|e| e.to_string())?;
        if e.edl_version > EDL_VERSION {
            return Err(format!("EDL version {} is newer than this build ({EDL_VERSION})", e.edl_version));
        }
        Ok(e)
    }

    /// The shot on screen at program time `t_ms` (the incoming one at a cut).
    pub fn shot_at(&self, t_ms: f64) -> Option<&Shot> {
        self.shots.iter().find(|s| t_ms >= s.out_start_ms && t_ms < s.out_end_ms).or(self.shots.last())
    }

    /// Everything that must hold for a renderer to trust the file. Empty = valid.
    pub fn validate(&self) -> Vec<String> {
        let mut e = Vec::new();
        let eps = 0.011; // times are rounded to 0.001 ms
        if self.edl_version != EDL_VERSION {
            e.push(format!("edl_version {}", self.edl_version));
        }
        if self.shots.is_empty() {
            e.push("no shots".into());
            return e;
        }
        if !(self.track.bpm > 0.0) {
            e.push("track.bpm must be positive".into());
        }
        // audio: back to back from 0 to the end, inside the track
        let mut t = 0.0;
        for (i, a) in self.program.audio.iter().enumerate() {
            if (a.out_start_ms - t).abs() > eps {
                e.push(format!("audio {i}: starts at {} not {t}", a.out_start_ms));
            }
            if a.src_end_ms <= a.src_start_ms || a.src_start_ms < -eps || a.src_end_ms > self.track.duration_ms + eps {
                e.push(format!("audio {i}: source range {}..{} outside the track", a.src_start_ms, a.src_end_ms));
            }
            t = a.out_start_ms + (a.src_end_ms - a.src_start_ms);
        }
        if (t - self.program.duration_ms).abs() > eps {
            e.push(format!("audio covers {t} ms, program is {} ms", self.program.duration_ms));
        }
        let [lo, hi] = self.venue.camera_bounds;
        let mut t = 0.0;
        for (i, s) in self.shots.iter().enumerate() {
            let tag = format!("shot {} ({})", s.id, s.name);
            if (s.out_start_ms - t).abs() > eps {
                e.push(format!("{tag}: starts at {} not {t}", s.out_start_ms));
            }
            if s.out_end_ms <= s.out_start_ms {
                e.push(format!("{tag}: empty"));
            }
            t = s.out_end_ms;
            if ((s.src_end_ms - s.src_start_ms) - s.duration_ms()).abs() > eps {
                e.push(format!("{tag}: source and program lengths differ"));
            }
            if s.src_start_ms < -eps || s.src_end_ms > self.track.duration_ms + eps {
                e.push(format!("{tag}: source outside the track"));
            }
            if s.keys.is_empty() {
                e.push(format!("{tag}: no keys"));
                continue;
            }
            if s.keys[0].u != 0.0 || (s.keys.len() > 1 && s.keys[s.keys.len() - 1].u != 1.0) {
                e.push(format!("{tag}: key u must run 0..1"));
            }
            for (k, key) in s.keys.iter().enumerate() {
                if k > 0 && key.u <= s.keys[k - 1].u {
                    e.push(format!("{tag}: key {k} u not increasing"));
                }
                if !(8.0..=400.0).contains(&key.focal_mm) || !(0.7..=32.0).contains(&key.aperture) || !(key.focus_m > 0.0) || key.roll_deg.abs() > 45.0 {
                    e.push(format!("{tag}: key {k} lens out of range"));
                }
                for a in 0..3 {
                    if !key.pos[a].is_finite() || !key.look_at[a].is_finite() || key.pos[a] < lo[a] - 1e-6 || key.pos[a] > hi[a] + 1e-6 {
                        e.push(format!("{tag}: key {k} position {:?} outside the room", key.pos));
                        break;
                    }
                }
                if v::len(v::sub(key.look_at, key.pos)) < 0.05 {
                    e.push(format!("{tag}: key {k} looks at itself"));
                }
            }
            if s.timing.len() < 2 {
                e.push(format!("{tag}: timing needs 2 keys"));
            } else {
                let (f, l) = (&s.timing[0], &s.timing[s.timing.len() - 1]);
                if (f.t_ms - s.out_start_ms).abs() > eps || (l.t_ms - s.out_end_ms).abs() > eps {
                    e.push(format!("{tag}: timing must span the shot"));
                }
                for w in s.timing.windows(2) {
                    if w[1].t_ms <= w[0].t_ms || w[1].u < w[0].u || !(0.0..=1.0).contains(&w[1].u) || !(0.0..=1.0).contains(&w[0].u) {
                        e.push(format!("{tag}: timing not monotone in 0..1"));
                        break;
                    }
                }
            }
            if !s.show_time.is_empty() {
                let (f, l) = (&s.show_time[0], &s.show_time[s.show_time.len() - 1]);
                if (f.t_ms - s.out_start_ms).abs() > eps || (l.t_ms - s.out_end_ms).abs() > eps {
                    e.push(format!("{tag}: show_time must span the shot"));
                }
                if (l.show_ms - s.src_end_ms).abs() > eps {
                    e.push(format!("{tag}: show_time must end in sync with the audio"));
                }
                for w in s.show_time.windows(2) {
                    if w[1].t_ms <= w[0].t_ms || w[1].show_ms < w[0].show_ms {
                        e.push(format!("{tag}: show_time not monotone"));
                        break;
                    }
                }
                if f.show_ms < -eps || l.show_ms > self.track.duration_ms + eps {
                    e.push(format!("{tag}: show_time outside the track"));
                }
            }
            let (lin, ang) = s.peak_speed();
            if lin > s.rig.kind.max_speed() * 1.02 + 1e-9 {
                e.push(format!("{tag}: {lin:.2} m/s exceeds the {:?} limit {}", s.rig.kind, s.rig.kind.max_speed()));
            }
            if ang > MAX_PAN_DEG_S * 1.02 {
                e.push(format!("{tag}: pans at {ang:.0}°/s"));
            }
            if s.rig.kind == RigKind::BeamFollow && s.rig.fixture.is_none() {
                e.push(format!("{tag}: beam_follow without a fixture"));
            }
            if s.transition_in.duration_ms < 0.0 || s.transition_in.duration_ms > s.duration_ms() + eps {
                e.push(format!("{tag}: transition longer than the shot"));
            }
            if i + 1 < self.shots.len() && s.transition_out != self.shots[i + 1].transition_in {
                e.push(format!("{tag}: transition_out differs from the next shot's transition_in"));
            }
            if s.why.trim().is_empty() {
                e.push(format!("{tag}: no why"));
            }
        }
        if (t - self.program.duration_ms).abs() > eps {
            e.push(format!("shots cover {t} ms, program is {} ms", self.program.duration_ms));
        }
        if self.shots[0].transition_in.kind != TransitionKind::FadeIn && self.shots[0].transition_in.kind != TransitionKind::Cut {
            e.push("first shot must fade in or cut in".into());
        }
        for o in &self.overlays {
            if o.end_ms <= o.start_ms || o.start_ms < -eps || o.end_ms > self.program.duration_ms + eps {
                e.push(format!("overlay {:?}: outside the program", o.text));
            }
        }
        e
    }
}
