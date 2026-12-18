//! Shift matches ("pitch-shift key match"): tracks that land in a compatible key when they are played at the
//! reference deck's tempo **with keylock off**.
//!
//! Playing a candidate (bpm_c, key_c) at the reference tempo bpm_ref without keylock multiplies its speed by
//! `r = bpm_ref / (bpm_c · k)` (k ∈ {1, 2, ½}: half / double time, whichever is closest) and shifts its pitch by
//! `s = 12·log2(r)` semitones. Its heard key is key_c transposed by `round(s)`; `cents_off` is what's left
//! (|s − round(s)|·100, after the reference's own pitch offset and both tunings). A match is a heard key that is
//! the reference key, its relative, or ±1 on the Camelot wheel (optionally the energy-boost / diagonal moves),
//! within `max_cents`. A quarter tone off clashes even when the "key" is right, so cents weigh heavily in the score.
//!
//! The user mostly wants slower songs sped up: speed-ups are favoured by default (`prefer_speed_up`) and can be
//! required (`speed_up_only`). Tracks that already fit without a key change (transposition 0) are ordinary
//! Matches and are left out unless `include_native`.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::Result;

/// A Camelot key: number 1–12, minor (`A`) or major (`B`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Camelot {
    pub n: u8,
    pub major: bool,
}

impl Camelot {
    /// "8A", "8b", Open Key "1m", "Am", "A minor"…
    pub fn parse(s: &str) -> Option<Camelot> {
        // Open Key: 1m = 8A, 1d = 8B (Camelot = Open Key + 7).
        let t = s.trim().to_ascii_lowercase();
        if let Some((num, l)) = t.split_at_checked(t.len().saturating_sub(1)) {
            if let (Ok(n), "m" | "d") = (num.parse::<i32>(), l) {
                if (1..=12).contains(&n) {
                    return Some(Camelot { n: ((n - 1 + 7) % 12 + 1) as u8, major: l == "d" });
                }
            }
        }
        let c = crate::scan::to_camelot(s)?;
        let major = c.ends_with('B');
        let n: u8 = c[..c.len() - 1].parse().ok()?;
        Some(Camelot { n, major })
    }

    /// Transposed by `semitones` (each semitone = 7 steps round the wheel).
    pub fn shift(self, semitones: i32) -> Camelot {
        let m = ((self.n as i32 - 1 + 7 * semitones).rem_euclid(12)) + 1;
        Camelot { n: m as u8, major: self.major }
    }

    pub fn name(self) -> String {
        format!("{}{}", self.n, if self.major { 'B' } else { 'A' })
    }
}

/// How the heard key relates to the reference key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    /// The same key.
    Same,
    /// Relative major / minor (same number).
    Relative,
    /// +1 on the wheel (a fifth up: the dominant).
    Up,
    /// −1 on the wheel (a fifth down: the subdominant).
    Down,
    /// +2, same letter (a whole tone up; "energy boost"). Only with `extended`.
    Boost,
    /// Diagonal: 8A→9B / 8B→7A. Only with `extended`.
    Diagonal,
}

impl Relation {
    pub fn weight(self) -> f64 {
        match self {
            Relation::Same => 1.0,
            Relation::Relative => 0.9,
            Relation::Up | Relation::Down => 0.85,
            Relation::Boost | Relation::Diagonal => 0.6,
        }
    }

    /// `heard` relative to `reference`.
    pub fn of(heard: Camelot, reference: Camelot, extended: bool) -> Option<Relation> {
        let d = (heard.n as i32 - reference.n as i32).rem_euclid(12);
        let same_letter = heard.major == reference.major;
        match (d, same_letter) {
            (0, true) => Some(Relation::Same),
            (0, false) => Some(Relation::Relative),
            (1, true) => Some(Relation::Up),
            (11, true) => Some(Relation::Down),
            (2, true) if extended => Some(Relation::Boost),
            // minor ref → major +1; major ref → minor −1
            (1, false) if extended && !reference.major => Some(Relation::Diagonal),
            (11, false) if extended && reference.major => Some(Relation::Diagonal),
            _ => None,
        }
    }
}

