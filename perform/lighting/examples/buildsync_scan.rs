//! [buildfix] Library scan: for every saved generated show, does a section start (above all the
//! end of a build) sit on the beat the music's level steps? Each track is decoded (read-only) and
//! analysed afresh; the saved show (before), the new analysis' sections (v3) and the settled
//! sections (after) are each measured with `buildsync::entry_offsets` on the fresh curves.
//! Writes nothing but the TSV given. `buildsync_scan <shows dir> <out.tsv> [threads] [limit]`
use perform_lighting::analysis::{analyse_pcm, decode_file};
use perform_lighting::buildsync;
use perform_lighting::show::{Show, Timebase};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let threads: usize = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(4).clamp(1, 4);
    let limit: usize = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(usize::MAX);
    // a directory of saved shows, or a TSV of tracks (`uid<TAB>bpm<TAB>path`: no saved show, the
    // "v3" and "settled" stages only: what a show generated now would get)
    let tracks = std::path::Path::new(&a[1]).is_file();
    let mut files: Vec<std::path::PathBuf> = if tracks {
        std::fs::read_to_string(&a[1]).expect("list").lines().map(std::path::PathBuf::from).collect()
    } else {
        std::fs::read_dir(&a[1]).expect("dir").flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect()
    };
    files.sort();
    files.truncate(limit);
    let queue = Arc::new(Mutex::new(files));
    let rows = Arc::new(Mutex::new(Vec::<String>::new()));
    let hs: Vec<_> = (0..threads)
        .map(|_| {
            let (queue, rows) = (queue.clone(), rows.clone());
            std::thread::spawn(move || loop {
                let Some(f) = queue.lock().unwrap().pop() else { break };
                let show = if tracks {
                    let line = f.to_string_lossy().to_string();
                    let c: Vec<&str> = line.splitn(3, '\t').collect();
                    if c.len() < 3 {
                        continue;
                    }
                    let mut s = Show::new(perform_lighting::show::ShowMeta { track_id: c[0].into(), bpm: c[1].parse().unwrap_or(0.0), track_path: Some(c[2].into()), generator: "summit-autoscript".into(), ..Default::default() });
                    s.timebase = Timebase::Beats;
                    Ok(s)
                } else {
                    std::fs::read_to_string(&f).map_err(|e| e.to_string()).and_then(|s| Show::from_json(&s))
                };
                let Ok(show) = show else { continue };
                if tracks && show.meta.bpm <= 0.0 {
                    continue;
                }
                if !tracks && (show.timebase != Timebase::Beats || show.sections.is_empty() || show.meta.generator != "summit-autoscript") {
                    continue;
                }
                let cancel = AtomicBool::new(false);
                let Ok((pcm, sr)) = decode_file(std::path::Path::new(show.meta.track_path.as_deref().unwrap_or("")), &|_| {}, &cancel) else {
                    rows.lock().unwrap().push(format!("{}\tnofile", show.meta.track_id));
                    continue;
                };
                let mut an = analyse_pcm(&pcm, sr, show.meta.bpm, 0.0);
                drop(pcm);
                let mut out = vec![];
                let mut emit = |stage: &str, s: &Show, an: &perform_lighting::analysis::Analysis| {
                    let builds = s.sections.windows(2).filter(|w| w[0].kind == perform_lighting::show::SectionKind::Build).count();
                    out.push(format!("{}\t{stage}\tsections\t{}\t{builds}\t{}", s.meta.track_id, s.sections.len(), s.meta.track_path.as_deref().unwrap_or("").rsplit('/').next().unwrap_or("")));
                    for e in buildsync::entry_offsets(s, an) {
                        out.push(format!("{}\t{stage}\tentry\t{}\t{}\t{}\t{:.0}\t{:.0}\t{:+.2}\t{:+.2}", s.meta.track_id, e.label, e.kind, e.before, e.ms, e.audio_ms, e.off_beats, e.step));
                    }
                };
                if !tracks {
                    emit("saved", &show, &an);
                }
                // the sections as a show (only the section list matters here)
                let as_show = |an: &perform_lighting::analysis::Analysis| {
                    let mut s = show.clone();
                    s.meta.bpm = an.bpm;
                    s.meta.beat_offset_ms = an.beat_offset_ms;
                    s.sections = an
                        .sections
                        .iter()
                        .map(|x| perform_lighting::show::Section { start: x.start_beat as f64 - an.downbeat_phase as f64, end: x.end_beat as f64 - an.downbeat_phase as f64, kind: x.kind, label: x.kind.as_str().into(), energy: x.energy, why: String::new() })
                        .collect();
                    s
                };
                emit("v3", &as_show(&an), &an);
                let moved = buildsync::settle(&mut an, &[]);
                emit("settled", &as_show(&an), &an);
                for m in moved {
                    out.push(format!("{}\tmove\t{}\t{}\t{:.0}\t{:.0}\t{:+.0}", show.meta.track_id, m.kind, m.before, m.from_ms, m.ms, m.moved_beats));
                }
                rows.lock().unwrap().extend(out);
            })
        })
        .collect();
    for h in hs {
        let _ = h.join();
    }
    let mut r = rows.lock().unwrap().clone();
    r.sort();
    std::fs::write(&a[2], r.join("\n") + "\n").expect("write");
    println!("{} rows → {}", r.len(), a[2]);
}
