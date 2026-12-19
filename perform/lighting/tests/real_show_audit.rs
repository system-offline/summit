//! Lighting UI agent: audit what a real saved show actually renders on the real venue, per beat and per
//! group, next to what the show's cues say (what the timeline lanes draw). Opt-in, read-only:
//!
//!   LIGHT_AUDIT_SHOW=<track id> [LIGHT_AUDIT_FROM=beat] [LIGHT_AUDIT_TO=beat] [LIGHT_AUDIT_BUILD_AT=beat]
//!   cargo test -p perform_lighting --test real_show_audit -- --nocapture
//!
//! Reads ~/summit/data/lighting/{venues/MAIN.json, shows/<id>.json} (or SUMMIT_LIGHTING_DIR).
use std::sync::Arc;

use perform_lighting::build::{BuildParams, BuildRelease};
use perform_lighting::live::{LiveCmd, Override, OverrideKind};
use perform_lighting::render::DeckShow;
use perform_lighting::show::Show;
use perform_lighting::venue::Venue;
use perform_lighting::{DeckInput, MixInput, Renderer, Settings};

fn env_f(k: &str) -> Option<f64> {
    std::env::var(k).ok().and_then(|v| v.parse().ok())
}

#[test]
fn audit() {
    let Ok(id) = std::env::var("LIGHT_AUDIT_SHOW") else { return };
    let base = std::env::var("SUMMIT_LIGHTING_DIR")
        .unwrap_or_else(|_| format!("{}/summit/data/lighting", std::env::var("HOME").unwrap()));
    let venue = Venue::from_json(&std::fs::read_to_string(format!("{base}/venues/MAIN.json")).unwrap()).unwrap();
    // LIGHT_AUDIT_REGEN=<style>: generate a fresh show from the cached analysis (what Regenerate makes now)
    let show = match std::env::var("LIGHT_AUDIT_REGEN") {
        Ok(style) => {
            let a: perform_lighting::analysis::Analysis = serde_json::from_str(&std::fs::read_to_string(format!("{base}/analysis/{id}.json")).unwrap()).unwrap();
            perform_lighting::generate::generate(&a, &style)
        }
        Err(_) => Show::from_json(&std::fs::read_to_string(format!("{base}/shows/{id}.json")).unwrap()).unwrap(),
    };
    let bpm = if show.meta.bpm > 0.0 { show.meta.bpm } else { 120.0 };
    let off = show.meta.beat_offset_ms / 1000.0;
    let spb = 60.0 / bpm;
    let from = env_f("LIGHT_AUDIT_FROM").unwrap_or(-4.0);
    let to = env_f("LIGHT_AUDIT_TO").unwrap_or_else(|| show.meta.duration_ms / 1000.0 / spb);
    let build_at = env_f("LIGHT_AUDIT_BUILD_AT");
    let beats = show.timebase == perform_lighting::show::Timebase::Beats;

    let mut r = Renderer::new(venue.clone());
    let ps = Arc::new(r.prepare(show.clone()));
    println!("show {id}: {} · {} · timebase {:?} · bpm {bpm} · has_build {}", show.meta.generator, show.meta.style, show.timebase, ps.has_build);
    r.decks[0] = Some(DeckShow { show: ps, gen: Some(1) });
    let s = Settings { autoloop: None, ..Default::default() };
    let groups: Vec<(String, Vec<usize>)> = venue
        .groups
        .iter()
        .map(|g| (g.name.clone(), g.fixtures.iter().filter_map(|fid| venue.fixtures.iter().position(|f| f.id == *fid)).collect()))
        .collect();

    // the cue each group's lane would draw at time x (show units): its colour, intensity, effect type
    let lane = |group: &str, x: f64| -> String {
        let mut out = vec![];
        for t in show.tracks.iter().filter(|t| t.group == group || t.group == "all") {
            for c in t.cues.iter().filter(|c| c.start <= x && x < c.end) {
                let eff = c.effect.as_ref().map(|e| format!("{:?}", e).split(|ch: char| ch == '(' || ch == ' ' || ch == '{').next().unwrap_or("").to_string());
                out.push(format!(
                    "{}:{:02x}{:02x}{:02x}@{:.2}{}{}",
                    &t.group[..1],
                    c.color.r,
                    c.color.g,
                    c.color.b,
                    c.intensity,
                    eff.map(|e| format!(" {e}")).unwrap_or_default(),
                    if c.strobe.is_some() { " STROBE" } else { "" }
                ));
            }
        }
        out.join(" | ")
    };

    let fps = 50.0;
    let t0 = off + from * spb;
    let n = (((to - from) * spb) * fps) as usize;
    let mut now = 100.0;
    let mut acc: Vec<(f64, Vec<[f64; 6]>)> = vec![]; // per frame, per group: int, r, g, b, white, dark
    let mut pressed = false;
    for k in 0..=n {
        let pos = t0 + k as f64 / fps;
        now += 1.0 / fps;
        let beat = (pos - off) / spb;
        if let Some(b) = build_at {
            if !pressed && beat >= b {
                pressed = true;
                let ov = Override::new("build", OverrideKind::Build { bars: 0, until_drop: false, manual: false, params: BuildParams { release: BuildRelease::Hit, ..Default::default() } });
                r.command(LiveCmd::Press(Override { latched: true, ..ov }), now);
                println!(">>> live Build pressed at beat {beat:.2}");
            }
        }
        let d = DeckInput { loaded: true, load_gen: 1, playing: true, position: pos, rate: 1.0, volume: 1.0, bpm, beat_offset: off, loop_start: f64::NAN, loop_end: f64::NAN, ..Default::default() };
        r.render(&MixInput { decks: perform_lighting::render::pad2([d, DeckInput::default()]), crossfader: 0.0, published_at: 0.0 }, now, &s);
        let mut per = vec![];
        for (_, idx) in &groups {
            let mut v = [0.0f64; 6];
            for &i in idx {
                let l = r.looks[i];
                let it = l.intensity as f64;
                let (cr, cg, cb) = (l.color[0] as f64, l.color[1] as f64, l.color[2] as f64);
                let mx = cr.max(cg).max(cb).max(1.0);
                let mn = cr.min(cg).min(cb) + l.color[3] as f64; // white emitter counts as white
                v[0] += it;
                v[1] += cr * it;
                v[2] += cg * it;
                v[3] += cb * it;
                v[4] += if it > 0.05 { (mn / mx).min(1.0) } else { 0.0 };
                v[5] += if it < 0.05 { 1.0 } else { 0.0 };
            }
            let nn = idx.len().max(1) as f64;
            for x in v.iter_mut() {
                *x /= nn;
            }
            per.push(v);
        }
        acc.push((beat, per));
    }
    // per-beat strip
    let mut b = from.floor();
    while b < to {
        let fr: Vec<&(f64, Vec<[f64; 6]>)> = acc.iter().filter(|(x, _)| *x >= b && *x < b + 1.0).collect();
        if fr.is_empty() {
            b += 1.0;
            continue;
        }
        let x_units = if beats { b + 0.5 } else { (off + (b + 0.5) * spb) * 1000.0 };
        let sec = show.sections.iter().find(|s| s.start <= x_units && x_units < s.end).map(|s| format!("{:?}", s.kind)).unwrap_or_default();
        let mut line = format!("b{:5.0} {:>6.1}s {:<6}", b, off + b * spb, &sec[..sec.len().min(6)]);
        for (gi, (gname, _)) in groups.iter().enumerate() {
            let m = |j: usize| fr.iter().map(|f| f.1[gi][j]).sum::<f64>() / fr.len() as f64;
            let ints: Vec<f64> = fr.iter().map(|f| f.1[gi][0]).collect();
            let flick = ints.windows(2).map(|w| (w[0] - w[1]).abs()).sum::<f64>() / ints.len().max(1) as f64;
            let it = m(0).max(1e-6);
            line += &format!(
                " | {} i{:.2} rgb {:3.0},{:3.0},{:3.0} wh{:.2} dk{:.2} fl{:.3} [lane {}]",
                &gname[..1],
                m(0),
                m(1) / it,
                m(2) / it,
                m(3) / it,
                m(4),
                m(5),
                flick,
                lane(gname, x_units)
            );
        }
        println!("{line}");
        b += 1.0;
    }
}
