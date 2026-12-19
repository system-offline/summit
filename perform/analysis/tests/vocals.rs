//! Vocal regions (perform/VOCALS.md) on synthetic signals: a sung-like tone (harmonics, vibrato, syllable
//! envelope) against drums; the collision seam; JSON round trip.

use summit_analysis::vocals::{self, DeckVocals, VocalKind, VocalSource, VocalSpan, Vocals};
use summit_analysis::PcmView;

pub const SR: u32 = 44100;

/// A voice-like tone: f0 220 Hz with ±0.6 semitone vibrato at 5.5 Hz, 10 decaying harmonics, a slow
/// syllable envelope (≈1.5 notes / s).
fn voice(t: f64, phase: &mut f64) -> f32 {
    let f0 = 220.0 * 2f64.powf(0.6 / 12.0 * (2.0 * std::f64::consts::PI * 5.5 * t).sin());
    *phase += f0 / SR as f64;
    let env = 0.55 + 0.45 * (2.0 * std::f64::consts::PI * 0.75 * t).sin().abs();
    let mut s = 0.0;
    for h in 1..=10 {
        s += (2.0 * std::f64::consts::PI * h as f64 * *phase).sin() * 0.7f64.powi(h - 1);
    }
    (0.25 * env * s) as f32
}

/// Four-on-the-floor kick at 120 bpm plus off-beat noise hats.
fn drums(t: f64, seed: &mut u32) -> f32 {
    let beat = 0.5;
    let tk = t % beat;
    let kick = (2.0 * std::f64::consts::PI * (50.0 * tk + 60.0 * (1.0 - (-tk * 30.0).exp()) / 30.0)).sin() * (-tk * 12.0).exp();
    let th = (t + beat / 2.0) % beat;
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    let noise = (*seed >> 8) as f64 / (1u32 << 24) as f64 * 2.0 - 1.0;
    let hat = noise * (-th * 60.0).exp() * 0.3;
    (0.6 * kick + hat) as f32
}

/// Stereo interleaved: drums for `dur` s (scaled by `drum_gain`), the voice inside `voice_spans`.
fn render(dur: f64, drum_gain: f32, voice_spans: &[(f64, f64)]) -> Vec<f32> {
    let n = (dur * SR as f64) as usize;
    let mut out = Vec::with_capacity(n * 2);
    let (mut ph, mut seed) = (0.0, 1u32);
    for i in 0..n {
        let t = i as f64 / SR as f64;
        let mut s = drum_gain * drums(t, &mut seed);
        if voice_spans.iter().any(|&(a, b)| t >= a && t < b) {
            s += voice(t, &mut ph);
        }
        out.push(s);
        out.push(s);
    }
    out
}

fn view(s: &[f32]) -> PcmView<'_> {
    PcmView { sample_rate: SR, channels: 2, samples: s }
}

#[test]
fn stem_finds_the_voice_not_the_drum_bleed() {
    // a vocal stem: the voice 4–10 s and 16–19 s, drum bleed at −40 dB throughout
    let stem = render(24.0, 0.01, &[(4.0, 10.0), (16.0, 19.0)]);
    let v = vocals::detect_stem(view(&stem), Some(-6.0));
    assert_eq!(v.source, VocalSource::Stem);
    assert_eq!(v.spans.len(), 2, "{:?}", v.spans);
    for (s, (a, b)) in v.spans.iter().zip([(4.0, 10.0), (16.0, 19.0)]) {
        assert!((s.start_ms / 1000.0 - a).abs() < 0.4, "{s:?}");
        assert!((s.end_ms / 1000.0 - b).abs() < 0.5, "{s:?}");
        assert_eq!(s.kind, VocalKind::Lead, "{s:?}");
        assert!(s.confidence > 0.6 && s.source == VocalSource::Stem, "{s:?}");
    }
    assert!(v.elapsed_ms < 500.0);
}

#[test]
fn stem_with_drums_only_is_empty() {
    // an instrumental track's vocal stem: nothing but bleed
    let stem = render(20.0, 0.01, &[]);
    let v = vocals::detect_stem(view(&stem), Some(-40.0));
    assert!(v.spans.is_empty(), "{:?}", v.spans);
    assert_eq!(v.coverage, 0.0);
}

#[test]
fn mix_guess_skips_drums_and_is_capped() {
    // drums alone: no vocal guessed
    let mix = render(20.0, 1.0, &[]);
    let v = vocals::detect_mix(view(&mix), false);
    assert_eq!(v.source, VocalSource::Mix);
    let cov: f64 = v.spans.iter().map(|s| s.end_ms - s.start_ms).sum::<f64>() / 20_000.0;
    assert!(cov < 0.1, "drums read as vocals: {:?}", v.spans);
    // drums + voice: whatever is found is a capped-confidence guess, mostly inside the voice
    let mix = render(30.0, 1.0, &[(8.0, 20.0)]);
    let v = vocals::detect_mix(view(&mix), true);
    for s in &v.spans {
        assert!(s.confidence <= 0.9 && s.source == VocalSource::Mix);
        assert!(s.kind == VocalKind::Rap || s.kind == VocalKind::Backing, "rap hint → rap: {s:?}");
    }
    let inside: f64 = v.spans.iter().map(|s| (s.end_ms.min(20_000.0) - s.start_ms.max(8_000.0)).max(0.0)).sum();
    let total: f64 = v.spans.iter().map(|s| s.end_ms - s.start_ms).sum();
    assert!(total == 0.0 || inside / total > 0.7, "{:?}", v.spans);
}

