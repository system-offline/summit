//! [accents] Accent punctuation (`src/accents/`): exact-time placement, the overlay keeps the
//! motif underneath, signature consistency, density caps, the flash-rate and photosensitive-safe
//! limits, the true blackout on a silence gap, per-cell dashes on pixel bars, the Idea, parity,
//! determinism, generation time, the adapter.
use std::sync::{Arc, OnceLock};

use perform_lighting::accents::select::{per_bar_cap, select, Treatment};
use perform_lighting::accents::{fixture, AccentSet, Kind, Shape, IDEA_ID, MIN_FLASH_GAP_MS, SAFE_FLASH_GAP_MS};
use perform_lighting::analysis::{analyse_pcm_v3 as analyse_pcm, Analysis}; // [fuse] generator fixtures: v3 sections
use perform_lighting::generate::{generate, generate_with, sample_rig, GenParams, STYLES};
use perform_lighting::ideas::IdeaParams;
use perform_lighting::pixels::venue::pixel_bars_venue;
use perform_lighting::render::DeckShow;
use perform_lighting::show::{CompiledShow, Cue, Effect, Show};
use perform_lighting::soundswitch::venues;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings, Venue};

fn story() -> &'static Analysis {
    static A: OnceLock<Analysis> = OnceLock::new();
    A.get_or_init(|| {
        let sr = 22050;
        let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
        analyse_pcm(&pcm, sr, bpm, off)
    })
}

fn params(style: &str, set: AccentSet) -> GenParams {
    let mut p = GenParams::preset(style);
    p.accents.on = true;
    p.accents.set = Some(set);
    p
}

fn accent_cues(show: &Show) -> Vec<(&str, &Cue)> {
    show.tracks.iter().flat_map(|t| t.cues.iter().map(move |c| (t.group.as_str(), c))).filter(|(_, c)| matches!(c.effect, Some(Effect::Accent(_)))).collect()
}

fn fx_of(c: &Cue) -> &perform_lighting::accents::AccentFx {
    match &c.effect {
        Some(Effect::Accent(fx)) => fx,
        _ => unreachable!(),
    }
}

/// Flash onsets (instant-attack overlays), track ms, sorted.
fn flash_onsets(show: &Show) -> Vec<f64> {
    let mut v: Vec<f64> = accent_cues(show).iter().filter(|(_, c)| fx_of(c).shape == Shape::Ping).map(|(_, c)| show.to_ms(c.start)).collect();
    v.sort_by(|a, b| a.total_cmp(b));
    v.dedup_by(|a, b| (*a - *b).abs() < 1e-6); // two cues of one accent (orch hit: wedges + bars)
    v
}

#[test]
fn cues_land_on_the_accents_exact_time() {
    let a = story();
    let set = fixture::offbeat_stabs(a, 7);
    let show = generate_with(a, &params("club", set.clone()));
    let rep = show.accents.as_ref().expect("report");
    assert!(rep.treated > 20, "{} lit", rep.treated);
    let cues = accent_cues(&show);
    let mut offbeat = 0;
    for m in rep.marks.iter().filter(|m| !m.how.is_empty()) {
        // swells and riser blooms end on the landing; everything else starts on the accent
        let ends = matches!(m.how.as_str(), "swell" | "riser_bloom");
        let hit = cues.iter().any(|(_, c)| (show.to_ms(if ends { c.end } else { c.start }) - m.ms).abs() < 1e-6);
        assert!(hit, "no cue at {:.3} ms ({} / {})", m.ms, m.kind, m.how);
        // and the report's own time is the same instant
        assert!((show.to_ms(m.t) - m.ms).abs() < 1e-6);
        if m.kind == "stab" {
            // the fixture's stabs sit 4–12 ms after the "a" of 1 / "and" of 3: never on a 16th line
            let sixteenth = (m.t * 4.0).rem_euclid(1.0);
            assert!(sixteenth > 0.02 && sixteenth < 0.98, "stab quantised to the grid: beat {}", m.t);
            offbeat += 1;
        }
    }
    assert!(offbeat >= 16, "{offbeat} stabs lit");
    // the accent markers themselves are untouched analysis values
    for (m, ac) in rep.marks.iter().zip(&set.accents) {
        assert_eq!(m.ms, ac.moment_ms());
    }
}

