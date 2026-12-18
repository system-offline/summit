//! Show editing for the timeline editor: cue operations with undo / redo, and the version store
//! that keeps user edits safe from re-generation (the beat-grid "user source" rule).
//!
//! Files (all under `~/summit/data/lighting/shows/`):
//! - `<id>.json`              the active show (what decks load). A user-edited one has `edit` set.
//! - `<id>.generated.json`    the newest machine-made show when the active one is user-edited:
//!                            generation writes here instead of replacing the edit.
//! - `<id>.versions/<ms>.json` earlier active shows (each save / generate / restore archives the
//!                            one it replaces; newest 30 kept).
//!
//! Times in operations are in the show's own timebase (beats for generated shows, see `Show`).
//! Tracks are addressed by index into `show.tracks`, cues by index into that track's cues, which
//! the editor keeps sorted by start (operations return the new index).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::show::{Color, Cue, EditInfo, GroupTrack, SectionKind, Show};

const UNDO_DEPTH: usize = 200;

fn two() -> f64 {
    2.0
}
const KEEP_VERSIONS: usize = 30;

/// A cue reference: track index + cue index.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CueRef {
    pub track: usize,
    pub index: usize,
}

/// Timeline editor operations (JSON: `{"op":"move_cue","track":0,"index":3,"start":64}`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum EditOp {
    /// Add a cue on a track (the track for `group` is created if `track` is None).
    AddCue {
        #[serde(default)]
        track: Option<usize>,
        #[serde(default)]
        group: Option<String>,
        cue: Cue,
    },
    /// Move a cue so it starts at `start` (length kept).
    MoveCue { track: usize, index: usize, start: f64 },
    /// Change a cue's start and/or end.
    ResizeCue {
        track: usize,
        index: usize,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
    },
    DeleteCue { track: usize, index: usize },
    /// Merge `patch` (cue JSON fields: color, color_to, intensity, intensity_to, fade_in, fade_out,
    /// strobe, effect; `null` clears an optional one) into a cue.
    SetCue { track: usize, index: usize, patch: Value },
    /// The same patch on several cues (multi-select).
    SetCues { items: Vec<CueRef>, patch: Value },
    /// Shift several cues by `delta` (multi-select drag).
    MoveCues { items: Vec<CueRef>, delta: f64 },
    DeleteCues { items: Vec<CueRef> },
    /// Copy [start, end) to `to` (replacing what is there), on `tracks` (None = all).
    CopyRange {
        start: f64,
        end: f64,
        to: f64,
        #[serde(default)]
        tracks: Option<Vec<usize>>,
    },
    /// Copy section `from`'s cues into section `to` (repeated / cut to fit its length).
    CopySection {
        from: usize,
        to: usize,
        #[serde(default)]
        tracks: Option<Vec<usize>>,
    },
    /// Remove everything in [start, end) (cues crossing the edges are trimmed).
    ClearRange {
        start: f64,
        end: f64,
        #[serde(default)]
        tracks: Option<Vec<usize>>,
    },
    /// Replace [start, end) with the same range of another show (by group name; regenerate one section).
    Splice { start: f64, end: f64, from: Box<Show> },
    /// Relabel a section (kind / label / why).
    SetSection {
        index: usize,
        #[serde(default)]
        kind: Option<SectionKind>,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        why: Option<String>,
    },
    /// Insert a Build (build.rs) over [start, end) on `groups` (empty = "all", layered on top) plus a
    /// `hit_beats` drop hit after `end` (0 = none). Marked as a user build: regenerating the section
    /// keeps it. Move / resize it like any cue; its look is edited through `params` (set_cue patch
    /// `{"effect":{"type":"build",…}}`).
    InsertBuild {
        start: f64,
        end: f64,
        #[serde(default)]
        groups: Vec<String>,
        #[serde(default)]
        params: crate::build::BuildParams,
        #[serde(default = "two")]
        hit_beats: f64,
    },
    /// Regenerate one section from a freshly generated show (keeps user builds).
    RegenerateSection { section: usize, from: Box<Show> },
    AddTrack { group: String },
    RemoveTrack { track: usize },
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct EditResult {
    /// New position of the cue an op added / moved / resized.
    pub index: Option<usize>,
    pub can_undo: usize,
    pub can_redo: usize,
    pub dirty: bool,
}

