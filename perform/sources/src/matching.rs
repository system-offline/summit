//! Title clean-up and match scoring, shared by every service and by the inbox.
//!
//! SoundCloud titles are free text ("PREMIERE: Artist - Title (Someone Remix) [FREE DL]"); stores have tidy
//! artist / title / mix fields. `clean_title` turns the former into the latter; `score` says how alike two tracks
//! are (0…1) and why. The app's "is this already in my library" check can use `key` / `score` too.

use unicode_normalization::UnicodeNormalization;

use crate::model::{FindQuery, StoreMatch};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CleanTitle {
    /// The artist, when the title had an "Artist - Title" shape.
    pub artist: Option<String>,
    /// Title without decorations and without the mix part.
    pub title: String,
    pub mix_name: Option<String>,
}

/// Bracketed bits that are promotion, not part of the title.
const NOISE: [&str; 22] = [
    "free download", "free dl", "freedownload", "free", "out now", "premiere", "exclusive", "preview", "clip", "snippet", "official audio", "official video",
    "buy = free dl", "buy = free download", "download", "full stream", "forthcoming", "unreleased", "master", "mastered", "hq", "click buy for free download",
];

/// Words that mark a bracket as a mix name.
const MIX_WORDS: [&str; 18] =
    ["remix", "mix", "edit", "rework", "bootleg", "flip", "version", "dub", "vip", "refix", "re-edit", "mashup", "remaster", "remastered", "instrumental", "extended", "original", "live"];

fn is_noise(inner: &str) -> bool {
    let l = fold(inner);
    if l.is_empty() {
        return true;
    }
    NOISE.iter().any(|n| l == *n || l.starts_with(&format!("{n} ")) || l.ends_with(&format!(" {n}")))
        // catalogue numbers: [ABC123], [XYZ 045]
        || (l.len() <= 10 && l.chars().any(|c| c.is_ascii_digit()) && l.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ') && l.chars().filter(|c| c.is_ascii_alphabetic()).count() >= 2 && !l.contains("mix"))
}

fn is_mix(inner: &str) -> bool {
    let l = fold(inner);
    l.split(' ').any(|w| MIX_WORDS.contains(&w))
}

/// Lowercase, strip accents and punctuation, collapse spaces: the form things are compared in.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfkd() {
        if unicode_normalization::char::is_combining_mark(c) {
            continue;
        }
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if c == '&' {
            out.push_str(" and ");
        } else if c == '\'' || c == '’' {
            // don't → dont
        } else {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Split the bracketed segments off a title: (plain text, [(inner text)]).
fn brackets(s: &str) -> (String, Vec<String>) {
    let mut plain = String::new();
    let mut inner = Vec::new();
    let mut depth = 0usize;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '(' | '[' | '{' | '【' => {
                if depth > 0 {
                    cur.push(c);
                }
                depth += 1;
            }
            ')' | ']' | '}' | '】' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    inner.push(std::mem::take(&mut cur).trim().to_string());
                    plain.push(' ');
                } else {
                    cur.push(c);
                }
            }
            _ if depth > 0 => cur.push(c),
            _ => plain.push(c),
        }
    }
    if depth > 0 && !cur.trim().is_empty() {
        inner.push(cur.trim().to_string());
    }
    (plain.split_whitespace().collect::<Vec<_>>().join(" "), inner)
}

