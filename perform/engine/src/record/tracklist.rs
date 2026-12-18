//! The automatic tracklist: which track was audible when, from the decks' transport and the mixer
//! (channel fader, crossfader, master volume). Pure logic, fed a few samples a second.
//!
//! Rules (tuned for DJ sets, not radio logging):
//! - A deck is **audible** when it plays a track and its gain to the master (fader² × crossfader ×
//!   master > 0) is at least [`AUDIBLE_GAIN`] (−26 dB). Cueing in the headphones with the fader
//!   down is not audible.
//! - A track makes the list once it was audible for [`MIN_AUDIBLE_S`] in total (a quick check, a
//!   mistaken play, a cut-in of a second or two stay out).
//! - Its **start** is the moment it first became audible (when the DJ brought it in); its **end**
//!   the last moment it was. Brief drops (a fader ride, a cut, a break with the fader pulled) of
//!   less than [`MERGE_GAP_S`] don't split it; neither does moving it to another deck.
//! - **lead** is when it first became the loudest audible deck (useful for "now playing").

use serde::{Deserialize, Serialize};

/// Gain (linear, 0..1) at or above which a playing deck counts as heard: −26 dB.
pub const AUDIBLE_GAIN: f64 = 0.05;
/// Seconds of audibility before a track counts.
pub const MIN_AUDIBLE_S: f64 = 10.0;
/// A track silent for less than this and back again is the same entry.
pub const MERGE_GAP_S: f64 = 60.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeckSample {
    /// Track identity (the file path); None = empty deck.
    pub path: Option<String>,
    pub playing: bool,
    /// Linear gain to the master bus (fader² × crossfader × master on/off), 0..1.
    pub gain: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MixSample {
    /// Seconds since the recording started.
    pub t: f64,
    pub decks: Vec<DeckSample>,
}

/// What the app knows about a track (set when it loads it on a deck).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackLabel {
    #[serde(default)]
    pub track_id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub artist: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    #[serde(default)]
    pub track_id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub artist: Option<String>,
    /// Deck it was first heard on (0 = A).
    pub deck: usize,
    /// Seconds into the recording.
    pub start: f64,
    pub end: f64,
    /// When it first became the loudest deck (None = never led).
    #[serde(default)]
    pub lead: Option<f64>,
    /// Total seconds it was audible.
    pub audible: f64,
}

impl Entry {
    pub fn display(&self) -> String {
        let title = self.title.clone().unwrap_or_else(|| {
            std::path::Path::new(&self.path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        });
        match &self.artist {
            Some(a) if !a.is_empty() => format!("{a} – {title}"),
            _ => title,
        }
    }
}

#[derive(Default)]
pub struct Tracklist {
    /// All candidates (confirmed or not), in order of first audibility.
    items: Vec<Entry>,
    last_t: Option<f64>,
}

impl Tracklist {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed one sample (times must not go backwards; a gap between samples counts up to 1 s).
    pub fn feed(&mut self, s: &MixSample, label: impl Fn(&str) -> Option<TrackLabel>) {
        let dt = match self.last_t {
            Some(p) if s.t >= p => (s.t - p).min(1.0),
            Some(_) => return,
            None => 0.0,
        };
        self.last_t = Some(s.t);
        // the loudest audible deck leads
        let mut lead: Option<(usize, f64)> = None;
        for (d, x) in s.decks.iter().enumerate() {
            if audible(x) && lead.map_or(true, |(_, g)| x.gain > g) {
                lead = Some((d, x.gain));
            }
        }
        for (d, x) in s.decks.iter().enumerate() {
            if !audible(x) {
                continue;
            }
            let path = x.path.as_deref().unwrap_or_default();
            let i = match self.items.iter().rposition(|e| e.path == path && s.t - e.end <= MERGE_GAP_S) {
                Some(i) => i,
                None => {
                    let l = label(path).unwrap_or_default();
                    self.items.push(Entry {
                        path: path.to_string(),
                        track_id: l.track_id,
                        title: l.title,
                        artist: l.artist,
                        deck: d,
                        start: s.t,
                        end: s.t,
                        lead: None,
                        audible: 0.0,
                    });
                    self.items.len() - 1
                }
            };
            let e = &mut self.items[i];
            // Two decks playing the same track (a double) count once.
            if e.end < s.t || e.audible == 0.0 {
                e.audible += dt;
            }
            e.end = s.t;
            if lead.map(|(ld, _)| ld) == Some(d) && e.lead.is_none() {
                e.lead = Some(s.t);
            }
        }
    }

