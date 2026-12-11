//! Panel health: display settings, burn-in guard, test patterns and a link event log.

use std::fs;
use std::path::Path;

use image::{Rgb, RgbImage};
use serde::Deserialize;

use crate::Painter;

#[derive(Deserialize, Clone)]
pub struct PanelCfg {
    #[serde(default = "one")]
    pub brightness: f32,
    #[serde(default)]
    pub rotate: Option<u32>,
    #[serde(default)]
    pub burn_in: bool,
    #[serde(default = "sixty")]
    pub shift_min: u32,
    #[serde(default = "two")]
    pub shift_px: i32,
    #[serde(default)]
    pub auto_dim: bool,
    #[serde(default = "ten")]
    pub dim_after_min: u32,
    #[serde(default = "quarter")]
    pub dim_level: f32,
    #[serde(default)]
    pub attract: bool,
    #[serde(default = "ten")]
    pub attract_after_min: u32,
    #[serde(default)]
    pub night: bool,
    #[serde(default = "night_start")]
    pub night_start: String,
    #[serde(default = "night_end")]
    pub night_end: String,
}

fn one() -> f32 {
    1.0
}
fn sixty() -> u32 {
    60
}
fn two() -> i32 {
    2
}
fn ten() -> u32 {
    10
}
fn quarter() -> f32 {
    0.25
}
fn night_start() -> String {
    "23:30".into()
}
fn night_end() -> String {
    "07:00".into()
}

impl Default for PanelCfg {
    fn default() -> Self {
        Self {
            brightness: 1.0,
            rotate: None,
            burn_in: false,
            shift_min: 60,
            shift_px: 2,
            auto_dim: false,
            dim_after_min: 10,
            dim_level: 0.25,
            attract: false,
            attract_after_min: 10,
            night: false,
            night_start: "23:30".into(),
            night_end: "07:00".into(),
        }
    }
}

pub fn load(dir: &Path) -> PanelCfg {
    fs::read_to_string(dir.join("panel-config.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<PanelCfg>(&t).ok())
        .unwrap_or_default()
}

fn parse_hhmm(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let h: u32 = h.parse().ok()?;
    let m: u32 = m.parse().ok()?;
    if h > 23 || m > 59 {
        return None;
    }
    Some(h * 60 + m)
}

/// True when the local clock is inside the night window (wraps midnight).
pub fn night_now(cfg: &PanelCfg) -> bool {
    if !cfg.night {
        return false;
    }
    let (Some(start), Some(end)) = (parse_hhmm(&cfg.night_start), parse_hhmm(&cfg.night_end)) else {
        return false;
    };
    if start == end {
        return false;
    }
    let now = chrono::Local::now();
    let mins = now.format("%H").to_string().parse::<u32>().unwrap_or(0) * 60
        + now.format("%M").to_string().parse::<u32>().unwrap_or(0);
    if start < end {
        mins >= start && mins < end
    } else {
        mins >= start || mins < end
    }
}

/// Minutes since the last keyboard/mouse input.
pub fn idle_minutes() -> u64 {
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    unsafe {
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut info) == 0 {
            return 0;
        }
        let now = GetTickCount64();
        let last = info.dwTime as u64;
        now.saturating_sub(last) / 60_000
    }
}

/// Effective brightness for this frame: manual brightness, plus idle/auto dim.
pub fn effective_brightness(cfg: &PanelCfg) -> f32 {
    let mut b = cfg.brightness.clamp(0.15, 1.0);
    if cfg.auto_dim && idle_minutes() >= cfg.dim_after_min as u64 {
        b *= cfg.dim_level.clamp(0.05, 1.0);
    }
    b
}

pub fn apply_brightness(img: &mut RgbImage, factor: f32) {
    let f = factor.clamp(0.02, 1.0);
    if f >= 0.995 {
        return;
    }
    for p in img.pixels_mut() {
        for k in 0..3 {
            p[k] = (p[k] as f32 * f) as u8;
        }
    }
}

/// Pixel shift to spread wear: returns a small offset that cycles over a fixed set.
pub fn shift_offset(cfg: &PanelCfg) -> (i32, i32) {
    if !cfg.burn_in || cfg.shift_min == 0 || cfg.shift_px <= 0 {
        return (0, 0);
    }
    let steps = 4i64;
    let now = chrono::Local::now().timestamp() / 60;
    let step = (now / cfg.shift_min.max(1) as i64) % steps;
    let d = cfg.shift_px.max(1);
    match step {
        0 => (0, 0),
        1 => (d, 0),
        2 => (0, d),
        _ => (d, d),
    }
}

pub fn shift_image(img: RgbImage, dx: i32, dy: i32, bg: Rgb<u8>) -> RgbImage {
    if dx == 0 && dy == 0 {
        return img;
    }
    let (w, h) = (img.width() as i32, img.height() as i32);
    let mut out = RgbImage::from_pixel(img.width(), img.height(), bg);
    for y in 0..h {
        let sy = y - dy;
        if sy < 0 || sy >= h {
            continue;
        }
        for x in 0..w {
            let sx = x - dx;
            if sx < 0 || sx >= w {
                continue;
            }
            out.put_pixel(x as u32, y as u32, *img.get_pixel(sx as u32, sy as u32));
        }
    }
    out
}

pub fn append_event(dir: &Path, kind: &str, msg: &str) {
    use std::io::Write;
    let path = dir.join("link-events.jsonl");
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let line = serde_json::json!({
            "t": chrono::Local::now().format("%H:%M:%S").to_string(),
            "kind": kind,
            "msg": msg,
        });
        let _ = writeln!(f, "{line}");
    }
    // keep the file short
    if let Ok(txt) = fs::read_to_string(&path) {
        let lines: Vec<&str> = txt.lines().collect();
        if lines.len() > 200 {
            let keep = lines[lines.len() - 120..].join("\n");
            let _ = fs::write(&path, keep + "\n");
        }
    }
}