#[test]
fn the_ping_shows_within_a_millisecond_and_not_before() {
    let a = story();
    let p = params("club", fixture::stabs_only(a, 7));
    let with = CompiledShow::new(generate_with(a, &p));
    let mut q = p.clone();
    q.accents.on = false;
    let without = CompiledShow::new(generate_with(a, &q));
    let rep = with.show.accents.as_ref().unwrap();
    let g = &rep.groups[0];
    assert_eq!(g.how, "bar_dash", "high stabs go to the bars");
    let (np, ns) = (10, 5);
    let mut checked = 0;
    for m in rep.marks.iter().filter(|m| !m.how.is_empty()) {
        let before = sample_rig(&with, &p, np, ns, m.ms - 1.0);
        let base_before = sample_rig(&without, &p, np, ns, m.ms - 1.0);
        let after = sample_rig(&with, &p, np, ns, m.ms + 1.0);
        let base_after = sample_rig(&without, &p, np, ns, m.ms + 1.0);
        // 1 ms before: untouched (unless the previous ping's tail still rings, which it can't: ≥ 2 beats apart here)
        for i in 0..np + ns {
            assert!((before[i].intensity - base_before[i].intensity).abs() < 1e-4, "{} ms: fixture {i} changed before the accent", m.ms);
        }
        // 1 ms after: the bars carry the accent colour, brighter than without
        let lit = (np..np + ns).filter(|&i| after[i].intensity > base_after[i].intensity + 0.2 || after[i].intensity > 0.6).count();
        assert_eq!(lit, ns, "{} ms: {lit} bars lit", m.ms);
        checked += 1;
    }
    assert!(checked >= 16);
}

#[test]
fn the_motif_keeps_playing_under_and_around_a_ping() {
    let a = story();
    // low stabs → wedge-pair pings
    let mut set = fixture::stabs_only(a, 7);
    for x in &mut set.accents {
        x.band = perform_lighting::accents::Band::Low;
    }
    let p = params("club", set);
    let show = generate_with(a, &p);
    let with = CompiledShow::new(show.clone());
    let mut q = p.clone();
    q.accents.on = false;
    let without = CompiledShow::new(generate_with(a, &q));
    let rep = show.accents.as_ref().unwrap();
    assert_eq!(rep.groups[0].how, "pair_ping");
    // no cue of the show underneath was changed or removed: accents only add tracks
    let base = without.show.tracks.len();
    assert_eq!(&show.tracks[..base], &without.show.tracks[..]);
    assert!(show.tracks.len() > base);
    let (mut ducked, mut kept_hue, mut zone_lit) = (0, 0, 0);
    for m in rep.marks.iter().filter(|m| m.how == "pair_ping") {
        let w = sample_rig(&with, &p, 10, 5, m.ms + 2.0);
        let o = sample_rig(&without, &p, 10, 5, m.ms + 2.0);
        // [motion] any raise marks the pair (a moving head may already sit on one of its wedges,
        // which then can't rise by much)
        let lit: Vec<usize> = (0..10).filter(|&i| w[i].intensity > o[i].intensity + 1e-3).collect();
        if !lit.is_empty() {
            zone_lit += 1;
            // a mirror pair
            assert!(lit.len() <= 2, "{lit:?}");
            assert!(lit.len() < 2 || lit[0] + lit[1] == 9, "{lit:?}");
        }
        for i in (0..10).filter(|i| !lit.contains(i)) {
            if o[i].intensity > 0.05 {
                // outside the pair: the motif's own colour, pulled down a little, never black
                assert!(w[i].intensity > 0.2 * o[i].intensity && w[i].intensity <= o[i].intensity + 1e-4);
                assert_eq!(w[i].color, o[i].color);
                kept_hue += 1;
                if w[i].intensity < o[i].intensity - 0.01 {
                    ducked += 1;
                }
            }
        }
        // the bars aren't touched by a wedge ping
        for i in 10..15 {
            assert_eq!(w[i], o[i]);
        }
    }
    assert!(zone_lit >= 12 && kept_hue > 20 && ducked > 10, "{zone_lit} {kept_hue} {ducked}");
}

