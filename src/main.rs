#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(windows)]
use std::os::windows::process::CommandExt;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// lovi-rust: native driver for LovingCool / TXW818 480x480 LCD.
// Protocol confirmed against the vendor app + working Python client.

mod smtc;
mod fps;
mod audio;
mod lyrics;
mod panel;
mod weather;
mod digoo_style;
mod romanize;
mod themes;

use ab_glyph::{FontArc, PxScale};
use anyhow::{anyhow, Context, Result};
use image::{Rgb, RgbImage};
use jpeg_encoder::{ColorType as JColor, Encoder as JpegEnc, SamplingFactor};
use imageproc::{
    drawing::{draw_filled_circle_mut, draw_filled_rect_mut, draw_text_mut},
    rect::Rect,
};
use serde::Deserialize;
use std::collections::{HashMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::future::IntoFuture;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command as ProcCommand;
use std::time::{Duration, Instant, SystemTime};

const VID: u16 = 0x33c3;
const PID: u16 = 0x7791;
const W: u32 = 480;
const H: u32 = 480;
const BAUD: u32 = 2_000_000;

const BG: Rgb<u8> = Rgb([10, 14, 20]);
const PANEL: Rgb<u8> = Rgb([26, 34, 44]);
const ACCENT: Rgb<u8> = Rgb([0, 226, 140]);
const CYAN: Rgb<u8> = Rgb([34, 211, 238]);
const MUTED: Rgb<u8> = Rgb([130, 145, 160]);
const WHITE: Rgb<u8> = Rgb([235, 240, 245]);

fn log_line(msg: &str) {
    let path = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("lovi.log")))
        .unwrap_or_else(|| PathBuf::from("lovi.log"));
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} {}", chrono::Local::now().format("%H:%M:%S"), msg);
    }
}

/* ------------------------------- themes -------------------------------- */

#[derive(Deserialize, Clone, Default)]
struct Config {
    #[serde(default)]
    bg: Option<String>,
    #[serde(default)]
    scrim: Option<f32>,
    #[serde(default)]
    palette: Option<String>,
    #[serde(default)]
    widgets: Vec<Widget>,
    #[serde(default)]
    renderer: Option<String>,
    #[serde(default)]
    accent: Option<String>,
    #[serde(default)]
    accent2: Option<String>,
    #[serde(default)]
    muted_color: Option<String>,
    #[serde(default)]
    text_color: Option<String>,
    #[serde(default)]
    bg2: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    show_title: Option<bool>,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    cpu_label: Option<String>,
    #[serde(default)]
    gpu_label: Option<String>,
    #[serde(default)]
    clock_24h: Option<bool>,
    #[serde(default)]
    glow: Option<f32>,
    #[serde(default)]
    elements: std::collections::HashMap<String, digoo_style::Elem>,
}

#[derive(Deserialize, Clone, Default)]
struct Widget {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)] x: i32,
    #[serde(default)] y: i32,
    #[serde(default)] w: i32,
    #[serde(default)] h: i32,
    #[serde(default)] size: f32,
    #[serde(default)] text: Option<String>,
    #[serde(default)] metric: Option<String>,
    #[serde(default)] color: Option<String>,
    #[serde(default)] bg: Option<String>,
    #[serde(default)] format: Option<String>,
    #[serde(default)] path: Option<String>,
    #[serde(default)] label: Option<String>,
    #[serde(default)] thickness: Option<i32>,
    #[serde(default)] max: Option<f64>,
    #[serde(default)] font: Option<String>,
    #[serde(default)] bold: Option<bool>,
    #[serde(default)] italic: Option<bool>,
    #[serde(default)] underline: Option<bool>,
    #[serde(default)] opacity: Option<f32>,
    #[serde(default)] title: Option<String>,
    #[serde(default)] title_pos: Option<String>,
    #[serde(default)] show_value: Option<bool>,
    #[serde(default)] radius: Option<i32>,
    #[serde(default)] label_color: Option<String>,
    #[serde(default)] value_color: Option<String>,
    #[serde(default)] label_size: Option<f32>,
    #[serde(default)] value_size: Option<f32>,
    #[serde(default)] gradient: Option<bool>,
    #[serde(default)] gradient_color: Option<String>,
    #[serde(default)] show_art: Option<bool>,
    #[serde(default)] show_artist: Option<bool>,
    #[serde(default)] show_progress: Option<bool>,
    #[serde(default)] art_size: Option<i32>,
#[serde(default)] days: Option<i32>,
    #[serde(default)] show_graph: Option<bool>,
    #[serde(default)] bars: Option<i32>,
    #[serde(default)] style: Option<String>,
    #[serde(default)] lines: Option<i32>,
    #[serde(default)] hl_bg: Option<String>,
    #[serde(default)] hl_pad: Option<i32>,
    #[serde(default)] show_label: Option<bool>,
}

type Hist = HashMap<String, VecDeque<f64>>;
type ImgCache = HashMap<String, RgbImage>;
type Anim = HashMap<String, f32>;

fn metric_label(m: &str) -> &'static str {
    match m {
        "cpu" => "CPU",
        "cpu_load" => "CPU",
        "cpu_temp" | "cpu_temp_deg" => "CPU TEMP",
        "cpu_clock" => "CPU CLOCK",
        "gpu" => "GPU",
        "gpu_load" => "GPU",
        "gpu_temp" | "gpu_temp_deg" => "GPU TEMP",
        "ram" | "ram_pct" | "ram_load" => "RAM",
        "disk" | "disk_pct" => "DISK",
        "uptime" => "UPTIME",
        "gpu_power" => "GPU POWER",
        "gpu_fan" => "GPU FAN",
        "vram" | "vram_pct" | "vram_load" | "gpu_vram" => "VRAM",
        "net_down" | "net_up" => "NETWORK",
        "ping" => "PING",
        _ => "",
    }
}

fn blend(dst: &mut RgbImage, src: &RgbImage, a: f32) {
    let a = a.clamp(0.0, 1.0);
    for (d, s) in dst.pixels_mut().zip(src.pixels()) {
        for i in 0..3 {
            d[i] = (d[i] as f32 * (1.0 - a) + s[i] as f32 * a) as u8;
        }
    }
}
fn parse_rgba(s: &Option<String>, d: (Rgb<u8>, u8)) -> (Rgb<u8>, u8) {
    let Some(s) = s else { return d };
    let h = s.trim_start_matches('#');
    if h.len() == 6 {
        if let Ok(n) = u32::from_str_radix(h, 16) {
            return (
                Rgb([((n >> 16) & 0xFF) as u8, ((n >> 8) & 0xFF) as u8, (n & 0xFF) as u8]),
                255,
            );
        }
    } else if h.len() == 8 {
        if let Ok(n) = u32::from_str_radix(h, 16) {
            return (
                Rgb([((n >> 24) & 0xFF) as u8, ((n >> 16) & 0xFF) as u8, ((n >> 8) & 0xFF) as u8]),
                (n & 0xFF) as u8,
            );
        }
    }
    d
}

fn parse_color(s: &Option<String>, fallback: Rgb<u8>) -> Rgb<u8> {
    let Some(s) = s else { return fallback };
    let h = s.trim_start_matches('#');
    if h.len() != 6 {
        return fallback;
    }
    let n = u32::from_str_radix(h, 16).unwrap_or(0);
    Rgb([((n >> 16) & 0xFF) as u8, ((n >> 8) & 0xFF) as u8, (n & 0xFF) as u8])
}

fn load_config(path: &Path) -> Result<Config> {
    let text = fs::read_to_string(path)?;
    Ok(serde_json::from_str(&text)?)
}

fn resolve_theme(arg: Option<&String>) -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    let dirs = [exe_dir.join("themes"), PathBuf::from("themes")];
    let pick = |name: &str| -> PathBuf {
        for d in &dirs {
            let p = d.join(format!("{name}.json"));
            if p.exists() {
                return p;
            }
        }
        dirs[0].join(format!("{name}.json"))
    };
    match arg {
        Some(a) if a.contains('/') || a.contains('\\') || a.ends_with(".json") => PathBuf::from(a),
        Some(a) => pick(a),
        None => {
            let p = pick("midnight");
            if p.exists() { p } else { pick("default") }
        }
    }
}

/* ---------------------------- command channel --------------------------- */

#[derive(Deserialize, Clone, Debug, PartialEq)]
struct Crop {
    x: u32,
    y: u32,
    size: u32,
}

#[derive(Deserialize, Clone, Debug)]
struct Command {
    #[serde(default)]
    mode: String,
    #[serde(default)]
    theme: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    crop: Option<Crop>,
    #[serde(default)]
    fps: Option<u32>,
    #[serde(default)]
    rotate: Option<u32>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    video: Option<bool>,
    #[serde(default)]
    test: Option<String>,
}

impl Default for Command {
    fn default() -> Self {
        Self {
            mode: "dashboard".into(),
            theme: Some("midnight".into()),
            path: None,
            crop: None,
            fps: Some(20),
            rotate: None,
                    format: None,
            video: None,
            test: None,
        }
    }
}

fn app_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn poll_command(path: &Path, stamp: &mut Option<SystemTime>, cmd: &mut Command) -> bool {
    let Some(meta) = fs::metadata(path).ok() else { return false };
    let Some(st) = meta.modified().ok() else { return false };
    if Some(st) == *stamp {
        return false;
    }
    *stamp = Some(st);
    if let Ok(text) = fs::read_to_string(path) {
        if let Ok(c) = serde_json::from_str::<Command>(&text) {
            *cmd = c;
            return true;
        }
    }
    false
}

fn write_status(dir: &Path, mode: &str, fps: f64, err: Option<&str>) {
    let v = serde_json::json!({
        "mode": mode,
        "fps": (fps * 10.0).round() / 10.0,
        "connected": err.is_none(),
        "error": err,
        "time": chrono::Local::now().to_rfc3339(),
    });
    let tmp = dir.join("status.tmp");
    if fs::write(&tmp, v.to_string()).is_ok() {
        let _ = fs::rename(&tmp, dir.join("status.json"));
    }
}

fn square_fit(img: &RgbImage, crop: Option<&Crop>) -> RgbImage {
    use image::imageops::{crop_imm, overlay, resize, FilterType};
    match crop {
        Some(c) => {
            let x = c.x.min(img.width().saturating_sub(1));
            let y = c.y.min(img.height().saturating_sub(1));
            let s = c.size.min(img.width() - x).min(img.height() - y).max(1);
            let sub = crop_imm(img, x, y, s, s).to_image();
            resize(&sub, W, H, FilterType::Lanczos3)
        }
        None => {
            let scale = (W as f64 / img.width() as f64).min(H as f64 / img.height() as f64);
            let w = ((img.width() as f64 * scale).round() as u32).max(1);
            let h = ((img.height() as f64 * scale).round() as u32).max(1);
            let scaled = resize(img, w, h, FilterType::Lanczos3);
            let mut out = RgbImage::from_pixel(W, H, Rgb([0, 0, 0]));
            overlay(&mut out, &scaled, ((W - w) / 2) as i64, ((H - h) / 2) as i64);
            out
        }
    }
}

fn apply_rotation(img: RgbImage, deg: u32) -> RgbImage {
    match deg % 360 {
        90 => image::imageops::rotate90(&img),
        180 => image::imageops::rotate180(&img),
        270 => image::imageops::rotate270(&img),
        _ => img,
    }
}

/* ------------------------------- link ---------------------------------- */

struct Link {
    port: Box<dyn serialport::SerialPort>,
    wrapped: bool,
    live: bool,
}

fn find_port() -> Option<String> {
    for p in serialport::available_ports().ok()? {
        if let serialport::SerialPortType::UsbPort(info) = p.port_type {
            if info.vid == VID && info.pid == PID {
                return Some(p.port_name);
            }
        }
    }
    None
}

impl Link {
    fn open() -> Result<Self> {
        let name = find_port().ok_or_else(|| anyhow!("LCD not found (33C3:7791)"))?;
        let mut port = serialport::new(&name, BAUD)
            .timeout(Duration::from_millis(60))
            .open()
            .with_context(|| format!("opening {name} (another app may hold it)"))?;
        let _ = port.write_data_terminal_ready(true);
        std::thread::sleep(Duration::from_millis(250));
        let _ = port.clear(serialport::ClearBuffer::Input);
        Ok(Self { port, wrapped: false, live: false })
    }

    fn cmd_frame(key: u8, payload: &[u8]) -> Vec<u8> {
        let total = payload.len() + 7;
        let mut f = vec![0x55, 0xAA, (total & 0xFF) as u8, (total >> 8) as u8, key];
        f.extend_from_slice(payload);
        let sum: u32 = f.iter().map(|b| *b as u32).sum();
        f.push((sum & 0xFF) as u8);
        f.push(((sum >> 8) & 0xFF) as u8);
        f
    }

