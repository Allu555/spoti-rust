//! Lyrics from LRCLIB (https://lrclib.net): time-synced when available.

use crate::model::Lyrics;
use anyhow::Result;
use serde_json::Value;

pub fn parse_lrc(text: &str) -> Vec<(f64, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut rest = line.trim();
        let mut times = Vec::new();
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let tag = &stripped[..end];
            rest = &stripped[end + 1..];
            if let Some((m, s)) = tag.split_once(':') {
                if let (Ok(m), Ok(s)) = (m.parse::<f64>(), s.parse::<f64>()) {
                    times.push(m * 60.0 + s);
                }
            }
        }
        let text = rest.trim().to_string();
        for t in times {
            out.push((t, text.clone()));
        }
    }
    out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    out
}

/// "Song (feat. X) - Remastered 2011" -> "Song"
pub fn clean_title(t: &str) -> String {
    let mut s = t.to_string();
    for (open, close) in [('(', ')'), ('[', ']')] {
        while let (Some(a), Some(b)) = (s.find(open), s.find(close)) {
            if b > a {
                s.replace_range(a..=b, "");
            } else {
                break;
            }
        }
    }
    if let Some(i) = s.find(" - ") {
        s.truncate(i);
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn from_record(r: &Value) -> Option<Lyrics> {
    let synced = r["syncedLyrics"].as_str().map(parse_lrc).unwrap_or_default();
    let plain = r["plainLyrics"].as_str().unwrap_or("").to_string();
    if synced.is_empty() && plain.trim().is_empty() {
        return None;
    }
    Some(Lyrics { synced, plain, source: "LRCLIB".into() })
}

pub fn fetch(
    http: &reqwest::blocking::Client,
    title: &str,
    artist: &str,
    album: Option<&str>,
    duration: Option<u32>,
) -> Result<Option<Lyrics>> {
    let ua = "BitChord-Rust/0.1 (https://github.com/kushagrasinghx/BitChord)";
    let cleaned = clean_title(title);

    // 1. Exact signature lookup.
    for t in [title, cleaned.as_str()] {
        let mut q = vec![("track_name", t.to_string()), ("artist_name", artist.to_string())];
        if let Some(a) = album {
            q.push(("album_name", a.to_string()));
        }
        if let Some(d) = duration {
            q.push(("duration", d.to_string()));
        }
        let resp = http.get("https://lrclib.net/api/get").query(&q).header("User-Agent", ua).send()?;
        if resp.status().is_success() {
            if let Some(l) = from_record(&resp.json::<Value>()?) {
                return Ok(Some(l));
            }
        }
        if t == cleaned {
            break;
        }
    }

    // 2. Fuzzy search; prefer a synced result whose duration is closest.
    let resp = http
        .get("https://lrclib.net/api/search")
        .query(&[("track_name", cleaned.as_str()), ("artist_name", artist)])
        .header("User-Agent", ua)
        .send()?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let list: Vec<Value> = resp.json()?;
    let best = list
        .iter()
        .filter(|r| from_record(r).is_some())
        .min_by_key(|r| {
            let synced_penalty = if r["syncedLyrics"].as_str().is_some() { 0 } else { 1000 };
            let dd = match (duration, r["duration"].as_f64()) {
                (Some(a), Some(b)) => (a as f64 - b).abs() as i64,
                _ => 50,
            };
            if dd > 8 { 5000 + synced_penalty } else { dd + synced_penalty }
        });
    Ok(best.and_then(from_record))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lrc() {
        let l = parse_lrc("[ar:x]\n[00:01.50]Hello\n[00:03.00][00:10.25]World\n");
        assert_eq!(l, vec![(1.5, "Hello".into()), (3.0, "World".into()), (10.25, "World".into())]);
    }
    #[test]
    fn titles() {
        assert_eq!(clean_title("Instant Crush (feat. Julian Casablancas)"), "Instant Crush");
        assert_eq!(clean_title("Song - Remastered 2011"), "Song");
    }
}
