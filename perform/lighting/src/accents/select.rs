//! [accents] Selection: which accents get light, and with which treatment.
//!
//! 1. **Signature groups.** Recurring sounds (≥ 4 hits) are ranked by how often they return, how
//!    strong and certain they are, and how off the beat they sit (the beat-locked motif already
//!    shows what is on the beat). The top one (two at Boldness ≥ 0.6) becomes a "stab light":
//!    one treatment, the same fixtures and colour, on every return, capped per bar by the
//!    section's energy and Boldness.
//! 2. **One-offs.** Everything else competes for a small budget (1 + 3 × Boldness a minute, and
//!    1 + one per 8 bars a section): strength × confidence, more at a section edge.
//! 3. **Silence gaps** always black out (they cost nothing and are never wrong), up to 8 a track.
//! 4. **Collisions.** Nothing lands on a moment the show already marks (drop hits, build
//!    strobes, holds, freezes); those accents are set aside first and use no budget.
//! 5. **Flash rate.** Flash onsets anywhere on the rig keep ≥ 125 ms apart (8 Hz, the cap the
//!    generator's strobes already keep); photosensitive-safe keeps ≥ 400 ms (2.5 a second).

use super::data::{Accent, AccentSet, Band, Kind};
use super::{MIN_FLASH_GAP_MS, SAFE_FLASH_GAP_MS};
use crate::analysis::Analysis;
use crate::generate::GenParams;

pub const MIN_GROUP: usize = 4;
pub const MIN_CONFIDENCE: f32 = 0.4;
pub const MIN_STRENGTH: f32 = 0.35;
/// Kinds the analysis layer calls weak (judged precision 0.33–0.57 or unmeasured, ACCENTS.md):
/// only a confident one gets a light.
pub const WEAK_KIND_CONFIDENCE: f32 = 0.7;

/// Snare-roll ends, riser peaks, reverse swells, stutters and vocal chops (crashes arrive already
/// discounted by the adapter).
pub fn weak_kind(k: Kind) -> bool {
    matches!(k, Kind::RollEnd | Kind::RiserPeak | Kind::Swell | Kind::Glitch | Kind::Vocal)
}

/// 0..1: how much a sung or solo lead carries section `si`. Without stems the analysis layer
/// hears sung syllables as mid-band stabs.
fn vocal_presence(a: &Analysis, si: usize) -> f32 {
    a.traits.get(si).map(|t| if t.lead_alone { 1.0 } else { t.lead_score }).unwrap_or(0.0).clamp(0.0, 1.0)
}
pub const MAX_SILENCES: usize = 8;

/// What the light does (`gen.rs` turns each into cues).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Treatment {
    /// A ping on one mirror pair of the primary group.
    PairPing,
    /// A dash across the bars (a band of segments on pixel bars, the whole bar otherwise).
    BarDash,
    /// White face-light pop on the centre of the primary group.
    FacePop,
    /// Outer pairs + bars in the contrast colour, a beat of decay.
    OrchHit,
    /// The whole primary group snaps once.
    RollSnap,
    /// The bars fill upwards into the peak.
    Swell,
    /// The whole rig lifts into the peak over its last beat.
    RiserBloom,
    /// Full-rig hit, then black.
    ImpactHit,
    /// Bars drain downwards, wedges duck.
    SubFall,
    /// True blackout on the gap.
    Blackout,
    /// The rig runs down to black.
    TapeFade,
    /// The look underneath gated.
    Stutter,
    /// The bars go out while the bass is out; the wedges keep playing.
    BarsOut,
}

