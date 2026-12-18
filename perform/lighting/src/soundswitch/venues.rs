//! `SoundSwitchVenues.bin` → [`Venue`]. Decoded layout (SoundSwitch 2.10.3):
//!
//! - A venue starts with its name string; its first fixture profile name follows 0x20 bytes later.
//! - Profile: name string, u32, maker string, u32, 16-byte GUID, then its modes. Each mode is a list
//!   of channel records followed by its cell strings ("Cell 1"), "SSON", and the mode name ("Mode 2").
//!   Channel record: u32 2, u32 type id, u32 1, name string, u32 1, u32 1, u16 0, u32 1,
//!   u32 offset (0-based), u32 offset again, … Type ids seen: 1 Intensity, 14 Red, 15 Green, 16 Blue,
//!   87 White, 105 Amber, 106 UV, 41 Strobe, 82 Function / Built In Effects, 83 Function Speed /
//!   LED Segment, 84 Static Color.
//! - Patch record: string "Fixture N"; 0xBA bytes after the string: profile GUID, u8 flag,
//!   u32 universe (0-based: "Universe One" = 0), u32 address (0-based), u32 mode id.
//! - Fixture instances (after the patch records): u32 id, u32 1, name string. The instance → patch
//!   link is by order within each profile (consistent across MAIN and home; not a stored field).
//! - The mode id in the patch is not yet linked to a mode in the profile: a profile with several modes
//!   gets the largest mode that fits before the next patched address (MAIN: Rockwedge Mode 2, 10 ch).

use std::collections::HashMap;

use super::container::{check, guid_string, scan_strings, u32_at, Str};
use crate::venue::{Channel, ChannelKind, Fixture, Group, Venue, VENUE_VERSION};

#[derive(Clone, Debug)]
struct Mode {
    name: String,
    channels: Vec<Channel>,
}

#[derive(Clone, Debug)]
struct Profile {
    name: String,
    maker: String,
    guid: Vec<u8>,
    off: usize,
    modes: Vec<Mode>,
}

#[derive(Clone, Debug)]
struct Patch {
    off: usize,
    guid: Vec<u8>,
    universe: u32,
    address: u32,
    mode_id: u32,
}

/// Venue names in the file.
pub fn list(bytes: &[u8]) -> Result<Vec<String>, String> {
    check(bytes)?;
    let strings = scan_strings(bytes);
    let (_, profiles) = patches_and_profiles(bytes, &strings);
    Ok(venue_starts(&strings, &profiles).into_iter().map(|(_, n)| n).collect())
}

