//! [buildfix] Before / after picture of one saved show around a section start: the audio's per-beat
//! level, the saved show's sections and Build effects, the show generated now (sections settled on
//! the audio), and what the rig shows at every 44 fps frame for both. Nothing is sent anywhere; the
//! new show is only held in memory. Set SUMMIT_LIGHTING_DIR to a scratch copy (venue + show).
//! `buildsync_figure <show.json> <venue> <entry_s> <out_timeline.svg> <out_frames.svg>`
use perform_lighting::analysis::{analyse_pcm, decode_file};
use perform_lighting::render::PreparedShow;
use perform_lighting::show::{Effect, Look, Show};
use perform_lighting::venue::Venue;
use std::fmt::Write;
use std::sync::atomic::AtomicBool;

fn rgb(l: &Look) -> String {
    let i = l.intensity.clamp(0.0, 1.0);
    let ch = |k: usize| ((((l.color[k] + l.color[3]) / 255.0).clamp(0.0, 1.0) * i).powf(0.6) * 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", ch(0), ch(1), ch(2))
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let before = Show::from_json(&std::fs::read_to_string(&a[1]).expect("show")).expect("show json");
    let venue = Venue::load(&a[2]).expect("venue");
    let entry: f64 = a[3].parse().unwrap();
    let cancel = AtomicBool::new(false);
    let (pcm, sr) = decode_file(std::path::Path::new(before.meta.track_path.as_deref().unwrap()), &|_| {}, &cancel).expect("decode");
    let mut an = analyse_pcm(&pcm, sr, before.meta.bpm, 0.0);
    drop(pcm);
    let raw = an.clone();
    an.track_id = "buildsync-figure".into(); // no hints: the analysis and the settle alone
    let sync = perform_lighting::dropsync::before_generate(&mut an);
    let params = before.params.as_ref().map(|p| p.to_string()).unwrap_or_else(|| before.meta.style.clone());
    let mut after = perform_lighting::generate::generate(&an, &params);
    after.sync = Some(sync.clone());
    for m in &sync.settled {
        eprintln!("settled {} after {}: {:.0} → {:.0} ms ({:+} beats)", m.kind, m.before, m.from_ms, m.ms, m.moved_beats);
    }
    let (t0, t1) = (entry - 10.0, entry + 6.0);
    let (w, left) = (1500.0, 150.0);
    let x = |t: f64| left + (t - t0) / (t1 - t0) * (w - left - 20.0);
    let mut s = String::new();
    let fps = 44.0;
    let nfix = venue.fixtures.len();
    let strip_h = (nfix as f64 * 5.0).max(60.0);
    let h = 150.0 + 2.0 * (70.0 + strip_h + 30.0) + 30.0;
    write!(s, r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{w}" font-family="Helvetica" font-size="12"><rect width="100%" height="100%" fill="#111"/>"##).unwrap();
    write!(s, r##"<text x="12" y="20" fill="#eee" font-size="14">{} — audio level per beat (low + loudness), entry at {:.3} s</text>"##, before.meta.track_path.as_deref().unwrap_or("").rsplit('/').next().unwrap_or("").replace('&', "&amp;"), entry).unwrap();
    // audio level
    let base = 130.0;
    for (b, t) in raw.beats.iter().enumerate() {
        if *t < t0 || *t >= t1 {
            continue;
        }
        let (lo, ld) = (raw.curves.low.get(b).copied().unwrap_or(0.0) as f64, raw.curves.loudness.get(b).copied().unwrap_or(0.0) as f64);
        let bw = (x(t + raw.beat_period()) - x(*t)) - 1.0;
        write!(s, r##"<rect x="{:.1}" y="{:.1}" width="{bw:.1}" height="{:.1}" fill="#5aa0ff"/><rect x="{:.1}" y="{:.1}" width="{bw:.1}" height="{:.1}" fill="#c8d8ff"/>"##, x(*t), base - 45.0 * lo, 45.0 * lo, x(*t), base - 45.0 * lo - 45.0 * ld, 45.0 * ld).unwrap();
    }
    write!(s, r##"<text x="12" y="100" fill="#aaa">audio: bass (blue)</text><text x="12" y="116" fill="#aaa">+ loudness (pale)</text>"##).unwrap();
    let mut y = 150.0;
    let col = |k: &str| match k {
        "build" => "#e0b000",
        "drop" => "#e03030",
        "chorus" => "#e06030",
        "verse" => "#4a8a4a",
        "break" => "#3a6aa0",
        "intro" | "outro" => "#555",
        _ => "#777",
    };
    let mut frames_svg = String::new();
    let fw = 1500.0;
    write!(frames_svg, r##"<svg xmlns="http://www.w3.org/2000/svg" width="{fw}" height="{fw}" data-h="{}" font-family="Helvetica" font-size="12"><rect width="100%" height="100%" fill="#111"/><text x="12" y="20" fill="#eee" font-size="14">The rig at the chorus entry ({entry:.3} s), every half beat from 2 beats before to 3 beats after. Each tile: one fixture per cell.</text>"##, 2.0 * 150.0 + 50.0).unwrap();
    for (row, (name, show)) in [("BEFORE (saved show)", &before), ("AFTER (generated now)", &after)].into_iter().enumerate() {
        write!(s, r##"<text x="12" y="{:.0}" fill="#eee" font-size="13">{name}</text>"##, y + 16.0).unwrap();
        for sec in &show.sections {
            let (a0, a1) = (show.to_ms(sec.start) / 1000.0, show.to_ms(sec.end) / 1000.0);
            if a1 <= t0 || a0 >= t1 {
                continue;
            }
            let (xa, xb) = (x(a0.max(t0)), x(a1.min(t1)));
            write!(s, r##"<rect x="{xa:.1}" y="{:.1}" width="{:.1}" height="22" fill="{}" stroke="#111"/><text x="{:.1}" y="{:.1}" fill="#fff">{} {:.2}s</text>"##, y + 24.0, xb - xa, col(sec.kind.as_str()), xa + 4.0, y + 39.0, sec.label, a0).unwrap();
        }
        write!(s, r##"<text x="12" y="{:.0}" fill="#aaa">sections</text><text x="12" y="{:.0}" fill="#aaa">build / strobe cues</text>"##, y + 39.0, y + 60.0).unwrap();
        for c in show.tracks.iter().flat_map(|t| &t.cues) {
            let (a0, a1) = (show.to_ms(c.start) / 1000.0, show.to_ms(c.end) / 1000.0);
            let is_build = matches!(c.effect, Some(Effect::Build(_)));
            if !(is_build || c.strobe.is_some()) || a1 <= t0 || a0 >= t1 {
                continue;
            }
            let (xa, xb) = (x(a0.max(t0)), x(a1.min(t1)));
            write!(s, r##"<rect x="{xa:.1}" y="{:.1}" width="{:.1}" height="{}" fill="{}" opacity="0.9"/>"##, y + if is_build { 50.0 } else { 60.0 }, (xb - xa).max(1.5), if is_build { 9 } else { 5 }, if is_build { "#ffd040" } else { "#ffffff" }).unwrap();
        }
        // the rig at every 44 fps frame
        let ps = PreparedShow::new(show.clone(), &venue);
        let mut out = vec![Look::DARK; nfix];
        let n = ((t1 - t0) * fps) as usize;
        let ys = y + 70.0;
        let ch = strip_h / nfix.max(1) as f64;
        for f in 0..n {
            let t = (t0 + f as f64 / fps) * 1000.0;
            ps.eval(t, ps.compiled.beat_at(t), &mut out);
            let xf = x(t / 1000.0);
            // runs of equal colour down the column keep the file small
            for (i, l) in out.iter().enumerate() {
                let c = rgb(l);
                if c != "#000000" {
                    write!(s, r##"<rect x="{xf:.1}" y="{:.1}" width="{:.2}" height="{:.2}" fill="{c}"/>"##, ys + i as f64 * ch, (w - left - 20.0) / n as f64 + 0.3, ch + 0.2).unwrap();
                }
            }
        }
        write!(s, r##"<text x="12" y="{:.0}" fill="#aaa">rig, 44 fps</text><text x="12" y="{:.0}" fill="#aaa">({nfix} fixtures)</text>"##, ys + 14.0, ys + 30.0).unwrap();
        // frames at the entry
        let fy = 40.0 + row as f64 * 150.0;
        write!(frames_svg, r##"<text x="12" y="{:.0}" fill="#eee" font-size="13">{name}</text>"##, fy + 14.0).unwrap();
        let mpb = 60.0 / raw.bpm;
        let cols = (nfix as f64).sqrt().ceil() as usize * 2;
        for k in 0..11 {
            let off = (k as f64 - 4.0) * 0.5;
            let t = (entry + off * mpb + 0.012) * 1000.0;
            ps.eval(t, ps.compiled.beat_at(t), &mut out);
            let (tx, ty, cell) = (20.0 + k as f64 * 134.0, fy + 24.0, 120.0 / cols as f64);
            write!(frames_svg, r##"<rect x="{tx}" y="{ty}" width="124" height="{:.0}" fill="#000" stroke="{}"/>"##, cell * (nfix as f64 / cols as f64).ceil() + 4.0, if off == 0.0 { "#fff" } else { "#444" }).unwrap();
            for (i, l) in out.iter().enumerate() {
                write!(frames_svg, r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="{}"/>"##, tx + 2.0 + (i % cols) as f64 * cell, ty + 2.0 + (i / cols) as f64 * cell, cell - 1.0, cell - 1.0, rgb(l)).unwrap();
            }
            let sec = show.sections.iter().find(|x| show.to_ms(x.start) <= t && t < show.to_ms(x.end)).map(|x| x.label.clone()).unwrap_or_default();
            write!(frames_svg, r##"<text x="{tx}" y="{:.0}" fill="{}">{:+.1} beat · {sec}</text>"##, fy + 118.0, if off == 0.0 { "#fff" } else { "#aaa" }, off).unwrap();
        }
        y += 70.0 + strip_h + 30.0;
    }
    // the entry line and a time axis
    write!(s, r##"<line x1="{0:.1}" y1="30" x2="{0:.1}" y2="{1}" stroke="#fff" stroke-dasharray="4 3"/><text x="{2:.1}" y="44" fill="#fff">music comes in {entry:.3} s</text>"##, x(entry), h - 24.0, x(entry) + 5.0).unwrap();
    let mut t = t0.ceil();
    while t < t1 {
        write!(s, r##"<text x="{:.1}" y="{}" fill="#888" text-anchor="middle">{t:.0}s</text>"##, x(t), h - 8.0).unwrap();
        t += 1.0;
    }
    s.push_str("</svg>");
    frames_svg.push_str("</svg>");
    std::fs::write(&a[4], s).unwrap();
    std::fs::write(&a[5], frames_svg).unwrap();
    // numbers for the report: what plays at the entry
    for (name, show) in [("before", &before), ("after", &after)] {
        let ms = entry * 1000.0;
        let sec = show.sections.iter().find(|x| show.to_ms(x.start) <= ms + 12.0 && ms + 12.0 < show.to_ms(x.end)).unwrap();
        let next = show.sections.iter().map(|x| show.to_ms(x.start)).filter(|x| *x >= ms - 30.0).fold(f64::MAX, f64::min);
        let over = show.tracks.iter().flat_map(|t| &t.cues).filter(|c| matches!(c.effect, Some(Effect::Build(_)))).map(|c| (show.to_ms(c.start), show.to_ms(c.end))).filter(|(s0, e0)| *s0 < ms + 2000.0 && *e0 > ms - 20000.0).collect::<Vec<_>>();
        println!("{name}: at the entry the show is in {:?} ({:.0}–{:.0} ms); next section start {:.0} ms = entry {:+.0} ms; Build effect cues near: {:?}", sec.label, show.to_ms(sec.start), show.to_ms(sec.end), next, next - ms, over);
    }
}
