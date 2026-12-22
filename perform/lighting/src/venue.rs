//! Venue model: fixtures (channel layout + patch), groups. Stored as JSON in
//! `~/summit/data/lighting/venues/<name>.json`. Imported from SoundSwitch by
//! `soundswitch::venues`, or written by hand / by the UI.

use serde::{Deserialize, Serialize};

pub const VENUE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Venue {
    pub version: u32,
    pub name: String,
    /// Where it came from ("SoundSwitch: <project>/SoundSwitchVenues.bin, venue MAIN").
    #[serde(default)]
    pub source: String,
    pub fixtures: Vec<Fixture>,
    /// Named fixture groups shows refer to ("all" is implicit).
    #[serde(default)]
    pub groups: Vec<Group>,
    /// Import notes / assumptions for the "why" view.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Fixture {
    /// Stable id (the SoundSwitch instance id when imported; scripts reference it).
    pub id: u32,
    pub name: String,
    /// Fixture type ("wedge", "bar", "par", "mover", "effect", "other"): the visualizer's model.
    #[serde(default)]
    pub kind: String,
    /// Profile (model) name and maker, e.g. "Rockwedge LED 54W RGBWA+UV" / "Rockville".
    #[serde(default)]
    pub profile: String,
    #[serde(default)]
    pub maker: String,
    /// Mode name ("Mode 2") and the channel layout of that mode.
    #[serde(default)]
    pub mode: String,
    /// 0-based universe (Art-Net universe; SoundSwitch "Universe One" = 0).
    pub universe: u16,
    /// 1-based DMX start address.
    pub address: u16,
    pub channels: Vec<Channel>,
    /// Number of colour cells (pixels); channels name their cell. 1 for most fixtures.
    #[serde(default = "one_u16")]
    pub cells: u16,
    /// Stage position in metres (x right, y up, z towards the audience) for the visualizer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 3]>,
    /// Beam angle in degrees (visualizer), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beam_angle: Option<f32>,
    /// Beam direction at rest (unit vector, same axes as `position`). None = the visualizer's
    /// default per kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim: Option<[f32; 3]>,
    /// "floor" | "truss" | "wall" (visualizer model placement). None = truss when y > 2 m.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount: Option<String>,
    /// The fixture-profile id it was patched from (`profiles::library`), for the venue editor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    /// [spatial] Pixel fixtures mounted upside down: DMX cell 1 is at the top, so the output writes
    /// logical cell k (0 = bottom) to segment `cells - k`. Effects, viz and previews stay logical.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flip: bool,
}

fn one_u16() -> u16 {
    1
}