/// Tidy a free-text title. `uploader` is who posted it (used to tell "Artist - Title" from "Title - Subtitle").
pub fn clean_title(raw: &str, uploader: Option<&str>) -> CleanTitle {
    let mut s = raw.trim().to_string();
    // "PREMIERE: …", "Premiere | …", "FREE DL: …"
    for prefix in ["premiere", "exclusive premiere", "free download", "free dl", "out now", "preview"] {
        let l = s.to_lowercase();
        if l.starts_with(prefix) {
            let rest = s[prefix.len()..].trim_start();
            if let Some(r) = rest.strip_prefix([':', '|', '-', '–', '—']) {
                s = r.trim().to_string();
            }
        }
    }
    let (plain, inner) = brackets(&s);
    let mut mix_name = None;
    let mut keep = Vec::new();
    for b in inner {
        if is_noise(&b) {
            continue;
        }
        if mix_name.is_none() && is_mix(&b) {
            mix_name = Some(b);
        } else {
            keep.push(b);
        }
    }
    // "Artist - Title" (also en/em dashes). Only the first separator splits.
    let mut artist = None;
    let mut title = plain.clone();
    for sep in [" - ", " – ", " — ", " -- "] {
        if let Some((a, t)) = plain.split_once(sep) {
            let (a, t) = (a.trim(), t.trim());
            // "Title - Someone Remix" is a title and a mix, not an artist and a title.
            let title_and_mix = mix_name.is_none() && is_mix(t) && !t.contains(sep);
            if !a.is_empty() && !t.is_empty() && !title_and_mix {
                // "Title - Subtitle" posted by the artist themself stays a title only when the left part is not
                // a plausible artist: we accept the split unless the uploader's name is the right-hand side.
                let up = uploader.map(fold).unwrap_or_default();
                if !up.is_empty() && fold(t) == up && fold(a) != up {
                    artist = Some(t.to_string());
                    title = a.to_string();
                } else {
                    artist = Some(a.to_string());
                    title = t.to_string();
                }
            }
            break;
        }
    }
    // Trailing promo without brackets: "Title FREE DOWNLOAD", "Title - Out Now".
    loop {
        let l = title.to_lowercase();
        let cut = ["free download", "free dl", "out now", "[free", "(free"].iter().filter_map(|n| l.rfind(n).filter(|i| *i > 0 && i + n.len() == l.trim_end().len())).min();
        match cut {
            Some(i) => title = title[..i].trim_end_matches([' ', '-', '–', '|', '/', '*']).to_string(),
            None => break,
        }
    }
    // A mix name without brackets: "Title - Someone Remix".
    if mix_name.is_none() {
        for sep in [" - ", " – "] {
            if let Some((t, m)) = title.rsplit_once(sep) {
                if is_mix(m) && !t.trim().is_empty() {
                    mix_name = Some(m.trim().to_string());
                    title = t.trim().to_string();
                    break;
                }
            }
        }
    }
    for k in keep {
        // Features and other meaningful brackets stay in the title.
        title = format!("{title} ({k})");
    }
    if title.trim().is_empty() {
        title = raw.trim().to_string();
    }
    CleanTitle { artist, title: title.trim().to_string(), mix_name }
}

/// "Original Mix" and friends say nothing: two tracks that differ only by them are the same.
pub fn mix_is_plain(mix: &str) -> bool {
    matches!(fold(mix).as_str(), "" | "original mix" | "original" | "original version")
}

/// A comparison key: folded "artist|title|mix". Equal keys are the same track for practical purposes.
pub fn key(artist: &str, title: &str, mix: Option<&str>) -> String {
    let c = clean_title(title, None);
    let mix = mix.map(str::to_string).or(c.mix_name).filter(|m| !mix_is_plain(m)).map(|m| fold(&m)).unwrap_or_default();
    format!("{}|{}|{}", fold(&primary_artist_text(artist)), fold(&strip_feat(&c.title)), mix)
}

fn strip_feat(title: &str) -> String {
    let l = title.to_lowercase();
    for m in [" feat. ", " feat ", " ft. ", " ft ", " featuring ", "(feat. ", "(ft. ", "(feat ", "(featuring "] {
        if let Some(i) = l.find(m) {
            return title[..i].trim().to_string();
        }
    }
    title.to_string()
}

fn primary_artist_text(a: &str) -> String {
    a.to_string()
}

/// Artists as a set of names: "A, B & C feat. D" → [a, b, c, d].
pub fn artist_set(a: &str) -> Vec<String> {
    let mut s = format!(" {} ", a);
    for sep in [" feat. ", " feat ", " ft. ", " ft ", " featuring ", " x ", " X ", " vs. ", " vs ", " with ", " and ", " & ", ";", " b2b ", " B2B ", " pres. ", " presents "] {
        s = s.replace(sep, ",");
    }
    let mut v: Vec<String> = s.split(',').map(fold).filter(|x| !x.is_empty()).collect();
    v.sort();
    v.dedup();
    v
}