/// One open show in the editor.
pub struct ShowEditor {
    pub show: Show,
    undo: Vec<Show>,
    redo: Vec<Show>,
    /// Operations since the last save.
    pub ops: u32,
    pub dirty: bool,
}

impl ShowEditor {
    pub fn new(show: Show) -> ShowEditor {
        ShowEditor { show, undo: vec![], redo: vec![], ops: 0, dirty: false }
    }

    /// Open the active show of a track.
    pub fn open(track_id: &str) -> Result<ShowEditor, String> {
        Ok(ShowEditor::new(Show::load(track_id)?))
    }

    pub fn result(&self, index: Option<usize>) -> EditResult {
        EditResult { index, can_undo: self.undo.len(), can_redo: self.redo.len(), dirty: self.dirty }
    }

    /// Apply an operation (undoable). On error the show is unchanged.
    pub fn apply(&mut self, op: &EditOp) -> Result<EditResult, String> {
        let before = self.show.clone();
        match apply_op(&mut self.show, op) {
            Ok(idx) => {
                self.undo.push(before);
                if self.undo.len() > UNDO_DEPTH {
                    self.undo.remove(0);
                }
                self.redo.clear();
                self.ops += 1;
                self.dirty = true;
                Ok(self.result(idx))
            }
            Err(e) => {
                self.show = before;
                Err(e)
            }
        }
    }

    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(s) => {
                self.redo.push(std::mem::replace(&mut self.show, s));
                self.ops = self.ops.saturating_sub(1);
                self.dirty = true;
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(s) => {
                self.undo.push(std::mem::replace(&mut self.show, s));
                self.ops += 1;
                self.dirty = true;
                true
            }
            None => false,
        }
    }

    /// Save as the track's active, user-edited show (previous active archived). Returns the saved
    /// show's edit info.
    pub fn save(&mut self) -> Result<EditInfo, String> {
        let info = save_user_edit(&mut self.show, self.ops)?;
        self.dirty = false;
        self.ops = 0;
        Ok(info)
    }
}

fn track_mut(show: &mut Show, t: usize) -> Result<&mut GroupTrack, String> {
    let n = show.tracks.len();
    show.tracks.get_mut(t).ok_or_else(|| format!("no track {t} (show has {n})"))
}

fn cue_mut(show: &mut Show, t: usize, i: usize) -> Result<&mut Cue, String> {
    let tr = track_mut(show, t)?;
    let n = tr.cues.len();
    tr.cues.get_mut(i).ok_or_else(|| format!("no cue {i} on track {t} (it has {n})"))
}

/// Sort a track's cues by start; returns where the cue that was at `index` went.
fn sort_track(tr: &mut GroupTrack, index: Option<usize>) -> Option<usize> {
    let mut idx: Vec<usize> = (0..tr.cues.len()).collect();
    idx.sort_by(|&a, &b| tr.cues[a].start.total_cmp(&tr.cues[b].start).then(a.cmp(&b)));
    let cues: Vec<Cue> = idx.iter().map(|&i| tr.cues[i].clone()).collect();
    tr.cues = cues;
    index.and_then(|old| idx.iter().position(|&i| i == old))
}

fn check_cue(c: &Cue) -> Result<(), String> {
    if !(c.start.is_finite() && c.end.is_finite()) || c.end <= c.start {
        return Err(format!("a cue needs end > start (got {}..{})", c.start, c.end));
    }
    if !(0.0..=1.0).contains(&c.intensity) {
        return Err("intensity must be 0..1".into());
    }
    Ok(())
}

fn lerp_c(a: Color, b: Color, x: f64) -> Color {
    let l = |p: u8, q: u8| (p as f64 + (q as f64 - p as f64) * x).round().clamp(0.0, 255.0) as u8;
    Color { r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), w: l(a.w, b.w), a: l(a.a, b.a), uv: l(a.uv, b.uv) }
}

