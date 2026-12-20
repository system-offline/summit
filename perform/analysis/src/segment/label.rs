//! dsp4 labels: which form a track has, what each section does, and the label-free self-check.

use super::{mean, Engine, Form, Function, SectionInfo};
use crate::sections::{percentile, Segment};

pub(crate) struct Labelled {
    pub sections: Vec<Segment>,
    pub info: Vec<SectionInfo>,
    pub form: Form,
    pub form_score: f32,
    pub form_why: String,
    pub plausibility: f32,
    pub plausibility_why: String,
    pub vocal_coverage: f32,
    pub form_features: [f32; 8],
}

#[derive(Clone, Debug)]
struct Seg {
    a: usize,
    b: usize,
    e: f32,
    l: f32,
    h: f32,
    v: f32,
    /// Fullness of the arrangement, dB against the track's usual bar (`Engine::full`).
    full: f32,
    /// Late third minus early third: level, highs, onset density.
    rise: f32,
    hrise: f32,
    frise: f32,
    group: usize,
    pull: bool,
}

impl Seg {
    fn len(&self) -> usize {
        self.b - self.a
    }
}

/// Harmony and timbre similarity of two bar ranges over at most 16 bars, at the alignment that fits best:
/// start on start or end on end, give or take two bars (a chorus that comes back with a
/// bar of pick-up in front, or cut a bar short by a stop, is still that chorus). A shifted alignment has to
/// earn its shift (0.04 per bar). None when either is under 3 bars.
fn span_sim(eng: &Engine, x: (usize, usize), y: (usize, usize)) -> Option<(f32, f32)> {
    let (lx, ly) = (x.1 - x.0, y.1 - y.0);
    if lx.min(ly) < 3 || x.0 == y.0 {
        return None;
    }
    // (s = the shorter, l = the longer)
    let (s, l) = if lx <= ly { (x, y) } else { (y, x) };
    let (ls, ll) = (s.1 - s.0, l.1 - l.0);
    let m = ls.min(16);
    let over = if ls >= 8 { 2i64 } else if ls >= 6 { 1 } else { 0 };
    let mut best: Option<(f32, (f32, f32))> = None;
    // the first `m` bars of the shorter against the longer from offset `o` (bars outside either are dropped)
    for tail in [false, true] {
        let s0 = if tail { s.1 - m } else { s.0 } as i64;
        for o in -over..=(ll as i64 - m as i64 + over) {
            // start on start or end on end, give or take `over` bars
            if o > over && o < ll as i64 - m as i64 - over {
                continue;
            }
            let (mut c, mut t, mut k) = (0f32, 0f32, 0usize);
            for q in 0..m as i64 {
                let (i, j) = (s0 + q, l.0 as i64 + o + q);
                if j < l.0 as i64 || j >= l.1 as i64 || i == j {
                    continue;
                }
                c += eng.s_c(i as usize, j as usize);
                t += eng.s_t(i as usize, j as usize);
                k += 1;
            }
            if k < m.saturating_sub(over as usize).max(3) {
                continue;
            }
            let (c, t) = (c / k as f32, t / k as f32);
            // the plain alignments (start on start, end on end) cost nothing
            let plain = o == 0 || o == ll as i64 - m as i64;
            let shift = if plain { 0 } else { o.min(ll as i64 - m as i64 - o).unsigned_abs().clamp(1, 4) as usize };
            let score = c + t - 0.04 * shift as f32;
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, (c, t)));
            }
        }
        if ls <= 16 {
            break;
        }
    }
    best.map(|b| b.1)
}

/// Two sections repeat each other when their harmony matches bar for bar (`c`, noise is ≈ 0.2–0.4)
/// and their sound isn't far apart (`t`; a verse comes back with other fills, a chorus nearly identical).
const GROUP_C: f32 = 0.45;
const GROUP_SCORE: f32 = 0.40;

fn alike(c: f32, t: f32) -> Option<f32> {
    let score = c + 0.35 * t;
    (c >= GROUP_C && score >= GROUP_SCORE).then_some(score)
}

/// Repetition groups in song form: clusters of sections that repeat each other, joined best pair first
/// (average link), so a chorus finds the other choruses before a verse over the same chords can claim it.
fn group(eng: &Engine, segs: &mut [Seg]) {
    let n = segs.len();
    let mut sim: Vec<Option<(f32, f32)>> = vec![None; n * n];
    for i in 0..n {
        for j in (i + 1)..n {
            let s = span_sim(eng, (segs[i].a, segs[i].b), (segs[j].a, segs[j].b));
            sim[i * n + j] = s;
            sim[j * n + i] = s;
        }
    }
    let mut clusters: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
    loop {
        let mut best: Option<(usize, usize, f32)> = None;
        for x in 0..clusters.len() {
            for y in (x + 1)..clusters.len() {
                let (mut c, mut t, mut k) = (0f32, 0f32, 0usize);
                for &i in &clusters[x] {
                    for &j in &clusters[y] {
                        if let Some(s) = sim[i * n + j] {
                            c += s.0;
                            t += s.1;
                            k += 1;
                        }
                    }
                }
                // (every member has to be comparable with some member of the other cluster)
                if k == 0 || k * 2 < clusters[x].len() * clusters[y].len() {
                    continue;
                }
                if let Some(sc) = alike(c / k as f32, t / k as f32) {
                    if best.is_none_or(|b| sc > b.2) {
                        best = Some((x, y, sc));
                    }
                }
            }
        }
        let Some((x, y, _)) = best else { break };
        let moved = clusters.remove(y);
        clusters[x].extend(moved);
    }
    // numbered in order of first appearance
    clusters.iter_mut().for_each(|c| c.sort_unstable());
    clusters.sort_by_key(|c| c[0]);
    for (g, c) in clusters.iter().enumerate() {
        for &i in c {
            segs[i].group = g;
        }
    }
}