    /// Confirmed entries, by start time.
    pub fn entries(&self) -> Vec<Entry> {
        let mut v: Vec<Entry> = self.items.iter().filter(|e| e.audible >= MIN_AUDIBLE_S).cloned().collect();
        v.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
        v
    }

    /// Update labels the app supplied late (a track loaded before its info arrived).
    pub fn relabel(&mut self, label: impl Fn(&str) -> Option<TrackLabel>) {
        for e in self.items.iter_mut() {
            if e.title.is_none() {
                if let Some(l) = label(&e.path) {
                    e.track_id = l.track_id;
                    e.title = l.title;
                    e.artist = l.artist;
                }
            }
        }
    }
}

fn audible(x: &DeckSample) -> bool {
    x.playing && x.path.is_some() && x.gain >= AUDIBLE_GAIN
}

// ------------------------------------------------------------------ export

/// `hh:mm:ss` (or `mm:ss` under an hour).
pub fn clock(t: f64) -> String {
    let s = t.max(0.0).floor() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// Plain text: one line per track, `00:00  Artist – Title`.
pub fn to_text(entries: &[Entry]) -> String {
    let mut out = String::new();
    for (i, e) in entries.iter().enumerate() {
        out.push_str(&format!("{:>2}. {}  {}\n", i + 1, clock(e.start), e.display()));
    }
    out
}

fn cue_escape(s: &str) -> String {
    s.replace('"', "'")
}

/// CUE sheet for `audio_file` (a name next to the sheet). INDEX 01 is each track's start (CD
/// frames, 75/s), kept strictly increasing; track 1 gets an INDEX 00 at 0 when it starts later.
pub fn to_cue(entries: &[Entry], audio_file: &str, title: &str, performer: &str) -> String {
    let ext = audio_file.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let kind = if ext == "wav" || ext == "flac" { "WAVE" } else { "BINARY" };
    let mut out = format!(
        "PERFORMER \"{}\"\nTITLE \"{}\"\nFILE \"{}\" {}\n",
        cue_escape(performer),
        cue_escape(title),
        cue_escape(audio_file),
        kind
    );
    let mut last: i64 = -1;
    for (i, e) in entries.iter().enumerate() {
        let mut f = (e.start.max(0.0) * 75.0).round() as i64;
        if f <= last {
            f = last + 1;
        }
        last = f;
        out.push_str(&format!("  TRACK {:02} AUDIO\n", i + 1));
        out.push_str(&format!("    TITLE \"{}\"\n", cue_escape(&e.title.clone().unwrap_or_else(|| e.display()))));
        if let Some(a) = &e.artist {
            out.push_str(&format!("    PERFORMER \"{}\"\n", cue_escape(a)));
        }
        if i == 0 && f > 0 {
            out.push_str("    INDEX 00 00:00:00\n");
        }
        out.push_str(&format!("    INDEX 01 {}\n", cue_time(f)));
    }
    out
}

fn cue_time(frames: i64) -> String {
    let (m, s, f) = (frames / (75 * 60), (frames / 75) % 60, frames % 75);
    format!("{m:02}:{s:02}:{f:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ds(path: Option<&str>, playing: bool, gain: f64) -> DeckSample {
        DeckSample { path: path.map(str::to_string), playing, gain }
    }

    /// Simulate a two-deck mix at 5 samples/s with `f(t)` giving the decks.
    fn run(until: f64, f: impl Fn(f64) -> Vec<DeckSample>) -> Vec<Entry> {
        let mut tl = Tracklist::new();
        let mut t = 0.0;
        while t <= until {
            tl.feed(&MixSample { t, decks: f(t) }, |p| Some(TrackLabel { title: Some(p.to_uppercase()), ..Default::default() }));
            t += 0.2;
        }
        tl.entries()
    }

    #[test]
    fn a_simple_blend() {
        // A plays 0..200; B is cued in headphones (fader down) from 150, faded in 170..190; A out at 200.
        let e = run(400.0, |t| {
            let b_gain = if t < 170.0 { 0.0 } else { ((t - 170.0) / 20.0).min(1.0) };
            vec![ds(Some("a"), t < 200.0, 1.0), ds(Some("b"), t >= 150.0, b_gain)]
        });
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].path, "a");
        assert_eq!(e[0].start, 0.0);
        assert!((e[0].end - 200.0).abs() < 0.3, "{:?}", e[0]);
        assert_eq!(e[1].path, "b");
        // B is audible once fader² × … ≥ 0.05: (t-170)/20 ≥ 0.05 → t ≈ 171
        assert!((e[1].start - 171.0).abs() < 0.3, "{:?}", e[1]);
        assert!((e[1].lead.unwrap() - 200.0).abs() < 0.3, "B leads once A stops: {:?}", e[1]);
        assert_eq!(e[1].title.as_deref(), Some("B"));
    }