    fn read_response(&mut self) -> Option<Vec<u8>> {
        std::thread::sleep(Duration::from_millis(220));
        let mut buf = vec![0u8; 8192];
        let mut out = Vec::new();
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(1200) {
            match self.port.read(&mut buf) {
                Ok(n) if n > 0 => {
                    out.extend_from_slice(&buf[..n]);
                    if out.len() >= 5 {
                        let need = (out[2] as usize) | ((out[3] as usize) << 8);
                        if need > 0 && out.len() >= need {
                            return Some(out[..need].to_vec());
                        }
                    }
                }
                _ => {
                    if !out.is_empty() { break; }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
        if out.is_empty() { None } else { Some(out) }
    }

    fn send_cmd(&mut self, key: u8, payload: &[u8], expect: bool) -> Result<Option<serde_json::Value>> {
        let f = Self::cmd_frame(key, payload);
        self.port.write_all(&f)?;
        self.port.flush()?;
        if !expect { return Ok(None); }
        let raw = self.read_response().ok_or_else(|| anyhow!("no response to 0x{key:02X}"))?;
        if raw.len() < 8 { return Ok(None); }
        Ok(serde_json::from_slice(&raw[5..raw.len() - 2]).ok())
    }

    fn info(&mut self) -> Result<serde_json::Value> {
        let resp = self.send_cmd(0x06, &[], true)?.unwrap_or_default();
        Ok(resp.get("data").cloned().unwrap_or(resp))
    }

    fn start_live(&mut self) -> Result<()> {
        if !self.live {
            self.send_cmd(0x11, &[], false)?;
            self.live = true;
        }
        Ok(())
    }

    fn clear(&mut self) {
        let _ = self.port.write_all(&[0xFF, 0xD9, 0xFF, 0xD9]);
        let _ = self.port.write_all(&[0x00, 0x00, 0x00, 0x00]);
        let _ = self.port.flush();
    }

    fn keepalive(&mut self) {
        let f = Self::cmd_frame(0x11, &[]);
        let _ = self.port.write_all(&f);
        let _ = self.port.flush();
    }

    fn send_jpeg(&mut self, jpeg: &[u8]) -> Result<()> {
        self.start_live()?;
        let mut buf = Vec::with_capacity(jpeg.len() + 8);
        if self.wrapped {
            buf.extend_from_slice(&(jpeg.len() as u32).to_le_bytes());
            buf.extend_from_slice(jpeg);
            let sum: u32 = buf.iter().map(|b| *b as u32).sum();
            buf.push((sum & 0xFF) as u8);
            buf.push(((sum >> 8) & 0xFF) as u8);
        } else {
            buf.extend_from_slice(jpeg);
        }
        for slab in buf.chunks(16 * 1024) {
            self.port.write_all(slab)?;
        }
        self.port.flush()?;
        Ok(())
    }
}

/* ------------------------------ sensors -------------------------------- */

// MSI Afterburner publishes CPU/GPU sensors in the "MAHMSharedMemory" section.
// Entry layout: 5 x 260-byte strings, then a float at +1300.
fn abr_cpu_temp() -> Option<u32> {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Memory::{MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ};

    unsafe {
        let name: Vec<u16> = "MAHMSharedMemory\0".encode_utf16().collect();
        let h = OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr());
        if h.is_null() {
            return None;
        }
        let view = MapViewOfFile(h, FILE_MAP_READ, 0, 0, 65536);
        if view.Value.is_null() {
            CloseHandle(h);
            return None;
        }
        let p = view.Value as *const u8;
        let data = std::slice::from_raw_parts(p, 65536);
        let mut found = None;
        let mut i = 0usize;
        while i + 1304 < data.len() {
            if &data[i..i + 3] == b"CPU" {
                let ne = data[i..i + 64].iter().position(|&b| b == 0).unwrap_or(64);
                let nm = String::from_utf8_lossy(&data[i..i + ne]);
                let ue = data[i + 260..i + 268].iter().position(|&b| b == 0).unwrap_or(8);
                let unit = String::from_utf8_lossy(&data[i + 260..i + 260 + ue]);
                let val = f32::from_le_bytes([data[i + 1300], data[i + 1301], data[i + 1302], data[i + 1303]]);
                if nm.contains("temperature") && unit.contains('C') && val > 5.0 && val < 130.0 {
                    found = Some(val.round() as u32);
                    break;
                }
            }
            i += 1;
        }
        UnmapViewOfFile(view);
        CloseHandle(h);
        found
    }
}

#[derive(Default)]
struct Stats {
    cpu: f32,
    cpu_temp: Option<u32>,
    gpu: Option<u32>,
    gpu_temp: Option<u32>,
    mem_used: f64,
    mem_total: f64,
    disk_free: f64,
    disk_total: f64,
    cpu_clock: f64,
    uptime_s: u64,
    gpu_power: Option<u32>,
    gpu_fan: Option<u32>,
    gpu_hotspot: Option<u32>,
    vram_used: Option<f64>,
    vram_total: Option<f64>,
    cores: Vec<f32>,
    net_down: f64,
    net_up: f64,
    ping_ms: Option<u32>,
}

struct Sensors {
    sys: sysinfo::System,
    nvml: Option<nvml_wrapper::Nvml>,
    nets: sysinfo::Networks,
    prev_net: (u64, u64),
    prev_net_at: Instant,
    ping: std::sync::Arc<std::sync::atomic::AtomicU32>,
}

impl Sensors {
    fn new() -> Self {
        use sysinfo::System;
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        sys.refresh_cpu_usage();
        let nets = sysinfo::Networks::new_with_refreshed_list();
        let ping = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let p2 = ping.clone();
        std::thread::spawn(move || loop {
            let mut c = ProcCommand::new("ping");
            c.args(["-n", "1", "-w", "1200", "1.1.1.1"]);
            #[cfg(windows)]
            c.creation_flags(CREATE_NO_WINDOW);
            let ms = match c.output() {
                Ok(o) => {
                    let s = String::from_utf8_lossy(&o.stdout);
                    if let Some(i) = s.find("time<") {
                        s[i + 5..].chars().take_while(|ch| ch.is_ascii_digit()).collect::<String>().parse::<u32>().unwrap_or(1)
                    } else if let Some(i) = s.find("time=") {
                        s[i + 5..].chars().take_while(|ch| ch.is_ascii_digit()).collect::<String>().parse::<u32>().unwrap_or(0)
                    } else {
                        0
                    }
                }
                Err(_) => 0,
            };
            p2.store(ms, std::sync::atomic::Ordering::Relaxed);
            std::thread::sleep(Duration::from_secs(5));
        });
        Self {
            sys,
            nvml: nvml_wrapper::Nvml::init().ok(),
            nets,
            prev_net: (0, 0),
            prev_net_at: Instant::now() - Duration::from_secs(1),
            ping,
        }
    }

    fn read(&mut self) -> Stats {
        use sysinfo::{Disks, System};
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        let mut st = Stats {
            cpu: self.sys.global_cpu_usage(),
            cpu_temp: abr_cpu_temp(),
            mem_used: self.sys.used_memory() as f64 / 1_073_741_824.0,
            mem_total: self.sys.total_memory() as f64 / 1_073_741_824.0,
            uptime_s: System::uptime(),
            ..Default::default()
        };
        if let Some(nvml) = &self.nvml {
            if let Ok(dev) = nvml.device_by_index(0) {
                if let Ok(u) = dev.utilization_rates() { st.gpu = Some(u.gpu); }
                if let Ok(p) = dev.power_usage() { st.gpu_power = Some(p / 1000); }
                if let Ok(f) = dev.fan_speed(0) { st.gpu_fan = Some(f); }
                if let Ok(m) = dev.memory_info() { st.vram_used = Some(m.used as f64 / 1_073_741_824.0); st.vram_total = Some(m.total as f64 / 1_073_741_824.0); }
                if let Ok(t) = dev.temperature(nvml_wrapper::enum_wrappers::device::TemperatureSensor::Gpu) {
                    st.gpu_temp = Some(t);
                }
            }
        }
        st.cores = self.sys.cpus().iter().map(|c| c.cpu_usage()).collect();
        let n = self.sys.cpus().len().max(1) as f64;
        st.cpu_clock = self.sys.cpus().iter().map(|c| c.frequency() as f64).sum::<f64>() / n / 1000.0;
        self.nets.refresh(true);
        let (mut rx, mut tx) = (0u64, 0u64);
        for (_n, d) in self.nets.iter() {
            rx += d.received();
            tx += d.transmitted();
        }
        let dt = self.prev_net_at.elapsed().as_secs_f64().max(0.001);
        if self.prev_net.0 > 0 {
            st.net_down = rx.saturating_sub(self.prev_net.0) as f64 / dt / 1e6;
            st.net_up = tx.saturating_sub(self.prev_net.1) as f64 / dt / 1e6;
        }
        self.prev_net = (rx, tx);
        self.prev_net_at = Instant::now();
        let pm = self.ping.load(std::sync::atomic::Ordering::Relaxed);
        st.ping_ms = if pm > 0 { Some(pm) } else { None };
        let disks = Disks::new_with_refreshed_list();
        for d in disks.list() {
            if d.mount_point().to_string_lossy().to_uppercase().starts_with("C:") {
                st.disk_free = d.available_space() as f64 / 1_073_741_824.0;
                st.disk_total = d.total_space() as f64 / 1_073_741_824.0;
            }
        }
        st
    }
}

fn metric(st: &Stats, name: &str) -> (String, f64) {
    let ram_pct = if st.mem_total > 0.0 { st.mem_used / st.mem_total * 100.0 } else { 0.0 };
    let disk_pct = if st.disk_total > 0.0 { (1.0 - st.disk_free / st.disk_total) * 100.0 } else { 0.0 };
    match name {
        "cpu" => (format!("{:.0} %", st.cpu), st.cpu as f64),
        "cpu_load" => (format!("{:.0}%", st.cpu), st.cpu as f64),
        "cpu_temp" => match st.cpu_temp {
            Some(t) => (format!("{t} C"), t as f64),
            None => ("--".into(), 0.0),
        },
        "cpu_temp_deg" => match st.cpu_temp {
            Some(t) => (format!("{t}\u{00b0}"), t as f64),
            None => ("--".into(), 0.0),
        },
        "cpu_clock" => (format!("{:.2} GHz", st.cpu_clock), (st.cpu_clock / 5.8 * 100.0).clamp(0.0, 100.0)),
        "gpu" => match st.gpu {
            Some(g) => (format!("{g} %"), g as f64),
            None => ("--".into(), 0.0),
        },
        "gpu_load" => match st.gpu {
            Some(g) => (format!("{g}%"), g as f64),
            None => ("--".into(), 0.0),
        },
        "gpu_temp" => match st.gpu_temp {
            Some(t) => (format!("{t} C"), t as f64),
            None => ("--".into(), 0.0),
        },
        "gpu_temp_deg" => match st.gpu_temp {
            Some(t) => (format!("{t}\u{00b0}"), t as f64),
            None => ("--".into(), 0.0),
        },
        "ram_load" => (format!("{ram_pct:.0}%"), ram_pct),
        "vram_load" => match (st.vram_used, st.vram_total) {
            (Some(u), Some(t)) if t > 0.0 => (format!("{:.0}%", u / t * 100.0), u / t * 100.0),
            _ => ("--".into(), 0.0),
        },
        "gpu_vram" => match (st.vram_used, st.vram_total) {
            (Some(u), Some(t)) => (format!("{:.1} / {:.0} GB", u, t), if t > 0.0 { u / t * 100.0 } else { 0.0 }),
            _ => ("--".into(), 0.0),
        },
        "ram" => (format!("{:.1} / {:.1} GB", st.mem_used, st.mem_total), ram_pct),
        "ram_pct" => (format!("{ram_pct:.0} %"), ram_pct),
        "disk" => (format!("{:.0} GB free", st.disk_free), disk_pct),
        "disk_pct" => (format!("{disk_pct:.0} %"), disk_pct),
        "uptime" => (format!("up {}h {}m", st.uptime_s / 3600, (st.uptime_s % 3600) / 60), 0.0),
        "gpu_power" => match st.gpu_power {
            Some(v) => (format!("{v} W"), v as f64),
            None => ("--".into(), 0.0),
        },
        "gpu_fan" => match st.gpu_fan {
            Some(v) => (format!("{v} %"), v as f64),
            None => ("--".into(), 0.0),
        },
        "vram" => match (st.vram_used, st.vram_total) {
            (Some(u), Some(t)) => (format!("{:.1} / {:.1} GB", u, t), if t > 0.0 { u / t * 100.0 } else { 0.0 }),
            _ => ("--".into(), 0.0),
        },
        "vram_pct" => match (st.vram_used, st.vram_total) {
            (Some(u), Some(t)) if t > 0.0 => (format!("{:.0} %", u / t * 100.0), u / t * 100.0),
            _ => ("--".into(), 0.0),
        },
        "net_down" => (format!("{:.1} MB/s", st.net_down), st.net_down * 10.0),
        "net_up" => (format!("{:.1} MB/s", st.net_up), st.net_up * 10.0),
        "ping" => match st.ping_ms {
            Some(v) => (format!("{v} ms"), v as f64),
            None => ("--".into(), 0.0),
        },
        _ => ("?".into(), 0.0),
    }
}

/* ------------------------------ render --------------------------------- */

struct Painter {
    fonts: std::cell::RefCell<HashMap<String, FontArc>>,
}

impl Painter {
    fn new() -> Result<Self> {
        Ok(Self { fonts: std::cell::RefCell::new(HashMap::new()) })
    }

    fn load_file(&self, key: &str, path: &std::path::Path) -> Option<FontArc> {
        if let Some(f) = self.fonts.borrow().get(key) {
            return Some(f.clone());
        }
        let data = fs::read(path).ok()?;
        let f = FontArc::try_from_vec(data).ok()?;
        self.fonts.borrow_mut().insert(key.to_string(), f.clone());
        Some(f)
    }

    fn font(&self, fam: &Option<String>, bold: Option<bool>, italic: Option<bool>) -> FontArc {
        let spec = fam.clone().unwrap_or_default();
        let bold = bold.unwrap_or(false);
        let italic = italic.unwrap_or(false);
        let key = format!("{spec}|{bold}|{italic}");
        if let Some(f) = self.fonts.borrow().get(&key) {
            return f.clone();
        }
        let base: std::path::PathBuf = if spec.contains('\\') || spec.contains('/') {
            std::path::PathBuf::from(&spec)
        } else if spec.to_ascii_lowercase().ends_with(".ttf") || spec.to_ascii_lowercase().ends_with(".otf") {
            let rel = app_dir().join(&spec);
            if rel.exists() {
                rel
            } else {
                std::path::PathBuf::from(format!(r"C:\Windows\Fonts\{spec}"))
            }
        } else {
            let name = if spec.trim().is_empty() { "segoeui" } else { spec.as_str() };
            std::path::PathBuf::from(format!(r"C:\Windows\Fonts\{name}.ttf"))
        };
        let stem = base
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "segoeui".into());
        let dir = base
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows\Fonts"));
        let variants: Vec<String> = if bold && italic {
            vec![format!("{stem}bi"), format!("{stem}z"), format!("{stem}bd"), format!("{stem}b")]
        } else if bold {
            vec![format!("{stem}bd"), format!("{stem}b")]
        } else if italic {
            vec![format!("{stem}i"), format!("{stem}z")]
        } else {
            vec![]
        };
        let mut chosen = base.clone();
        for v in variants {
            let p = dir.join(format!("{v}.ttf"));
            if p.exists() {
                chosen = p;
                break;
            }
        }
        if let Some(f) = self.load_file(&key, &chosen) {
            return f;
        }
        if let Some(f) = self.load_file("__fallback", std::path::Path::new(r"C:\Windows\Fonts\segoeui.ttf")) {
            return f;
        }
        let data = fs::read(r"C:\Windows\Fonts\arial.ttf").unwrap_or_default();
        FontArc::try_from_vec(data).expect("no usable font")
    }

    #[allow(clippy::too_many_arguments)]
    fn text(
        &self,
        img: &mut RgbImage,
        size: f32,
        x: i32,
        y: i32,
        s: &str,
        c: Rgb<u8>,
        fam: &Option<String>,
        bold: Option<bool>,
        italic: Option<bool>,
        underline: Option<bool>,
    ) {
        let f = self.font(fam, bold, italic);
        draw_text_mut(img, c, x, y, PxScale::from(size), &f, s);
        if underline.unwrap_or(false) {
            let wpx = (s.chars().count() as f32 * size * 0.52) as i32;
            let yy = y + (size * 1.15) as i32;
            imageproc::drawing::draw_line_segment_mut(
                img,
                (x as f32, yy as f32),
                ((x + wpx) as f32, yy as f32),
                c,
            );
        }
    }
}

fn color_alpha(s: &Option<String>) -> f32 {
    if let Some(v) = s {
        let h = v.trim_start_matches('#');
        if h.len() == 8 {
            if let Ok(n) = u32::from_str_radix(&h[6..8], 16) {
                return n as f32 / 255.0;
            }
        }
    }
    1.0
}
fn lerp_rgb(a: Rgb<u8>, b: Rgb<u8>, t: f32) -> Rgb<u8> {
    let t = t.clamp(0.0, 1.0);
    Rgb([
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t) as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t) as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t) as u8,
    ])
}

fn arc_band(
    img: &mut RgbImage,
    cx: i32,
    cy: i32,
    r: i32,
    th: i32,
    start: f32,
    sweep: f32,
    c1: Rgb<u8>,
    c2: Rgb<u8>,
    gradient: bool,
    round_cap: bool,
) {
    let steps = ((sweep.abs() * (r as f32 + th as f32).max(8.0) / 10.0) as i32).max(360);
    let half = th as f32 / 2.0;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = (start + sweep * t).to_radians();
        let (sn, cs) = (a.sin(), a.cos());
        let col = if gradient { lerp_rgb(c1, c2, t) } else { c1 };
        let mut k = -half;
        while k <= half {
            let rr = r as f32 + k;
            let x = cx as f32 + rr * cs;
            let y = cy as f32 + rr * sn;
            if x >= 0.0 && y >= 0.0 && (x as i32) < W as i32 && (y as i32) < H as i32 {
                img.put_pixel(x as u32, y as u32, col);
            }
            k += 0.4;
        }
    }
    if round_cap && half >= 1.0 {
        let a0 = start.to_radians();
        let a1 = (start + sweep).to_radians();
        let c_start = if gradient { c1 } else { c1 };
        let c_end = if gradient { c2 } else { c1 };
        draw_filled_circle_mut(img, ((cx as f32 + r as f32 * a0.cos()) as i32, (cy as f32 + r as f32 * a0.sin()) as i32), half as i32, c_start);
        draw_filled_circle_mut(img, ((cx as f32 + r as f32 * a1.cos()) as i32, (cy as f32 + r as f32 * a1.sin()) as i32), half as i32, c_end);
    }
}
fn rounded_bar(
    img: &mut RgbImage,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    r: i32,
    fill_w: i32,
    track: Rgb<u8>,
    c1: Rgb<u8>,
    c2: Rgb<u8>,
    gradient: bool,
) {
    if w <= 0 || h <= 0 {
        return;
    }
    let r = r.max(0).min(w / 2).min(h / 2);
    for j in 0..h {
        for i in 0..w {
            let dx = if i < r { r - i } else if i >= w - r { i - (w - r - 1) } else { 0 };
            let dy = if j < r { r - j } else if j >= h - r { j - (h - r - 1) } else { 0 };
            if dx * dx + dy * dy > r * r {
                continue;
            }
            let px = x + i;
            let py = y + j;
            if px < 0 || py < 0 || px >= W as i32 || py >= H as i32 {
                continue;
            }
            let col = if i < fill_w {
                if gradient && fill_w > 1 {
                    lerp_rgb(c1, c2, i as f32 / (fill_w - 1) as f32)
                } else {
                    c1
                }
            } else {
                track
            };
            img.put_pixel(px as u32, py as u32, col);
        }
    }
}

fn rounded_rect_blend(img: &mut RgbImage, x: i32, y: i32, w: i32, h: i32, r: i32, c: Rgb<u8>, a: f32) {
    let a = a.clamp(0.0, 1.0);
    if w <= 0 || h <= 0 || a <= 0.001 {
        return;
    }
    let r = r.max(0).min((w - 1) / 2).min((h - 1) / 2);
    for j in 0..h {
        for i in 0..w {
            let dx = if i < r { r - i } else if i >= w - r { i - (w - r - 1) } else { 0 };
            let dy = if j < r { r - j } else if j >= h - r { j - (h - r - 1) } else { 0 };
            if dx * dx + dy * dy > r * r {
                continue;
            }
            let px = x + i;
            let py = y + j;
            if px < 0 || py < 0 || px >= W as i32 || py >= H as i32 {
                continue;
            }
            let p = img.get_pixel_mut(px as u32, py as u32);
            for k in 0..3 {
                p[k] = (p[k] as f32 * (1.0 - a) + c[k] as f32 * a) as u8;
            }
        }
    }
}

fn rounded_rect(img: &mut RgbImage, x: i32, y: i32, w: i32, h: i32, r: i32, c: Rgb<u8>) {
    if w <= 0 || h <= 0 {
        return;
    }
    let r = r.max(0).min((w - 1) / 2).min((h - 1) / 2);
    if r <= 0 {
        draw_filled_rect_mut(img, Rect::at(x, y).of_size(w as u32, h as u32), c);
        return;
    }
    draw_filled_rect_mut(img, Rect::at(x + r, y).of_size((w - 2 * r) as u32, h as u32), c);
    draw_filled_rect_mut(img, Rect::at(x, y + r).of_size(w as u32, (h - 2 * r) as u32), c);
    for (cx, cy) in [
        (x + r, y + r),
        (x + w - r - 1, y + r),
        (x + r, y + h - r - 1),
        (x + w - r - 1, y + h - r - 1),
    ] {
        draw_filled_circle_mut(img, (cx, cy), r, c);
    }
}

fn fit_size(s: &str, size: f32, w: i32) -> f32 {
    if s.is_empty() || w <= 4 {
        return size;
    }
    let est = s.chars().count() as f32 * size * 0.52;
    if est > w as f32 {
        (size * w as f32 / est).max(6.0)
    } else {
        size
    }
}

fn text_w(p: &Painter, size: f32, s: &str, fam: &Option<String>, b: Option<bool>, i: Option<bool>) -> i32 {
    let f = p.font(fam, b, i);
    imageproc::drawing::text_size(PxScale::from(size), &f, s).0 as i32
}

/* --------------------------- now playing ------------------------------- */

struct NowPlaying {
    key: String,
    accent: Option<Rgb<u8>>,
    track: Option<smtc::Track>,
    art: Option<RgbImage>,
    last: Instant,
}

impl Default for NowPlaying {
    fn default() -> Self {
        Self {
            key: String::new(),
            accent: None,
            track: None,
            art: None,
            last: Instant::now() - Duration::from_secs(5),
        }
    }
}

