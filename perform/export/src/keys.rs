//! Camelot (Summit) ↔ the key names rekordbox writes ("Am", "Db", "F#m" …).

const MINOR: [&str; 12] = ["Abm", "Ebm", "Bbm", "Fm", "Cm", "Gm", "Dm", "Am", "Em", "Bm", "F#m", "Dbm"];
const MAJOR: [&str; 12] = ["B", "F#", "Db", "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E"];

/// "8A" → "Am". Unknown input → None.
pub fn camelot_to_name(c: &str) -> Option<&'static str> {
    let c = c.trim();
    let (num, letter) = c.split_at(c.len().checked_sub(1)?);
    let n: usize = num.parse().ok()?;
    if !(1..=12).contains(&n) {
        return None;
    }
    match letter {
        "A" | "a" => Some(MINOR[n - 1]),
        "B" | "b" => Some(MAJOR[n - 1]),
        _ => None,
    }
}

/// "Am" → "8A" (accepts sharps/flats spelled either way).
pub fn name_to_camelot(name: &str) -> Option<String> {
    let alias = |s: &str| -> String {
        match s {
            "G#m" => "Abm", "D#m" => "Ebm", "A#m" => "Bbm", "C#m" => "Dbm", "Gbm" => "F#m",
            "Gb" => "F#", "C#" => "Db", "G#" => "Ab", "D#" => "Eb", "A#" => "Bb", "Cb" => "B",
            x => x,
        }
        .to_string()
    };
    let n = alias(name.trim());
    if let Some(i) = MINOR.iter().position(|m| *m == n) {
        return Some(format!("{}A", i + 1));
    }
    MAJOR.iter().position(|m| *m == n).map(|i| format!("{}B", i + 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        for n in 1..=12 {
            for l in ["A", "B"] {
                let c = format!("{n}{l}");
                assert_eq!(name_to_camelot(camelot_to_name(&c).unwrap()).unwrap(), c);
            }
        }
        assert_eq!(camelot_to_name("8A"), Some("Am"));
        assert_eq!(camelot_to_name("8B"), Some("C"));
        assert_eq!(name_to_camelot("G#m").as_deref(), Some("1A"));
        assert_eq!(camelot_to_name("13A"), None);
    }
}
