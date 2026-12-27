//! [ctlview] Which plugged-in controller connects by itself, with which map, and the user's settings per unit. Only
//! names and files: no MIDI here, and nothing that assumes one controller at a time (`candidates` lists every unit that
//! should be connected and isn't).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::map::{builtin_maps, ControllerMap};
use super::rekordbox::{self, CsvFile};

/// The user's settings for one unit, by its port name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UnitPrefs {
    /// Connect when it is plugged in.
    pub auto: bool,
    /// Measured jog ticks per turn (none: the map's).
    pub jog_ticks: Option<f64>,
    /// The unit's MASTER LEVEL and HEADPHONES knobs turn its own sound: Summit leaves its levels alone.
    pub leave_levels: bool,
}

impl Default for UnitPrefs {
    fn default() -> UnitPrefs {
        UnitPrefs { auto: true, jog_ticks: None, leave_levels: false }
    }
}

/// Plausible jog ticks per turn (a measurement outside is a slip of the hand).
pub const JOG_TICKS: std::ops::RangeInclusive<f64> = 100.0..=40000.0;

#[derive(Default)]
pub struct Units {
    /// The app has said how it wants it (`units.set`); before that only the built-in controller connects.
    pub ready: bool,
    /// The user's saved maps.
    pub dir: Option<PathBuf>,
    /// rekordbox's bundled maps (none: where rekordbox installs them).
    pub rekordbox_dir: Option<PathBuf>,
    pub prefs: HashMap<String, UnitPrefs>,
    files: Option<Vec<CsvFile>>,
}

/// The XDJ-AZ has its own connection (`xdjaz.rs`).
fn own_connection(port: &str) -> bool {
    port.to_uppercase().contains("XDJ-AZ")
}

/// A box beside the main controller: its map plays none of decks A and B.
pub fn is_box(m: &ControllerMap) -> bool {
    !m.routing.is_empty() && !m.routing.iter().flatten().any(|d| *d < 2)
}

fn has_port(m: &ControllerMap, port: &str) -> bool {
    let p = port.to_lowercase();
    m.ports.iter().any(|x| !x.is_empty() && p.contains(&x.to_lowercase()))
}

fn saved(dir: &Path) -> Vec<ControllerMap> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    files.iter().filter_map(|p| ControllerMap::from_json(&std::fs::read_to_string(p).ok()?).ok()).collect()
}

impl Units {
    pub fn prefs(&self, port: &str) -> UnitPrefs {
        self.prefs.get(port).cloned().unwrap_or_default()
    }

    /// The map a controller gets: the user's own, a built-in one, or rekordbox's for exactly this unit. None: unknown.
    pub fn map_for(&mut self, port: &str) -> Option<ControllerMap> {
        if own_connection(port) {
            return None;
        }
        let mine = self.dir.as_deref().map(saved).unwrap_or_default();
        let mut m = match mine.into_iter().chain(builtin_maps()).find(|m| has_port(m, port)) {
            Some(m) => m,
            None => {
                let dir = self.rekordbox_dir.clone();
                let files = self.files.get_or_insert_with(|| rekordbox::list(dir.as_deref()).unwrap_or_default());
                let p = port.to_lowercase();
                // The longest name: "DDJ-SX2" is not a "DDJ-SX".
                let f = files.iter().filter(|f| !f.name.is_empty() && p.contains(&f.name.to_lowercase())).max_by_key(|f| f.name.len())?;
                let mut m = rekordbox::import_file(Path::new(&f.path)).ok()?.map;
                m.ports = vec![port.to_string()];
                m
            }
        };
        if let Some(t) = self.prefs(port).jog_ticks.filter(|t| JOG_TICKS.contains(t)) {
            m.options.jog_ticks_per_rev = t;
        }
        Some(m)
    }

