//! The little HTML reading we need: attribute values that hold JSON (`data-blob="{&quot;…"`).

use serde_json::Value;

pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').filter(|e| *e <= 10);
        let Some(e) = end else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..e];
        let ch = match ent {
            "quot" => Some('"'),
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The unescaped value of the first `name="…"` (or `name='…'`) attribute in the page.
pub fn attr(html: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = html[from..].find(name) {
        let at = from + i;
        let after = &html[at + name.len()..];
        // must be a whole attribute name followed by =
        let before_ok = at == 0 || html[..at].ends_with(|c: char| c.is_whitespace());
        if before_ok && after.starts_with('=') {
            let q = after[1..].chars().next()?;
            if q == '"' || q == '\'' {
                let body = &after[2..];
                let end = body.find(q)?;
                return Some(unescape(&body[..end]));
            }
        }
        from = at + name.len();
    }
    None
}

/// JSON held in an attribute.
pub fn attr_json(html: &str, name: &str) -> Option<Value> {
    serde_json::from_str(&attr(html, name)?).ok()
}

/// The `data-blob` of `<div id="pagedata" …>`.
pub fn pagedata(html: &str) -> Option<Value> {
    let i = html.find("id=\"pagedata\"")?;
    attr_json(&html[i..], "data-blob")
}

/// The first `<script type="application/ld+json">` block.
pub fn ld_json(html: &str) -> Option<Value> {
    let i = html.find("application/ld+json")?;
    let rest = &html[i..];
    let start = rest.find('>')? + 1;
    let end = rest.find("</script>")?;
    serde_json::from_str(rest.get(start..end)?.trim()).ok()
}

/// ISO-8601 duration as Bandcamp writes it ("P00H09M54S") in ms.
pub fn iso_duration_ms(s: &str) -> Option<u64> {
    let s = s.strip_prefix('P')?.trim_start_matches('T');
    let (mut total, mut num) = (0f64, String::new());
    for c in s.chars() {
        match c {
            '0'..='9' | '.' => num.push(c),
            'H' => total += num.drain(..).collect::<String>().parse::<f64>().ok()? * 3600.0,
            'M' => total += num.drain(..).collect::<String>().parse::<f64>().ok()? * 60.0,
            'S' => total += num.drain(..).collect::<String>().parse::<f64>().ok()?,
            'T' => {}
            _ => return None,
        }
    }
    Some((total * 1000.0).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_json_attributes() {
        let page = r#"<html><div id="pagedata" data-blob="{&quot;a&quot;:{&quot;b&quot;:&quot;x &amp; y &#39;z&#x27;&quot;}}"></div>
            <script src="x.js" data-tralbum="{&quot;id&quot;:5}" data-other='{"k":1}'></script>
            <script type="application/ld+json"> {"name":"N","duration":"P00H09M54S"} </script></html>"#;
        assert_eq!(pagedata(page).unwrap()["a"]["b"], "x & y 'z'");
        assert_eq!(attr_json(page, "data-tralbum").unwrap()["id"], 5);
        assert_eq!(attr_json(page, "data-other").unwrap()["k"], 1);
        assert!(attr(page, "data-missing").is_none());
        assert_eq!(iso_duration_ms(ld_json(page).unwrap()["duration"].as_str().unwrap()), Some(594_000));
        assert_eq!(unescape("a & b &unknown; &lt;"), "a & b &unknown; <");
    }
}