#[test]
fn a_signature_group_gets_one_treatment_every_time() {
    let a = story();
    let mut p = params("club", fixture::offbeat_stabs(a, 3));
    p.ideas.boldness = 0.8; // two signatures
    let show = generate_with(a, &p);
    let rep = show.accents.as_ref().unwrap();
    assert_eq!(rep.groups.len(), 2, "{:?}", rep.groups.iter().map(|g| &g.why).collect::<Vec<_>>());
    assert_ne!(rep.groups[0].how, rep.groups[1].how);
    for g in &rep.groups {
        let cues: Vec<&Cue> = accent_cues(&show).into_iter().map(|x| x.1).filter(|c| fx_of(c).group == g.id && fx_of(c).shape == Shape::Ping).collect();
        assert_eq!(cues.len(), g.treated);
        assert!(g.treated >= 4);
        // one colour, and no more places than the sound has pitches (2 for the stab, 1 for the chop)
        let mut colours: Vec<_> = cues.iter().map(|c| (c.color.r, c.color.g, c.color.b, c.color.w, c.color.a)).collect();
        colours.sort();
        colours.dedup();
        assert_eq!(colours.len(), 1, "group {}: {colours:?}", g.id);
        let mut places: Vec<_> = cues.iter().map(|c| ((fx_of(c).lo * 100.0) as i32, (fx_of(c).hi * 100.0) as i32, (fx_of(c).y0 * 100.0) as i32)).collect();
        places.sort();
        places.dedup();
        assert!(places.len() <= if g.kind == "stab" { 2 } else { 1 }, "group {}: {places:?}", g.id);
        assert!(g.why.contains(&format!("×{}", g.treated)) && g.why.contains("from "), "{}", g.why);
    }
    assert!(rep.groups[0].why.starts_with("off-beat synth stab"), "{}", rep.groups[0].why);
    // a recurring sound that didn't make it isn't lit at random (one of its marks falls in a drop's hit)
    let mut p1 = p.clone();
    p1.ideas.boldness = 0.3;
    let one = generate_with(a, &p1);
    let r1 = one.accents.as_ref().unwrap();
    assert_eq!(r1.groups.len(), 1);
    assert!(r1.marks.iter().filter(|m| m.group == 1).all(|m| m.how.is_empty() && (m.skip == "not_signature" || m.skip == "marked")), "{:?}", r1.marks.iter().filter(|m| m.group == 1).map(|m| (&m.how, &m.skip)).collect::<Vec<_>>());
}

#[test]
fn density_is_capped_and_flashes_keep_their_distance() {
    let a = story();
    for (safe, gap) in [(false, MIN_FLASH_GAP_MS), (true, SAFE_FLASH_GAP_MS)] {
        for b in [0.0f32, 0.5, 1.0] {
            let mut p = params("club", fixture::dense(a));
            p.accents.safe = safe;
            p.ideas.boldness = b;
            let show = generate_with(a, &p);
            let rep = show.accents.as_ref().unwrap();
            assert_eq!(rep.safe, safe);
            assert_eq!(rep.flash_gap_ms, gap);
            let on = flash_onsets(&show);
            assert!(on.len() > 20, "{} flashes", on.len());
            for w in on.windows(2) {
                assert!(w[1] - w[0] >= gap - 1e-6, "safe {safe} b {b}: flashes {:.1} ms apart", w[1] - w[0]);
            }
            // never more than 8 a second (3 in safe mode), anywhere
            let max_per_s = if safe { 3 } else { 8 };
            for (i, t) in on.iter().enumerate() {
                let n = on[i..].iter().take_while(|x| **x < t + 1000.0).count();
                assert!(n <= max_per_s, "{n} flashes in a second at {t:.0} ms");
            }
            // per bar: the section's cap (energy 1 = the most any section allows)
            let bar_ms = 4.0 * show.ms_per_beat();
            let mut per_bar = std::collections::HashMap::new();
            for t in &on {
                *per_bar.entry(((t - show.meta.beat_offset_ms) / bar_ms).floor() as i64).or_insert(0usize) += 1;
            }
            let worst = per_bar.values().copied().max().unwrap();
            assert!(worst <= per_bar_cap(b, 1.0), "b {b}: {worst} in a bar, cap {}", per_bar_cap(b, 1.0));
            // most of a dense set is left alone, and the lane says why
            assert!(rep.treated * 2 < rep.total, "{} of {}", rep.treated, rep.total);
            assert!(rep.marks.iter().filter(|m| m.how.is_empty()).all(|m| !m.skip.is_empty()));
        }
    }
    assert!(per_bar_cap(0.0, 0.2) < per_bar_cap(1.0, 1.0));
}

