//! Fixture-profile library and venue editing (the venue editor's engine side).
//!
//! Profiles: built-in generic ones (RGB / RGBW / RGBWA+UV par, LED bar with cells, moving head spot
//! and RGBW wash, fog, hazer, strobe, derby), the profiles of fixtures already in saved venues (e.g.
//! MAIN's Rockwedge and OPPSK bar), and the user's own (`~/summit/data/lighting/profiles/<id>.json`).
//! Venues: `venues/<name>.json` (venue.rs); `VenueEditor` applies `VenueOp`s with undo / redo.

use serde::{Deserialize, Serialize};

use crate::venue::{Channel, ChannelKind, Fixture, Group, Venue, VENUE_VERSION};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProfileMode {
    pub name: String,
    pub channels: Vec<Channel>,
    /// Colour cells (pixels) in this mode.
    #[serde(default = "one")]
    pub cells: u16,
}

fn one() -> u16 {
    1
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FixtureProfile {
    /// "generic-rgb-par", "venue:MAIN:Rockwedge LED 54W RGBWA+UV", "user-…".
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub maker: String,
    /// Visualizer / venue kind: par, bar, wedge, mover, fog, strobe, effect, other.
    pub kind: String,
    pub modes: Vec<ProfileMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beam_angle: Option<f32>,
    /// "builtin" | "venue" | "user".
    #[serde(default)]
    pub origin: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

fn ch(offset: u16, kind: ChannelKind, name: &str, default: u8) -> Channel {
    Channel { offset, kind, name: name.into(), cell: 0, default }
}

fn layout(spec: &[(ChannelKind, &str, u8)]) -> Vec<Channel> {
    spec.iter().enumerate().map(|(i, (k, n, d))| ch(i as u16, *k, n, *d)).collect()
}

fn mode(name: &str, spec: &[(ChannelKind, &str, u8)]) -> ProfileMode {
    ProfileMode { name: name.into(), channels: layout(spec), cells: 1 }
}

/// A bar with `cells` RGB cells, optionally led by dimmer + strobe channels.
fn bar_mode(name: &str, cells: u16, head: &[(ChannelKind, &str, u8)]) -> ProfileMode {
    let mut chs = layout(head);
    let mut o = chs.len() as u16;
    for c in 0..cells {
        for (k, n) in [(ChannelKind::Red, "Red"), (ChannelKind::Green, "Green"), (ChannelKind::Blue, "Blue")] {
            chs.push(Channel { offset: o, kind: k, name: format!("{n} {}", c + 1), cell: c, default: 0 });
            o += 1;
        }
    }
    ProfileMode { name: name.into(), channels: chs, cells }
}

fn builtin(id: &str, name: &str, kind: &str, beam: Option<f32>, modes: Vec<ProfileMode>, notes: &[&str]) -> FixtureProfile {
    FixtureProfile {
        id: id.into(),
        name: name.into(),
        maker: "Generic".into(),
        kind: kind.into(),
        modes,
        beam_angle: beam,
        origin: "builtin".into(),
        notes: notes.iter().map(|s| s.to_string()).collect(),
    }
}

/// The built-in generic profiles.
pub fn builtins() -> Vec<FixtureProfile> {
    let mut v = builtins_generic();
    v.push(crate::pixels::venue::oppsk_profile()); // [pixels] the MAIN bars with their pixel modes
    v
}

fn builtins_generic() -> Vec<FixtureProfile> {
    use ChannelKind::*;
    vec![
        builtin(
            "generic-rgb-par",
            "LED par RGB",
            "par",
            Some(25.0),
            vec![
                mode("3ch RGB", &[(Red, "Red", 0), (Green, "Green", 0), (Blue, "Blue", 0)]),
                mode("4ch DRGB", &[(Intensity, "Dimmer", 0), (Red, "Red", 0), (Green, "Green", 0), (Blue, "Blue", 0)]),
                mode(
                    "7ch",
                    &[(Intensity, "Dimmer", 0), (Red, "Red", 0), (Green, "Green", 0), (Blue, "Blue", 0), (Strobe, "Strobe", 0), (Function, "Program", 0), (FunctionSpeed, "Speed", 0)],
                ),
            ],
            &[],
        ),
        builtin(
            "generic-rgbw-par",
            "LED par RGBW",
            "par",
            Some(25.0),
            vec![
                mode("4ch RGBW", &[(Red, "Red", 0), (Green, "Green", 0), (Blue, "Blue", 0), (White, "White", 0)]),
                mode("5ch DRGBW", &[(Intensity, "Dimmer", 0), (Red, "Red", 0), (Green, "Green", 0), (Blue, "Blue", 0), (White, "White", 0)]),
                mode(
                    "8ch",
                    &[
                        (Intensity, "Dimmer", 0),
                        (Red, "Red", 0),
                        (Green, "Green", 0),
                        (Blue, "Blue", 0),
                        (White, "White", 0),
                        (Strobe, "Strobe", 0),
                        (Function, "Program", 0),
                        (FunctionSpeed, "Speed", 0),
                    ],
                ),
            ],
            &[],
        ),
        builtin(
            "generic-rgbwau-par",
            "LED par RGBWA+UV",
            "par",
            Some(25.0),
            vec![
                mode("6ch RGBWAUV", &[(Red, "Red", 0), (Green, "Green", 0), (Blue, "Blue", 0), (White, "White", 0), (Amber, "Amber", 0), (Uv, "UV", 0)]),
                mode(
                    "7ch DRGBWAUV",
                    &[(Intensity, "Dimmer", 0), (Red, "Red", 0), (Green, "Green", 0), (Blue, "Blue", 0), (White, "White", 0), (Amber, "Amber", 0), (Uv, "UV", 0)],
                ),
                mode(
                    "10ch",
                    &[
                        (Intensity, "Dimmer", 0),
                        (Red, "Red", 0),
                        (Green, "Green", 0),
                        (Blue, "Blue", 0),
                        (White, "White", 0),
                        (Amber, "Amber", 0),
                        (Uv, "UV", 0),
                        (Strobe, "Strobe", 0),
                        (Function, "Program", 0),
                        (FunctionSpeed, "Speed", 0),
                    ],
                ),
            ],
            &[],
        ),
        builtin(
            "generic-led-bar",
            "LED bar (RGB cells)",
            "bar",
            Some(30.0),
            vec![
                bar_mode("3ch RGB (whole bar)", 1, &[]),
                bar_mode("12ch 4 cells", 4, &[]),
                bar_mode("24ch 8 cells", 8, &[]),
                bar_mode("26ch dimmer + strobe + 8 cells", 8, &[(Intensity, "Dimmer", 0), (Strobe, "Strobe", 0)]),
            ],
            &["Cells take the group's colour together (per-cell effects are not rendered yet)."],
        ),
        builtin(
            "generic-moving-head-spot",
            "Moving head spot",
            "mover",
            Some(15.0),
            vec![
                mode(
                    "9ch",
                    &[
                        (Pan, "Pan", 128),
                        (Tilt, "Tilt", 128),
                        (ColorWheel, "Colour wheel", 0),
                        (Gobo, "Gobo", 0),
                        (Strobe, "Shutter", 255),
                        (Intensity, "Dimmer", 0),
                        (FunctionSpeed, "Pan/tilt speed", 0),
                        (Function, "Auto / sound", 0),
                        (Other, "Reset", 0),
                    ],
                ),
                mode(
                    "11ch",
                    &[
                        (Pan, "Pan", 128),
                        (PanFine, "Pan fine", 0),
                        (Tilt, "Tilt", 128),
                        (TiltFine, "Tilt fine", 0),
                        (FunctionSpeed, "Pan/tilt speed", 0),
                        (Intensity, "Dimmer", 0),
                        (Strobe, "Shutter", 255),
                        (ColorWheel, "Colour wheel", 0),
                        (Gobo, "Gobo", 0),
                        (Function, "Auto / sound", 0),
                        (Other, "Reset", 0),
                    ],
                ),
            ],
            &["Shutter rests at 255 (open on most units): check the manual. Pan/tilt rest at centre; aim it in the venue editor."],
        ),
        builtin(
            "generic-moving-head-wash",
            "Moving head wash RGBW",
            "mover",
            Some(20.0),
            vec![mode(
                "13ch",
                &[
                    (Pan, "Pan", 128),
                    (PanFine, "Pan fine", 0),
                    (Tilt, "Tilt", 128),
                    (TiltFine, "Tilt fine", 0),
                    (FunctionSpeed, "Pan/tilt speed", 0),
                    (Intensity, "Dimmer", 0),
                    (Strobe, "Shutter", 255),
                    (Red, "Red", 0),
                    (Green, "Green", 0),
                    (Blue, "Blue", 0),
                    (White, "White", 0),
                    (Function, "Auto / sound", 0),
                    (Other, "Reset", 0),
                ],
            )],
            &["Shutter rests at 255 (open on most units): check the manual."],
        ),
        builtin(
            "generic-fog",
            "Fog machine (DMX)",
            "fog",
            None,
            vec![mode("1ch", &[(Fog, "Fog", 0)]), mode("2ch fog + fan", &[(Fog, "Fog", 0), (FogFan, "Fan", 0)])],
            &["Driven only by the fog controls (arm, burst, timer, before drop) with safety limits; never by shows, the dimmer or blackout."],
        ),
        builtin(
            "generic-hazer",
            "Hazer (DMX)",
            "fog",
            None,
            vec![mode("2ch haze + fan", &[(Fog, "Haze", 0), (FogFan, "Fan", 128)])],
            &["Haze output follows the fog controls; the fan rests at 50 %."],
        ),
        builtin(
            "generic-strobe",
            "Strobe",
            "strobe",
            Some(90.0),
            vec![mode("1ch dimmer", &[(Intensity, "Dimmer", 0)]), mode("2ch dimmer + rate", &[(Intensity, "Dimmer", 0), (Strobe, "Rate", 0)])],
            &["Flashes come from Summit's software strobe (dimmer gating); the rate channel rests at 0."],
        ),
        builtin(
            "generic-derby",
            "Derby / effect light",
            "effect",
            Some(60.0),
            vec![
                mode(
                    "6ch",
                    &[(Intensity, "Dimmer", 0), (Red, "Red", 0), (Green, "Green", 0), (Blue, "Blue", 0), (Strobe, "Strobe", 0), (FunctionSpeed, "Rotation", 64)],
                ),
                mode("3ch macro", &[(Function, "Colour macro", 0), (Strobe, "Strobe", 0), (FunctionSpeed, "Rotation", 64)]),
            ],
            &["The 3ch macro mode has no dimmer or RGB: it stays at its rest values."],
        ),
    ]
}

fn profiles_dir() -> std::path::PathBuf {
    crate::data_dir().join("profiles")
}

/// Profiles of fixtures in saved venues (one per profile name + mode), e.g. MAIN's Rockwedge.
pub fn from_venues() -> Vec<FixtureProfile> {
    let mut out: Vec<FixtureProfile> = vec![];
    let names: Vec<String> = std::fs::read_dir(crate::data_dir().join("venues"))
        .map(|d| d.flatten().filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(str::to_string)).collect())
        .unwrap_or_default();
    for n in names {
        let Ok(v) = Venue::load(&n) else { continue };
        for f in &v.fixtures {
            if f.profile_id.as_deref().map(|p| p.starts_with("generic-") || p.starts_with("user-")).unwrap_or(false) {
                continue;
            }
            let id = format!("venue:{}", f.profile);
            let m = ProfileMode { name: if f.mode.is_empty() { "default".into() } else { f.mode.clone() }, channels: f.channels.clone(), cells: f.cells };
            match out.iter_mut().find(|p| p.id == id) {
                Some(p) => {
                    if !p.modes.iter().any(|x| x.name == m.name) {
                        p.modes.push(m);
                    }
                }
                None => out.push(FixtureProfile {
                    id,
                    name: f.profile.clone(),
                    maker: f.maker.clone(),
                    kind: f.kind.clone(),
                    modes: vec![m],
                    beam_angle: f.beam_angle,
                    origin: "venue".into(),
                    notes: vec![format!("from venue {}", v.name)],
                }),
            }
        }
    }
    out
}

pub fn user_profiles() -> Vec<FixtureProfile> {
    let mut out: Vec<FixtureProfile> = std::fs::read_dir(profiles_dir())
        .map(|d| d.flatten().filter_map(|e| serde_json::from_str(&std::fs::read_to_string(e.path()).ok()?).ok()).collect())
        .unwrap_or_default();
    out.sort_by(|a: &FixtureProfile, b| a.name.cmp(&b.name));
    out
}

/// Everything the venue editor can patch: built-ins, then venue-derived, then the user's.
pub fn library() -> Vec<FixtureProfile> {
    let mut v = builtins();
    v.extend(from_venues());
    v.extend(user_profiles());
    v
}

pub fn find(id: &str) -> Result<FixtureProfile, String> {
    library().into_iter().find(|p| p.id == id).ok_or_else(|| format!("no fixture profile {id:?}"))
}

/// Save a user profile (id gets a "user-" prefix if missing). Checks channel offsets are unique.
pub fn put_profile(mut p: FixtureProfile) -> Result<FixtureProfile, String> {
    if p.name.trim().is_empty() || p.modes.is_empty() {
        return Err("a profile needs a name and at least one mode".into());
    }
    for m in &p.modes {
        let mut offs: Vec<u16> = m.channels.iter().map(|c| c.offset).collect();
        offs.sort_unstable();
        let n = offs.len();
        offs.dedup();
        if offs.len() != n {
            return Err(format!("mode {:?}: two channels share an offset", m.name));
        }
    }
    if !p.id.starts_with("user-") {
        p.id = format!("user-{}", crate::show::sanitize(if p.id.is_empty() { &p.name } else { &p.id }).to_lowercase());
    }
    p.origin = "user".into();
    let path = profiles_dir().join(format!("{}.json", crate::show::sanitize(&p.id)));
    crate::write_atomic(&path, serde_json::to_string_pretty(&p).unwrap().as_bytes())?;
    Ok(p)
}

pub fn delete_profile(id: &str) -> Result<(), String> {
    if !id.starts_with("user-") {
        return Err("only your own profiles can be deleted".into());
    }
    let path = profiles_dir().join(format!("{}.json", crate::show::sanitize(id)));
    std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))
}