impl NowPlaying {
    /// Estimated playback position (SMTC is polled once a second; interpolate between polls).
    fn position(&self) -> f64 {
        match &self.track {
            Some(t) if t.len > 0.0 => {
                let extra = if t.playing { self.last.elapsed().as_secs_f64() } else { 0.0 };
                (t.pos + extra).min(t.len)
            }
            Some(t) => t.pos,
            None => 0.0,
        }
    }

    /// Pull the current media session at most once a second and publish it for the GUI.
    fn poll_if_due(&mut self, dir: &Path) {
        if self.last.elapsed() < Duration::from_millis(900) {
            return;
        }
        let elapsed = self.last.elapsed().as_secs_f64();
        self.last = Instant::now();
        let mut t = smtc::fetch();
        // SMTC position can lag the extrapolated clock by up to one poll. For fast
        // lyrics that small backward jump re-shows the previous line, so ignore
        // sub-2.5 s rewinds on the same track (real seeks are larger).
        if let (Some(old), Some(new)) = (&self.track, &mut t) {
            if old.playing && new.playing && old.key() == new.key() {
                let est = old.pos + elapsed;
                if new.pos < est - 0.25 && est - new.pos < 2.5 {
                    new.pos = if new.len > 0.0 { est.min(new.len) } else { est };
                }
            }
        }
        let key = match &t {
            Some(t) if t.has_meta() => t.key(),
            _ => String::new(),
        };
        if key != self.key {
            self.key = key;
            self.art = None;
            if let Some(t) = &t {
                if let Some(b) = &t.art {
                    let _ = fs::write(dir.join("np-art.png"), b);
                    self.art = image::load_from_memory(b).ok().map(|i| i.to_rgb8());
                    if let Some(a) = &self.art {
                        self.accent = Some(album_accent(a));
                    }
                }
                if t.has_meta() {
                    log_line(&format!("now playing: {} - {}", t.artist, t.title));
                } else {
                    log_line("now playing: stopped");
                }
            }
        }
        // Some players expose a title but no thumbnail over SMTC (and a restart
        // clears memory). Fall back to the last artwork on disk so palette themes
        // still match the preview.
        if self.accent.is_none() {
            if let Ok(img) = image::open(dir.join("np-art.png")) {
                self.accent = Some(album_accent(&img.to_rgb8()));
            }
        }
        let json = match &t {
            Some(t) if t.has_meta() => serde_json::json!({
                "title": t.title,
                "artist": t.artist,
                "album": t.album,
                "playing": t.playing,
                "pos": t.pos,
                "len": t.len,
                "art": self.art.is_some(),
            }),
            _ => serde_json::json!({
                "title": "", "artist": "", "album": "",
                "playing": false, "pos": 0.0, "len": 0.0, "art": false,
            }),
        };
        let _ = fs::write(dir.join("nowplaying.json"), json.to_string());
        self.track = t;
    }
}

#[derive(Default)]
struct LyrState {
    key: String,
    lines: Vec<lyrics::Line>,
}

fn mmss(s: f64) -> String {
    let v = s.max(0.0) as u64;
    format!("{}:{:02}", v / 60, v % 60)
}

/// Shorten a string until it fits `maxw` pixels, appending an ellipsis.
fn fit_text(
    p: &Painter,
    size: f32,
    s: &str,
    maxw: i32,
    fam: &Option<String>,
    b: Option<bool>,
    i: Option<bool>,
) -> String {
    if maxw <= 6 || s.is_empty() {
        return String::new();
    }
    if text_w(p, size, s, fam, b, i) <= maxw {
        return s.to_string();
    }
    let mut out = String::new();
    for ch in s.chars() {
        let trial = format!("{out}{ch}\u{2026}");
        if text_w(p, size, &trial, fam, b, i) > maxw {
            break;
        }
        out.push(ch);
    }
    if out.trim().is_empty() {
        String::new()
    } else {
        format!("{out}\u{2026}")
    }
}

/// Scale-to-fill + centre-crop, so cover art always fills the square without distortion.
fn cover_fit(src: &RgbImage, w: u32, h: u32) -> RgbImage {
    let (sw, sh) = (src.width().max(1), src.height().max(1));
    let scale = (w as f32 / sw as f32).max(h as f32 / sh as f32);
    let nw = ((sw as f32 * scale).round() as u32).max(1);
    let nh = ((sh as f32 * scale).round() as u32).max(1);
    let resized = image::imageops::resize(src, nw, nh, image::imageops::FilterType::Lanczos3);
    let x = nw.saturating_sub(w) / 2;
    let y = nh.saturating_sub(h) / 2;
    image::imageops::crop_imm(&resized, x, y, w, h).to_image()
}

struct FpsView {
    now: Option<fps::Sample>,
    hist: VecDeque<f64>,
    state: fps::State,
    last: Instant,
    last_good: Instant,
}

impl Default for FpsView {
    fn default() -> Self {
        Self {
            now: None,
            hist: VecDeque::new(),
            state: fps::State::new(),
            last: Instant::now() - Duration::from_secs(5),
            last_good: Instant::now() - Duration::from_secs(30),
        }
    }
}

impl FpsView {
    fn poll(&mut self, dir: &Path) {
        if self.last.elapsed() < Duration::from_millis(400) {
            return;
        }
        self.last = Instant::now();
        if let Some(s) = self.state.sample() {
            self.hist.push_back(s.fps);
            while self.hist.len() > 120 {
                self.hist.pop_front();
            }
            let v = serde_json::json!({
                "name": s.name,
                "fps": s.fps,
                "hist": self.hist.iter().map(|x| (x * 10.0).round() / 10.0).collect::<Vec<_>>(),
            });
            let _ = fs::write(dir.join("fps.json"), v.to_string());
            self.now = Some(s);
            self.last_good = Instant::now();
        } else if self.last_good.elapsed() > Duration::from_secs(3) {
            self.now = None;
            let v = serde_json::json!({ "name": "", "fps": 0.0, "hist": self.hist.iter().map(|x| (x * 10.0).round() / 10.0).collect::<Vec<_>>() });
            let _ = fs::write(dir.join("fps.json"), v.to_string());
        }
    }
}

fn cloud_shape(img: &mut RgbImage, cx: i32, cy: i32, w: i32, c: Rgb<u8>) {
    if w < 8 {
        return;
    }
    let r = (w as f32 * 0.21) as i32;
    let by = cy + (w as f32 * 0.05) as i32;
    draw_filled_circle_mut(img, (cx - r, by), r, c);
    draw_filled_circle_mut(img, (cx + r, by), r, c);
    draw_filled_circle_mut(img, (cx, by - r / 2), r + r / 3, c);
    draw_filled_rect_mut(img, Rect::at(cx - r, by).of_size((2 * r) as u32, (r + 1) as u32), c);
}

fn sun_shape(img: &mut RgbImage, cx: i32, cy: i32, s: i32, c: Rgb<u8>) {
    draw_filled_circle_mut(img, (cx, cy), (s as f32 * 0.28) as i32, c);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::PI / 4.0;
        let r1 = s as f32 * 0.38;
        let r2 = s as f32 * 0.50;
        imageproc::drawing::draw_line_segment_mut(
            img,
            (cx as f32 + a.cos() * r1, cy as f32 + a.sin() * r1),
            (cx as f32 + a.cos() * r2, cy as f32 + a.sin() * r2),
            c,
        );
    }
}

fn moon_shape(img: &mut RgbImage, cx: i32, cy: i32, s: i32, c: Rgb<u8>) {
    draw_filled_circle_mut(img, (cx, cy), (s as f32 * 0.24) as i32, c);
    for (dx, dy, r) in [
        (-s as f32 * 0.36, -s as f32 * 0.30, s / 16),
        (s as f32 * 0.30, -s as f32 * 0.26, s / 22),
        (s as f32 * 0.26, s as f32 * 0.32, s / 19),
    ] {
        draw_filled_circle_mut(img, (cx + dx as i32, cy + dy as i32), r.max(1), c);
    }
}

fn wx_icon(img: &mut RgbImage, cx: i32, cy: i32, s: i32, code: i32, night: bool) {
    let k = weather::kind(code);
    let sunc = if night { Rgb([205, 216, 238]) } else { Rgb([255, 200, 61]) };
    if night && k <= 2 {
        moon_shape(img, cx, cy, s, sunc);
        return;
    }
    let cloud = Rgb([201, 212, 224]);
    let rain = Rgb([78, 168, 255]);
    let snow = Rgb([232, 244, 255]);
    let bolt = Rgb([255, 211, 78]);
    match k {
        0 => sun_shape(img, cx, cy, s, sunc),
        1 => {
            sun_shape(img, cx - s / 6, cy - s / 6, s * 3 / 4, sunc);
            cloud_shape(img, cx + s / 8, cy + s / 5, s * 3 / 5, cloud);
        }
        2 => {
            sun_shape(img, cx - s / 5, cy - s / 4, s / 2, sunc);
            cloud_shape(img, cx + s / 10, cy + s / 6, s * 4 / 5, cloud);
        }
        3 => cloud_shape(img, cx, cy, s, cloud),
        4 => {
            cloud_shape(img, cx, cy - s / 8, s, cloud);
            for i in 0..3 {
                let y = cy + s / 4 + i * (s / 7);
                imageproc::drawing::draw_line_segment_mut(
                    img,
                    ((cx - s / 3) as f32, y as f32),
                    ((cx + s / 3) as f32, y as f32),
                    Rgb([150, 165, 180]),
                );
            }
        }
        5 | 6 => {
            cloud_shape(img, cx, cy - s / 8, s, cloud);
            for i in 0..3 {
                let x0 = cx - s / 4 + i * (s / 4);
                let y0 = cy + s / 5;
                imageproc::drawing::draw_line_segment_mut(
                    img,
                    (x0 as f32, y0 as f32),
                    ((x0 - s / 14) as f32, (y0 + s / 6) as f32),
                    rain,
                );
            }
        }
        7 => {
            cloud_shape(img, cx, cy - s / 8, s, cloud);
            for i in 0..3 {
                draw_filled_circle_mut(img, (cx - s / 4 + i * (s / 4), cy + s / 4), (s / 18).max(2), snow);
            }
        }
        _ => {
            cloud_shape(img, cx, cy - s / 8, s, cloud);
            let bx = cx;
            let by = cy + s / 5;
            let pts = vec![
                imageproc::point::Point::new(bx, by - s * 18 / 100),
                imageproc::point::Point::new(bx - s * 14 / 100, by + s * 10 / 100),
                imageproc::point::Point::new(bx - s * 2 / 100, by + s * 10 / 100),
                imageproc::point::Point::new(bx - s * 8 / 100, by + s * 28 / 100),
                imageproc::point::Point::new(bx + s * 16 / 100, by - s * 4 / 100),
                imageproc::point::Point::new(bx + s * 2 / 100, by - s * 4 / 100),
            ];
            imageproc::drawing::draw_polygon_mut(img, &pts, bolt);
        }
    }
}

