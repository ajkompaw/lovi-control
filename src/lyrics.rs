//! Synced lyrics via LRCLIB (open database, no API key).

use serde_json::Value;

use crate::weather;

#[derive(Clone, Default)]
pub struct Line {
    pub t: f64,
    pub text: String,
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
            out.push(Line { t, text: text.clone() });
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
            .map(|text| Line { t: -1.0, text })
            .collect();
        if !lines.is_empty() {
            return Some(lines);
        }
    }
    None
}

/// Look up lyrics (synced when available, plain as `t = -1`). Blocking — call from a worker thread.
pub fn fetch(title: &str, artist: &str, album: &str, duration: f64) -> Option<Vec<Line>> {
    if title.trim().is_empty() {
        return None;
    }
    let url = format!(
        "https://lrclib.net/api/get?track_name={}&artist_name={}&album_name={}&duration={}",
        weather::enc(title),
        weather::enc(artist),
        weather::enc(album),
        duration.round().max(0.0) as i64
    );
    if let Some(body) = weather::http(&url) {
        if let Ok(v) = serde_json::from_str::<Value>(&body) {
            if let Some(l) = from_value(&v) {
                return Some(l);
            }
        }
    }
    // fall back to a fuzzy search: exact matches often carry no timings
    let url = format!(
        "https://lrclib.net/api/search?track_name={}&artist_name={}",
        weather::enc(title),
        weather::enc(artist)
    );
    let body = weather::http(&url)?;
    let arr: Value = serde_json::from_str(&body).ok()?;
    for item in arr.as_array()?.iter().take(5) {
        if let Some(l) = from_value(item) {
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