// ------------------------------------------------------------------ venue editing

/// Venue editor operations (JSON: `{"op":"add_fixture","profile":"generic-rgb-par","mode":"7ch"}`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum VenueOp {
    /// Patch `count` (default 1) fixtures of a profile. Unset universe/address = next free slot;
    /// positions start at `position` and step by `spacing`; added to `group` if given.
    AddFixture {
        profile: String,
        #[serde(default)]
        mode: Option<String>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        universe: Option<u16>,
        #[serde(default)]
        address: Option<u16>,
        #[serde(default)]
        position: Option<[f32; 3]>,
        #[serde(default)]
        spacing: Option<[f32; 3]>,
        #[serde(default)]
        aim: Option<[f32; 3]>,
        #[serde(default)]
        mount: Option<String>,
        #[serde(default)]
        count: Option<u32>,
        #[serde(default)]
        group: Option<String>,
    },
    RemoveFixture { id: u32 },
    Patch { id: u32, universe: u16, address: u16 },
    /// Give the fixtures (default: all) consecutive free addresses, from address 1 of `universe`
    /// (default: each fixture's own).
    AutoPatch {
        #[serde(default)]
        ids: Option<Vec<u32>>,
        #[serde(default)]
        universe: Option<u16>,
    },
    /// 3D placement: position (m), aim (unit vector), mount, beam angle. `clear_aim` resets the aim
    /// to the visualizer's default.
    Place {
        id: u32,
        #[serde(default)]
        position: Option<[f32; 3]>,
        #[serde(default)]
        aim: Option<[f32; 3]>,
        #[serde(default)]
        clear_aim: bool,
        #[serde(default)]
        mount: Option<String>,
        #[serde(default)]
        beam_angle: Option<f32>,
    },
    RenameFixture { id: u32, name: String },
    /// Switch a fixture to another mode of its profile (channel layout replaced).
    SetMode { id: u32, mode: String },
    SetGroup { name: String, fixtures: Vec<u32> },
    AddToGroup { name: String, ids: Vec<u32> },
    RemoveFromGroup { name: String, ids: Vec<u32> },
    DeleteGroup { name: String },
    RenameGroup { from: String, to: String },
    /// Reorder fixtures (chase order of "all" and of new groups).
    MoveFixture { id: u32, to: usize },
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct VenueEditResult {
    /// Fixture ids an op added.
    pub ids: Vec<u32>,
    /// Patch problems after the op (overlaps, out of range): shown, not blocking.
    pub problems: Vec<String>,
    pub can_undo: usize,
    pub can_redo: usize,
    pub dirty: bool,
}

