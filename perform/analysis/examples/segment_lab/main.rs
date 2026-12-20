//! The dsp4 segmenter's lab: print, plot and self-check section breakdowns on real music
//! (perform/SECTIONS_EVAL.md). Files are only decoded (read-only).
//!
//!   cargo run --release -p summit_analysis --example segment_lab -- show  LIST.tsv
//!   cargo run --release -p summit_analysis --example segment_lab -- plot  LIST.tsv OUTDIR
//!   cargo run --release -p summit_analysis --example segment_lab -- check LIST.tsv [OUT.tsv] [--stability]
//!   cargo run --release -p summit_analysis --example segment_lab -- pair  LIST.tsv ID_A ID_B
//!
//! LIST.tsv: `id<TAB>genre<TAB>path<TAB>bpm<TAB>first_downbeat_ms<TAB>title` per line (the analysed grid).

use std::fmt::Write as _;
use std::path::Path;

use summit_analysis::decode::decode_file;
use summit_analysis::sections::{analyse_with, Analysis, SectionKind};
use summit_analysis::segment::{self, Algo, Options};
use summit_analysis::Pcm;

mod check;

#[derive(Clone)]
pub struct Row {
    pub id: String,
    pub genre: String,
    pub path: String,
    pub bpm: f64,
    pub first: f64,
    pub title: String,
}

fn rows(list: &str) -> Vec<Row> {
    std::fs::read_to_string(list)
        .expect("list")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            Row {
                id: f[0].into(),
                genre: f.get(1).unwrap_or(&"").to_string(),
                path: f.get(2).unwrap_or(&"").to_string(),
                bpm: f.get(3).and_then(|s| s.parse().ok()).unwrap_or(f64::NAN),
                first: f.get(4).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0) / 1000.0,
                title: f.get(5).unwrap_or(&"").to_string(),
            }
        })
        .collect()
}

pub fn run(pcm: &Pcm, r: &Row, algo: Algo) -> Analysis {
    analyse_with(&pcm.samples, pcm.channels as usize, pcm.sample_rate, r.bpm, r.first, r.bpm.is_finite(), &Options { algo: Some(algo), vocals: None, ..Default::default() })
}

fn print(a: &Analysis) {
    for (i, s) in a.sections.iter().enumerate() {
        let b = a.boundaries.iter().find(|b| b.beat == s.start_beat);
        let info = a.segmenter.as_ref().and_then(|r| r.sections.get(i));
        println!(
            "  {:>6.1}-{:>6.1}s {:<10} {:>3} bars {} {}  {}{}",
            s.start,
            s.end,
            info.map_or(s.kind.as_str(), |x| x.function.as_str()),
            s.bars,
            info.map_or(String::new(), |x| format!("[{} conf {:.0}% voc {:.0}%]", x.group, x.confidence * 100.0, x.vocal * 100.0)),
            b.map_or(String::new(), |b| format!("b{:.0}%", b.confidence * 100.0)),
            s.reason,
            b.map_or(String::new(), |b| format!(" | {}", b.why)),
        );
    }
    if let Some(r) = &a.segmenter {
        println!("  form: {:?} ({})", r.form, r.form_why);
        println!("  self-check {:.0}%, plausibility {:.0}% ({}); vocals {} {:.0}%; segmenter {:.1} ms + vocals {:.0} ms; total {:.0} ms", r.self_check * 100.0, r.plausibility * 100.0, r.plausibility_why, r.vocal_source, r.vocal_coverage * 100.0, r.elapsed_ms, r.vocals_ms, a.elapsed_ms);
    }
}

fn colour(kind: &str) -> &'static str {
    match kind {
        "intro" => "#9aa0a6",
        "verse" => "#4c8bf5",
        "interlude" => "#8fb4f8",
        "pre_chorus" => "#f5a623",
        "build" => "#f57c00",
        "chorus" => "#e0408a",
        "drop" => "#d93025",
        "break" => "#12a4a4",
        "bridge" => "#8e5bd6",
        "solo" => "#b388ff",
        "outro" => "#5f6368",
        _ => "#cccccc",
    }
}