fn draw_widget(img: &mut RgbImage, w: &Widget, st: &Stats, hist: &Hist, p: &Painter, cache: &mut ImgCache, anim: &mut Anim, idx: usize, np: &NowPlaying, wx: Option<&weather::Wx>, fx: &FpsView, sx: &[f32], ly: &LyrState) {
    let (x, y, ww, hh) = (w.x, w.y, w.w.max(8), w.h.max(8));
    let size = if w.size > 0.0 { w.size } else { (hh as f32 * 0.72).max(8.0) };
    let fam = &w.font;
    let (b, i, u) = (w.bold, w.italic, w.underline);
    match w.kind.as_str() {
        "text" => {
            let s = w.text.clone().unwrap_or_default();
            let fs = fit_size(&s, size, ww);
            p.text(img, fs, x, y, &s, parse_color(&w.color, WHITE), fam, b, i, u);
        }
        "clock" => {
            let f = w.format.clone().unwrap_or_else(|| "%H:%M".into());
            let s = chrono::Local::now().format(&f).to_string();
            let fs = fit_size(&s, size, ww);
            p.text(img, fs, x, y, &s, parse_color(&w.color, WHITE), fam, b, i, u);
        }
        "date" => {
            let f = w.format.clone().unwrap_or_else(|| "%a %d %b".into());
            let s = chrono::Local::now().format(&f).to_string();
            let fs = fit_size(&s, size, ww);
            p.text(img, fs, x, y, &s, parse_color(&w.color, MUTED), fam, b, i, u);
        }
        "metric" => {
            let (val, _) = metric(st, w.metric.as_deref().unwrap_or("cpu"));
            let fs = fit_size(&val, size, ww);
            p.text(img, fs, x, y, &val, parse_color(&w.color, WHITE), fam, b, i, u);
        }
        "bar" => {
            let (_, val) = metric(st, w.metric.as_deref().unwrap_or("cpu"));
            let mx = w.max.unwrap_or(100.0);
            let pct = if mx > 0.0 { (val / mx * 100.0).clamp(0.0, 100.0) } else { 0.0 };
            let key = format!("{idx}:bar:{}", w.metric.clone().unwrap_or_default());
            let target = pct as f32;
            let cur = anim.entry(key).or_insert(target);
            *cur += (target - *cur) * 0.28;
            let pct = *cur as f64;
            let rad = w.radius.unwrap_or(0);
            let fill = (pct / 100.0 * ww as f64) as i32;
            let c1 = parse_color(&w.color, ACCENT);
            let c2 = parse_color(&w.gradient_color.clone().or_else(|| w.color.clone()), c1);
            rounded_bar(
                img,
                x,
                y,
                ww,
                hh,
                rad,
                fill,
                parse_color(&w.bg, PANEL),
                c1,
                c2,
                w.gradient.unwrap_or(false),
            );
        }
        "rect" => {
            let (col, alpha) = parse_rgba(&w.color, (PANEL, 255));
            if alpha >= 250 {
                rounded_rect(img, x, y, ww, hh, w.radius.unwrap_or(0), col);
            } else {
                rounded_rect_blend(
                    img,
                    x,
                    y,
                    ww,
                    hh,
                    w.radius.unwrap_or(0),
                    col,
                    alpha as f32 / 255.0,
                );
            }
        }
        "ring" => {
            let m = w.metric.as_deref().unwrap_or("cpu");
            let (val, pct) = metric(st, m);
            let key = format!("{idx}:ring:{m}");
            let target = pct as f32;
            let cur = anim.entry(key).or_insert(target);
            *cur += (target - *cur) * 0.28;
            let pct = *cur as f64;
            let th = w.thickness.unwrap_or(12).max(2);
            let r = (ww.min(hh) / 2 - th / 2).max(4);
            let cx = x + ww / 2;
            let cy = y + hh / 2;
            let round = w.radius.unwrap_or(1) > 0;
            let track = parse_color(&w.bg, PANEL);
            arc_band(img, cx, cy, r, th, 135.0, 270.0, track, track, false, round);
            if pct > 0.5 {
                let c1 = parse_color(&w.color, ACCENT);
                let c2 = parse_color(&w.gradient_color.clone().or_else(|| w.color.clone()), c1);
                arc_band(
                    img,
                    cx,
                    cy,
                    r,
                    th,
                    135.0,
                    270.0 * (pct as f32 / 100.0).min(1.0),
                    c1,
                    c2,
                    w.gradient.unwrap_or(false),
                    round,
                );
            }
            let ts = fit_size(&val, w.value_size.unwrap_or((r as f32 * 0.45).max(9.0)), (r as f32 * 1.9) as i32);
            let vcol = parse_color(&w.value_color.clone().or_else(|| w.color.clone()), WHITE);
            let label = w
                .label
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| metric_label(m).to_string());
            let ls = w.label_size.unwrap_or((r as f32 * 0.22).max(8.0));
            let lcol = parse_color(&w.label_color.clone().or_else(|| w.color.clone()), MUTED);
            let vf = p.font(fam, b, i);
            let (vw, _vh) = imageproc::drawing::text_size(PxScale::from(ts), &vf, &val);
            let lf = p.font(fam, b, i);
            let (lw, _lh) = imageproc::drawing::text_size(PxScale::from(ls), &lf, &label);
            let gap = (ls * 0.18).max(2.0) as i32;
            let show_value = w.show_value.unwrap_or(true);
            let show_label = w.show_label.unwrap_or(true) && !label.is_empty();
            let block = (if show_value { ts as i32 } else { 0 })
                + if show_label { gap + ls as i32 } else { 0 };
            let top = cy - block / 2;
            if show_value {
                p.text(img, ts, cx - vw as i32 / 2, top, &val, vcol, fam, b, i, u);
            }
            if show_label {
                p.text(img, ls, cx - lw as i32 / 2, top + if show_value { ts as i32 + gap } else { 0 }, &label, lcol, fam, b, i, u);
            }
        }
        "graph" => {
            let m = w.metric.as_deref().unwrap_or("cpu");
            let (val, pct) = metric(st, m);
            if w.bg.as_deref() != Some("none") {
                draw_filled_rect_mut(img, Rect::at(x, y).of_size(ww as u32, hh as u32), parse_color(&w.bg, PANEL));
            }
            if let Some(d) = hist.get(m) {
                let n = d.len();
                if n > 1 {
                    let c = parse_color(&w.color, ACCENT);
                    let mut prev: Option<(f32, f32)> = None;
                    for (i2, v) in d.iter().enumerate() {
                        let px = x as f32 + (i2 as f32 / (n - 1) as f32) * (ww as f32 - 1.0);
                        let py = y as f32 + hh as f32 - ((v / 100.0).clamp(0.0, 1.0) as f32) * (hh as f32 - 1.0);
                        if let Some((ppx, ppy)) = prev {
                            imageproc::drawing::draw_line_segment_mut(img, (ppx, ppy), (px, py), c);
                        }
                        prev = Some((px, py));
                    }
                }
            }
            let tpos = w.title_pos.clone().unwrap_or_else(|| "tl".into());
            let title = w
                .title
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| metric_label(m).to_string());
            let tsz = w.label_size.unwrap_or((size * 0.62).max(8.0));
            let tcol = parse_color(&w.label_color.clone().or_else(|| w.color.clone()), MUTED);
            if tpos != "none" && !title.is_empty() {
                let tw = text_w(p, tsz, &title, fam, b, i);
                let tx = match tpos.as_str() {
                    "tc" => x + ww / 2 - tw / 2,
                    "tr" => x + ww - tw - 6,
                    _ => x + 6,
                };
                let ty = if tpos.starts_with('b') { y + hh - tsz as i32 - 4 } else { y + 4 };
                p.text(img, tsz, tx, ty, &title, tcol, fam, b, i, u);
            }
            if w.show_value.unwrap_or(true) {
                let vs = format!("{:.0}%", pct);
                let vsz = w.value_size.unwrap_or(tsz);
                let vw = text_w(p, vsz, &vs, fam, b, i);
                let vx = x + ww - vw - 6;
                let vy = if tpos.starts_with('b') { y + 4 } else { y + hh - vsz as i32 - 4 };
                let vcol = parse_color(&w.value_color.clone().or_else(|| w.color.clone()), WHITE);
                p.text(img, vsz, vx, vy, &vs, vcol, fam, b, i, u);
            }
            let _ = val;
        }
        "fps" => {
            let tcol = parse_color(&w.color, ACCENT);
            let lcol = parse_color(&w.label_color.clone().or_else(|| w.color.clone()), MUTED);
            let big = w.value_size.unwrap_or((hh as f32 * 0.52).max(14.0));
            let shown = fx.now.as_ref().map(|s| s.fps);
            let num = match shown {
                Some(v) => format!("{v:.0}"),
                None => "--".to_string(),
            };
            let nw = text_w(p, big, &num, fam, b, i);
            let lsz = w.label_size.unwrap_or((big * 0.24).max(8.0));
            let gsz = if w.show_graph.unwrap_or(true) && hh > 56 { (hh as f32 * 0.30).max(12.0) as i32 } else { 0 };
            p.text(img, big, x + 4, y + 1, &num, tcol, fam, b, i, u);
            p.text(img, lsz, x + 6 + nw, y + big as i32 - lsz as i32 - 2, "FPS", lcol, fam, b, i, None);
            if let Some(s) = &fx.now {
                let nm = fit_text(p, lsz * 0.92, &s.name, ww - 8, fam, b, i);
                if !nm.is_empty() {
                    p.text(img, lsz * 0.92, x + 4, y + big as i32 + 1, &nm, lcol, fam, b, i, Some(false));
                }
            }
            if gsz > 0 && fx.hist.len() > 1 {
                let top = y + hh - gsz;
                let maxv = fx.hist.iter().cloned().fold(60.0f64, f64::max);
                let n = fx.hist.len();
                let mut prev: Option<(f32, f32)> = None;
                for (i2, v) in fx.hist.iter().enumerate() {
                    let px = x as f32 + (i2 as f32 / (n - 1) as f32) * (ww as f32 - 1.0);
                    let py = top as f32 + gsz as f32 - ((*v / maxv).clamp(0.0, 1.0) as f32) * (gsz as f32 - 1.0);
                    if let Some((ppx, ppy)) = prev {
                        imageproc::drawing::draw_line_segment_mut(img, (ppx, ppy), (px, py), tcol);
                    }
                    prev = Some((px, py));
                }
            }
        }
        "lyrics" => {
            let n = w.lines.unwrap_or(3).clamp(1, 8) as usize;
            let tcol = parse_color(&w.color, WHITE);
            let lcol = parse_color(&w.label_color.clone().or_else(|| w.color.clone()), MUTED);
            let asz = w.value_size.unwrap_or((hh as f32 * 0.17).max(9.0));
            let isz = w.label_size.unwrap_or((asz * 0.78).max(8.0));
            let gap = ((asz * 0.30) as i32).max(2);
            if ly.lines.is_empty() {
                let msg = w.text.clone().unwrap_or_else(|| "No lyrics".into());
                let s = fit_text(p, isz, &msg, ww, fam, b, i);
                let sw = text_w(p, isz, &s, fam, b, i);
                p.text(img, isz, x + (ww - sw) / 2, y + hh / 2 - isz as i32 / 2, &s, lcol, fam, b, i, None);
            } else {
                let pos = np.position();
                let before = n.saturating_sub(1) / 2;
                let synced = lyrics::is_synced(&ly.lines);
                let cur = if synced { lyrics::index_at(&ly.lines, pos) } else { 0 };
                let start = if synced { cur.saturating_sub(before) } else { 0 };
                let end = (start + n).min(ly.lines.len());
                let mut yy = y + hh / 2 - asz as i32 / 2 - ((cur - start) as i32) * (isz as i32 + gap);
                let cjk_font = Some("C:\\Windows\\Fonts\\msyh.ttc".to_string());
                for li in start..end {
                    let l = &ly.lines[li];
                    let line_text = if l.rom.is_empty() { &l.text } else { &l.rom };
                    let fam_use = if romanize::has_cjk(line_text) { &cjk_font } else { fam };
                    let active = synced && li == cur;
                    let sz = if active { asz } else { isz };
                    let col = if active { tcol } else { lcol };
                    let s = fit_text(p, sz, line_text, ww, fam_use, b, i);
                    if !s.is_empty() {
                        let sw = text_w(p, sz, &s, fam_use, b, i);
                        if active {
                            let hb = w.hl_bg.clone().unwrap_or_else(|| "#000000B0".into());
                            let hc = parse_color(&Some(hb.clone()), Rgb([0, 0, 0]));
                            let ha = color_alpha(&Some(hb));
                            let padx = w.hl_pad.unwrap_or(10).clamp(0, 80);
                            let pady = (padx / 3).max(1);
                            rounded_rect_blend(
                                img,
                                x + (ww - sw) / 2 - padx,
                                yy - pady,
                                sw + padx * 2,
                                sz as i32 + pady * 2,
                                (sz as i32 / 2 + pady).max(2),
                                hc,
                                ha,
                            );
                        }
                        p.text(img, sz, x + (ww - sw) / 2, yy, &s, col, fam_use, b, i, if active { u } else { None });
                    }
                    yy += sz as i32 + gap;
                }
            }
        }
        "net" => {
            let tcol = parse_color(&w.color, WHITE);
            let lcol = parse_color(&w.label_color.clone().or_else(|| w.color.clone()), MUTED);
            let sz = w.value_size.unwrap_or((hh as f32 * 0.34).max(12.0));
            let lsz = w.label_size.unwrap_or((sz * 0.42).max(8.0));
            let d = format!("\u{2193} {:.1} MB/s", st.net_down);
            let up_s = format!("\u{2191} {:.1} MB/s", st.net_up);
            p.text(img, sz, x + 4, y + 2, &d, tcol, fam, b, i, u);
            p.text(img, sz, x + 4, y + 2 + (sz * 0.95) as i32, &up_s, tcol, fam, b, i, None);
            if let Some(pm) = st.ping_ms {
                let s = format!("{pm} ms");
                let sw = text_w(p, lsz, &s, fam, b, i);
                p.text(img, lsz, x + ww - sw - 4, y + hh - lsz as i32 - 2, &s, lcol, fam, b, i, None);
            }
        }
        "cores" => {
            let n = st.cores.len().max(1);
            let cols = w.bars.unwrap_or(4).clamp(1, 8) as usize;
            let rows = (n + cols - 1) / cols;
            let gap = 3;
            let cw = (ww - gap * (cols as i32 - 1)).max(1) / cols as i32;
            let ch = (hh - gap * (rows as i32 - 1)).max(1) / rows as i32;
            let tcol = parse_color(&w.bg, PANEL);
            let fcol = parse_color(&w.color, ACCENT);
            for (i, v) in st.cores.iter().enumerate().take(cols * rows) {
                let cx = (i % cols) as i32;
                let cy = (i / cols) as i32;
                let x0 = x + cx * (cw + gap);
                let y0 = y + cy * (ch + gap);
                rounded_rect(img, x0, y0, cw, ch, 2, tcol);
                let fh = ((*v).clamp(0.0, 100.0) / 100.0 * ch as f32) as i32;
                if fh > 0 {
                    let col = if *v >= 85.0 { Rgb([216, 166, 87]) } else { fcol };
                    rounded_rect(img, x0, y0 + ch - fh, cw, fh, 2, col);
                }
            }
        }
        "spectrum" => {
            let n = w.bars.unwrap_or(32).clamp(4, 64) as usize;
            let mirror = w.style.as_deref() == Some("mirror");
            let c1 = parse_color(&w.color, ACCENT);
            let c2 = parse_color(&w.gradient_color.clone().or_else(|| w.color.clone()), c1);
            let src_n = sx.len().max(1);
            let gap = if ww / n as i32 >= 6 { 1 } else { 0 };
            let bw = ((ww as f32 / n as f32) - gap as f32).max(1.0);
            let grad = w.gradient.unwrap_or(true);
            for i in 0..n {
                let bi = (i * src_n / n).min(src_n - 1);
                let v = sx.get(bi).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                let bx = x + (i as f32 * (bw + gap as f32)) as i32;
                if bx >= x + ww {
                    break;
                }
                let bh = ((v * hh as f32) as i32).max(1);
                let (top, bot) = if mirror {
                    let half = bh / 2;
                    let cy = y + hh / 2;
                    (cy - half, cy + half)
                } else {
                    (y + hh - bh, y + hh)
                };
                let x0 = bx.max(0);
                let x1 = (bx + bw as i32).min(x + ww).min(W as i32);
                if x1 <= x0 {
                    continue;
                }
                let row0 = top.max(y).max(0);
                let row1 = bot.min(y + hh).min(H as i32);
                for row in row0..row1 {
                    let t = if bot > top { (row - top) as f32 / (bot - top) as f32 } else { 0.0 };
                    let col = if grad { lerp_rgb(c1, c2, t) } else { c1 };
                    let off = row as usize * W as usize * 3 + x0 as usize * 3;
                    let end = off + (x1 - x0) as usize * 3;
                    for px in img.as_mut()[off..end].chunks_exact_mut(3) {
                        px[0] = col[0];
                        px[1] = col[1];
                        px[2] = col[2];
                    }
                }
            }
        }
        "weather" => {
            let unit = wx.map(|w| w.unit.clone()).unwrap_or_else(|| "C".into());
            let (code, night, temp) = match wx {
                Some(x) => (x.code, x.night, x.temp),
                None => (0, false, 0.0),
            };
            let tf = if unit == "F" { temp * 9.0 / 5.0 + 32.0 } else { temp };
            let tcol = parse_color(&w.color, WHITE);
            let lcol = parse_color(&w.label_color.clone().or_else(|| w.color.clone()), MUTED);
            let days_on = w.days.unwrap_or(3).clamp(0, 3) as usize;
            let show_days = days_on > 0 && hh >= 104 && wx.map(|x| !x.days.is_empty()).unwrap_or(false);
            let reserve = if show_days { (hh as f32 * 0.34).max(34.0) as i32 } else { 0 };
            let icon_s = ((hh - reserve) as f32 * 0.60).min(ww as f32 * 0.34).clamp(22.0, 96.0) as i32;
            wx_icon(img, x + icon_s / 2 + 4, y + icon_s / 2 + 4, icon_s, code, night);
            let tx = x + icon_s + 14;
            let tw = ww - icon_s - 14;
            let tsz = w.value_size.unwrap_or((hh as f32 * 0.30).max(16.0));
            let temp_s = if wx.is_some() { format!("{tf:.0}\u{00b0}") } else { "--\u{00b0}".into() };
            p.text(img, tsz, tx, y + 2, &temp_s, tcol, fam, b, i, u);
            let lsz = w.label_size.unwrap_or((tsz * 0.36).max(9.0));
            let cond = if wx.is_some() { weather::label(code).to_string() } else { "Set a city".to_string() };
            let cond_s = fit_text(p, lsz, &cond, tw, fam, b, i);
            p.text(img, lsz, tx, y + tsz as i32 + 3, &cond_s, lcol, fam, b, i, u);
            if let Some(wx) = wx {
                let city_s = fit_text(p, lsz * 0.92, &wx.city, tw, fam, b, i);
                if !city_s.is_empty() {
                    p.text(img, lsz * 0.92, tx, y + tsz as i32 + lsz as i32 + 5, &city_s, lcol, fam, b, i, Some(false));
                }
                if w.show_value.unwrap_or(false) {
                    let e = format!("{:.0}% \u{2022} {:.0} km/h", wx.hum, wx.wind);
                    let es = fit_text(p, lsz * 0.85, &e, tw, fam, b, i);
                    p.text(img, lsz * 0.85, tx, y + tsz as i32 + lsz as i32 * 2 + 7, &es, lcol, fam, b, i, Some(false));
                }
            }
            if show_days {
                let days = &wx.unwrap().days;
                let n = days_on.min(days.len());
                let top = y + hh - reserve;
                let cw = ww / n.max(1) as i32;
                for (i2, d) in days.iter().take(n).enumerate() {
                    let cx = x + cw * i2 as i32 + cw / 2;
                    let isz = (reserve as f32 * 0.62).min(cw as f32 * 0.55) as i32;
                    wx_icon(img, cx, top + isz / 2 + 2, isz, d.code, false);
                    let hi = if unit == "F" { d.hi * 9.0 / 5.0 + 32.0 } else { d.hi };
                    let lo = if unit == "F" { d.lo * 9.0 / 5.0 + 32.0 } else { d.lo };
                    let s = format!("{hi:.0}\u{00b0}/{lo:.0}\u{00b0}");
                    let fs = (reserve as f32 * 0.22).clamp(8.0, 16.0);
                    let sw = text_w(p, fs, &s, fam, b, i);
                    p.text(img, fs, cx - sw / 2, top + isz + 4, &s, tcol, fam, b, i, Some(false));
                }
            }
        }
        "nowplaying" => {
            let fallback = w.text.clone().unwrap_or_else(|| "Nothing playing".into());
            let art_on = w.show_art.unwrap_or(true);
            let art_s = match w.art_size.unwrap_or(0) {
                n if n > 0 => n.clamp(16, hh),
                _ => hh,
            };
            let gap = if art_on { 10 } else { 0 };
            let tx = x + if art_on { art_s + gap } else { 0 };
            let tw = ww - if art_on { art_s + gap } else { 0 };
            if art_on {
                match &np.art {
                    Some(a) => {
                        let ckey = format!("__cover|{}|{}", np.key, art_s);
                        if !cache.contains_key(&ckey) {
                            cache.retain(|k, _| !k.starts_with("__cover|"));
                            cache.insert(ckey.clone(), cover_fit(a, art_s as u32, art_s as u32));
                        }
                        if let Some(pic) = cache.get(&ckey) {
                            image::imageops::overlay(img, pic, x as i64, y as i64);
                        }
                    }
                    None => rounded_rect(img, x, y, art_s, art_s, w.radius.unwrap_or(0), parse_color(&w.bg, PANEL)),
                }
            }
            let live = np.track.as_ref().filter(|t| t.has_meta());
            let (title, artist) = match live {
                Some(t) => (
                    if t.title.trim().is_empty() { fallback.clone() } else { t.title.clone() },
                    t.artist.clone(),
                ),
                None => (fallback.clone(), String::new()),
            };
            let ts = (w.value_size.unwrap_or(size)).max(6.0);
            let asz = (w.label_size.unwrap_or(ts * 0.62)).max(6.0);
            let tcol = parse_color(&w.color, WHITE);
            let acol = parse_color(&w.label_color.clone().or_else(|| w.color.clone()), MUTED);
            let show_artist = w.show_artist.unwrap_or(true);
            let prog = w.show_progress.unwrap_or(true) && live.map(|t| t.len > 0.5).unwrap_or(false);
            let bar_h = 4.min(hh / 6).max(2);
            let pad = if prog { bar_h + 8 } else { 0 };
            let title_s = fit_text(p, ts, &title, tw, fam, b, i);
            let artist_s = if show_artist { fit_text(p, asz, &artist, tw, fam, b, i) } else { String::new() };
            let gap2 = if artist_s.is_empty() { 0 } else { (asz * 0.35) as i32 };
            let block = ts as i32 + gap2 + if artist_s.is_empty() { 0 } else { asz as i32 };
            let top = (y + (hh - block - pad) / 2).max(y);
            p.text(img, ts, tx, top, &title_s, tcol, fam, b, i, u);
            if !artist_s.is_empty() {
                p.text(img, asz, tx, top + ts as i32 + gap2, &artist_s, acol, fam, b, i, u);
            }
            if prog {
                if let Some(t) = live {
                    let py = y + hh - bar_h;
                    rounded_rect(img, tx, py, tw, bar_h, bar_h / 2, parse_color(&w.bg, PANEL));
                    let frac = (t.pos / t.len).clamp(0.0, 1.0) as f32;
                    let fw = (tw as f32 * frac) as i32;
                    if fw > 0 {
                        rounded_rect(img, tx, py, fw.max(bar_h), bar_h, bar_h / 2, parse_color(&w.color, ACCENT));
                    }
                    if tw > 90 {
                        let clock = format!("{} / {}", mmss(t.pos), mmss(t.len));
                        let csz = (asz * 0.8).max(7.0);
                        let cw = text_w(p, csz, &clock, fam, b, i);
                        p.text(img, csz, tx + tw - cw, py - csz as i32 - 3, &clock, acol, fam, b, i, Some(false));
                    }
                }
            }
        }
        "image" => {
            if let Some(path) = &w.path {
                let entry = cache.entry(path.clone()).or_insert_with(|| {
                    image::open(path).map(|i| i.to_rgb8()).unwrap_or_else(|_| RgbImage::new(2, 2))
                });
                if entry.width() > 2 {
                    let scaled = image::imageops::resize(entry, ww as u32, hh as u32, image::imageops::FilterType::Lanczos3);
                    image::imageops::overlay(img, &scaled, x as i64, y as i64);
                }
            }
        }
        _ => {}
    }
}