/// The part of `c` inside [a, b) (None if they don't overlap), with ramps re-based and fades kept
/// only on untouched edges.
pub fn slice_cue(c: &Cue, a: f64, b: f64) -> Option<Cue> {
    let s = c.start.max(a);
    let e = c.end.min(b);
    if e <= s {
        return None;
    }
    let len = c.end - c.start;
    let x0 = (s - c.start) / len;
    let x1 = (e - c.start) / len;
    let mut o = c.clone();
    o.start = s;
    o.end = e;
    if let Some(to) = c.color_to {
        o.color = lerp_c(c.color, to, x0);
        o.color_to = Some(lerp_c(c.color, to, x1));
    }
    if let Some(to) = c.intensity_to {
        let l = |x: f64| (c.intensity as f64 + (to as f64 - c.intensity as f64) * x) as f32;
        o.intensity = l(x0);
        o.intensity_to = Some(l(x1));
    }
    if s > c.start {
        o.fade_in = 0.0;
    }
    if e < c.end {
        o.fade_out = 0.0;
    }
    Some(o)
}

fn clear(tr: &mut GroupTrack, a: f64, b: f64) {
    let mut out = Vec::with_capacity(tr.cues.len());
    for c in &tr.cues {
        if c.end <= a || c.start >= b {
            out.push(c.clone());
            continue;
        }
        if let Some(l) = slice_cue(c, f64::NEG_INFINITY, a) {
            out.push(l);
        }
        if let Some(r) = slice_cue(c, b, f64::INFINITY) {
            out.push(r);
        }
    }
    tr.cues = out;
}

fn sel(show: &Show, tracks: &Option<Vec<usize>>) -> Vec<usize> {
    match tracks {
        Some(t) => t.iter().copied().filter(|&i| i < show.tracks.len()).collect(),
        None => (0..show.tracks.len()).collect(),
    }
}

/// Copy [a, b) of `src` cues onto [to, to + len) — repeated until `limit` (end of target), or once.
fn copy_into(tr: &mut GroupTrack, src: &[Cue], a: f64, b: f64, to: f64, limit: f64) {
    let len = b - a;
    if len <= 0.0 {
        return;
    }
    clear(tr, to, limit);
    let mut off = to;
    while off < limit - 1e-9 {
        for c in src {
            if let Some(mut s) = slice_cue(c, a, b) {
                s.start += off - a;
                s.end += off - a;
                if let Some(s) = slice_cue(&s, off, limit) {
                    tr.cues.push(s);
                }
            }
        }
        off += len;
    }
    sort_track(tr, None);
}

fn patch_cue(c: &mut Cue, patch: &Value) -> Result<(), String> {
    let Some(p) = patch.as_object() else { return Err("patch must be an object".into()) };
    let mut v = serde_json::to_value(&*c).map_err(|e| e.to_string())?;
    let o = v.as_object_mut().unwrap();
    for (k, x) in p {
        if k == "start" || k == "end" {
            return Err("use move_cue / resize_cue for times".into());
        }
        if x.is_null() {
            o.remove(k);
        } else {
            o.insert(k.clone(), x.clone());
        }
    }
    let n: Cue = serde_json::from_value(v).map_err(|e| format!("bad cue patch: {e}"))?;
    check_cue(&n)?;
    *c = n;
    Ok(())
}