/// Token-set similarity 0…1 (Dice coefficient over words, with a containment bonus).
pub fn similarity(a: &str, b: &str) -> f32 {
    let (fa, fb) = (fold(a), fold(b));
    if fa.is_empty() || fb.is_empty() {
        return 0.0;
    }
    if fa == fb {
        return 1.0;
    }
    let ta: Vec<&str> = fa.split(' ').collect();
    let tb: Vec<&str> = fb.split(' ').collect();
    let common = ta.iter().filter(|w| tb.contains(w)).count() as f32;
    let dice = 2.0 * common / (ta.len() + tb.len()) as f32;
    // One wholly inside the other ("Strobe" vs "Strobe Club Edit") is close, but not equal.
    let contained = common as usize == ta.len().min(tb.len());
    let d = if contained { dice.max(0.8) } else { dice };
    // Typos / joined words: fall back on character bigrams.
    d.max(bigram(&fa, &fb) * 0.95)
}

fn bigram(a: &str, b: &str) -> f32 {
    let grams = |s: &str| -> Vec<(char, char)> {
        let c: Vec<char> = s.chars().filter(|c| *c != ' ').collect();
        c.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let (ga, mut gb) = (grams(a), grams(b));
    if ga.is_empty() || gb.is_empty() {
        return 0.0;
    }
    let total = (ga.len() + gb.len()) as f32;
    let mut hit = 0.0;
    for g in ga {
        if let Some(i) = gb.iter().position(|x| *x == g) {
            gb.swap_remove(i);
            hit += 1.0;
        }
    }
    2.0 * hit / total
}

fn artist_similarity(a: &str, b: &str) -> f32 {
    let (sa, sb) = (artist_set(a), artist_set(b));
    if sa.is_empty() || sb.is_empty() {
        return 0.0;
    }
    // Best pairing of each name on the shorter side.
    let (short, long) = if sa.len() <= sb.len() { (&sa, &sb) } else { (&sb, &sa) };
    let mut sum = 0.0;
    for x in short {
        sum += long.iter().map(|y| similarity(x, y)).fold(0.0, f32::max);
    }
    let cover = sum / short.len() as f32;
    // Missing collaborators cost a little.
    cover * (0.85 + 0.15 * short.len() as f32 / long.len() as f32)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    pub score: f32,
    pub reasons: Vec<String>,
}

/// One side of a comparison.
#[derive(Debug, Clone, Default)]
pub struct Candidate<'a> {
    pub artist: &'a str,
    pub title: &'a str,
    pub mix_name: Option<&'a str>,
    pub duration_ms: Option<u64>,
    pub isrc: Option<&'a str>,
}

/// How alike the wanted track and a candidate are.
pub fn score(want: &FindQuery, c: &Candidate) -> Score {
    let mut reasons = Vec::new();
    if let (Some(a), Some(b)) = (want.isrc.as_deref(), c.isrc) {
        if !a.is_empty() && a.replace('-', "").eq_ignore_ascii_case(&b.replace('-', "")) {
            return Score { score: 1.0, reasons: vec!["same ISRC".into()] };
        }
    }
    // Both sides through the same clean-up, so a mix name inside either title is found.
    let w = clean_title(&want.title, None);
    let k = clean_title(c.title, None);
    let w_mix = want.mix_name.clone().or(w.mix_name).filter(|m| !mix_is_plain(m));
    let k_mix = c.mix_name.map(str::to_string).or(k.mix_name).filter(|m| !mix_is_plain(m));
    let w_title = strip_feat(&w.title);
    let k_title = strip_feat(&k.title);

    let t = similarity(&w_title, &k_title);
    reasons.push(if t >= 0.95 { "same title".into() } else if t >= 0.7 { "similar title".into() } else { "different title".to_string() });

    // A remixer may be credited as an artist on one side; compare artists with and without that.
    let mut a = artist_similarity(&want.artist, c.artist);
    if a < 0.6 {
        // The store may list the title's featured artist, or the remixer, among the artists.
        let both = format!("{}, {}", c.artist, k_mix.clone().unwrap_or_default());
        a = a.max(artist_similarity(&want.artist, &both) * 0.9);
    }
    reasons.push(if a >= 0.9 { "same artist".into() } else if a >= 0.6 { "similar artist".into() } else { "different artist".to_string() });

    let m = match (&w_mix, &k_mix) {
        (None, None) => 1.0,
        (Some(x), Some(y)) => {
            let s = similarity(x, y);
            if s >= 0.8 {
                reasons.push("same mix".into());
            } else {
                reasons.push(format!("different mix ({y})"));
            }
            s
        }
        (None, Some(y)) => {
            reasons.push(format!("a different version ({y})"));
            0.25
        }
        (Some(x), None) => {
            reasons.push(format!("not the {x}"));
            0.25
        }
    };

    let d = match (want.duration_ms, c.duration_ms) {
        (Some(x), Some(y)) if x > 0 && y > 0 => {
            let diff = (x as i64 - y as i64).abs() as f32 / 1000.0;
            if diff <= 2.5 {
                reasons.push("same length".into());
                1.0
            } else {
                let longer = if y > x { "longer" } else { "shorter" };
                reasons.push(format!("{:.0} s {longer}", diff));
                // Extended vs radio cuts differ by minutes; a few seconds is a different master / silence.
                (1.0 - (diff - 2.5) / 30.0).clamp(0.0, 0.9)
            }
        }
        _ => 0.6,
    };

    // Title and artist carry it; a wrong mix or a wrong length pulls a textual match down hard.
    let base = 0.5 * t + 0.35 * a + 0.15 * d;
    let mut s = base * (0.55 + 0.45 * m);
    if d < 0.4 {
        s *= 0.85;
    }
    if t < 0.5 || a < 0.35 {
        s = s.min(0.45);
    }
    Score { score: s.clamp(0.0, 1.0), reasons }
}