fn strip(svg: &mut String, a: &Analysis, y: f64, h: f64, x0: f64, w: f64, title: &str) {
    let dur = a.duration.max(1.0);
    let _ = write!(svg, r##"<text x="{x0}" y="{}" font-size="13" fill="#222">{title}</text>"##, y - 5.0);
    for (i, s) in a.sections.iter().enumerate() {
        let name = a.segmenter.as_ref().and_then(|r| r.sections.get(i)).map_or(s.kind.as_str(), |x| x.function.as_str());
        let (xa, xb) = (x0 + w * s.start / dur, x0 + w * s.end / dur);
        let _ = write!(svg, r##"<rect x="{xa:.1}" y="{y}" width="{:.1}" height="{h}" fill="{}" stroke="#fff" stroke-width="1.5"/>"##, xb - xa, colour(name));
        let conf = a.segmenter.as_ref().and_then(|r| r.sections.get(i)).map_or(String::new(), |x| format!(" {:.0}%", x.confidence * 100.0));
        let _ = write!(svg, r##"<text x="{:.1}" y="{}" font-size="11" fill="#fff">{}{}</text>"##, xa + 3.0, y + 14.0, name.replace('_', "-"), conf);
        let _ = write!(svg, r##"<text x="{:.1}" y="{}" font-size="10" fill="#fff">{}b {}:{:02}</text>"##, xa + 3.0, y + 28.0, s.bars, (s.start / 60.0) as u32, (s.start % 60.0) as u32);
    }
}

fn plot(a3: &Analysis, a4: &Analysis, d: &segment::Debug, title: &str) -> String {
    let (x0, w) = (60.0, 1500.0);
    let n = d.bars.len();
    let dur = a4.duration.max(1.0);
    let ssm = 1040.0;
    let height = x0 + w + 30.0;
    let mut s = String::new();
    let _ = write!(s, r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {0} {height}" width="{0}" height="{height}" font-family="Helvetica, Arial, sans-serif"><rect width="100%" height="100%" fill="#fff"/>"##, x0 + w + 30.0);
    let _ = write!(s, r##"<text x="{x0}" y="24" font-size="17" fill="#111">{}</text>"##, title.replace('&', "&amp;").replace('<', "&lt;"));
    if let Some(r) = &a4.segmenter {
        let _ = write!(s, r##"<text x="{x0}" y="42" font-size="12" fill="#444">dsp4: {:?} form ({:+.2}); self-check {:.0}%; plausibility {:.0}% ({}); vocals: {} {:.0}%</text>"##, r.form, r.form_score, r.self_check * 100.0, r.plausibility * 100.0, r.plausibility_why, r.vocal_source, r.vocal_coverage * 100.0);
    }
    strip(&mut s, a3, 70.0, 34.0, x0, w, "before: sections v3");
    strip(&mut s, a4, 130.0, 34.0, x0, w, "after: dsp4 (label, self-check confidence; bars, start)");
    // curves
    let bx = |j: usize| x0 + w * d.bars[j] / dur;
    let mut curve = |v: &[f32], y: f64, h: f64, col: &str, name: &str, fill: bool| {
        let mut p = String::new();
        for j in 0..n {
            let xe = if j + 1 < n { bx(j + 1) } else { x0 + w };
            let yy = y + h - h * v[j].clamp(0.0, 1.0) as f64;
            let _ = write!(p, "{:.1},{:.1} {:.1},{:.1} ", bx(j), yy, xe, yy);
        }
        if fill {
            let _ = write!(s, r##"<polygon points="{:.1},{:.1} {p}{:.1},{:.1}" fill="{col}" opacity="0.55"/>"##, x0, y + h, x0 + w, y + h);
        } else {
            let _ = write!(s, r##"<polyline points="{p}" fill="none" stroke="{col}" stroke-width="1.6"/>"##);
        }
        let _ = write!(s, r##"<text x="4" y="{}" font-size="11" fill="{col}">{name}</text>"##, y + h * 0.6 + if name == "bass" || name == "repeat" { 13.0 } else { 0.0 });
    };
    curve(&d.e, 185.0, 60.0, "#222222", "energy", false);
    curve(&d.l, 185.0, 60.0, "#d93025", "bass", false);
    curve(&d.h, 255.0, 45.0, "#f5a623", "highs", false);
    curve(&d.voc, 310.0, 45.0, "#1a73e8", "voice", true);
    curve(&d.kick4, 365.0, 35.0, "#188038", "kick4", false);
    let tot: Vec<f32> = d.evidence.iter().take(n).map(|e| e[0] / 1.2).collect();
    let rep: Vec<f32> = d.evidence.iter().take(n).map(|e| e[7]).collect();
    curve(&tot, 410.0, 70.0, "#6a1b9a", "evidence", true);
    curve(&rep, 410.0, 70.0, "#00897b", "repeat", false);
    // dsp4 boundaries through the curves; 8-bar ticks
    for b in &a4.boundaries {
        let x = x0 + w * b.time / dur;
        let _ = write!(s, r##"<line x1="{x:.1}" y1="165" x2="{x:.1}" y2="480" stroke="#000" stroke-width="{:.1}" stroke-dasharray="3,3" opacity="0.6"/>"##, 0.5 + 1.5 * b.confidence);
    }
    for j in (0..n).step_by(8) {
        let _ = write!(s, r##"<text x="{:.1}" y="494" font-size="9" fill="#666">{j}</text>"##, bx(j));
    }
    let _ = write!(s, r##"<text x="4" y="494" font-size="9" fill="#666">bar</text>"##);
    // self-similarity: harmony above the diagonal, timbre below
    let c = ssm / n.max(1) as f64;
    let y0 = 515.0;
    for i in 0..n {
        for j in 0..n {
            let v = if j >= i { d.sc[i * n + j] } else { d.st[i * n + j] };
            let g = (255.0 * (1.0 - v.clamp(0.0, 1.0))) as u8;
            let _ = write!(s, r##"<rect x="{:.1}" y="{:.1}" width="{:.2}" height="{:.2}" fill="rgb({g},{g},{g})"/>"##, x0 + j as f64 * c, y0 + i as f64 * c, c + 0.3, c + 0.3);
        }
    }
    for b in &a4.boundaries {
        let p = b.bar as f64 * c;
        let _ = write!(s, r##"<line x1="{:.1}" y1="{y0}" x2="{:.1}" y2="{}" stroke="#e0408a" stroke-width="0.7"/><line x1="{x0}" y1="{:.1}" x2="{}" y2="{:.1}" stroke="#e0408a" stroke-width="0.7"/>"##, x0 + p, x0 + p, y0 + ssm, y0 + p, x0 + ssm, y0 + p);
    }
    let _ = write!(s, r##"<text x="{}" y="{}" font-size="11" fill="#444">self-similarity (bar × bar): harmony above the diagonal,</text><text x="{0}" y="{2}" font-size="11" fill="#444">timbre + energy below; lines = dsp4 section starts</text>"##, x0 + ssm + 20.0, y0 + 14.0, y0 + 28.0);
    // the section list as text beside the matrix
    let mut y = y0 + 54.0;
    for (i, sec) in a4.sections.iter().enumerate() {
        let info = a4.segmenter.as_ref().and_then(|r| r.sections.get(i));
        let line = format!("{}:{:04.1}  {:<10} {:>3} bars  {}  {}", (sec.start / 60.0) as u32, sec.start % 60.0, info.map_or("", |x| x.function.as_str()), sec.bars, info.map_or(String::new(), |x| format!("group {} · {:.0}%", x.group, x.confidence * 100.0)), sec.reason);
        let line: String = line.chars().take(72).collect();
        let _ = write!(s, r##"<text x="{}" y="{y}" font-size="10" fill="#222" font-family="Menlo, monospace">{}</text>"##, x0 + ssm + 20.0, line.replace('&', "&amp;").replace('<', "&lt;"));
        y += 15.0;
    }
    s.push_str("</svg>");
    s
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(String::as_str).unwrap_or("show");
    let list = rows(args.get(2).expect("LIST.tsv"));
    match cmd {
        "show" => {
            for r in &list {
                let Ok(pcm) = decode_file(Path::new(&r.path), None) else {
                    println!("## {} {}: can't decode", r.id, r.title);
                    continue;
                };
                println!("## {} {} [{}] ({:.1} bpm)", r.id, r.title, r.genre, r.bpm);
                println!(" v3:");
                print(&run(&pcm, r, Algo::V3));
                println!(" dsp4:");
                print(&run(&pcm, r, Algo::Dsp4));
            }
        }
        "plot" => {
            let out = args.get(3).expect("OUTDIR");
            std::fs::create_dir_all(out).expect("outdir");
            segment::set_debug(true);
            for r in &list {
                let Ok(pcm) = decode_file(Path::new(&r.path), None) else { continue };
                let a3 = run(&pcm, r, Algo::V3);
                let a4 = run(&pcm, r, Algo::Dsp4);
                let Some(d) = segment::take_debug() else { continue };
                let svg = plot(&a3, &a4, &d, &format!("{} · {} [{}] {:.1} BPM", r.id, r.title, r.genre, r.bpm));
                let p = Path::new(out).join(format!("{}.svg", r.id));
                std::fs::write(&p, svg).expect("write");
                println!("{}", p.display());
            }
        }
        // per-bar internals and dsp4's sections as JSON (OUTDIR/<id>.json), for offline feature studies
        "bars" => {
            let out = args.get(3).expect("OUTDIR");
            std::fs::create_dir_all(out).expect("outdir");
            segment::set_debug(true);
            for r in &list {
                let Ok(pcm) = decode_file(Path::new(&r.path), None) else { continue };
                let a4 = run(&pcm, r, Algo::Dsp4);
                let Some(d) = segment::take_debug() else { continue };
                let secs: Vec<serde_json::Value> = a4
                    .sections
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        let info = a4.segmenter.as_ref().and_then(|x| x.sections.get(i));
                        serde_json::json!({"start": s.start, "end": s.end, "bars": s.bars, "kind": s.kind.as_str(), "function": info.map(|x| x.function.as_str()), "group": info.map(|x| x.group.clone()), "why": s.reason})
                    })
                    .collect();
                let doc = serde_json::json!({"id": r.id, "title": r.title, "genre": r.genre, "bpm": a4.bpm, "bars": d.bars, "e": d.e, "l": d.l, "h": d.h, "voc": d.voc, "kick4": d.kick4, "flux": d.flux, "bands": d.bands, "sections": secs,
                    "form": a4.segmenter.as_ref().map(|x| format!("{:?}", x.form)), "form_score": a4.segmenter.as_ref().map(|x| x.form_score)});
                std::fs::write(Path::new(out).join(format!("{}.json", r.id)), serde_json::to_string(&doc).unwrap()).expect("write");
            }
        }
        // the bar line the analysis picks when it is given the tempo and any beat, against the list's downbeat
        "phase" => {
            for r in &list {
                let Ok(pcm) = decode_file(Path::new(&r.path), None) else { continue };
                let a = analyse_with(&pcm.samples, pcm.channels as usize, pcm.sample_rate, r.bpm, r.first, false, &Options { algo: Some(Algo::V3), ..Default::default() });
                let period = 60.0 / a.bpm;
                let off = a.bars.first().map_or(f64::NAN, |b| ((b - r.first) / period).rem_euclid(4.0));
                println!("{}\t{}\t{:.2}\t{}", r.id, r.genre, off, r.title);
            }
        }
        "check" => check::run(&list, &args[3..]),
        _ => eprintln!("unknown command {cmd}"),
    }
    let _ = SectionKind::Intro;
}
