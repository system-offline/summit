//! Accent Lab research tool (perform/ACCENTS.md). Not part of the app.
//!
//!   accents_lab mono <audio> <out.f32>       mono 22.05 kHz-ish f32le through Summit's decoder (+ prints the rate)
use std::io::Write;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("mono") => {
            let pcm = summit_analysis::decode_file(a[2].as_ref(), None).expect("decode");
            let ch = pcm.channels.max(1) as usize;
            let dec = if pcm.sample_rate >= 32000 { 2 } else { 1 };
            let n = pcm.samples.len() / ch;
            let mut out = Vec::with_capacity(n / dec * 4);
            let mut i = 0;
            while i + dec <= n {
                let mut s = 0f32;
                for f in i..i + dec {
                    for c in 0..ch {
                        s += pcm.samples[f * ch + c];
                    }
                }
                out.extend_from_slice(&(s / (ch * dec) as f32).to_le_bytes());
                i += dec;
            }
            std::fs::File::create(&a[3]).unwrap().write_all(&out).unwrap();
            println!("{}", pcm.sample_rate as f64 / dec as f64);
        }
        Some("run") => {
            // accents_lab run <audio> <bpm> <first_beat_s> [out.json]
            let pcm = summit_analysis::decode_file(a[2].as_ref(), None).expect("decode");
            let (bpm, fb): (f64, f64) = (a[3].parse().unwrap(), a[4].parse().unwrap());
            let per = 60.0 / bpm;
            let mut beats = vec![];
            let mut t = fb;
            while t < pcm.duration() {
                beats.push(t);
                t += per;
            }
            let t0 = std::time::Instant::now();
            let acc = summit_analysis::accents::analyse(&summit_analysis::accents::Input {
                pcm: pcm.view(),
                beats: &beats,
                downbeat: 0,
                beats_per_bar: 4,
                sections: &[],
                stems: None,
                grid: summit_analysis::accents::GridInfo { bpm, first_beat_ms: fb * 1000.0, beats_per_bar: 4, source: "active".into() },
            });
            eprintln!("{:.0} ms for {:.0} s; {} accents; {}", t0.elapsed().as_secs_f64() * 1000.0, pcm.duration(), acc.accents.len(), acc.summary.line);
            for s in &acc.summary.signature {
                eprintln!("  {} {} x{} off {:.2} pc {:?} phases {:?} {} conf {:.2}", s.group, s.kind, s.count, s.offbeat_share, s.pitch_class, s.phases, s.bar_pattern, s.confidence);
            }
            for x in acc.accents.iter().filter(|x| x.kind != "synth_stab" || std::env::var("ALL").is_ok()) {
                eprintln!("  {:8.3}s {:14} bar {:>3}.{} ph {:.2} dur {:5.0} str {:.2} conf {:.2} {} {} lead {:?}", x.t_ms / 1000.0, x.kind, (x.beat / 4.0).floor() as i64 + 1, (x.beat.floor() as i64).rem_euclid(4) + 1, x.beat_phase, x.dur_ms, x.strength, x.confidence, x.band, x.group.as_deref().unwrap_or("-"), x.lead_ms);
            }
            if let Some(o) = a.get(5) {
                std::fs::write(o, serde_json::to_vec(&acc).unwrap()).unwrap();
            }
        }
        Some("cands") => {
            // accents_lab cands <audio> <bpm> <first_beat_s> <t0> <t1>: the tonal onset candidates in a window
            use summit_analysis::accents::{feat, stab};
            let pcm = summit_analysis::decode_file(a[2].as_ref(), None).expect("decode");
            let (bpm, fb): (f64, f64) = (a[3].parse().unwrap(), a[4].parse().unwrap());
            let (t0, t1): (f64, f64) = (a[5].parse().unwrap(), a[6].parse().unwrap());
            let (mono, sr) = feat::downmix(&pcm.samples, pcm.channels as usize, pcm.sample_rate);
            let f = feat::features(&mono, sr);
            let r = stab::rise(&f);
            println!("     t   beat  ph    dur  tonal tnlty part  lvl  atk  cHz   pc share glide prom cover");
            for c in stab::candidates(&f, &r).iter().filter(|c| c.t >= t0 && c.t < t1) {
                let b = (c.t - fb) / (60.0 / bpm);
                println!(
                    "{:7.3} {:3}.{} {:.2} {:5.0} {:6.0} {:.2} {:4} {:4.0} {:4.1} {:5.0} {:>3} {:.2} {:.1} {:4.1} {:.2}",
                    c.t, (b / 4.0).floor() as i64 + 1, (b.floor() as i64).rem_euclid(4) + 1, b - b.floor(), c.dur * 1000.0, c.tonal, c.tonality, c.partials, c.level_db, c.attack_frames, c.centroid_hz,
                    c.pc.map(|p| p.to_string()).unwrap_or("-".into()), c.pc_share, c.glide, c.prominence, c.cover
                );
            }
        }
        Some("tmpl") => {
            // accents_lab tmpl <audio> t1 t2 …: the templates of the tonal candidates nearest those times
            use summit_analysis::accents::{feat, stab};
            let pcm = summit_analysis::decode_file(a[2].as_ref(), None).expect("decode");
            let (mono, sr) = feat::downmix(&pcm.samples, pcm.channels as usize, pcm.sample_rate);
            let f = feat::features(&mono, sr);
            let r = stab::rise(&f);
            let c = stab::candidates(&f, &r);
            let pick: Vec<&stab::Tonal> = a[3..].iter().map(|t| { let t: f64 = t.parse().unwrap(); c.iter().min_by(|x, y| (x.t - t).abs().partial_cmp(&(y.t - t).abs()).unwrap()).unwrap() }).collect();
            for p in &pick {
                let top: String = p.tmpl.iter().map(|&v| " .:-=+*#%@".as_bytes()[(v * 9.99).min(9.0) as usize] as char).collect();
                println!("{:8.3} {}", p.t, top);
            }
            for p in &pick {
                let row: Vec<String> = pick.iter().map(|q| format!("{:.2}", p.tmpl.iter().zip(&q.tmpl).map(|(x, y)| x * y).sum::<f32>())).collect();
                println!("{:8.3} {}", p.t, row.join(" "));
            }
        }
        _ => eprintln!("usage: accents_lab mono <audio> <out.f32>"),
    }
}
