//! [downloads] How well does "do I already have this?" do on a real library? Run on a COPY of the database:
//!
//!     cargo run -p summit_core --release --example dl_match_eval -- /path/to/copy-of-summit-core.db
//!
//! Every library track is turned into the ways a service would list it (same fields; a SoundCloud-style
//! "Artist - Title [FREE DL]" upload by a channel; upper case without accents or a length), and into things
//! that are NOT the same track (another remix, an instrumental, another artist). Prints recall and false
//! "already have" rates. Read-only apart from opening the copy.
use summit_core::downloads::delta::library_index;
use summit_core::downloads::matching::{fold, Meta};
use summit_core::Db;

fn main() {
    let path = std::env::args().nth(1).expect("path to a COPY of summit-core.db");
    assert!(!path.ends_with("summit/data/summit-core.db"), "use a copy, not the real database");
    let db = Db::open(&path).unwrap();
    let idx = db.read(library_index).unwrap();
    let n = idx.tracks.len();
    let t0 = std::time::Instant::now();
    let mut pos = [0usize; 4];
    let mut pos_n = [0usize; 4];
    let mut neg = [0usize; 3];
    let mut neg_n = [0usize; 3];
    let mut misses: Vec<String> = Vec::new();
    let mut false_have: Vec<String> = Vec::new();
    for t in &idx.tracks {
        let m = &t.meta;
        if fold(&m.title).is_empty() {
            continue;
        }
        let known_artist = !fold(&m.artist).is_empty() && fold(&m.artist) != "unknown artist";
        let variants: [Option<Meta>; 4] = [
            Some(Meta { duration_ms: m.duration_ms.map(|d| d + 700), isrc: None, remixer: None, ..m.clone() }),
            known_artist.then(|| Meta { title: format!("{} - {} [FREE DL]", m.artist, m.title), artist: "Some Channel".into(), remixer: None, duration_ms: m.duration_ms.map(|d| d - 900), isrc: None }),
            Some(Meta { title: fold(&m.title).to_uppercase(), artist: fold(&m.artist).to_uppercase(), remixer: None, duration_ms: None, isrc: None }).filter(|_| known_artist && !m.title.contains(['(', '[', '-'])),
            Some(Meta { title: m.title.replace(" (Original Mix)", "").replace("feat.", "ft").replace(" & ", " and "), artist: m.artist.replace(", ", " & "), remixer: None, duration_ms: m.duration_ms, isrc: None }),
        ];
        for (k, v) in variants.iter().enumerate() {
            let Some(v) = v else { continue };
            pos_n[k] += 1;
            let found = idx.find(v);
            // the track itself, or a duplicate of it that is at least as good a match
            let ok = found.iter().take_while(|f| f.why.strong).any(|f| f.track_id == t.id) || found.first().map(|f| f.why.strong && f.why.confidence >= 0.9).unwrap_or(false);
            if ok {
                pos[k] += 1;
            } else if misses.len() < 40 {
                misses.push(format!("[{k}] {} — {}  ⇐  {} — {}  ({:?})", v.artist, v.title, m.artist, m.title, found.first().map(|f| (f.why.confidence, f.why.artist, f.why.duration, f.why.version))));
            }
        }
        let negatives: [Meta; 3] = [
            Meta { title: format!("{} (Zyxwv Qponm Remix)", m.title), duration_ms: m.duration_ms.map(|d| d + 45_000), isrc: None, remixer: None, ..m.clone() },
            Meta { title: format!("{} (Instrumental)", m.title), isrc: None, remixer: None, ..m.clone() },
            Meta { artist: "Zyxwv Qponm".into(), title: m.title.clone(), remixer: None, duration_ms: m.duration_ms.map(|d| d + 20_000), isrc: None },
        ];
        for (k, v) in negatives.iter().enumerate() {
            // an instrumental probe of an instrumental is the same track: skip
            if k == 1 && fold(&m.title).contains("instrumental") {
                continue;
            }
            if k == 2 && (!known_artist || m.title.contains(" - ")) {
                continue;
            }
            neg_n[k] += 1;
            if let Some(f) = idx.find(v).into_iter().find(|f| f.why.strong) {
                neg[k] += 1;
                if false_have.len() < 40 {
                    false_have.push(format!("[{k}] {} — {}  ⇒  {} — {}  ({:?})", v.artist, v.title, f.artist, f.title, (f.why.confidence, f.why.artist, f.why.duration, f.why.version)));
                }
            }
        }
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let total: usize = pos_n.iter().sum::<usize>() + neg_n.iter().sum::<usize>();
    println!("{n} library tracks, {total} lookups in {ms:.0} ms ({:.3} ms each)", ms / total as f64);
    let names = ["same fields, length ±0.7 s", "\"Artist - Title [FREE DL]\" by a channel", "UPPER CASE, no accents, no length", "feat./&/Original Mix respelled"];
    for k in 0..4 {
        println!("  found      {:>5} / {:<5} {:>6.2}%   {}", pos[k], pos_n[k], 100.0 * pos[k] as f64 / pos_n[k].max(1) as f64, names[k]);
    }
    let names = ["another remix (+45 s)", "the instrumental", "same title, another artist (+20 s)"];
    for k in 0..3 {
        println!("  false have {:>5} / {:<5} {:>6.2}%   {}", neg[k], neg_n[k], 100.0 * neg[k] as f64 / neg_n[k].max(1) as f64, names[k]);
    }
    println!("\nmisses (first {}):", misses.len());
    for m in &misses {
        println!("  {m}");
    }
    println!("\nfalse \"already have\" (first {}):", false_have.len());
    for m in &false_have {
        println!("  {m}");
    }
}