#[test]
fn photosensitive_safe_softens_and_drops_the_stutter() {
    let a = story();
    let mut p = params("club", fixture::offbeat_stabs(a, 7));
    p.ideas.boldness = 1.0;
    let normal = generate_with(a, &p);
    p.accents.safe = true;
    let safe = generate_with(a, &p);
    let peak = |s: &Show| accent_cues(s).iter().filter(|(_, c)| fx_of(c).shape == Shape::Ping).map(|(_, c)| fx_of(c).peak).fold(0.0f32, f32::max);
    assert!(peak(&safe) <= 0.5 + 1e-6 && peak(&normal) > 0.8, "{} {}", peak(&safe), peak(&normal));
    for (_, c) in accent_cues(&safe) {
        let fx = fx_of(c);
        assert_ne!(fx.shape, Shape::Stutter);
        if fx.shape == Shape::Ping {
            assert!(fx.attack >= 0.3, "hard edge in safe mode");
            assert!(safe.dur_ms(c.end - c.start) >= 300.0 - 1e-6);
        }
    }
    // a stutter gate never runs faster than the flash limit
    for (_, c) in accent_cues(&normal).iter().filter(|(_, c)| fx_of(c).shape == Shape::Stutter) {
        assert!(fx_of(c).period as f64 * normal.ms_per_beat() >= MIN_FLASH_GAP_MS);
    }
    // the strobe limits of the show underneath are untouched: accents add no software strobe
    assert!(accent_cues(&normal).iter().all(|(_, c)| c.strobe.is_none()));
}

#[test]
fn a_silence_gap_is_truly_black_and_ends_on_time() {
    let a = story();
    let p = params("club", fixture::offbeat_stabs(a, 7));
    let show = generate_with(a, &p);
    let cs = CompiledShow::new(show.clone());
    let rep = show.accents.as_ref().unwrap();
    let gaps: Vec<_> = rep.marks.iter().filter(|m| m.how == "blackout").collect();
    assert!(!gaps.is_empty());
    for m in gaps {
        let len = show.dur_ms(m.dur);
        for f in [0.01, 0.3, 0.6, 0.99] {
            let l = sample_rig(&cs, &p, 10, 5, m.ms + f * len);
            assert!(l.iter().all(|x| x.intensity == 0.0), "light in the gap at +{:.0} ms", f * len);
        }
    }
}

#[test]
fn the_show_already_marked_moments_are_left_alone() {
    let a = story();
    let p = params("club", fixture::offbeat_stabs(a, 7));
    let show = generate_with(a, &p);
    let rep = show.accents.as_ref().unwrap();
    // the fixture puts an impact and a riser peak on each drop: the generator's own drop hit
    // already marks those
    let impacts: Vec<_> = rep.marks.iter().filter(|m| m.kind == "impact" || m.kind == "riser_peak").collect();
    assert!(!impacts.is_empty());
    assert!(impacts.iter().any(|m| m.skip == "marked"), "{:?}", impacts.iter().map(|m| (&m.how, &m.skip)).collect::<Vec<_>>());
    // weak / uncertain accents never light
    let mut set = fixture::stabs_only(a, 7);
    for x in &mut set.accents {
        x.confidence = 0.1;
    }
    let weak = generate_with(a, &params("club", set));
    assert!(weak.accents.is_none() && accent_cues(&weak).is_empty());
}