fn apply_op(show: &mut Show, op: &EditOp) -> Result<Option<usize>, String> {
    match op {
        EditOp::AddCue { track, group, cue } => {
            check_cue(cue)?;
            let t = match (track, group) {
                (Some(t), _) => *t,
                (None, Some(g)) => match show.tracks.iter().position(|tr| &tr.group == g) {
                    Some(t) => t,
                    None => {
                        show.tracks.push(GroupTrack { group: g.clone(), cues: vec![] });
                        show.tracks.len() - 1
                    }
                },
                (None, None) => return Err("add_cue needs a track or a group".into()),
            };
            let tr = track_mut(show, t)?;
            tr.cues.push(cue.clone());
            let i = tr.cues.len() - 1;
            Ok(sort_track(tr, Some(i)))
        }
        EditOp::MoveCue { track, index, start } => {
            let c = cue_mut(show, *track, *index)?;
            let len = c.end - c.start;
            c.start = *start;
            c.end = *start + len;
            check_cue(c)?;
            Ok(sort_track(track_mut(show, *track)?, Some(*index)))
        }
        EditOp::ResizeCue { track, index, start, end } => {
            let c = cue_mut(show, *track, *index)?;
            if let Some(s) = start {
                c.start = *s;
            }
            if let Some(e) = end {
                c.end = *e;
            }
            check_cue(c)?;
            Ok(sort_track(track_mut(show, *track)?, Some(*index)))
        }
        EditOp::DeleteCue { track, index } => {
            let tr = track_mut(show, *track)?;
            if *index >= tr.cues.len() {
                return Err(format!("no cue {index} on track {track}"));
            }
            tr.cues.remove(*index);
            Ok(None)
        }
        EditOp::SetCue { track, index, patch } => {
            patch_cue(cue_mut(show, *track, *index)?, patch)?;
            Ok(Some(*index))
        }
        EditOp::SetCues { items, patch } => {
            for it in items {
                patch_cue(cue_mut(show, it.track, it.index)?, patch)?;
            }
            Ok(None)
        }
        EditOp::MoveCues { items, delta } => {
            for it in items {
                let c = cue_mut(show, it.track, it.index)?;
                c.start += delta;
                c.end += delta;
            }
            let mut ts: Vec<usize> = items.iter().map(|i| i.track).collect();
            ts.sort_unstable();
            ts.dedup();
            for t in ts {
                sort_track(track_mut(show, t)?, None);
            }
            Ok(None)
        }
        EditOp::DeleteCues { items } => {
            let mut its = items.clone();
            its.sort_by(|a, b| (b.track, b.index).cmp(&(a.track, a.index)));
            its.dedup();
            for it in its {
                let tr = track_mut(show, it.track)?;
                if it.index >= tr.cues.len() {
                    return Err(format!("no cue {} on track {}", it.index, it.track));
                }
                tr.cues.remove(it.index);
            }
            Ok(None)
        }
        EditOp::CopyRange { start, end, to, tracks } => {
            if end <= start {
                return Err("copy_range needs end > start".into());
            }
            for t in sel(show, tracks) {
                let tr = &mut show.tracks[t];
                let src = tr.cues.clone();
                copy_into(tr, &src, *start, *end, *to, *to + (end - start));
            }
            Ok(None)
        }
        EditOp::CopySection { from, to, tracks } => {
            let n = show.sections.len();
            let (a, b) = show.sections.get(*from).map(|s| (s.start, s.end)).ok_or_else(|| format!("no section {from} (show has {n})"))?;
            let (c, d) = show.sections.get(*to).map(|s| (s.start, s.end)).ok_or_else(|| format!("no section {to} (show has {n})"))?;
            for t in sel(show, tracks) {
                let tr = &mut show.tracks[t];
                let src = tr.cues.clone();
                copy_into(tr, &src, a, b, c, d);
            }
            let why = format!("edited: looks copied from section {} ({})", from + 1, show.sections[*from].label);
            show.sections[*to].why = why;
            Ok(None)
        }
        EditOp::ClearRange { start, end, tracks } => {
            for t in sel(show, tracks) {
                clear(&mut show.tracks[t], *start, *end);
            }
            Ok(None)
        }
        EditOp::Splice { start, end, from } => {
            splice(show, *start, *end, from);
            Ok(None)
        }
        EditOp::SetSection { index, kind, label, why } => {
            let n = show.sections.len();
            let s = show.sections.get_mut(*index).ok_or_else(|| format!("no section {index} (show has {n})"))?;
            if let Some(k) = kind {
                s.kind = *k;
            }
            if let Some(l) = label {
                s.label = l.clone();
            }
            if let Some(w) = why {
                s.why = w.clone();
            }
            Ok(Some(*index))
        }
        EditOp::InsertBuild { start, end, groups, params, hit_beats } => {
            if !(end > start) {
                return Err("a build needs end > start".into());
            }
            let hit = match show.timebase {
                crate::show::Timebase::Beats => hit_beats.max(0.0),
                crate::show::Timebase::Ms => hit_beats.max(0.0) * show.ms_per_beat(),
            };
            let mut bp = params.clone();
            bp.user = true;
            bp.hit_beats = hit_beats.max(0.0) as f32;
            let color = bp.colors.first().copied().unwrap_or(Color::WHITE);
            let cue = Cue {
                start: *start,
                end: end + hit,
                color,
                color_to: None,
                intensity: bp.intensity.clamp(0.0, 1.0),
                intensity_to: None,
                fade_in: 0.0,
                fade_out: 0.0,
                strobe: None,
                effect: Some(crate::show::Effect::Build(bp)),
                layer: None,
            };
            let groups = if groups.is_empty() { vec!["all".to_string()] } else { groups.clone() };
            let mut first = None;
            for g in &groups {
                let t = match show.tracks.iter().rposition(|tr| &tr.group == g) {
                    Some(t) => t,
                    None => {
                        show.tracks.push(GroupTrack { group: g.clone(), cues: vec![] });
                        show.tracks.len() - 1
                    }
                };
                let tr = &mut show.tracks[t];
                clear(tr, *start, end + hit);
                tr.cues.push(cue.clone());
                let i = tr.cues.len() - 1;
                let idx = sort_track(tr, Some(i));
                first.get_or_insert(idx);
            }
            Ok(first.flatten())
        }
        EditOp::RegenerateSection { section, from } => {
            regenerate_section(show, *section, from)?;
            Ok(Some(*section))
        }
        EditOp::AddTrack { group } => {
            show.tracks.push(GroupTrack { group: group.clone(), cues: vec![] });
            Ok(Some(show.tracks.len() - 1))
        }
        EditOp::RemoveTrack { track } => {
            if *track >= show.tracks.len() {
                return Err(format!("no track {track}"));
            }
            show.tracks.remove(*track);
            Ok(None)
        }
    }
}

