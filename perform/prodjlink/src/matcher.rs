//! Match what a player is playing to a track in Summit's library, from what the link tells a
//! passive listener: track length (CDJ-3000 position packets, whole seconds), track BPM (beat
//! packets), and a title/artist when the app has one. Never from the player's database.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Candidate {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    /// Seconds (0 = unknown).
    #[serde(default)]
    pub duration: f64,
    /// Library BPM (0 = unknown).
    #[serde(default)]
    pub bpm: f64,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Query {
    pub duration: Option<f64>,
    pub bpm: Option<f64>,
    pub title: Option<String>,
    pub artist: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Match {
    pub id: String,
    pub score: f64,
    /// Human-readable reasons ("length 5:12 = 5:12", "BPM 124.0 ≈ 124.0").
    pub why: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct MatchResult {
    pub best: Option<Match>,
    /// True when the best is clearly ahead of the rest (safe to drive the show automatically).
    pub confident: bool,
    pub candidates: Vec<Match>,
    /// Why there's no confident match.
    pub note: Option<String>,
}

fn mmss(s: f64) -> String {
    let s = s.round() as i64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Rank `cands` for `q`. Length within 1.5 s and BPM within 0.5 % are the main evidence; a title
/// match decides between equals.
pub fn rank(q: &Query, cands: &[Candidate], limit: usize) -> MatchResult {
    let mut out: Vec<Match> = Vec::new();
    let qt = q.title.as_deref().map(norm).filter(|s| !s.is_empty());
    let qa = q.artist.as_deref().map(norm).filter(|s| !s.is_empty());
    for c in cands {
        let mut score = 0.0;
        let mut why = Vec::new();
        if let Some(d) = q.duration.filter(|d| *d > 0.0) {
            if c.duration <= 0.0 {
                continue;
            }
            let diff = (c.duration - d).abs();
            if diff > 1.5 {
                continue;
            }
            score += 3.0 - diff;
            why.push(format!("length {} ≈ {}", mmss(c.duration), mmss(d)));
        }
        if let Some(b) = q.bpm.filter(|b| *b > 0.0) {
            if c.bpm > 0.0 {
                let rel = (c.bpm - b).abs() / b;
                if rel <= 0.005 {
                    score += 2.0 * (1.0 - rel / 0.005);
                    why.push(format!("BPM {:.1} ≈ {:.1}", c.bpm, b));
                } else if q.duration.is_none() {
                    continue;
                } else {
                    score -= 1.0;
                    why.push(format!("BPM {:.1} ≠ {:.1}", c.bpm, b));
                }
            }
        }
        if let Some(t) = &qt {
            let ct = norm(&c.title);
            if ct == *t {
                score += 3.0;
                why.push("same title".into());
            } else if !ct.is_empty() && (ct.contains(t.as_str()) || t.contains(ct.as_str())) {
                score += 1.5;
                why.push("similar title".into());
            } else if q.duration.is_none() {
                continue;
            }
        }
        if let Some(a) = &qa {
            if norm(&c.artist).contains(a.as_str()) {
                score += 1.0;
                why.push("same artist".into());
            }
        }
        if !why.is_empty() {
            out.push(Match { id: c.id.clone(), score, why });
        }
    }
    out.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    out.truncate(limit.max(1));
    let best = out.first().cloned();
    let (confident, note) = match (&best, out.get(1)) {
        (None, _) => (false, Some("no library track has this length and tempo".to_string())),
        (Some(b), _) if b.score < 3.0 => (false, Some("weak evidence (need the track length or a title)".to_string())),
        (Some(b), Some(s)) if b.score - s.score < 1.0 => {
            (false, Some(format!("{} tracks fit equally well; pick one", out.iter().filter(|m| b.score - m.score < 1.0).count())))
        }
        _ => (true, None),
    };
    MatchResult { best, confident, candidates: out, note }
}