#[test]
fn one_offs_follow_the_budget() {
    let a = story();
    let set = fixture::offbeat_stabs(a, 7);
    let count = |b: f32| {
        let mut p = params("club", set.clone());
        p.ideas.boldness = b;
        let plan = select(a, &p, &set, &[]);
        plan.treated.iter().filter(|t| t.group.is_none() && t.treatment != Treatment::Blackout).count()
    };
    let (lo, hi) = (count(0.0), count(1.0));
    assert!(lo >= 1 && lo < hi, "{lo} {hi}");
    assert!(hi <= perform_lighting::accents::select::oneoff_budget(1.0, a.duration / 60.0));
}

fn main_venue() -> Venue {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
    venues::import(&b, "MAIN", "test").unwrap()
}

fn render_at(r: &mut Renderer, show: &Show, ms: f64) {
    let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: ms / 1000.0, rate: 1.0, volume: 1.0, bpm: show.meta.bpm, beat_offset: show.meta.beat_offset_ms / 1000.0, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
    r.render(&MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.5, published_at: 0.0 }, 0.0, &Settings { flash_limit: 0, ..Default::default() }); // (single moments, not a run)
}

/// DMX of one pixel bar's 16 cells (R, G, B).
fn bar_cells(r: &Renderer, fi: usize) -> Vec<[u8; 3]> {
    let f = &r.venue.fixtures[fi];
    let u = &r.universes.iter().find(|(n, _)| *n == f.universe).unwrap().1;
    let a = f.address as usize - 1;
    (0..16).map(|c| [u[a + 1 + 3 * c], u[a + 2 + 3 * c], u[a + 3 + 3 * c]]).collect()
}

#[test]
fn on_pixel_bars_a_dash_is_a_band_of_segments_over_the_pattern() {
    let a = story();
    let p = params("club", fixture::stabs_only(a, 7));
    let show = generate_with(a, &p);
    let mut q = p.clone();
    q.accents.on = false;
    let plain = generate_with(a, &q);
    let rep = show.accents.as_ref().unwrap();
    let v = pixel_bars_venue(&main_venue()).unwrap();
    let bars = v.resolve_group("bars");
    let mut r = Renderer::new(v.clone());
    let ps = Arc::new(r.prepare(show.clone()));
    r.decks[0] = Some(DeckShow { show: ps, gen: Some(1) });
    let mut r0 = Renderer::new(v);
    let ps0 = Arc::new(r0.prepare(plain.clone()));
    r0.decks[0] = Some(DeckShow { show: ps0, gen: Some(1) });
    let mut seen = 0;
    for m in rep.marks.iter().filter(|m| m.how == "bar_dash").take(24) {
        render_at(&mut r, &show, m.ms + 3.0);
        render_at(&mut r0, &plain, m.ms + 3.0);
        for &fi in &bars {
            let (with, without) = (bar_cells(&r, fi), bar_cells(&r0, fi));
            let sum = |c: &[u8; 3]| c[0] as i32 + c[1] as i32 + c[2] as i32;
            // the dash: the 4 segments that stand above the rest of their bar (including already-peak white segments that stay un-ducked)
            let brighter: Vec<usize> = (0..16).filter(|&k| {
                sum(&with[k]) > sum(&without[k]) + 60
                    || (sum(&without[k]) >= 680 && sum(&with[k]) >= sum(&without[k]) - 3)
            }).collect();
            // 4 neighbouring segments, the same on every bar; the rest only ducks
            assert_eq!(brighter.len(), 4, "{} ms bar {fi}: {brighter:?}\n{with:?}\n{without:?}\n{:?}", m.ms, rep.groups[0]);
            assert_eq!(brighter[3] - brighter[0], 3);
            for k in (0..16).filter(|k| !brighter.contains(k)) {
                assert!(sum(&with[k]) <= sum(&without[k]) + 3, "segment {k} outside the dash got brighter");
                // ducked, not black: the pattern underneath is still there (ignoring 1-bit u8 rounding at the floor)
                assert!(sum(&without[k]) <= 3 || sum(&with[k]) > 0, "segment {k} went black");
            }
        }
        // 1 ms before the accent: identical to the show without accents
        render_at(&mut r, &show, m.ms - 1.0);
        render_at(&mut r0, &plain, m.ms - 1.0);
        for &fi in &bars {
            assert_eq!(bar_cells(&r, fi), bar_cells(&r0, fi), "{} ms: bar {fi} differs before the accent", m.ms);
        }
        seen += 1;
    }
    assert!(seen >= 12);
}