/// Replace [a, b) (this show's timebase) with the same stretch of `src`, matched by group name
/// (src times converted through track ms when the timebases / grids differ).
pub fn splice(show: &mut Show, a: f64, b: f64, src: &Show) {
    let same = show.timebase == src.timebase
        && (show.meta.bpm - src.meta.bpm).abs() < 1e-6
        && (show.meta.beat_offset_ms - src.meta.beat_offset_ms).abs() < 1e-3;
    let dst = Show { tracks: vec![], sections: vec![], ..show.clone() };
    let conv = |t: f64| if same { t } else { dst.from_ms(src.to_ms(t)) };
    for tr in show.tracks.iter_mut() {
        clear(tr, a, b);
    }
    for st in &src.tracks {
        let ti = match show.tracks.iter().position(|t| t.group == st.group) {
            Some(i) => i,
            None => {
                show.tracks.push(GroupTrack { group: st.group.clone(), cues: vec![] });
                show.tracks.len() - 1
            }
        };
        for c in &st.cues {
            let mut c2 = c.clone();
            c2.start = conv(c.start);
            c2.end = conv(c.end);
            if !same {
                c2.fade_in = conv(c.start + c.fade_in) - c2.start;
                c2.fade_out = c2.end - conv(c.end - c.fade_out);
            }
            if let Some(s) = slice_cue(&c2, a, b) {
                show.tracks[ti].cues.push(s);
            }
        }
        sort_track(&mut show.tracks[ti], None);
    }
}

