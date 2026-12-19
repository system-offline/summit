//! [downloads] "Do I already have this?": matching a track as a service lists it against the library.
//!
//! Titles from SoundCloud / Bandcamp / Beatport and titles in a DJ library spell the same recording in many
//! ways: "Money Trees (Duke & Jones Remix)" by the remixer's account, "Kendrick Lamar, Jay Rock - Money Trees
//! (Duke & Jones Remix)" with no artist tag, "Tough Love (Tiesto Remix) (Clean Extended)", "Lean On (feat. MØ)
//! [Original Mix]". So both sides are parsed into the same parts first ([`parse`]):
//!
//! - **base title**: the title without brackets, "feat." and version words, folded (NFKD, no accents, no
//!   punctuation, lower case);
//! - **artists**: every credited name (split on `,` `&` `x` `vs` `feat.` …), from the artist field and from an
//!   "Artist - Title" title;
//! - **version identity**: who remixed / edited it ("duke jones"), plus flags that make it a different recording
//!   (instrumental, acapella, live, acoustic, dub, VIP, mashup, cover, "mixed" = cut from a DJ mix);
//! - **cut**: original / extended / radio / short / club, and clean / dirty. A cut is the same recording at
//!   another length, so it lowers confidence only when the durations disagree too.
//!
//! [`compare`] then scores a pair and says why, in parts the UI turns into a sentence ("same title + artist,
//! 6:12 vs 6:13"). An equal ISRC settles it. A verdict from the DJ ("that's a different version") always wins
//! and is applied by the caller.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

/// At or above this a match counts as "already have". Below it (down to [`HINT`]) it is only shown as a hint.
pub const STRONG: f64 = 0.80;
pub const HINT: f64 = 0.50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cut {
    Unspecified,
    Original,
    Extended,
    Radio,
    Short,
    Club,
    Edit,
}

/// One reading of a track's title + artist. A track can have two (the fields as given, and "Artist - Title"
/// split out of the title).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parsed {
    pub base: String,
    pub artists: BTreeSet<String>,
    /// Who made this version ("duke jones"); empty = the original.
    pub identity: BTreeSet<String>,
    /// Flags that make it a different recording: instrumental, acapella, live, acoustic, dub, vip, mashup,
    /// cover, mixed, demo.
    pub flags: BTreeSet<&'static str>,
    pub cut: Option<Cut>,
    pub clean: Option<bool>,
    pub remaster: bool,
}

/// What the matcher needs from either side.
#[derive(Debug, Clone, Default)]
pub struct Meta {
    pub title: String,
    pub artist: String,
    /// The library's `remixer` field, when it has one.
    pub remixer: Option<String>,
    pub duration_ms: Option<i64>,
    pub isrc: Option<String>,
}

// ------------------------------------------------------------------------------------------- folding

/// Fold for comparing: NFKD, combining marks dropped, letters NFKD leaves alone mapped (ø → o, ß → ss …),
/// lower case, everything that isn't a letter or digit becomes a space, spaces collapsed. CJK is kept as is.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.nfkd() {
        if unicode_normalization::char::is_combining_mark(ch) {
            continue;
        }
        match ch {
            'ø' | 'Ø' => out.push('o'),
            'æ' | 'Æ' => out.push_str("ae"),
            'œ' | 'Œ' => out.push_str("oe"),
            'ß' => out.push_str("ss"),
            'đ' | 'Đ' | 'ð' | 'Ð' => out.push('d'),
            'ł' | 'Ł' => out.push('l'),
            'þ' | 'Þ' => out.push_str("th"),
            'ı' => out.push('i'),
            '\'' | '’' | '‘' | '`' | '´' => {} // don't → dont, not "don t"
            '$' => out.push('s'),              // A$AP, Ke$ha
            '&' | '＆' => out.push_str(" and "), // "Young & Beautiful" / "Young and Beautiful"
            c if c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => out.push(' '),
        }
    }
    let mut r = String::with_capacity(out.len());
    for w in out.split_whitespace() {
        if !r.is_empty() {
            r.push(' ');
        }
        r.push_str(w);
    }
    r
}

const UNKNOWN_ARTISTS: &[&str] = &["", "unknown artist", "unknown", "various artists", "various", "va", "v a", "artist"];