/// Import one venue (e.g. "MAIN") from SoundSwitchVenues.bin bytes.
pub fn import(bytes: &[u8], venue_name: &str, source: &str) -> Result<Venue, String> {
    check(bytes)?;
    let strings = scan_strings(bytes);
    let (patches, profiles) = patches_and_profiles(bytes, &strings);
    let starts = venue_starts(&strings, &profiles);
    let vi = starts
        .iter()
        .position(|(_, n)| n == venue_name)
        .ok_or_else(|| format!("venue {venue_name:?} not found (have: {:?})", starts.iter().map(|s| &s.1).collect::<Vec<_>>()))?;
    let lo = starts[vi].0;
    let hi = starts.get(vi + 1).map(|s| s.0).unwrap_or(bytes.len());
    let vprofiles: Vec<&Profile> = profiles.iter().filter(|p| p.off > lo && p.off < hi).collect();
    let vpatches: Vec<&Patch> = patches.iter().filter(|p| p.off > lo && p.off < hi).collect();
    if vpatches.is_empty() {
        return Err(format!("venue {venue_name}: no patched fixtures found"));
    }
    let last_patch = vpatches.iter().map(|p| p.off).max().unwrap();
    let mut notes = vec![];

    // instances: strings after the patch block whose first word matches a profile's first word
    let first_word = |s: &str| s.split_whitespace().next().unwrap_or("").to_lowercase();
    let mut instances: HashMap<Vec<u8>, Vec<(u32, String)>> = HashMap::new();
    for s in strings.iter().filter(|s| s.off > last_patch && s.off < hi) {
        for p in &vprofiles {
            if s.text != p.name && first_word(&s.text) == first_word(&p.name) && s.off >= 8 {
                let id = u32_at(bytes, s.off - 8).unwrap_or(0);
                instances.entry(p.guid.clone()).or_default().push((id, s.text.clone()));
                break;
            }
        }
    }

    // next patched address on the same universe, for mode selection
    let mut fixtures = vec![];
    let mut used_ids = std::collections::HashSet::new();
    let mut per_profile_seen: HashMap<Vec<u8>, usize> = HashMap::new();
    for p in &vpatches {
        let prof = match vprofiles.iter().copied().find(|q| q.guid == p.guid).or_else(|| profiles.iter().find(|q| q.guid == p.guid)) {
            Some(x) => x,
            None => {
                notes.push(format!("patch at universe {} address {}: unknown profile {}", p.universe, p.address + 1, guid_string(&p.guid)));
                continue;
            }
        };
        let k = per_profile_seen.entry(p.guid.clone()).or_insert(0);
        let inst = instances.get(&p.guid).and_then(|v| v.get(*k)).cloned();
        *k += 1;
        let (id, name) = match inst {
            Some((id, name)) if id != 0 && !used_ids.contains(&id) => (id, name),
            _ => {
                let id = 100_000 + fixtures.len() as u32;
                notes.push(format!("{} @{}: no instance record, id {id} assigned", prof.name, p.address + 1));
                (id, format!("{} {}", prof.name, *k))
            }
        };
        used_ids.insert(id);
        // mode: one mode → it; several → largest that fits before the next patched address
        let gap = vpatches
            .iter()
            .filter(|q| q.universe == p.universe && q.address > p.address)
            .map(|q| q.address - p.address)
            .min()
            .unwrap_or(u32::MAX);
        let mode = if prof.modes.len() == 1 {
            prof.modes[0].clone()
        } else {
            let mut fits: Vec<&Mode> = prof.modes.iter().filter(|m| (footprint(&m.channels) as u32) <= gap).collect();
            fits.sort_by_key(|m| footprint(&m.channels));
            match fits.last().or(prof.modes.iter().max_by_key(|m| footprint(&m.channels)).as_ref()) {
                Some(m) => (*m).clone(),
                None => Mode { name: "?".into(), channels: vec![] },
            }
        };
        if prof.modes.len() > 1 && fixtures.iter().all(|f: &Fixture| f.profile != prof.name) {
            notes.push(format!(
                "{}: {} modes ({}); picked {} by address spacing (patch mode id {} not yet decoded)",
                prof.name,
                prof.modes.len(),
                prof.modes.iter().map(|m| format!("{} = {} ch", m.name, footprint(&m.channels))).collect::<Vec<_>>().join(", "),
                mode.name,
                p.mode_id
            ));
        }
        let kind = fixture_kind(&prof.name, &mode.channels);
        fixtures.push(Fixture {
            id,
            name,
            kind: kind.into(),
            profile: prof.name.clone(),
            maker: prof.maker.clone(),
            mode: mode.name.clone(),
            universe: p.universe as u16,
            address: (p.address + 1) as u16,
            channels: mode.channels.clone(),
            cells: 1,
            position: None,
            beam_angle: if kind == "wedge" { Some(30.0) } else { None },
            aim: None,
            mount: None,
            profile_id: None,
            flip: false,
        });
    }
    let groups = default_groups(&mut fixtures);
    notes.push("instance → patch link inferred from order within each profile".into());
    let v = Venue { version: VENUE_VERSION, name: venue_name.to_string(), source: source.to_string(), fixtures, groups, notes };
    Ok(v)
}

fn footprint(ch: &[Channel]) -> u16 {
    ch.iter().map(|c| c.offset + 1).max().unwrap_or(0)
}

fn patches_and_profiles(b: &[u8], strings: &[Str]) -> (Vec<Patch>, Vec<Profile>) {
    let mut patches = vec![];
    for s in strings {
        let t = &s.text;
        if let Some(n) = t.strip_prefix("Fixture ") {
            if n.parse::<u32>().is_err() {
                continue;
            }
            let g = s.end + 0xBA;
            let (Some(guid), Some(uni), Some(addr), Some(mode)) =
                (b.get(g..g + 16), u32_at(b, g + 17), u32_at(b, g + 21), u32_at(b, g + 25))
            else {
                continue;
            };
            if guid.iter().all(|x| *x == 0) || uni > 64 || addr >= 512 {
                continue;
            }
            patches.push(Patch { off: s.off, guid: guid.to_vec(), universe: uni, address: addr, mode_id: mode });
        }
    }
    let guids: std::collections::HashSet<Vec<u8>> = patches.iter().map(|p| p.guid.clone()).collect();
    let mut profiles = vec![];
    for w in strings.windows(2) {
        let (a, m) = (&w[0], &w[1]);
        if m.off.saturating_sub(a.end) > 8 || a.text.chars().count() < 3 {
            continue;
        }
        let g = m.end + 4;
        if let Some(guid) = b.get(g..g + 16) {
            if guids.contains(guid) {
                profiles.push(Profile { name: a.text.clone(), maker: m.text.clone(), guid: guid.to_vec(), off: a.off, modes: vec![] });
            }
        }
    }
    // modes: channel records between a profile and the next profile / patch record
    let mut bounds: Vec<usize> = profiles.iter().map(|p| p.off).chain(patches.iter().map(|p| p.off)).collect();
    bounds.sort_unstable();
    for p in profiles.iter_mut() {
        let end = bounds.iter().copied().find(|x| *x > p.off).unwrap_or(b.len());
        let mut cur: Vec<Channel> = vec![];
        let mut after_sson = false;
        let ss: Vec<&Str> = strings.iter().filter(|s| s.off > p.off + 4 && s.off < end).collect();
        for s in ss {
            if after_sson {
                after_sson = false;
                if !cur.is_empty() {
                    cur.sort_by_key(|c| c.offset);
                    p.modes.push(Mode { name: s.text.clone(), channels: std::mem::take(&mut cur) });
                }
                continue;
            }
            if s.text == "SSON" {
                after_sson = true;
                continue;
            }
            // channel record: u32 2, u32 type, u32 1, then this string
            if s.off >= 12 && u32_at(b, s.off - 12) == Some(2) && u32_at(b, s.off - 4) == Some(1) {
                let ty = u32_at(b, s.off - 8).unwrap_or(0);
                if let Some(off) = u32_at(b, s.end + 14) {
                    if off < 512 && !s.text.starts_with("Cell ") {
                        let (kind, default) = channel_kind(ty, &s.text);
                        cur.push(Channel { offset: off as u16, kind, name: s.text.clone(), cell: 0, default });
                    }
                }
            }
        }
    }
    (patches, profiles)
}

