//! [colorsets] The colour sets file and the themed variants beside the shows.
//!
//! - `colorsets.json` (the lighting data folder): the user's sets. Missing = the example set.
//! - `shows-themes/<theme key>/<id>.json.gz` and `<id>.low.json.gz`: a show's variant in a theme,
//!   High and Low, gzip (a show is ~270 KB of JSON; a variant compresses to a tenth). Keyed by
//!   the theme's colours, stamped with the fingerprint of the show it was made from: a variant
//!   whose stamp is not the show in hand (an edit, an undo, a new variation) is not used, and
//!   [`variants_for`] makes the right one the first time it is needed.

use std::io::{Read, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{ColorSet, ColorTheme, Palette, ThemeInfo};
use crate::analysis::Analysis;
use crate::energy::store::{fingerprint, lines_up};
use crate::energy::EnergyLevel;
use crate::generate::{generate_with, GenParams, GENERATOR};
use crate::show::Show;
use crate::venue::Venue;

// ------------------------------------------------------------------ the sets file

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct SetsFile {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub sets: Vec<ColorSet>,
}

pub fn sets_path() -> PathBuf {
    crate::data_dir().join("colorsets.json")
}

/// The sets in the file; None = there is no file yet. Err: it is there and can't be read.
fn read_sets() -> Result<Option<Vec<ColorSet>>, String> {
    match std::fs::read(sets_path()) {
        Ok(b) => serde_json::from_slice::<SetsFile>(&b).map(|f| Some(f.sets)).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// The user's sets (the example set when there is no file yet, or it is damaged: [`sets_damage`]).
pub fn load_sets() -> Vec<ColorSet> {
    read_sets().ok().flatten().unwrap_or_else(|| vec![super::example()])
}

/// Why the sets file can't be read (None = nothing is wrong). It stays where it is until the next save, which moves it
/// aside instead of writing over it.
pub fn sets_damage() -> Option<String> {
    read_sets().err()
}

/// Move a file that can't be read out of the way of a new one: `colorsets.damaged.json`, `colorsets.damaged-2.json`, …
fn keep_damaged() -> Result<(), String> {
    if sets_damage().is_none() {
        return Ok(());
    }
    let p = sets_path();
    let aside = (1..)
        .map(|n| p.with_file_name(if n == 1 { "colorsets.damaged.json".into() } else { format!("colorsets.damaged-{n}.json") }))
        .find(|a| !a.exists())
        .unwrap();
    std::fs::rename(&p, &aside).map_err(|e| format!("the damaged file couldn't be moved aside, so nothing was saved: {e}"))
}

/// Save the sets (ids filled in where missing, limits applied).
pub fn save_sets(sets: &[ColorSet]) -> Result<Vec<ColorSet>, String> {
    let mut out: Vec<ColorSet> = sets.to_vec();
    let mut n = 0u32;
    let mut fresh = |base: &str, taken: &dyn Fn(&str) -> bool| -> String {
        let stem: String = base.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let stem = if stem.trim_matches('_').is_empty() { "set".to_string() } else { stem.trim_matches('_').to_string() };
        if !taken(&stem) {
            return stem;
        }
        loop {
            n += 1;
            let id = format!("{stem}_{n}");
            if !taken(&id) {
                return id;
            }
        }
    };
    for i in 0..out.len() {
        if out[i].id.is_empty() || out[..i].iter().any(|s| s.id == out[i].id) {
            let ids: Vec<String> = out.iter().map(|s| s.id.clone()).collect();
            out[i].id = fresh(&out[i].name, &|x| ids.iter().any(|y| y == x));
        }
        out[i].themes.truncate(super::MAX_THEMES);
        for j in 0..out[i].themes.len() {
            out[i].themes[j].colors.truncate(super::MAX_COLORS);
            let t = &out[i].themes;
            if t[j].id.is_empty() || t[..j].iter().any(|x| x.id == t[j].id) {
                let ids: Vec<String> = t.iter().map(|s| s.id.clone()).collect();
                out[i].themes[j].id = fresh(&out[i].themes[j].name, &|x| ids.iter().any(|y| y == x));
            }
        }
    }
    let f = SetsFile { version: 1, sets: out.clone() };
    keep_damaged()?;
    crate::write_atomic(&sets_path(), serde_json::to_string_pretty(&f).map_err(|e| e.to_string())?.as_bytes())?;
    Ok(out)
}

/// A set and one of its themes by id.
pub fn find(set: &str, theme: &str) -> Option<(ColorSet, ColorTheme)> {
    let s = load_sets().into_iter().find(|s| s.id == set)?;
    let t = s.themes.iter().find(|t| t.id == theme)?.clone();
    Some((s, t))
}

// ------------------------------------------------------------------ variant files

pub fn variants_dir() -> PathBuf {
    crate::data_dir().join("shows-themes")
}

pub fn variant_path(key: &str, track_id: &str, low: bool) -> PathBuf {
    variants_dir().join(key).join(format!("{}{}.json.gz", crate::show::sanitize(track_id), if low { ".low" } else { "" }))
}

fn write_gz(p: &std::path::Path, show: &Show) -> Result<(), String> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    e.write_all(show.to_json().as_bytes()).map_err(|e| e.to_string())?;
    let bytes = e.finish().map_err(|e| e.to_string())?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tmp = p.with_extension("gz.tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, p).map_err(|e| format!("{}: {e}", p.display()))
}

fn read_gz(p: &std::path::Path) -> Option<Show> {
    let f = std::fs::File::open(p).ok()?;
    let mut s = String::new();
    flate2::read::GzDecoder::new(f).read_to_string(&mut s).ok()?;
    Show::from_json(&s).ok()
}

/// Make `v` the variant of `high` in `theme` (stamp, the show's sync record and times).
pub fn stamp(high: &Show, v: &mut Show, set: &ColorSet, theme: &ColorTheme, derived: bool, venue: &str) {
    v.sync = high.sync.clone();
    v.meta.created = high.meta.created;
    v.meta.title = high.meta.title.clone();
    v.meta.venue = high.meta.venue.clone();
    v.theme = Some(ThemeInfo {
        set: set.id.clone(),
        set_name: set.name.clone(),
        theme: theme.id.clone(),
        theme_name: theme.name.clone(),
        key: theme.key(),
        of: fingerprint(high),
        derived,
        venue: venue.to_string(),
    });
}

/// Save a variant pair (High, Low) of `high`.
pub fn save_pair(high: &Show, hi: &Show, lo: &Show, key: &str) -> Result<(), String> {
    let id = &high.meta.track_id;
    if id.is_empty() {
        return Ok(()); // an autoloop: nothing to keep
    }
    write_gz(&variant_path(key, id, false), hi)?;
    write_gz(&variant_path(key, id, true), lo)
}

/// Remove every themed variant of a track (with its show).
pub fn remove_variants(track_id: &str) {
    let Ok(rd) = std::fs::read_dir(variants_dir()) else { return };
    for d in rd.flatten() {
        for low in [false, true] {
            let _ = std::fs::remove_file(d.path().join(variant_path("x", track_id, low).file_name().unwrap_or_default()));
        }
    }
}

/// Disk used by the variants (bytes, files): the editor's "why".
pub fn disk_use() -> (u64, usize) {
    let mut b = 0;
    let mut n = 0;
    if let Ok(rd) = std::fs::read_dir(variants_dir()) {
        for d in rd.flatten() {
            if let Ok(fs) = std::fs::read_dir(d.path()) {
                for f in fs.flatten() {
                    b += f.metadata().map(|m| m.len()).unwrap_or(0);
                    n += 1;
                }
            }
        }
    }
    (b, n)
}

// ------------------------------------------------------------------ generation

/// The variant of a plan in a theme: `p` as the show was generated with, the theme's inks.
pub fn generate_one(a: &Analysis, p: &GenParams, theme: &ColorTheme, level: EnergyLevel) -> Show {
    let mut q = p.clone();
    q.theme = Some(theme.clone());
    q.energy = level;
    generate_with(a, &q)
}

/// Generation: every theme of the parameters' colour set (`GenParams.colorset`), High and Low,
/// saved beside `high` (the show as saved). Returns (themes made, ms spent). Nothing when no set.
pub fn generate_variants(a: &Analysis, style_or_params: &str, high: &Show) -> (usize, f64) {
    let (p, _) = GenParams::parse(style_or_params);
    if p.colorset.is_empty() {
        return (0, 0.0);
    }
    let Some(set) = load_sets().into_iter().find(|s| s.id == p.colorset) else { return (0, 0.0) };
    let t0 = std::time::Instant::now();
    let mut n = 0;
    for t in &set.themes {
        let mut hi = generate_one(a, &p, t, EnergyLevel::High);
        let mut lo = generate_one(a, &p, t, EnergyLevel::Low);
        stamp(high, &mut hi, &set, t, false, "");
        stamp(high, &mut lo, &set, t, false, "");
        if save_pair(high, &hi, &lo, &t.key()).is_ok() {
            n += 1;
        }
    }
    (n, t0.elapsed().as_secs_f64() * 1000.0)
}

/// How [`variants_for`] got its pair (the "why" and the tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The show in hand is already this theme's variant.
    Itself,
    /// Stored beside the show (generated with it, or derived earlier).
    Stored,
    /// Generated now from the cached analysis and the show's own parameters (and stored).
    Generated,
    /// Recoloured from the show's cues (and stored).
    Derived,
}

impl Source {
    pub fn id(self) -> &'static str {
        match self {
            Source::Itself | Source::Stored => "stored",
            Source::Generated => "generated",
            Source::Derived => "derived",
        }
    }
}

fn valid(v: &Show, high: &Show, key: &str, fp: &str, venue: &str) -> bool {
    v.theme.as_ref().is_some_and(|t| t.key == key && t.of == fp && (!t.derived || venue.is_empty() || t.venue == venue)) && lines_up(high, v)
}

/// The theme's (High, Low) variant of `high`. Never fails: at worst `high`'s cues recoloured.
/// Reads (and may write) files: not for the render thread.
pub fn variants_for(high: &Show, set: &ColorSet, theme: &ColorTheme, venue: Option<&Venue>) -> (Show, Show, Source) {
    let key = theme.key();
    if high.theme.as_ref().is_some_and(|t| t.key == key) {
        let low = crate::energy::soften::derive(high);
        return (high.clone(), low, Source::Itself);
    }
    let vname = venue.map(|v| v.name.as_str()).unwrap_or("");
    let id = &high.meta.track_id;
    let fp = fingerprint(high);
    let ephemeral = set.id == "live";
    if !ephemeral && !id.is_empty() && high.energy.is_none() {
        if let (Some(hi), Some(lo)) = (read_gz(&variant_path(&key, id, false)), read_gz(&variant_path(&key, id, true))) {
            if valid(&hi, high, &key, &fp, vname) && valid(&lo, high, &key, &fp, vname) {
                return (hi, lo, Source::Stored);
            }
        }
    }
    // a machine-made show whose analysis is cached: the variant of its own plan, if today's
    // generator makes this very show again from it (a show from an older build has another plan)
    let machine = high.edit.is_none() && high.loop_beats.is_none() && high.energy.is_none() && high.meta.generator == GENERATOR && !id.is_empty();
    if machine {
        let params = high.params.as_ref().and_then(|v| serde_json::from_value::<GenParams>(v.clone()).ok());
        if let (Some(p), Some(mut a)) = (params, crate::edit::load_analysis(id)) {
            let _ = crate::dropsync::before_generate(&mut a);
            let mut plain = p.clone();
            plain.theme = None;
            plain.energy = EnergyLevel::High;
            let again = generate_with(&a, &plain);
            let cues = |s: &Show| serde_json::to_string(&s.tracks).ok().and_then(|j| serde_json::from_str::<Vec<crate::show::GroupTrack>>(&j).ok()).and_then(|t| serde_json::to_string(&t).ok());
            if lines_up(high, &again) && cues(&again) == cues(high) {
                let mut hi = generate_one(&a, &p, theme, EnergyLevel::High);
                let mut lo = generate_one(&a, &p, theme, EnergyLevel::Low);
                stamp(high, &mut hi, set, theme, false, "");
                stamp(high, &mut lo, set, theme, false, "");
                if lines_up(high, &hi) && lines_up(high, &lo) {
                    if !ephemeral {
                        let _ = save_pair(high, &hi, &lo, &key);
                    }
                    return (hi, lo, Source::Generated);
                }
            }
        }
    }
    let mut hi = super::derive(high, set, theme, venue);
    let mut lo = crate::energy::soften::derive(&hi);
    stamp(high, &mut hi, set, theme, true, vname);
    stamp(high, &mut lo, set, theme, true, vname);
    if !ephemeral && high.energy.is_none() {
        let _ = save_pair(high, &hi, &lo, &key);
    }
    (hi, lo, Source::Derived)
}

/// The Low of a themed variant (the energy layer's fallback for a themed show on a deck).
pub fn low_of(themed: &Show) -> Show {
    if let Some(t) = &themed.theme {
        if let Some(lo) = read_gz(&variant_path(&t.key, &themed.meta.track_id, true)) {
            if lo.theme.as_ref().is_some_and(|x| x.of == t.of) && lines_up(themed, &lo) {
                return lo;
            }
        }
    }
    crate::energy::soften::derive(themed)
}

/// A theme's palette as the rig makes it, for the editor: per colour its wedge / bar recipes and
/// what the wedge looks like.
pub fn realise(colors: &[[u8; 3]]) -> serde_json::Value {
    let t = ColorTheme { colors: colors.to_vec(), ..Default::default() };
    let pal = Palette::of(&t);
    let list: Vec<_> = colors
        .iter()
        .map(|c| {
            let k = super::ink(*c);
            let w = k.wedge;
            serde_json::json!({
                "rgb": c, "white": super::is_white(*c),
                "wedge": [w.r, w.g, w.b, w.w, w.a, w.uv], "bar": [k.bar.r, k.bar.g, k.bar.b],
                "wedge_looks": super::looks_like(w), "bar_looks": super::looks_like(k.bar),
            })
        })
        .collect();
    serde_json::json!({"colors": list, "hues": pal.chroma.len(), "white_added": !colors.iter().any(|c| super::is_white(*c))})
}
