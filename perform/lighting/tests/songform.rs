//! [songform2] Song form, round 2 (perform/SECTIONS_EVAL.md): the last chorus is the song's biggest peak, and a
//! show job says what it is doing and whether the section model listened.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use perform_lighting::analysis::{analyse_pcm_v3 as analyse_pcm, Analysis, AnalysisRequest};
use perform_lighting::generate::{generate_with, GenParams};
use perform_lighting::motif::{self, VarKind};
use perform_lighting::render::PreparedShow;
use perform_lighting::show::Look;
use perform_lighting::SectionKind;

fn story() -> &'static Analysis {
    static A: OnceLock<Analysis> = OnceLock::new();
    A.get_or_init(|| {
        let sr = 22050;
        let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
        analyse_pcm(&pcm, sr, bpm, off)
    })
}

/// A song: verse / chorus four times, the last chorus followed by a short tag at chorus level, on the story
/// track's grid (the audio under it does not matter to the variation grammar).
fn song(kinds: &[(SectionKind, usize)]) -> Analysis {
    let mut a = story().clone();
    let proto = a.sections[0].clone();
    a.sections.clear();
    let mut bar = 0usize;
    for &(kind, bars) in kinds {
        let (sb, eb) = (bar * 4, (bar + bars) * 4);
        let at = |b: usize| a.beat_offset + b as f64 * 60.0 / a.bpm;
        a.sections.push(summit_analysis::sections::Segment { kind, start: at(sb), end: at(eb), start_beat: sb, end_beat: eb, bars, energy: if kind == SectionKind::Chorus || kind == SectionKind::Drop { 0.9 } else { 0.5 }, reason: String::new(), cuts: vec![], ..proto.clone() });
        bar += bars;
    }
    assert!(bar * 4 <= a.beats.len(), "the song ({bar} bars) fits the story track ({} beats)", a.beats.len());
    a.traits.clear();
    a
}

use SectionKind::{Break, Chorus, Drop, Intro, Outro, Verse};

#[test]
fn the_last_chorus_is_the_biggest_peak() {
    // five choruses and a short tag: before, the third, fourth, fifth and the tag were all the top escalation
    let a = song(&[(Intro, 4), (Verse, 8), (Chorus, 8), (Verse, 8), (Chorus, 8), (Break, 4), (Chorus, 8), (Verse, 8), (Chorus, 8), (Verse, 8), (Chorus, 16), (Verse, 2), (Chorus, 4), (Outro, 4)]);
    assert_eq!(motif::song_climax(&a), Some(10), "the last chorus of 8 bars or more, not the 4-bar tag");
    let show = generate_with(&a, &GenParams::preset("club"));
    let v = &show.motif.as_ref().expect("motif").sections;
    let ch: Vec<usize> = (0..a.sections.len()).filter(|&i| a.sections[i].kind == Chorus).collect();
    for &i in &ch {
        if i == 10 {
            assert_eq!((v[i].kind, v[i].level), (VarKind::Escalated, 3), "{}", v[i].label);
            assert_eq!(v[i].intensity, (1.0, 1.0));
            assert!(v[i].label.contains("the song's biggest peak"), "{}", v[i].label);
        } else {
            assert!(v[i].level <= 2, "chorus at section {i} stays a step under the last one: {}", v[i].label);
            assert!((v[i].intensity.0 - motif::CHORUS_HOLD).abs() < 1e-6 && !v[i].label.contains("biggest"));
        }
    }
    // and it is the brightest on the rig: mean level over each chorus
    let venue = {
        let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/SoundSwitchVenues.bin")).unwrap();
        perform_lighting::pixels::venue::pixel_bars_venue(&perform_lighting::soundswitch::venues::import(&b, "MAIN", "songform").unwrap()).unwrap()
    };
    let ps = PreparedShow::new(show.clone(), &venue);
    let mut out = vec![Look::DARK; venue.fixtures.len()];
    let mut mean = |i: usize| -> f32 {
        let (s, e) = (a.sections[i].start * 1000.0, a.sections[i].end * 1000.0);
        let n = 400;
        (0..n)
            .map(|k| {
                let t = s + (k as f64 + 0.5) * (e - s) / n as f64;
                ps.eval(t, ps.compiled.beat_at(t), &mut out);
                out.iter().map(|l| l.intensity * l.color.iter().cloned().fold(0.0, f32::max)).sum::<f32>() / out.len() as f32
            })
            .sum::<f32>()
            / n as f32
    };
    let last = mean(10);
    assert!(last > 0.01, "the rig is lit in the last chorus ({last})");
    for &i in ch.iter().filter(|&&i| i != 10) {
        let m = mean(i);
        assert!(last > m * 1.05, "the last chorus {last:.3} against the chorus at section {i} {m:.3}");
    }
}