    #[test]
    fn short_checks_and_headphone_cueing_stay_out() {
        let e = run(120.0, |t| {
            vec![
                ds(Some("main"), true, 1.0),
                // a 4-second cut-in, and long headphone cueing with the fader down
                ds(Some("cut"), (30.0..34.0).contains(&t), 1.0),
            ]
        });
        assert_eq!(e.iter().map(|x| x.path.as_str()).collect::<Vec<_>>(), ["main"]);
        let e = run(120.0, |_| vec![ds(Some("main"), true, 1.0), ds(Some("cueing"), true, 0.01)]);
        assert_eq!(e.len(), 1);
    }

    #[test]
    fn a_break_does_not_split_but_a_replay_later_does() {
        let e = run(600.0, |t| {
            let playing = !(100.0..130.0).contains(&t) && t < 200.0 || t >= 400.0;
            vec![ds(Some("a"), playing, 1.0)]
        });
        assert_eq!(e.len(), 2, "{e:?}");
        assert_eq!((e[0].start, e[1].start.round()), (0.0, 400.0));
        assert!(e[0].end > 199.0);
    }

    #[test]
    fn crossfader_and_master_count() {
        // B plays at full fader but the crossfader is hard on A: not audible.
        let e = run(60.0, |_| vec![ds(Some("a"), true, 1.0), ds(Some("b"), true, 0.0)]);
        assert_eq!(e.len(), 1);
    }

    #[test]
    fn same_track_on_two_decks_is_one_entry() {
        let e = run(120.0, |t| vec![ds(Some("x"), true, 1.0), ds(Some("x"), t > 30.0, 1.0)]);
        assert_eq!(e.len(), 1);
        assert!((e[0].audible - 120.0).abs() < 0.5, "{:?}", e[0]);
    }

    #[test]
    fn exports() {
        let es = vec![
            Entry { path: "/m/a.mp3".into(), title: Some("Alpha".into()), artist: Some("DJ \"Q\"".into()), start: 0.0, end: 300.0, audible: 300.0, ..Default::default() },
            Entry { path: "/m/b.mp3".into(), title: None, start: 3725.4, end: 4000.0, audible: 200.0, deck: 1, ..Default::default() },
        ];
        let txt = to_text(&es);
        assert_eq!(txt, " 1. 00:00  DJ \"Q\" – Alpha\n 2. 1:02:05  b\n");
        let cue = to_cue(&es, "set.wav", "My set", "Me");
        assert!(cue.contains("FILE \"set.wav\" WAVE"));
        assert!(cue.contains("PERFORMER \"DJ 'Q'\""));
        assert!(cue.contains("INDEX 01 00:00:00"));
        // 3725.4 s = 62 min 5 s 30 frames
        assert!(cue.contains("INDEX 01 62:05:30"), "{cue}");
        let json = serde_json::to_string(&es).unwrap();
        let back: Vec<Entry> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, es);
    }

    #[test]
    fn cue_indexes_strictly_increase_and_pregap() {
        let es = vec![
            Entry { path: "a".into(), start: 12.0, ..Default::default() },
            Entry { path: "b".into(), start: 12.0, ..Default::default() },
        ];
        let cue = to_cue(&es, "x.flac", "t", "p");
        assert!(cue.contains("INDEX 00 00:00:00\n    INDEX 01 00:12:00"));
        assert!(cue.contains("INDEX 01 00:12:01"));
    }
}