/// The reference: the deck you're hearing.
#[derive(Clone, Debug, Deserialize)]
pub struct ShiftRef {
    /// Tempo as heard (the deck's effective BPM).
    #[serde(default)]
    pub bpm: f64,
    /// The track's own key (not shifted).
    #[serde(default)]
    pub key: String,
    /// The deck's pitch offset as heard in semitones (12·log2(rate) with keylock off; 0 with keylock on).
    #[serde(default)]
    pub pitch: f64,
    /// The track's tuning, cents off A440 (0 if unknown).
    #[serde(default)]
    pub tuning_cents: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct ShiftOpts {
    /// Largest speed-up, percent.
    pub max_up_pct: f64,
    /// Largest slow-down, percent (positive number).
    pub max_down_pct: f64,
    /// Only tracks that get faster.
    pub speed_up_only: bool,
    /// Rank speed-ups above slow-downs (the default; slow-downs lose a little score).
    pub prefer_speed_up: bool,
    /// Worse than this is no match.
    pub max_cents: f64,
    /// Also energy boost (+2) and diagonal moves.
    pub extended: bool,
    /// Also tracks that fit without a key change (ordinary Matches).
    pub include_native: bool,
}

impl Default for ShiftOpts {
    fn default() -> Self {
        ShiftOpts {
            max_up_pct: 8.0,
            max_down_pct: 4.0,
            speed_up_only: false,
            prefer_speed_up: true,
            max_cents: 50.0,
            extended: false,
            include_native: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct ShiftMatch {
    /// Speed factor (>1 = faster).
    pub ratio: f64,
    /// (ratio − 1)·100.
    pub tempo_pct: f64,
    /// 1, 2 (candidate played at double time) or 0.5 (half time).
    pub time_mult: f64,
    /// Exact pitch change, semitones (12·log2(ratio)).
    pub semitones: f64,
    /// The whole-semitone transposition the key moves by (relative to the reference's heard pitch).
    pub transpose: i32,
    /// How far between semitones it lands, relative to the reference (signed, −50…50).
    pub cents: f64,
    /// |cents|.
    pub cents_off: f64,
    /// The candidate's own key.
    pub key: String,
    /// The candidate's key as heard at the new tempo.
    pub effective_key: String,
    /// The reference key as heard.
    pub ref_key: String,
    pub relation: Relation,
    /// 0…1 (higher is better).
    pub score: f64,
}

/// Cents error → weight: ≤10 c perfect, 30 c still good (0.75), 50 c borderline (0.3).
pub fn cents_weight(c: f64) -> f64 {
    let c = c.abs();
    if c <= 10.0 {
        1.0
    } else if c <= 30.0 {
        1.0 - 0.25 * (c - 10.0) / 20.0
    } else {
        (0.75 - 0.45 * (c - 30.0) / 20.0).max(0.05)
    }
}

/// Does `candidate` (bpm, key, tuning cents) fit `reference` when played at its tempo without keylock?
pub fn shift_match(reference: &ShiftRef, bpm: f64, key: &str, tuning_cents: f64, opts: &ShiftOpts) -> Option<ShiftMatch> {
    let rk = Camelot::parse(&reference.key)?;
    let ck = Camelot::parse(key)?;
    shift_match_parsed(reference, rk, bpm, ck, tuning_cents, opts)
}

fn shift_match_parsed(
    reference: &ShiftRef,
    rk: Camelot,
    bpm: f64,
    ck: Camelot,
    tuning_cents: f64,
    opts: &ShiftOpts,
) -> Option<ShiftMatch> {
    if !(bpm > 0.0) || !(reference.bpm > 0.0) {
        return None;
    }
    // The time multiple closest to the reference tempo.
    let (mut k, mut r) = (1.0, reference.bpm / bpm);
    for m in [2.0, 0.5] {
        let rr = reference.bpm / (bpm * m);
        if rr.ln().abs() < r.ln().abs() {
            (k, r) = (m, rr);
        }
    }
    let pct = (r - 1.0) * 100.0;
    if pct > opts.max_up_pct + 1e-9 || -pct > opts.max_down_pct + 1e-9 || (opts.speed_up_only && pct < 0.0) {
        return None;
    }
    let s = 12.0 * r.log2();
    // Pitch heard, relative to the reference's heard pitch (its deck offset and both tunings included).
    let ref_pitch = reference.pitch + reference.tuning_cents / 100.0;
    let d = s + tuning_cents / 100.0 - ref_pitch;
    let n = d.round();
    let cents = (d - n) * 100.0;
    if cents.abs() > opts.max_cents + 1e-9 {
        return None;
    }
    let n = n as i32;
    if n == 0 && !opts.include_native {
        return None;
    }
    let ref_heard = rk.shift(ref_pitch.round() as i32);
    let heard = ck.shift(n + ref_pitch.round() as i32);
    let relation = Relation::of(heard, ref_heard, opts.extended)?;
    let limit = if pct >= 0.0 { opts.max_up_pct } else { opts.max_down_pct }.max(0.1);
    let mut tempo_w = 1.0 - 0.25 * (pct.abs() / limit).min(1.0);
    if opts.prefer_speed_up && pct < 0.0 {
        tempo_w *= 0.8;
    }
    let score = relation.weight() * cents_weight(cents) * tempo_w;
    Some(ShiftMatch {
        ratio: r,
        tempo_pct: pct,
        time_mult: k,
        semitones: s,
        transpose: n,
        cents,
        cents_off: cents.abs(),
        key: ck.name(),
        effective_key: heard.name(),
        ref_key: ref_heard.name(),
        relation,
        score,
    })
}

/// A candidate row for [`top_matches`].
#[derive(Clone, Debug)]
pub struct ShiftRow {
    pub id: i64,
    pub uid: String,
    pub bpm: f64,
    pub key: Camelot,
    pub tuning_cents: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ShiftHit {
    pub id: i64,
    pub uid: String,
    pub bpm: f64,
    #[serde(flatten)]
    pub m: ShiftMatch,
}

/// The best `limit` candidates among `rows` (score, then smaller cents), skipping `exclude`.
pub fn top_matches(rows: &[ShiftRow], reference: &ShiftRef, opts: &ShiftOpts, exclude: Option<&str>, limit: usize) -> Vec<ShiftHit> {
    let Some(rk) = Camelot::parse(&reference.key) else { return vec![] };
    let mut out: Vec<ShiftHit> = rows
        .iter()
        .filter(|r| exclude != Some(r.uid.as_str()))
        .filter_map(|r| {
            shift_match_parsed(reference, rk, r.bpm, r.key, r.tuning_cents, opts)
                .map(|m| ShiftHit { id: r.id, uid: r.uid.clone(), bpm: r.bpm, m })
        })
        .collect();
    out.sort_by(|a, b| {
        b.m.score
            .total_cmp(&a.m.score)
            .then(a.m.cents_off.total_cmp(&b.m.cents_off))
            .then(a.id.cmp(&b.id))
    });
    out.truncate(limit);
    out
}

/// Every present, visible track with a BPM and a key.
pub fn rows(c: &Connection) -> Result<Vec<ShiftRow>> {
    let mut st = c.prepare_cached(
        "SELECT t.id, t.uid, t.bpm, t.key, json_extract(tk.alternatives, '$.tuning_cents')
         FROM tracks t JOIN files f ON f.id = t.file_id
         LEFT JOIN track_keys tk ON tk.track_id = t.id AND tk.source = 'analyzed' AND json_valid(tk.alternatives)
         WHERE t.hidden = 0 AND f.status = 'ok' AND t.bpm > 0 AND t.key IS NOT NULL",
    )?;
    let rows = st
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, f64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<f64>>(4)?,
            ))
        })?
        .filter_map(|r| r.ok())
        .filter_map(|(id, uid, bpm, key, tuning)| {
            // Tuning (cents off A440) from the key analysis; 0 when unknown.
            let tuning_cents = tuning.filter(|c| c.is_finite() && c.abs() <= 50.0).unwrap_or(0.0);
            Camelot::parse(&key).map(|key| ShiftRow { id, uid, bpm, key, tuning_cents })
        })
        .collect();
    Ok(rows)
}

/// `shift.matches` {ref: {bpm, key, pitch?, tuning_cents?} | {uid}, exclude?: uid, limit?: n, opts?: {…}} → [hit].
/// `ref.uid` alone = that track at its own tempo and key ("Find shift matches for this track"); it is then also
/// excluded.
pub fn query(c: &Connection, p: &serde_json::Value) -> Result<serde_json::Value> {
    let rv = p.get("ref").cloned().unwrap_or_default();
    let mut reference: ShiftRef =
        serde_json::from_value(rv.clone()).map_err(|e| crate::Error::Msg(format!("ref: {e}")))?;
    let rows = rows(c)?;
    let ref_uid = rv.get("uid").and_then(|v| v.as_str());
    if let Some(uid) = ref_uid.filter(|_| !(reference.bpm > 0.0) || reference.key.is_empty()) {
        let Some(r) = rows.iter().find(|r| r.uid == uid) else { return Ok(serde_json::json!([])) };
        reference.bpm = r.bpm;
        reference.key = r.key.name();
    }
    // The reference track's own tuning, unless the caller gave one.
    if let (Some(uid), None) = (ref_uid, rv.get("tuning_cents")) {
        if let Some(r) = rows.iter().find(|r| r.uid == uid) {
            reference.tuning_cents = r.tuning_cents;
        }
    }
    let opts: ShiftOpts = match p.get("opts") {
        Some(o) if !o.is_null() => serde_json::from_value(o.clone()).map_err(|e| crate::Error::Msg(format!("opts: {e}")))?,
        _ => ShiftOpts::default(),
    };
    let exclude = p.get("exclude").and_then(|v| v.as_str()).or(ref_uid);
    let limit = p.get("limit").and_then(|v| v.as_u64()).unwrap_or(500) as usize;
    Ok(serde_json::to_value(top_matches(&rows, &reference, &opts, exclude, limit))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(bpm: f64, key: &str) -> ShiftRef {
        ShiftRef { bpm, key: key.into(), pitch: 0.0, tuning_cents: 0.0 }
    }
    fn m(reference: &ShiftRef, bpm: f64, key: &str) -> Option<ShiftMatch> {
        shift_match(reference, bpm, key, 0.0, &ShiftOpts::default())
    }

    #[test]
    fn camelot_shift_wraps() {
        let k = Camelot::parse("8A").unwrap();
        assert_eq!(k.shift(1).name(), "3A"); // A minor → Bb minor
        assert_eq!(k.shift(-1).name(), "1A"); // A minor → Ab minor
        assert_eq!(k.shift(12).name(), "8A");
        assert_eq!(Camelot::parse("12B").unwrap().shift(7).name(), "1B"); // +7 semitones = a fifth = +1
        assert_eq!(Camelot::parse("1A").unwrap().shift(-7).name(), "12A");
        assert_eq!(Camelot::parse("Am").unwrap().name(), "8A");
        assert_eq!(Camelot::parse("1m").unwrap().name(), "8A"); // Open Key
    }

    #[test]
    fn relations_wrap_round_the_wheel() {
        let p = |s| Camelot::parse(s).unwrap();
        assert_eq!(Relation::of(p("1A"), p("12A"), false), Some(Relation::Up));
        assert_eq!(Relation::of(p("12A"), p("1A"), false), Some(Relation::Down));
        assert_eq!(Relation::of(p("5B"), p("5A"), false), Some(Relation::Relative));
        assert_eq!(Relation::of(p("6B"), p("5A"), false), None);
        assert_eq!(Relation::of(p("6B"), p("5A"), true), Some(Relation::Diagonal));
        assert_eq!(Relation::of(p("4A"), p("5B"), true), Some(Relation::Diagonal));
        assert_eq!(Relation::of(p("1B"), p("11B"), true), Some(Relation::Boost));
        assert_eq!(Relation::of(p("3A"), p("8A"), true), None);
    }

    #[test]
    fn one_semitone_up_is_six_percent() {
        // 2^(1/12) = 1.0595: 120 → 127.14 BPM is a semitone up; 3A + 1 semitone = 10A.
        let reference = r(127.14, "10A");
        let hit = m(&reference, 120.0, "3A").expect("match");
        assert_eq!(hit.transpose, 1);
        assert_eq!(hit.effective_key, "10A");
        assert_eq!(hit.relation, Relation::Same);
        assert!(hit.cents_off < 1.0, "{}", hit.cents_off);
        assert!((hit.tempo_pct - 5.95).abs() < 0.01);
        assert_eq!(hit.time_mult, 1.0);
    }

    #[test]
    fn neighbour_and_relative() {
        // 3A +1 semitone = 10A; reference 11A → +… 10A is −1 from 11A (Down).
        let hit = m(&r(127.14, "11A"), 120.0, "3A").unwrap();
        assert_eq!(hit.relation, Relation::Down);
        // reference 10B: relative.
        assert_eq!(m(&r(127.14, "10B"), 120.0, "3A").unwrap().relation, Relation::Relative);
        // 9B: no (different letter, −1).
        assert!(m(&r(127.14, "9B"), 120.0, "3A").is_none());
    }

    #[test]
    fn quarter_tone_off_is_rejected() {
        // +3 % = 51 cents: rounds to 1 semitone with ~−49 c… ≈ borderline; +2.9 % = 49.6 c up → transpose 0 or 1
        // depending on rounding; +2.0 % = 34 c → transpose 0 (native) → excluded by default.
        assert!(m(&r(122.4, "8A"), 120.0, "8A").is_none());
        // ~3.5 % = 59.6 c → rounds to 1, −40 c: inside 50 → borderline match.
        let hit = m(&r(124.2, "3A"), 120.0, "8A").unwrap();
        assert_eq!(hit.transpose, 1);
        assert!(hit.cents_off > 35.0 && hit.cents_off < 45.0);
        let tight = ShiftOpts { max_cents: 30.0, ..Default::default() };
        assert!(shift_match(&r(124.2, "3A"), 120.0, "8A", 0.0, &tight).is_none());
    }

    #[test]
    fn half_and_double_time() {
        // A 63.57 BPM track played at double time under 134.7: ratio 134.7 / 127.14 = 1.0595.
        let hit = m(&r(134.7, "8A"), 63.57, "1A").unwrap();
        assert_eq!(hit.time_mult, 2.0);
        assert_eq!(hit.transpose, 1);
        assert_eq!(hit.effective_key, "8A");
        // A 170 drum & bass track under an 90 BPM deck: half time, 85 → 90 = +5.9 %.
        let hit = m(&r(90.0, "8A"), 170.0, "1A").unwrap();
        assert_eq!(hit.time_mult, 0.5);
        assert_eq!(hit.transpose, 1);
    }

    #[test]
    fn tempo_limits_and_speed_up_only() {
        // −5.6 % (a semitone down) is past the default 4 % slow-down limit.
        assert!(m(&r(120.0, "8A"), 127.14, "3A").is_none());
        let wide = ShiftOpts { max_down_pct: 6.0, ..Default::default() };
        let down = shift_match(&r(120.0, "8A"), 127.14, "3A", 0.0, &wide).unwrap();
        assert_eq!(down.transpose, -1);
        assert_eq!(down.effective_key, "8A");
        assert!(down.tempo_pct < 0.0);
        // Speed-up only refuses it.
        let up_only = ShiftOpts { max_down_pct: 6.0, speed_up_only: true, ..Default::default() };
        assert!(shift_match(&r(120.0, "8A"), 127.14, "3A", 0.0, &up_only).is_none());
        // +9 % is past the 8 % speed-up limit.
        assert!(m(&r(130.8, "8A"), 120.0, "3A").is_none());
        // Speed-ups rank above an equally good slow-down.
        let up = shift_match(&r(127.14, "10A"), 120.0, "3A", 0.0, &wide).unwrap();
        assert!(up.score > down.score);
    }

    #[test]
    fn reference_pitch_and_tuning_count() {
        // The reference deck plays +0.3 semitone (keylock off): still heard as 8A, but 30 c sharp. A candidate
        // sped up exactly one semitone (1A → 8A) is then 30 c flat of it.
        let reference = ShiftRef { bpm: 127.14, key: "8A".into(), pitch: 0.3, tuning_cents: 0.0 };
        let hit = m(&reference, 120.0, "1A").unwrap();
        assert_eq!(hit.ref_key, "8A");
        assert_eq!(hit.effective_key, "8A");
        assert!((hit.cents + 30.0).abs() < 1.0, "{}", hit.cents);
        // A reference a full semitone up is heard a key higher: 8A → 3A; the same candidate now lands on 3A + 0.
        let up = ShiftRef { bpm: 127.14, key: "8A".into(), pitch: 1.0, tuning_cents: 0.0 };
        assert!(m(&up, 120.0, "8A").is_none(), "same key, same shift: an ordinary match");
        // Tuning: a track 40 cents sharp, sped up a semitone, against an A440 reference is 40 c off.
        let hit = shift_match(&r(127.14, "10A"), 120.0, "3A", 40.0, &ShiftOpts::default()).unwrap();
        assert!((hit.cents - 40.0).abs() < 1.0);
        assert!(hit.score < m(&r(127.14, "10A"), 120.0, "3A").unwrap().score);
        // Reference tuning cancels the same candidate tuning.
        let tuned = ShiftRef { bpm: 127.14, key: "10A".into(), pitch: 0.0, tuning_cents: 40.0 };
        let hit = shift_match(&tuned, 120.0, "3A", 40.0, &ShiftOpts::default()).unwrap();
        assert!(hit.cents_off < 1.0);
    }

    #[test]
    fn native_matches_are_optional() {
        let inc = ShiftOpts { include_native: true, ..Default::default() };
        let hit = shift_match(&r(121.0, "8A"), 120.0, "9A", 0.0, &inc).unwrap();
        assert_eq!(hit.transpose, 0);
        assert_eq!(hit.relation, Relation::Up);
        assert!(m(&r(121.0, "8A"), 120.0, "9A").is_none());
    }

    #[test]
    fn two_semitones_up() {
        // +2 semitones = 12.2 %: beyond the default limit; allowed with a wider one.
        let wide = ShiftOpts { max_up_pct: 13.0, ..Default::default() };
        let hit = shift_match(&r(134.7, "10A"), 120.0, "8A", 0.0, &wide).unwrap();
        assert_eq!(hit.transpose, 2);
        assert_eq!(hit.effective_key, "10A");
    }

    #[test]
    fn top_matches_sorted_and_excluding() {
        let reference = r(127.14, "10A");
        let rows = vec![
            ShiftRow { id: 1, uid: "a".into(), bpm: 120.0, key: Camelot::parse("3A").unwrap(), tuning_cents: 0.0 },
            ShiftRow { id: 2, uid: "b".into(), bpm: 120.0, key: Camelot::parse("3B").unwrap(), tuning_cents: 0.0 },
            ShiftRow { id: 3, uid: "c".into(), bpm: 122.8, key: Camelot::parse("3A").unwrap(), tuning_cents: 0.0 },
            ShiftRow { id: 4, uid: "self".into(), bpm: 120.0, key: Camelot::parse("3A").unwrap(), tuning_cents: 0.0 },
        ];
        let hits = top_matches(&rows, &reference, &ShiftOpts::default(), Some("self"), 10);
        let ids: Vec<i64> = hits.iter().map(|h| h.id).collect();
        assert_eq!(ids, vec![1, 2, 3]); // same key, then relative, then c (40 c off: borderline)
        assert!(hits[0].m.score > hits[1].m.score);
        assert_eq!(top_matches(&rows, &reference, &ShiftOpts::default(), None, 1).len(), 1);
    }

    #[test]
    fn speed_4k() {
        let keys: Vec<Camelot> = (0..24).map(|i| Camelot { n: (i % 12) as u8 + 1, major: i >= 12 }).collect();
        let rows: Vec<ShiftRow> = (0..4000)
            .map(|i| ShiftRow {
                id: i,
                uid: format!("u{i}"),
                bpm: 90.0 + (i as f64 * 0.37) % 60.0,
                key: keys[(i as usize * 7) % 24],
                tuning_cents: 0.0,
            })
            .collect();
        let t = std::time::Instant::now();
        let mut n = 0;
        for _ in 0..10 {
            n += top_matches(&rows, &r(128.0, "8A"), &ShiftOpts::default(), None, 500).len();
        }
        let per = t.elapsed().as_secs_f64() * 100.0;
        eprintln!("shift matches over 4000 rows: {per:.2} ms per query, {} hits", n / 10);
        assert!(per < 20.0, "{per} ms");
    }
}