/// The credited names in an artist string, folded.
pub fn split_artists(s: &str) -> BTreeSet<String> {
    // Separators are found on a lower-cased copy that keeps the punctuation; each part is folded afterwards.
    // "feat.Someone" (no space) is common in Japanese credits
    let mut t = format!(" {} ", s.to_lowercase()).replace("feat.", " feat ").replace("ft.", " ft ");
    for sep in [
        " featuring ", " feat. ", " feat ", " ft. ", " ft ", " with ", " vs. ", " vs ", " versus ", " x ", " × ", " and ",
        " pres. ", " presents ", " b2b ", " w/ ",
    ] {
        t = t.replace(sep, " \u{1} ");
    }
    t.split(|c: char| matches!(c, '\u{1}' | ',' | '&' | ';' | '/' | '+' | '、' | '・'))
        .map(fold)
        .filter(|a| !UNKNOWN_ARTISTS.contains(&a.as_str()))
        .collect()
}

// ------------------------------------------------------------------------------------------- parsing

const KIND_WORDS: &[&str] = &[
    "remix", "rmx", "mix", "edit", "reedit", "version", "ver", "bootleg", "boot", "flip", "rework", "refix", "refixx", "re", "rub",
    "remake", "redo", "rebuild", "retouch", "reprise", "interpretation", "treatment", "revision", "vocal", "dubstrumental",
];
const CUT_WORDS: &[&str] = &["extended", "radio", "short", "club", "original", "full", "long", "album", "single", "main", "intro", "outro", "dj", "length", "12", "7", "inch"];
const CLEAN_WORDS: &[&str] = &["clean", "dirty", "explicit"];
const FILLER: &[&str] = &["the", "a", "an", "by", "s", "of", "and"];

fn flag_of(w: &str) -> Option<&'static str> {
    Some(match w {
        "instrumental" | "inst" | "instr" | "dubstrumental" => "instrumental",
        "acapella" | "acappella" | "accapella" | "pella" => "acapella",
        "live" => "live",
        "acoustic" | "unplugged" | "stripped" => "acoustic",
        "dub" => "dub",
        "vip" => "vip",
        "mashup" | "mash" | "blend" => "mashup",
        "cover" => "cover",
        "mixed" => "mixed",
        "demo" => "demo",
        _ => return None,
    })
}

/// A bracket's (or " - " tail's) text is promotional noise, not part of the title or the version.
fn is_noise(f: &str) -> bool {
    const PH: &[&str] = &[
        "free download", "free dl", "free d l", "out now", "premiere", "official", "preview", "clip", "buy", "download", "forthcoming",
        "bandcamp", "exclusive", "bonus", "hq", "hd", "320", "wav", "master", "unreleased", "snippet", "teaser", "visualizer",
        "lyric video", "audio", "video", "full stream", "supported by", "played by", "release", "ep", "lp", "vol",
    ];
    if f.is_empty() {
        return true;
    }
    let padded = format!(" {f} ");
    // "remaster" contains "master": handled before this is asked.
    PH.iter().any(|p| padded.contains(&format!(" {p} ")))
        || f.split(' ').all(|w| w.len() == 4 && w.chars().all(|c| c.is_ascii_digit()))
}

/// The bracketed groups of a title and what is left outside them. Handles (), [], {} and unbalanced input.
fn brackets(s: &str) -> (String, Vec<String>) {
    let mut outside = String::new();
    let mut groups = Vec::new();
    let mut depth = 0usize;
    let mut cur = String::new();
    for ch in s.chars() {
        match ch {
            '(' | '[' | '{' | '（' | '【' | '［' => {
                if depth > 0 {
                    cur.push(' ');
                }
                depth += 1;
            }
            ')' | ']' | '}' | '）' | '】' | '］' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    groups.push(std::mem::take(&mut cur));
                    outside.push(' ');
                } else {
                    cur.push(' ');
                }
            }
            c if depth > 0 => cur.push(c),
            c => outside.push(c),
        }
    }
    if !cur.trim().is_empty() {
        groups.push(cur); // "(Extended Mix" with no closing bracket
    }
    (outside, groups)
}

/// Whether a folded group reads as a version description at all (has any kind / cut / flag word).
fn is_versionish(f: &str) -> bool {
    f.split(' ').any(|w| {
        KIND_WORDS.contains(&w) || CUT_WORDS[..5].contains(&w) || CLEAN_WORDS.contains(&w) || flag_of(w).is_some() || w.starts_with("remaster")
    })
}