#[test]
fn auto_picks_it_when_the_track_has_accents_and_explains() {
    let a = story();
    for st in STYLES {
        let mut p = GenParams::preset(st);
        p.ideas = IdeaParams::auto();
        p.accents.set = Some(fixture::offbeat_stabs(a, 7));
        // off by default (the user's choice): Auto never adds it on its own
        let plain = generate_with(a, &p);
        assert!(plain.accents.is_none() && accent_cues(&plain).is_empty(), "{st}: accent punctuation must be opt-in");
        // asked for with "+": picked, with its why
        p.ideas.with = vec![IDEA_ID.into()];
        let show = generate_with(a, &p);
        let ideas = show.ideas.as_ref().unwrap();
        let pick = ideas.picked.iter().find(|x| x.id == IDEA_ID).unwrap_or_else(|| panic!("{st}: not picked: {:?}", ideas.notes));
        assert!(!pick.signature, "a foundation: no dramatic budget");
        assert!(pick.why.contains("synth stab ×") && pick.why.contains(" from ") && pick.why.contains(" in "), "{}", pick.why);
        assert!(pick.why_ja.contains("シンセスタブ"), "{}", pick.why_ja);
        assert!(show.blocks.iter().any(|b| b.block == IDEA_ID));
        // the section's why names what it got
        assert!(show.sections.iter().any(|s| s.why.contains("accents: ")), "{st}");
        // dropped by the user: gone, and offered under "+"
        p.ideas.with = vec![];
        p.ideas.without = vec![IDEA_ID.into()];
        let without = generate_with(a, &p);
        assert!(without.accents.is_none() && accent_cues(&without).is_empty());
        // no accents for the track: never picked, never offered
        let mut p0 = GenParams::preset(st);
        p0.ideas = IdeaParams::auto();
        p0.accents.set = Some(AccentSet::default());
        let none = generate_with(a, &p0);
        let i0 = none.ideas.as_ref().unwrap();
        assert!(i0.picked.iter().chain(&i0.offer).all(|x| x.id != IDEA_ID));
        assert!(none.accents.is_none());
    }
}

#[test]
fn parity_without_accents_and_determinism() {
    let a = story();
    for st in STYLES {
        // manual params (what a JSON from before accents means): nothing changes, nothing is written
        // (`show.params` echoes the settings as given, accent settings included: compared without it)
        let bare = |mut s: Show| {
            s.params = None;
            serde_json::to_string(&s).unwrap()
        };
        let old = generate(a, st);
        assert!(old.accents.is_none());
        let s = bare(old);
        assert!(!s.contains("\"accents\"") && !s.contains("\"type\":\"accent\""), "{st}");
        // a set alone doesn't switch it on in manual mode
        let mut p = GenParams::preset(st);
        p.accents.set = Some(fixture::offbeat_stabs(a, 7));
        assert_eq!(bare(generate_with(a, &p)), s, "{st}");
        // "off" wins over everything
        p.accents.on = true;
        p.accents.mode = "off".into();
        assert_eq!(bare(generate_with(a, &p)), s, "{st}");
        // same input, same show; and it survives a JSON round trip
        p.accents.mode = "auto".into();
        let x = generate_with(a, &p);
        let y = generate_with(a, &p);
        assert_eq!(x, y);
        let back = Show::from_json(&x.to_json()).unwrap();
        let (ra, rb) = (back.accents.as_ref().unwrap(), x.accents.as_ref().unwrap());
        assert_eq!((ra.total, ra.treated, &ra.why, &ra.groups.len()), (rb.total, rb.treated, &rb.why, &rb.groups.len()));
        for (ma, mb) in ra.marks.iter().zip(&rb.marks) {
            assert!((ma.t - mb.t).abs() < 1e-9 && ma.how == mb.how && ma.skip == mb.skip);
        }
        assert_eq!(accent_cues(&back).len(), accent_cues(&x).len());
        // the params (with their set) round-trip through the JSON the app sends
        let (pp, err) = GenParams::parse(&serde_json::to_string(&p).unwrap());
        assert!(err.is_none(), "{err:?}");
        let z = generate_with(a, &pp);
        assert_eq!(accent_cues(&z).len(), accent_cues(&x).len());
        assert_eq!(z.accents.as_ref().unwrap().why, x.accents.as_ref().unwrap().why);
    }
}