#[test]
fn two_choruses_and_club_drops() {
    // two choruses: the second is the peak, the first holds back
    let a = song(&[(Intro, 8), (Verse, 16), (Chorus, 8), (Verse, 16), (Chorus, 16), (Outro, 8)]);
    assert_eq!(motif::song_climax(&a), Some(4));
    let v = generate_with(&a, &GenParams::preset("club")).motif.unwrap().sections;
    assert!((v[2].intensity.0 - motif::CHORUS_HOLD).abs() < 1e-6 && v[4].intensity == (1.0, 1.0));
    // one chorus, or a club track's drops: nothing is held back, the drops escalate as before
    assert_eq!(motif::song_climax(&song(&[(Intro, 8), (Verse, 16), (Chorus, 8), (Outro, 8)])), None);
    let club = song(&[(Intro, 8), (Break, 8), (Drop, 16), (Break, 8), (Drop, 16), (Break, 8), (Drop, 16), (Outro, 16)]);
    assert_eq!(motif::song_climax(&club), None);
    let v = generate_with(&club, &GenParams::preset("club")).motif.unwrap().sections;
    assert_eq!([v[2].level, v[4].level, v[6].level], [0, 1, 3]);
    assert!([2, 4, 6].iter().all(|&i| v[i].intensity == (1.0, 1.0)));
}

/// A show job reports its stage ("stems", "model" while the section model works) and whether the model's view
/// went into the sections; a batch's first pass (`"bulk": true`) reports that the model would listen later.
#[test]
fn a_job_says_what_it_is_doing_and_whether_the_model_listened() {
    use summit_analysis::sections::segment::{set_algo, Algo};
    use summit_analysis::sections_ml::{self, Stems, Unavailable};
    let dir = std::env::temp_dir().join(format!("summit-light-songform-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::env::set_var("SUMMIT_LIGHTING_DIR", &dir);
    // the story track as a 16-bit stereo WAV in the scratch folder (long enough for a section analysis)
    let (sr, audio) = (22050u32, dir.join("story.wav"));
    let (pcm, bpm, _, _) = summit_analysis::dramaturgy::synth_story_track(sr);
    std::fs::create_dir_all(&dir).unwrap();
    let mut wav: Vec<u8> = Vec::with_capacity(44 + pcm.len() * 2);
    let data = (pcm.len() * 2) as u32;
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 1 | (2 << 16), sr, sr * 4, 4 | (16 << 16)] {
        wav.extend_from_slice(&v.to_le_bytes());
    }
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    wav.extend(pcm.iter().flat_map(|x| ((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
    std::fs::write(&audio, wav).unwrap();
    set_algo(Algo::Auto);
    let asked: Arc<Mutex<Vec<Stems>>> = Arc::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let (asked2, calls2) = (asked.clone(), calls.clone());
    sections_ml::set_provider(Some(Arc::new(move |_p, _pcm, allow| {
        asked2.lock().unwrap().push(allow);
        calls2.fetch_add(1, Ordering::SeqCst);
        if allow == Stems::Cached {
            return Err(Unavailable { why: "no prepared stems yet".into(), later: true });
        }
        sections_ml::stage("stems");
        std::thread::sleep(Duration::from_millis(120));
        sections_ml::stage("model");
        std::thread::sleep(Duration::from_millis(120));
        Err(Unavailable { why: "the test has no model".into(), later: false })
    })));
    let mut jobs = perform_lighting::jobs::Jobs::new();
    let run = |jobs: &mut perform_lighting::jobs::Jobs, style: &str| {
        let id = jobs.start(AnalysisRequest { track_id: "songform-job".into(), path: audio.display().to_string(), bpm, ..Default::default() }, style.into());
        let mut stages: Vec<String> = vec![];
        loop {
            let s = jobs.state(id).unwrap();
            if stages.last() != Some(&s.stage) {
                stages.push(s.stage.clone());
            }
            if s.done {
                return (s, stages);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    // the first pass of a batch: prepared stems only, and the job says the model would listen later
    let (s, stages) = run(&mut jobs, "{\"bulk\":true,\"style\":\"club\"}");
    assert_eq!(asked.lock().unwrap().last(), Some(&Stems::Cached));
    assert!(s.error.is_none() || s.error.as_deref().is_some_and(|e| !e.contains("panick")), "{:?}", s.error);
    assert!(!stages.iter().any(|x| x == "stems" || x == "model"), "{stages:?}");
    assert_eq!((s.model_used, s.model_pending), (Some(false), true), "{:?}", s.error);
    assert!(s.model_note.contains("no prepared stems yet"));
    // the listening pass: the job may separate, and shows the stages while the model works
    let (s, stages) = run(&mut jobs, "{\"style\":\"club\"}");
    assert_eq!(asked.lock().unwrap().last(), Some(&Stems::Separate));
    assert!(stages.iter().any(|x| x == "stems") && stages.iter().any(|x| x == "model"), "{stages:?}");
    assert_eq!((s.model_used, s.model_pending), (Some(false), false));
    sections_ml::set_provider(None);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}