/// Repetition groups in club form: each section joins the earlier group it is most like.
fn group_greedy(eng: &Engine, segs: &mut [Seg]) {
    let mut members: Vec<Vec<usize>> = vec![];
    for i in 0..segs.len() {
        let mut best: Option<(usize, f32)> = None;
        for (g, ms) in members.iter().enumerate() {
            let sims: Vec<(f32, f32)> = ms.iter().filter_map(|&j| span_sim(eng, (segs[j].a, segs[j].b), (segs[i].a, segs[i].b))).collect();
            if sims.is_empty() {
                continue;
            }
            let c = sims.iter().map(|s| s.0).sum::<f32>() / sims.len() as f32;
            let t = sims.iter().map(|s| s.1).sum::<f32>() / sims.len() as f32;
            if let Some(sc) = alike(c, t) {
                if best.is_none_or(|b| sc > b.1) {
                    best = Some((g, sc));
                }
            }
        }
        match best {
            Some((g, _)) => {
                members[g].push(i);
                segs[i].group = g;
            }
            None => {
                segs[i].group = members.len();
                members.push(vec![i]);
            }
        }
    }
}

/// What the form decision looks at (also the lab's `form_features`).
pub(crate) fn form_features(eng: &Engine) -> [f32; 8] {
    let n = eng.n;
    let full: Vec<usize> = (0..n).filter(|&j| eng.e[j] >= 0.5).collect();
    let k: Vec<f32> = full.iter().map(|&j| eng.kick4[j]).collect();
    let kick = if k.is_empty() { 0.0 } else { percentile(&k, 0.5) };
    let first = (0..n).find(|&j| eng.l[j] >= 0.6).unwrap_or(0);
    let last = (0..n).rfind(|&j| eng.l[j] >= 0.6).unwrap_or(n.saturating_sub(1));
    let breaks = if last > first { (first..last).filter(|&j| eng.l[j] < 0.3).count() as f32 / (last - first) as f32 } else { 0.0 };
    let cover = if n > 0 { eng.voc.iter().filter(|&&v| v > 0.5).count() as f32 / n as f32 } else { 0.0 };
    let minutes = (eng.duration / 60.0) as f32;
    // bars before the bass first comes in / after it last leaves: a DJ-friendly intro and outro
    let edges = (first.min(32) + (n.saturating_sub(1) - last).min(32)) as f32 / 32.0;
    // the loudest bars without a voice: an instrumental drop
    let top: Vec<usize> = (0..n).filter(|&j| eng.e[j] >= 0.8 && eng.l[j] >= 0.6).collect();
    let instr = if top.is_empty() { 0.0 } else { top.iter().filter(|&&j| eng.voc[j] < 0.4).count() as f32 / top.len() as f32 };
    let dip = if last > first { 1.0 - percentile(&eng.e[first..last], 0.1) } else { 0.0 };
    let bpm = if eng.beats.len() > 1 { (60.0 * (eng.beats.len() - 1) as f64 / (eng.beats[eng.beats.len() - 1] - eng.beats[0]).max(1e-3)) as f32 } else { 0.0 };
    [kick, breaks, cover, minutes, edges, instr, dip, bpm]
}

/// Club form (> 0) or song form (< 0), and why.
fn form(eng: &Engine) -> (Form, f32, String, f32) {
    let [kick, breaks, cover, minutes, edges, instr, dip, bpm] = form_features(eng);
    // A logistic fit on the genre tags of 423 library tracks (club genres vs song genres; no
    // section labels involved): 5-fold 89 % of club-genre and 83 % of song-genre tracks. The
    // loudest bars without a voice (an instrumental drop) and bass drop-outs say club; a voice
    // through most of the track says song.
    let dance_tempo = if (118.0..=152.0).contains(&bpm) { 1.0 } else { 0.0 };
    let score = -3.4 + 2.2 * kick + 6.6 * breaks.min(0.3) - 1.9 * cover + 0.14 * minutes.min(8.0) + 0.4 * edges + 3.1 * instr + 2.5 * dip + 0.85 * dance_tempo;
    let why = format!(
        "loudest bars without a voice {:.0}%, bass out for {:.0}% of the body, level dips to {:.0}%, kick on every beat {:.0}%, voice on {:.0}% of the bars, {:.1} min, {:.0} bars of bass-less intro/outro, {:.0} BPM → {}{:.2}",
        instr * 100.0,
        breaks * 100.0,
        (1.0 - dip) * 100.0,
        kick * 100.0,
        cover * 100.0,
        minutes,
        edges * 32.0,
        bpm,
        if score > 0.0 { "club form +" } else { "song form " },
        score
    );
    (if score > 0.0 { Form::Club } else { Form::Song }, score, why, cover)
}

/// Song form: a sung passage is "as full as the chorus" from this far over the track's sparser sung passages…
const FULL_CONTRAST_DB: f32 = 1.2;
/// … when it is within this of the chorus…
const FULL_NEAR_DB: f32 = 0.5;
/// … and at least this share of the way up from the sparse passages to it.
const FULL_SHARE: f32 = 0.6;