pub struct VenueEditor {
    pub venue: Venue,
    undo: Vec<Venue>,
    redo: Vec<Venue>,
    pub dirty: bool,
}

/// First address in `universe` where `footprint` channels fit without overlapping (skipping `skip`).
pub fn free_address(v: &Venue, universe: u16, footprint: u16, skip: Option<u32>) -> Option<u16> {
    let mut used = [false; 513];
    for f in &v.fixtures {
        if f.universe != universe || Some(f.id) == skip {
            continue;
        }
        for a in f.address..f.address.saturating_add(f.footprint()) {
            if (a as usize) < used.len() {
                used[a as usize] = true;
            }
        }
    }
    let fp = footprint.max(1) as usize;
    let mut a = 1usize;
    while a + fp - 1 <= 512 {
        if (a..a + fp).all(|x| !used[x]) {
            return Some(a as u16);
        }
        a += 1;
    }
    None
}

fn next_id(v: &Venue) -> u32 {
    v.fixtures.iter().map(|f| f.id).max().unwrap_or(0) + 1
}

fn fx_mut(v: &mut Venue, id: u32) -> Result<&mut Fixture, String> {
    v.fixtures.iter_mut().find(|f| f.id == id).ok_or_else(|| format!("no fixture {id}"))
}

fn norm_aim(a: [f32; 3]) -> Result<[f32; 3], String> {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    if !(l > 1e-3) {
        return Err("aim must be a non-zero direction".into());
    }
    Ok([a[0] / l, a[1] / l, a[2] / l])
}

