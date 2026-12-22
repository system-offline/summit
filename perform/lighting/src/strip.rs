//! Lighting UI agent: a show's timeline as the renderer actually plays it. The timeline lanes draw this
//! (one row per fixture, colour × intensity over time), so what you see in the lanes is what the stage
//! does: chases, alternates, pixel patterns, builds, strobes and accents all included, nothing guessed
//! from cue base colours.

use std::sync::Arc;

use crate::render::DeckShow;
use crate::show::Show;
use crate::venue::Venue;
use crate::{DeckInput, MixInput, Renderer, Settings};

/// Rendered strip: `rows` fixtures (venue order) × `samples` frames at `fps`, starting at track time
/// `start_s`; `rgb[(row * samples + k) * 3 ..]` is the fixture's colour × intensity, 0..255.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Strip {
    pub fps: f64,
    pub start_s: f64,
    pub samples: usize,
    /// Fixture ids, one per row.
    pub fixtures: Vec<u32>,
    /// Venue groups → row indices.
    pub groups: Vec<(String, Vec<usize>)>,
    #[serde(skip)]
    pub rgb: Vec<u8>,
}

/// Render `show` on `venue` from its first beat to its end at `fps` (deck playing, no live layer).
pub fn render_strip(show: &Show, venue: &Venue, fps: f64) -> Strip {
    let fps = fps.clamp(1.0, 60.0);
    let mut r = Renderer::new(venue.clone());
    let bpm = if show.meta.bpm > 0.0 { show.meta.bpm } else { 120.0 };
    let off = show.meta.beat_offset_ms / 1000.0;
    let dur = if show.meta.duration_ms > 0.0 {
        show.meta.duration_ms / 1000.0
    } else {
        let ends = show.tracks.iter().flat_map(|t| t.cues.iter().map(|c| show.to_ms(c.end))).fold(0.0f64, f64::max);
        (ends / 1000.0).max(1.0)
    };
    let start_s = 0.0;
    let samples = ((dur - start_s) * fps).ceil().max(1.0) as usize;
    let ps = Arc::new(r.prepare(show.clone()));
    r.decks[0] = Some(DeckShow { show: ps, gen: Some(1) });
    let settings = Settings { autoloop: None, flash_limit: 0, ..Default::default() } /* the show as written */;
    let n = venue.fixtures.len();
    let mut rgb = vec![0u8; n * samples * 3];
    let mut now = 1000.0;
    for k in 0..samples {
        let pos = start_s + k as f64 / fps;
        now += 1.0 / fps;
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: pos, rate: 1.0, volume: 1.0, bpm, beat_offset: off, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        r.render(&MixInput { decks: crate::render::pad2([d, DeckInput::default()]), crossfader: 0.0, published_at: 0.0 }, now, &settings);
        for (f, l) in r.looks.iter().enumerate().take(n) {
            let i = l.intensity.clamp(0.0, 1.0);
            // white / amber / UV emitters show as white / amber / dim violet on screen
            let c = crate::schemes::appearance(&l.color);
            // (white + amber add up past full: scaled, not clipped, or warm white turns olive)
            let i = i * 255.0 / c[0].max(c[1]).max(c[2]).max(255.0);
            let o = (f * samples + k) * 3;
            for j in 0..3 {
                rgb[o + j] = (c[j] * i).round() as u8;
            }
        }
    }
    let groups = venue
        .groups
        .iter()
        .map(|g| (g.name.clone(), g.fixtures.iter().filter_map(|id| venue.fixtures.iter().position(|f| f.id == *id)).collect()))
        .collect();
    let _ = bpm;
    Strip { fps, start_s, samples, fixtures: venue.fixtures.iter().map(|f| f.id).collect(), groups, rgb }
}