fn widgets_only(img: &mut RgbImage, cfg: &Config, st: &Stats, hist: &Hist, p: &Painter, cache: &mut ImgCache, anim: &mut Anim, np: &NowPlaying, wx: Option<&weather::Wx>, fx: &FpsView, sx: &[f32], ly: &LyrState) {
    if let Some(name) = &cfg.renderer {
        let look = themes::Look::from_config(cfg);
        let data = themes::Data::from_stats(st, hist);
        if let Some(theme) = themes::render(name, &look, &data, p) {
            *img = theme;
            return;
        }
    }
    for (idx, w) in cfg.widgets.iter().enumerate() {
        let a = (w.opacity.unwrap_or(1.0) * color_alpha(&w.color)).clamp(0.0, 1.0);
        if a >= 0.99 {
            draw_widget(img, w, st, hist, p, cache, anim, idx, np, wx, fx, sx, ly);
        } else {
            let mut layer = img.clone();
            draw_widget(&mut layer, w, st, hist, p, cache, anim, idx, np, wx, fx, sx, ly);
            blend(img, &layer, a);
        }
    }
}

fn apply_scrim(img: &mut RgbImage, s: f32) {
    let s = s.clamp(0.0, 0.95);
    if s <= 0.01 {
        return;
    }
    let k = 1.0 - s;
    for px in img.pixels_mut() {
        px[0] = (px[0] as f32 * k) as u8;
        px[1] = (px[1] as f32 * k) as u8;
        px[2] = (px[2] as f32 * k) as u8;
    }
}

fn album_accent(img: &RgbImage) -> Rgb<u8> {
    let (mut r, mut g, mut b, mut n) = (0f64, 0f64, 0f64, 0f64);
    for px in img.pixels() {
        let (rf, gf, bf) = (
            px[0] as f32 / 255.0,
            px[1] as f32 / 255.0,
            px[2] as f32 / 255.0,
        );
        let mx = rf.max(gf).max(bf);
        let mn = rf.min(gf).min(bf);
        let sat = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
        if sat > 0.35 && mx > 0.25 && mx < 0.95 {
            r += px[0] as f64;
            g += px[1] as f64;
            b += px[2] as f64;
            n += 1.0;
        }
    }
    if n < 10.0 {
        return Rgb([79, 191, 143]);
    }
    Rgb([(r / n) as u8, (g / n) as u8, (b / n) as u8])
}

/// Themes can mark any colour as "album"; it becomes the cover art's dominant hue.
fn album_tint(cfg: &Config, acc: Rgb<u8>) -> Config {
    let hex = format!("#{:02X}{:02X}{:02X}", acc[0], acc[1], acc[2]);
    let (hue, asat, _) = rgb_hue(acc[0], acc[1], acc[2]);
    let sat_floor = (asat * 0.9).max(0.4);
    let mut c = cfg.clone();
    let fix = |o: &mut Option<String>| match o.as_deref() {
        Some("album") => *o = Some(hex.clone()),
        Some(v) => {
            if let Some(nh) = tune_hex_to_hue(v, hue, sat_floor) {
                *o = Some(nh);
            }
        }
        None => {}
    };
    for w in &mut c.widgets {
        fix(&mut w.color);
        fix(&mut w.bg);
        fix(&mut w.label_color);
        fix(&mut w.value_color);
        fix(&mut w.gradient_color);
    }
    c
}

/// Hue (0–1), saturation and lightness of a colour.
fn rgb_hue(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (rf, gf, bf) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let mx = rf.max(gf).max(bf);
    let mn = rf.min(gf).min(bf);
    let l = (mx + mn) / 2.0;
    let d = mx - mn;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == rf {
        ((gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }) / 6.0
    } else if mx == gf {
        ((bf - rf) / d + 2.0) / 6.0
    } else {
        ((rf - gf) / d + 4.0) / 6.0
    };
    (h, s, l)
}

fn hsl_rgb(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    if s <= 0.0 {
        let v = (l * 255.0).round() as u8;
        return (v, v, v);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |mut t: f32| {
        if t < 0.0 { t += 1.0; }
        if t > 1.0 { t -= 1.0; }
        if t < 1.0 / 6.0 { p + (q - p) * 6.0 * t }
        else if t < 0.5 { q }
        else if t < 2.0 / 3.0 { p + (q - p) * (2.0 / 3.0 - t) * 6.0 }
        else { p }
    };
    (
        (f(h + 1.0 / 3.0) * 255.0).round() as u8,
        (f(h) * 255.0).round() as u8,
        (f(h - 1.0 / 3.0) * 255.0).round() as u8,
    )
}

/// Rotate a saturated colour to the cover hue, keeping its lightness so gradients keep their shape.
fn tune_hex_to_hue(v: &str, hue: f32, sat_floor: f32) -> Option<String> {
    let t = v.trim().trim_start_matches('#');
    if t.len() < 6 {
        return None;
    }
    let r = u8::from_str_radix(&t[0..2], 16).ok()?;
    let g = u8::from_str_radix(&t[2..4], 16).ok()?;
    let b = u8::from_str_radix(&t[4..6], 16).ok()?;
    let (_, s, l) = rgb_hue(r, g, b);
    if s < 0.22 || l < 0.08 {
        return None;
    }
    let (nr, ng, nb) = hsl_rgb(hue, s.max(sat_floor).min(1.0), l.clamp(0.10, 0.90));
    Some(format!("#{nr:02X}{ng:02X}{nb:02X}"))
}

/// Resolve cover-art tinting once for a frame: exact `album` colours plus hue-shifted accents.
fn album_cfg<'a>(cfg: &'a Config, np: &NowPlaying) -> std::borrow::Cow<'a, Config> {
    if cfg.palette.as_deref() == Some("album") {
        if let Some(acc) = np.accent {
            return std::borrow::Cow::Owned(album_tint(cfg, acc));
        }
    }
    std::borrow::Cow::Borrowed(cfg)
}

fn render(cfg: &Config, st: &Stats, hist: &Hist, p: &Painter, cache: &mut ImgCache, anim: &mut Anim, np: &NowPlaying, wx: Option<&weather::Wx>, fx: &FpsView, sx: &[f32], ly: &LyrState) -> RgbImage {
    let cfg = album_cfg(cfg, np);
    render_raw(&cfg, st, hist, p, cache, anim, np, wx, fx, sx, ly)
}

/// Like `render`, but `cfg` is already album-tinted (used by hot loops).
fn render_raw(cfg: &Config, st: &Stats, hist: &Hist, p: &Painter, cache: &mut ImgCache, anim: &mut Anim, np: &NowPlaying, wx: Option<&weather::Wx>, fx: &FpsView, sx: &[f32], ly: &LyrState) -> RgbImage {
    if let Some(name) = &cfg.renderer {
        let look = themes::Look::from_config(cfg);
        let data = themes::Data::from_stats(st, hist);
        if let Some(img) = themes::render(name, &look, &data, p) {
            return img;
        }
    }
    let mut img = match cfg.bg.as_deref() {
        Some(s) if !s.starts_with('#') => image::open(s)
            .ok()
            .map(|i| i.resize_exact(W, H, image::imageops::FilterType::Lanczos3).to_rgb8())
            .unwrap_or_else(|| RgbImage::from_pixel(W, H, BG)),
        _ => RgbImage::from_pixel(W, H, parse_color(&cfg.bg, BG)),
    };
    apply_scrim(&mut img, cfg.scrim.unwrap_or(0.0));
    widgets_only(&mut img, &cfg, st, hist, p, cache, anim, np, wx, fx, sx, ly);
    img
}

fn encode_png(img: &RgbImage) -> Result<Vec<u8>> {
    let mut buf: Vec<u8> = Vec::new();
    let (w, h) = (img.width(), img.height());
    let mut rgba = image::RgbaImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels() {
        rgba.put_pixel(x, y, image::Rgba([p[0], p[1], p[2], 255]));
    }
    rgba.write_with_encoder(image::codecs::png::PngEncoder::new(&mut buf))?;
    Ok(buf)
}

fn encode_capped(img: &RgbImage, max_kb: usize) -> Result<Vec<u8>> {
    let mut q: u8 = 94;
    loop {
        let mut buf: Vec<u8> = Vec::new();
        let mut enc = JpegEnc::new(&mut buf, q);
        // 4:4:4 ? no chroma subsampling. The panel misreads 4:2:0 as a checkerboard.
        enc.set_sampling_factor(SamplingFactor::F_2_2);
        enc.encode(img.as_raw(), img.width() as u16, img.height() as u16, JColor::Rgb)?;
        if buf.len() <= max_kb * 1024 || q <= 60 {
            return Ok(buf);
        }
        q -= 3;
    }
}

/// The panel silently ignores JPEGs without a JFIF APP0 header (ffmpeg's mjpeg
/// output has none) and very large frames; such frames must be re-encoded first.
fn panel_jpeg_ok(bytes: &[u8]) -> bool {
    bytes.len() > 4
        && bytes[0] == 0xFF
        && bytes[1] == 0xD8
        && bytes[2] == 0xFF
        && bytes[3] == 0xE0
        && bytes.len() <= 48 * 1024
}

/* ------------------------------- video --------------------------------- */

fn extract_frames(src: &Path, fps: u32, crop: Option<&Crop>, cache: &Path) -> Result<Vec<PathBuf>> {
    if src.is_dir() {
        let mut v: Vec<PathBuf> = fs::read_dir(src)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| matches!(p.extension().and_then(|s| s.to_str()).map(|s| s.to_ascii_lowercase()).as_deref(), Some("jpg") | Some("jpeg") | Some("png")))
            .collect();
        v.sort();
        return Ok(v);
    }
    fs::create_dir_all(cache)?;
    for e in fs::read_dir(cache)?.flatten() {
        let _ = fs::remove_file(e.path());
    }
    let vf = match crop {
        Some(c) => format!(
            "crop={s}:{s}:{x}:{y},scale={W}:{H},fps={fps}",
            s = c.size,
            x = c.x,
            y = c.y,
            W = W,
            H = H,
            fps = fps
        ),
        None => format!(
            "scale={W}:{H}:force_original_aspect_ratio=decrease,pad={W}:{H}:(ow-iw)/2:(oh-ih)/2,fps={fps}",
            W = W,
            H = H,
            fps = fps
        ),
    };
    let status = ProcCommand::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-noautorotate", "-y", "-i"]).arg(src)
        .args(["-vf", &vf, "-q:v", "4"])
        .arg(cache.join("f_%05d.jpg"))
        .creation_flags(CREATE_NO_WINDOW)
        .status().context("running ffmpeg")?;
    if !status.success() { return Err(anyhow!("ffmpeg failed")); }
    let mut v: Vec<PathBuf> = fs::read_dir(cache)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("jpg"))
        .collect();
    v.sort();
    Ok(v)
}

/* -------------------------------- main --------------------------------- */

fn draw_loading(p: &Painter, tick: usize, secs: u64, line: &str) -> RgbImage {
    let mut img = RgbImage::from_pixel(W, H, Rgb([10, 14, 20]));
    p.text(&mut img, 30.0, 40, 170, "Loading video", WHITE, &None, None, None, None);
    p.text(&mut img, 15.0, 40, 214, line, MUTED, &None, None, None, None);
    p.text(&mut img, 15.0, 40, 240, &format!("{secs}s elapsed"), MUTED, &None, None, None, None);
    let cx = 240.0f32;
    let cy = 320.0f32;
    let r = 30.0f32;
    for i in 0..10usize {
        let a = (i as f32 / 10.0) * std::f32::consts::TAU + tick as f32 * 0.35;
        let x = cx + r * a.cos();
        let y = cy + r * a.sin();
        let active = i == tick % 10;
        let color = if active { ACCENT } else { PANEL };
        draw_filled_circle_mut(&mut img, (x as i32, y as i32), if active { 9 } else { 5 }, color);
    }
    p.text(&mut img, 14.0, 40, 400, "the screen updates when frames are ready", MUTED, &None, None, None, None);
    img
}

fn probe_dims(src: &Path) -> Option<(u32, u32)> {
    let out = ProcCommand::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0",
        ])
        .arg(src)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let mut it = s.trim().split(',');
    Some((it.next()?.trim().parse().ok()?, it.next()?.trim().parse().ok()?))
}