fn check_mount(m: &str) -> Result<(), String> {
    if ["floor", "truss", "wall"].contains(&m) {
        Ok(())
    } else {
        Err(format!("mount must be floor, truss or wall (got {m:?})"))
    }
}

pub fn apply_venue_op(v: &mut Venue, op: &VenueOp) -> Result<Vec<u32>, String> {
    match op {
        VenueOp::AddFixture { profile, mode, name, universe, address, position, spacing, aim, mount, count, group } => {
            let p = find(profile)?;
            let m = match mode {
                Some(n) => p.modes.iter().find(|m| &m.name == n).ok_or_else(|| format!("profile {} has no mode {n:?}", p.name))?,
                None => p.modes.last().ok_or("profile has no modes")?,
            };
            if let Some(mt) = mount {
                check_mount(mt)?;
            }
            let aim = aim.map(norm_aim).transpose()?;
            let n = count.unwrap_or(1).clamp(1, 64);
            let fp = m.channels.iter().map(|c| c.offset + 1).max().unwrap_or(0);
            let mut ids = vec![];
            let existing = v.fixtures.iter().filter(|f| f.profile == p.name).count();
            for k in 0..n {
                let uni = universe.unwrap_or_else(|| v.fixtures.last().map(|f| f.universe).unwrap_or(0));
                let addr = match (address, k) {
                    (Some(a), 0) => *a,
                    _ => free_address(v, uni, fp, None).ok_or_else(|| format!("no room for {fp} channels on universe {uni}"))?,
                };
                let id = next_id(v);
                let pos = position.map(|p0| {
                    let s = spacing.unwrap_or([0.0; 3]);
                    [p0[0] + s[0] * k as f32, p0[1] + s[1] * k as f32, p0[2] + s[2] * k as f32]
                });
                let nm = match name {
                    Some(nm) if n == 1 => nm.clone(),
                    Some(nm) => format!("{nm} {}", k + 1),
                    None => format!("{} {}", p.name, existing + k as usize + 1),
                };
                v.fixtures.push(Fixture {
                    id,
                    name: nm,
                    kind: p.kind.clone(),
                    profile: p.name.clone(),
                    maker: p.maker.clone(),
                    mode: m.name.clone(),
                    universe: uni,
                    address: addr,
                    channels: m.channels.clone(),
                    cells: m.cells,
                    position: pos,
                    beam_angle: p.beam_angle,
                    aim,
                    mount: mount.clone(),
                    profile_id: Some(p.id.clone()),
                    flip: false,
                });
                ids.push(id);
            }
            if let Some(g) = group {
                add_to_group(v, g, &ids);
            }
            Ok(ids)
        }
        VenueOp::RemoveFixture { id } => {
            let n = v.fixtures.len();
            v.fixtures.retain(|f| f.id != *id);
            if v.fixtures.len() == n {
                return Err(format!("no fixture {id}"));
            }
            for g in &mut v.groups {
                g.fixtures.retain(|x| x != id);
            }
            Ok(vec![])
        }
        VenueOp::Patch { id, universe, address } => {
            if *address == 0 || *address > 512 {
                return Err("address must be 1..512".into());
            }
            let f = fx_mut(v, *id)?;
            f.universe = *universe;
            f.address = *address;
            Ok(vec![])
        }
        VenueOp::AutoPatch { ids, universe } => {
            let targets: Vec<u32> = ids.clone().unwrap_or_else(|| v.fixtures.iter().map(|f| f.id).collect());
            // unpatch the targets first, then place them in order
            for id in &targets {
                let f = fx_mut(v, *id)?;
                if let Some(u) = universe {
                    f.universe = *u;
                }
                f.address = 0;
            }
            for id in &targets {
                let (uni, fp) = {
                    let f = fx_mut(v, *id)?;
                    (f.universe, f.footprint())
                };
                let a = free_address(&without_unpatched(v), uni, fp, Some(*id)).ok_or_else(|| format!("no room on universe {uni}"))?;
                fx_mut(v, *id)?.address = a;
            }
            Ok(vec![])
        }
        VenueOp::Place { id, position, aim, clear_aim, mount, beam_angle } => {
            if let Some(m) = mount {
                check_mount(m)?;
            }
            let aim = aim.map(norm_aim).transpose()?;
            let f = fx_mut(v, *id)?;
            if let Some(p) = position {
                if p.iter().any(|x| !x.is_finite()) {
                    return Err("position must be finite".into());
                }
                f.position = Some(*p);
            }
            if *clear_aim {
                f.aim = None;
            } else if aim.is_some() {
                f.aim = aim;
            }
            if let Some(m) = mount {
                f.mount = Some(m.clone());
            }
            if let Some(b) = beam_angle {
                f.beam_angle = Some(b.clamp(1.0, 180.0));
            }
            Ok(vec![])
        }
        VenueOp::RenameFixture { id, name } => {
            if name.trim().is_empty() {
                return Err("name can't be empty".into());
            }
            fx_mut(v, *id)?.name = name.trim().to_string();
            Ok(vec![])
        }
        VenueOp::SetMode { id, mode } => {
            let f = fx_mut(v, *id)?;
            let pid = f.profile_id.clone().unwrap_or_else(|| format!("venue:{}", f.profile));
            let p = find(&pid)?;
            let m = p.modes.iter().find(|m| &m.name == mode).ok_or_else(|| format!("profile {} has no mode {mode:?}", p.name))?;
            let f = fx_mut(v, *id)?;
            f.mode = m.name.clone();
            f.channels = m.channels.clone();
            f.cells = m.cells;
            Ok(vec![])
        }
        VenueOp::SetGroup { name, fixtures } => {
            check_group_name(name)?;
            for id in fixtures {
                fx_mut(v, *id)?;
            }
            match v.groups.iter_mut().find(|g| &g.name == name) {
                Some(g) => g.fixtures = fixtures.clone(),
                None => v.groups.push(Group { name: name.clone(), fixtures: fixtures.clone() }),
            }
            Ok(vec![])
        }
        VenueOp::AddToGroup { name, ids } => {
            check_group_name(name)?;
            for id in ids {
                fx_mut(v, *id)?;
            }
            add_to_group(v, name, ids);
            Ok(vec![])
        }
        VenueOp::RemoveFromGroup { name, ids } => {
            let g = v.groups.iter_mut().find(|g| &g.name == name).ok_or_else(|| format!("no group {name:?}"))?;
            g.fixtures.retain(|x| !ids.contains(x));
            Ok(vec![])
        }
        VenueOp::DeleteGroup { name } => {
            let n = v.groups.len();
            v.groups.retain(|g| &g.name != name);
            if v.groups.len() == n {
                return Err(format!("no group {name:?}"));
            }
            Ok(vec![])
        }
        VenueOp::RenameGroup { from, to } => {
            check_group_name(to)?;
            if v.groups.iter().any(|g| &g.name == to) {
                return Err(format!("group {to:?} exists"));
            }
            let g = v.groups.iter_mut().find(|g| &g.name == from).ok_or_else(|| format!("no group {from:?}"))?;
            g.name = to.clone();
            Ok(vec![])
        }
        VenueOp::MoveFixture { id, to } => {
            let i = v.fixtures.iter().position(|f| f.id == *id).ok_or_else(|| format!("no fixture {id}"))?;
            let f = v.fixtures.remove(i);
            let to = (*to).min(v.fixtures.len());
            v.fixtures.insert(to, f);
            Ok(vec![])
        }
    }
}