#[test]
fn generation_stays_under_5_ms() {
    let a = story();
    let set = fixture::offbeat_stabs(a, 7);
    for (name, p) in [
        ("manual", params("club", set.clone())),
        ("auto", {
            let mut p = GenParams::preset("club");
            p.ideas = IdeaParams::auto();
            p.ideas.with = vec![IDEA_ID.into()];   // opt-in
            p.accents.set = Some(set.clone());
            p
        }),
        ("dense", params("club", fixture::dense(a))),
    ] {
        let mut times: Vec<f64> = (0..15)
            .map(|_| {
                let t = std::time::Instant::now();
                let s = generate_with(a, &p);
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                assert!(s.accents.is_some());
                ms
            })
            .collect();
        times.sort_by(|x, y| x.total_cmp(y));
        let median = times[times.len() / 2];
        eprintln!("accents generate ({name}): median {median:.2} ms, max {:.2} ms", times[times.len() - 1]);
        assert!(median < 5.0, "{name}: {median:.2} ms");
    }
}

#[test]
fn the_adapter_takes_the_analysis_schema_and_its_variations() {
    let s = AccentSet::from_json(
        r#"{"source":"analysis","accents":[
            {"t_ms":1500.5,"dur_ms":120,"kind":"synth_stab","strength":0.8,"confidence":0.9,"beat_phase":0.75,"offbeat":true,"band":"high","pitch_class":9,"group":3,"section_idx":1},
            {"t_ms":900,"dur_ms":80,"kind":"vocal_shout","strength":0.7,"confidence":0.8,"beat_phase":0.5,"offbeat":true,"band":"mid","group":null,"section_idx":0},
            {"t":4.0,"dur":0.5,"type":"silence_gap","salience":1.0,"conf":0.95,"phase":0.0,"band":3,"group_id":"-1"},
            {"t_ms":3000,"kind":"reverse_swell","dur_ms":0,"lead_ms":1000,"group":"B"},
            {"t_ms":3500,"kind":"bass_dropout","dur_ms":900,"band":"sub"},
            {"kind":"no time"}
        ],"summary":{"signature":[{"group":3,"kind":"synth_stab","label":"off-beat synth stab","count":48,"offbeat_share":0.92}]}}"#,
    )
    .unwrap();
    assert_eq!(s.accents.len(), 5);
    assert_eq!(s.accents.iter().map(|a| a.kind).collect::<Vec<_>>(), vec![Kind::Vocal, Kind::Stab, Kind::Swell, Kind::BassOut, Kind::Silence]);
    assert_eq!(s.accents[1].t_ms, 1500.5);
    assert_eq!(s.accents[1].pitch_class, Some(9));
    assert_eq!(s.accents[1].group, 3);
    assert_eq!(s.accents[0].group, -1);
    assert_eq!(s.accents[4].t_ms, 4000.0);
    assert_eq!(s.accents[4].dur_ms, 500.0);
    // a landing kind: `t_ms` is the landing, the lead-in runs before it; letter ids: "B" = 1
    assert_eq!((s.accents[2].moment_ms(), s.accents[2].lead_ms, s.accents[2].group), (3000.0, 1000.0, 1));
    assert_eq!(s.accents[3].band, perform_lighting::accents::Band::Low);
    // the group table: the summary's label, our own count
    assert_eq!(s.groups.len(), 2);
    assert_eq!((s.groups[1].id, s.groups[1].kind, s.groups[1].label.as_str(), s.groups[1].count), (3, Kind::Stab, "off-beat synth stab", 1));
    // a bare array works, and our own serialisation reads back the same
    let bare = AccentSet::from_json(r#"[{"t_ms":10,"kind":"impact"},{"t_ms":5,"kind":"tape_stop"}]"#).unwrap();
    assert_eq!(bare.accents.iter().map(|a| a.kind).collect::<Vec<_>>(), vec![Kind::TapeStop, Kind::Impact]);
    let again = AccentSet::from_json(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(again, s);
    for k in Kind::ALL {
        assert_eq!(Kind::parse(k.id()), k, "{}", k.id());
    }
}

/// The analysis layer's findings (ACCENTS.md): weak kinds need a confident marker, a crash is
/// discounted, and an ungrouped mid-band stab over a sung lead is probably a syllable.
#[test]
fn weak_kinds_and_sung_syllables_are_held_back() {
    use perform_lighting::accents::select::{Skip, WEAK_KIND_CONFIDENCE};
    let a = story();
    let mut set = fixture::offbeat_stabs(a, 7);
    let weak: Vec<usize> = (0..set.accents.len()).filter(|&i| perform_lighting::accents::select::weak_kind(set.accents[i].kind)).collect();
    assert!(!weak.is_empty());
    for &i in &weak {
        set.accents[i].confidence = WEAK_KIND_CONFIDENCE - 0.1;
    }
    let p = params("club", set.clone());
    let plan = select(a, &p, &set, &[]);
    for &i in &weak {
        assert_eq!(plan.skipped[i], Some(Skip::Weak), "{:?}", set.accents[i].kind);
        assert!(plan.treated.iter().all(|t| t.idx != i));
    }
    // a crash arrives with 0.6 of its confidence
    let doc = serde_json::json!({"accents": [{"t_ms": 1000.0, "kind": "crash", "confidence": 0.6, "strength": 1.0}, {"t_ms": 2000.0, "kind": "impact", "confidence": 0.6, "strength": 1.0}]});
    let s = AccentSet::from_json(&doc.to_string()).unwrap();
    assert!((s.accents[0].confidence - 0.36).abs() < 1e-6 && (s.accents[1].confidence - 0.6).abs() < 1e-6);

    // the same lone mid-band stab: lit in an instrumental section, held back under a solo lead
    let mut an = a.clone();
    let si = an.sections.iter().position(|s| s.energy >= 0.5).unwrap();
    let t = (an.sections[si].start + an.sections[si].end) * 500.0 + 137.0;
    let lone = serde_json::json!({"accents": [{"t_ms": t, "dur_ms": 150.0, "kind": "synth_stab", "confidence": 0.9, "strength": 0.5, "band": "mid"}]});
    let lone = AccentSet::from_json(&lone.to_string()).unwrap();
    while an.traits.len() <= si {
        an.traits.push(Default::default());
    }
    an.traits[si].lead_alone = false;
    an.traits[si].lead_score = 0.0;
    let p = params("club", lone.clone());
    assert_eq!(select(&an, &p, &lone, &[]).treated.len(), 1);
    an.traits[si].lead_alone = true;
    let plan = select(&an, &p, &lone, &[]);
    assert!(plan.treated.is_empty() && plan.skipped[0] == Some(Skip::Weak), "{:?}", plan.skipped);
}

#[test]
fn pixel_effects_off_keeps_every_bar_one_colour() {
    // The user turned Pixel effects off and still saw moves drawn along the bars' pixels
    // (motion centre-out / outside-in, BarMode::Along) and the motif's pixel patterns.
    let a = story();
    for st in STYLES {
        let mut p = GenParams::preset(st);
        p.ideas = IdeaParams::auto();
        p.movement = 0.9;
        p.spatial.pixel_fx = "off".into();
        let show = generate_with(a, &p);
        for t in &show.tracks {
            for c in &t.cues {
                match &c.effect {
                    Some(perform_lighting::show::Effect::Motion(m)) => {
                        assert_eq!(m.bars, perform_lighting::motion::BarMode::Across, "{st}: a move draws along the bar pixels with Pixel effects off")
                    }
                    Some(perform_lighting::show::Effect::Pixel(_)) => panic!("{st}: a pixel pattern with Pixel effects off"),
                    _ => {}
                }
            }
        }
    }
}