/// Built-in test patterns: colour bars, ramps, steps, solid fields, grid.
pub fn pattern(name: &str, p: &Painter) -> Option<RgbImage> {
    let (w, h) = (480u32, 480u32);
    let mut img = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
    match name {
        "bars" => {
            let cols = [
                Rgb([255, 255, 255]),
                Rgb([255, 255, 0]),
                Rgb([0, 255, 255]),
                Rgb([0, 255, 0]),
                Rgb([255, 0, 255]),
                Rgb([255, 0, 0]),
                Rgb([0, 0, 255]),
                Rgb([16, 16, 16]),
            ];
            let bw = w as i32 / 8;
            for (i, c) in cols.iter().enumerate() {
                for y in 0..h as i32 {
                    for x in 0..bw {
                        let px = i as i32 * bw + x;
                        if px < w as i32 {
                            img.put_pixel(px as u32, y as u32, *c);
                        }
                    }
                }
            }
            // 0-100% grey strip at the bottom for black level / clipping
            for x in 0..w as i32 {
                let v = (x as f32 / w as f32 * 255.0) as u8;
                for y in (h as i32 - 48)..h as i32 {
                    img.put_pixel(x as u32, y as u32, Rgb([v, v, v]));
                }
            }
            p.text(&mut img, 14.0, 8, 8, "COLOUR BARS", Rgb([255, 255, 255]), &None, Some(true), None, None);
        }
        "ramp" => {
            for x in 0..w as i32 {
                let v = (x as f32 / (w as f32 - 1.0) * 255.0) as u8;
                for y in 0..h as i32 {
                    img.put_pixel(x as u32, y as u32, Rgb([v, v, v]));
                }
            }
        }
        "steps" => {
            for i in 0..11 {
                let v = (i as f32 / 10.0 * 255.0) as u8;
                let x0 = i * (w as i32 / 11);
                let x1 = (i + 1) * (w as i32 / 11);
                for x in x0..x1 {
                    for y in 100..380 {
                        if x >= 0 && x < w as i32 {
                            img.put_pixel(x as u32, y as u32, Rgb([v, v, v]));
                        }
                    }
                }
            }
            p.text(&mut img, 16.0, 10, 20, "GAMMA STEPS 0-100%", Rgb([240, 240, 240]), &None, Some(true), None, None);
        }
        "grid" => {
            for x in (0..w as i32).step_by(40) {
                for y in 0..h as i32 {
                    img.put_pixel(x as u32, y as u32, Rgb([90, 90, 90]));
                }
            }
            for y in (0..h as i32).step_by(40) {
                for x in 0..w as i32 {
                    img.put_pixel(x as u32, y as u32, Rgb([90, 90, 90]));
                }
            }
            for x in 0..w as i32 {
                img.put_pixel(x as u32, 0, Rgb([255, 255, 255]));
                img.put_pixel(x as u32, h - 1, Rgb([255, 255, 255]));
            }
            for y in 0..h as i32 {
                img.put_pixel(0, y as u32, Rgb([255, 255, 255]));
                img.put_pixel(w - 1, y as u32, Rgb([255, 255, 255]));
            }
            for y in 160..320 {
                img.put_pixel(240, y as u32, Rgb([255, 255, 255]));
            }
            for x in 160..320 {
                img.put_pixel(x as u32, 240, Rgb([255, 255, 255]));
            }
        }
        "white" | "grey" | "red" | "green" | "blue" | "black" => {
            let c = match name {
                "white" => Rgb([255, 255, 255]),
                "grey" => Rgb([128, 128, 128]),
                "red" => Rgb([255, 0, 0]),
                "green" => Rgb([0, 255, 0]),
                "blue" => Rgb([0, 0, 255]),
                _ => Rgb([0, 0, 0]),
            };
            img = RgbImage::from_pixel(w, h, c);
        }
        _ => return None,
    }
    Some(img)
}