impl Parsed {
    /// Take one bracket group (raw text) into the parts. Returns false when it is a subtitle that belongs to
    /// the base title ("(Part 2)", "(Interlude)").
    fn absorb(&mut self, raw: &str) -> bool {
        let lower = raw.trim().to_lowercase();
        for p in ["featuring ", "feat. ", "feat ", "ft. ", "ft ", "with ", "w/ "] {
            if let Some(rest) = lower.strip_prefix(p) {
                self.artists.extend(split_artists(rest));
                return true;
            }
        }
        let f = fold(raw);
        if f.contains("remaster") {
            self.remaster = true;
            return true;
        }
        if !is_versionish(&f) {
            return is_noise(&f);
        }
        let words: Vec<&str> = f.split(' ').collect();
        let mut identity: Vec<&str> = Vec::new();
        let mut has_kind = false;
        let mut cut: Option<Cut> = None;
        for (i, w) in words.iter().enumerate() {
            if let Some(fl) = flag_of(w) {
                // "Live at Fabric": what follows "live" is the venue, not a remixer
                self.flags.insert(fl);
                if fl == "live" {
                    break;
                }
                continue;
            }
            if CLEAN_WORDS.contains(w) {
                self.clean = Some(*w == "clean");
                continue;
            }
            if KIND_WORDS.contains(w) {
                has_kind = true;
                if *w == "edit" && cut.is_none() && identity.is_empty() {
                    cut = Some(Cut::Edit);
                }
                continue;
            }
            match *w {
                "extended" | "long" | "full" | "12" => cut = Some(Cut::Extended),
                "radio" | "single" | "7" => cut = Some(Cut::Radio),
                "short" => cut = Some(Cut::Short),
                "club" => cut = Some(Cut::Club),
                "original" | "album" | "main" => cut = Some(Cut::Original),
                "intro" | "outro" | "dj" | "length" | "inch" => {}
                _ if FILLER.contains(w) => {}
                _ if w.len() == 4 && w.chars().all(|c| c.is_ascii_digit()) && i + 1 == words.len() => {} // "... Remix 2024"
                _ => identity.push(w),
            }
        }
        let _ = has_kind;
        if !identity.is_empty() {
            self.identity.extend(identity.iter().map(|s| s.to_string()));
            // a named edit / remix is that person's version, whatever cut word came with it
            if cut == Some(Cut::Edit) {
                cut = None;
            }
        }
        if let Some(c) = cut {
            // The more specific word wins: "Original Mix" then "(Extended)" is the extended cut.
            if self.cut.is_none() || self.cut == Some(Cut::Original) {
                self.cut = Some(c);
            }
        }
        true
    }
}

fn parse_one(artist: &str, title: &str, remixer: Option<&str>) -> Parsed {
    let mut p = Parsed { artists: split_artists(artist), ..Default::default() };
    let (outside, groups) = brackets(title);
    let mut base_raw = outside;
    let mut subtitles: Vec<String> = Vec::new();
    for g in &groups {
        if !p.absorb(g) {
            subtitles.push(g.clone());
        }
    }
    // "Title - Radio Edit", "Title - Artist Remix", "Title - Remastered 2009": a version after the last dash.
    for dash in [" - ", " – ", " — "] {
        if let Some(i) = base_raw.rfind(dash) {
            let tail = base_raw[i + dash.len()..].to_string();
            let f = fold(&tail);
            if !fold(&base_raw[..i]).is_empty() && (is_versionish(&f) || f.contains("remaster")) && f.split(' ').count() <= 6 {
                p.absorb(&tail);
                base_raw.truncate(i);
            }
        }
    }
    // "Title feat. X" / "Title ft X" outside brackets.
    let lower = base_raw.to_lowercase();
    for sep in [" featuring ", " feat. ", " feat ", " ft. ", " ft "] {
        if let Some(i) = lower.find(sep) {
            // byte offsets agree unless lower-casing changed a length; then leave the title alone
            if lower.len() == base_raw.len() {
                p.artists.extend(split_artists(&base_raw[i + sep.len()..]));
                base_raw.truncate(i);
            }
            break;
        }
    }
    let mut base = fold(&base_raw);
    for s in subtitles {
        let f = fold(&s);
        if !f.is_empty() {
            if !base.is_empty() {
                base.push(' ');
            }
            base.push_str(&f);
        }
    }
    p.base = base;
    if let Some(r) = remixer {
        // The library's remixer field names who made the version; the title usually says so too.
        if p.identity.is_empty() {
            for a in split_artists(r) {
                p.identity.extend(a.split(' ').filter(|w| !FILLER.contains(w)).map(String::from));
            }
        }
    }
    p
}