    /// Every plugged-in known unit that should be connected and isn't, in port order.
    pub fn candidates(&mut self, ports: &[String], connected: &[String]) -> Vec<(String, ControllerMap)> {
        if !self.ready {
            return Vec::new();
        }
        let mut v = Vec::new();
        for p in ports {
            if !connected.contains(p) && self.prefs(p).auto {
                if let Some(m) = self.map_for(p) {
                    v.push((p.clone(), m));
                }
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| s.to_string()).collect()
    }
    fn have() -> bool {
        Path::new(rekordbox::DEFAULT_DIR).exists()
    }

    #[test]
    fn known_units_are_picked_and_others_left_alone() {
        let mut u = Units::default();
        let ports = v(&["IAC Driver Bus 1", "DDJ-FLX10", "XDJ-AZ", "DJControl Mix Ultra", "DDJ-FLX4"]);
        assert!(u.candidates(&ports, &[]).is_empty(), "nothing before the app has said how");
        u.ready = true;
        let names = |u: &mut Units, c: &[String]| u.candidates(&ports, c).into_iter().map(|(p, _)| p).collect::<Vec<_>>();
        if !have() {
            assert_eq!(names(&mut u, &[]), v(&["DJControl Mix Ultra"]));
            return;
        }
        assert_eq!(names(&mut u, &[]), v(&["DDJ-FLX10", "DJControl Mix Ultra", "DDJ-FLX4"]), "the XDJ-AZ has its own connection");
        assert_eq!(names(&mut u, &v(&["DDJ-FLX10"])), v(&["DJControl Mix Ultra", "DDJ-FLX4"]), "more than one at a time");
        u.prefs.insert("DDJ-FLX10".into(), UnitPrefs { auto: false, ..Default::default() });
        u.prefs.insert("DDJ-FLX4".into(), UnitPrefs { jog_ticks: Some(1500.0), ..Default::default() });
        assert_eq!(names(&mut u, &[]), v(&["DJControl Mix Ultra", "DDJ-FLX4"]), "switched off for one unit");
        assert_eq!(u.map_for("DDJ-FLX4").unwrap().options.jog_ticks_per_rev, 1500.0);
        assert_eq!(u.map_for("DDJ-FLX10").unwrap().options.jog_ticks_per_rev, rekordbox::PIONEER_MECHANICAL_JOG_TICKS);
        assert_eq!(u.map_for("DDJ-FLX10").unwrap().decks, 4);
    }

    /// Connecting, swapping and unplugging on a silent engine: nothing moves, and what was held is let go.
    #[test]
    fn plugging_in_and_out_moves_nothing() {
        if !have() {
            return;
        }
        let e = crate::Engine::new(crate::OutputConfig::null(48000)).unwrap();
        e.command(Command::Volume { deck: 0, value: 0.8 }).unwrap();
        let map = |p: &str| Units::default().map_for(p);
        let state = |e: &crate::Engine| serde_json::to_value(e.state()).unwrap()["decks"][0].clone();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let before = state(&e);
        let plug = |p: &str| {
            e.inner.unit_connects(&e.inner.main, p);
            e.inner.unit_gone(&e.inner.main);
            e.inner.main.runner().set_map(map(p).unwrap());
            e.inner.unit_back(&e.inner.main);
        };
        plug("DDJ-FLX10");
        e.inner.midi_in_at(&[0x90, 0x36, 0x7F], crate::state::host_seconds(crate::state::host_ticks()));
        assert_eq!(e.inner.main.runner().let_go(), vec![Command::JogTouch { deck: 0, down: false }], "the hand on the jog");
        e.inner.unit_gone(&e.inner.main);
        plug("DDJ-FLX4");
        assert_eq!(e.inner.main.runner().map().decks, 2);
        std::thread::sleep(std::time::Duration::from_millis(100));
        let after = state(&e);
        for k in ["volume", "eq", "filter", "pitch", "playing", "pfl"] {
            assert_eq!(before[k], after[k], "{k}");
        }
        // The user's own choice comes first; its map is kept while it is the one in use.
        e.inner.known.lock().unwrap().ready = true;
        let ports = v(&["DDJ-FLX10", "DDJ-FLX4"]);
        let n = e.inner.next_unit(&ports, Some("DDJ-FLX4".into()), &[]).unwrap();
        assert!(n.0 == "DDJ-FLX4" && n.1.is_none());
        let n = e.inner.next_unit(&ports, None, &[]).unwrap();
        assert!(n.0 == "DDJ-FLX10" && n.1.is_some());
    }

    /// "Back to standard" for the jog counts on the unit in use at once, as a measured size does.
    #[test]
    fn the_measured_jog_goes_back_to_standard() {
        let e = crate::Engine::new(crate::OutputConfig::null(48000)).unwrap();
        let port = builtin_maps()[0].ports[0].clone();
        let ticks = || e.inner.main.runner().map().options.jog_ticks_per_rev;
        let was = ticks();
        *e.inner.main.mapped.lock().unwrap() = Some(port.clone());
        let set = |p: serde_json::Value| e.controller_call("units.set", &serde_json::json!({ "prefs": { port.clone(): p } })).unwrap();
        set(serde_json::json!({ "auto": false, "jog_ticks": 1500.0, "leave_levels": false }));
        assert_eq!(ticks(), 1500.0);
        set(serde_json::json!({ "auto": false, "leave_levels": false }));
        assert_eq!(ticks(), was);
    }
}