/// Extract every Nth frame into `cache`. Runs off the main thread via `spawn_extract`.
fn extract_video_frames(
    src: &Path,
    fps: u32,
    crop: Option<&Crop>,
    rotate: u32,
    cache: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<PathBuf>> {
    fs::create_dir_all(cache)?;
    for e in fs::read_dir(cache)?.flatten() {
        let _ = fs::remove_file(e.path());
    }
    let rot = match rotate % 360 {
        90 => ",transpose=1",
        180 => ",transpose=1,transpose=1",
        270 => ",transpose=2",
        _ => "",
    };
    // Drop frames *before* cropping/scaling: a 30 fps 4K source pays for 20 fps, not 30.
    let clamped;
    let crop = match crop {
        Some(c) => match probe_dims(src) {
            Some((cw, ch)) if cw > 0 && ch > 0 => {
                let mut size = (c.size.min(cw).min(ch)) & !1;
                size = size.max(2);
                let x = c.x.min(cw.saturating_sub(size)) & !1;
                let y = c.y.min(ch.saturating_sub(size)) & !1;
                if (x, y, size) != (c.x, c.y, c.size) {
                    log_line(&format!(
                        "video crop clamped {}x{}+{}+{} -> {}x{}",
                        c.size, c.size, c.x, c.y, size, size
                    ));
                }
                clamped = Crop { x, y, size };
                Some(&clamped)
            }
            _ => Some(c),
        },
        None => None,
    };
    let vf = match crop {
        Some(c) => format!(
            "fps={fps},crop={s}:{s}:{x}:{y},scale={W}:{H}:flags=fast_bilinear{rot}",
            s = c.size, x = c.x, y = c.y, W = W, H = H, fps = fps
        ),
        None => format!(
            "fps={fps},scale={W}:{H}:force_original_aspect_ratio=decrease:flags=fast_bilinear,pad={W}:{H}:(ow-iw)/2:(oh-ih)/2{rot}",
            W = W, H = H, fps = fps
        ),
    };
    let mut child = ProcCommand::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-noautorotate", "-y", "-i"])
        .arg(src)
        .args(["-vf", &vf, "-q:v", "5", "-threads", "0"])
        .arg(cache.join("f_%05d.jpg"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .context("spawn ffmpeg")?;
    loop {
        match child.try_wait()? {
            Some(st) => {
                if !st.success() {
                    return Err(anyhow!("ffmpeg failed"));
                }
                break;
            }
            None => {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(anyhow!("cancelled"));
                }
                std::thread::sleep(Duration::from_millis(120));
            }
        }
    }
    let mut v: Vec<PathBuf> = fs::read_dir(cache)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("jpg"))
        .collect();
    v.sort();
    if v.is_empty() {
        return Err(anyhow!("no frames written"));
    }
    Ok(v)
}

/// A background extraction. The daemon polls it, so keepalive and input stay live.
struct ExtractJob {
    key: (String, Option<Crop>, u32, u32),
    rx: std::sync::mpsc::Receiver<Result<Vec<PathBuf>>>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Drop for ExtractJob {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
        // Wait for the worker to kill ffmpeg before anything else can touch the cache dir.
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn spawn_extract(
    src: String,
    fps: u32,
    crop: Option<Crop>,
    rotate: u32,
    cache: PathBuf,
) -> ExtractJob {
    let key = (src.clone(), crop.clone(), fps, rotate);
    let (tx, rx) = std::sync::mpsc::channel();
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let c2 = cancel.clone();
    let handle = std::thread::spawn(move || {
        let res = extract_video_frames(Path::new(&src), fps, crop.as_ref(), rotate, &cache, &c2);
        let _ = tx.send(res);
    });
    ExtractJob {
        key,
        rx,
        cancel,
        handle: Some(handle),
    }
}

fn frame_key(path: &str, crop: &Option<Crop>, fps: u32, rotate: u32) -> String {
    match crop {
        Some(c) => format!("{path}|{}:{}:{}|{fps}|{rotate}", c.x, c.y, c.size),
        None => format!("{path}||{fps}|{rotate}"),
    }
}

/// Reuse a completed frame cache across restarts when the source and settings match.
fn load_cached_frames(meta: &Path, cache: &Path, key: &str) -> Option<Vec<PathBuf>> {
    if fs::read_to_string(meta).ok()?.trim() != key {
        return None;
    }
    let mut v: Vec<PathBuf> = fs::read_dir(cache)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("jpg"))
        .collect();
    v.sort();
    if v.is_empty() {
        None
    } else {
        Some(v)
    }
}

fn save_frame_key(meta: &Path, key: &str) {
    let _ = fs::write(meta, key);
}

fn push_hist(hist: &mut Hist, st: &Stats) {
    let ram = if st.mem_total > 0.0 { st.mem_used / st.mem_total * 100.0 } else { 0.0 };
    let disk = if st.disk_total > 0.0 { (1.0 - st.disk_free / st.disk_total) * 100.0 } else { 0.0 };
    let vals: [(&str, f64); 7] = [
        ("cpu", st.cpu as f64),
        ("cpu_temp", st.cpu_temp.unwrap_or(0) as f64),
        ("gpu", st.gpu.unwrap_or(0) as f64),
        ("gpu_temp", st.gpu_temp.unwrap_or(0) as f64),
        ("ram_pct", ram),
        ("disk_pct", disk),
        ("uptime", 0.0),
    ];
    for (k, v) in vals {
        let e = hist.entry(k.to_string()).or_default();
        e.push_back(v);
        if e.len() > 90 {
            e.pop_front();
        }
    }
}

fn write_stats(dir: &Path, st: &Stats) {
    let ram = if st.mem_total > 0.0 { st.mem_used / st.mem_total * 100.0 } else { 0.0 };
    let disk = if st.disk_total > 0.0 { (1.0 - st.disk_free / st.disk_total) * 100.0 } else { 0.0 };
    let v = serde_json::json!({
        "cpu": st.cpu,
        "cpu_temp": st.cpu_temp,
        "gpu": st.gpu,
        "gpu_temp": st.gpu_temp,
        "ram_pct": ram,
        "ram_used": st.mem_used,
        "ram_total": st.mem_total,
        "disk_pct": disk,
        "disk_free": st.disk_free,
        "uptime": st.uptime_s,
        "gpu_power": st.gpu_power,
        "gpu_fan": st.gpu_fan,
        "vram_used": st.vram_used,
        "vram_total": st.vram_total,
        "cores": st.cores,
        "net_down": st.net_down,
        "net_up": st.net_up,
        "ping": st.ping_ms,
    });
    let tmp = dir.join("stats.tmp");
    if fs::write(&tmp, v.to_string()).is_ok() {
        let _ = fs::rename(&tmp, dir.join("stats.json"));
    }
}

fn theme_stamp(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

fn poll_lyrics(
    dir: &Path,
    np: &NowPlaying,
    ly: &mut LyrState,
    ly_key: &mut String,
    rx: &std::sync::mpsc::Receiver<(String, Option<Vec<lyrics::Line>>)>,
    tx: &std::sync::mpsc::Sender<(String, Option<Vec<lyrics::Line>>)>,
) {
    let k = np.track.as_ref().map(|t| t.key()).unwrap_or_default();
    if k != *ly_key {
        *ly_key = k.clone();
        ly.lines.clear();
        if let Some(t) = np.track.as_ref() {
            let tx2 = tx.clone();
            let (ti, ar, al, du) = (t.title.clone(), t.artist.clone(), t.album.clone(), t.len);
            std::thread::spawn(move || {
                let r = lyrics::fetch(&ti, &ar, &al, du);
                let _ = tx2.send((k, r));
            });
            log_line("lyrics: lookup");
        }
    }
    while let Ok((k, r)) = rx.try_recv() {
        if k == *ly_key {
            ly.key = k;
            ly.lines = r.unwrap_or_default();
            for l in &mut ly.lines {
                l.rom = romanize::romanize(&l.text);
            }
            log_line(&format!("lyrics: {} lines", ly.lines.len()));
            let v = serde_json::json!({
                "key": ly.key,
                "lines": ly.lines.iter().map(|l| serde_json::json!({"t": l.t, "text": l.text, "rom": l.rom})).collect::<Vec<_>>(),
            });
            let _ = fs::write(dir.join("lyrics.json"), v.to_string());
        }
    }
}

fn refresh_panel_cfg(
    dir: &Path,
    pcfg: &mut panel::PanelCfg,
    stamp: &mut Option<SystemTime>,
    rotate: &mut u32,
) {
    let now = fs::metadata(dir.join("panel-config.json"))
        .ok()
        .and_then(|m| m.modified().ok());
    if now != *stamp {
        *stamp = now;
        *pcfg = panel::load(dir);
        if let Some(r) = pcfg.rotate {
            *rotate = r % 360;
        }
        log_line(&format!(
            "panel config: brightness {:.2} rotate {}",
            pcfg.brightness, rotate
        ));
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(|s| s.as_str()).unwrap_or("--dash");
    let theme_arg = args.iter().position(|a| a == "--theme").and_then(|i| args.get(i + 1)).cloned();
    let theme_path = resolve_theme(theme_arg.as_ref());

    match mode {
        "--np-art-test" => {
            let path = args.get(1).ok_or_else(|| anyhow!("--np-art-test <file>"))?;
            smtc::com_init();
            let h = windows::core::HSTRING::from(path.clone());
            let op = windows::Storage::StorageFile::GetFileFromPathAsync(&h)?;
            let file = smtc::block_on(op.into_future())?;
            let stream = smtc::block_on(file.OpenReadAsync()?.into_future())?;
            match smtc::read_stream(stream) {
                Some(b) => {
                    let decoded = image::load_from_memory(&b);
                    let dims = decoded.as_ref().ok().map(|i| (i.width(), i.height()));
                    println!("bytes={} decode={:?}", b.len(), dims);
                }
                None => println!("stream read failed"),
            }
        }
        "--lyrics-test" => {
            let artist = args.get(1).cloned().unwrap_or_default();
            let title = args.get(2).cloned().unwrap_or_default();
            let dur: f64 = args.get(3).and_then(|x| x.parse().ok()).unwrap_or(0.0);
            match lyrics::fetch(&title, &artist, "", dur) {
                Some(l) => {
                    println!("{} lines, synced={}", l.len(), lyrics::is_synced(&l));
                    for x in l.iter().take(8) {
                        println!("{:>7.2}  {}", x.t, x.text);
                    }
                    let v = serde_json::json!({
                        "key": format!("{artist}|{title}"),
                        "lines": l.iter().map(|x| serde_json::json!({"t": x.t, "text": x.text})).collect::<Vec<_>>(),
                    });
                    let _ = fs::write(app_dir().join("lyrics.json"), v.to_string());
                    println!("wrote lyrics.json");
                }
                None => println!("no lyrics found"),
            }
        }
        "--spectrum-test" => {
            let spec = audio::start();
            std::thread::sleep(Duration::from_millis(800));
            println!("capture running: {}", spec.running.load(std::sync::atomic::Ordering::Relaxed));
            for _ in 0..10 {
                std::thread::sleep(Duration::from_millis(400));
                let b = spec.snapshot();
                let peak = b.iter().cloned().fold(0.0f32, f32::max);
                let avg: f32 = b.iter().sum::<f32>() / b.len() as f32;
                println!(
                    "peak={:.2} avg={:.2} low={:?} mid={:?} high={:?}",
                    peak,
                    avg,
                    b.get(2).map(|v| (v * 100.0).round() / 100.0),
                    b.get(16).map(|v| (v * 100.0).round() / 100.0),
                    b.get(40).map(|v| (v * 100.0).round() / 100.0)
                );
            }
        }
        "--fps-test" => {
            let mut fx = FpsView::default();
            let spec = audio::start();
            let dir = app_dir();
            for i in 0..6 {
                std::thread::sleep(Duration::from_millis(600));
                fx.poll(&dir);
                match &fx.now {
                    Some(s) => println!("{i}: {:.1} fps  {}", s.fps, s.name),
                    None => println!("{i}: no data (RTSS not running?)"),
                }
            }
        }
        "--wx-test" => {
            let dir = app_dir();
            match weather::read_config(&dir) {
                Some((lat, lon, unit, city)) => match weather::fetch(lat, lon, &city, &unit) {
                    Some(w) => {
                        weather::save_cache(&dir, &w);
                        println!(
                            "{} {:.1}C ({}) hum={} wind={:.1} code={} days={}",
                            w.city, w.temp, weather::label(w.code), w.hum, w.wind, w.code, w.days.len()
                        );
                    }
                    None => println!("fetch failed"),
                },
                None => println!("no weather-config.json"),
            }
        }
        "--np-test" => {
            match smtc::fetch() {
                Some(t) => {
                    println!(
                        "title={:?}\nartist={:?}\nalbum={:?}\nplaying={} pos={:.1}/{:.1}\nart={} bytes",
                        t.title,
                        t.artist,
                        t.album,
                        t.playing,
                        t.pos,
                        t.len,
                        t.art.as_ref().map(|a| a.len()).unwrap_or(0)
                    );
                    if let Some(a) = &t.art {
                        let p = app_dir().join("np-art.png");
                        let _ = fs::write(&p, a);
                        println!("wrote {}", p.display());
                    }
                }
                None => println!("no media session"),
            }
        }
        "--romanize" => {
            let text = match args.get(1) {
                Some(p) if p.starts_with('@') => fs::read_to_string(&p[1..]).unwrap_or_default(),
                Some(p) => p.clone(),
                None => String::new(),
            };
            if text.contains('\n') {
                for line in text.lines() {
                    if !line.trim().is_empty() {
                        println!("{}", romanize::romanize(line));
                    }
                }
            } else {
                println!("{}", romanize::romanize(text.trim()));
            }
        }
        "--temps" => {
            let mut sensors = Sensors::new();
            let st = sensors.read();
            let line = format!(
                "cpu={:.0}% cpu_temp={:?} gpu={:?} gpu_temp={:?} ram={:.1}/{:.1}GB disk_free={:.1}GB",
                st.cpu, st.cpu_temp, st.gpu, st.gpu_temp, st.mem_used, st.mem_total, st.disk_free
            );
            println!("{line}");
            log_line(&line);
        }
        "--reset" => {
            let path = args.get(1).ok_or_else(|| anyhow!("--reset <image>"))?;
            let mut link = Link::open()?;
            link.send_cmd(0x01, &[], false)?;
            log_line("device restart sent");
            std::thread::sleep(Duration::from_secs(3));
            let mut link2 = Link::open()?;
            link2.clear();
            std::thread::sleep(Duration::from_millis(300));
            let info = link2.info().unwrap_or_default();
            let ver = info.get("version").and_then(|v| v.as_str()).unwrap_or("?");
            link2.wrapped = ver.parse::<f64>().map(|v| v > 2.8).unwrap_or(false);
            let angle = info.get("angle").and_then(|v| v.as_u64()).map(|v| v as u32).unwrap_or(270);
            let img = image::open(path)?.to_rgb8();
            let out = apply_rotation(square_fit(&img, None), angle);
            let data = encode_png(&out)?;
            link2.send_jpeg(&data)?;
            log_line(&format!("reset: sent {} KB after restart", data.len() / 1024));
            println!("sent {} bytes", data.len());
        }
        "--info" => {
            let mut link = Link::open()?;
            let info = link.info()?;
            log_line(&format!("info: {info}"));
            println!("{info}");
        }
        "--render-theme" => {
            let theme = args.get(1).ok_or_else(|| anyhow!("--render-theme <theme> <out.png>"))?;
            let out = args.get(2).ok_or_else(|| anyhow!("--render-theme <theme> <out.png>"))?;
            let cfg = load_config(Path::new(theme))?;
            let p = Painter::new()?;
            let st = Stats {
                cpu: 37.0,
                cpu_temp: Some(52),
                gpu: Some(21),
                gpu_temp: Some(44),
                mem_used: 18.4,
                mem_total: 48.0,
                disk_free: 66.0,
                disk_total: 171.0,
                uptime_s: 7200,
                cpu_clock: 5.12,
                gpu_power: Some(186),
                net_down: 4.2,
                ..Default::default()
            };
            let mut hist = Hist::new();
            for (key, base, amp) in [("cpu", 35.0, 22.0), ("gpu", 40.0, 25.0), ("cpu_temp", 52.0, 3.0), ("gpu_temp", 44.0, 2.5)] {
                let mut q: VecDeque<f64> = VecDeque::new();
                for i in 0..90 {
                    q.push_back(base + amp * ((i as f64) * 0.21).sin());
                }
                hist.insert(key.to_string(), q);
            }
            let data = themes::Data::from_stats(&st, &hist);
            let name = cfg.renderer.clone().unwrap_or_default();
            if args.get(3).is_some() {
                themes::enable_bounds();
            }
            let img = themes::render(&name, &themes::Look::from_config(&cfg), &data, &p)
                .ok_or_else(|| anyhow!("unknown theme renderer: {name}"))?;
            img.save(out)?;
            if let Some(bp) = args.get(3) {
                let b = themes::bounds();
                std::fs::write(bp, serde_json::to_string_pretty(&b)?)?;
            }
            println!("wrote {out}");
        }
        "--render" => {
            let theme = args.get(1).ok_or_else(|| anyhow!("--render <theme> <out.png>"))?;
            let out = args.get(2).ok_or_else(|| anyhow!("--render <theme> <out.png>"))?;
            let p = Painter::new()?;
            let cfg = load_config(Path::new(theme))?;
            let mut np = NowPlaying::default();
            let spec_shot = audio::start();
            std::thread::sleep(Duration::from_millis(700));
            let sx_shot = spec_shot.snapshot();
            let ly_shot = fs::read_to_string(app_dir().join("lyrics.json"))
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .map(|v| LyrState {
                    key: v.get("key").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    lines: v
                        .get("lines")
                        .and_then(|x| x.as_array())
                        .map(|a| {
                            a.iter()
                                .map(|l| lyrics::Line {
                                    t: l.get("t").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                    text: l.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                    rom: romanize::romanize(l.get("text").and_then(|x| x.as_str()).unwrap_or("")),
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .unwrap_or_default();
            np.poll_if_due(&app_dir());
            let wx = weather::read_config(&app_dir())
                .and_then(|(lat, lon, unit, city)| weather::fetch(lat, lon, &city, &unit));
            let mut fx = FpsView::default();
            let spec = audio::start();
            if let Ok(txt) = fs::read_to_string(app_dir().join("fps.json")) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                    let n = v.get("fps").and_then(|x| x.as_f64()).unwrap_or(0.0);
                    let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    if n > 0.0 {
                        fx.now = Some(fps::Sample { name, fps: n });
                    }
                    if let Some(arr) = v.get("hist").and_then(|x| x.as_array()) {
                        for x in arr {
                            if let Some(v) = x.as_f64() { fx.hist.push_back(v); }
                        }
                    }
                }
            }
            let st = Stats {
                cpu: 37.0,
                cpu_temp: Some(52),
                gpu: Some(21),
                gpu_temp: Some(44),
                mem_used: 18.4,
                mem_total: 48.0,
                disk_free: 66.0,
                disk_total: 171.0,
                uptime_s: 7200,
                gpu_power: Some(186),
                gpu_fan: Some(41),
                vram_used: Some(6.2),
                vram_total: Some(12.0),
                cores: vec![37.0, 12.0, 64.0, 22.0, 41.0, 9.0, 55.0, 31.0, 18.0, 73.0, 27.0, 44.0],
                net_down: 4.2,
                net_up: 0.6,
                ping_ms: Some(14),
                ..Default::default()
            };
            let img = render(&cfg, &st, &Hist::new(), &p, &mut ImgCache::new(), &mut Anim::new(), &np, wx.as_ref(), &fx, &sx_shot, &ly_shot);
            img.save(out)?;
            println!("wrote {out}");
        }
        "--bench" => {
            let p = Painter::new()?;
            let mut link = Link::open()?;
            let info = link.info()?;
            let ver = info.get("version").and_then(|v| v.as_str()).unwrap_or("?");
            link.wrapped = ver.parse::<f64>().map(|v| v > 2.8).unwrap_or(false);
            let cfg = load_config(&theme_path).unwrap_or(Config { bg: Some("#0A0E14".into()), ..Default::default() });
            let mut bcache = ImgCache::new();
            let simple = render(&cfg, &Stats { cpu: 12.0, gpu: Some(3), gpu_temp: Some(39), mem_used: 8.0, mem_total: 48.0, disk_free: 66.0, disk_total: 171.0, uptime_s: 7200, ..Default::default() }, &Hist::new(), &p, &mut bcache, &mut Anim::new(), &NowPlaying::default(), None, &FpsView::default(), &[0.0f32; audio::BANDS], &LyrState::default());
            let mut complex = RgbImage::new(W, H);
            for (x, y, px) in complex.enumerate_pixels_mut() {
                let v = ((x * 7 + y * 13) % 255) as u8;
                *px = Rgb([v, v.wrapping_mul(3), v.wrapping_add(40)]);
            }
            for (label, img) in [("complex", complex), ("theme", simple)] {
                let jpeg = encode_capped(&img, 80)?;
                let n = 30;
                let t0 = Instant::now();
                for _ in 0..n { link.send_jpeg(&jpeg)?; }
                let dt = t0.elapsed().as_secs_f64();
                let fps = n as f64 / dt;
                let kb = jpeg.len() as f64 / 1024.0;
                let line = format!("{label}: {kb:.1} KB/frame, {fps:.1} fps, {:.0} KB/s", kb * fps);
                log_line(&line);
                println!("{line}");
                std::thread::sleep(Duration::from_millis(400));
            }
        }
        "--video" => {
            let src = args.get(1).ok_or_else(|| anyhow!("--video <file-or-folder> [fps]"))?;
            let fps: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(20);
            let cache = app_dir().join("frames");
            let frames = extract_frames(Path::new(src), fps, None, &cache)?;
            if frames.is_empty() { return Err(anyhow!("no frames")); }
            let mut link = Link::open()?;
            let info = link.info()?;
            let ver = info.get("version").and_then(|v| v.as_str()).unwrap_or("?");
            link.wrapped = ver.parse::<f64>().map(|v| v > 2.8).unwrap_or(false);
            log_line(&format!("video: {} frames @ {fps} fps", frames.len()));
            let period = Duration::from_secs_f64(1.0 / fps as f64);
            let mut next = Instant::now();
            let t_start = Instant::now();
            let mut sent: u64 = 0;
            loop {
                for f in &frames {
                    let bytes = fs::read(f)?;
                    link.send_jpeg(&bytes)?;
                    sent += 1;
                    if sent % 100 == 0 {
                        let secs = t_start.elapsed().as_secs_f64();
                        let line = format!("video: {sent} frames in {secs:.1}s = {:.1} fps", sent as f64 / secs);
                        log_line(&line);
                        if sent % 500 == 0 { println!("{line}"); }
                    }
                    next += period;
                    let now = Instant::now();
                    if next > now { std::thread::sleep(next - now); } else { next = now; }
                }
            }
        }
        _ => {
            let p = Painter::new()?;
            let dir = app_dir();
            let cmd_path = dir.join("command.json");
            let mut link: Option<Link> = None;
            let mut sensors = Sensors::new();
            let mut cmd = Command::default();
            let mut stamp: Option<SystemTime> = None;
            let _ = poll_command(&cmd_path, &mut stamp, &mut cmd);
            let mut theme_path = resolve_theme(cmd.theme.as_ref());
            let mut cfg = load_config(&theme_path)
                .unwrap_or(Config { bg: Some("#0A0E14".into()), ..Default::default() });
            let mut theme_stamp_now = theme_stamp(&theme_path);
            let mut img_cache: Option<(String, Option<Crop>, Vec<u8>)> = None;
            let mut vid_cache: Option<(String, Option<Crop>, u32, Vec<PathBuf>)> = None;
            let mut vid_rot: u32 = 0;
            let mut last_status = Instant::now() - Duration::from_secs(10);
            let mut rotate: u32 = 270;
            let mut last_ka = Instant::now() - Duration::from_secs(5);
            let mut st = sensors.read();
            let mut hist: Hist = HashMap::new();
            let mut imgmap: ImgCache = HashMap::new();
            let mut anim: Anim = HashMap::new();
            let mut np = NowPlaying::default();
            let spec_shot = audio::start();
            std::thread::sleep(Duration::from_millis(700));
            let sx_shot = spec_shot.snapshot();
            let ly_shot = fs::read_to_string(app_dir().join("lyrics.json"))
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .map(|v| LyrState {
                    key: v.get("key").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    lines: v
                        .get("lines")
                        .and_then(|x| x.as_array())
                        .map(|a| {
                            a.iter()
                                .map(|l| lyrics::Line {
                                    t: l.get("t").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                    text: l.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                    rom: romanize::romanize(l.get("text").and_then(|x| x.as_str()).unwrap_or("")),
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .unwrap_or_default();
            let mut wx: Option<weather::Wx> = None;
            let mut wx_last = Instant::now() - Duration::from_secs(3600);
            let mut wx_cfg_stamp: Option<SystemTime> = None;
            let mut fx = FpsView::default();
            let spec = audio::start();
            let mut ly = LyrState::default();
            let mut pcfg = panel::load(&dir);
            let mut pcfg_stamp = fs::metadata(dir.join("panel-config.json")).ok().and_then(|m| m.modified().ok());
            let mut ly_key = String::new();
            let (lytx, lyrx) = std::sync::mpsc::channel::<(String, Option<Vec<lyrics::Line>>)>();
            let mut stats_last = Instant::now() - Duration::from_secs(5);
            let mut ocache: Option<(String, Option<Crop>, u32, Vec<PathBuf>)> = None;
            let mut ocache_img: Option<(String, Option<Crop>, RgbImage)> = None;
            let mut vjob: Option<ExtractJob> = None;
            let mut vwant: Option<((String, Option<Crop>, u32, u32), Instant)> = None;
            let mut vretry: Option<Instant> = None;
            let mut dash_tint: Option<(Option<Rgb<u8>>, Config)> = None;
            let mut ojob: Option<ExtractJob> = None;
            let mut owant: Option<((String, Option<Crop>, u32, u32), Instant)> = None;
            let mut oretry: Option<Instant> = None;
            let mut album_acc: Option<image::Rgb<u8>> = None;
            let mut album_acc: Option<image::Rgb<u8>> = None;
            log_line("daemon ready");

            loop {
                if poll_command(&cmd_path, &mut stamp, &mut cmd) {
                    log_line(&format!("cmd: mode={} path={:?} crop={:?} fps={:?}", cmd.mode, cmd.path, cmd.crop, cmd.fps));
                    if let Some(t) = &cmd.theme {
                        theme_path = resolve_theme(Some(t));
                        if let Ok(c) = load_config(&theme_path) { cfg = c; }
                        theme_stamp_now = theme_stamp(&theme_path);
                        log_line(&format!(
                            "theme: {} ({} widgets)",
                            theme_path.file_stem().and_then(|s| s.to_str()).unwrap_or("?"),
                            cfg.widgets.len()
                        ));
                    }
                }
                // Overlay needs media. Without a path (e.g. "Apply to LCD" with only a
                // theme selected) render the theme as a dashboard instead of idling.
                if cmd.mode == "overlay"
                    && cmd
                        .path
                        .as_deref()
                        .map(|p| p.trim().is_empty())
                        .unwrap_or(true)
                {
                    cmd.mode = "dashboard".into();
                }

                {
                    let stamp = fs::metadata(dir.join("panel-config.json")).ok().and_then(|m| m.modified().ok());
                    if stamp != pcfg_stamp {
                        pcfg_stamp = stamp;
                        pcfg = panel::load(&dir);
                        if let Some(r) = pcfg.rotate {
                            rotate = r % 360;
                        }
                    }
                }
                if stats_last.elapsed() >= Duration::from_secs(1) {
                    st = sensors.read();
                    stats_last = Instant::now();
                    push_hist(&mut hist, &st);
                    np.poll_if_due(&dir);
                    fx.poll(&dir);
                    poll_lyrics(&dir, &np, &mut ly, &mut ly_key, &lyrx, &lytx);
                    {
                        let b = spec.snapshot();
                        let v = serde_json::json!({
                            "running": spec.running.load(std::sync::atomic::Ordering::Relaxed),
                            "bands": b.iter().map(|x| (x * 1000.0).round() / 1000.0).collect::<Vec<_>>(),
                        });
                        let _ = fs::write(dir.join("spectrum.json"), v.to_string());
                    }
                    if let Some(stamp) = fs::metadata(dir.join(weather::CONFIG)).and_then(|m| m.modified()).ok() {
                        if Some(stamp) != wx_cfg_stamp {
                            wx_cfg_stamp = Some(stamp);
                            wx_last = Instant::now() - Duration::from_secs(3600);
                        }
                    }
                    if wx_last.elapsed() >= Duration::from_secs(900) {
                        wx_last = Instant::now();
                        if let Some((lat, lon, unit, city)) = weather::read_config(&dir) {
                            match weather::fetch(lat, lon, &city, &unit) {
                                Some(w) => {
                                    weather::save_cache(&dir, &w);
                                    log_line(&format!("weather: {:.0}C {} {}", w.temp, w.city, weather::label(w.code)));
                                    wx = Some(w);
                                }
                                None => log_line("weather: fetch failed"),
                            }
                        }
                    }
                    write_stats(&dir, &st);
                }

                if link.is_none() {
                    match Link::open() {
                        Ok(mut l) => {
                            std::thread::sleep(Duration::from_millis(120));
                            let mut info = serde_json::Value::Null;
                            for attempt in 0..3 {
                                if let Ok(v) = l.info() {
                                    let good = v
                                        .get("version")
                                        .and_then(|x| x.as_str())
                                        .map(|s| s != "?")
                                        .unwrap_or(false);
                                    info = v;
                                    if good {
                                        break;
                                    }
                                }
                                if attempt < 2 {
                                    std::thread::sleep(Duration::from_millis(250));
                                }
                            }
                            let ver = info.get("version").and_then(|v| v.as_str()).unwrap_or("?");
                            l.wrapped = ver.parse::<f64>().map(|v| v > 2.8).unwrap_or(false);
                            rotate = info.get("angle").and_then(|v| v.as_u64()).map(|v| v as u32).unwrap_or(270);
                            if let Some(r) = pcfg.rotate {
                                rotate = r % 360;
                            }
                            log_line(&format!("connected fw {ver} angle {rotate}"));
                            let pj = serde_json::json!({
                                "fw": ver,
                                "uid": info.get("uid").and_then(|v| v.as_str()).unwrap_or(""),
                                "model": info.get("model").and_then(|v| v.as_str()).unwrap_or(""),
                                "angle": rotate,
                                "w": W,
                                "h": H,
                                "hardware_brightness": info.get("brightness").and_then(|v| v.as_u64()).unwrap_or(100),
                            });
                            let _ = fs::write(dir.join("panel.json"), pj.to_string());
                            panel::append_event(&dir, "connect", &format!("fw {ver} / angle {rotate}"));
                            let mut sp = RgbImage::from_pixel(W, H, Rgb([10, 13, 16]));
                            p.text(&mut sp, 34.0, 40, 190, "LOVI", Rgb([233, 236, 239]), &None, Some(true), None, None);
                            p.text(&mut sp, 34.0, 40, 234, "CONTROL", Rgb([233, 236, 239]), &None, Some(true), None, None);
                            p.text(&mut sp, 13.0, 42, 292, "480 x 480 LCD", Rgb([107, 116, 125]), &None, None, None, None);
                            rounded_rect(&mut sp, 40, 330, 28, 3, 1, Rgb([79, 191, 143]));
                            let comp = apply_rotation(sp, rotate);
                            if let Ok(j) = encode_capped(&comp, 100) {
                                let _ = l.send_jpeg(&j);
                                std::thread::sleep(Duration::from_millis(1200));
                            }
                            link = Some(l);
                        }
                        Err(e) => {
                            if last_status.elapsed() > Duration::from_secs(2) {
                                write_status(&dir, &cmd.mode, 0.0, Some(&e.to_string()));
                                last_status = Instant::now();
                            }
                            std::thread::sleep(Duration::from_secs(2));
                            continue;
                        }
                    }
                }

                let Some(mut l) = link.take() else { continue };
                let mut keep = true;
                if last_ka.elapsed() > Duration::from_millis(1500) {
                    l.keepalive();
                    last_ka = Instant::now();
                }
                if let Some(r) = cmd.rotate {
                    if r % 360 != rotate {
                        rotate = r % 360;
                        img_cache = None;
                        vid_cache = None;
                        log_line(&format!("rotate override {rotate}"));
                    }
                }

                match cmd.mode.as_str() {
                    "overlay" => {
                        let path = cmd.path.clone().unwrap_or_default();
                        let theme_here = resolve_theme(cmd.theme.as_ref());
                        let ocfg = load_config(&theme_here)
                            .unwrap_or(Config { bg: Some("#0A0E14".into()), ..Default::default() });
                        let mut tint_memo: Option<(Option<Rgb<u8>>, Config)> = None;
                        let is_video = cmd.video.unwrap_or(false);
                        if is_video {
                            let fps = cmd.fps.unwrap_or(20).clamp(1, 60);
                            let key3 = (path.clone(), cmd.crop.clone(), fps);
                            let key4 = (path.clone(), cmd.crop.clone(), fps, 0u32);
                            if ocache.as_ref().map(|c| (&c.0, &c.1, c.2)) != Some((&key3.0, &key3.1, key3.2)) {
                                ocache = None;
                                let meta = dir.join("frames-overlay.key");
                                let cache_dir = dir.join("frames-overlay");
                                let k = frame_key(&path, &cmd.crop, fps, 0);
                                if let Some(v) = load_cached_frames(&meta, &cache_dir, &k) {
                                    log_line(&format!("overlay video: reused {} frames", v.len()));
                                    ocache = Some((path.clone(), cmd.crop.clone(), fps, v));
                                }
                            }
                            if ocache.is_none() {
                                if owant.as_ref().map(|(k, _)| k != &key4).unwrap_or(true) {
                                    owant = Some((key4.clone(), Instant::now()));
                                    oretry = None;
                                }
                                let mut done: Option<Result<Vec<PathBuf>>> = None;
                                if let Some(j) = ojob.take() {
                                    if j.key != key4 {
                                        log_line("overlay extract: cancelled stale job");
                                    } else {
                                        match j.rx.try_recv() {
                                            Ok(res) => done = Some(res),
                                            Err(std::sync::mpsc::TryRecvError::Empty) => ojob = Some(j),
                                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
                                        }
                                    }
                                }
                                if let Some(res) = done {
                                    match res {
                                        Ok(frames) if !frames.is_empty() => {
                                            log_line(&format!("overlay video: {} frames @ {fps}", frames.len()));
                                            save_frame_key(&dir.join("frames-overlay.key"), &frame_key(&path, &cmd.crop, fps, 0));
                                            ocache = Some((path.clone(), cmd.crop.clone(), fps, frames));
                                        }
                                        Ok(_) => {
                                            log_line("overlay video: no frames written");
                                            oretry = Some(Instant::now() + Duration::from_secs(5));
                                        }
                                        Err(e) => {
                                            log_line(&format!("overlay video: extract failed: {e}"));
                                            oretry = Some(Instant::now() + Duration::from_secs(5));
                                        }
                                    }
                                } else {
                                    let stable = owant
                                        .as_ref()
                                        .map(|(_, t)| t.elapsed() >= Duration::from_millis(700))
                                        .unwrap_or(false);
                                    let cooled = oretry.map(|t| Instant::now() >= t).unwrap_or(true);
                                    if ojob.is_none() && stable && cooled {
                                        ojob = Some(spawn_extract(
                                            path.clone(),
                                            fps,
                                            cmd.crop.clone(),
                                            0,
                                            dir.join("frames-overlay"),
                                        ));
                                        log_line(&format!("overlay extract started @ {fps}"));
                                    }
                                    let t0 = owant.as_ref().map(|(_, t)| *t).unwrap_or_else(Instant::now);
                                    let tick = (t0.elapsed().as_millis() / 300) as usize;
                                    let n = fs::read_dir(dir.join("frames-overlay")).map(|d| d.count()).unwrap_or(0);
                                    let img = apply_rotation(
                                        draw_loading(&p, tick, t0.elapsed().as_secs(), &format!("{fps} fps - {n} frames")),
                                        rotate,
                                    );
                                    if let Ok(j) = encode_capped(&img, 45) {
                                        if let Err(e) = l.send_jpeg(&j) {
                                            log_line(&format!("overlay loading send error: {e}"));
                                            link = None;
                                            continue;
                                        }
                                    }
                                    write_status(&dir, "extracting", 0.0, None);
                                    if last_ka.elapsed() > Duration::from_millis(1500) {
                                        l.keepalive();
                                        last_ka = Instant::now();
                                    }
                                    if poll_command(&cmd_path, &mut stamp, &mut cmd) {
                                        link = Some(l);
                                        continue;
                                    }
                                    std::thread::sleep(Duration::from_millis(250));
                                    link = Some(l);
                                    continue;
                                }
                            }
                            if let Some((_, _, _, frames)) = &ocache {
                                let period = Duration::from_secs_f64(1.0 / fps as f64);
                                let mut next = Instant::now();
                                let t0 = Instant::now();
                                let mut sent = 0u64;
                                let mut composed: Option<Vec<u8>> = None;
                                let mut idx = 0u64;
                                // Compose at most 10 times per second; resend the previous JPEG
                                // for the frames in between.
                                let compose_step = (((fps + 9) / 10).max(1)) as u64;
                                'ov: for f in frames {
                                    idx += 1;
                                    let data = if (idx - 1) % compose_step != 0 && composed.is_some() {
                                        composed.clone().unwrap()
                                    } else {
                                    let Ok(bytes) = fs::read(f) else { continue };
                                    let Ok(dynimg) = image::load_from_memory(&bytes) else { continue };
                                    let mut frame = dynimg.to_rgb8();
                                    if frame.width() != W || frame.height() != H {
                                        frame = image::imageops::resize(&frame, W, H, image::imageops::FilterType::Lanczos3);
                                    }
                                    apply_scrim(&mut frame, ocfg.scrim.unwrap_or(0.45));
                                    if ocfg.palette.as_deref() == Some("album") && np.accent != album_acc {
                                        log_line(&format!("overlay album tint: accent={:?}", np.accent));
                                        album_acc = np.accent;
                                    }
                                    let cfg_now: &Config = match (ocfg.palette.as_deref() == Some("album"), np.accent) {
                                        (true, Some(acc)) => {
                                            let stale = tint_memo
                                                .as_ref()
                                                .map(|(a, _)| *a != Some(acc))
                                                .unwrap_or(true);
                                            if stale {
                                                tint_memo = Some((Some(acc), album_tint(&ocfg, acc)));
                                            }
                                            &tint_memo.as_ref().unwrap().1
                                        }
                                        _ => &ocfg,
                                    };
                                    widgets_only(&mut frame, cfg_now, &st, &hist, &p, &mut imgmap, &mut anim, &np, wx.as_ref(), &fx, &spec.snapshot(), &ly);
                                    let mut comp = if panel::night_now(&pcfg) {
                                        RgbImage::from_pixel(W, H, Rgb([0, 0, 0]))
                                    } else {
                                        let (dx, dy) = panel::shift_offset(&pcfg);
                                        panel::shift_image(apply_rotation(frame, rotate), dx, dy, BG)
                                    };
                                    panel::apply_brightness(&mut comp, panel::effective_brightness(&pcfg));
                                    let d = encode_capped(&comp, 70)?;
                                    composed = Some(d.clone());
                                    d
                                    };
                                    if let Err(e) = l.send_jpeg(&data) {
                                        log_line(&format!("overlay send error: {e}"));
                                        panel::append_event(&dir, "error", &e.to_string());
                                        keep = false;
                                        break 'ov;
                                    }
                                    sent += 1;
                                    next += period;
                                    let now = Instant::now();
                                    if next > now { std::thread::sleep(next - now); } else { next = now; }
                                    if sent % 10 == 0 {
                                        let secs = t0.elapsed().as_secs_f64().max(0.001);
                                        write_status(&dir, "overlay", sent as f64 / secs, None);
                                        refresh_panel_cfg(&dir, &mut pcfg, &mut pcfg_stamp, &mut rotate);
                                        np.poll_if_due(&dir);
                                        poll_lyrics(&dir, &np, &mut ly, &mut ly_key, &lyrx, &lytx);
                                        fx.poll(&dir);
                                        if let Some(stamp) = fs::metadata(dir.join(weather::CONFIG)).and_then(|m| m.modified()).ok() {
                                            if Some(stamp) != wx_cfg_stamp {
                                                wx_cfg_stamp = Some(stamp);
                                                wx_last = Instant::now() - Duration::from_secs(3600);
                                            }
                                        }
                                        if wx_last.elapsed() >= Duration::from_secs(900) {
                                            wx_last = Instant::now();
                                            if let Some((lat, lon, unit, city)) = weather::read_config(&dir) {
                                                match weather::fetch(lat, lon, &city, &unit) {
                                                    Some(w) => {
                                                        weather::save_cache(&dir, &w);
                                                        log_line(&format!("weather: {:.0}C {} {}", w.temp, w.city, weather::label(w.code)));
                                                        wx = Some(w);
                                                    }
                                                    None => log_line("weather: fetch failed"),
                                                }
                                            }
                                        }
                                        if last_ka.elapsed() > Duration::from_millis(1500) {
                                            l.keepalive();
                                            last_ka = Instant::now();
                                        }
                                        if poll_command(&cmd_path, &mut stamp, &mut cmd) {
                                            break 'ov;
                                        }
                                    }
                                }
                                if last_status.elapsed() > Duration::from_secs(2) {
                                    let secs = t0.elapsed().as_secs_f64().max(0.001);
                                    write_status(&dir, "overlay", sent as f64 / secs, None);
                                    last_status = Instant::now();
                                }
                            } else {
                                std::thread::sleep(Duration::from_millis(500));
                            }
                        } else {
                            let key = (path.clone(), cmd.crop.clone());
                            let fresh = ocache_img.as_ref().map(|c| (&c.0, &c.1)) != Some((&key.0, &key.1));
                            if fresh {
                                match image::open(&path) {
                                    Ok(im) => {
                                        ocache_img = Some((path.clone(), cmd.crop.clone(), square_fit(&im.to_rgb8(), cmd.crop.as_ref())));
                                    }
                                    Err(e) => {
                                        log_line(&format!("overlay image load failed: {e}"));
                                        ocache_img = None;
                                    }
                                }
                            }
                            if let Some((_, _, bg)) = &ocache_img {
                                let mut frame = bg.clone();
                                refresh_panel_cfg(&dir, &mut pcfg, &mut pcfg_stamp, &mut rotate);
                                np.poll_if_due(&dir);
                                poll_lyrics(&dir, &np, &mut ly, &mut ly_key, &lyrx, &lytx);
                                fx.poll(&dir);
                                if let Some(stamp) = fs::metadata(dir.join(weather::CONFIG)).and_then(|m| m.modified()).ok() {
                                    if Some(stamp) != wx_cfg_stamp {
                                        wx_cfg_stamp = Some(stamp);
                                        wx_last = Instant::now() - Duration::from_secs(3600);
                                    }
                                }
                                if wx_last.elapsed() >= Duration::from_secs(900) {
                                    wx_last = Instant::now();
                                    if let Some((lat, lon, unit, city)) = weather::read_config(&dir) {
                                        match weather::fetch(lat, lon, &city, &unit) {
                                            Some(w) => {
                                                weather::save_cache(&dir, &w);
                                                log_line(&format!("weather: {:.0}C {} {}", w.temp, w.city, weather::label(w.code)));
                                                wx = Some(w);
                                            }
                                            None => log_line("weather: fetch failed"),
                                        }
                                    }
                                }
                                apply_scrim(&mut frame, ocfg.scrim.unwrap_or(0.45));
                                if ocfg.palette.as_deref() == Some("album") && np.accent != album_acc {
                                    log_line(&format!("overlay album tint: accent={:?}", np.accent));
                                    album_acc = np.accent;
                                }
                                let cfg_now: &Config = match (ocfg.palette.as_deref() == Some("album"), np.accent) {
                                    (true, Some(acc)) => {
                                        let stale = tint_memo
                                            .as_ref()
                                            .map(|(a, _)| *a != Some(acc))
                                            .unwrap_or(true);
                                        if stale {
                                            tint_memo = Some((Some(acc), album_tint(&ocfg, acc)));
                                        }
                                        &tint_memo.as_ref().unwrap().1
                                    }
                                    _ => &ocfg,
                                };
                                widgets_only(&mut frame, cfg_now, &st, &hist, &p, &mut imgmap, &mut anim, &np, wx.as_ref(), &fx, &spec.snapshot(), &ly);
                                let mut comp = if panel::night_now(&pcfg) {
                                    RgbImage::from_pixel(W, H, Rgb([0, 0, 0]))
                                } else {
                                    let (dx, dy) = panel::shift_offset(&pcfg);
                                    panel::shift_image(apply_rotation(frame, rotate), dx, dy, BG)
                                };
                                panel::apply_brightness(&mut comp, panel::effective_brightness(&pcfg));
                                let data = encode_capped(&comp, 240)?;
                                if let Err(e) = l.send_jpeg(&data) {
                                    log_line(&format!("overlay send error: {e}"));
                                    keep = false;
                                }
                            }
                            if last_status.elapsed() > Duration::from_secs(2) {
                                write_status(&dir, "overlay", 0.0, None);
                                last_status = Instant::now();
                            }
                            let t0 = Instant::now();
                            while t0.elapsed() < Duration::from_secs(1) {
                                std::thread::sleep(Duration::from_millis(200));
                                if last_ka.elapsed() > Duration::from_millis(1500) {
                                    l.keepalive();
                                    last_ka = Instant::now();
                                }
                                if poll_command(&cmd_path, &mut stamp, &mut cmd) {
                                    break;
                                }
                            }
                        }
                    }
                    "image" => {
                        let path = cmd.path.clone().unwrap_or_default();
                        let key = (path.clone(), cmd.crop.clone());
                        if img_cache.as_ref().map(|c| (&c.0, &c.1)) != Some((&key.0, &key.1)) {
                            match image::open(&path) {
                                Ok(im) => {
                                    let out = apply_rotation(square_fit(&im.to_rgb8(), cmd.crop.as_ref()), rotate);
                                    let use_png = cmd.format.as_deref().unwrap_or("jpeg") != "jpeg";
                                    let data = if use_png { encode_png(&out)? } else { encode_capped(&out, 260)? };
                                    log_line(&format!("image frame {} KB ({})", data.len() / 1024, if use_png { "png" } else { "jpeg" }));
                                    img_cache = Some((path.clone(), cmd.crop.clone(), data));
                                }
                                Err(e) => {
                                    log_line(&format!("image load failed: {e}"));
                                    img_cache = None;
                                }
                            }
                        }
                        if let Some((_, _, jpeg)) = &img_cache {
                            if let Err(e) = l.send_jpeg(jpeg) {
                                log_line(&format!("send error: {e}"));
                            panel::append_event(&dir, "error", &e.to_string());
                                keep = false;
                            }
                        }
                        if last_status.elapsed() > Duration::from_secs(2) {
                            write_status(&dir, "image", 0.0, if img_cache.is_none() { Some("image not loaded") } else { None });
                            last_status = Instant::now();
                        }
                        let t0 = Instant::now();
                        while t0.elapsed() < Duration::from_secs(2) {
                            std::thread::sleep(Duration::from_millis(200));
                            if last_ka.elapsed() > Duration::from_millis(1500) {
                                l.keepalive();
                                last_ka = Instant::now();
                            }
                            if poll_command(&cmd_path, &mut stamp, &mut cmd) { break; }
                        }
                    }
                    "test" => {
                        let name = cmd.test.clone().unwrap_or_else(|| "bars".into());
                        if let Some(img) = panel::pattern(&name, &p) {
                            let mut comp = apply_rotation(img, rotate);
                            panel::apply_brightness(&mut comp, panel::effective_brightness(&pcfg));
                            let jpeg = encode_capped(&comp, 160)?;
                            if let Err(e) = l.send_jpeg(&jpeg) {
                                log_line(&format!("test send error: {e}"));
                                panel::append_event(&dir, "error", &e.to_string());
                                keep = false;
                            }
                            if last_status.elapsed() > Duration::from_secs(2) {
                                write_status(&dir, "test", 1.0, None);
                                last_status = Instant::now();
                            }
                        } else {
                            write_status(&dir, "test", 0.0, Some("unknown test pattern"));
                        }
                        let t0 = Instant::now();
                        while t0.elapsed() < Duration::from_secs(1) {
                            std::thread::sleep(Duration::from_millis(200));
                            if last_ka.elapsed() > Duration::from_millis(1500) {
                                l.keepalive();
                                last_ka = Instant::now();
                            }
                            if poll_command(&cmd_path, &mut stamp, &mut cmd) {
                                break;
                            }
                        }
                    }
                    "video" => {
                        let path = cmd.path.clone().unwrap_or_default();
                        let fps = cmd.fps.unwrap_or(20).clamp(1, 60);
                        if vid_rot != rotate {
                            vid_rot = rotate;
                            vid_cache = None;
                        }
                        let key3 = (path.clone(), cmd.crop.clone(), fps);
                        let key4 = (path.clone(), cmd.crop.clone(), fps, rotate);
                        if vid_cache.as_ref().map(|c| (&c.0, &c.1, c.2)) != Some((&key3.0, &key3.1, key3.2)) {
                            vid_cache = None;
                            let meta = dir.join("frames-video.key");
                            let cache = dir.join("frames-video");
                            let k = frame_key(&path, &cmd.crop, fps, rotate);
                            if let Some(v) = load_cached_frames(&meta, &cache, &k) {
                                log_line(&format!("video: reused {} frames", v.len()));
                                vid_cache = Some((path.clone(), cmd.crop.clone(), fps, v));
                            }
                        }
                        if vid_cache.is_none() {
                            if vwant.as_ref().map(|(k, _)| k != &key4).unwrap_or(true) {
                                vwant = Some((key4.clone(), Instant::now()));
                                vretry = None;
                            }
                            let mut done: Option<Result<Vec<PathBuf>>> = None;
                            if let Some(j) = vjob.take() {
                                if j.key != key4 {
                                    log_line("video extract: cancelled stale job");
                                } else {
                                    match j.rx.try_recv() {
                                        Ok(res) => done = Some(res),
                                        Err(std::sync::mpsc::TryRecvError::Empty) => vjob = Some(j),
                                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
                                    }
                                }
                            }
                            if let Some(res) = done {
                                match res {
                                    Ok(frames) if !frames.is_empty() => {
                                        log_line(&format!("video: {} frames @ {fps}", frames.len()));
                                        save_frame_key(&dir.join("frames-video.key"), &frame_key(&path, &cmd.crop, fps, rotate));
                                        vid_cache = Some((path.clone(), cmd.crop.clone(), fps, frames));
                                    }
                                    Ok(_) => {
                                        log_line("video extract: no frames written");
                                        vretry = Some(Instant::now() + Duration::from_secs(5));
                                    }
                                    Err(e) => {
                                        log_line(&format!("video extract failed: {e}"));
                                        vretry = Some(Instant::now() + Duration::from_secs(5));
                                    }
                                }
                            } else {
                                let stable = vwant
                                    .as_ref()
                                    .map(|(_, t)| t.elapsed() >= Duration::from_millis(700))
                                    .unwrap_or(false);
                                let cooled = vretry.map(|t| Instant::now() >= t).unwrap_or(true);
                                if vjob.is_none() && stable && cooled {
                                    vjob = Some(spawn_extract(
                                        path.clone(),
                                        fps,
                                        cmd.crop.clone(),
                                        rotate,
                                        dir.join("frames-video"),
                                    ));
                                    log_line(&format!("video extract started @ {fps}"));
                                }
                                let t0 = vwant.as_ref().map(|(_, t)| *t).unwrap_or_else(Instant::now);
                                let tick = (t0.elapsed().as_millis() / 300) as usize;
                                let n = fs::read_dir(dir.join("frames-video")).map(|d| d.count()).unwrap_or(0);
                                let img = apply_rotation(
                                    draw_loading(&p, tick, t0.elapsed().as_secs(), &format!("{fps} fps - {n} frames")),
                                    rotate,
                                );
                                if let Ok(j) = encode_capped(&img, 45) {
                                    if let Err(e) = l.send_jpeg(&j) {
                                        log_line(&format!("extract loading send error: {e}"));
                                        link = None;
                                        continue;
                                    }
                                }
                                write_status(&dir, "extracting", 0.0, None);
                                if last_ka.elapsed() > Duration::from_millis(1500) {
                                    l.keepalive();
                                    last_ka = Instant::now();
                                }
                                if poll_command(&cmd_path, &mut stamp, &mut cmd) {
                                    link = Some(l);
                                    continue;
                                }
                                std::thread::sleep(Duration::from_millis(250));
                                link = Some(l);
                                continue;
                            }
                        }
                        if let Some((_, _, _, frames)) = &vid_cache {
                            let period = Duration::from_secs_f64(1.0 / fps as f64);
                            let mut next = Instant::now();
                            let t_start = Instant::now();
                            let mut sent = 0u64;
                            log_line(&format!("video play: {} frames @ {fps}", frames.len()));
                            'play: for f in frames {
                                let Ok(bytes) = fs::read(f) else { continue };
                                let bright = panel::effective_brightness(&pcfg);
                                let (sdx, sdy) = panel::shift_offset(&pcfg);
                                let night = panel::night_now(&pcfg);
                                let payload = if night || bright < 0.995 || sdx != 0 || sdy != 0 {
                                    match image::load_from_memory(&bytes) {
                                        Ok(d) => {
                                            let mut im = if night {
                                                RgbImage::from_pixel(W, H, Rgb([0, 0, 0]))
                                            } else {
                                                panel::shift_image(d.to_rgb8(), sdx, sdy, BG)
                                            };
                                            panel::apply_brightness(&mut im, bright);
                                            encode_capped(&im, 60).unwrap_or_else(|_| bytes.clone())
                                        }
                                        Err(_) => bytes.clone(),
                                    }
                                } else if panel_jpeg_ok(&bytes) {
                                    bytes.clone()
                                } else {
                                    match image::load_from_memory(&bytes) {
                                        Ok(d) => encode_capped(&d.to_rgb8(), 60).unwrap_or_else(|_| bytes.clone()),
                                        Err(_) => bytes.clone(),
                                    }
                                };
                                if let Err(e) = l.send_jpeg(&payload) {
                                    log_line(&format!("video send error: {e}"));
                                    keep = false;
                                    break 'play;
                                }
                                sent += 1;
                                next += period;
                                let now = Instant::now();
                                if next > now { std::thread::sleep(next - now); } else { next = now; }
                                if sent % 10 == 0 {
                                    let secs = t_start.elapsed().as_secs_f64().max(0.001);
                                    write_status(&dir, "video", sent as f64 / secs, None);
                                    refresh_panel_cfg(&dir, &mut pcfg, &mut pcfg_stamp, &mut rotate);
                                    if last_ka.elapsed() > Duration::from_millis(1500) {
                                        l.keepalive();
                                        last_ka = Instant::now();
                                    }
                                    if poll_command(&cmd_path, &mut stamp, &mut cmd) {
                                        break 'play;
                                    }
                                }
                            }
                            if last_status.elapsed() > Duration::from_secs(2) {
                                let secs = t_start.elapsed().as_secs_f64().max(0.001);
                                write_status(&dir, "video", sent as f64 / secs, None);
                                last_status = Instant::now();
                            }
                        } else {
                            std::thread::sleep(Duration::from_millis(500));
                        }
                    }
                    _ => {
                        if let Some(now) = theme_stamp(&theme_path) {
                            if Some(now) != theme_stamp_now {
                                if let Ok(c) = load_config(&theme_path) { cfg = c; log_line("theme reloaded"); }
                                dash_tint = None;
                                theme_stamp_now = Some(now);
                            }
                        }
                        let attract = pcfg.attract && panel::idle_minutes() >= pcfg.attract_after_min as u64;
                        let cfg_now = if attract {
                            Config {
                                bg: Some("#0A0C0F".into()),
                                scrim: None,
                                palette: None,
                                widgets: vec![
                                    Widget { kind: "clock".into(), x: 56, y: 150, w: 368, h: 120, size: 96.0, color: Some("#E9ECEF".into()), ..Default::default() },
                                    Widget { kind: "date".into(), x: 60, y: 282, w: 368, h: 30, size: 16.0, color: Some("#8B98A8".into()), ..Default::default() },
                                ],
                                ..Default::default()
                            }
                        } else {
                            cfg.clone()
                        };
                        let animated = cfg_now.widgets.iter().any(|w| w.kind == "spectrum")
                            || cfg_now
                                .renderer
                                .as_deref()
                                .map(themes::animated)
                                .unwrap_or(false);
                        let bands_now = spec.snapshot();
                        let cfg_r: &Config = match (cfg_now.palette.as_deref() == Some("album"), np.accent) {
                            (true, Some(acc)) => {
                                let stale = dash_tint
                                    .as_ref()
                                    .map(|(a, _)| *a != Some(acc))
                                    .unwrap_or(true);
                                if stale {
                                    dash_tint = Some((Some(acc), album_tint(&cfg_now, acc)));
                                }
                                &dash_tint.as_ref().unwrap().1
                            }
                            _ => &cfg_now,
                        };
                        let mut img = apply_rotation(render_raw(cfg_r, &st, &hist, &p, &mut imgmap, &mut anim, &np, wx.as_ref(), &fx, &bands_now, &ly), rotate);
                        if panel::night_now(&pcfg) {
                            img = RgbImage::from_pixel(W, H, Rgb([0, 0, 0]));
                        } else {
                            let (dx, dy) = panel::shift_offset(&pcfg);
                            img = panel::shift_image(img, dx, dy, BG);
                        }
                        panel::apply_brightness(&mut img, panel::effective_brightness(&pcfg));
                        let jpeg = encode_capped(&img, if animated { 120 } else { 200 })?;
                        if let Err(e) = l.send_jpeg(&jpeg) {
                            log_line(&format!("send error: {e}"));
                            panel::append_event(&dir, "error", &e.to_string());
                            keep = false;
                        }
                        if last_status.elapsed() > Duration::from_secs(2) {
                            write_status(&dir, "dashboard", if animated { 10.0 } else { 1.0 }, None);
                            last_status = Instant::now();
                        }
                        std::thread::sleep(Duration::from_millis(if animated { 100 } else { 1000 }));
                    }
                }

                if keep {
                    link = Some(l);
                } else {
                    std::thread::sleep(Duration::from_secs(2));
                }
            }
        }
    }
    Ok(())
}


