/// Regenerate one section: splice the section's stretch from a freshly generated `generated` show
/// (same analysis, other parameters / seed) and take over its "why".
pub fn regenerate_section(show: &mut Show, section: usize, generated: &Show) -> Result<(), String> {
    let n = show.sections.len();
    let (a, b) = show.sections.get(section).map(|s| (s.start, s.end)).ok_or_else(|| format!("no section {section} (show has {n})"))?;
    // user-inserted builds overlapping the section survive (they are edits, not generated looks)
    let keep: Vec<(String, Cue)> = show
        .tracks
        .iter()
        .flat_map(|t| t.cues.iter().map(move |c| (t.group.clone(), c)))
        .filter(|(_, c)| c.end > a && c.start < b && matches!(&c.effect, Some(crate::show::Effect::Build(bp)) if bp.user))
        .map(|(g, c)| (g, c.clone()))
        .collect();
    splice(show, a, b, generated);
    for (g, c) in keep {
        let t = match show.tracks.iter().rposition(|t| t.group == g) {
            Some(t) => t,
            None => {
                show.tracks.push(GroupTrack { group: g.clone(), cues: vec![] });
                show.tracks.len() - 1
            }
        };
        clear(&mut show.tracks[t], c.start, c.end);
        show.tracks[t].cues.push(c);
        sort_track(&mut show.tracks[t], None);
    }
    let mid = show.to_ms((a + b) / 2.0);
    if let Some(gs) = generated.sections.iter().find(|s| generated.to_ms(s.start) <= mid && mid < generated.to_ms(s.end)) {
        show.sections[section].why = format!("regenerated ({} seed {}): {}", generated.meta.style, generated.meta.seed, gs.why);
    }
    Ok(())
}

// ------------------------------------------------------------------ versions

fn shows_dir() -> std::path::PathBuf {
    crate::data_dir().join("shows")
}

pub fn generated_path(track_id: &str) -> std::path::PathBuf {
    shows_dir().join(format!("{}.generated.json", crate::show::sanitize(track_id)))
}

fn versions_dir(track_id: &str) -> std::path::PathBuf {
    shows_dir().join(format!("{}.versions", crate::show::sanitize(track_id)))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Move the current active show (if any) into the versions folder; prune to the newest 30.
fn archive_active(track_id: &str) -> Result<(), String> {
    let p = Show::path_for(track_id);
    if !p.exists() {
        return Ok(());
    }
    let dir = versions_dir(track_id);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut t = now_ms();
    while dir.join(format!("{t}.json")).exists() {
        t += 1;
    }
    std::fs::copy(&p, dir.join(format!("{t}.json"))).map_err(|e| format!("archive {}: {e}", p.display()))?;
    let mut all: Vec<_> = std::fs::read_dir(&dir).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().map(|x| x == "json").unwrap_or(false)).collect()).unwrap_or_default();
    all.sort();
    while all.len() > KEEP_VERSIONS {
        let _ = std::fs::remove_file(all.remove(0));
    }
    Ok(())
}

/// Save `show` as the track's active user-edited show: stamps `edit`, archives the old active.
pub fn save_user_edit(show: &mut Show, ops: u32) -> Result<EditInfo, String> {
    let id = show.meta.track_id.clone();
    if id.is_empty() {
        return Err("show has no track id".into());
    }
    let prev = Show::load(&id).ok();
    let parent = prev.as_ref().and_then(|p| p.edit.as_ref()).map(|e| e.version).unwrap_or(0);
    let base = prev.as_ref().filter(|p| p.edit.is_none()).map(|p| (p.meta.generator.clone(), p.meta.seed, p.meta.style.clone()));
    let old = show.edit.clone().unwrap_or_default();
    let (bg, bs, bst) = base.unwrap_or((
        if old.base_generator.is_empty() { show.meta.generator.clone() } else { old.base_generator.clone() },
        if old.base_generator.is_empty() { show.meta.seed } else { old.base_seed },
        if old.base_generator.is_empty() { show.meta.style.clone() } else { old.base_style.clone() },
    ));
    let info = EditInfo {
        version: parent.max(old.version) + 1,
        parent,
        edited_at: now_ms() / 1000,
        base_generator: bg,
        base_seed: bs,
        base_style: bst,
        ops,
    };
    show.edit = Some(info.clone());
    archive_active(&id)?;
    show.save()?;
    Ok(info)
}

/// What generation did with a new show.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GeneratedSave {
    pub path: String,
    /// true = the active show is user-edited, so the new one was kept aside (`<id>.generated.json`).
    pub kept_user_edit: bool,
}