/// Every reading of a track: the fields as given, and, when the title is "Artist - Title", that split too
/// (SoundCloud uploads and untagged files put the artist in the title).
pub fn parse(m: &Meta) -> Vec<Parsed> {
    let mut out = vec![parse_one(&m.artist, &m.title, m.remixer.as_deref())];
    for dash in [" - ", " – ", " — ", " -- "] {
        if let Some(i) = m.title.find(dash) {
            let (a, t) = (&m.title[..i], &m.title[i + dash.len()..]);
            if !fold(a).is_empty() && !fold(t).is_empty() {
                let mut p = parse_one(a, t, m.remixer.as_deref());
                if p.base.is_empty() {
                    continue;
                }
                // The field's artist (often the uploader, sometimes the remixer) still counts as a credit.
                p.artists.extend(split_artists(&m.artist));
                if !out.contains(&p) {
                    out.push(p);
                }
            }
            break;
        }
    }
    out
}

// ------------------------------------------------------------------------------------------- similarity

fn levenshtein(a: &[char], b: &[char]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let sub = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            cur[j] = sub.min(prev[j] + 1).min(cur[j - 1] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// 1.0 = equal; otherwise 1 − edit distance / longer length (on the folded strings).
pub fn similarity(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    let (x, y): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let n = x.len().max(y.len());
    if n == 0 {
        return 0.0;
    }
    1.0 - levenshtein(&x, &y) as f64 / n as f64
}

fn same_name(a: &str, b: &str) -> bool {
    a == b || (a.chars().count().min(b.chars().count()) >= 5 && similarity(a, b) >= 0.85)
}

/// Title similarity that tolerates a typo but not a different short title.
fn title_sim(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    if a.chars().count().min(b.chars().count()) < 5 {
        return 0.0;
    }
    let s = similarity(a, b);
    // word order ("everybody lets go" / "lets go everybody")
    let (mut wa, mut wb): (Vec<&str>, Vec<&str>) = (a.split(' ').collect(), b.split(' ').collect());
    wa.sort_unstable();
    wb.sort_unstable();
    if wa == wb {
        return 0.97;
    }
    s
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtistWhy {
    Same,
    Partial,
    /// The service's "artist" is the remixer of the version both sides name.
    Remixer,
    Unknown,
    Different,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DurationWhy {
    Close,
    Near,
    Far,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionWhy {
    Same,
    /// Same recording, another cut (extended / radio / clean …).
    Cut,
    /// Another remix / instrumental / live …: not the same track for a DJ.
    Different,
}

/// Why a pair matched (or didn't), in parts the UI words.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Why {
    pub confidence: f64,
    pub strong: bool,
    pub isrc: bool,
    /// "exact" | "fuzzy"
    pub title: &'static str,
    pub artist: ArtistWhy,
    pub duration: DurationWhy,
    pub version: VersionWhy,
    pub remote_ms: Option<i64>,
    pub local_ms: Option<i64>,
    /// Set by the caller when the DJ said so.
    pub user: bool,
}

fn artist_why(a: &Parsed, b: &Parsed) -> ArtistWhy {
    if a.artists.is_empty() || b.artists.is_empty() {
        return ArtistWhy::Unknown;
    }
    let shared = a.artists.iter().filter(|x| b.artists.iter().any(|y| same_name(x, y))).count();
    if shared > 0 {
        return if shared == a.artists.len().min(b.artists.len()) { ArtistWhy::Same } else { ArtistWhy::Partial };
    }
    // One side credits only the remixer: "Money Trees (Duke & Jones Remix)" by "Duke & Jones".
    if !a.identity.is_empty() && a.identity == b.identity {
        let covers = |p: &Parsed| !p.artists.is_empty() && p.artists.iter().all(|n| n.split(' ').all(|w| FILLER.contains(&w) || a.identity.contains(w)));
        if covers(a) || covers(b) {
            return ArtistWhy::Remixer;
        }
    }
    // A band name one side splits and the other doesn't: "Florence + the Machine" / "Florence and the Machine".
    let join = |p: &Parsed| {
        let mut w: Vec<&str> = p.artists.iter().flat_map(|n| n.split(' ')).filter(|w| !FILLER.contains(w)).collect();
        w.sort_unstable();
        w.dedup();
        w.join(" ")
    };
    if join(a) == join(b) {
        return ArtistWhy::Same;
    }
    ArtistWhy::Different
}

fn duration_why(a: Option<i64>, b: Option<i64>) -> DurationWhy {
    let (Some(a), Some(b)) = (a.filter(|d| *d > 0), b.filter(|d| *d > 0)) else {
        return DurationWhy::Unknown;
    };
    let d = (a - b).abs() as f64;
    let longer = a.max(b) as f64;
    if d <= 2_500.0_f64.max(longer * 0.01) {
        DurationWhy::Close
    } else if d <= 8_000.0_f64.max(longer * 0.03) {
        DurationWhy::Near
    } else {
        DurationWhy::Far
    }
}

fn version_why(a: &Parsed, b: &Parsed) -> VersionWhy {
    let same_identity = a.identity == b.identity || {
        // "Tiesto Remix" / "Tiësto's Big Room Remix" are not the same; a typo is.
        !a.identity.is_empty() && !b.identity.is_empty() && {
            let (x, y) = (a.identity.iter().cloned().collect::<Vec<_>>().join(" "), b.identity.iter().cloned().collect::<Vec<_>>().join(" "));
            x.len().min(y.len()) >= 5 && similarity(&x, &y) >= 0.85
        }
    };
    // One side names the remixer only in a field (the library's `remixer`), the other only in its title
    // without a version word ("Rolling In The Deep (Stoon Afroedit)"): the same version.
    let named_in_title = |with: &Parsed, without: &Parsed| {
        without.identity.is_empty() && !with.identity.is_empty() && with.identity.iter().all(|w| without.base.split(' ').any(|x| x == w))
    };
    let same_identity = same_identity || named_in_title(a, b) || named_in_title(b, a);
    if !same_identity || a.flags != b.flags {
        return VersionWhy::Different;
    }
    let cut = |c: Option<Cut>| match c {
        None | Some(Cut::Unspecified) | Some(Cut::Original) => Cut::Original,
        Some(c) => c,
    };
    if cut(a.cut) != cut(b.cut) || (a.clean.is_some() && b.clean.is_some() && a.clean != b.clean) {
        VersionWhy::Cut
    } else {
        VersionWhy::Same
    }
}

/// Score one reading against another. None = not the same song at all (titles differ).
fn compare_parsed(a: &Parsed, b: &Parsed, da: Option<i64>, db: Option<i64>) -> Option<Why> {
    if a.base.is_empty() || b.base.is_empty() {
        return None;
    }
    let t = title_sim(&a.base, &b.base);
    if t < 0.88 {
        return None;
    }
    let artist = artist_why(a, b);
    let duration = duration_why(da, db);
    let version = version_why(a, b);
    if artist == ArtistWhy::Different {
        return None;
    }
    let mut c: f64 = 0.55;
    c += if t >= 1.0 { 0.15 } else if t >= 0.95 { 0.05 } else { 0.0 };
    c += match artist {
        ArtistWhy::Same => 0.15,
        ArtistWhy::Remixer => 0.12,
        ArtistWhy::Partial => 0.10,
        _ => 0.0,
    };
    c += match duration {
        DurationWhy::Close => 0.15,
        DurationWhy::Near => 0.05,
        // another cut is expected to be another length: that is priced once, below
        DurationWhy::Far if version == VersionWhy::Cut => 0.0,
        DurationWhy::Far => -0.25,
        DurationWhy::Unknown => 0.0,
    };
    match version {
        VersionWhy::Same => {}
        // Another cut is only the same file when the lengths agree.
        VersionWhy::Cut => c -= if duration == DurationWhy::Close { 0.0 } else { 0.18 },
        VersionWhy::Different => c = c.min(0.45),
    }
    // With no artist to go on, a title alone is weak unless the length agrees.
    if artist == ArtistWhy::Unknown && duration != DurationWhy::Close {
        c = c.min(0.6);
    }
    let c = (c.clamp(0.0, 0.99) * 100.0).round() / 100.0;
    Some(Why {
        confidence: c,
        strong: c >= STRONG && version != VersionWhy::Different,
        isrc: false,
        title: if t >= 1.0 { "exact" } else { "fuzzy" },
        artist,
        duration,
        version,
        remote_ms: da,
        local_ms: db,
        user: false,
    })
}

fn clean_isrc(s: &Option<String>) -> Option<String> {
    let v: String = s.as_deref()?.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
    (v.len() == 12).then_some(v)
}

/// A library track prepared for matching.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub id: i64,
    pub uid: String,
    pub meta: Meta,
    pub parsed: Vec<Parsed>,
    isrc: Option<String>,
}

impl Candidate {
    pub fn new(id: i64, uid: String, meta: Meta) -> Candidate {
        let parsed = parse(&meta);
        let isrc = clean_isrc(&meta.isrc);
        Candidate { id, uid, meta, parsed, isrc }
    }
}

/// The library, indexed by base title (exact) and by title words (for typos).
pub struct Index {
    pub tracks: Vec<Candidate>,
    by_base: HashMap<String, Vec<usize>>,
    by_word: HashMap<String, Vec<usize>>,
    /// By credited name: finds a misspelt one-word title ("Chilhood") through its artist.
    by_artist: HashMap<String, Vec<usize>>,
    by_isrc: HashMap<String, usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Match {
    pub track_id: i64,
    pub track_uid: String,
    pub title: String,
    pub artist: String,
    pub why: Why,
}

impl Index {
    pub fn new(tracks: Vec<Candidate>) -> Index {
        let mut by_base: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_word: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_isrc = HashMap::new();
        let mut by_artist: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, t) in tracks.iter().enumerate() {
            let names: BTreeSet<&String> = t.parsed.iter().flat_map(|p| p.artists.iter()).collect();
            for n in names {
                by_artist.entry(n.clone()).or_default().push(i);
            }
            if let Some(c) = &t.isrc {
                by_isrc.entry(c.clone()).or_insert(i);
            }
            let mut seen = HashSet::new();
            for p in &t.parsed {
                if seen.insert(p.base.clone()) {
                    by_base.entry(p.base.clone()).or_default().push(i);
                    for w in p.base.split(' ').filter(|w| w.chars().count() >= 3) {
                        let v = by_word.entry(w.to_string()).or_default();
                        if v.last() != Some(&i) {
                            v.push(i);
                        }
                    }
                }
            }
        }
        Index { tracks, by_base, by_word, by_artist, by_isrc }
    }

    /// Every library track that could be this one, best first: strong matches, weaker hints and other
    /// versions of the same song (confidence below [`HINT`], `version: different`).
    pub fn find(&self, m: &Meta) -> Vec<Match> {
        let readings = parse(m);
        let mut cand: Vec<usize> = Vec::new();
        for p in &readings {
            if let Some(v) = self.by_base.get(&p.base) {
                cand.extend(v);
            }
            // typos: tracks sharing a title word (rare words only, so "love" doesn't pull in 200 tracks)
            for w in p.base.split(' ').filter(|w| w.chars().count() >= 3) {
                if let Some(v) = self.by_word.get(w) {
                    if v.len() <= 60 {
                        cand.extend(v);
                    }
                }
            }
        }
        for n in readings.iter().flat_map(|p| p.artists.iter()) {
            if let Some(v) = self.by_artist.get(n) {
                if v.len() <= 300 {
                    cand.extend(v);
                }
            }
        }
        let isrc = clean_isrc(&m.isrc);
        let isrc_hit = isrc.as_ref().and_then(|c| self.by_isrc.get(c)).copied();
        cand.extend(isrc_hit);
        cand.sort_unstable();
        cand.dedup();
        let mut out: Vec<Match> = Vec::new();
        for i in cand {
            let t = &self.tracks[i];
            let mut best: Option<Why> = None;
            for a in &readings {
                for b in &t.parsed {
                    if let Some(w) = compare_parsed(a, b, m.duration_ms, t.meta.duration_ms) {
                        if best.as_ref().map(|x| w.confidence > x.confidence).unwrap_or(true) {
                            best = Some(w);
                        }
                    }
                }
            }
            if Some(i) == isrc_hit {
                // The same ISRC is the same recording, whatever the titles say.
                let mut w = best.unwrap_or(Why {
                    confidence: 0.0,
                    strong: false,
                    isrc: true,
                    title: "fuzzy",
                    artist: ArtistWhy::Unknown,
                    duration: duration_why(m.duration_ms, t.meta.duration_ms),
                    version: VersionWhy::Same,
                    remote_ms: m.duration_ms,
                    local_ms: t.meta.duration_ms,
                    user: false,
                });
                w.isrc = true;
                w.confidence = 0.99;
                w.strong = true;
                w.version = VersionWhy::Same;
                best = Some(w);
            }
            if let Some(why) = best {
                out.push(Match {
                    track_id: t.id,
                    track_uid: t.uid.clone(),
                    title: t.meta.title.clone(),
                    artist: t.meta.artist.clone(),
                    why,
                });
            }
        }
        out.sort_by(|a, b| b.why.confidence.partial_cmp(&a.why.confidence).unwrap().then(a.track_id.cmp(&b.track_id)));
        out
    }
}

/// Score one pair directly (tests, and "why didn't these match?").
pub fn compare(remote: &Meta, local: &Meta) -> Option<Why> {
    Index::new(vec![Candidate::new(1, "x".into(), local.clone())]).find(remote).into_iter().next().map(|m| m.why)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(artist: &str, title: &str, secs: i64) -> Meta {
        Meta { title: title.into(), artist: artist.into(), remixer: None, duration_ms: (secs > 0).then_some(secs * 1000), isrc: None }
    }
    fn strong(a: Meta, b: Meta) -> bool {
        compare(&a, &b).map(|w| w.strong).unwrap_or(false)
    }

    #[test]
    fn folding() {
        assert_eq!(fold("Where Are Ü Now"), "where are u now");
        assert_eq!(fold("MØ — Don’t Leave!"), "mo dont leave");
        assert_eq!(fold("Ｆｕｌｌｗｉｄｔｈ　ＴＩＴＬＥ"), "fullwidth title");
        assert_eq!(fold("A$AP  Rocky"), "asap rocky");
        assert_eq!(fold("夜に駆ける"), "夜に駆ける");
        assert_eq!(fold("Beyoncé"), fold("Beyonce\u{301}"));
    }

    #[test]
    fn artists() {
        let a = split_artists("Skrillex, Fred again.. & Flowdan feat. Lil Baby");
        assert_eq!(a.into_iter().collect::<Vec<_>>(), ["flowdan", "fred again", "lil baby", "skrillex"]);
        assert!(split_artists("Unknown Artist").is_empty());
        assert_eq!(split_artists("Jaden Bojsen x David Guetta").len(), 2);
    }

    #[test]
    fn parsing() {
        let p = &parse(&m("Avicii ft Agnes & Vargas & Lagola", "Tough Love (Tiesto Remix) (Clean Extended)", 0))[0];
        assert_eq!(p.base, "tough love");
        assert_eq!(p.identity.iter().cloned().collect::<Vec<_>>(), ["tiesto"]);
        assert_eq!(p.cut, Some(Cut::Extended));
        assert_eq!(p.clean, Some(true));
        assert!(p.artists.contains("agnes") && p.artists.contains("avicii"));

        let p = &parse(&m("Tove Lo", "Talking Body (Original Mix)", 0))[0];
        assert_eq!((p.base.as_str(), p.cut, p.identity.len()), ("talking body", Some(Cut::Original), 0));

        let p = &parse(&m("Jack Ü", "Where Are Ü Now (with Justin Bieber) [FREE DOWNLOAD]", 0))[0];
        assert_eq!(p.base, "where are u now");
        assert!(p.artists.contains("justin bieber"));

        let p = &parse(&m("The Beatles", "Come Together - Remastered 2009", 0))[0];
        assert_eq!((p.base.as_str(), p.remaster), ("come together", true));

        // a subtitle stays in the title
        let p = &parse(&m("X", "Song (Part 2)", 0))[0];
        assert_eq!(p.base, "song part 2");

        // "Artist - Title" in the title gives a second reading
        let r = parse(&m("Unknown Artist", "Kendrick Lamar, Jay Rock - Money Trees (Duke & Jones Remix)", 0));
        assert_eq!(r.len(), 2);
        assert_eq!(r[1].base, "money trees");
        assert!(r[1].artists.contains("kendrick lamar"));
        assert_eq!(r[1].identity.iter().cloned().collect::<Vec<_>>(), ["duke", "jones"]);

        let p = &parse(&m("A", "Tune (Live at Fabric 2019)", 0))[0];
        assert!(p.flags.contains("live") && p.identity.is_empty());
    }

    #[test]
    fn same_track_spelled_differently() {
        assert!(strong(m("Tove Lo", "Talking Body", 238), m("Tove Lo", "Talking Body (Original Mix)", 238)));
        assert!(strong(m("Jack Ü", "Where Are Ü Now (with Justin Bieber)", 250), m("Jack Ü, Skrillex & Diplo", "Where Are Ü Now (feat. Justin Bieber)", 250)));
        // the remixer's SoundCloud account vs an untagged file
        assert!(strong(
            m("Duke & Jones", "Money Trees (Duke & Jones Remix)", 241),
            m("Unknown Artist", "Kendrick Lamar, Jay Rock - Money Trees (Duke & Jones Remix)", 241)
        ));
        // "Artist - Title" upload by a label channel
        assert!(strong(m("Shall Not Fade", "1-800 GIRLS - Signal [FREE DL]", 240), m("1-800 GIRLS", "Signal", 241)));
        // accents, punctuation, case
        assert!(strong(m("TIËSTO", "the business!!", 164), m("Tiesto", "The Business", 164)));
        // typo
        assert!(strong(m("Barry Can't Swim", "Chilhood", 231), m("Barry Can’t Swim", "Childhood", 231)));
        // same cut named differently, lengths agree
        assert!(strong(m("Chris Lake", "Deceiver (Max Styler Extended Remix)", 308), m("Chris Lake, Green Velvet", "Deceiver (Max Styler Remix)", 308)));
        // no duration on the remote side still matches on title + artist
        assert!(strong(m("Daphni", "Goldie", 0), m("Daphni", "Goldie", 188)));
    }

    #[test]
    fn different_versions_do_not_match() {
        // another remix
        assert!(!strong(m("Four Tet", "Baby (Tony Romera Remix)", 401), m("Four Tet", "Baby", 222)));
        assert!(!strong(m("Four Tet", "Baby (Tony Romera Remix)", 401), m("Four Tet", "Baby (Joy Orbison Remix)", 401)));
        // instrumental / acapella / live
        assert!(!strong(m("A", "Tune (Instrumental)", 200), m("A", "Tune", 200)));
        assert!(!strong(m("A", "Tune (Acapella)", 200), m("A", "Tune", 200)));
        assert!(!strong(m("A", "Tune (Live at Fabric)", 200), m("A", "Tune", 200)));
        // same title, another artist
        assert!(compare(&m("Justice", "Heavy Metal", 272), &m("Sammy Hagar", "Heavy Metal", 230)).is_none());
        // radio edit vs extended with different lengths: a hint, not "have"
        let w = compare(&m("Justice", "Heavy Metal (Extended)", 272), &m("Justice", "Heavy Metal (Radio Edit)", 190)).unwrap();
        assert!(!w.strong && w.version == VersionWhy::Cut && w.duration == DurationWhy::Far);
        // short titles need to be equal
        assert!(compare(&m("A", "Run", 200), &m("A", "Sun", 200)).is_none());
        // a different song by the same artist
        assert!(compare(&m("Smallpools", "Admission to Your Party", 178), &m("Smallpools", "What's That a Picture Of?", 165)).is_none());
        // another version is still reported (as a hint the UI can show)
        let w = compare(&m("Four Tet", "Baby (Tony Romera Remix)", 401), &m("Four Tet", "Baby", 222)).unwrap();
        assert_eq!(w.version, VersionWhy::Different);
        assert!(w.confidence < HINT);
    }

    #[test]
    fn isrc_settles_it() {
        let mut a = m("X", "Completely Different Name", 200);
        let mut b = m("Y", "Other", 200);
        a.isrc = Some("GB-AAA-24-00001".into());
        b.isrc = Some("gbaaa2400001".into());
        let w = compare(&a, &b).unwrap();
        assert!(w.strong && w.isrc);
    }

    #[test]
    fn same_length_different_cut_words_is_same_file() {
        let w = compare(&m("Kaskade ft Chemical Surf", "Pow Pow Pow (Extended Mix)", 207), &m("Kaskade", "Pow Pow Pow (Clean Extended)", 207)).unwrap();
        assert!(w.strong, "{w:?}");
        let w = compare(&m("Kaskade", "Pow Pow Pow", 150), &m("Kaskade", "Pow Pow Pow (Clean Extended)", 207)).unwrap();
        assert!(!w.strong && w.confidence >= HINT, "{w:?}");
    }
}
