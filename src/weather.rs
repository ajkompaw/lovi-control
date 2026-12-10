//! Weather via Open-Meteo (no API key). Uses curl.exe for HTTPS so no TLS stack is added.

use serde_json::Value;
use std::path::Path;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const CONFIG: &str = "weather-config.json";
pub const CACHE: &str = "weather.json";

#[derive(Clone, Default)]
pub struct Day {
    pub code: i32,
    pub hi: f64,
    pub lo: f64,
}

#[derive(Clone, Default)]
pub struct Wx {
    pub ok: bool,
    pub city: String,
    pub unit: String,
    pub temp: f64,
    pub feels: f64,
    pub hum: i64,
    pub wind: f64,
    pub code: i32,
    pub night: bool,
    pub days: Vec<Day>,
}

pub fn http(url: &str) -> Option<String> {
    let mut cmd = Command::new("curl");
    cmd.args(["-s", "-L", "--max-time", "12", "-A", "LoviControl/1.0", url]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).to_string();
    if s.trim().is_empty() {
        None
    } else {
        Some(s)
    }
}

pub fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

/// city name -> (lat, lon, resolved name)
pub fn geocode(city: &str) -> Option<(f64, f64, String)> {
    let url = format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=1&language=en&format=json",
        enc(city)
    );
    let v: Value = serde_json::from_str(&http(&url)?).ok()?;
    let r = v.get("results")?.get(0)?;
    let lat = r.get("latitude")?.as_f64()?;
    let lon = r.get("longitude")?.as_f64()?;
    let name = r
        .get("name")
        .and_then(|x| x.as_str())
        .unwrap_or(city)
        .to_string();
    Some((lat, lon, name))
}

/// Read the saved config: (lat, lon, unit, city).
pub fn read_config(dir: &Path) -> Option<(f64, f64, String, String)> {
    let txt = std::fs::read_to_string(dir.join(CONFIG)).ok()?;
    let v: Value = serde_json::from_str(&txt).ok()?;
    Some((
        v.get("lat")?.as_f64()?,
        v.get("lon")?.as_f64()?,
        v.get("unit").and_then(|x| x.as_str()).unwrap_or("C").to_string(),
        v.get("city").and_then(|x| x.as_str()).unwrap_or("").to_string(),
    ))
}

pub fn write_config(dir: &Path, city: &str, lat: f64, lon: f64, unit: &str) -> std::io::Result<()> {
    let v = serde_json::json!({ "city": city, "lat": lat, "lon": lon, "unit": unit });
    std::fs::write(dir.join(CONFIG), serde_json::to_string_pretty(&v).unwrap_or_default())
}

pub fn fetch(lat: f64, lon: f64, city: &str, unit: &str) -> Option<Wx> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.4}&longitude={lon:.4}\
         &current=temperature_2m,relative_humidity_2m,apparent_temperature,is_day,weather_code,wind_speed_10m\
         &daily=weather_code,temperature_2m_max,temperature_2m_min&forecast_days=3&timezone=auto"
    );
    let v: Value = serde_json::from_str(&http(&url)?).ok()?;
    let cur = v.get("current")?;
    let daily = v.get("daily");
    let mut days = Vec::new();
    if let Some(d) = daily {
        let codes = d.get("weather_code").and_then(|x| x.as_array());
        let his = d.get("temperature_2m_max").and_then(|x| x.as_array());
        let los = d.get("temperature_2m_min").and_then(|x| x.as_array());
        for i in 0..3 {
            let code = codes.and_then(|a| a.get(i)).and_then(|x| x.as_i64()).unwrap_or(0) as i32;
            let hi = his.and_then(|a| a.get(i)).and_then(|x| x.as_f64()).unwrap_or(0.0);
            let lo = los.and_then(|a| a.get(i)).and_then(|x| x.as_f64()).unwrap_or(0.0);
            days.push(Day { code, hi, lo });
        }
    }
    Some(Wx {
        ok: true,
        city: city.to_string(),
        unit: unit.to_string(),
        temp: cur.get("temperature_2m").and_then(|x| x.as_f64()).unwrap_or(0.0),
        feels: cur.get("apparent_temperature").and_then(|x| x.as_f64()).unwrap_or(0.0),
        hum: cur.get("relative_humidity_2m").and_then(|x| x.as_i64()).unwrap_or(0),
        wind: cur.get("wind_speed_10m").and_then(|x| x.as_f64()).unwrap_or(0.0),
        code: cur.get("weather_code").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
        night: cur.get("is_day").and_then(|x| x.as_i64()).unwrap_or(1) == 0,
        days,
    })
}

pub fn save_cache(dir: &Path, w: &Wx) {
    let v = serde_json::json!({
        "ok": w.ok,
        "city": w.city,
        "unit": w.unit,
        "temp": w.temp,
        "feels": w.feels,
        "hum": w.hum,
        "wind": w.wind,
        "code": w.code,
        "night": w.night,
        "days": w.days.iter().map(|d| serde_json::json!({"code": d.code, "hi": d.hi, "lo": d.lo})).collect::<Vec<_>>(),
    });
    let _ = std::fs::write(dir.join(CACHE), v.to_string());
}

/// Coarse icon family: 0 sun, 1 mostly clear, 2 partly, 3 cloudy, 4 fog, 5 drizzle, 6 rain, 7 snow, 8 storm
pub fn kind(code: i32) -> u8 {
    match code {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 3,
        45 | 48 => 4,
        51..=57 => 5,
        61..=67 | 80..=82 => 6,
        71..=77 | 85 | 86 => 7,
        95..=99 => 8,
        _ => 3,
    }
}

pub fn label(code: i32) -> &'static str {
    match code {
        0 => "Clear",
        1 => "Mostly clear",
        2 => "Partly cloudy",
        3 | 4 => "Cloudy",
        45 | 48 => "Fog",
        51..=57 => "Drizzle",
        61..=67 | 80..=82 => "Rain",
        71..=77 | 85 | 86 => "Snow",
        95..=99 => "Storm",
        _ => "Cloudy",
    }
}