impl Treatment {
    pub fn id(self) -> &'static str {
        match self {
            Treatment::PairPing => "pair_ping",
            Treatment::BarDash => "bar_dash",
            Treatment::FacePop => "face_pop",
            Treatment::OrchHit => "orch_hit",
            Treatment::RollSnap => "roll_snap",
            Treatment::Swell => "swell",
            Treatment::RiserBloom => "riser_bloom",
            Treatment::ImpactHit => "impact_hit",
            Treatment::SubFall => "sub_fall",
            Treatment::Blackout => "blackout",
            Treatment::TapeFade => "tape_fade",
            Treatment::Stutter => "stutter",
            Treatment::BarsOut => "bars_out",
        }
    }

    /// (EN, JA) for the why lines; `{c}` = the colour's name.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Treatment::PairPing => ("wedge-pair pings in {c}", "ウェッジ一対の{c}のピン"),
            Treatment::BarDash => ("pixel-bar dashes in {c}", "ピクセルバーの{c}のダッシュ"),
            Treatment::FacePop => ("white face-light pop", "白のフェイスライト・ポップ"),
            Treatment::OrchHit => ("outer wedges and bars hit in {c}", "外側ウェッジとバーの{c}ヒット"),
            Treatment::RollSnap => ("the wedge row snaps in {c}", "ウェッジ列の{c}スナップ"),
            Treatment::Swell => ("the bars fill upwards into it", "バーが下から満ちていく"),
            Treatment::RiserBloom => ("the rig lifts into it", "リグ全体が持ち上がる"),
            Treatment::ImpactHit => ("full-rig hit, then black", "全灯ヒットのあと暗転"),
            Treatment::SubFall => ("the bars drain downwards", "バーが上から抜けていく"),
            Treatment::Blackout => ("true blackout on the gap", "ギャップで完全暗転"),
            Treatment::TapeFade => ("the rig runs down to black", "リグが暗転へ落ちていく"),
            Treatment::Stutter => ("the look stutters", "ルックが刻まれる"),
            Treatment::BarsOut => ("the bars go out with the bass", "ベースと共にバーが消える"),
        }
    }

    /// An instant-attack flash (counts for the flash-rate limit).
    pub fn is_flash(self) -> bool {
        matches!(self, Treatment::PairPing | Treatment::BarDash | Treatment::FacePop | Treatment::OrchHit | Treatment::RollSnap | Treatment::ImpactHit)
    }

    /// The treatment a one-off of this kind gets.
    pub fn for_kind(k: Kind) -> Treatment {
        match k {
            Kind::Stab | Kind::Signature | Kind::Other => Treatment::PairPing,
            Kind::Vocal => Treatment::FacePop,
            Kind::OrchHit => Treatment::OrchHit,
            Kind::RollEnd => Treatment::RollSnap,
            Kind::Swell => Treatment::Swell,
            Kind::RiserPeak => Treatment::RiserBloom,
            Kind::Impact => Treatment::ImpactHit,
            Kind::SubDrop => Treatment::SubFall,
            Kind::Silence => Treatment::Blackout,
            Kind::TapeStop => Treatment::TapeFade,
            Kind::Glitch => Treatment::Stutter,
            Kind::BassOut => Treatment::BarsOut,
        }
    }
}

/// Kinds that can be a track's recurring "stab light" (structural kinds are one-offs even when
/// the analysis groups them).
fn can_be_signature(k: Kind) -> bool {
    matches!(k, Kind::Stab | Kind::Signature | Kind::Vocal | Kind::OrchHit | Kind::Other)
}

fn kind_weight(k: Kind) -> f32 {
    match k {
        Kind::Impact | Kind::TapeStop => 1.1,
        Kind::Vocal | Kind::OrchHit | Kind::RollEnd => 1.0,
        Kind::RiserPeak | Kind::Swell | Kind::SubDrop => 0.9,
        Kind::Glitch | Kind::BassOut => 0.8,
        Kind::Stab | Kind::Signature => 0.7,
        Kind::Silence => 1.0,
        Kind::Other => 0.5,
    }
}

/// A picked recurring group and its fixed treatment.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupPick {
    pub id: i32,
    pub kind: Kind,
    pub label: String,
    pub count: usize,
    pub treated: usize,
    pub score: f32,
    pub offbeat_share: f32,
    pub treatment: Treatment,
    /// 0 = the track's first signature, 1 = its second.
    pub rank: usize,
    /// The group's pitch classes, low → high (the light follows the contour when there are several).
    pub pitches: Vec<u8>,
    pub first_ms: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Treated {
    /// Index into `AccentSet::accents`.
    pub idx: usize,
    /// The accent's moment, track ms.
    pub ms: f64,
    /// Analysis section index.
    pub si: usize,
    pub treatment: Treatment,
    /// Index into `Plan::groups` when it is a signature hit.
    pub group: Option<usize>,
    pub prio: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    /// Too weak or too uncertain.
    Weak,
    /// Outside the music, or in a silent section.
    Outside,
    /// A recurring sound that isn't one of the track's signature lights.
    NotSignature,
    /// Over the per-bar cap for its section.
    Density,
    /// Over the track's / section's one-off budget.
    Budget,
    /// The show already marks this moment (drop hit, strobe, hold).
    Marked,
    /// Too close to another flash (flash-rate limit).
    FlashRate,
    /// Not in photosensitive-safe mode.
    Safe,
}