/// The chorus among the vocal sections `vi`: (is chorus, why, the choruses' energy, the vocal median energy).
/// `song`: song form, where the passages as full as the chorus are lit like it (see `Engine::full`).
fn find_chorus(eng: &Engine, segs: &[Seg], vi: &[usize], fallback: bool, song: bool) -> (Vec<bool>, Vec<String>, f32, f32) {
    let n = segs.len();
    let mut why = vec![String::new(); n];
    let first_v = vi[0];
    let ve: Vec<f32> = vi.iter().map(|&i| segs[i].e).collect();
    let vh = mean(&vi.iter().map(|&i| segs[i].h).collect::<Vec<_>>());
    let med_e = percentile(&ve, 0.5);
    let (max_e, min_e) = (ve.iter().cloned().fold(0f32, f32::max), ve.iter().cloned().fold(1f32, f32::min));
    let total_bars = eng.n.max(1) as f32;
    // fullness of the sung bars: the usual one, and the sparse end (the verses)
    let mut vfull: Vec<f32> = vi.iter().filter(|&&i| segs[i].len() >= 4).flat_map(|&i| eng.full[segs[i].a..segs[i].b].iter().cloned()).collect();
    if vfull.is_empty() {
        vfull.push(0.0);
    }
    let (med_f, low_f) = (percentile(&vfull, 0.5), percentile(&vfull, 0.25));
    // the chorus: the repeated vocal group that is louder, brighter, fuller, comes back late and isn't how the singing starts
    let ngroups = segs.iter().map(|s| s.group).max().unwrap_or(0) + 1;
    let mut best: Option<(usize, f32, String)> = None;
    for g in 0..ngroups {
        let ms: Vec<usize> = vi.iter().cloned().filter(|&i| segs[i].group == g && segs[i].len() >= 4).collect();
        // (times it comes back: two pieces side by side are one passage)
        let times = ms.iter().enumerate().filter(|&(x, &i)| x == 0 || segs[ms[x - 1]].b != segs[i].a).count();
        if ms.len() < 2 || (song && times < 2) {
            continue;
        }
        // (song form: judged at its full level — the chorus first sung over a sparse backing is the same passage,
        // not what the chorus sounds like)
        let top = ms.iter().map(|&i| segs[i].full).fold(f32::MIN, f32::max);
        let lv: Vec<usize> = if song { ms.iter().cloned().filter(|&i| segs[i].full >= top - 3.0).collect() } else { ms.clone() };
        let ge = mean(&lv.iter().map(|&i| segs[i].e).collect::<Vec<_>>());
        let gh = mean(&lv.iter().map(|&i| segs[i].h).collect::<Vec<_>>());
        let gf = mean(&lv.iter().map(|&i| segs[i].full).collect::<Vec<_>>());
        let late = segs[*ms.last().unwrap()].a as f32 / total_bars > 0.55;
        let opens = lv[0] == first_v;
        // a chorus comes back sounding the same (the full arrangement, the same backing parts)
        let mut ts: Vec<f32> = vec![];
        for (x, &i) in ms.iter().enumerate() {
            for &j in &ms[x + 1..] {
                if let Some((_, t)) = span_sim(eng, (segs[i].a, segs[i].b), (segs[j].a, segs[j].b)) {
                    ts.push(t);
                }
            }
        }
        let same_sound = mean(&ts).clamp(-0.5, 1.0);
        let fuller = if song { ((gf - med_f) / 1.5).clamp(-1.0, 1.0) * 0.4 } else { 0.0 };
        let sc = ((ge - med_e) / 0.1).clamp(-1.5, 1.5) * 0.5 + 0.35 * (ms.len().min(4) as f32) + ((gh - vh) / 0.1).clamp(-1.0, 1.0) * 0.2 + 0.6 * same_sound + fuller + if late { 0.3 } else { 0.0 } - if opens { 0.6 } else { 0.0 };
        if (ge >= med_e - 0.05 || (song && gf >= med_f + 0.5 && ge >= med_e - 0.12)) && sc > 0.5 && best.as_ref().is_none_or(|b| sc > b.1) {
            best = Some((g, sc, format!("the most repeated loud vocal passage ({} times, energy {:.0}% vs the vocal median {:.0}%)", ms.len(), ge * 100.0, med_e * 100.0)));
        }
    }
    let mut chorus = vec![false; n];
    let mut chorus_e = max_e;
    if let Some((g, _, w)) = &best {
        for &i in vi {
            if segs[i].group == *g {
                chorus[i] = true;
                why[i] = w.clone();
            }
        }
        let seed: Vec<usize> = (0..n).filter(|&i| chorus[i]).collect();
        chorus_e = mean(&seed.iter().map(|&i| segs[i].e).collect::<Vec<_>>());
        // a vocal passage as loud as the chorus and close to it in harmony is one more chorus
        for &i in vi {
            // (only a passage heard once: a repeated group keeps one label for all its members)
            if chorus[i] || segs[i].len() < 4 || segs[i].e < chorus_e - 0.04 || segs.iter().filter(|x| x.group == segs[i].group).count() > 1 {
                continue;
            }
            let like = seed.iter().filter_map(|&j| span_sim(eng, (segs[j].a, segs[j].b), (segs[i].a, segs[i].b))).filter(|s| s.1 >= 0.4).map(|s| s.0).fold(-1f32, f32::max);
            if like >= 0.5 {
                chorus[i] = true;
                why[i] = format!("as loud as the chorus and close to it in harmony ({like:.2})");
            }
        }
        // song form: a sung passage as full as the chorus is lit like it, whatever its chords (a second chorus
        // that comes back with other fills, the bridge at full tilt, the tag that closes the song) — when the
        // track has that contrast at all (a master where verse and chorus are equally full has none)
        if song {
            // the chorus at its full level: the members within 1.5 dB of the fullest one
            let top_f = seed.iter().map(|&i| segs[i].full).fold(f32::MIN, f32::max);
            let at_level: Vec<usize> = seed.iter().cloned().filter(|&i| segs[i].full >= top_f - 1.5).collect();
            let bars: usize = at_level.iter().map(|&i| segs[i].len()).sum();
            let seed_f = at_level.iter().map(|&i| segs[i].full * segs[i].len() as f32).sum::<f32>() / bars.max(1) as f32;
            let contrast = seed_f - low_f;
            let floor = (seed_f - FULL_NEAR_DB).max(low_f + FULL_SHARE * contrast);
            // the chorus sung over a stripped arrangement (a quiet opening, a breakdown before the last one) is
            // not a peak: it is down with the verses, far under the others
            if contrast >= FULL_CONTRAST_DB && seed.len() >= 3 {
                for &i in &seed {
                    if segs[i].full < low_f + 0.25 * contrast && segs[i].e < chorus_e - 0.15 {
                        chorus[i] = false;
                        why[i].clear();
                    }
                }
                let left: Vec<f32> = seed.iter().filter(|&&i| chorus[i]).map(|&i| segs[i].e).collect();
                if !left.is_empty() {
                    chorus_e = mean(&left);
                }
            }
            if contrast >= FULL_CONTRAST_DB {
                for &i in vi {
                    // (the passage right before a chorus is what it lifts from: it stays under it)
                    let before_chorus = (i + 1..n).find(|&j| !segs[j].pull).is_some_and(|j| seed.contains(&j) && segs[j].full - segs[i].full >= 0.4);
                    if chorus[i] || segs[i].len() < 4 || segs[i].full < floor || segs[i].e < chorus_e - 0.08 || before_chorus {
                        continue;
                    }
                    let sound = seed.iter().filter_map(|&j| span_sim(eng, (segs[j].a, segs[j].b), (segs[i].a, segs[i].b))).map(|s| s.1).fold(-1f32, f32::max);
                    if sound >= 0.2 {
                        chorus[i] = true;
                        why[i] = format!("as full as the chorus ({:+.1} dB against the verses' {:+.1}; the chorus {:+.1})", segs[i].full, low_f, seed_f);
                    }
                }
                // a few sung bars between two choruses that stay near their level (the stop that ends one, the
                // turnaround into the next) do not send the lights down and up again
                for i in 1..n.saturating_sub(1) {
                    if !chorus[i] && chorus[i - 1] && chorus[i + 1] && segs[i].len() <= 8 && segs[i].v >= 0.35 && segs[i].full >= low_f + 0.4 * contrast {
                        chorus[i] = true;
                        why[i] = format!("{} bars between two choruses, near their level ({:+.1} dB against the verses' {:+.1})", segs[i].len(), segs[i].full, low_f);
                    }
                }
                // the bars between a stop and a chorus, at its level, are its first bars
                for i in 1..n.saturating_sub(1) {
                    if !chorus[i] && chorus[i + 1] && segs[i].len() < 4 && !segs[i].pull && segs[i].v >= 0.35 && segs[i].full >= floor && (segs[i - 1].pull || chorus[i - 1]) {
                        chorus[i] = true;
                        why[i] = why[i + 1].clone();
                    }
                }
            }
        }
    } else if fallback && (max_e - min_e > 0.12 || (song && percentile(&vfull, 0.9) - low_f >= 2.0 * FULL_CONTRAST_DB)) {
        let by_level = max_e - min_e > 0.12;
        let top_f = percentile(&vfull, 0.9);
        for &i in vi {
            if i == first_v || segs[i].len() < 4 {
                continue;
            }
            if by_level && segs[i].e >= max_e - 0.06 {
                chorus[i] = true;
                why[i] = format!("no repeated passage found: the loudest vocal passages ({:.0}% energy)", segs[i].e * 100.0);
            } else if !by_level && segs[i].full >= low_f + FULL_SHARE * (top_f - low_f) {
                chorus[i] = true;
                why[i] = format!("no repeated passage found: the fullest vocal passages ({:+.1} dB against the verses' {:+.1})", segs[i].full, low_f);
            }
        }
    }
    (chorus, why, chorus_e, med_e)
}