/// (offset, name) of each venue: a string whose end is exactly 0x20 bytes before a profile name.
fn venue_starts(strings: &[Str], profiles: &[Profile]) -> Vec<(usize, String)> {
    let mut out = vec![];
    for s in strings {
        if s.text.chars().count() >= 2 && profiles.iter().any(|p| p.off == s.end + 0x20) {
            out.push((s.off, s.text.clone()));
        }
    }
    out
}

/// SoundSwitch channel type id → kind and resting value. Unknown ids fall back to the name.
fn channel_kind(ty: u32, name: &str) -> (ChannelKind, u8) {
    use ChannelKind::*;
    let k = match ty {
        1 => Intensity,
        14 => Red,
        15 => Green,
        16 => Blue,
        87 => White,
        105 => Amber,
        106 => Uv,
        41 => Strobe,
        82 | 83 | 84 => Function,
        _ => {
            let n = name.to_lowercase();
            if n.contains("fine") && n.contains("pan") {
                PanFine
            } else if n.contains("fine") && n.contains("tilt") {
                TiltFine
            } else if n.contains("pan") {
                Pan
            } else if n.contains("tilt") {
                Tilt
            } else if n.contains("gobo") {
                Gobo
            } else if n.contains("colo") && n.contains("wheel") {
                ColorWheel
            } else if n.contains("dimmer") || n.contains("intensity") {
                Intensity
            } else if n.contains("strobe") || n.contains("shutter") {
                Strobe
            } else if n == "red" {
                Red
            } else if n == "green" {
                Green
            } else if n == "blue" {
                Blue
            } else if n == "white" {
                White
            } else if n == "amber" {
                Amber
            } else if n == "uv" {
                Uv
            } else {
                Other
            }
        }
    };
    let k = if ty == 83 && name.to_lowercase().contains("speed") { FunctionSpeed } else { k };
    let default = match k {
        Pan | Tilt => 128,
        _ => 0,
    };
    (k, default)
}

fn fixture_kind(profile: &str, ch: &[Channel]) -> &'static str {
    let n = profile.to_lowercase();
    if ch.iter().any(|c| matches!(c.kind, ChannelKind::Pan | ChannelKind::Tilt)) {
        "mover"
    } else if n.contains("wedge") {
        "wedge"
    } else if n.contains("bar") {
        "bar"
    } else if n.contains("par") {
        "par"
    } else if n.contains("gobo") || n.contains("derby") {
        "effect"
    } else {
        "other"
    }
}

/// Stage order from a name: "left" < "center left" < "center" < "center right" < "right".
fn stage_score(name: &str) -> i32 {
    let n = name.to_lowercase();
    let side = if n.contains("left") {
        -2
    } else if n.contains("right") {
        2
    } else {
        0
    };
    if n.contains("center") || n.contains("centre") {
        side / 2
    } else {
        side
    }
}

/// One group per fixture kind ("wedges", "bars", …) in stage order (left → right by name, then
/// address), plus default floor positions for the visualizer (wedges front row, bars behind).
fn default_groups(fixtures: &mut [Fixture]) -> Vec<Group> {
    let mut kinds: Vec<String> = vec![];
    for f in fixtures.iter() {
        if !kinds.contains(&f.kind) {
            kinds.push(f.kind.clone());
        }
    }
    let mut groups = vec![];
    for (row, k) in kinds.iter().enumerate() {
        let mut idx: Vec<usize> = (0..fixtures.len()).filter(|i| &fixtures[*i].kind == k).collect();
        idx.sort_by_key(|i| (stage_score(&fixtures[*i].name), fixtures[*i].universe, fixtures[*i].address));
        let n = idx.len();
        for (j, i) in idx.iter().enumerate() {
            let x = if n > 1 { -4.5 + 9.0 * j as f32 / (n - 1) as f32 } else { 0.0 };
            fixtures[*i].position = Some([x, 0.0, 2.0 - 1.5 * row as f32]);
        }
        let name = match k.as_str() {
            "other" => "other".to_string(),
            _ => format!("{k}s"),
        };
        groups.push(Group { name, fixtures: idx.iter().map(|i| fixtures[*i].id).collect() });
    }
    groups
}