fn without_unpatched(v: &Venue) -> Venue {
    let mut c = v.clone();
    c.fixtures.retain(|f| f.address != 0);
    c
}

fn check_group_name(n: &str) -> Result<(), String> {
    if n.trim().is_empty() || n == "all" || n.starts_with("fixture:") {
        return Err(format!("{n:?} can't be a group name (\"all\" and \"fixture:…\" are built in)"));
    }
    Ok(())
}

fn add_to_group(v: &mut Venue, name: &str, ids: &[u32]) {
    match v.groups.iter_mut().find(|g| g.name == name) {
        Some(g) => {
            for id in ids {
                if !g.fixtures.contains(id) {
                    g.fixtures.push(*id);
                }
            }
        }
        None => v.groups.push(Group { name: name.into(), fixtures: ids.to_vec() }),
    }
}

impl VenueEditor {
    pub fn new(venue: Venue) -> VenueEditor {
        VenueEditor { venue, undo: vec![], redo: vec![], dirty: false }
    }

    pub fn open(name: &str) -> Result<VenueEditor, String> {
        Ok(VenueEditor::new(Venue::load(name)?))
    }

    pub fn result(&self, ids: Vec<u32>) -> VenueEditResult {
        VenueEditResult { ids, problems: self.venue.check(), can_undo: self.undo.len(), can_redo: self.redo.len(), dirty: self.dirty }
    }