impl Fixture {
    pub fn footprint(&self) -> u16 {
        self.channels.iter().map(|c| c.offset + 1).max().unwrap_or(0)
    }
    pub fn has(&self, k: ChannelKind) -> bool {
        self.channels.iter().any(|c| c.kind == k)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Channel {
    /// 0-based offset from the fixture's start address.
    pub offset: u16,
    pub kind: ChannelKind,
    /// The profile's own name for it ("Function Speed").
    #[serde(default)]
    pub name: String,
    /// Colour cell (0-based) for per-cell fixtures.
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub cell: u16,
    /// Value sent when nothing drives this channel (strobe open, no macro, pan centre …).
    #[serde(default)]
    pub default: u8,
}

fn is_zero_u16(x: &u16) -> bool {
    *x == 0
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Intensity,
    Red,
    Green,
    Blue,
    White,
    Amber,
    Uv,
    Strobe,
    /// Built-in programs / colour macros (left at `default`).
    Function,
    FunctionSpeed,
    Pan,
    PanFine,
    Tilt,
    TiltFine,
    Gobo,
    ColorWheel,
    /// Fog / haze output (0 = off). Driven only by the fog controller (`live::Fog`), never by shows,
    /// the master dimmer or blackout.
    Fog,
    /// Fog machine fan / haze fan speed (rests at `default`).
    FogFan,
    Other,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    /// Fixture ids, in effect order (chases run in this order).
    pub fixtures: Vec<u32>,
}

impl Venue {
    pub fn from_json(s: &str) -> Result<Venue, String> {
        let v: Venue = serde_json::from_str(s).map_err(|e| format!("venue JSON: {e}"))?;
        if v.version > VENUE_VERSION {
            return Err(format!("venue version {} is newer than this build", v.version));
        }
        Ok(v)
    }

    pub fn to_json_pretty(&self) -> String {
        serde_json::to_string_pretty(self).expect("venue serialises")
    }

    pub fn path_for(name: &str) -> std::path::PathBuf {
        crate::data_dir().join("venues").join(format!("{}.json", crate::show::sanitize(name)))
    }

    pub fn load(name: &str) -> Result<Venue, String> {
        let p = Venue::path_for(name);
        let s = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        Venue::from_json(&s)
    }

    pub fn save(&self) -> Result<std::path::PathBuf, String> {
        let p = Venue::path_for(&self.name);
        crate::write_atomic(&p, self.to_json_pretty().as_bytes())?;
        Ok(p)
    }

    /// Fixture indices (into `fixtures`) for a show's group name: a venue group, "all", or
    /// "fixture:<id>". Unknown names resolve to nothing.
    pub fn resolve_group(&self, name: &str) -> Vec<usize> {
        if name == "all" {
            return (0..self.fixtures.len()).collect();
        }
        if let Some(id) = name.strip_prefix("fixture:").and_then(|s| s.parse::<u32>().ok()) {
            return self.fixtures.iter().position(|f| f.id == id).into_iter().collect();
        }
        match self.groups.iter().find(|g| g.name == name) {
            Some(g) => g.fixtures.iter().filter_map(|id| self.fixtures.iter().position(|f| f.id == *id)).collect(),
            None => vec![],
        }
    }

    /// [rig] Fixture indices for each of a show's group tracks. The rig's own groups and fixture ids win. A show
    /// written for another rig (none of the names it needs exist here) is fitted instead of staying dark:
    /// "wedges" = the washes (everything that isn't a bar), "bars" = the bars, both left to right; single-fixture
    /// tracks (imported SoundSwitch scripts) are spread over this rig's lights in order, washes then bars.
    pub fn resolve_show(&self, names: &[&str]) -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = names.iter().map(|n| self.resolve_group(n)).collect();
        if out.iter().all(|g| !g.is_empty()) {
            return out;
        }
        let x = |i: usize| self.fixtures[i].position.map(|p| p[0]).unwrap_or(0.0);
        let pick = |bars: bool| -> Vec<usize> {
            let mut v: Vec<usize> = (0..self.fixtures.len())
                .filter(|&i| {
                    let f = &self.fixtures[i];
                    (f.kind == "bar") == bars && f.kind != "fog" && !f.has(ChannelKind::Fog)
                })
                .collect();
            v.sort_by(|a, b| x(*a).total_cmp(&x(*b)));
            v
        };
        let (washes, bars) = (pick(false), pick(true));
        let has_group = |n: &str| self.groups.iter().any(|g| g.name == n);
        for (n, g) in names.iter().zip(out.iter_mut()) {
            // a group the rig defines (even an empty one) is the user's say
            if !g.is_empty() || has_group(n) {
                continue;
            }
            match *n {
                "wedges" => *g = if washes.is_empty() { bars.clone() } else { washes.clone() },
                "bars" => *g = bars.clone(),
                _ => {}
            }
        }
        // Single-fixture tracks: only when the rig has none of them (a light removed from the show's own rig stays out).
        let singles: Vec<usize> = (0..names.len()).filter(|&i| names[i].starts_with("fixture:")).collect();
        if !singles.is_empty() && singles.iter().all(|&i| out[i].is_empty()) {
            let lights: Vec<usize> = washes.iter().chain(&bars).copied().collect();
            for (j, &fx) in lights.iter().enumerate() {
                out[singles[j * singles.len() / lights.len()]].push(fx);
            }
        }
        out
    }

    /// Universes used (sorted).
    pub fn universes(&self) -> Vec<u16> {
        let mut u: Vec<u16> = self.fixtures.iter().map(|f| f.universe).collect();
        u.sort_unstable();
        u.dedup();
        u
    }

    /// Overlapping or out-of-range patches, as human-readable problems.
    pub fn check(&self) -> Vec<String> {
        let mut out = vec![];
        for (i, a) in self.fixtures.iter().enumerate() {
            let end = a.address as u32 + a.footprint() as u32 - 1;
            if a.address == 0 || end > 512 {
                out.push(format!("{}: address {}..{} outside 1..512", a.name, a.address, end));
            }
            for b in &self.fixtures[i + 1..] {
                if a.universe != b.universe {
                    continue;
                }
                let (a0, a1) = (a.address as u32, end);
                let (b0, b1) = (b.address as u32, b.address as u32 + b.footprint() as u32 - 1);
                if a0 <= b1 && b0 <= a1 {
                    out.push(format!("{} and {} overlap on universe {}", a.name, b.name, a.universe));
                }
            }
        }
        out
    }
}