impl Skip {
    pub fn id(self) -> &'static str {
        match self {
            Skip::Weak => "weak",
            Skip::Outside => "outside",
            Skip::NotSignature => "not_signature",
            Skip::Density => "density",
            Skip::Budget => "budget",
            Skip::Marked => "marked",
            Skip::FlashRate => "flash_rate",
            Skip::Safe => "safe",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub groups: Vec<GroupPick>,
    /// Sorted by time.
    pub treated: Vec<Treated>,
    /// One per accent in the set (None = treated).
    pub skipped: Vec<Option<Skip>>,
    /// Minimum gap kept between flash onsets, ms.
    pub flash_gap_ms: f64,
}

/// Signature pings allowed per bar in a section of this energy.
pub fn per_bar_cap(boldness: f32, energy: f32) -> usize {
    ((1.0 + 1.5 * boldness.clamp(0.0, 1.0)) * (0.4 + 0.6 * energy.clamp(0.0, 1.0))).round().clamp(1.0, 2.0) as usize
}

/// One-offs allowed over the track.
pub fn oneoff_budget(boldness: f32, minutes: f64) -> usize {
    (((1.0 + 3.0 * boldness.clamp(0.0, 1.0) as f64) * minutes).round() as usize).clamp(2, 10)
}

fn section_at(a: &Analysis, s: f64) -> Option<usize> {
    if a.sections.is_empty() {
        return None;
    }
    let i = a.sections.partition_point(|x| x.end <= s);
    Some(i.min(a.sections.len() - 1))
}

fn silent(a: &Analysis, si: usize) -> bool {
    a.sections[si].energy < 0.06
}

/// `marked`: track-ms spans the show already punctuates (sorted or not).
pub fn select(a: &Analysis, p: &GenParams, set: &AccentSet, marked: &[(f64, f64)]) -> Plan {
    let n = set.accents.len();
    let b = p.ideas.boldness.clamp(0.0, 1.0);
    let safe = p.accents.safe;
    let gap = if safe { SAFE_FLASH_GAP_MS } else { MIN_FLASH_GAP_MS };
    let mut plan = Plan { skipped: vec![None; n], flash_gap_ms: gap, ..Default::default() };
    if n == 0 || a.sections.is_empty() {
        return plan;
    }
    let dur_ms = if a.duration_ms > 0.0 { a.duration_ms } else { a.duration * 1000.0 };
    let period_ms = a.beat_period() * 1000.0;
    let bar_ms = (period_ms * 4.0).max(1.0);
    let bar0_ms = a.beat_offset_ms;
    // 1. who is eligible at all
    let mut si_of = vec![0usize; n];
    let mut ok = vec![false; n];
    for (i, ac) in set.accents.iter().enumerate() {
        let ms = ac.moment_ms();
        let Some(si) = section_at(a, ms / 1000.0) else { continue };
        si_of[i] = si;
        let member = ac.group >= 0;
        let min_c = if weak_kind(ac.kind) {
            WEAK_KIND_CONFIDENCE
        } else if member {
            MIN_CONFIDENCE * 0.8
        } else {
            MIN_CONFIDENCE
        };
        if ac.confidence < min_c || ac.strength < MIN_STRENGTH {
            plan.skipped[i] = Some(Skip::Weak);
        } else if ms > dur_ms + 1.0 || (ac.kind != Kind::Silence && silent(a, si)) {
            plan.skipped[i] = Some(Skip::Outside);
        } else if !matches!(ac.kind, Kind::Silence | Kind::TapeStop) && marked.iter().any(|(s, e)| ms >= *s - 1.0 && ms < *e) {
            // the show already marks this moment (drop hit, strobe, hold, build): no second gesture,
            // and it takes nothing from the budgets
            plan.skipped[i] = Some(Skip::Marked);
        } else {
            ok[i] = true;
        }
    }
    // 2. the signature groups
    let mut ranked: Vec<GroupPick> = vec![];
    for g in set.groups.iter().filter(|g| can_be_signature(g.kind)) {
        let m: Vec<&Accent> = set.accents.iter().enumerate().filter(|(i, x)| x.group == g.id && ok[*i]).map(|(_, x)| x).collect();
        if m.len() < MIN_GROUP {
            continue;
        }
        let k = m.len() as f32;
        let strength = m.iter().map(|x| x.strength).sum::<f32>() / k;
        let conf = m.iter().map(|x| x.confidence).sum::<f32>() / k;
        let off = m.iter().filter(|x| x.offbeat).count() as f32 / k;
        // the analysis layer ranks groups by summed confidence ("A" = the clearest): a mild prior
        let prior = 0.92f32.powi(g.id.clamp(0, 8));
        let score = (k.min(48.0) / 48.0).sqrt() * strength * conf * (0.6 + 0.4 * off) * (kind_weight(g.kind) / 0.7).min(1.3) * prior;
        let mut pitches: Vec<u8> = m.iter().filter_map(|x| x.pitch_class).collect();
        pitches.sort_unstable();
        pitches.dedup();
        // high, thin sounds read on the bars; body sounds on the wedges
        let high = m.iter().filter(|x| matches!(x.band, Band::High | Band::Full)).count() * 2 >= m.len();
        let treatment = match g.kind {
            Kind::Vocal => Treatment::FacePop,
            _ if high && p.spatial.pixel_fx != "off" => Treatment::BarDash,
            _ => Treatment::PairPing,
        };
        ranked.push(GroupPick { id: g.id, kind: g.kind, label: g.label.clone(), count: g.count, treated: 0, score, offbeat_share: off, treatment, rank: 0, pitches, first_ms: m[0].moment_ms() });
    }
    ranked.sort_by(|x, y| y.score.total_cmp(&x.score).then(x.id.cmp(&y.id)));
    ranked.retain(|g| g.score >= 0.12);
    ranked.truncate(if b >= 0.6 { 2 } else { 1 });
    // two signatures never share a place: the second takes the other part of the rig
    if ranked.len() == 2 && ranked[1].treatment == ranked[0].treatment {
        ranked[1].treatment = match ranked[0].treatment {
            Treatment::PairPing => Treatment::BarDash,
            _ => Treatment::PairPing,
        };
    }
    for (r, g) in ranked.iter_mut().enumerate() {
        g.rank = r;
    }
    plan.groups = ranked;

    // 3. candidates
    let mut cands: Vec<Treated> = vec![];
    // signature hits, capped per bar (strongest first, off-beat first on a tie, then earliest)
    for (gi, g) in plan.groups.iter().enumerate() {
        let mut m: Vec<usize> = (0..n).filter(|&i| ok[i] && set.accents[i].group == g.id).collect();
        m.sort_by(|&x, &y| {
            let (ax, ay) = (&set.accents[x], &set.accents[y]);
            ay.strength.total_cmp(&ax.strength).then(ay.offbeat.cmp(&ax.offbeat)).then(x.cmp(&y))
        });
        let mut per_bar: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
        for i in m {
            let ac = &set.accents[i];
            let ms = ac.moment_ms();
            let cap = per_bar_cap(b, a.sections[si_of[i]].energy);
            let bar = ((ms - bar0_ms) / bar_ms).floor() as i64;
            let c = per_bar.entry(bar).or_insert(0);
            if *c >= cap {
                plan.skipped[i] = Some(Skip::Density);
                continue;
            }
            *c += 1;
            cands.push(Treated { idx: i, ms, si: si_of[i], treatment: g.treatment, group: Some(gi), prio: 1.0 + ac.strength * ac.confidence });
        }
    }
    // one-offs
    let picked_ids: Vec<i32> = plan.groups.iter().map(|g| g.id).collect();
    let mut singles: Vec<(usize, f32)> = vec![];
    let mut silences = 0usize;
    for i in 0..n {
        if !ok[i] {
            continue;
        }
        let ac = &set.accents[i];
        if picked_ids.contains(&ac.group) {
            continue;
        }
        if ac.kind == Kind::Silence {
            if ac.confidence >= 0.5 && ac.dur_ms >= 60.0 && ac.dur_ms <= 2.0 * bar_ms && silences < MAX_SILENCES {
                silences += 1;
                cands.push(Treated { idx: i, ms: ac.t_ms, si: si_of[i], treatment: Treatment::Blackout, group: None, prio: 10.0 });
            } else {
                plan.skipped[i] = Some(if silences >= MAX_SILENCES { Skip::Budget } else { Skip::Weak });
            }
            continue;
        }
        // a recurring sound that didn't become a signature stays quiet (a random few of its
        // hits lit would read as noise)
        if ac.group >= 0 && can_be_signature(ac.kind) && set.groups.iter().any(|g| g.id == ac.group && g.count >= MIN_GROUP) {
            plan.skipped[i] = Some(Skip::NotSignature);
            continue;
        }
        if safe && ac.kind == Kind::Glitch {
            plan.skipped[i] = Some(Skip::Safe);
            continue;
        }
        let sec = &a.sections[si_of[i]];
        let s = ac.moment_ms() / 1000.0;
        let edge = (s - sec.start).abs().min((sec.end - s).abs()) <= bar_ms / 1000.0;
        // an ungrouped mid-band stab over a strong vocal is probably a sung syllable
        let sung = if ac.kind == Kind::Stab && ac.group < 0 && ac.band == Band::Mid { 1.0 - 0.6 * vocal_presence(a, si_of[i]) } else { 1.0 };
        let score = ac.strength * ac.confidence * kind_weight(ac.kind) * if edge { 1.5 } else { 1.0 } * sung;
        if score < 0.3 {
            plan.skipped[i] = Some(Skip::Weak);
            continue;
        }
        singles.push((i, score));
    }
    singles.sort_by(|x, y| y.1.total_cmp(&x.1).then(x.0.cmp(&y.0)));
    let budget = oneoff_budget(b, dur_ms / 60000.0);
    let mut per_sec = vec![0usize; a.sections.len()];
    let mut used = 0usize;
    let mut taken: Vec<f64> = vec![];
    for (i, score) in singles {
        let ac = &set.accents[i];
        let si = si_of[i];
        let ms = ac.moment_ms();
        let sec_cap = 1 + a.sections[si].bars / 8;
        // one-offs keep at least one bar apart, so each one reads
        if used >= budget || per_sec[si] >= sec_cap || taken.iter().any(|t| (t - ms).abs() < 4.0 * period_ms) {
            plan.skipped[i] = Some(Skip::Budget);
            continue;
        }
        used += 1;
        per_sec[si] += 1;
        taken.push(ms);
        cands.push(Treated { idx: i, ms, si, treatment: Treatment::for_kind(ac.kind), group: None, prio: 2.0 + score });
    }

    // 5. the flash-rate limit: highest priority first, a flash needs `gap` clear on both sides
    cands.sort_by(|x, y| y.prio.total_cmp(&x.prio).then(x.ms.total_cmp(&y.ms)).then(x.idx.cmp(&y.idx)));
    let mut flashes: Vec<f64> = vec![];
    let mut out: Vec<Treated> = vec![];
    for c in cands {
        if c.treatment.is_flash() {
            let k = flashes.partition_point(|t| *t < c.ms);
            let near = (k > 0 && c.ms - flashes[k - 1] < gap) || (k < flashes.len() && flashes[k] - c.ms < gap);
            if near {
                plan.skipped[c.idx] = Some(Skip::FlashRate);
                continue;
            }
            flashes.insert(k, c.ms);
        }
        out.push(c);
    }
    out.sort_by(|x, y| x.ms.total_cmp(&y.ms).then(x.idx.cmp(&y.idx)));
    for t in &out {
        if let Some(gi) = t.group {
            plan.groups[gi].treated += 1;
        }
    }
    // a signature that lost almost all its hits isn't one
    let keep: Vec<bool> = plan.groups.iter().map(|g| g.treated >= MIN_GROUP.min(3)).collect();
    if keep.iter().any(|k| !k) {
        for t in &out {
            if let Some(gi) = t.group {
                if !keep[gi] {
                    plan.skipped[t.idx] = Some(Skip::NotSignature);
                }
            }
        }
        out.retain(|t| t.group.is_none_or(|gi| keep[gi]));
        let mut remap = vec![None; plan.groups.len()];
        let mut groups = vec![];
        for (gi, g) in plan.groups.iter().enumerate() {
            if keep[gi] {
                remap[gi] = Some(groups.len());
                let mut g = g.clone();
                g.rank = groups.len();
                groups.push(g);
            }
        }
        for t in &mut out {
            t.group = t.group.and_then(|gi| remap[gi]);
        }
        plan.groups = groups;
    }
    for g in &mut plan.groups {
        g.first_ms = f64::MAX;
    }
    for t in &out {
        if let Some(gi) = t.group {
            let g = &mut plan.groups[gi];
            g.first_ms = g.first_ms.min(t.ms);
        }
    }
    plan.treated = out;
    plan
}