#[test]
fn kinds_from_span_stats() {
    use vocals::{classify, SpanStats};
    let sung = SpanStats { dur_s: 6.0, voiced: 0.9, voiced_run_s: 0.5, syllables_hz: 1.2, level_db: -2.0, pitch_hold: 0.5 };
    let rap = SpanStats { dur_s: 6.0, voiced: 0.6, voiced_run_s: 0.1, syllables_hz: 4.2, level_db: -2.0, pitch_hold: 0.1 };
    let talk = SpanStats { dur_s: 6.0, voiced: 0.35, voiced_run_s: 0.08, syllables_hz: 2.0, level_db: -3.0, pitch_hold: 0.0 };
    let quiet = SpanStats { level_db: -14.0, ..sung };
    assert_eq!(classify(&sung, false, None), VocalKind::Lead);
    assert_eq!(classify(&rap, false, None), VocalKind::Rap);
    assert_eq!(classify(&talk, false, None), VocalKind::Spoken);
    assert_eq!(classify(&quiet, false, None), VocalKind::Backing);
    assert_eq!(classify(&sung, true, None), VocalKind::Backing, "a chop");
    // borderline syllable rate follows the track
    let mid = SpanStats { syllables_hz: 2.6, voiced: 0.7, ..rap };
    assert_eq!(classify(&mid, false, Some(true)), VocalKind::Rap);
    assert_eq!(classify(&mid, false, Some(false)), VocalKind::Lead);
}

fn span(a: f64, b: f64, kind: VocalKind, c: f32) -> VocalSpan {
    VocalSpan { start_ms: a * 1000.0, end_ms: b * 1000.0, kind, confidence: c, source: VocalSource::Stem }
}

#[test]
fn collisions_in_the_next_bars() {
    // deck A at 10 s, plain rate; deck B at 60 s, playing 2 % fast
    let a = [span(12.0, 20.0, VocalKind::Lead, 1.0), span(40.0, 50.0, VocalKind::Lead, 1.0)];
    let b = [span(55.0, 63.0, VocalKind::Rap, 0.9), span(66.0, 70.0, VocalKind::Backing, 0.8), span(61.0, 62.0, VocalKind::Lead, 0.3)];
    let horizon = vocals::bars_to_seconds(8.0, 128.0, 4); // 15 s
    assert!((horizon - 15.0).abs() < 1e-9);
    let c = vocals::collisions(DeckVocals { spans: &a, position_s: 10.0, rate: 1.0 }, DeckVocals { spans: &b, position_s: 60.0, rate: 1.02 }, horizon, 0.5);
    // A's lead (2–10 s from now) meets B's rap (now – 2.94 s) and B's backing (5.88–9.80 s); the 0.3 lead is ignored
    assert_eq!(c.len(), 2, "{c:?}");
    assert!((c[0].start_s - 2.0).abs() < 1e-6 && (c[0].end_s - 3.0 / 1.02).abs() < 1e-6, "{:?}", c[0]);
    assert_eq!((c[0].a_kind, c[0].b_kind), (VocalKind::Lead, VocalKind::Rap));
    assert!((c[0].a_track_s.0 - 12.0).abs() < 1e-6 && (c[0].b_track_s.1 - 63.0).abs() < 1e-6);
    assert!((c[0].severity - 0.9).abs() < 1e-6);
    assert_eq!(c[1].b_kind, VocalKind::Backing);
    assert!(c[1].severity < c[0].severity);
    // nothing past the horizon: A's second lead (30 s away) is out of 8 bars
    assert!(c.iter().all(|x| x.end_s <= horizon + 1e-9));
    // no overlap → nothing
    assert!(vocals::collisions(DeckVocals { spans: &a[1..], position_s: 0.0, rate: 1.0 }, DeckVocals { spans: &b, position_s: 0.0, rate: 1.0 }, 30.0, 0.0).is_empty());
}

#[test]
fn json_round_trip() {
    let v = Vocals {
        version: vocals::VOCALS_VERSION,
        source: VocalSource::Mix,
        duration_ms: 1000.0,
        spans: vec![span(0.1, 0.5, VocalKind::Spoken, 0.7)],
        coverage: 0.4,
        elapsed_ms: 3.0,
        detector: "x".into(),
    };
    let j = serde_json::to_string(&v).unwrap();
    assert!(j.contains("\"kind\":\"spoken\"") && j.contains("\"source\":\"stem\"") && j.contains("\"source\":\"mix\""));
    assert_eq!(serde_json::from_str::<Vocals>(&j).unwrap(), v);
}