fn song_labels(eng: &Engine, segs: &[Seg], cover: f32) -> (Vec<Function>, Vec<String>) {
    let n = segs.len();
    let mut f = vec![Function::Verse; n];
    let mut why = vec![String::new(); n];
    let no_voice = !eng.has_vocals || cover < 0.05;
    let vocal: Vec<bool> = segs.iter().map(|s| if no_voice { s.len() >= 3 } else { s.v >= 0.35 }).collect();
    let vi: Vec<usize> = (0..n).filter(|&i| vocal[i] && !segs[i].pull).collect();
    if vi.is_empty() {
        return club_labels(eng, segs, cover);
    }
    let (first_v, last_v) = (vi[0], *vi.last().unwrap());
    let max_all = segs.iter().filter(|s| s.len() >= 4).map(|s| s.e).fold(0f32, f32::max);
    let (chorus, chorus_why, chorus_e, med_e) = find_chorus(eng, segs, &vi, true, true);
    for i in 0..n {
        if chorus[i] {
            why[i] = chorus_why[i].clone();
        }
    }
    let last_chorus = (0..n).rfind(|&i| chorus[i]);
    let mut choruses_seen = 0;
    let group_count = |g: usize| segs.iter().filter(|s| s.group == g && s.len() >= 3).count();
    for i in 0..n {
        let s = &segs[i];
        if s.pull {
            f[i] = Function::Build;
            why[i] = format!("{}-bar pull-back before the next section comes in", s.len());
            continue;
        }
        if chorus[i] {
            f[i] = Function::Chorus;
            choruses_seen += 1;
            continue;
        }
        if !vocal[i] {
            let led_in = i > 0 && (segs[i - 1].pull || matches!(f[i - 1], Function::Build | Function::Break | Function::PreChorus) || (f[i - 1] == Function::Intro && segs[i - 1].l < 0.45));
            if s.len() >= 4 && s.e >= max_all - 0.10 && s.l >= 0.55 && led_in {
                f[i] = Function::Drop;
                why[i] = format!("instrumental at top energy ({:.0}%) with full bass, after a {}", s.e * 100.0, if segs[i - 1].pull { "pull-back" } else { f[i - 1].as_str() });
            } else if i < first_v && f[..i].iter().all(|k| matches!(k, Function::Intro | Function::Build)) {
                f[i] = Function::Intro;
                why[i] = format!("before the voice comes in (voice on {:.0}% of its bars)", s.v * 100.0);
            } else if s.len() >= 4 && s.e >= chorus_e - 0.10 && i > first_v && i < last_v {
                f[i] = Function::Solo;
                why[i] = format!("instrumental at chorus energy ({:.0}%, voice on {:.0}% of its bars)", s.e * 100.0, s.v * 100.0);
            } else if s.e < med_e - 0.2 {
                f[i] = Function::Break;
                why[i] = format!("instrumental and quiet ({:.0}% energy)", s.e * 100.0);
            } else {
                f[i] = Function::Interlude;
                why[i] = format!("instrumental turnaround between sung passages ({} bars, {:.0}% energy)", s.len(), s.e * 100.0);
            }
            continue;
        }
        let next = (i + 1..n).find(|&j| !segs[j].pull);
        let prev_verse = i > 0 && f[i - 1] == Function::Verse;
        if next.is_some_and(|j| chorus[j]) && s.len() <= 8 && prev_verse && segs[i - 1].group != s.group {
            f[i] = Function::PreChorus;
            why[i] = format!("{} sung bars that lead from the verse into the chorus (energy {:+.0}% across them)", s.len(), s.rise * 100.0);
        } else if choruses_seen >= 2 && group_count(s.group) == 1 && last_chorus.is_some_and(|c| c > i) {
            f[i] = Function::Bridge;
            why[i] = "sung, heard only once, between the later choruses".into();
        } else {
            f[i] = Function::Verse;
            why[i] = format!("sung (voice on {:.0}% of its bars) at {:.0}% energy{}", s.v * 100.0, s.e * 100.0, if group_count(s.group) > 1 { ", comes back later" } else { "" });
        }
    }
    // after the last sung passage: what trails the last high point is the outro
    for i in (last_v + 1..n).rev() {
        if matches!(f[i], Function::Break | Function::Interlude | Function::Solo) {
            f[i] = Function::Outro;
            why[i] = format!("after the last sung passage (voice on {:.0}% of its bars)", segs[i].v * 100.0);
        } else if !segs[i].pull {
            break;
        }
    }
    // an instrumental passage that lifts into a drop is its build
    for i in 1..n.saturating_sub(1) {
        let s = &segs[i];
        let next = (i + 1..n).find(|&j| !segs[j].pull);
        if next.is_some_and(|j| f[j] == Function::Drop) && matches!(f[i], Function::Break | Function::Interlude | Function::Intro) && s.len() <= 16 && (s.rise > 0.04 || s.hrise > 0.05 || s.frise > 0.08) && s.rise > -0.05 {
            f[i] = Function::Build;
            why[i] = format!("leads into the drop (bass {:.0}%; energy {:+.0}%, highs {:+.0}%, onsets {:+.0}% across it)", s.l * 100.0, s.rise * 100.0, s.hrise * 100.0, s.frise * 100.0);
        }
    }
    // what follows the final chorus closes the song when it is short or quieter than the chorus
    if let Some(c) = last_chorus.filter(|_| n > 2) {
        for i in (c + 1..n).rev() {
            let s = &segs[i];
            let tail: usize = segs[i..].iter().map(|x| x.len()).sum();
            if matches!(f[i], Function::Verse | Function::Interlude | Function::Bridge | Function::Break) && (tail <= 8 || s.e < chorus_e - 0.10) && f[i + 1..].iter().all(|k| *k == Function::Outro) {
                f[i] = Function::Outro;
                why[i] = format!("closes the song after the last chorus ({} bars, {:.0}% energy)", s.len(), s.e * 100.0);
            } else {
                break;
            }
        }
    }
    (f, why)
}