/// Score and sort store results for a query, best first; drops hopeless ones.
pub fn rank(want: &FindQuery, mut found: Vec<StoreMatch>) -> Vec<StoreMatch> {
    for m in &mut found {
        let sc = score(want, &Candidate { artist: &m.artist, title: &m.title, mix_name: m.mix_name.as_deref(), duration_ms: m.duration_ms, isrc: m.isrc.as_deref() });
        m.score = sc.score;
        m.reasons = sc.reasons;
    }
    found.retain(|m| m.score >= 0.3);
    found.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.url.cmp(&b.url)));
    found
}

/// The text to type into a store's search box.
pub fn search_text(q: &FindQuery) -> String {
    let c = clean_title(&q.title, None);
    let mut s = format!("{} {}", q.artist, strip_feat(&c.title));
    if let Some(m) = q.mix_name.clone().or(c.mix_name).filter(|m| !mix_is_plain(m)) {
        s.push(' ');
        s.push_str(&m);
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How well a file name fits a track ("Artist - Title (Mix).wav", "01 Title.mp3", "title_free_download.mp3").
pub fn filename_score(file_stem: &str, artist: &str, title: &str, mix: Option<&str>) -> f32 {
    let stem = file_stem.replace(['_', '+'], " ");
    let c = clean_title(&stem, None);
    let f_title = fold(&c.title);
    let want_title = fold(&strip_feat(&clean_title(title, None).title));
    if want_title.is_empty() || f_title.is_empty() {
        return 0.0;
    }
    let whole = fold(&stem);
    let mut t = similarity(&c.title, &want_title);
    if whole.contains(&want_title) {
        t = t.max(0.9);
    }
    let a_set = artist_set(artist);
    let a = if a_set.iter().any(|x| whole.contains(x.as_str())) { 1.0 } else { c.artist.as_deref().map(|x| artist_similarity(x, artist)).unwrap_or(0.0) };
    let m = match mix.filter(|m| !mix_is_plain(m)) {
        Some(m) if whole.contains(&fold(m)) => 1.0,
        Some(_) => 0.5,
        None => 1.0,
    };
    (0.7 * t + 0.3 * a) * (0.7 + 0.3 * m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(artist: &str, title: &str, dur_s: u64) -> FindQuery {
        FindQuery { artist: artist.into(), title: title.into(), duration_ms: Some(dur_s * 1000), ..Default::default() }
    }

    #[test]
    fn cleans_soundcloud_titles() {
        let c = clean_title("PREMIERE: Kessler - Ravine (Tom VR Remix) [FREE DL]", Some("Some Channel"));
        assert_eq!(c, CleanTitle { artist: Some("Kessler".into()), title: "Ravine".into(), mix_name: Some("Tom VR Remix".into()) });
        let c = clean_title("Night Drive [ABC012]", Some("Mira"));
        assert_eq!((c.artist, c.title.as_str(), c.mix_name), (None, "Night Drive", None));
        let c = clean_title("Mira – Night Drive (feat. Lo) (Extended Mix) FREE DOWNLOAD", None);
        assert_eq!(c.artist.as_deref(), Some("Mira"));
        assert_eq!(c.title, "Night Drive (feat. Lo)");
        assert_eq!(c.mix_name.as_deref(), Some("Extended Mix"));
        let c = clean_title("Night Drive - Mira", Some("Mira"));
        assert_eq!((c.artist.as_deref(), c.title.as_str()), (Some("Mira"), "Night Drive"));
        let c = clean_title("Night Drive - Lo Edit", Some("Lo"));
        assert_eq!((c.artist, c.title.as_str(), c.mix_name.as_deref()), (None, "Night Drive", Some("Lo Edit")));
        assert_eq!(clean_title("(Free Download)", None).title, "(Free Download)");
    }

    #[test]
    fn folding_and_keys() {
        assert_eq!(fold("Beyoncé & JAY-Z — Don’t  Stop!"), "beyonce and jay z dont stop");
        assert_eq!(key("Mira", "Night Drive (Original Mix)", None), key("MIRA", "Night Drive", Some("Original Mix")));
        assert_ne!(key("Mira", "Night Drive (Lo Remix)", None), key("Mira", "Night Drive", None));
        assert_eq!(artist_set("A, B & C feat. D"), vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn scoring_orders_sensibly() {
        let want = q("Kessler", "Ravine", 372);
        let exact = score(&want, &Candidate { artist: "Kessler", title: "Ravine", mix_name: Some("Original Mix"), duration_ms: Some(372_500), isrc: None });
        let remix = score(&want, &Candidate { artist: "Kessler", title: "Ravine", mix_name: Some("Tom VR Remix"), duration_ms: Some(401_000), isrc: None });
        let radio = score(&want, &Candidate { artist: "Kessler", title: "Ravine", mix_name: None, duration_ms: Some(210_000), isrc: None });
        let other = score(&want, &Candidate { artist: "Someone Else", title: "Ravine", mix_name: None, duration_ms: Some(372_000), isrc: None });
        let unrelated = score(&want, &Candidate { artist: "Kessler", title: "Ambivalent", mix_name: None, duration_ms: Some(372_000), isrc: None });
        assert!(exact.score > 0.9, "{exact:?}");
        assert!(exact.score > radio.score && radio.score > remix.score, "{radio:?} {remix:?}");
        assert!(remix.score < 0.7, "{remix:?}");
        assert!(other.score < 0.7 && unrelated.score <= 0.45, "{other:?} {unrelated:?}");
        assert!(remix.reasons.iter().any(|r| r.contains("Tom VR Remix")));

        let want_remix = FindQuery { artist: "Kessler".into(), title: "Ravine (Tom VR Remix)".into(), ..Default::default() };
        let hit = score(&want_remix, &Candidate { artist: "Kessler, Tom VR", title: "Ravine", mix_name: Some("Tom VR Remix"), duration_ms: None, isrc: None });
        assert!(hit.score > 0.8, "{hit:?}");
        let isrc = FindQuery { isrc: Some("GB-ABC-24-00001".into()), ..want.clone() };
        assert_eq!(score(&isrc, &Candidate { artist: "x", title: "y", mix_name: None, duration_ms: None, isrc: Some("GBABC2400001") }).score, 1.0);
    }

    #[test]
    fn search_text_and_filenames() {
        assert_eq!(search_text(&FindQuery { artist: "Kessler".into(), title: "Ravine (Tom VR Remix) [FREE DL]".into(), ..Default::default() }), "Kessler Ravine Tom VR Remix");
        assert!(filename_score("Kessler - Ravine (Tom VR Remix)", "Kessler", "Ravine", Some("Tom VR Remix")) > 0.9);
        assert!(filename_score("kessler_ravine_tom_vr_remix_master_v3", "Kessler", "Ravine", Some("Tom VR Remix")) > 0.8);
        assert!(filename_score("01 Ravine", "Kessler", "Ravine", None) > 0.6);
        assert!(filename_score("Holiday photos", "Kessler", "Ravine", None) < 0.3);
        assert!(filename_score("Kessler - Ambivalent", "Kessler", "Ravine", None) < 0.5);
    }
}
