//! Read-only importers for SoundSwitch 2.10.3 project files (reverse-engineered; see
//! perform/SOUNDSWITCH.md and perform/lighting/research/). Nothing here ever writes to
//! SoundSwitch's files: they are opened with `std::fs::read` only.

pub mod container;
pub mod ssfile;
pub mod venues;

use std::path::PathBuf;

/// The active SoundSwitch project (`SoundSwitchPath` in its prefs), else `~/Music/SoundSwitch/*.ssproj`
/// with the most recent SoundSwitchVenues.bin.
pub fn active_project() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    let plist = PathBuf::from(&home).join("Library/Preferences/com.soundswitch.SoundSwitch.plist");
    if let Ok(out) = std::process::Command::new("/usr/bin/defaults")
        .args(["read", plist.to_str()?, "SoundSwitchPath"])
        .output()
    {
        let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !p.is_empty() && PathBuf::from(&p).join("SoundSwitchVenues.bin").exists() {
            return Some(PathBuf::from(p));
        }
    }
    let dir = PathBuf::from(&home).join("Music/SoundSwitch");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if let Ok(m) = std::fs::metadata(p.join("SoundSwitchVenues.bin")).and_then(|m| m.modified()) {
            if best.as_ref().map(|(t, _)| m > *t).unwrap_or(true) {
                best = Some((m, p));
            }
        }
    }
    best.map(|(_, p)| p)
}