/// Save a machine-made show (generation / import), honouring the user-source rule: if the active
/// show is user-edited, write `<id>.generated.json` and leave the edit active.
pub fn save_generated(show: &Show) -> Result<GeneratedSave, String> {
    let id = &show.meta.track_id;
    let active = Show::load(id).ok();
    if active.map(|a| a.is_user_edited()).unwrap_or(false) {
        let p = generated_path(id);
        crate::write_atomic(&p, show.to_json().as_bytes())?;
        return Ok(GeneratedSave { path: p.display().to_string(), kept_user_edit: true });
    }
    archive_active(id)?;
    let p = show.save()?;
    Ok(GeneratedSave { path: p.display().to_string(), kept_user_edit: false })
}

/// Explicit user action: replace the user-edited show with the kept-aside generated one (the edit
/// is archived, so it can be restored).
pub fn adopt_generated(track_id: &str) -> Result<Show, String> {
    let p = generated_path(track_id);
    let s = std::fs::read_to_string(&p).map_err(|e| format!("no newer generated show ({}: {e})", p.display()))?;
    let show = Show::from_json(&s)?;
    archive_active(track_id)?;
    show.save()?;
    let _ = std::fs::remove_file(&p);
    Ok(show)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct VersionInfo {
    /// File stem (unix ms when archived) — pass to `restore_version`. "active" / "generated" for those.
    pub id: String,
    pub source: String,
    pub generator: String,
    pub style: String,
    pub seed: u64,
    pub edit_version: Option<u32>,
    pub archived_ms: u64,
    pub cues: usize,
}

fn info_of(id: &str, s: &Show, archived_ms: u64) -> VersionInfo {
    VersionInfo {
        id: id.into(),
        source: if s.edit.is_some() {
            "edited".into()
        } else if s.meta.generator.contains("import") {
            "imported".into()
        } else {
            "generated".into()
        },
        generator: s.meta.generator.clone(),
        style: s.meta.style.clone(),
        seed: s.meta.seed,
        edit_version: s.edit.as_ref().map(|e| e.version),
        archived_ms,
        cues: s.tracks.iter().map(|t| t.cues.len()).sum(),
    }
}

/// The active show, the kept-aside generated one, and archived versions (newest first).
pub fn versions(track_id: &str) -> Vec<VersionInfo> {
    let mut out = vec![];
    if let Ok(s) = Show::load(track_id) {
        out.push(info_of("active", &s, 0));
    }
    if let Ok(s) = std::fs::read_to_string(generated_path(track_id)).map_err(|e| e.to_string()).and_then(|j| Show::from_json(&j)) {
        out.push(info_of("generated", &s, 0));
    }
    let mut files: Vec<_> = std::fs::read_dir(versions_dir(track_id)).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    files.sort();
    files.reverse();
    for p in files {
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else { continue };
        if let Ok(s) = std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|j| Show::from_json(&j)) {
            out.push(info_of(stem, &s, stem.parse().unwrap_or(0)));
        }
    }
    out
}

/// Make an archived version (or "generated") the active show; the current one is archived.
pub fn restore_version(track_id: &str, version: &str) -> Result<Show, String> {
    if version == "generated" {
        return adopt_generated(track_id);
    }
    if !version.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("bad version id {version:?}"));
    }
    let p = versions_dir(track_id).join(format!("{version}.json"));
    let s = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let show = Show::from_json(&s)?;
    archive_active(track_id)?;
    show.save()?;
    Ok(show)
}

// ------------------------------------------------------------------ analysis cache

/// `~/summit/data/lighting/analysis/<id>.json`: the analysis a show was generated from, so one
/// section can be regenerated without decoding the track again.
pub fn analysis_path(track_id: &str) -> std::path::PathBuf {
    crate::data_dir().join("analysis").join(format!("{}.json", crate::show::sanitize(track_id)))
}

pub fn save_analysis(a: &crate::analysis::Analysis) -> Result<(), String> {
    crate::write_atomic(&analysis_path(&a.track_id), serde_json::to_string(a).map_err(|e| e.to_string())?.as_bytes())
}

pub fn load_analysis(track_id: &str) -> Option<crate::analysis::Analysis> {
    let s = std::fs::read_to_string(analysis_path(track_id)).ok()?;
    let a: crate::analysis::Analysis = serde_json::from_str(&s).ok()?;
    (a.version == crate::analysis::ANALYSIS_VERSION).then_some(a)
}