fn club_labels(eng: &Engine, segs: &[Seg], cover: f32) -> (Vec<Function>, Vec<String>) {
    let n = segs.len();
    let mut f = vec![Function::Verse; n];
    let mut why = vec![String::new(); n];
    let max_e = segs.iter().filter(|s| s.len() >= 4).map(|s| s.e).fold(0f32, f32::max);
    let hi: Vec<bool> = segs.iter().map(|s| !s.pull && s.len() >= 4 && s.e >= max_e - 0.12 && s.l >= 0.55).collect();
    let first_hi = hi.iter().position(|&x| x);
    let last_hi = hi.iter().rposition(|&x| x);
    for i in 0..n {
        let s = &segs[i];
        let before = first_hi.is_none_or(|d| i < d);
        let after = last_hi.is_none_or(|d| i > d);
        let next_hi = (i + 1..n).find(|&j| !segs[j].pull).is_some_and(|j| hi[j]);
        // with the bass in, only a clear climb is a build (a sung turnaround before a chorus is not)
        let lifts = if s.l < 0.45 { s.rise > 0.04 || s.hrise > 0.05 || s.frise > 0.08 } else { s.rise > 0.08 || (s.hrise > 0.08 && s.frise > 0.08) };
        // a drop needs something to drop from: full level before the first bass-less passage or
        // pull-back is the track's opening groove
        let armed = segs[..i].iter().any(|p| p.pull || (p.l < 0.45 && p.len() >= 2));
        let led_in = i > 0 && (segs[i - 1].pull || f[i - 1] == Function::Build);
        if s.pull {
            f[i] = Function::Build;
            why[i] = format!("{}-bar pull-back before the next section comes in", s.len());
        } else if hi[i] && !armed {
            f[i] = if i == 0 { Function::Intro } else { Function::Verse };
            why[i] = format!("full level ({:.0}%) before the first breakdown or pull-back: the opening groove", s.e * 100.0);
        } else if !hi[i] && led_in && s.len() >= 4 && s.l >= 0.55 && s.e >= max_e - 0.25 {
            f[i] = Function::Drop;
            why[i] = format!("comes in with full bass ({:.0}%) at {:.0}% energy right after the build", s.l * 100.0, s.e * 100.0);
        } else if hi[i] {
            f[i] = Function::Drop;
            why[i] = format!("top energy ({:.0}%, the track's loudest {:.0}%) with full bass ({:.0}%)", s.e * 100.0, max_e * 100.0, s.l * 100.0);
        } else if i == 0 || (before && f[..i].iter().all(|k| *k == Function::Intro) && !(next_hi && s.l < 0.45 && lifts) && !(s.l < 0.45 && segs[..i].iter().any(|p| p.l >= 0.6))) && s.e < max_e - 0.1 {
            f[i] = Function::Intro;
            why[i] = format!("opens the track at {:.0}% energy, bass {:.0}%", s.e * 100.0, s.l * 100.0);
        } else if next_hi && i > 0 && s.len() <= 16 && (lifts || s.l < 0.45) && s.rise > -0.05 {
            f[i] = Function::Build;
            why[i] = format!("leads into the drop (bass {:.0}%; energy {:+.0}%, highs {:+.0}%, onsets {:+.0}% across it)", s.l * 100.0, s.rise * 100.0, s.hrise * 100.0, s.frise * 100.0);
        } else if after && i > 0 && (i + 1..n).all(|j| segs[j].e <= s.e + 0.08) && s.e < max_e - 0.08 {
            f[i] = Function::Outro;
            why[i] = format!("after the last drop, {:.0}% energy and not rising again", s.e * 100.0);
        } else if s.l < 0.45 {
            f[i] = Function::Break;
            why[i] = format!("the bass is out ({:.0}%) at {:.0}% energy", s.l * 100.0, s.e * 100.0);
        } else {
            f[i] = Function::Verse;
            why[i] = format!("groove at {:.0}% energy, bass {:.0}%{}", s.e * 100.0, s.l * 100.0, if s.v >= 0.35 { ", with the voice" } else { "" });
        }
    }
    // sung passages at full level: the chorus (the repeated loud one) is the peak, the other sung
    // passages are verses (a groove) — a remix of a song keeps the song's form inside the club form
    let vi: Vec<usize> = (0..n).filter(|&i| eng.has_vocals && segs[i].v >= 0.5 && !segs[i].pull && matches!(f[i], Function::Drop | Function::Verse)).collect();
    if vi.len() >= 3 {
        let (chorus, cwhy, _, _) = find_chorus(eng, segs, &vi, false, false);
        if chorus.iter().any(|&c| c) {
            for &i in &vi {
                if chorus[i] {
                    f[i] = Function::Chorus;
                    why[i] = cwhy[i].clone();
                } else if f[i] == Function::Drop && cover >= 0.45 && !(i > 0 && (segs[i - 1].pull || f[i - 1] == Function::Build)) {
                    f[i] = Function::Verse;
                    why[i] = format!("sung (voice on {:.0}% of its bars) at {:.0}% energy; the chorus is the peak", segs[i].v * 100.0, segs[i].e * 100.0);
                }
            }
        }
    }
    if n > 1 && after_all(&f) {
        // no drop found: keep the ends as intro / outro at least
        let last = n - 1;
        if f[last] == Function::Verse && segs[last].e < max_e - 0.1 {
            f[last] = Function::Outro;
            why[last] = "closes the track".into();
        }
    }
    (f, why)
}

