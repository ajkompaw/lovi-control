//! Synced lyrics via LRCLIB (open database, no API key).

use serde_json::Value;

use crate::weather;

#[derive(Clone, Default)]
pub struct Line {
    pub t: f64,
    pub text: String,
    /// Latin-script version (pinyin / romaji / transliteration), empty when not needed.
    pub rom: String,
}

/// Parse LRC: `[mm:ss.xx] text`, possibly several timestamps on one line.
pub fn parse_lrc(src: &str) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    for raw in src.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let mut times: Vec<f64> = Vec::new();
        let mut rest = line;
        loop {
            if !rest.starts_with('[') {
                break;
            }
            let Some(end) = rest.find(']') else { break };
            let tag = &rest[1..end];
            rest = &rest[end + 1..];
            if let Some(t) = parse_stamp(tag) {
                times.push(t);
            }
        }
        let text = rest.trim().to_string();
        if text.is_empty() {
            continue;
        }
        for t in times {
            out.push(Line { t, text: text.clone(), rom: String::new() });
        }
    }
    out.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    out.dedup_by(|a, b| (a.t - b.t).abs() < 0.001 && a.text == b.text);
    out
}

fn parse_stamp(tag: &str) -> Option<f64> {
    // mm:ss.xx or mm:ss.xxx or mm:ss
    let mut it = tag.split(':');
    let mm: f64 = it.next()?.trim().parse().ok()?;
    let sec = it.next()?;
    let ss: f64 = sec.trim().parse().ok()?;
    if mm < 0.0 || ss < 0.0 {
        return None;
    }
    Some(mm * 60.0 + ss)
}

fn from_value(v: &Value) -> Option<Vec<Line>> {
    if let Some(s) = v.get("syncedLyrics").and_then(|x| x.as_str()) {
        let lines = parse_lrc(s);
        if !lines.is_empty() {
            return Some(lines);
        }
    }
    if let Some(p) = v.get("plainLyrics").and_then(|x| x.as_str()) {
        let lines: Vec<Line> = p
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .map(|text| Line { t: -1.0, text, rom: String::new() })
            .collect();
        if !lines.is_empty() {
            return Some(lines);
        }
    }
    None
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for c in s.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                if depth > 0 {
                    depth -= 1
                }
            }
            _ => {
                if depth == 0 {
                    out.push(c)
                }
            }
        }
    }
    let mut t = out.replace('\u{2013}', "-").replace('\u{2014}', "-");
    for junk in [
        "official music video",
        "official video",
        "official audio",
        "lyric video",
        "lyrics video",
        "with lyrics",
        "lyrics",
        "vevo",
        "- topic",
        "audio",
        "hq",
        "hd",
        "mv",
    ] {
        t = t.replace(junk, " ");
        t = t.replace(&junk.to_uppercase(), " ");
    }
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn looks_like_channel(artist: &str) -> bool {
    let a = artist.to_lowercase();
    ["lyrics", "vevo", "topic", "records", "music", "channel", "7clouds", "goldy"]
        .iter()
        .any(|k| a.contains(k))
}

/// (artist, track) pairs worth trying, best first.
fn candidates(title: &str, artist: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut push = |a: &str, t: &str| {
        let a = a.trim().to_string();
        let t = t.trim().to_string();
        if a.len() > 1 && t.len() > 1 && !out.iter().any(|(x, y)| *x == a && *y == t) {
            out.push((a, t));
        }
    };
    let t0 = strip_tags(title);
    let a0 = strip_tags(artist);
    let split = t0.split_once(" - ").map(|(l, r)| (l.to_string(), r.to_string()));
    if looks_like_channel(artist) {
        if let Some((l, r)) = &split {
            push(l, r);
            push(r, l);
        }
        push(&a0, &t0);
    } else {
        push(&a0, &t0);
        if let Some((l, r)) = &split {
            push(l, r);
            push(r, l);
        }
    }
    out
}

fn best_from(v: &Value, duration: f64) -> Option<Vec<Line>> {
    let list = v.as_array()?;
    let mut plain: Option<&Value> = None;
    let mut synced_best: Option<(&Value, f64)> = None;
    for item in list.iter().take(8) {
        let has_synced = item
            .get("syncedLyrics")
            .and_then(|x| x.as_str())
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        if has_synced {
            let d = item.get("duration").and_then(|x| x.as_f64()).unwrap_or(0.0);
            let diff = if duration > 1.0 { (d - duration).abs() } else { 0.0 };
            if synced_best.map(|(_, bd)| diff < bd).unwrap_or(true) {
                synced_best = Some((item, diff));
            }
        } else if plain.is_none() {
            plain = Some(item);
        }
    }
    if let Some((item, _)) = synced_best {
        if let Some(l) = from_value(item) {
            return Some(l);
        }
    }
    plain.and_then(|i| from_value(i))
}

fn try_pair(artist: &str, track: &str, album: &str, duration: f64) -> Option<Vec<Line>> {
    // exact endpoint first (cheap, needs a duration)
    if duration > 1.0 {
        let url = format!(
            "https://lrclib.net/api/get?track_name={}&artist_name={}&album_name={}&duration={}",
            weather::enc(track),
            weather::enc(artist),
            weather::enc(album),
            duration.round() as i64
        );
        if let Some(body) = weather::http(&url) {
            if let Ok(v) = serde_json::from_str::<Value>(&body) {
                if let Some(l) = from_value(&v) {
                    return Some(l);
                }
            }
        }
    }
    // forgiving search
    let url = format!(
        "https://lrclib.net/api/search?track_name={}&artist_name={}",
        weather::enc(track),
        weather::enc(artist)
    );
    if let Some(body) = weather::http(&url) {
        if let Ok(v) = serde_json::from_str::<Value>(&body) {
            if let Some(l) = best_from(&v, duration) {
                return Some(l);
            }
        }
    }
    // free-text last resort
    let q = format!("{} {}", artist, track);
    let url = format!("https://lrclib.net/api/search?q={}", weather::enc(&q));
    let body = weather::http(&url)?;
    let v: Value = serde_json::from_str(&body).ok()?;
    best_from(&v, duration)
}

/// Look up lyrics (synced when available, plain as `t = -1`). Blocking — call from a worker thread.
pub fn fetch(title: &str, artist: &str, album: &str, duration: f64) -> Option<Vec<Line>> {
    if title.trim().is_empty() {
        return None;
    }
    for (a, t) in candidates(title, artist) {
        if let Some(l) = try_pair(&a, &t, album, duration) {
            return Some(l);
        }
    }
    None
}

/// True when the lines carry timings.
pub fn is_synced(lines: &[Line]) -> bool {
    lines.first().map(|l| l.t >= 0.0).unwrap_or(false)
}

/// Index of the line playing at `pos` (0 when before the first line).
pub fn index_at(lines: &[Line], pos: f64) -> usize {
    let mut idx = 0;
    for (i, l) in lines.iter().enumerate() {
        if l.t <= pos + 0.05 {
            idx = i;
        } else {
            break;
        }
    }
    idx
}