    pub fn apply(&mut self, op: &VenueOp) -> Result<VenueEditResult, String> {
        let before = self.venue.clone();
        match apply_venue_op(&mut self.venue, op) {
            Ok(ids) => {
                self.undo.push(before);
                if self.undo.len() > 200 {
                    self.undo.remove(0);
                }
                self.redo.clear();
                self.dirty = true;
                Ok(self.result(ids))
            }
            Err(e) => {
                self.venue = before;
                Err(e)
            }
        }
    }

    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(v) => {
                self.redo.push(std::mem::replace(&mut self.venue, v));
                self.dirty = true;
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(v) => {
                self.undo.push(std::mem::replace(&mut self.venue, v));
                self.dirty = true;
                true
            }
            None => false,
        }
    }

    pub fn save(&mut self) -> Result<std::path::PathBuf, String> {
        let p = self.venue.save()?;
        self.dirty = false;
        Ok(p)
    }
}

// ------------------------------------------------------------------ venues

pub fn venue_names() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(crate::data_dir().join("venues"))
        .map(|d| d.flatten().filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(str::to_string)).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn check_venue_name(n: &str) -> Result<(), String> {
    if n.trim().is_empty() || crate::show::sanitize(n) != n {
        return Err(format!("venue names use letters, digits, - and _ (got {n:?})"));
    }
    Ok(())
}

/// New empty venue, or a copy of `from`.
pub fn create_venue(name: &str, from: Option<&str>) -> Result<Venue, String> {
    check_venue_name(name)?;
    if Venue::path_for(name).exists() {
        return Err(format!("venue {name} exists"));
    }
    let mut v = match from {
        Some(f) => Venue::load(f)?,
        None => Venue { version: VENUE_VERSION, name: name.into(), source: "user".into(), fixtures: vec![], groups: vec![], notes: vec![] },
    };
    if let Some(f) = from {
        v.source = format!("copy of {f}");
    }
    v.name = name.into();
    v.save()?;
    Ok(v)
}

pub fn rename_venue(from: &str, to: &str) -> Result<Venue, String> {
    check_venue_name(to)?;
    if Venue::path_for(to).exists() {
        return Err(format!("venue {to} exists"));
    }
    let mut v = Venue::load(from)?;
    v.name = to.into();
    v.save()?;
    std::fs::remove_file(Venue::path_for(from)).map_err(|e| e.to_string())?;
    Ok(v)
}

pub fn delete_venue(name: &str) -> Result<(), String> {
    let p = Venue::path_for(name);
    std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))
}