fn after_all(f: &[Function]) -> bool {
    !f.contains(&Function::Drop) && !f.contains(&Function::Chorus)
}

fn expects_voice(f: Function) -> Option<bool> {
    match f {
        Function::Verse | Function::Chorus | Function::PreChorus | Function::Bridge => Some(true),
        Function::Intro | Function::Solo | Function::Interlude | Function::Outro => Some(false),
        Function::Build | Function::Drop | Function::Break => None,
    }
}

/// Label the sections that start on `bounds` (bars; bar 0 is implied). `keep`: a bar whose
/// section start must survive the merge of same-label neighbours (Drop 1).
pub(crate) fn label(eng: &Engine, bounds: &[usize], keep: Option<usize>) -> Labelled {
    let n = eng.n;
    let (form, form_score, form_why, cover) = form(eng);
    if n == 0 {
        return Labelled { sections: vec![], info: vec![], form, form_score, form_why, plausibility: 0.0, plausibility_why: "too short".into(), vocal_coverage: 0.0, form_features: [0.0; 8] };
    }
    let mut starts: Vec<usize> = std::iter::once(0).chain(bounds.iter().cloned().filter(|&b| b > 0 && b < n)).collect();
    starts.sort_unstable();
    starts.dedup();
    let third = |v: &[f32], a: usize, b: usize| -> f32 {
        let len = b - a;
        if len < 3 {
            return 0.0;
        }
        let k = (len / 3).max(1);
        mean(&v[b - k..b]) - mean(&v[a..a + k])
    };
    let mut segs: Vec<Seg> = starts
        .iter()
        .enumerate()
        .map(|(i, &a)| {
            let b = starts.get(i + 1).copied().unwrap_or(n);
            Seg {
                a,
                b,
                e: mean(&eng.e[a..b]),
                l: mean(&eng.l[a..b]),
                h: mean(&eng.h[a..b]),
                v: eng.voc[a..b].iter().filter(|&&v| v > 0.4).count() as f32 / (b - a) as f32,
                full: mean(&eng.full[a..b]),
                rise: third(&eng.e, a, b),
                hrise: third(&eng.h, a, b),
                frise: third(&eng.flux, a, b),
                group: 0,
                pull: b < n && b - a <= 2 && a > 0 && eng.pullback(b) == Some(b - a),
            }
        })
        .collect();
    match form {
        Form::Song => group(eng, &mut segs),
        Form::Club => group_greedy(eng, &mut segs),
    }
    let (funcs, whys) = match form {
        Form::Song => song_labels(eng, &segs, cover),
        Form::Club => club_labels(eng, &segs, cover),
    };

    if let Ok(tr) = std::env::var("SUMMIT_SEGMENT_TRACE") {
        for (i, s) in segs.iter().enumerate() {
            let sims: Vec<String> = if tr == "2" { (0..segs.len()).map(|j| span_sim(eng, (segs[j].a, segs[j].b), (s.a, s.b)).map_or("  .  ".into(), |(c, t)| format!("{:>2.0}/{:<2.0}", c * 100.0, t * 100.0))).collect() } else { vec![] };
            eprintln!("seg {i:>2} bars {:>3}-{:<3} {:>6.1}s g{:<2} e{:.2} l{:.2} h{:.2} full{:+.2} v{:.2} rise{:+.2} pull {} {:<10} | {}", s.a, s.b, eng.beats[eng.bar_beats[s.a]], s.group, s.e, s.l, s.h, s.full, s.v, s.rise, s.pull as u8, funcs[i].as_str(), sims.join(" "));
        }
    }
    // ---- merge same-label neighbours (the cut stays as a phrase marker) ----
    struct M {
        f: Function,
        a: usize,
        b: usize,
        why: String,
        cuts: Vec<usize>,
        group: usize,
        rise: f32,
        hrise: f32,
    }
    let mut ms: Vec<M> = vec![];
    for (i, s) in segs.iter().enumerate() {
        if let Some(p) = ms.last_mut() {
            if p.f == funcs[i] && keep != Some(s.a) && !s.pull {
                p.cuts.push(eng.bar_beats[s.a]);
                p.b = s.b;
                continue;
            }
        }
        ms.push(M { f: funcs[i], a: s.a, b: s.b, why: whys[i].clone(), cuts: vec![], group: s.group, rise: s.rise, hrise: s.hrise });
    }

    // ---- self-check ----
    let nm = ms.len();
    let sim = |i: usize, j: usize| span_sim(eng, (ms[i].a, ms[i].b), (ms[j].a, ms[j].b)).map(|(c, t)| 0.5 * (c + t));
    let e_of = |m: &M| mean(&eng.e[m.a..m.b]);
    let mean_e = |f: Function| -> Option<f32> {
        let v: Vec<f32> = ms.iter().filter(|m| m.f == f).map(e_of).collect();
        if v.is_empty() { None } else { Some(mean(&v)) }
    };
    let (verse_e, chorus_e) = (mean_e(Function::Verse), mean_e(Function::Chorus));
    let mut sections = Vec::with_capacity(nm);
    let mut info = Vec::with_capacity(nm);
    for (i, m) in ms.iter().enumerate() {
        let len = m.b - m.a;
        let v = eng.voc[m.a..m.b].iter().filter(|&&v| v > 0.4).count() as f32 / len as f32;
        let same: Vec<f32> = (0..nm).filter(|&j| j != i && ms[j].f == m.f).filter_map(|j| sim(i, j)).collect();
        let other: Vec<f32> = (0..nm).filter(|&j| j != i && ms[j].f != m.f).filter_map(|j| sim(i, j)).collect();
        let (like_same, like_other) = (mean(&same), mean(&other));
        let mut checks: Vec<String> = vec![];
        // boundaries at both ends
        let b0 = if m.a == 0 { 1.0 } else { eng.describe(m.a).0 };
        let b1 = if m.b >= n { 1.0 } else { eng.describe(m.b).0 };
        let bound = 0.5 * (b0 + b1);
        checks.push(format!("boundaries {:.0}% / {:.0}%", b0 * 100.0, b1 * 100.0));
        // vocals where the label needs them
        let voice = match (eng.has_vocals && cover >= 0.05, expects_voice(m.f)) {
            (true, Some(true)) => {
                checks.push(format!("voice on {:.0}% of the bars (label expects singing)", v * 100.0));
                (v / 0.6).min(1.0)
            }
            (true, Some(false)) => {
                checks.push(format!("voice on {:.0}% of the bars (label expects none)", v * 100.0));
                (1.0 - v / 0.6).max(0.0)
            }
            _ => 0.6,
        };
        // same-label sections alike, and unlike the rest
        let repeats = matches!(m.f, Function::Chorus | Function::Verse | Function::Drop | Function::PreChorus);
        let rep = if !same.is_empty() && repeats {
            checks.push(format!("like the other {} sections {:.2}, like the rest {:.2}", m.f.as_str(), like_same, like_other));
            (0.5 + 1.2 * (like_same - like_other)).clamp(0.0, 1.0)
        } else if m.f == Function::Chorus {
            checks.push("the only chorus: nothing to compare it with".into());
            0.3
        } else {
            0.6
        };
        // energy order
        let e = e_of(m);
        let energy = match m.f {
            Function::Chorus => verse_e.map_or(0.6, |ve| (0.6 + 4.0 * (e - ve)).clamp(0.0, 1.0)),
            Function::Verse => chorus_e.map_or(0.6, |ce| (0.6 + 4.0 * (ce - e)).clamp(0.0, 1.0)),
            Function::Drop => 1.0,
            Function::Build => {
                if len <= 2 || m.rise > 0.0 { 0.9 } else { 0.5 }
            }
            _ => 0.6,
        };
        if matches!(m.f, Function::Chorus | Function::Verse) && verse_e.is_some() && chorus_e.is_some() {
            checks.push(format!("energy {:.0}% (verses {:.0}%, choruses {:.0}%)", e * 100.0, verse_e.unwrap() * 100.0, chorus_e.unwrap() * 100.0));
        }
        let confidence = (0.35 * bound + 0.25 * voice + 0.25 * rep + 0.15 * energy).clamp(0.0, 1.0);
        let sb = if i == 0 { 0 } else { eng.bar_beats[m.a] };
        let eb = if m.b >= n { eng.nb } else { eng.bar_beats[m.b] };
        let mut reason = format!("{}: {}", m.f.as_str().replace('_', "-"), m.why);
        if !m.cuts.is_empty() {
            reason += &format!(" ({} parts merged, {} bars)", m.cuts.len() + 1, len);
        }
        sections.push(Segment {
            // a pre-chorus plays as a build only when it lifts; else it is lit as the verse it grows out of
            kind: if m.f == Function::PreChorus && !(m.hrise > 0.08 && m.rise > 0.06 && len <= 8) { crate::sections::SectionKind::Verse } else { m.f.kind() },
            start: if i == 0 { 0.0 } else { eng.beats[sb] },
            end: if m.b >= n { eng.duration } else { eng.beats[eb] },
            start_beat: sb,
            end_beat: eb,
            bars: len,
            energy: e,
            low: mean(&eng.l[m.a..m.b]),
            high: mean(&eng.h[m.a..m.b]),
            trend: m.rise * 8.0 / (len.max(3) as f32 * 2.0 / 3.0),
            reason,
            cuts: m.cuts.clone(),
        });
        info.push(SectionInfo { function: m.f, confidence, checks: checks.join("; "), group: (b'A' + (m.group.min(25)) as u8) as char, vocal: v, like_same, like_other });
    }

    // ---- form plausibility ----
    let count = |f: Function| ms.iter().filter(|m| m.f == f).count();
    let mut p = 1.0f32;
    let mut odd: Vec<&str> = vec![];
    match form {
        Form::Song => {
            match count(Function::Chorus) {
                0 => {
                    p -= 0.45;
                    odd.push("no chorus found");
                }
                1 => {
                    p -= 0.2;
                    odd.push("only one chorus");
                }
                _ => {}
            }
            if count(Function::Verse) == 0 {
                p -= 0.25;
                odd.push("no verse");
            }
            if let (Some(v), Some(c)) = (verse_e, chorus_e) {
                if c < v - 0.02 {
                    p -= 0.2;
                    odd.push("the choruses are quieter than the verses");
                }
            }
            if ms.iter().position(|m| m.f == Function::Chorus).is_some_and(|c| !ms[..c].iter().any(|m| m.f == Function::Verse)) && ms.first().is_some_and(|m| m.f != Function::Chorus) {
                p -= 0.1;
                odd.push("no verse before the first chorus");
            }
        }
        Form::Club => {
            if count(Function::Drop) == 0 {
                p -= 0.5;
                odd.push("no drop found");
            }
            if count(Function::Build) + count(Function::Break) == 0 {
                p -= 0.2;
                odd.push("no build or break");
            }
            let drop_bars: usize = ms.iter().filter(|m| m.f == Function::Drop).map(|m| m.b - m.a).sum();
            if drop_bars as f32 > 0.7 * n as f32 {
                p -= 0.2;
                odd.push("over 70% of the track is drop");
            }
        }
    }
    if !(4..=24).contains(&nm) {
        p -= 0.2;
        odd.push(if nm < 4 { "under 4 sections" } else { "over 24 sections" });
    }
    Labelled {
        sections,
        info,
        form,
        form_score,
        form_why,
        plausibility: p.clamp(0.0, 1.0),
        plausibility_why: if odd.is_empty() { "plausible".into() } else { odd.join("; ") },
        vocal_coverage: cover,
        form_features: form_features(eng),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A song in bars: (bars, harmony id, timbre id, level 0..1, fullness dB). Same harmony id = the same chords.
    fn engine(parts: &[(usize, usize, usize, f32, f32)]) -> (Engine, Vec<Seg>) {
        let n: usize = parts.iter().map(|p| p.0).sum();
        let (mut hid, mut tid, mut e, mut full) = (vec![], vec![], vec![], vec![]);
        let mut segs = vec![];
        for &(len, h, t, lv, f) in parts {
            let a = e.len();
            for _ in 0..len {
                hid.push(h);
                tid.push(t);
                e.push(lv);
                full.push(f);
            }
            segs.push(Seg { a, b: a + len, e: lv, l: 0.8, h: lv, v: 1.0, full: f, rise: 0.0, hrise: 0.0, frise: 0.0, group: 0, pull: false });
        }
        let (mut sc, mut st) = (vec![0f32; n * n], vec![0f32; n * n]);
        for i in 0..n {
            for j in 0..n {
                sc[i * n + j] = if hid[i] == hid[j] { 0.9 } else { 0.1 };
                st[i * n + j] = if tid[i] == tid[j] { 0.8 } else { 0.3 };
            }
        }
        let eng = Engine { n, nb: n * 4, duration: n as f64 * 2.0, beats: (0..n * 4).map(|i| i as f64 * 0.5).collect(), bar_beats: (0..n).map(|j| j * 4).collect(), l: vec![0.8; n], h: e.clone(), flux: vec![0.5; n], full, voc: vec![1.0; n], kick4: vec![0.3; n], e, sc, st, ev: vec![Default::default(); n], has_vocals: true };
        (eng, segs)
    }

    fn choruses(parts: &[(usize, usize, usize, f32, f32)]) -> Vec<bool> {
        let (eng, mut segs) = engine(parts);
        group(&eng, &mut segs);
        let vi: Vec<usize> = (0..segs.len()).collect();
        find_chorus(&eng, &segs, &vi, true, true).0
    }

    /// A master as loud in the verse as in the chorus: the chorus is the repeated passage, and the passages as
    /// full as it (a second chorus over other chords, the tag) are lit like it; the verses are not.
    #[test]
    fn passages_as_full_as_the_chorus_are_peaks_at_equal_loudness() {
        // verse, chorus, verse, a "chorus" with other chords (as full), chorus, tag (as full), all at one level
        let song = [(16, 1, 1, 0.8, -2.0), (8, 2, 2, 0.8, 1.0), (16, 1, 1, 0.8, -2.2), (8, 3, 2, 0.8, 0.9), (8, 2, 2, 0.8, 1.1), (8, 4, 2, 0.8, 1.2)];
        assert_eq!(choruses(&song), vec![false, true, false, true, true, true]);
        // no contrast in the arrangement: only the repeated passage is the chorus
        let flat = [(16, 1, 1, 0.8, 0.0), (8, 2, 2, 0.8, 0.3), (16, 1, 1, 0.8, 0.1), (8, 3, 2, 0.8, 0.3), (8, 2, 2, 0.8, 0.3), (8, 4, 2, 0.8, 0.2)];
        assert_eq!(choruses(&flat), vec![false, true, false, false, true, false]);
    }

    /// The passage right before a chorus that steps up into it stays under it (the lights need the lift), and a
    /// chorus sung over a stripped arrangement is not a peak.
    #[test]
    fn the_lift_into_a_chorus_is_kept_and_a_stripped_chorus_is_not_a_peak() {
        // verse, chorus, verse, a full third verse right before the chorus (0.9 dB under it), chorus
        let song = [(16, 1, 1, 0.7, -2.5), (8, 2, 2, 0.85, 1.0), (16, 1, 1, 0.7, -2.4), (8, 3, 2, 0.84, 0.6), (8, 2, 2, 0.85, 1.5)];
        assert_eq!(choruses(&song), vec![false, true, false, false, true]);
        // the chorus first sung quietly over a sparse backing, then twice at full level
        let quiet = [(8, 2, 3, 0.3, -6.0), (16, 1, 1, 0.7, -2.5), (8, 2, 2, 0.88, 1.0), (16, 1, 1, 0.7, -2.4), (8, 2, 2, 0.88, 1.2)];
        assert_eq!(choruses(&quiet), vec![false, false, true, false, true]);
    }

    /// A chorus that comes back with a bar of pick-up in front is still that chorus.
    #[test]
    fn a_repeat_shifted_by_a_bar_is_found() {
        // bars: 8 of A, 12 of chorus (ids 10..22), 8 of A, one odd bar + the same 12, in one 13-bar section
        let n = 8 + 12 + 8 + 13;
        let ids: Vec<usize> = (0..8).map(|_| 1).chain(10..22).chain((0..8).map(|_| 1)).chain(std::iter::once(99)).chain(10..22).collect();
        let mut sc = vec![0f32; n * n];
        for i in 0..n {
            for j in 0..n {
                sc[i * n + j] = if ids[i] == ids[j] { 0.9 } else { 0.05 };
            }
        }
        let eng = Engine { n, nb: n * 4, duration: n as f64 * 2.0, beats: (0..n * 4).map(|i| i as f64 * 0.5).collect(), bar_beats: (0..n).map(|j| j * 4).collect(), e: vec![0.8; n], l: vec![0.8; n], h: vec![0.8; n], flux: vec![0.5; n], full: vec![0.0; n], voc: vec![1.0; n], kick4: vec![0.3; n], sc, st: vec![0.5; n * n], ev: vec![Default::default(); n], has_vocals: true };
        let (c, _) = span_sim(&eng, (8, 20), (28, 41)).expect("comparable");
        assert!(c > 0.8, "harmony {c}");
    }
}
