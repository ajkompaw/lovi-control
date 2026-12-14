#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(windows)]
use std::os::windows::process::CommandExt;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[path = "../weather.rs"]
mod weather;
#[path = "../digoo_style.rs"]
mod digoo_style;

// lovi-gui: control panel for the LovingCool LCD daemon.
// Writes command.json (watched by lovi-rust.exe) and previews the 480x480 result.

use eframe::egui;
use image::RgbImage;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

const BG: egui::Color32 = egui::Color32::from_rgb(12, 14, 16);
const PANEL: egui::Color32 = egui::Color32::from_rgb(17, 20, 23);
const RAISED: egui::Color32 = egui::Color32::from_rgb(22, 26, 30);
const LINE: egui::Color32 = egui::Color32::from_rgb(35, 42, 48);
const TEXT: egui::Color32 = egui::Color32::from_rgb(233, 236, 239);
const SUB: egui::Color32 = egui::Color32::from_rgb(161, 169, 178);
const MUTED: egui::Color32 = egui::Color32::from_rgb(107, 116, 125);
const ACCENT: egui::Color32 = egui::Color32::from_rgb(79, 191, 143);
const WARN: egui::Color32 = egui::Color32::from_rgb(216, 166, 87);
const DANGER: egui::Color32 = egui::Color32::from_rgb(224, 107, 107);

#[derive(Serialize, Clone, Copy, Default)]
struct Crop {
    x: u32,
    y: u32,
    size: u32,
}

#[derive(Serialize, Default)]
struct Cmd {
    mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    theme: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    crop: Option<Crop>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fps: Option<u32>,
}

fn app_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

// ---- autostart (Startup folder shortcut pointing at the daemon) ----

fn startup_lnk() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| {
        PathBuf::from(a)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Startup")
            .join("LoviCtrl.lnk")
    })
}

fn autostart_enabled() -> bool {
    startup_lnk().map(|p| p.exists()).unwrap_or(false)
}

fn ps_quote(p: &Path) -> String {
    p.to_string_lossy().replace('\'', "''")
}

/// Turn "start the daemon at login" on or off by adding/removing the Startup shortcut.
fn set_autostart(on: bool) -> Result<(), String> {
    let lnk = startup_lnk().ok_or_else(|| "APPDATA is not set".to_string())?;
    if !on {
        if lnk.exists() {
            std::fs::remove_file(&lnk).map_err(|e| format!("remove shortcut: {e}"))?;
        }
        glog("autostart off");
        return Ok(());
    }
    let dir = app_dir();
    let exe = dir.join("lovi-rust.exe");
    if !exe.exists() {
        return Err(format!("{} not found", exe.display()));
    }
    if let Some(parent) = lnk.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let script = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.WorkingDirectory='{}';$s.WindowStyle=7;$s.Save()",
        ps_quote(&lnk),
        ps_quote(&exe),
        ps_quote(&dir)
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().map_err(|e| format!("powershell: {e}"))?;
    if !lnk.exists() {
        return Err(format!(
            "shortcut not created: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    glog(&format!("autostart on -> {}", exe.display()));
    Ok(())
}

fn load_panel_cfg() -> PanelCfgUi {
    std::fs::read_to_string(app_dir().join("panel-config.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<PanelCfgUi>(&t).ok())
        .unwrap_or_default()
}

fn save_panel_cfg(c: &PanelCfgUi) {
    let _ = std::fs::write(
        app_dir().join("panel-config.json"),
        serde_json::to_string_pretty(c).unwrap_or_default(),
    );
}

fn glog(msg: &str) {
    use std::io::Write;
    let p = app_dir().join("gui.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{} {}", chrono::Local::now().format("%H:%M:%S%.3f"), msg);
    }
}

fn write_cmd(cmd: &Cmd) -> std::io::Result<()> {
    let dir = app_dir();
    let tmp = dir.join("command.tmp");
    let text = serde_json::to_string(cmd).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, dir.join("command.json"))
}

enum Loaded {
    Ok(RgbImage, u32, u32, PathBuf, bool, Vec<RgbImage>, Option<PathBuf>),
    Err(String),
}

const PV_W: u32 = 640;

struct Player {
    child: std::process::Child,
    rx: Receiver<Vec<u8>>,
    h: u32,
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[allow(dead_code)]
fn ensure_proxy(src: &Path) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let meta = std::fs::metadata(src).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    src.to_string_lossy().hash(&mut h);
    meta.len().hash(&mut h);
    "proxy-v2".hash(&mut h);
    if let Ok(t) = meta.modified() {
        if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
            d.as_secs().hash(&mut h);
        }
    }
    let dir = app_dir().join("proxies");
    let _ = std::fs::create_dir_all(&dir);
    let out = dir.join(format!("{:016x}.mp4", h.finish()));
    if out.exists() {
        return Some(out);
    }
    let tmp = dir.join(format!("{:016x}.part.mp4", h.finish()));
    let _ = std::fs::remove_file(&tmp);
    glog(&format!("building proxy for {}", src.display()));
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-noautorotate", "-y", "-i"])
        .arg(src)
        .args([
            "-vf",
            "fps=15,scale=640:-2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "23",
            "-an",
        ])
        .arg(&tmp)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .ok()?;
    if !status.success() {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    std::fs::rename(&tmp, &out).ok()?;
    Some(out)
}

fn start_player(path: &Path, h: u32) -> Option<Player> {
    use std::process::Stdio;
    // Force the exact frame size the reader expects; `scale=:-2` can round to a
    // different even height and every frame then shifts by a row or two.
    let h = h.max(2) & !1;
    let vf = format!("fps=15,scale=640:{h}");
    let mut child = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-re", "-stream_loop", "-1", "-i"])
        .arg(path)
        .args([
            "-vf",
            &vf,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::sync_channel(2);
    std::thread::spawn(move || {
        use std::io::Read;
        let size = (PV_W * h * 3) as usize;
        let mut buf = vec![0u8; size];
        loop {
            if out.read_exact(&mut buf).is_err() {
                break;
            }
            let frame = std::mem::replace(&mut buf, vec![0u8; size]);
            if tx.send(frame).is_err() {
                break;
            }
        }
    });
    Some(Player { child, rx, h })
}

#[derive(Serialize, Deserialize, Clone)]
struct PanelCfgUi {
    #[serde(default = "pc_one")] brightness: f32,
    #[serde(default)] burn_in: bool,
    #[serde(default = "pc_sixty")] shift_min: u32,
    #[serde(default = "pc_two")] shift_px: i32,
    #[serde(default)] auto_dim: bool,
    #[serde(default = "pc_ten")] dim_after_min: u32,
    #[serde(default = "pc_quarter")] dim_level: f32,
    #[serde(default)] night: bool,
    #[serde(default = "pc_ns")] night_start: String,
    #[serde(default = "pc_ne")] night_end: String,
    #[serde(default)] rotate: Option<u32>,
    #[serde(default)] attract: bool,
    #[serde(default = "pc_ten")] attract_after_min: u32,
}
fn pc_one() -> f32 { 1.0 }
fn pc_sixty() -> u32 { 60 }
fn pc_two() -> i32 { 2 }
fn pc_ten() -> u32 { 10 }
fn pc_quarter() -> f32 { 0.25 }
fn pc_ns() -> String { "23:30".into() }
fn pc_ne() -> String { "07:00".into() }
impl Default for PanelCfgUi {
    fn default() -> Self {
        Self { brightness: 1.0, burn_in: false, shift_min: 60, shift_px: 2, auto_dim: false, dim_after_min: 10, dim_level: 0.25, night: false, night_start: "23:30".into(), night_end: "07:00".into(), rotate: None, attract: false, attract_after_min: 10 }
    }
}

struct App {
    // preview image + original dimensions
    src: Option<RgbImage>,
    src_w: u32,
    src_h: u32,
    path: Option<PathBuf>,
    is_video: bool,
    tex: Option<egui::TextureHandle>,

    // crop rectangle in preview pixels
    crop_on: bool,
    crop_size: f32,
    crop_pos: egui::Pos2,
    dragging_handle: bool,

    fps: u32,
    theme: String,

    message: String,
    status: String,
    status_seen: Instant,
    last_save: Instant,

    rx: Option<Receiver<Loaded>>,
    loading_preview: bool,
    expect_mode: Option<String>,
    send_started: Option<Instant>,
    pending_crop: Option<(u32, u32, u32)>,
    booted: bool,
    frames: Vec<RgbImage>,
    frame_tex: Vec<egui::TextureHandle>,
    anim_t0: Instant,
    player: Option<Player>,
    live_tex: Option<egui::TextureHandle>,
    tab: usize,
    designer: Designer,
    lcd_mode: usize,
    lcd_theme: String,
    lcd_widgets: Vec<W>,
    lcd_theme_loaded: String,
    lcd_bg: Option<String>,
    startup: bool,
    pcfg: PanelCfgUi,
    pinfo: serde_json::Value,
    pevents: Vec<(String, String, String)>,
    last_panel: Instant,
    panel_saved: Option<Instant>,
}

impl Default for App {
    fn default() -> Self {
        Self {
            src: None,
            src_w: 0,
            src_h: 0,
            path: None,
            is_video: false,
            tex: None,
            crop_on: true,
            crop_size: 0.0,
            crop_pos: egui::Pos2::ZERO,
            dragging_handle: false,
            fps: 20,
            theme: "midnight".into(),
            message: "Pick a photo or video to begin.".into(),
            status: "...".into(),
            status_seen: Instant::now() - Duration::from_secs(5),
            last_save: Instant::now(),
            rx: None,
            loading_preview: false,
            expect_mode: None,
            send_started: None,
            pending_crop: None,
            booted: false,
            frames: Vec::new(),
            frame_tex: Vec::new(),
            anim_t0: Instant::now(),
            player: None,
            live_tex: None,
            tab: 0,
            designer: Designer::new(),
            lcd_mode: 0,
            lcd_theme: "midnight".into(),
            lcd_widgets: Vec::new(),
            lcd_theme_loaded: String::new(),
            lcd_bg: None,
            startup: autostart_enabled(),
            pcfg: load_panel_cfg(),
            pinfo: serde_json::Value::Null,
            pevents: Vec::new(),
            last_panel: Instant::now() - Duration::from_secs(5),
            panel_saved: None,
        }
    }
}

impl App {
    fn start_load(&mut self, path: PathBuf, video: bool) {
        glog(&format!("start_load video={video} path={}", path.display()));
        self.player = None;
        self.live_tex = None;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.loading_preview = true;
        self.src = None;
        self.tex = None;
        self.path = Some(path.clone());
        self.is_video = video;
        self.message = if video {
            "Reading the first frame...".into()
        } else {
            "Loading image...".into()
        };

        let ppath = path.clone();
        std::thread::spawn(move || {
            glog("thread: start");
            if video {
                let out = Command::new("ffprobe")
                    .args([
                        "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height",
                        "-of", "csv=p=0",
                    ])
                    .arg(&path)
                    .creation_flags(CREATE_NO_WINDOW)
        .output();
                let dims = out.ok().and_then(|o| String::from_utf8(o.stdout).ok()).and_then(|s| {
                    let mut it = s.trim().split(',');
                    Some((
                        it.next()?.trim().parse::<u32>().ok()?,
                        it.next()?.trim().parse::<u32>().ok()?,
                    ))
                });
                let (sw, sh) = dims.unwrap_or((0, 0));
                glog(&format!("ffprobe dims {sw}x{sh}"));

                let tmp = app_dir().join("preview.png");
                let _ = std::fs::remove_file(&tmp);
                let ok = Command::new("ffmpeg")
                    .args(["-hide_banner", "-loglevel", "error", "-noautorotate", "-y", "-i"])
                    .arg(&path)
                    .args(["-frames:v", "1", "-vf", "scale=w='min(640,iw)':h=-2"])
                    .arg(&tmp)
                    .creation_flags(CREATE_NO_WINDOW)
        .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                glog(&format!("ffmpeg still ok={ok}"));
                if ok {
                    if let Ok(img) = image::open(&tmp) {
                        let im = img.to_rgb8();
                        let (pw, ph) = (im.width(), im.height());
                        glog(&format!("still {pw}x{ph}"));
                        let (dw, dh) = if sw > 0 && sh > 0 { (sw, sh) } else { (pw, ph) };
                        let _ = tx.send(Loaded::Ok(im, dw, dh, path.clone(), true, Vec::new(), None));
                        return;
                    }
                }
                glog("preview failed");
                let _ = tx.send(Loaded::Err("Could not read a frame from that video (unsupported codec?)".into()));
            } else {
                match image::open(&path) {
                    Ok(img) => {
                        let im = img.to_rgb8();
                        let (w, h) = (im.width(), im.height());
                        glog(&format!("image loaded {w}x{h}"));
                        let _ = tx.send(Loaded::Ok(im, w, h, path, false, Vec::new(), None));
                    }
                    Err(e) => {
                        glog(&format!("image failed: {e}"));
                        let _ = tx.send(Loaded::Err(format!("Could not open image: {e}")));
                    }
                }
            }
        });

    }

    fn poll_load(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.rx else { return };
        match rx.try_recv() {
            Ok(Loaded::Ok(img, sw, sh, path, video, frames, _proxy)) => {
                glog(&format!("poll_load Ok {}x{} src={}x{} frames={}", img.width(), img.height(), sw, sh, frames.len()));
                let (w, h) = (img.width() as f32, img.height() as f32);
                self.crop_size = w.min(h);
                self.crop_pos = egui::pos2((w - self.crop_size) / 2.0, (h - self.crop_size) / 2.0);
                self.src_w = sw;
                self.src_h = sh;
                self.path = Some(path);
                self.is_video = video;
                self.src = Some(img);
                self.tex = None;
                self.frames = frames;
                self.frame_tex.clear();
                self.anim_t0 = Instant::now();
                self.loading_preview = false;
                self.rx = None;
                if video {
                    if let Some(p) = self.path.clone() {
                        let hh = if sw > 0 {
                            ((((PV_W as u64 * sh as u64 + sw as u64 / 2) / sw as u64) as u32).max(2)) & !1
                        } else {
                            180
                        };
                        self.player = start_player(&p, hh.max(2));
                        glog(if self.player.is_some() { "live preview started" } else { "live preview failed" });
                    }
                }
                if let Some((cx, cy, cs)) = self.pending_crop.take() {
                    let factor = if self.src_w > 0 { w / self.src_w as f32 } else { 1.0 };
                    let s = (cs as f32 * factor).clamp(32.0, w.min(h));
                    self.crop_size = s;
                    self.crop_pos = egui::pos2(
                        (cx as f32 * factor).clamp(0.0, w - s),
                        (cy as f32 * factor).clamp(0.0, h - s),
                    );
                }
                self.message = if video {
                    format!("Video ready ({}x{}). Drag the square, then play.", sw, sh)
                } else {
                    "Photo ready. Drag the square to choose the crop.".into()
                };
                self.update_texture(ctx);
            }
            Ok(Loaded::Err(e)) => {
                glog(&format!("poll_load Err {e}"));
                self.loading_preview = false;
                self.rx = None;
                self.message = e;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.loading_preview = false;
                self.rx = None;
            }
        }
    }

    fn update_texture(&mut self, ctx: &egui::Context) {
        if let Some(img) = &self.src {
            if self.tex.is_none() {
                let color = egui::ColorImage::from_rgb([img.width() as usize, img.height() as usize], img.as_raw());
                self.tex = Some(ctx.load_texture("preview", color, egui::TextureOptions::LINEAR));
            }
        }
    }

    fn current_crop(&self) -> Option<Crop> {
        if !self.crop_on || self.crop_size <= 0.0 {
            return None;
        }
        let img = self.src.as_ref()?;
        let pw = img.width() as f32;
        let factor = if pw > 0.0 { self.src_w as f32 / pw } else { 1.0 };
        let size = (((self.crop_size * factor) as u32) / 2 * 2).clamp(2, self.src_w.min(self.src_h));
        let x = ((self.crop_pos.x * factor) as u32).min(self.src_w.saturating_sub(size));
        let y = ((self.crop_pos.y * factor) as u32).min(self.src_h.saturating_sub(size));
        Some(Crop { x, y, size })
    }

    fn send(&mut self, mode: &str) {
        let mut cmd = Cmd {
            mode: mode.into(),
            theme: None,
            path: None,
            crop: None,
            fps: None,
        };
        match mode {
            "image" | "video" => {
                let Some(path) = self.path.clone() else {
                    self.message = "Pick a file first.".into();
                    return;
                };
                cmd.path = Some(path.to_string_lossy().to_string());
                cmd.crop = self.current_crop();
                if mode == "video" {
                    cmd.fps = Some(self.fps);
                }
            }
            _ => cmd.theme = Some(self.theme.clone()),
        }
        match write_cmd(&cmd) {
            Ok(_) => {
                self.message = format!("Sent: {mode}");
                self.expect_mode = Some(mode.to_string());
                self.send_started = Some(Instant::now());
            }
            Err(e) => self.message = format!("Failed: {e}"),
        }
    }

    fn poll_status(&mut self) {
        if self.status_seen.elapsed() < Duration::from_millis(500) {
            return;
        }
        self.status_seen = Instant::now();
        if let Ok(text) = std::fs::read_to_string(app_dir().join("status.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                let mode = v.get("mode").and_then(|m| m.as_str()).unwrap_or("?").to_string();
                let conn = v.get("connected").and_then(|c| c.as_bool()).unwrap_or(false);
                let fps = v.get("fps").and_then(|f| f.as_f64()).unwrap_or(0.0);
                let err = v.get("error").and_then(|e| e.as_str()).unwrap_or("");
                self.status = if !conn {
                    format!("LCD: disconnected ({err})")
                } else if fps > 0.0 {
                    format!("LCD: {mode} - {fps:.0} fps")
                } else {
                    format!("LCD: {mode}")
                };
                if let Some(want) = &self.expect_mode {
                    if mode == *want {
                        self.expect_mode = None;
                        self.send_started = None;
                    }
                }
                if let Some(t) = self.send_started {
                    if t.elapsed() > Duration::from_secs(180) {
                        self.expect_mode = None;
                        self.send_started = None;
                        self.message = "Timed out waiting for the LCD daemon.".into();
                    }
                }
            }
        } else {
            self.status = "LCD daemon not running".into();
        }
    }

    fn save_state(&self) {
        let v = serde_json::json!({
            "path": self.path.as_ref().map(|p| p.to_string_lossy().to_string()),
            "video": self.is_video,
            "crop": self.current_crop().map(|c| (c.x, c.y, c.size)),
            "crop_on": self.crop_on,
            "fps": self.fps,
            "theme": self.theme,
            "lcd_mode": self.lcd_mode,
            "lcd_theme": self.lcd_theme,
            "tab": self.tab,
            "dview": self.designer.view,
        });
        let _ = std::fs::write(app_dir().join("gui-state.json"), v.to_string());
    }

    fn restore(&mut self, ctx: &egui::Context) {
        if let Ok(txt) = std::fs::read_to_string(app_dir().join("gui-state.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                if let Some(f) = v.get("fps").and_then(|x| x.as_u64()) {
                    self.fps = (f as u32).clamp(5, 30);
                }
                if let Some(t) = v.get("theme").and_then(|x| x.as_str()) {
                    self.theme = t.to_string();
                }
                if let Some(t) = v.get("tab").and_then(|x| x.as_u64()) {
                    self.tab = (t as usize).min(3);
                }
                if let Some(d) = v.get("dview").and_then(|x| x.as_u64()) {
                    self.designer.view = (d as usize).min(1);
                }
                if let Some(m) = v.get("lcd_mode").and_then(|x| x.as_u64()) {
                    self.lcd_mode = m as usize;
                }
                if let Some(t) = v.get("lcd_theme").and_then(|x| x.as_str()) {
                    self.lcd_theme = t.to_string();
                }
                if let Some(false) = v.get("crop_on").and_then(|x| x.as_bool()) {
                    self.crop_on = false;
                }
                if let Some(arr) = v.get("crop").and_then(|x| x.as_array()) {
                    if arr.len() == 3 {
                        let x = arr[0].as_u64().unwrap_or(0) as u32;
                        let y = arr[1].as_u64().unwrap_or(0) as u32;
                        let s = arr[2].as_u64().unwrap_or(0) as u32;
                        if s > 0 {
                            self.pending_crop = Some((x, y, s));
                            self.crop_on = true;
                        }
                    }
                }
                if let Some(p) = v.get("path").and_then(|x| x.as_str()) {
                    if std::path::Path::new(p).exists() {
                        glog(&format!("restore gui-state {p}"));
                        self.start_load(PathBuf::from(p), v.get("video").and_then(|x| x.as_bool()).unwrap_or(false));
                        return;
                    }
                }
            }
        }
        let Ok(text) = std::fs::read_to_string(app_dir().join("command.json")) else { return };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return };
        if let Some(t) = v.get("theme").and_then(|x| x.as_str()) {
            self.theme = t.to_string();
        }
        if let Some(f) = v.get("fps").and_then(|x| x.as_u64()) {
            self.fps = (f as u32).clamp(5, 30);
        }
        let mode = v.get("mode").and_then(|x| x.as_str()).unwrap_or("");
        let overlay_video = v.get("video").and_then(|x| x.as_bool()).unwrap_or(false);
        if (mode == "image" || mode == "video" || mode == "overlay") && v.get("path").and_then(|x| x.as_str()).is_some() {
            let p = v.get("path").and_then(|x| x.as_str()).unwrap().to_string();
            if let Some(c) = v.get("crop").and_then(|x| x.as_object()) {
                let x = c.get("x").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let y = c.get("y").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let s = c.get("size").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                if s > 0 {
                    self.pending_crop = Some((x, y, s));
                    self.crop_on = true;
                }
            }
            let video = mode == "video" || (mode == "overlay" && overlay_video);
            glog(&format!("restore {mode} {p}"));
            self.start_load(PathBuf::from(p), video);
        }
    }

    fn preview(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let size = egui::vec2(480.0, 480.0);
        let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, egui::Color32::from_rgb(8, 10, 12));

        self.update_texture(ctx);
        let Some((iw, ih)) = self.src.as_ref().map(|i| (i.width() as f32, i.height() as f32)) else {
            let msg = if self.loading_preview { "Loading preview..." } else { "No media selected" };
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                msg,
                egui::FontId::proportional(16.0),
                MUTED,
            );
            return;
        };

        let scale = (rect.width() / iw).min(rect.height() / ih);
        let draw = egui::Rect::from_center_size(rect.center(), egui::vec2(iw * scale, ih * scale));
        if let Some(tex) = &self.live_tex {
            painter.image(
                tex.id(),
                draw,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        } else if let Some(tex) = &self.tex {
            painter.image(
                tex.id(),
                draw,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }

        if self.crop_on {
            let origin = draw.min;
            let crop_rect = egui::Rect::from_min_size(
                origin + egui::vec2(self.crop_pos.x * scale, self.crop_pos.y * scale),
                egui::vec2(self.crop_size * scale, self.crop_size * scale),
            );

            let dim = egui::Color32::from_black_alpha(140);
            painter.rect_filled(egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, crop_rect.min.y)), 0.0, dim);
            painter.rect_filled(egui::Rect::from_min_max(egui::pos2(rect.min.x, crop_rect.max.y), rect.max), 0.0, dim);
            painter.rect_filled(egui::Rect::from_min_max(egui::pos2(rect.min.x, crop_rect.min.y), egui::pos2(crop_rect.min.x, crop_rect.max.y)), 0.0, dim);
            painter.rect_filled(egui::Rect::from_min_max(egui::pos2(crop_rect.max.x, crop_rect.min.y), egui::pos2(rect.max.x, crop_rect.max.y)), 0.0, dim);

            painter.rect_stroke(crop_rect, 0.0, egui::Stroke::new(2.0, ACCENT));
            for i in 1..3 {
                let t = i as f32 / 3.0;
                let x = crop_rect.min.x + crop_rect.width() * t;
                let y = crop_rect.min.y + crop_rect.height() * t;
                painter.line_segment([egui::pos2(x, crop_rect.min.y), egui::pos2(x, crop_rect.max.y)], egui::Stroke::new(1.0, egui::Color32::from_white_alpha(60)));
                painter.line_segment([egui::pos2(crop_rect.min.x, y), egui::pos2(crop_rect.max.x, y)], egui::Stroke::new(1.0, egui::Color32::from_white_alpha(60)));
            }
            let handle = egui::Rect::from_center_size(crop_rect.max, egui::vec2(14.0, 14.0));
            painter.rect_filled(handle, 2.0, ACCENT);

            if resp.drag_started() {
                if let Some(p) = ctx.pointer_latest_pos() {
                    self.dragging_handle = (p - crop_rect.max).length() < 24.0;
                }
            }
            if resp.dragged() {
                let d = resp.drag_delta();
                if self.dragging_handle {
                    let delta = (d.x + d.y) / 2.0 / scale;
                    self.crop_size = (self.crop_size + delta).clamp(32.0, iw.min(ih));
                } else {
                    self.crop_pos += egui::vec2(d.x / scale, d.y / scale);
                }
                self.crop_pos.x = self.crop_pos.x.clamp(0.0, iw - self.crop_size);
                self.crop_pos.y = self.crop_pos.y.clamp(0.0, ih - self.crop_size);
            }
        }

        painter.text(
            draw.min + egui::vec2(6.0, 6.0),
            egui::Align2::LEFT_TOP,
            format!("{}x{}", self.src_w.max(iw as u32), self.src_h.max(ih as u32)),
            egui::FontId::monospace(11.0),
            egui::Color32::from_white_alpha(180),
        );
        panel_frame(&painter, rect);
    }
}

impl App {
    fn push_cmd(&self, v: serde_json::Value) {
        let dir = app_dir();
        let tmp = dir.join("command.tmp");
        if std::fs::write(&tmp, v.to_string()).is_ok() {
            let _ = std::fs::rename(tmp, dir.join("command.json"));
        }
    }

    fn panel_ui(&mut self, ui: &mut egui::Ui) {
        let mut dirty = false;
        let mono = |s: String| {
            egui::RichText::new(s)
                .size(11.0)
                .family(egui::FontFamily::Monospace)
                .color(SUB)
        };
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Changes apply immediately and save automatically")
                    .size(11.0)
                    .color(MUTED),
            );
            if let Some(t) = self.panel_saved {
                if t.elapsed() < Duration::from_secs(3) {
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("Saved").size(11.0).color(ACCENT));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ghost_button(ui, "Save settings").clicked() {
                    save_panel_cfg(&self.pcfg);
                    self.panel_saved = Some(Instant::now());
                }
            });
        });
        ui.add_space(14.0);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(500.0);

                section_label(ui, "Link");
                ui.add_space(8.0);
                let fw = self.pinfo.get("fw").and_then(|x| x.as_str()).unwrap_or("?");
                let model = self.pinfo.get("model").and_then(|x| x.as_str()).unwrap_or("-");
                let uid = self.pinfo.get("uid").and_then(|x| x.as_str()).unwrap_or("-");
                let angle = self.pinfo.get("angle").and_then(|x| x.as_i64()).unwrap_or(0);
                let hwb = self
                    .pinfo
                    .get("hardware_brightness")
                    .and_then(|x| x.as_i64())
                    .unwrap_or(0);
                for (k, v) in [
                    ("Status", self.status.clone()),
                    ("Port", "COM3 · 2 Mbaud".to_string()),
                    ("Firmware", fw.to_string()),
                    ("Model", model.to_string()),
                    ("UID", uid.to_string()),
                    ("Native angle", format!("{angle}°")),
                    ("Hardware brightness", format!("{hwb}%")),
                ] {
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [150.0, 18.0],
                            egui::Label::new(egui::RichText::new(k).size(11.0).color(MUTED)),
                        );
                        ui.label(mono(v));
                    });
                }

                ui.add_space(18.0);
                hairline(ui);
                ui.add_space(18.0);

                section_label(ui, "Display");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [150.0, 18.0],
                        egui::Label::new(egui::RichText::new("Brightness").size(11.0).color(MUTED)),
                    );
                    if ui
                        .add(egui::Slider::new(&mut self.pcfg.brightness, 0.15..=1.0).show_value(false))
                        .changed()
                    {
                        dirty = true;
                    }
                    ui.label(mono(format!("{:.0}%", self.pcfg.brightness * 100.0)));
                });
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [150.0, 18.0],
                        egui::Label::new(egui::RichText::new("Orientation").size(11.0).color(MUTED)),
                    );
                    let cur = self.pcfg.rotate.unwrap_or(270);
                    for d in [0u32, 90, 180, 270] {
                        if ui.selectable_label(cur == d, format!("{d}°")).clicked() {
                            self.pcfg.rotate = Some(d);
                            dirty = true;
                        }
                    }
                });
                ui.label(
                    egui::RichText::new("270° is correct for this model; change it only if the panel is remounted")
                        .size(11.0)
                        .color(MUTED),
                );

                ui.add_space(18.0);
                hairline(ui);
                ui.add_space(18.0);

                section_label(ui, "Burn-in guard");
                ui.add_space(8.0);
                if ui.checkbox(&mut self.pcfg.burn_in, "Pixel shift").changed() {
                    dirty = true;
                }
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [150.0, 18.0],
                        egui::Label::new(egui::RichText::new("Shift every").size(11.0).color(MUTED)),
                    );
                    if ui
                        .add(egui::DragValue::new(&mut self.pcfg.shift_min).range(5..=240))
                        .changed()
                    {
                        dirty = true;
                    }
                    ui.label(mono("min".into()));
                    ui.add_space(10.0);
                    if ui
                        .add(egui::DragValue::new(&mut self.pcfg.shift_px).range(1..=8))
                        .changed()
                    {
                        dirty = true;
                    }
                    ui.label(mono("px".into()));
                });
                if ui.checkbox(&mut self.pcfg.auto_dim, "Dim when idle").changed() {
                    dirty = true;
                }
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [150.0, 18.0],
                        egui::Label::new(egui::RichText::new("After").size(11.0).color(MUTED)),
                    );
                    if ui
                        .add(egui::DragValue::new(&mut self.pcfg.dim_after_min).range(1..=120))
                        .changed()
                    {
                        dirty = true;
                    }
                    ui.label(mono("min ·".into()));
                    if ui
                        .add(egui::Slider::new(&mut self.pcfg.dim_level, 0.05..=1.0).show_value(false))
                        .changed()
                    {
                        dirty = true;
                    }
                    ui.label(mono(format!("{:.0}%", self.pcfg.dim_level * 100.0)));
                });
                ui.add_space(6.0);
                if ui
                    .checkbox(&mut self.pcfg.attract, "Attract screen when idle")
                    .changed()
                {
                    dirty = true;
                }
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [150.0, 18.0],
                        egui::Label::new(egui::RichText::new("Show after").size(11.0).color(MUTED)),
                    );
                    if ui
                        .add(egui::DragValue::new(&mut self.pcfg.attract_after_min).range(1..=120))
                        .changed()
                    {
                        dirty = true;
                    }
                    ui.label(mono("min idle".into()));
                });
                if ui.checkbox(&mut self.pcfg.night, "Panel off at night").changed() {
                    dirty = true;
                }
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [150.0, 18.0],
                        egui::Label::new(egui::RichText::new("Off from / to").size(11.0).color(MUTED)),
                    );
                    if ui
                        .add(egui::TextEdit::singleline(&mut self.pcfg.night_start).desired_width(64.0))
                        .changed()
                    {
                        dirty = true;
                    }
                    if ui
                        .add(egui::TextEdit::singleline(&mut self.pcfg.night_end).desired_width(64.0))
                        .changed()
                    {
                        dirty = true;
                    }
                    ui.label(mono("HH:MM".into()));
                });

                ui.add_space(18.0);
                hairline(ui);
                ui.add_space(18.0);

                section_label(ui, "Test patterns");
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    for (label, name) in [
                        ("Colour bars", "bars"),
                        ("Ramp", "ramp"),
                        ("Gamma steps", "steps"),
                        ("Grid", "grid"),
                        ("White", "white"),
                        ("Grey", "grey"),
                        ("Red", "red"),
                        ("Green", "green"),
                        ("Blue", "blue"),
                        ("Black", "black"),
                    ] {
                        if ghost_button(ui, label).clicked() {
                            self.push_cmd(serde_json::json!({"mode":"test","test":name}));
                        }
                    }
                });
                ui.add_space(10.0);
                if primary_button(ui, "Back to theme").clicked() {
                    self.push_cmd(serde_json::json!({"mode":"dashboard","theme": self.lcd_theme}));
                }
            });

            ui.add_space(28.0);

            ui.vertical(|ui| {
                ui.set_width(300.0);
                section_label(ui, "Recent link events");
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .id_salt("pev")
                    .max_height(520.0)
                    .show(ui, |ui| {
                        if self.pevents.is_empty() {
                            ui.label(egui::RichText::new("No events yet").size(11.0).color(MUTED));
                        }
                        for (t, kind, msg) in &self.pevents {
                            let col = if kind == "error" {
                                DANGER
                            } else if kind == "connect" {
                                ACCENT
                            } else {
                                SUB
                            };
                            ui.horizontal(|ui| {
                                ui.label(mono(t.clone()));
                                ui.label(egui::RichText::new(msg).size(11.0).color(col));
                            });
                        }
                    });
            });
        });
        if dirty {
            save_panel_cfg(&self.pcfg);
            self.panel_saved = Some(Instant::now());
        }
    }

    fn lcd_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.lcd_theme_loaded != self.lcd_theme {
            let p = app_dir().join("themes").join(format!("{}.json", self.lcd_theme));
            if let Ok(txt) = std::fs::read_to_string(p) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                    self.lcd_widgets = v
                        .get("widgets")
                        .and_then(|x| serde_json::from_value::<Vec<W>>(x.clone()).ok())
                        .unwrap_or_default();
                    self.lcd_bg = v.get("bg").and_then(|x| x.as_str()).map(|s| s.to_string());
                }
            }
            self.lcd_theme_loaded = self.lcd_theme.clone();
        }
        self.update_texture(ctx);
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(480.0, 480.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 0.0, egui::Color32::from_rgb(8, 10, 12));
            panel_frame(&painter, rect);
            let crop = self.current_crop();
            match self.lcd_mode {
                0 => {
                    painter.rect_filled(rect, 0.0, c32(&self.lcd_bg, egui::Color32::from_rgb(10, 14, 20)));
                    let preview = app_dir()
                        .join("themes")
                        .join("previews")
                        .join(format!("{}.png", self.lcd_theme));
                    if preview.exists() {
                        let key = format!("theme-preview:{}", self.lcd_theme);
                        if !self.designer.img_tex.contains_key(&key) {
                            if let Ok(img) = image::open(&preview) {
                                let rgb = img.to_rgb8();
                                let ci = egui::ColorImage::from_rgb(
                                    [rgb.width() as usize, rgb.height() as usize],
                                    rgb.as_raw(),
                                );
                                self.designer.img_tex.insert(
                                    key.clone(),
                                    ctx.load_texture(&key, ci, egui::TextureOptions::LINEAR),
                                );
                            }
                        }
                        if let Some(tex) = self.designer.img_tex.get(&key) {
                            painter.image(
                                tex.id(),
                                rect,
                                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                egui::Color32::WHITE,
                            );
                        }
                    } else {
                        paint_widgets(&painter, rect, &self.lcd_widgets, if self.designer.album { self.designer.np_accent } else { None }, &self.designer.stats, &self.designer.hist, &self.designer.np, &self.designer.wx, &self.designer.fpsv, &self.designer.specv, &self.designer.lyrv);
                    }
                }
                _ => {
                    let texture = if self.lcd_mode == 2 { self.live_tex.as_ref() } else { self.tex.as_ref() };
                    if let Some(tex) = texture {
                        let full = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                        let (uv, target) = if self.src_w > 0 && self.src_h > 0 {
                            match crop {
                                Some(c) => (
                                    egui::Rect::from_min_max(
                                        egui::pos2(c.x as f32 / self.src_w as f32, c.y as f32 / self.src_h as f32),
                                        egui::pos2((c.x + c.size) as f32 / self.src_w as f32, (c.y + c.size) as f32 / self.src_h as f32),
                                    ),
                                    rect,
                                ),
                                None => {
                                    let sc = (480.0 / self.src_w as f32).min(480.0 / self.src_h as f32);
                                    (full, egui::Rect::from_center_size(rect.center(), egui::vec2(self.src_w as f32 * sc, self.src_h as f32 * sc)))
                                }
                            }
                        } else {
                            (full, rect)
                        };
                        painter.image(tex.id(), target, uv, egui::Color32::WHITE);
                    } else {
                        painter.text(rect.center(), egui::Align2::CENTER_CENTER, "No media", egui::FontId::proportional(16.0), MUTED);
                    }
                }
            }

            panel_frame(&painter, rect);
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.set_width(380.0);
                ui.label(egui::RichText::new("Output").size(11.0).color(MUTED));
                ui.radio_value(&mut self.lcd_mode, 0, "Dashboard");
                ui.radio_value(&mut self.lcd_mode, 1, "Photo");
                ui.radio_value(&mut self.lcd_mode, 2, "Video");
                if self.lcd_mode == 0 {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("lcdtheme")
                            .selected_text(&self.lcd_theme)
                            .width(160.0)
                            .show_ui(ui, |ui| {
                                let mut list = self.designer.theme_files.clone();
                                if list.is_empty() {
                                    list = vec!["paper".into(), "midnight".into(), "neon".into(), "minimal".into()];
                                }
                                for t in &list {
                                    ui.selectable_value(&mut self.lcd_theme, t.clone(), t);
                                }
                            });
                    });
                }
                ui.add_space(12.0);
                if ui
                    .add(egui::Button::new(egui::RichText::new("Apply to LCD").size(13.0).color(egui::Color32::from_rgb(18, 20, 22))).fill(egui::Color32::from_rgb(232, 235, 238)).min_size(egui::vec2(0.0, 32.0)))
                    .clicked()
                {
                    let mut v = serde_json::json!({});
                    match self.lcd_mode {
                        0 => {
                            v["mode"] = serde_json::json!("dashboard");
                            v["theme"] = serde_json::json!(self.lcd_theme);
                        }
                        1 => {
                            v["mode"] = serde_json::json!("image");
                            if let Some(p) = &self.path {
                                v["path"] = serde_json::json!(p.to_string_lossy());
                            }
                            if let Some(c) = crop {
                                v["crop"] = serde_json::json!({"x": c.x, "y": c.y, "size": c.size});
                            }
                        }
                        _ => {
                            v["mode"] = serde_json::json!("video");
                            if let Some(p) = &self.path {
                                v["path"] = serde_json::json!(p.to_string_lossy());
                            }
                            if let Some(c) = crop {
                                v["crop"] = serde_json::json!({"x": c.x, "y": c.y, "size": c.size});
                            }
                            v["fps"] = serde_json::json!(self.fps);
                        }
                    }
                    let dir = app_dir();
                    let tmp = dir.join("command.tmp");
                    if std::fs::write(&tmp, v.to_string()).is_ok() {
                        let _ = std::fs::rename(tmp, dir.join("command.json"));
                        self.message = "LCD mode applied".into();
                    }
                }
                ui.add_space(6.0);
                ui.label(egui::RichText::new(&self.message).size(12.0).color(MUTED));
            });
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(p) = &self.player {
            let mut latest: Option<Vec<u8>> = None;
            while let Ok(d) = p.rx.try_recv() {
                latest = Some(d);
            }
            if let Some(d) = latest {
                let ph = p.h as usize;
                let ci = egui::ColorImage::from_rgb([PV_W as usize, ph], &d[..]);
                match &mut self.live_tex {
                    Some(t) => t.set(ci, egui::TextureOptions::LINEAR),
                    None => self.live_tex = Some(ctx.load_texture("live", ci, egui::TextureOptions::LINEAR)),
                }
            }
        }
        self.poll_load(ctx);
        self.poll_status();
        self.designer.tick(ctx);
        self.designer.apply_fonts(ctx);
        if self.last_panel.elapsed() > Duration::from_secs(2) {
            self.last_panel = Instant::now();
            if let Ok(t) = std::fs::read_to_string(app_dir().join("panel.json")) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) {
                    self.pinfo = v;
                }
            }
            let mut ev = Vec::new();
            if let Ok(t) = std::fs::read_to_string(app_dir().join("link-events.jsonl")) {
                for line in t.lines().rev().take(40) {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                        ev.push((
                            v.get("t").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                            v.get("kind").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                            v.get("msg").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        ));
                    }
                }
            }
            self.pevents = ev;
        }
        if self.last_save.elapsed() > Duration::from_secs(1) {
            self.last_save = Instant::now();
            self.save_state();
        }
        if !self.booted {
            self.booted = true;
            self.restore(ctx);
        }
        let busy = self.loading_preview || self.expect_mode.is_some() || self.player.is_some() || self.tab == 1;
        ctx.request_repaint_after(Duration::from_millis(if busy { 66 } else { 1000 }));

        egui::SidePanel::left("nav")
            .exact_width(248.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(PANEL)
                    .inner_margin(egui::Margin { left: 16.0, right: 16.0, top: 20.0, bottom: 16.0 }),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 3.0, ACCENT);
                    ui.add_space(2.0);
                    ui.label(egui::RichText::new("Lovi Control").size(15.0).color(TEXT));
                });
                ui.add_space(2.0);
                ui.label(egui::RichText::new("480 x 480 LCD").size(11.0).color(MUTED));
                ui.add_space(28.0);
                ui.label(egui::RichText::new("Workspace").size(11.0).color(MUTED));
                ui.add_space(6.0);
                for (idx, name) in [(0usize, "Media"), (1, "Designer"), (2, "LCD"), (3, "Panel")] {
                    let sel = self.tab == idx;
                    let (rect, resp) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 32.0),
                        egui::Sense::click(),
                    );
                    {
                        let p = ui.painter();
                        if sel {
                            p.rect_filled(rect, 8.0, RAISED);
                            p.rect_filled(
                                egui::Rect::from_min_size(
                                    rect.left_top() + egui::vec2(0.0, 8.0),
                                    egui::vec2(2.0, 16.0),
                                ),
                                1.0,
                                ACCENT,
                            );
                        } else if resp.hovered() {
                            p.rect_filled(rect, 8.0, egui::Color32::from_rgb(20, 24, 28));
                        }
                        p.text(
                            rect.left_center() + egui::vec2(14.0, 0.0),
                            egui::Align2::LEFT_CENTER,
                            name,
                            egui::FontId::new(13.0, egui::FontFamily::Proportional),
                            if sel { TEXT } else { SUB },
                        );
                    }
                    if resp.clicked() {
                        self.tab = idx;
                    }
                    ui.add_space(2.0);
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    let disconnected = self.status.starts_with("LCD: disconnected");
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(6.0, 6.0), egui::Sense::hover());
                        ui.painter()
                            .circle_filled(r.center(), 3.0, if disconnected { DANGER } else { ACCENT });
                        ui.label(
                            egui::RichText::new(&self.status)
                                .size(11.0)
                                .family(egui::FontFamily::Monospace)
                                .color(if disconnected { DANGER } else { SUB }),
                        );
                    });
                    ui.add_space(10.0);
                    let mut on = self.startup;
                    if ui
                        .checkbox(
                            &mut on,
                            egui::RichText::new("Start with Windows").size(12.0).color(SUB),
                        )
                        .changed()
                    {
                        match set_autostart(on) {
                            Ok(()) => {
                                self.startup = on;
                                self.status = if on {
                                    "Autostart: on".into()
                                } else {
                                    "Autostart: off".into()
                                };
                            }
                            Err(e) => {
                                self.startup = autostart_enabled();
                                self.message = format!("Autostart failed: {e}");
                                glog(&format!("autostart error: {e}"));
                            }
                        }
                    }
                    ui.add_space(12.0);
                    ui.separator();
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG).inner_margin(egui::Margin {
                left: 28.0,
                right: 28.0,
                top: 24.0,
                bottom: 24.0,
            }))
            .show(ctx, |ui| {
                let (title, subtitle) = match self.tab {
                    1 => ("Designer", "Widgets, properties and themes"),
                    2 => ("LCD", "What the panel shows"),
                    3 => ("Panel", "Link, display and burn-in"),
                    _ => ("Media", "Photo, video and crop"),
                };
                ui.label(egui::RichText::new(title).size(20.0).color(TEXT));
                ui.add_space(2.0);
                ui.label(egui::RichText::new(subtitle).size(12.0).color(MUTED));
                ui.add_space(18.0);
                ui.separator();
                ui.add_space(18.0);
                if self.tab == 3 {
                    egui::ScrollArea::vertical()
                        .id_salt("panelpage")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            self.panel_ui(ui);
                        });
                    return;
                }
                if self.tab == 2 {
                    self.lcd_ui(ui, ctx);
                    return;
                }
                if self.tab == 1 {
                    let crop = self.current_crop().or_else(|| {
                        self.src.as_ref().map(|_| Crop { x: 0, y: 0, size: 0 })
                    });
                    let src = self.src.clone();
                    egui::ScrollArea::vertical()
                        .id_salt("designerpage")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            self.designer.ui(ui, ctx, src.as_ref(), crop, self.path.as_deref(), self.is_video, self.fps, self.src_w, self.src_h, self.live_tex.as_ref());
                        });
                    return;
                }
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        self.preview(ui, ctx);
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new("480 x 480  ·  JPEG")
                                .size(11.0)
                                .family(egui::FontFamily::Monospace)
                                .color(MUTED),
                        );
                    });
                    ui.add_space(32.0);
                    ui.vertical(|ui| {
                        ui.set_width(340.0);

                        section_label(ui, "Source");
                        ui.add_space(10.0);
                        match &self.path {
                            Some(p) => {
                                ui.label(
                                    egui::RichText::new(
                                        p.file_name().unwrap_or_default().to_string_lossy(),
                                    )
                                    .size(13.0)
                                    .color(TEXT),
                                );
                                ui.add_space(2.0);
                                let kind = if self.is_video { "video" } else { "photo" };
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} x {}  ·  {}",
                                        self.src_w, self.src_h, kind
                                    ))
                                    .size(11.0)
                                    .family(egui::FontFamily::Monospace)
                                    .color(MUTED),
                                );
                            }
                            None => {
                                ui.label(
                                    egui::RichText::new("No photo or video selected")
                                        .size(13.0)
                                        .color(TEXT),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    egui::RichText::new("JPG, PNG, MP4 or MKV")
                                        .size(11.0)
                                        .color(MUTED),
                                );
                            }
                        }
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if primary_button(ui, "Choose photo").clicked() {
                                glog("photo button clicked");
                                self.player = None;
                                self.live_tex = None;
                                if let Some(p) = rfd::FileDialog::new()
                                    .add_filter("Images", &["jpg", "jpeg", "png", "webp", "bmp"])
                                    .pick_file()
                                {
                                    glog(&format!("photo picked {}", p.display()));
                                    self.start_load(p, false);
                                } else {
                                    glog("photo dialog cancelled");
                                }
                            }
                            ui.add_space(4.0);
                            if ghost_button(ui, "Choose video").clicked() {
                                glog("video button clicked");
                                self.player = None;
                                self.live_tex = None;
                                if let Some(p) = rfd::FileDialog::new()
                                    .add_filter("Videos", &["mp4", "mkv", "mov", "webm", "avi"])
                                    .pick_file()
                                {
                                    glog(&format!("video picked {}", p.display()));
                                    self.start_load(p, true);
                                } else {
                                    glog("video dialog cancelled");
                                }
                            }
                        });

                        if self.loading_preview {
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new());
                                ui.label(
                                    egui::RichText::new("Reading media").size(12.0).color(MUTED),
                                );
                            });
                        }

                        ui.add_space(22.0);
                        hairline(ui);
                        ui.add_space(18.0);

                        section_label(ui, "Crop");
                        ui.add_space(10.0);
                        ui.checkbox(
                            &mut self.crop_on,
                            egui::RichText::new("Square 480 x 480").size(13.0).color(TEXT),
                        );
                        if self.crop_on {
                            ui.add_space(8.0);
                            if let Some(c) = self.current_crop() {
                                egui::Grid::new("cropmeta")
                                    .num_columns(2)
                                    .spacing([16.0, 5.0])
                                    .show(ui, |ui| {
                                        let mono = |s: String| {
                                            egui::RichText::new(s)
                                                .size(11.0)
                                                .family(egui::FontFamily::Monospace)
                                                .color(SUB)
                                        };
                                        ui.label(
                                            egui::RichText::new("Size").size(11.0).color(MUTED),
                                        );
                                        ui.label(mono(format!("{} px", c.size)));
                                        ui.end_row();
                                        ui.label(
                                            egui::RichText::new("Offset").size(11.0).color(MUTED),
                                        );
                                        ui.label(mono(format!("{}, {}", c.x, c.y)));
                                        ui.end_row();
                                    });
                            }
                            ui.add_space(8.0);
                            if ghost_button(ui, "Reset crop").clicked() {
                                if let Some(img) = &self.src {
                                    let (w, h) = (img.width() as f32, img.height() as f32);
                                    self.crop_size = w.min(h);
                                    self.crop_pos =
                                        egui::pos2((w - self.crop_size) / 2.0, (h - self.crop_size) / 2.0);
                                }
                            }
                        } else {
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new("Whole frame, letterboxed")
                                    .size(11.0)
                                    .color(MUTED),
                            );
                        }

                        if self.is_video {
                            ui.add_space(16.0);
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("Frame rate").size(12.0).color(SUB));
                                ui.add(egui::Slider::new(&mut self.fps, 5..=30).show_value(true));
                            });
                            ui.add_space(2.0);
                            ui.label(
                                egui::RichText::new("20 fps is the safe default")
                                    .size(11.0)
                                    .color(MUTED),
                            );
                        }

                        ui.add_space(22.0);
                        hairline(ui);
                        ui.add_space(18.0);

                        section_label(ui, "Output");
                        ui.add_space(10.0);
                        let can_send =
                            self.src.is_some() && !self.loading_preview && self.expect_mode.is_none();
                        ui.add_enabled_ui(can_send, |ui| {
                            let label = if self.is_video { "Play on panel" } else { "Send to panel" };
                            if primary_button(ui, label).clicked() {
                                let mode = if self.is_video { "video" } else { "image" };
                                self.send(mode);
                            }
                        });

                        if let Some(t) = self.send_started {
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new());
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Working on the panel... {} s",
                                        t.elapsed().as_secs()
                                    ))
                                    .size(11.0)
                                    .color(WARN),
                                );
                            });
                        }

                        ui.add_space(16.0);
                        ui.label(egui::RichText::new("Theme").size(11.0).color(MUTED));
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("theme")
                                .selected_text(&self.theme)
                                .width(150.0)
                                .show_ui(ui, |ui| {
                                    for t in ["paper", "midnight", "neon", "minimal"] {
                                        ui.selectable_value(&mut self.theme, t.to_string(), t);
                                    }
                                });
                            ui.add_space(4.0);
                            if ghost_button(ui, "Send dashboard").clicked() {
                                self.send("dashboard");
                            }
                        });

                        ui.add_space(14.0);
                        ui.label(egui::RichText::new(&self.message).size(11.0).color(MUTED));
                    });
                });
            });
    }
}

/* ------------------------------ designer -------------------------------- */

#[derive(Serialize, Deserialize, Clone)]
struct W {
    #[serde(rename = "type")]
    kind: String,
    x: i32,
    y: i32,
    #[serde(default)]
    w: i32,
    #[serde(default)]
    h: i32,
    #[serde(default)]
    size: f32,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    metric: Option<String>,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    bg: Option<String>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    thickness: Option<i32>,
    #[serde(default)]
    max: Option<f64>,
    #[serde(default)]
    font: Option<String>,
    #[serde(default)]
    bold: Option<bool>,
    #[serde(default)]
    italic: Option<bool>,
    #[serde(default)]
    underline: Option<bool>,
    #[serde(default)]
    opacity: Option<f32>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    title_pos: Option<String>,
    #[serde(default)]
    show_value: Option<bool>,
    #[serde(default)]
    radius: Option<i32>,
    #[serde(default)]
    label_color: Option<String>,
    #[serde(default)]
    value_color: Option<String>,
    #[serde(default)]
    label_size: Option<f32>,
    #[serde(default)]
    value_size: Option<f32>,
    #[serde(default)]
    gradient: Option<bool>,
    #[serde(default)]
    gradient_color: Option<String>,
    #[serde(default)]
    show_art: Option<bool>,
    #[serde(default)]
    show_artist: Option<bool>,
    #[serde(default)]
    show_progress: Option<bool>,
    #[serde(default)]
    art_size: Option<i32>,
    #[serde(default)]
    days: Option<i32>,
    #[serde(default)]
    show_graph: Option<bool>,
    #[serde(default)]
    bars: Option<i32>,
    #[serde(default)]
    style: Option<String>,
    #[serde(default)]
    lines: Option<i32>,
    #[serde(default)]
    hl_bg: Option<String>,
    #[serde(default)]
    hl_pad: Option<i32>,
    #[serde(default)]
    show_label: Option<bool>,
}

fn lerp32(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    egui::Color32::from_rgba_unmultiplied(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()), f(a.a(), b.a()))
}

fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(11.0).color(MUTED));
}

fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            egui::RichText::new(text)
                .size(13.0)
                .color(egui::Color32::from_rgb(18, 20, 22)),
        )
        .fill(egui::Color32::from_rgb(232, 235, 238))
        .min_size(egui::vec2(0.0, 32.0)),
    )
}

fn ghost_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(text).size(13.0).color(SUB))
            .fill(egui::Color32::TRANSPARENT)
            .stroke(egui::Stroke::new(1.0, LINE))
            .min_size(egui::vec2(0.0, 32.0)),
    )
}

fn hairline(ui: &mut egui::Ui) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 1.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, LINE);
}

/// Hairline frame plus registration ticks: the signature around every panel canvas.
fn panel_frame(painter: &egui::Painter, rect: egui::Rect) {
    painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, LINE));
    let c = egui::Color32::from_rgb(74, 84, 92);
    let s = egui::Stroke::new(1.0, c);
    let t = 10.0;
    for (p, dx, dy) in [
        (rect.left_top(), 1.0, 1.0),
        (rect.right_top(), -1.0, 1.0),
        (rect.left_bottom(), 1.0, -1.0),
        (rect.right_bottom(), -1.0, -1.0),
    ] {
        let a = p + egui::vec2(6.0 * dx, 6.0 * dy);
        painter.line_segment([a, a + egui::vec2(t * dx, 0.0)], s);
        painter.line_segment([a, a + egui::vec2(0.0, t * dy)], s);
    }
}

fn c32(s: &Option<String>, d: egui::Color32) -> egui::Color32 {
    let Some(s) = s else { return d };
    let h = s.trim_start_matches('#');
    if h.len() != 6 && h.len() != 8 {
        return d;
    }
    let rgb = u32::from_str_radix(&h[..6], 16).unwrap_or(0);
    let a = if h.len() == 8 { u32::from_str_radix(&h[6..8], 16).unwrap_or(255) } else { 255 };
    egui::Color32::from_rgba_unmultiplied(
        ((rgb >> 16) & 255) as u8,
        ((rgb >> 8) & 255) as u8,
        (rgb & 255) as u8,
        a as u8,
    )
}

fn hex_to_c32(s: &str) -> Option<egui::Color32> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let rgb = u32::from_str_radix(h, 16).ok()?;
    Some(egui::Color32::from_rgb(
        ((rgb >> 16) & 255) as u8,
        ((rgb >> 8) & 255) as u8,
        (rgb & 255) as u8,
    ))
}

fn c32_to_hex(c: egui::Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

fn val_of(stats: &serde_json::Value, m: &str) -> (String, f32) {
    let g = |k: &str| stats.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    match m {
        "cpu" => (format!("{:.0} %", g("cpu")), g("cpu")),
        "cpu_load" => (format!("{:.0}%", g("cpu")), g("cpu")),
        "cpu_temp" => (format!("{:.0} C", g("cpu_temp")), g("cpu_temp")),
        "cpu_temp_deg" => (format!("{:.0}\u{00b0}", g("cpu_temp")), g("cpu_temp")),
        "gpu" => (format!("{:.0} %", g("gpu")), g("gpu")),
        "gpu_load" => (format!("{:.0}%", g("gpu")), g("gpu")),
        "gpu_temp" => (format!("{:.0} C", g("gpu_temp")), g("gpu_temp")),
        "gpu_temp_deg" => (format!("{:.0}\u{00b0}", g("gpu_temp")), g("gpu_temp")),
        "ram" => (format!("{:.1}/{:.1} GB", g("ram_used"), g("ram_total")), g("ram_pct")),
        "ram_pct" => (format!("{:.0} %", g("ram_pct")), g("ram_pct")),
        "ram_load" => (format!("{:.0}%", g("ram_pct")), g("ram_pct")),
        "vram_load" => (format!("{:.0}%", if g("vram_total") > 0.0 { g("vram_used") / g("vram_total") * 100.0 } else { 0.0 }), if g("vram_total") > 0.0 { g("vram_used") / g("vram_total") * 100.0 } else { 0.0 }),
        "gpu_vram" => (format!("{:.1}/{:.0} GB", g("vram_used"), g("vram_total")), if g("vram_total") > 0.0 { g("vram_used") / g("vram_total") * 100.0 } else { 0.0 }),
        "gpu_power" => (format!("{:.0} W", g("gpu_power")), g("gpu_power")),
        "net_down" => (format!("{:.1} MB/s", g("net_down")), g("net_down") * 10.0),
        "disk" => (format!("{:.0} GB", g("disk_free")), g("disk_pct")),
        "disk_pct" => (format!("{:.0} %", g("disk_pct")), g("disk_pct")),
        "uptime" => {
            let u = g("uptime") as u64;
            (format!("{}h {}m", u / 3600, (u % 3600) / 60), 0.0)
        }
        _ => ("?".into(), 0.0),
    }
}

fn color_row(ui: &mut egui::Ui, label: &str, s: &mut Option<String>, accent: Option<egui::Color32>) {
    ui.label(label);
    ui.horizontal(|ui| {
        let mut c = c32(s, egui::Color32::WHITE);
        if ui.color_edit_button_srgba(&mut c).changed() {
            let hex = if c.a() == 255 {
                format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
            } else {
                format!("#{:02X}{:02X}{:02X}{:02X}", c.r(), c.g(), c.b(), c.a())
            };
            *s = Some(hex);
        }
        let mut txt = s.clone().unwrap_or_default();
        if ui
            .add(egui::TextEdit::singleline(&mut txt).desired_width(76.0))
            .changed()
        {
            *s = Some(txt);
        }
        let is_album = s.as_deref() == Some("album");
        let chip = accent.unwrap_or(ACCENT);
        let btn = egui::Button::new(
            egui::RichText::new("album")
                .size(9.0)
                .color(if is_album { egui::Color32::BLACK } else { chip }),
        )
        .fill(if is_album { chip } else { egui::Color32::TRANSPARENT })
        .stroke(egui::Stroke::new(1.0, chip))
        .small();
        if ui
            .add(btn)
            .on_hover_text("Use the current cover art hue for this colour")
            .clicked()
        {
            *s = if is_album { None } else { Some("album".into()) };
        }
    });
    ui.end_row();
}

fn fam_id(f: &Option<String>) -> egui::FontFamily {
    match f.as_deref() {
        Some("consolas") => egui::FontFamily::Monospace,
        _ => egui::FontFamily::Proportional,
    }
}

fn c32a(s: &Option<String>, d: egui::Color32, a: f32) -> egui::Color32 {
    let c = c32(s, d);
    egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (c.a() as f32 * a.clamp(0.0, 1.0)) as u8)
}

struct Designer {
    widgets: Vec<W>,
    sel: Option<usize>,
    drag: Option<(usize, bool)>,
    stats: serde_json::Value,
    hist: HashMap<String, VecDeque<f32>>,
    last_hist: Instant,
    last_stats: Instant,
    bg: Option<RgbImage>,
    bg_key: String,
    tex: Option<egui::TextureHandle>,
    img_tex: HashMap<String, egui::TextureHandle>,
    status: String,
    list_drag: Option<usize>,
    list_flash: Option<(usize, Instant)>,
    scrim: f32,
    anim: HashMap<String, f32>,
    theme_name: String,
    theme_files: Vec<String>,
    theme_cache: HashMap<String, (Option<String>, f32, Vec<W>, bool, Option<String>)>,
    font_list: Vec<(String, String)>,
    fam_map: HashMap<String, egui::FontFamily>,
    fonts_dirty: bool,
    applied_fonts: Vec<String>,
    loaded_fonts: Vec<(String, egui::FontData)>,
    np: serde_json::Value,
    np_art: Option<egui::TextureHandle>,
    np_art_key: String,
    np_accent: Option<egui::Color32>,
    last_np: Instant,
    wx: serde_json::Value,
    wx_city: String,
    wx_unit: String,
    view: usize,
    renderer: Option<String>,
    album: bool,
    fpsv: serde_json::Value,
    specv: serde_json::Value,
    lyrv: serde_json::Value,
    elements: HashMap<String, digoo_style::Elem>,
    base_cfg: serde_json::Value,
    preview_dirty: bool,
    preview_at: Instant,
    bounds: Vec<(String, digoo_style::ElementBounds)>,
    sel_el: Option<String>,
    drag_el: Option<(String, egui::Pos2, f32, f32)>,
    drag_write: Instant,
}

fn be16(d: &[u8], o: usize) -> u16 {
    ((d[o] as u16) << 8) | d[o + 1] as u16
}
fn be32(d: &[u8], o: usize) -> u32 {
    ((d[o] as u32) << 24) | ((d[o + 1] as u32) << 16) | ((d[o + 2] as u32) << 8) | d[o + 3] as u32
}

fn ttf_family(path: &std::path::Path) -> Option<String> {
    let d = std::fs::read(path).ok()?;
    if d.len() < 12 {
        return None;
    }
    let num = be16(&d, 4) as usize;
    for i in 0..num {
        let off = 12 + i * 16;
        if off + 16 > d.len() {
            break;
        }
        if &d[off..off + 4] == b"name" {
            let tbl = be32(&d, off + 8) as usize;
            let len = be32(&d, off + 12) as usize;
            if tbl + len > d.len() || len < 6 {
                return None;
            }
            let count = be16(&d, tbl + 2) as usize;
            let str_off = be16(&d, tbl + 4) as usize;
            for r in 0..count {
                let ro = tbl + 6 + r * 12;
                if ro + 12 > tbl + len {
                    break;
                }
                let platform = be16(&d, ro);
                let name_id = be16(&d, ro + 6);
                let slen = be16(&d, ro + 8) as usize;
                let soff = be16(&d, ro + 10) as usize;
                if name_id == 1 && (platform == 3 || platform == 0) {
                    let start = tbl + str_off + soff;
                    if start + slen <= d.len() {
                        let mut s = String::new();
                        let mut k = 0;
                        while k + 1 < slen {
                            let ch = be16(&d, start + k);
                            if let Some(c) = char::from_u32(ch as u32) {
                                s.push(c);
                            }
                            k += 2;
                        }
                        let s = s.trim().to_string();
                        if !s.is_empty() {
                            return Some(s);
                        }
                    }
                }
            }
            return None;
        }
    }
    None
}

fn scan_fonts() -> Vec<(String, String)> {
    let mut raw: Vec<(String, String, String)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(r"C:\Windows\Fonts") {
        for e in rd.flatten() {
            let p = e.path();
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
            if ext == "ttf" {
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                let fam = ttf_family(&p).unwrap_or_else(|| stem.clone());
                raw.push((stem, fam, p.to_string_lossy().to_string()));
            }
        }
    }
    raw.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out: Vec<(String, String)> = Vec::new();
    for (_stem, fam, path) in raw {
        let keyl = fam.to_lowercase();
        if seen.insert(keyl) {
            out.push((fam, path));
        }
    }
    out.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    out
}

impl Designer {
    fn apply_fonts(&mut self, ctx: &egui::Context) {
        // families registered last frame are now active
        for k in std::mem::take(&mut self.applied_fonts) {
            self.fam_map.insert(k.clone(), egui::FontFamily::Name(k.into()));
        }
        if !self.fonts_dirty {
            return;
        }
        self.fonts_dirty = false;
        let mut defs = base_fonts();
        for (n, d) in &self.loaded_fonts {
            defs.font_data.insert(n.clone(), d.clone());
            defs.families.insert(egui::FontFamily::Name(n.clone().into()), vec![n.clone()]);
        }
        ctx.set_fonts(defs);
        self.applied_fonts = self.loaded_fonts.iter().map(|(k, _)| k.clone()).collect();
        ctx.request_repaint();
    }

    fn family_for(&mut self, ctx: &egui::Context, w: &W) -> egui::FontFamily {
        let path = match &w.font {
            Some(p) if p.contains('\\') => p.clone(),
            _ => return fam_id(&w.font),
        };
        let bold = w.bold.unwrap_or(false);
        let italic = w.italic.unwrap_or(false);
        let key = format!("{path}|{bold}|{italic}");
        if let Some(f) = self.fam_map.get(&key) {
            return f.clone();
        }
        if self.loaded_fonts.iter().any(|(k, _)| k == &key) {
            return egui::FontFamily::Proportional;
        }
        let base = std::path::Path::new(&path);
        let stem = base.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let dir = base.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows\Fonts"));
        let mut chosen = base.to_path_buf();
        let variants: Vec<String> = if bold && italic {
            vec![format!("{stem}bi"), format!("{stem}z"), format!("{stem}bd"), format!("{stem}b")]
        } else if bold {
            vec![format!("{stem}bd"), format!("{stem}b")]
        } else if italic {
            vec![format!("{stem}i"), format!("{stem}z")]
        } else {
            Vec::new()
        };
        for v in variants {
            let p = dir.join(format!("{v}.ttf"));
            if p.exists() {
                chosen = p;
                break;
            }
        }
        let bytes = std::fs::read(&chosen).or_else(|_| std::fs::read(base)).unwrap_or_default();
        if bytes.is_empty() || ab_glyph::FontArc::try_from_vec(bytes.clone()).is_err() {
            return egui::FontFamily::Proportional;
        }
        self.loaded_fonts.push((key.clone(), egui::FontData::from_owned(bytes)));
        self.fonts_dirty = true;
        egui::FontFamily::Proportional
    }
    fn new() -> Self {
        let mut s = Self {
            widgets: Vec::new(),
            sel: None,
            drag: None,
            stats: serde_json::Value::Null,
            hist: HashMap::new(),
            last_hist: Instant::now() - Duration::from_secs(5),
            last_stats: Instant::now() - Duration::from_secs(5),
            bg: None,
            bg_key: String::new(),
            tex: None,
            img_tex: HashMap::new(),
            status: String::new(),
            list_drag: None,
            list_flash: None,
            scrim: 0.45,
            anim: HashMap::new(),
            theme_name: "custom".into(),
            theme_files: Vec::new(),
            theme_cache: HashMap::new(),
            font_list: scan_fonts(),
            fam_map: HashMap::new(),
            fonts_dirty: false,
            applied_fonts: Vec::new(),
            loaded_fonts: Vec::new(),
            np: serde_json::Value::Null,
            np_art: None,
            np_art_key: String::new(),
            np_accent: None,
            last_np: Instant::now() - Duration::from_secs(5),
            wx: serde_json::Value::Null,
            wx_city: String::new(),
            wx_unit: "C".into(),
            view: 0,
            renderer: None,
            album: false,
            fpsv: serde_json::Value::Null,
            specv: serde_json::Value::Null,
            lyrv: serde_json::Value::Null,
            elements: HashMap::new(),
            base_cfg: serde_json::Value::Null,
            preview_dirty: false,
            preview_at: Instant::now(),
            bounds: Vec::new(),
            sel_el: None,
            drag_el: None,
            drag_write: Instant::now(),
        };
        if let Ok(txt) = std::fs::read_to_string(app_dir().join("themes").join("custom.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                if let Some(arr) = v.get("widgets") {
                    if let Ok(ws) = serde_json::from_value::<Vec<W>>(arr.clone()) {
                        s.widgets = ws;
                    }
                }
                if let Some(sc) = v.get("scrim").and_then(|x| x.as_f64()) {
                    s.scrim = sc as f32;
                }
                if v.get("palette").and_then(|x| x.as_str()) == Some("album") {
                    s.album = true;
                }
                s.renderer = v.get("renderer").and_then(|x| x.as_str()).map(|x| x.to_string());
                s.elements = v
                    .get("elements")
                    .and_then(|e| serde_json::from_value(e.clone()).ok())
                    .unwrap_or_default();
                s.base_cfg = v.clone();
            }
        }
        s.preview_dirty = s.renderer.is_some();
        if let Ok(txt) = std::fs::read_to_string(app_dir().join("weather-config.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                s.wx_city = v.get("city").and_then(|x| x.as_str()).unwrap_or("").to_string();
                s.wx_unit = v.get("unit").and_then(|x| x.as_str()).unwrap_or("C").to_string();
            }
        }
        s.refresh_themes();
        s
    }

    fn refresh_themes(&mut self) {
        self.theme_files.clear();
        self.theme_cache.clear();
        if let Ok(rd) = std::fs::read_dir(app_dir().join("themes")) {
            let mut names: Vec<String> = Vec::new();
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("json") {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        names.push(stem.to_string());
                    }
                }
            }
            names.retain(|n| !matches!(n.as_str(), "paper" | "midnight" | "neon" | "minimal"));
            names.sort();
            for n in names {
                let p = app_dir().join("themes").join(format!("{n}.json"));
                if let Ok(txt) = std::fs::read_to_string(&p) {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                        let bg = v.get("bg").and_then(|x| x.as_str()).map(|s| s.to_string());
                        let scrim = v.get("scrim").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                        let pal = v.get("palette").and_then(|x| x.as_str()) == Some("album");
                        let ws: Vec<W> = v
                            .get("widgets")
                            .and_then(|x| serde_json::from_value(x.clone()).ok())
                            .unwrap_or_default();
                        let rend = v.get("renderer").and_then(|x| x.as_str()).map(|x| x.to_string());
                        self.theme_cache.insert(n.clone(), (bg, scrim, ws, pal, rend));
                    }
                }
                self.theme_files.push(n);
            }
        }
    }

    fn load_theme(&mut self, name: &str) {
        if let Some((bg, scrim, ws, pal, rend)) = self.theme_cache.get(name) {
            self.widgets = ws.clone();
            self.scrim = *scrim;
            self.album = *pal;
            self.renderer = rend.clone();
            self.theme_name = name.to_string();
            let _ = bg;
        }
        self.elements.clear();
        self.bounds.clear();
        self.sel_el = None;
        self.drag_el = None;
        self.base_cfg = serde_json::Value::Null;
        if let Ok(txt) = std::fs::read_to_string(app_dir().join("themes").join(format!("{name}.json"))) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                if let Some(e) = v.get("elements") {
                    self.elements = serde_json::from_value(e.clone()).unwrap_or_default();
                }
                self.base_cfg = v;
            }
        }
        self.preview_dirty = true;
    }

    fn tick(&mut self, ctx: &egui::Context) {
        if self.last_np.elapsed() > Duration::from_millis(700) {
            self.last_np = Instant::now();
            if let Ok(txt) = std::fs::read_to_string(app_dir().join("nowplaying.json")) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                    self.np = v;
                }
            }
            if let Ok(txt) = std::fs::read_to_string(app_dir().join("weather.json")) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                    self.wx = v;
                }
            }
            if let Ok(txt) = std::fs::read_to_string(app_dir().join("fps.json")) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                    self.fpsv = v;
                }
            }
            if let Ok(txt) = std::fs::read_to_string(app_dir().join("spectrum.json")) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                    self.specv = v;
                }
            }
            if let Ok(txt) = std::fs::read_to_string(app_dir().join("lyrics.json")) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                    self.lyrv = v;
                }
            }
            let key = std::fs::metadata(app_dir().join("np-art.png"))
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis().to_string())
                .unwrap_or_default();
            if key != self.np_art_key {
                self.np_art_key = key;
                self.np_art = None;
                if let Ok(img) = image::open(app_dir().join("np-art.png")) {
                    let rgb = img.to_rgb8();
                    self.np_accent = Some(album_accent_rgb(&rgb));
                    let ci = egui::ColorImage::from_rgb(
                        [rgb.width() as usize, rgb.height() as usize],
                        rgb.as_raw(),
                    );
                    self.np_art = Some(ctx.load_texture("np-art", ci, egui::TextureOptions::LINEAR));
                }
            }
        }
        if self.last_stats.elapsed() > Duration::from_millis(700) {
            self.last_stats = Instant::now();
            if let Ok(txt) = std::fs::read_to_string(app_dir().join("stats.json")) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                    self.stats = v;
                }
            }
        }
        if self.last_hist.elapsed() > Duration::from_secs(1) {
            self.last_hist = Instant::now();
            for m in ["cpu", "cpu_temp", "gpu", "gpu_temp", "ram_pct", "disk_pct"] {
                let (_, v) = val_of(&self.stats, m);
                let e = self.hist.entry(m.to_string()).or_default();
                e.push_back(v);
                if e.len() > 90 {
                    e.pop_front();
                }
            }
        }
    }

    fn write_style(&mut self) {
        let name = self.theme_name.clone();
        let path = app_dir().join("themes").join(format!("{name}.json"));
        let mut v = if self.base_cfg.is_object() {
            self.base_cfg.clone()
        } else {
            std::fs::read_to_string(&path)
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .unwrap_or_else(|| serde_json::json!({}))
        };
        if !v.is_object() {
            v = serde_json::json!({});
        }
        if self.elements.is_empty() {
            if let Some(o) = v.as_object_mut() {
                o.remove("elements");
            }
        } else {
            v["elements"] = serde_json::to_value(&self.elements).unwrap_or(serde_json::Value::Null);
        }
        self.base_cfg = v.clone();
        match std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default()) {
            Ok(_) => self.status = format!("Saved themes/{name}.json"),
            Err(e) => self.status = format!("Save failed: {e}"),
        }
        self.preview_dirty = true;
    }

    fn render_live(&mut self) {
        let dir = app_dir();
        let exe = dir.join("lovi-rust.exe");
        if !exe.exists() {
            return;
        }
        let src = dir.join("themes").join(format!("{}.json", self.theme_name));
        let outdir = dir.join("themes").join("live");
        let _ = std::fs::create_dir_all(&outdir);
        let out = outdir.join(format!("{}.png", self.theme_name));
        let bpath = outdir.join(format!("{}.bounds.json", self.theme_name));
        let mut cmd = std::process::Command::new(&exe);
        cmd.arg("--render-theme").arg(&src).arg(&out).arg(&bpath);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.output();
        if let Ok(txt) = std::fs::read_to_string(&bpath) {
            if let Ok(m) = serde_json::from_str::<std::collections::HashMap<String, digoo_style::ElementBounds>>(&txt) {
                let mut v: Vec<(String, digoo_style::ElementBounds)> = m.into_iter().collect();
                v.sort_by_key(|(_, b)| b.order);
                self.bounds = v;
            }
        }
        let prefix = format!("live-preview:{}:", self.theme_name);
        self.img_tex.retain(|k, _| !k.starts_with(&prefix));
    }

    fn base_color(&self, key: &str, def: egui::Color32) -> egui::Color32 {
        self.base_cfg
            .get(key)
            .and_then(|x| x.as_str())
            .and_then(hex_to_c32)
            .unwrap_or(def)
    }

    fn style_color_control(
        ui: &mut egui::Ui,
        id: &str,
        col: &mut Option<String>,
        def: egui::Color32,
    ) -> bool {
        let mut changed = false;
        ui.push_id(id, |ui| {
            let mut has = col.is_some();
            if ui
                .add(egui::Checkbox::without_text(&mut has))
                .on_hover_text("Custom colour")
                .changed()
            {
                *col = if has { Some(c32_to_hex(def)) } else { None };
                changed = true;
            }
            if let Some(s) = col {
                let mut rgb = hex_to_c32(s).unwrap_or(def);
                let mut arr = [rgb.r(), rgb.g(), rgb.b()];
                if ui.color_edit_button_srgb(&mut arr).changed() {
                    rgb = egui::Color32::from_rgb(arr[0], arr[1], arr[2]);
                    *s = c32_to_hex(rgb);
                    changed = true;
                }
            }
        });
        changed
    }

    fn elements_panel(
        &mut self,
        ui: &mut egui::Ui,
        renderer: &str,
        path: Option<&Path>,
        crop: Option<Crop>,
        is_video: bool,
        fps: u32,
    ) {
        ui.set_width(392.0);
        if self.preview_dirty && self.preview_at.elapsed() > Duration::from_millis(220) {
            self.preview_at = Instant::now();
            self.preview_dirty = false;
            self.render_live();
        }
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Elements").size(14.0).color(TEXT));
            ui.label(
                egui::RichText::new(format!("{} parts", digoo_style::defs(renderer).len()))
                    .size(11.0)
                    .color(MUTED),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, "Apply to LCD").clicked() {
                    self.apply(path, crop, is_video, fps);
                }
                if ghost_button(ui, "Reset all").clicked() {
                    self.elements.clear();
                    self.write_style();
                }
            });
        });
        ui.label(
            egui::RichText::new("Click a part in the canvas to select it, then drag to move. Fields below also work.")
                .size(10.5)
                .color(MUTED),
        );
        ui.add_space(6.0);
        if !self.status.is_empty() {
            ui.label(egui::RichText::new(&self.status).size(10.5).color(MUTED));
        }
        ui.separator();

        egui::CollapsingHeader::new(
            egui::RichText::new("Theme colours & labels").size(12.5).color(TEXT),
        )
        .default_open(false)
        .show(ui, |ui| {
            let mut base_changed = false;
            for (key, label) in [
                ("title", "Title"),
                ("cpu_label", "CPU label"),
                ("gpu_label", "GPU label"),
                ("unit", "Unit"),
            ] {
                let mut s = self
                    .base_cfg
                    .get(key)
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(label).size(11.0).color(MUTED));
                    if ui
                        .add(egui::TextEdit::singleline(&mut s).desired_width(150.0))
                        .changed()
                    {
                        self.base_cfg[key] = serde_json::json!(s);
                        base_changed = true;
                    }
                });
            }
            for (key, label, def) in [
                ("bg", "Background", egui::Color32::from_rgb(5, 7, 13)),
                ("accent", "Accent / CPU", egui::Color32::from_rgb(0, 229, 255)),
                ("accent2", "Accent 2 / GPU", egui::Color32::from_rgb(255, 46, 136)),
                ("muted_color", "Muted", egui::Color32::from_rgb(138, 147, 166)),
                ("text_color", "Text", egui::Color32::WHITE),
            ] {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(label).size(11.0).color(MUTED));
                    let mut c = self.base_color(key, def);
                    let mut arr = [c.r(), c.g(), c.b()];
                    if ui.color_edit_button_srgb(&mut arr).changed() {
                        c = egui::Color32::from_rgb(arr[0], arr[1], arr[2]);
                        self.base_cfg[key] = serde_json::json!(c32_to_hex(c));
                        base_changed = true;
                    }
                });
            }
            let mut g = self
                .base_cfg
                .get("glow")
                .and_then(|x| x.as_f64())
                .unwrap_or(1.0) as f32;
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Glow").size(11.0).color(MUTED));
                if ui
                    .add(egui::Slider::new(&mut g, 0.0..=2.0).show_value(true))
                    .changed()
                {
                    self.base_cfg["glow"] = serde_json::json!(g);
                    base_changed = true;
                }
            });
            if base_changed {
                self.write_style();
            }
        });

        ui.add_space(4.0);
        let defs = digoo_style::defs(renderer);
        let accent = self.base_color("accent", egui::Color32::from_rgb(0, 229, 255));
        let mut map = self.elements.clone();
        let mut changed = false;
        let mut last_group = "";
        egui::ScrollArea::vertical()
            .id_salt("elements-scroll")
            .auto_shrink([false, false])
            .max_height(430.0)
            .show(ui, |ui| {
                ui.spacing_mut().slider_width = 64.0;
                for d in defs {
                    if d.group != last_group {
                        last_group = d.group;
                        ui.add_space(7.0);
                        ui.label(
                            egui::RichText::new(d.group.to_uppercase())
                                .size(10.0)
                                .color(SUB),
                        );
                    }
                    let mut e = map.get(d.id).cloned().unwrap_or_default();
                    let mut row_changed = false;
                    ui.horizontal(|ui| {
                        if d.kinds & digoo_style::HIDE != 0 {
                            let mut vis = !e.hidden.unwrap_or(false);
                            if ui
                                .add(egui::Checkbox::without_text(&mut vis))
                                .on_hover_text("Visible")
                                .changed()
                            {
                                e.hidden = if vis { None } else { Some(true) };
                                row_changed = true;
                            }
                        }
                        let selected = self.sel_el.as_deref() == Some(d.id);
                        let lbl = ui.add(egui::SelectableLabel::new(
                            selected,
                            egui::RichText::new(d.label)
                                .size(11.5)
                                .color(if e.hidden.unwrap_or(false) { SUB } else { TEXT }),
                        ));
                        if lbl.clicked() {
                            self.sel_el = Some(d.id.to_string());
                        }
                        let mut want_reset = false;
                        lbl.context_menu(|ui| {
                            if ui.button("Reset this element").clicked() {
                                ui.close_menu();
                                want_reset = true;
                            }
                        });
                        if want_reset {
                            map.remove(d.id);
                            changed = true;
                        }
                        if d.kinds & digoo_style::COLOR != 0
                            && Self::style_color_control(ui, d.id, &mut e.color, accent)
                        {
                            row_changed = true;
                        }
                    });
                    let mut tweak = false;
                    ui.horizontal(|ui| {
                        if d.kinds & digoo_style::GLOW != 0 {
                            let mut g = e.glow.unwrap_or(1.0);
                            ui.label(egui::RichText::new("glow").size(10.0).color(SUB));
                            if ui
                                .add(egui::Slider::new(&mut g, 0.0..=2.0).show_value(false))
                                .changed()
                            {
                                e.glow = if (g - 1.0).abs() < 0.001 { None } else { Some(g) };
                                tweak = true;
                            }
                        }
                        if d.kinds & digoo_style::SIZE != 0 {
                            let mut z = e.size.unwrap_or(1.0);
                            ui.label(egui::RichText::new("size").size(10.0).color(SUB));
                            if ui
                                .add(egui::Slider::new(&mut z, 0.5..=1.8).show_value(false))
                                .changed()
                            {
                                e.size = if (z - 1.0).abs() < 0.001 { None } else { Some(z) };
                                tweak = true;
                            }
                        }
                        if d.kinds & digoo_style::ALPHA != 0 {
                            let mut a = e.alpha.unwrap_or(255);
                            ui.label(egui::RichText::new("alpha").size(10.0).color(SUB));
                            if ui
                                .add(egui::Slider::new(&mut a, 0..=255).show_value(false))
                                .changed()
                            {
                                e.alpha = if a == 255 { None } else { Some(a) };
                                tweak = true;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        let mut dx = e.dx.unwrap_or(0.0);
                        let mut dy = e.dy.unwrap_or(0.0);
                        let moving = dx.abs() > 0.01 || dy.abs() > 0.01;
                        ui.label(
                            egui::RichText::new("move")
                                .size(10.0)
                                .color(if moving { ACCENT } else { SUB }),
                        );
                        if ui
                            .add(
                                egui::DragValue::new(&mut dx)
                                    .speed(0.5)
                                    .range(-240.0..=240.0)
                                    .prefix("x "),
                            )
                            .changed()
                        {
                            e.dx = if dx.abs() < 0.01 { None } else { Some(dx) };
                            tweak = true;
                        }
                        if ui
                            .add(
                                egui::DragValue::new(&mut dy)
                                    .speed(0.5)
                                    .range(-240.0..=240.0)
                                    .prefix("y "),
                            )
                            .changed()
                        {
                            e.dy = if dy.abs() < 0.01 { None } else { Some(dy) };
                            tweak = true;
                        }
                    });
                    if row_changed || tweak {
                        if e.is_empty() {
                            map.remove(d.id);
                        } else {
                            map.insert(d.id.to_string(), e);
                        }
                        changed = true;
                    }
                }
            });
        if changed {
            self.elements = map;
            self.write_style();
        }
    }

    fn save(&mut self) {
        if self.renderer.is_some() {
            self.status = "Procedural theme: its JSON is the source of truth".into();
            return;
        }
        let name = if self.theme_name.trim().is_empty() { "custom" } else { self.theme_name.trim() };
        let v = serde_json::json!({ "bg": "#000000", "scrim": self.scrim, "palette": if self.album { Some("album") } else { None }, "widgets": self.widgets });
        let dir = app_dir().join("themes");
        let _ = std::fs::create_dir_all(&dir);
        match std::fs::write(dir.join(format!("{name}.json")), serde_json::to_string_pretty(&v).unwrap_or_default()) {
            Ok(_) => {
                self.status = format!("Saved themes/{name}.json");
                self.refresh_themes();
            }
            Err(e) => self.status = format!("Save failed: {e}"),
        }
    }

    fn apply(&mut self, path: Option<&Path>, crop: Option<Crop>, is_video: bool, fps: u32) {
        let theme_file = app_dir()
            .join("themes")
            .join(format!("{}.json", self.theme_name));
        let is_proc = std::fs::read_to_string(&theme_file)
            .map(|t| t.contains("\"renderer\""))
            .unwrap_or(false);
        if !is_proc {
            self.save();
        }
        let mut v = if is_proc {
            serde_json::json!({
                "mode": "dashboard",
                "theme": self.theme_name.clone(),
            })
        } else {
            serde_json::json!({
                "mode": "overlay",
                "theme": self.theme_name.clone(),
                "video": is_video,
                "fps": fps,
            })
        };
        if !is_proc {
            if let Some(p) = path {
                v["path"] = serde_json::json!(p.to_string_lossy());
            }
            if let Some(c) = crop {
                v["crop"] = serde_json::json!({"x": c.x, "y": c.y, "size": c.size});
            }
        }
        let dir = app_dir();
        let tmp = dir.join("command.tmp");
        if std::fs::write(&tmp, v.to_string()).is_ok() {
            let _ = std::fs::rename(tmp, dir.join("command.json"));
            self.status = if is_proc {
                "Applied to LCD (procedural theme)".into()
            } else {
                "Applied to LCD (overlay)".into()
            };
        }
    }

    fn bbox(&self, w: &W) -> egui::Rect {
        egui::Rect::from_min_size(
            egui::pos2(w.x as f32, w.y as f32),
            egui::vec2(w.w.max(8) as f32, w.h.max(8) as f32),
        )
    }

    fn add(&mut self, kind: &str) {
        let mut w = W {
            kind: kind.into(),
            x: 150,
            y: 200,
            w: 180,
            h: 32,
            size: 22.0,
            text: None,
            metric: None,
            color: Some("#FFFFFF".into()),
            bg: None,
            format: None,
            path: None,
            label: None,
            thickness: None,
            max: None,
            font: None,
            bold: None,
            italic: None,
            underline: None,
            opacity: None,
            title: None,
            title_pos: None,
            show_value: None,
            radius: None,
            label_color: None,
            value_color: None,
            label_size: None,
            value_size: None,
            gradient: None,
            gradient_color: None,
            show_art: None,
            show_artist: None,
            show_progress: None,
            art_size: None,
            days: None,
            show_graph: None,
            bars: None,
            style: None,
            lines: None,
            hl_bg: None,
            hl_pad: None,
            show_label: None,
        };
        match kind {
            "text" => {
                w.text = Some("TEXT".into());
                w.w = 160;
                w.h = 30;
            }
            "metric" => {
                w.metric = Some("cpu".into());
                w.h = 36;
            }
            "bar" => {
                w.metric = Some("cpu".into());
                w.w = 220;
                w.h = 14;
                w.color = Some("#00E28C".into());
                w.bg = Some("#222836".into());
            }
            "ring" => {
                w.metric = Some("cpu".into());
                w.w = 120;
                w.h = 120;
                w.thickness = Some(12);
                w.label = Some("CPU".into());
                w.color = Some("#00E28C".into());
                w.bg = Some("#222836".into());
            }
            "graph" => {
                w.metric = Some("cpu".into());
                w.w = 220;
                w.h = 60;
                w.color = Some("#00E28C".into());
                w.bg = Some("#151A22".into());
            }
            "rect" => {
                w.w = 140;
                w.h = 60;
                w.color = Some("#222836".into());
            }
            "clock" => {
                w.format = Some("%H:%M".into());
                w.w = 180;
                w.h = 46;
                w.size = 34.0;
            }
            "cores" => {
                w.w = 240;
                w.h = 96;
                w.x = 20;
                w.y = 20;
                w.bars = Some(4);
                w.color = Some("#4FBF8F".into());
                w.bg = Some("#1B2126".into());
            }
            "net" => {
                w.w = 240;
                w.h = 76;
                w.color = Some("#E9ECEF".into());
                w.label_color = Some("#8B98A8".into());
                w.value_size = Some(22.0);
                w.label_size = Some(11.0);
            }
            "lyrics" => {
                w.w = 440;
                w.h = 140;
                w.x = 20;
                w.y = 300;
                w.lines = Some(3);
                w.hl_bg = Some("#000000B0".into());
                w.hl_pad = Some(10);
                w.value_size = Some(26.0);
                w.label_size = Some(18.0);
                w.color = Some("#FFFFFF".into());
                w.label_color = Some("#7E8A99".into());
            }
            "spectrum" => {
                w.w = 440;
                w.h = 170;
                w.x = 20;
                w.y = 60;
                w.bars = Some(48);
                w.style = Some("bars".into());
                w.gradient = Some(true);
                w.color = Some("#00E28C".into());
                w.gradient_color = Some("#22D3EE".into());
            }
            "fps" => {
                w.w = 200;
                w.h = 120;
                w.x = 20;
                w.y = 20;
                w.value_size = Some(64.0);
                w.label_size = Some(14.0);
                w.color = Some("#00E28C".into());
                w.label_color = Some("#8B98A8".into());
                w.show_graph = Some(true);
            }
            "weather" => {
                w.w = 440;
                w.h = 190;
                w.x = 20;
                w.y = 20;
                w.days = Some(3);
                w.value_size = Some(56.0);
                w.label_size = Some(16.0);
                w.label_color = Some("#8B98A8".into());
                w.show_value = Some(true);
            }
            "nowplaying" => {
                w.w = 440;
                w.h = 150;
                w.x = 20;
                w.y = 40;
                w.value_size = Some(24.0);
                w.label_size = Some(15.0);
                w.label_color = Some("#8B98A8".into());
                w.bg = Some("#161C26".into());
                w.radius = Some(8);
                w.art_size = Some(150);
            }
            "image" => {
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp"])
                    .pick_file()
                {
                    w.path = Some(p.to_string_lossy().to_string());
                    w.w = 120;
                    w.h = 120;
                } else {
                    return;
                }
            }
            _ => {}
        }
        self.widgets.push(w);
        self.sel = Some(self.widgets.len() - 1);
    }

    fn themes_view(
        &mut self,
        ui: &mut egui::Ui,
        path: Option<&Path>,
        crop: Option<Crop>,
        is_video: bool,
        fps: u32,
    ) {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Theme name").size(11.0).color(MUTED));
            ui.add(egui::TextEdit::singleline(&mut self.theme_name).desired_width(170.0));
            if ghost_button(ui, "Save theme").clicked() {
                self.save();
            }
            ui.add_space(6.0);
            if primary_button(ui, "Apply to LCD").clicked() {
                self.apply(path, crop, is_video, fps);
            }
        });
        if !self.status.is_empty() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(&self.status).size(11.0).color(MUTED));
        }
        ui.add_space(18.0);
        let names = self.theme_files.clone();
        let cache = self.theme_cache.clone();
        if names.is_empty() {
            ui.label(
                egui::RichText::new("No saved themes yet. Name the current layout and save it.")
                    .size(12.0)
                    .color(MUTED),
            );
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("themespage")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let tile = 196.0;
                    for name in names {
                        let (rect, resp) =
                            ui.allocate_exact_size(egui::vec2(tile, tile), egui::Sense::click());
                        {
                            let p = ui.painter_at(rect);
                            p.rect_filled(rect, 8.0, egui::Color32::from_rgb(10, 12, 14));
                            let preview = app_dir()
                                .join("themes")
                                .join("previews")
                                .join(format!("{name}.png"));
                            if preview.exists() {
                                let key = format!("theme-preview:{name}");
                                if !self.img_tex.contains_key(&key) {
                                    if let Ok(img) = image::open(&preview) {
                                        let rgb = img.to_rgb8();
                                        let ci = egui::ColorImage::from_rgb(
                                            [rgb.width() as usize, rgb.height() as usize],
                                            rgb.as_raw(),
                                        );
                                        self.img_tex.insert(
                                            key.clone(),
                                            ui.ctx().load_texture(
                                                &key,
                                                ci,
                                                egui::TextureOptions::LINEAR,
                                            ),
                                        );
                                    }
                                }
                                if let Some(tex) = self.img_tex.get(&key) {
                                    p.image(
                                        tex.id(),
                                        rect.shrink(1.0),
                                        egui::Rect::from_min_max(
                                            egui::pos2(0.0, 0.0),
                                            egui::pos2(1.0, 1.0),
                                        ),
                                        egui::Color32::WHITE,
                                    );
                                }
                            } else if let Some((bg, _scrim, ws, pal, _rend)) = cache.get(&name) {
                                p.rect_filled(
                                    rect.shrink(1.0),
                                    8.0,
                                    c32(bg, egui::Color32::from_rgb(10, 14, 20)),
                                );
                                let sample = serde_json::json!({
                                    "cpu": 42.0, "cpu_temp": 44.0, "gpu": 55.0, "gpu_temp": 52.0,
                                    "ram_used": 18.0, "ram_total": 48.0, "ram_pct": 38.0,
                                    "disk_free": 66.0, "disk_pct": 61.0, "uptime": 7200.0
                                });
                                let inner = egui::Rect::from_min_max(
                                    rect.min + egui::vec2(1.0, 1.0),
                                    egui::pos2(rect.max.x - 1.0, rect.max.y - 26.0),
                                );
                                paint_widgets(
                                    &p,
                                    inner,
                                    ws,
                                    if *pal { self.np_accent } else { None },
                                    &sample,
                                    &self.hist,
                                    &self.np,
                                    &self.wx,
                                    &self.fpsv,
                                    &self.specv,
                                    &self.lyrv,
                                );
                            }
                            let strip = egui::Rect::from_min_max(
                                egui::pos2(rect.min.x + 1.0, rect.max.y - 26.0),
                                egui::pos2(rect.max.x - 1.0, rect.max.y - 1.0),
                            );
                            p.rect_filled(strip, 6.0, egui::Color32::from_black_alpha(210));
                            p.text(
                                strip.center(),
                                egui::Align2::CENTER_CENTER,
                                &name,
                                egui::FontId::proportional(12.0),
                                TEXT,
                            );
                            if self.theme_name == name {
                                p.rect_stroke(rect.shrink(1.0), 8.0, egui::Stroke::new(1.5, ACCENT));
                            } else if resp.hovered() {
                                p.rect_stroke(rect.shrink(1.0), 8.0, egui::Stroke::new(1.0, LINE));
                            }
                        }
                        if resp.clicked() {
                            self.load_theme(&name);
                            self.view = 0;
                        }
                    }
                });
            });
    }

    fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, src: Option<&RgbImage>, crop: Option<Crop>, path: Option<&Path>, is_video: bool, fps: u32, src_w: u32, src_h: u32, live_tex: Option<&egui::TextureHandle>) {
        self.tick(ctx);

        ui.horizontal(|ui| {
            for (v, label) in [(0usize, "Design"), (1, "Themes")] {
                let sel = self.view == v;
                let btn = egui::Button::new(
                    egui::RichText::new(label).size(12.0).color(if sel { TEXT } else { SUB }),
                )
                .fill(if sel { RAISED } else { egui::Color32::TRANSPARENT })
                .stroke(if sel {
                    egui::Stroke::new(1.0, LINE)
                } else {
                    egui::Stroke::NONE
                })
                .min_size(egui::vec2(84.0, 28.0));
                if ui.add(btn).clicked() {
                    self.view = v;
                }
            }
        });
        ui.add_space(14.0);
        if self.view == 1 {
            self.themes_view(ui, path, crop, is_video, fps);
            return;
        }

        // background preview (media + crop), 480x480
        let disp_crop = crop.map(|c| {
            let f = match src {
                Some(s) if src_w > 0 => s.width() as f32 / src_w as f32,
                _ => 1.0,
            };
            Crop { x: (c.x as f32 * f) as u32, y: (c.y as f32 * f) as u32, size: (c.size as f32 * f) as u32 }
        });
        let key = format!(
            "{}|{:?}|{}x{}",
            path.map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            disp_crop.as_ref().map(|c| (c.x, c.y, c.size)),
            src.map(|s| s.width()).unwrap_or(0),
            src.map(|s| s.height()).unwrap_or(0)
        );
        if key != self.bg_key {
            self.bg_key = key;
            self.bg = src.cloned();
            self.tex = None;
        }
        if self.tex.is_none() {
            if let Some(bg) = &self.bg {
                let ci = egui::ColorImage::from_rgb([bg.width() as usize, bg.height() as usize], bg.as_raw());
                self.tex = Some(ctx.load_texture("designer-bg", ci, egui::TextureOptions::LINEAR));
            }
        }

        ui.horizontal_top(|ui| {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(480.0, 480.0), egui::Sense::click_and_drag());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 0.0, egui::Color32::from_rgb(8, 10, 12));
            panel_frame(&painter, rect);
            let texture = live_tex.or(self.tex.as_ref());
            let full_uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            let (uv, target) = if src_w > 0 && src_h > 0 {
                match crop {
                    Some(c) => (
                        egui::Rect::from_min_max(
                            egui::pos2(c.x as f32 / src_w as f32, c.y as f32 / src_h as f32),
                            egui::pos2((c.x + c.size) as f32 / src_w as f32, (c.y + c.size) as f32 / src_h as f32),
                        ),
                        rect,
                    ),
                    None => {
                        let sw = src_w as f32;
                        let sh = src_h as f32;
                        let sc = (480.0 / sw).min(480.0 / sh);
                        let dr = egui::Rect::from_center_size(rect.center(), egui::vec2(sw * sc, sh * sc));
                        (full_uv, dr)
                    }
                }
            } else {
                (full_uv, rect)
            };
            if let Some(tex) = texture {
                painter.image(tex.id(), target, uv, egui::Color32::WHITE);
                let a = (self.scrim.clamp(0.0, 0.95) * 255.0) as u8;
                if a > 0 {
                    painter.rect_filled(rect, 0.0, egui::Color32::from_black_alpha(a));
                }
            }

            let to_screen = |r: egui::Rect| egui::Rect::from_min_size(rect.min + r.min.to_vec2(), r.size());
            let ptr = resp.interact_pointer_pos();

            if let Some(name) = self.renderer.clone() {
                let live = app_dir().join("themes").join("live").join(format!("{}.png", self.theme_name));
                let shipped = app_dir().join("themes").join("previews").join(format!("{name}.png"));
                let path = if live.exists() { live } else { shipped };
                let mtime = std::fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                let key = format!("live-preview:{}:{}", self.theme_name, mtime);
                if !self.img_tex.contains_key(&key) {
                    let prefix = format!("live-preview:{}:", self.theme_name);
                    self.img_tex.retain(|k, _| !k.starts_with(&prefix));
                    if let Ok(img) = image::open(&path) {
                        let rgb = img.to_rgb8();
                        let ci = egui::ColorImage::from_rgb(
                            [rgb.width() as usize, rgb.height() as usize],
                            rgb.as_raw(),
                        );
                        self.img_tex.insert(
                            key.clone(),
                            ctx.load_texture(&key, ci, egui::TextureOptions::LINEAR),
                        );
                    }
                }
                if let Some(tex) = self.img_tex.get(&key) {
                    painter.image(
                        tex.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                let hovered = ptr.and_then(|p| {
                    if !rect.contains(p) {
                        return None;
                    }
                    self.bounds.iter().rev().find_map(|(id, b)| {
                        let r = egui::Rect::from_min_size(
                            rect.min + egui::vec2(b.x, b.y),
                            egui::vec2(b.w.max(2.0), b.h.max(2.0)),
                        );
                        if r.contains(p) {
                            Some((id.clone(), r))
                        } else {
                            None
                        }
                    })
                });
                let over = ptr.map(|p| rect.contains(p)).unwrap_or(false);
                if over {
                    for (_id, b) in &self.bounds {
                        let r = egui::Rect::from_min_size(
                            rect.min + egui::vec2(b.x, b.y),
                            egui::vec2(b.w, b.h),
                        );
                        painter.rect_stroke(r, 0.0, egui::Stroke::new(1.0, egui::Color32::from_white_alpha(18)));
                    }
                }
                let label_of = |id: &str| -> String {
                    digoo_style::defs(&name)
                        .iter()
                        .find(|d| d.id == id)
                        .map(|d| d.label.to_string())
                        .unwrap_or_else(|| id.to_string())
                };
                if let Some(id) = &self.sel_el {
                    if let Some((_, b)) = self.bounds.iter().find(|(i, _)| i == id) {
                        let r = egui::Rect::from_min_size(
                            rect.min + egui::vec2(b.x, b.y),
                            egui::vec2(b.w, b.h),
                        );
                        painter.rect_stroke(r, 0.0, egui::Stroke::new(1.6, ACCENT));
                    }
                }
                if let Some((id, r)) = &hovered {
                    painter.rect_stroke(*r, 0.0, egui::Stroke::new(1.0, ACCENT));
                    let lp = egui::pos2(
                        (r.min.x + 2.0).max(rect.min.x + 2.0),
                        (r.min.y - 2.0).max(rect.min.y + 11.0),
                    );
                    painter.text(
                        lp,
                        egui::Align2::LEFT_BOTTOM,
                        label_of(id),
                        egui::FontId::proportional(10.0),
                        ACCENT,
                    );
                }
                if resp.drag_started() {
                    if let Some((id, _)) = &hovered {
                        let (sx, sy) = self
                            .elements
                            .get(id)
                            .map(|e| (e.dx.unwrap_or(0.0), e.dy.unwrap_or(0.0)))
                            .unwrap_or((0.0, 0.0));
                        self.drag_el = Some((id.clone(), ptr.unwrap_or(rect.min), sx, sy));
                        self.sel_el = Some(id.clone());
                    }
                }
                if resp.dragged() {
                    if let Some((id, origin, sx, sy)) = self.drag_el.clone() {
                        if let Some(p) = ptr {
                            let dx = (sx + p.x - origin.x).round().clamp(-240.0, 240.0);
                            let dy = (sy + p.y - origin.y).round().clamp(-240.0, 240.0);
                            let e = self.elements.entry(id).or_default();
                            e.dx = if dx.abs() < 0.01 { None } else { Some(dx) };
                            e.dy = if dy.abs() < 0.01 { None } else { Some(dy) };
                            self.preview_dirty = true;
                            if self.drag_write.elapsed() > Duration::from_millis(80) {
                                self.drag_write = Instant::now();
                                self.write_style();
                            }
                        }
                    }
                }
                if resp.drag_stopped() {
                    if self.drag_el.is_some() {
                        self.write_style();
                    }
                    self.drag_el = None;
                }
                if resp.clicked() {
                    self.sel_el = hovered.as_ref().map(|(id, _)| id.clone());
                }
                if self.drag_el.is_some() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                } else if hovered.is_some() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
            }

            let mut fams: Vec<egui::FontFamily> = Vec::new();
            for idx in 0..self.widgets.len() {
                let wc = self.widgets[idx].clone();
                fams.push(self.family_for(ctx, &wc));
            }
            // draw widgets
            let accent = if self.album { self.np_accent } else { None };
            for (i, w0) in self.widgets.iter().enumerate() {
                let tinted;
                let w: &W = match accent {
                    Some(a) => {
                        tinted = tint_widget(w0, a);
                        &tinted
                    }
                    None => w0,
                };
                let r = to_screen(self.bbox(w));
                match w.kind.as_str() {
                    "text" | "clock" | "metric" | "date" => {
                        let s = match w.kind.as_str() {
                            "clock" => {
                                let f = w.format.clone().unwrap_or_else(|| "%H:%M".into());
                                chrono::Local::now().format(&f).to_string()
                            }
                            "date" => {
                                let f = w.format.clone().unwrap_or_else(|| "%a %d %b".into());
                                chrono::Local::now().format(&f).to_string()
                            }
                            "metric" => val_of(&self.stats, w.metric.as_deref().unwrap_or("cpu")).0,
                            _ => w.text.clone().unwrap_or_default(),
                        };
                        let mut fsz = (w.h as f32 * 0.72).max(6.0);
                        let est = s.chars().count() as f32 * fsz * 0.52;
                        if est > r.width() {
                            fsz = (fsz * r.width() / est).max(6.0);
                        }
                        let col = c32a(&w.color, egui::Color32::WHITE, w.opacity.unwrap_or(1.0));
                        painter.text(r.min, egui::Align2::LEFT_TOP, &s, egui::FontId::new(fsz, fams[i].clone()), col);
                        if w.underline.unwrap_or(false) {
                            let wpx = s.chars().count() as f32 * fsz * 0.52;
                            painter.line_segment(
                                [r.min + egui::vec2(0.0, fsz * 1.12), r.min + egui::vec2(wpx, fsz * 1.12)],
                                egui::Stroke::new(1.0, col),
                            );
                        }
                    }
                    "cores" => {
                        let a = w.opacity.unwrap_or(1.0);
                        let cores: Vec<f32> = self
                            .stats
                            .get("cores")
                            .and_then(|x| x.as_array())
                            .map(|arr| arr.iter().filter_map(|v| v.as_f64()).map(|v| v as f32).collect())
                            .unwrap_or_default();
                        let n = cores.len().max(1);
                        let cols = w.bars.unwrap_or(4).clamp(1, 8) as usize;
                        let rows = (n + cols - 1) / cols;
                        let gap = 3.0;
                        let cw = (r.width() - gap * (cols as f32 - 1.0)).max(1.0) / cols as f32;
                        let ch = (r.height() - gap * (rows as f32 - 1.0)).max(1.0) / rows as f32;
                        let tcol = c32a(&w.bg, egui::Color32::from_rgb(27, 33, 38), a);
                        let fcol = c32a(&w.color, ACCENT, a);
                        for (i, v) in cores.iter().enumerate().take(cols * rows) {
                            let cx = (i % cols) as f32;
                            let cy = (i / cols) as f32;
                            let x0 = r.min.x + cx * (cw + gap);
                            let y0 = r.min.y + cy * (ch + gap);
                            painter.rect_filled(
                                egui::Rect::from_min_size(egui::pos2(x0, y0), egui::vec2(cw, ch)),
                                2.0,
                                tcol,
                            );
                            let fh = (v.clamp(0.0, 100.0) / 100.0 * ch).max(0.0);
                            if fh > 0.5 {
                                let col = if *v >= 85.0 {
                                    egui::Color32::from_rgb(216, 166, 87)
                                } else {
                                    fcol
                                };
                                painter.rect_filled(
                                    egui::Rect::from_min_max(
                                        egui::pos2(x0, y0 + ch - fh),
                                        egui::pos2(x0 + cw, y0 + ch),
                                    ),
                                    2.0,
                                    col,
                                );
                            }
                        }
                    }
                    "net" => {
                        let a = w.opacity.unwrap_or(1.0);
                        let tcol = c32a(&w.color, egui::Color32::WHITE, a);
                        let lcol = c32a(&w.label_color.clone().or_else(|| w.color.clone()), MUTED, a);
                        let down = self.stats.get("net_down").and_then(|x| x.as_f64()).unwrap_or(0.0);
                        let up = self.stats.get("net_up").and_then(|x| x.as_f64()).unwrap_or(0.0);
                        let ping = self.stats.get("ping").and_then(|x| x.as_i64()).unwrap_or(0);
                        let sz = w.value_size.unwrap_or((r.height() * 0.34).max(12.0));
                        let lsz = w.label_size.unwrap_or((sz * 0.42).max(8.0));
                        let fam = fams[i].clone();
                        painter.text(
                            r.min + egui::vec2(4.0, 2.0),
                            egui::Align2::LEFT_TOP,
                            format!("\u{2193} {:.1} MB/s", down),
                            egui::FontId::new(sz, fam.clone()),
                            tcol,
                        );
                        painter.text(
                            r.min + egui::vec2(4.0, 2.0 + sz * 0.95),
                            egui::Align2::LEFT_TOP,
                            format!("\u{2191} {:.1} MB/s", up),
                            egui::FontId::new(sz, fam.clone()),
                            tcol,
                        );
                        if ping > 0 {
                            painter.text(
                                r.right_bottom() + egui::vec2(-4.0, -2.0),
                                egui::Align2::RIGHT_BOTTOM,
                                format!("{ping} ms"),
                                egui::FontId::new(lsz, fam),
                                lcol,
                            );
                        }
                    }
                    "lyrics" => {
                        let a = w.opacity.unwrap_or(1.0);
                        let n = w.lines.unwrap_or(3).clamp(1, 8) as usize;
                        let lines: Vec<(f64, String)> = self
                            .lyrv
                            .get("lines")
                            .and_then(|x| x.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .map(|l| {
                                        (
                                            l.get("t").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                            l.get("rom")
                                                .and_then(|x| x.as_str())
                                                .filter(|s| !s.is_empty())
                                                .or_else(|| l.get("text").and_then(|x| x.as_str()))
                                                .unwrap_or("")
                                                .to_string(),
                                        )
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        let pos = self.np.get("pos").and_then(|x| x.as_f64()).unwrap_or(0.0);
                        let tcol = c32a(&w.color, egui::Color32::WHITE, a);
                        let lcol = c32a(&w.label_color.clone().or_else(|| w.color.clone()), MUTED, a);
                        let asz = w.value_size.unwrap_or((r.height() * 0.17).max(9.0));
                        let isz = w.label_size.unwrap_or((asz * 0.78).max(8.0));
                        let gap = (asz * 0.30).max(2.0);
                        let fam = fams[i].clone();
                        let pc = painter.with_clip_rect(r);
                        if lines.is_empty() {
                            let msg = w.text.clone().unwrap_or_else(|| "No lyrics".into());
                            pc.text(r.center(), egui::Align2::CENTER_CENTER, msg, egui::FontId::new(isz, fam), lcol);
                        } else {
                            let mut cur = 0usize;
                            for (k, (t, _)) in lines.iter().enumerate() {
                                if *t <= pos + 0.05 {
                                    cur = k;
                                } else {
                                    break;
                                }
                            }
                            let before = n.saturating_sub(1) / 2;
                            let synced = lines.first().map(|l| l.0 >= 0.0).unwrap_or(false);
                            let start = if synced { cur.saturating_sub(before) } else { 0 };
                            let end = (start + n).min(lines.len());
                            let mut yy = r.center().y - asz / 2.0 - (cur.saturating_sub(start)) as f32 * (isz + gap);
                            for li in start..end {
                                let active = synced && li == cur;
                                let sz = if active { asz } else { isz };
                                let col = if active { tcol } else { lcol };
                                let galley = pc.layout_no_wrap(lines[li].1.clone(), egui::FontId::new(sz, fam.clone()), col);
                                let tw = galley.size().x;
                                if active {
                                    let padx = w.hl_pad.unwrap_or(10).clamp(0, 80) as f32;
                                    let pady = (padx / 3.0).max(1.0);
                                    let bgc = c32a(&w.hl_bg, egui::Color32::from_black_alpha(176), 1.0);
                                    let pr = egui::Rect::from_center_size(
                                        egui::pos2(r.center().x, yy + sz / 2.0),
                                        egui::vec2(tw + padx * 2.0, sz + pady * 2.0),
                                    );
                                    pc.rect_filled(pr, egui::Rounding::same((sz / 2.0 + pady).max(2.0)), bgc);
                                }
                                pc.galley(egui::pos2(r.center().x - tw / 2.0, yy), galley, col);
                                yy += sz + gap;
                            }
                        }
                    }
                    "spectrum" => {
                        let a = w.opacity.unwrap_or(1.0);
                        let bands: Vec<f32> = self
                            .specv
                            .get("bands")
                            .and_then(|x| x.as_array())
                            .map(|arr| arr.iter().filter_map(|v| v.as_f64()).map(|v| v as f32).collect())
                            .unwrap_or_default();
                        let n = w.bars.unwrap_or(32).clamp(4, 64) as usize;
                        let mirror = w.style.as_deref() == Some("mirror");
                        let c1 = c32a(&w.color, ACCENT, a);
                        let c2 = c32a(&w.gradient_color.clone().or_else(|| w.color.clone()), ACCENT, a);
                        let src_n = bands.len().max(1);
                        let gap = if r.width() / n as f32 >= 6.0 { 1.0 } else { 0.0 };
                        let bw = (r.width() / n as f32 - gap).max(1.0);
                        let grad = w.gradient.unwrap_or(true);
                        for i in 0..n {
                            let bi = (i * src_n / n).min(src_n - 1);
                            let v = bands.get(bi).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                            let bx = r.min.x + i as f32 * (bw + gap);
                            if bx >= r.max.x {
                                break;
                            }
                            let bh = (v * r.height()).max(1.0);
                            let (top, bot) = if mirror {
                                let cy = r.center().y;
                                (cy - bh / 2.0, cy + bh / 2.0)
                            } else {
                                (r.max.y - bh, r.max.y)
                            };
                            let bar = egui::Rect::from_min_max(
                                egui::pos2(bx, top),
                                egui::pos2((bx + bw).min(r.max.x), bot),
                            );
                            if grad {
                                let mut mesh = egui::Mesh::default();
                                let base = mesh.vertices.len() as u32;
                                mesh.colored_vertex(bar.left_bottom(), c1);
                                mesh.colored_vertex(bar.right_bottom(), c1);
                                mesh.colored_vertex(bar.right_top(), c2);
                                mesh.colored_vertex(bar.left_top(), c2);
                                mesh.add_triangle(base, base + 1, base + 2);
                                mesh.add_triangle(base, base + 2, base + 3);
                                painter.add(egui::Shape::mesh(mesh));
                            } else {
                                painter.rect_filled(bar, 0.0, c1);
                            }
                        }
                    }
                    "fps" => {
                        let a = w.opacity.unwrap_or(1.0);
                        let shown = self.fpsv.get("fps").and_then(|x| x.as_f64()).unwrap_or(0.0);
                        let name = self.fpsv.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let hist: Vec<f32> = self
                            .fpsv
                            .get("hist")
                            .and_then(|x| x.as_array())
                            .map(|a2| a2.iter().filter_map(|v| v.as_f64()).map(|v| v as f32).collect())
                            .unwrap_or_default();
                        let tcol = c32a(&w.color, ACCENT, a);
                        let lcol = c32a(&w.label_color.clone().or_else(|| w.color.clone()), MUTED, a);
                        let big = w.value_size.unwrap_or((r.height() * 0.52).max(14.0));
                        let lsz = w.label_size.unwrap_or((big * 0.24).max(8.0));
                        let num = if shown > 0.0 { format!("{shown:.0}") } else { "--".to_string() };
                        let fam = fams[i].clone();
                        let nw = painter
                            .layout_no_wrap(num.clone(), egui::FontId::new(big, fam.clone()), tcol)
                            .size()
                            .x;
                        painter.text(
                            egui::pos2(r.min.x + 4.0, r.min.y + 1.0),
                            egui::Align2::LEFT_TOP,
                            &num,
                            egui::FontId::new(big, fam.clone()),
                            tcol,
                        );
                        painter.text(
                            egui::pos2(r.min.x + 6.0 + nw, r.min.y + big - lsz - 2.0),
                            egui::Align2::LEFT_TOP,
                            "FPS",
                            egui::FontId::new(lsz, fam.clone()),
                            lcol,
                        );
                        if !name.is_empty() {
                            painter.text(
                                egui::pos2(r.min.x + 4.0, r.min.y + big + 1.0),
                                egui::Align2::LEFT_TOP,
                                &name,
                                egui::FontId::new(lsz * 0.92, fam.clone()),
                                lcol,
                            );
                        }
                        if w.show_graph.unwrap_or(true) && hist.len() > 1 && r.height() > 56.0 {
                            let g = r.height() * 0.30;
                            let top = r.max.y - g;
                            let maxv = hist.iter().cloned().fold(60.0f32, f32::max);
                            let n = hist.len();
                            let mut pts = Vec::new();
                            for (k, v) in hist.iter().enumerate() {
                                pts.push(egui::pos2(
                                    r.min.x + k as f32 / (n - 1) as f32 * r.width(),
                                    top + g - (v / maxv).clamp(0.0, 1.0) * g,
                                ));
                            }
                            painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5, tcol)));
                        }
                    }
                    "weather" => {
                        let a = w.opacity.unwrap_or(1.0);
                        let wxj = self.wx.clone();
                        let code = wxj.get("code").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                        let night = wxj.get("night").and_then(|x| x.as_bool()).unwrap_or(false);
                        let unit = wxj.get("unit").and_then(|x| x.as_str()).unwrap_or("C").to_string();
                        let temp = wxj.get("temp").and_then(|x| x.as_f64());
                        let tf = temp.map(|t| if unit == "F" { t * 9.0 / 5.0 + 32.0 } else { t });
                        let city = wxj.get("city").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let hum = wxj.get("hum").and_then(|x| x.as_i64()).unwrap_or(0);
                        let wind = wxj.get("wind").and_then(|x| x.as_f64()).unwrap_or(0.0);
                        let days_arr: Vec<(i32, f64, f64)> = wxj
                            .get("days")
                            .and_then(|x| x.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .map(|d| {
                                        (
                                            d.get("code").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
                                            d.get("hi").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                            d.get("lo").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                        )
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        let days_on = w.days.unwrap_or(3).clamp(0, 3) as usize;
                        let show_days = days_on > 0 && r.height() >= 104.0 && !days_arr.is_empty();
                        let reserve = if show_days { (r.height() * 0.34).max(34.0) } else { 0.0 };
                        let icon_s = ((r.height() - reserve) * 0.60)
                            .min(r.width() * 0.34)
                            .clamp(22.0, 96.0);
                        wx_icon_gui(
                            &painter,
                            r.min.x + icon_s / 2.0 + 4.0,
                            r.min.y + icon_s / 2.0 + 4.0,
                            icon_s,
                            code,
                            night,
                        );
                        let tx = r.min.x + icon_s + 14.0;
                        let tw = (r.width() - icon_s - 14.0).max(10.0);
                        let tsz = w.value_size.unwrap_or((r.height() * 0.30).max(16.0));
                        let tcol = c32a(&w.color, egui::Color32::WHITE, a);
                        let lcol = c32a(&w.label_color.clone().or_else(|| w.color.clone()), MUTED, a);
                        let fam = fams[i].clone();
                        let temp_s = match tf {
                            Some(t) => format!("{t:.0}\u{00b0}"),
                            None => "--\u{00b0}".to_string(),
                        };
                        painter.text(
                            egui::pos2(tx, r.min.y + 2.0),
                            egui::Align2::LEFT_TOP,
                            &temp_s,
                            egui::FontId::new(tsz, fam.clone()),
                            tcol,
                        );
                        let lsz = w.label_size.unwrap_or((tsz * 0.36).max(9.0));
                        let cond = if tf.is_some() {
                            weather::label(code).to_string()
                        } else {
                            "Set a city".to_string()
                        };
                        painter.text(
                            egui::pos2(tx, r.min.y + tsz + 3.0),
                            egui::Align2::LEFT_TOP,
                            &cond,
                            egui::FontId::new(lsz, fam.clone()),
                            lcol,
                        );
                        if !city.is_empty() {
                            painter.text(
                                egui::pos2(tx, r.min.y + tsz + lsz + 5.0),
                                egui::Align2::LEFT_TOP,
                                &city,
                                egui::FontId::new(lsz * 0.92, fam.clone()),
                                lcol,
                            );
                        }
                        if w.show_value.unwrap_or(false) && tf.is_some() {
                            let e = format!("{hum}% \u{2022} {wind:.0} km/h");
                            painter.text(
                                egui::pos2(tx, r.min.y + tsz + lsz * 2.0 + 7.0),
                                egui::Align2::LEFT_TOP,
                                &e,
                                egui::FontId::new(lsz * 0.85, fam.clone()),
                                lcol,
                            );
                        }
                        if show_days {
                            let n = days_on.min(days_arr.len());
                            let top = r.max.y - reserve;
                            let cw = r.width() / n.max(1) as f32;
                            for (di, (dcode, dhi, dlo)) in days_arr.iter().take(n).enumerate() {
                                let cx = r.min.x + cw * di as f32 + cw / 2.0;
                                let isz = (reserve * 0.62).min(cw * 0.55);
                                wx_icon_gui(&painter, cx, top + isz / 2.0 + 2.0, isz, *dcode, false);
                                let hi = if unit == "F" { dhi * 9.0 / 5.0 + 32.0 } else { *dhi };
                                let lo = if unit == "F" { dlo * 9.0 / 5.0 + 32.0 } else { *dlo };
                                let s = format!("{hi:.0}\u{00b0}/{lo:.0}\u{00b0}");
                                painter.text(
                                    egui::pos2(cx, top + isz + 4.0),
                                    egui::Align2::CENTER_TOP,
                                    s,
                                    egui::FontId::new((reserve * 0.22).clamp(8.0, 16.0), fam.clone()),
                                    tcol,
                                );
                            }
                        }
                    }
                    "nowplaying" => {
                        let a = w.opacity.unwrap_or(1.0);
                        let art_on = w.show_art.unwrap_or(true);
                        let art_s = if art_on {
                            match w.art_size.unwrap_or(0) {
                                n if n > 0 => (n as f32).min(r.height()),
                                _ => r.height(),
                            }
                        } else {
                            0.0
                        };
                        let gap = if art_on { 10.0 } else { 0.0 };
                        let art_r = egui::Rect::from_min_size(r.min, egui::vec2(art_s.max(1.0), art_s.max(1.0)));
                        if art_on {
                            match &self.np_art {
                                Some(tex) => {
                                    painter.image(
                                        tex.id(),
                                        art_r,
                                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                        egui::Color32::from_white_alpha((a * 255.0) as u8),
                                    );
                                }
                                None => {
                                    let bgc = c32a(&w.bg, egui::Color32::from_rgb(30, 36, 46), a);
                                    painter.rect_filled(art_r, egui::Rounding::same(w.radius.unwrap_or(0) as f32), bgc);
                                }
                            }
                        }
                        let tx = r.min.x + if art_on { art_s + gap } else { 0.0 };
                        let tw = (r.width() - if art_on { art_s + gap } else { 0.0 }).max(10.0);
                        let title = self
                            .np
                            .get("title")
                            .and_then(|x| x.as_str())
                            .filter(|s| !s.is_empty())
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| w.text.clone().unwrap_or_else(|| "Nothing playing".into()));
                        let artist = self.np.get("artist").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let len = self.np.get("len").and_then(|x| x.as_f64()).unwrap_or(0.0);
                        let pos = self.np.get("pos").and_then(|x| x.as_f64()).unwrap_or(0.0);
                        let ts = w.value_size.unwrap_or((w.h as f32 * 0.17).max(10.0));
                        let asz = w.label_size.unwrap_or((ts * 0.62).max(8.0));
                        let tcol = c32a(&w.color, egui::Color32::WHITE, a);
                        let acol = c32a(&w.label_color.clone().or_else(|| w.color.clone()), MUTED, a);
                        let show_artist = w.show_artist.unwrap_or(true);
                        let prog = w.show_progress.unwrap_or(true) && len > 0.5;
                        let pad = if prog { 14.0 } else { 0.0 };
                        let block = ts + if artist.is_empty() || !show_artist { 0.0 } else { asz + 4.0 };
                        let top = r.min.y + ((r.height() - block - pad) / 2.0).max(0.0);
                        let fam = fams[i].clone();
                        painter.text(egui::pos2(tx, top), egui::Align2::LEFT_TOP, &title, egui::FontId::new(ts, fam.clone()), tcol);
                        if !artist.is_empty() && show_artist {
                            painter.text(egui::pos2(tx, top + ts + 4.0), egui::Align2::LEFT_TOP, &artist, egui::FontId::new(asz, fam.clone()), acol);
                        }
                        if prog {
                            let bar = egui::Rect::from_min_size(egui::pos2(tx, r.max.y - 4.0), egui::vec2(tw, 4.0));
                            painter.rect_filled(bar, 2.0, c32a(&w.bg, egui::Color32::from_rgb(30, 36, 46), a));
                            let fw = tw * (pos / len).clamp(0.0, 1.0) as f32;
                            if fw > 1.0 {
                                painter.rect_filled(egui::Rect::from_min_size(bar.min, egui::vec2(fw, 4.0)), 2.0, c32a(&w.color, ACCENT, a));
                            }
                            let clock = format!("{} / {}", fmt_time(pos), fmt_time(len));
                            painter.text(
                                egui::pos2(tx + tw, r.max.y - 8.0),
                                egui::Align2::RIGHT_BOTTOM,
                                clock,
                                egui::FontId::new((asz * 0.85).max(8.0), fam),
                                acol,
                            );
                        }
                    }
                    "bar" => {
                        let (_, pct) = val_of(&self.stats, w.metric.as_deref().unwrap_or("cpu"));
                        let key = format!("{i}:bar:{}", w.metric.clone().unwrap_or_default());
                        let target = pct;
                        let cur = self.anim.entry(key).or_insert(target);
                        *cur += (target - *cur) * 0.28;
                        let pct = *cur;
                        let a = w.opacity.unwrap_or(1.0);
                        let rr = (w.radius.unwrap_or(0) as f32).min(r.height() / 2.0).min(r.width() / 2.0);
                        let rad = egui::Rounding::same(rr);
                        painter.rect_filled(r, rad, c32a(&w.bg, egui::Color32::from_rgb(30, 36, 46), a));
                        let fw = r.width() * (pct / 100.0).clamp(0.0, 1.0);
                        let c1 = c32a(&w.color, ACCENT, a);
                        let c2 = c32a(&w.gradient_color.clone().or_else(|| w.color.clone()), c32(&w.color, ACCENT), a);
                        let n = fw.max(1.0) as i32;
                        for k in 0..n {
                            let i = k as f32;
                            let dx = if i < rr {
                                rr - i
                            } else if i >= r.width() - rr {
                                i - (r.width() - rr)
                            } else {
                                0.0
                            };
                            let dy = if rr > 0.0 { (rr * rr - dx * dx).max(0.0).sqrt() } else { 0.0 };
                            let y0 = r.min.y + rr - dy;
                            let y1 = r.max.y - rr + dy;
                            let col = if w.gradient.unwrap_or(false) {
                                lerp32(c1, c2, k as f32 / n.max(1) as f32)
                            } else {
                                c1
                            };
                            painter.line_segment(
                                [egui::pos2(r.min.x + i, y0), egui::pos2(r.min.x + i, y1)],
                                egui::Stroke::new(1.0, col),
                            );
                        }
                    }
                    "rect" => {
                        painter.rect_filled(r, egui::Rounding::same(w.radius.unwrap_or(0) as f32), c32a(&w.color, egui::Color32::from_rgb(30, 36, 46), w.opacity.unwrap_or(1.0)));
                    }
                    "ring" => {
                        let m = w.metric.as_deref().unwrap_or("cpu");
                        let (val, pct) = val_of(&self.stats, m);
                        let key = format!("{i}:ring:{m}");
                        let target = pct;
                        let cur = self.anim.entry(key).or_insert(target);
                        *cur += (target - *cur) * 0.28;
                        let pct = *cur;
                        let a = w.opacity.unwrap_or(1.0);
                        let c = r.center();
                        let rad = (r.width().min(r.height()) / 2.0 - w.thickness.unwrap_or(12) as f32 / 2.0).max(4.0);
                        let th = w.thickness.unwrap_or(12) as f32;
                        let round = w.radius.unwrap_or(1) > 0;
                        let band = |start: f32, sweep: f32, col: egui::Color32| {
                            let n = 96;
                            let ro = rad + th / 2.0;
                            let ri = (rad - th / 2.0).max(0.0);
                            for k in 0..n {
                                let a0 = (start + sweep * ((k as f32 - 0.4) / n as f32)).to_radians();
                                let a1 = (start + sweep * ((k as f32 + 1.4) / n as f32)).to_radians();
                                let quad = vec![
                                    c + egui::vec2(ro * a0.cos(), ro * a0.sin()),
                                    c + egui::vec2(ro * a1.cos(), ro * a1.sin()),
                                    c + egui::vec2(ri * a1.cos(), ri * a1.sin()),
                                    c + egui::vec2(ri * a0.cos(), ri * a0.sin()),
                                ];
                                painter.add(egui::Shape::convex_polygon(quad, col, egui::Stroke::NONE));
                            }
                        };
                        band(135.0, 270.0, c32a(&w.bg, egui::Color32::from_rgb(30, 36, 46), a));
                        if pct > 0.5 {
                            let sweep = 270.0 * (pct / 100.0).clamp(0.0, 1.0);
                            let c1 = c32a(&w.color, ACCENT, a);
                            let c2 = c32a(&w.gradient_color.clone().or_else(|| w.color.clone()), c32(&w.color, ACCENT), a);
                            if w.gradient.unwrap_or(false) {
                                let n = 48;
                                for s in 0..n {
                                    let t0 = s as f32 / n as f32;
                                    let t1 = (s + 1) as f32 / n as f32;
                                    band(135.0 + sweep * t0, sweep * (t1 - t0), lerp32(c1, c2, t0));
                                }
                            } else {
                                band(135.0, sweep, c1);
                            }
                            if round {
                                let a0 = 135.0f32.to_radians();
                                let a1 = (135.0 + sweep).to_radians();
                                painter.circle_filled(c + egui::vec2(rad * a0.cos(), rad * a0.sin()), th / 2.0, c1);
                                painter.circle_filled(c + egui::vec2(rad * a1.cos(), rad * a1.sin()), th / 2.0, if w.gradient.unwrap_or(false) { c2 } else { c1 });
                            }
                        }
                        let mut vs = w.value_size.unwrap_or((rad * 0.45).max(9.0));
                        let est = val.chars().count() as f32 * vs * 0.52;
                        if est > rad * 1.9 {
                            vs = (vs * rad * 1.9 / est).max(8.0);
                        }
                        let vcol = c32a(&w.value_color.clone().or_else(|| w.color.clone()), egui::Color32::WHITE, a);
                        let label = w
                            .label
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| match m {
                                "cpu" => "CPU".into(),
                                "cpu_temp" => "CPU TEMP".into(),
                                "gpu" => "GPU".into(),
                                "gpu_temp" => "GPU TEMP".into(),
                                "ram" | "ram_pct" => "RAM".into(),
                                "disk" | "disk_pct" => "DISK".into(),
                                _ => String::new(),
                            });
                        let ls = w.label_size.unwrap_or((rad * 0.22).max(8.0));
                        let lcol = c32a(&w.label_color, MUTED, a);
                        let gap = (ls * 0.18).max(2.0);
                        let show_value = w.show_value.unwrap_or(true);
                        let show_label = w.show_label.unwrap_or(true) && !label.is_empty();
                        match (show_value, show_label) {
                            (true, true) => {
                                let block = vs + gap + ls;
                                let top = c.y - block / 2.0;
                                painter.text(egui::pos2(c.x, top + vs / 2.0), egui::Align2::CENTER_CENTER, &val, egui::FontId::new(vs, fams[i].clone()), vcol);
                                painter.text(egui::pos2(c.x, top + vs + gap + ls / 2.0), egui::Align2::CENTER_CENTER, &label, egui::FontId::new(ls, fams[i].clone()), lcol);
                            }
                            (true, false) => {
                                painter.text(c, egui::Align2::CENTER_CENTER, &val, egui::FontId::new(vs, fams[i].clone()), vcol);
                            }
                            (false, true) => {
                                painter.text(c, egui::Align2::CENTER_CENTER, &label, egui::FontId::new(ls, fams[i].clone()), lcol);
                            }
                            _ => {}
                        }
                    }                    "graph" => {
                        let m = w.metric.as_deref().unwrap_or("cpu");
                        let a = w.opacity.unwrap_or(1.0);
                        painter.rect_filled(r, 0.0, c32a(&w.bg, egui::Color32::from_rgb(21, 26, 34), a));
                        if let Some(d) = self.hist.get(m) {
                            if d.len() > 1 {
                                let mut pts = Vec::new();
                                for (i2, v) in d.iter().enumerate() {
                                    let px = r.min.x + (i2 as f32 / (d.len() - 1) as f32) * r.width();
                                    let py = r.max.y - (v / 100.0).clamp(0.0, 1.0) * r.height();
                                    pts.push(egui::pos2(px, py));
                                }
                                painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5, c32a(&w.color, ACCENT, a))));
                            }
                        }
                        let tpos = w.title_pos.clone().unwrap_or_else(|| "tl".into());
                        let title = w.title.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| match m {
                            "cpu" => "CPU".into(),
                            "cpu_temp" => "CPU TEMP".into(),
                            "gpu" => "GPU".into(),
                            "gpu_temp" => "GPU TEMP".into(),
                            "ram" | "ram_pct" => "RAM".into(),
                            "disk" | "disk_pct" => "DISK".into(),
                            _ => String::new(),
                        });
                        let tsz = w.label_size.unwrap_or((w.h as f32 * 0.16).clamp(9.0, 16.0));
                        let tcol = c32a(&w.label_color.clone().or_else(|| w.color.clone()), MUTED, a);
                        let anchor = |p: &str| -> (egui::Pos2, egui::Align2) {
                            match p {
                                "tc" => (egui::pos2(r.center().x, r.min.y + 4.0), egui::Align2::CENTER_TOP),
                                "tr" => (egui::pos2(r.max.x - 6.0, r.min.y + 4.0), egui::Align2::RIGHT_TOP),
                                "bl" => (egui::pos2(r.min.x + 6.0, r.max.y - 4.0), egui::Align2::LEFT_BOTTOM),
                                "bc" => (egui::pos2(r.center().x, r.max.y - 4.0), egui::Align2::CENTER_BOTTOM),
                                "br" => (egui::pos2(r.max.x - 6.0, r.max.y - 4.0), egui::Align2::RIGHT_BOTTOM),
                                _ => (egui::pos2(r.min.x + 6.0, r.min.y + 4.0), egui::Align2::LEFT_TOP),
                            }
                        };
                        if tpos != "none" && !title.is_empty() {
                            let (p, al) = anchor(&tpos);
                            painter.text(p, al, &title, egui::FontId::new(tsz, fams[i].clone()), tcol);
                        }
                        if w.show_value.unwrap_or(true) {
                            let (_, pct) = val_of(&self.stats, m);
                            let vs = format!("{:.0}%", pct);
                            let vsz = w.value_size.unwrap_or(tsz);
                            let vcol = c32a(&w.value_color.clone().or_else(|| w.color.clone()), egui::Color32::WHITE, a);
                            let vp = if tpos.starts_with('b') { "tr" } else { "br" };
                            let (p, al) = anchor(vp);
                            painter.text(p, al, &vs, egui::FontId::new(vsz, fams[i].clone()), vcol);
                        }
                    }
                    "image" => {
                        if let Some(p) = &w.path {
                            if !self.img_tex.contains_key(p) {
                                if let Ok(im) = image::open(p) {
                                    let im = im.to_rgb8();
                                    let ci = egui::ColorImage::from_rgb([im.width() as usize, im.height() as usize], im.as_raw());
                                    self.img_tex.insert(p.clone(), ctx.load_texture(p.clone(), ci, egui::TextureOptions::LINEAR));
                                }
                            }
                            if let Some(t) = self.img_tex.get(p) {
                                let a = (w.opacity.unwrap_or(1.0) * 255.0) as u8;
                                painter.image(t.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::from_white_alpha(a));
                            }
                        }
                    }
                    _ => {}
                }
                
if self.sel == Some(i) {
                    painter.rect_stroke(r, 0.0, egui::Stroke::new(1.5, ACCENT));
                    painter.rect_filled(egui::Rect::from_center_size(r.max, egui::vec2(10.0, 10.0)), 1.0, ACCENT);
                }
            }

            // interactions
            if resp.clicked() {
                if let Some(p) = ptr {
                    for (i, w) in self.widgets.iter().enumerate().rev() {
                        if to_screen(self.bbox(w)).contains(p) {
                            self.sel = Some(i);
                            break;
                        }
                    }
                }
            }
            if resp.drag_started() {
                if let Some(p) = ptr {
                    let mut hit = None;
                    for (i, w) in self.widgets.iter().enumerate().rev() {
                        let r = to_screen(self.bbox(w));
                        if r.expand(4.0).contains(p) {
                            hit = Some(i);
                            break;
                        }
                    }
                    if let Some(i) = hit {
                        self.sel = Some(i);
                        let r = to_screen(self.bbox(&self.widgets[i]));
                        let resize = (p - r.max).length() < 14.0;
                        self.drag = Some((i, resize));
                    } else {
                        self.sel = None;
                    }
                }
            }
            if resp.dragged() {
                if let (Some((i, resize)), Some(_)) = (self.drag, ptr) {
                    let d = resp.drag_delta();
                    if let Some(w) = self.widgets.get_mut(i) {
                        if resize {
                            let shift = ui.input(|i| i.modifiers.shift);
                            let ratio = if w.h > 0 { w.w as f32 / w.h as f32 } else { 1.0 };
                            let nw = (w.w + d.x as i32).max(12);
                            w.w = nw;
                            w.h = if shift { (nw as f32 / ratio).max(12.0) as i32 } else { (w.h + d.y as i32).max(12) };
                        } else {
                            w.x += d.x as i32;
                            w.y += d.y as i32;
                        }
                        w.x = w.x.clamp(-200, 470);
                        w.y = w.y.clamp(-200, 470);
                    }
                }
            }
            if resp.drag_stopped() {
                self.drag = None;
            }
            panel_frame(&painter, rect);

            ui.add_space(14.0);
            if let Some(rend) = self.renderer.clone() {
                ui.vertical(|ui| {
                    self.elements_panel(ui, &rend, path, crop, is_video, fps);
                });
                return;
            }
            ui.vertical(|ui| {
                ui.set_width(390.0);
                ui.horizontal(|ui| {
                    ui.menu_button(egui::RichText::new("Add widget").size(13.0), |ui| {
                        for (label, k) in [
                            ("Text", "text"),
                            ("Metric", "metric"),
                            ("Bar", "bar"),
                            ("Ring", "ring"),
                            ("Graph", "graph"),
                            ("Clock", "clock"),
                            ("Image", "image"),
                            ("Rect", "rect"),
                            ("Music", "nowplaying"),
                            ("Weather", "weather"),
                            ("FPS", "fps"),
                            ("Spectrum", "spectrum"),
                            ("Lyrics", "lyrics"),
                            ("Cores", "cores"),
                            ("Network", "net"),
                        ] {
                            if ui.button(label).clicked() {
                                self.add(k);
                                ui.close_menu();
                            }
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, "Apply to LCD").clicked() {
                            self.apply(path, crop, is_video, fps);
                        }
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new(format!("{} widgets", self.widgets.len()))
                                .size(11.0)
                                .color(MUTED),
                        );
                    });
                });
                ui.separator();
                egui::ScrollArea::vertical().max_height(238.0).drag_to_scroll(false).show(ui, |ui| {
                    let labels: Vec<String> = (0..self.widgets.len())
                        .map(|i| {
                            let kind = {
                                let mut c = self.widgets[i].kind.chars();
                                match c.next() {
                                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                                    None => String::new(),
                                }
                            };
                            let detail = self.widgets[i]
                                .metric
                                .clone()
                                .or_else(|| self.widgets[i].text.clone())
                                .unwrap_or_default();
                            if detail.is_empty() {
                                kind
                            } else {
                                format!("{}  -  {}", kind, detail)
                            }
                        })
                        .collect();
                    let sel_now = self.sel;
                    let flash = self.list_flash;
                    let mut clicked: Option<usize> = None;
                    let mut drag_id: Option<usize> = None;
                    let mut rects: Vec<egui::Rect> = Vec::new();
                    let (_r, dropped) = ui.dnd_drop_zone::<usize, _>(
                        egui::Frame::none().fill(egui::Color32::TRANSPARENT),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for i in 0..labels.len() {
                                let inner = ui.dnd_drag_source(
                                    egui::Id::new(("wdrag", i)),
                                    i,
                                    |ui| {
                                        let (rect, response) = ui.allocate_exact_size(
                                            egui::vec2(ui.available_width(), 32.0),
                                            egui::Sense::click(),
                                        );
                                        let selected = sel_now == Some(i);
                                        let bg = if selected {
                                            RAISED
                                        } else if response.hovered() {
                                            egui::Color32::from_rgb(22, 26, 30)
                                        } else {
                                            egui::Color32::TRANSPARENT
                                        };
                                        let p = ui.painter();
                                        p.rect_filled(rect, 6.0, bg);
                                        if selected {
                                            p.rect_filled(
                                                egui::Rect::from_min_size(
                                                    rect.left_top() + egui::vec2(0.0, 6.0),
                                                    egui::vec2(2.0, 20.0),
                                                ),
                                                1.0,
                                                ACCENT,
                                            );
                                        }
                                        // grip
                                        let gx = rect.left() + 10.0;
                                        let gy = rect.center().y;
                                        for k in -1..=1 {
                                            p.line_segment(
                                                [
                                                    egui::pos2(gx, gy + k as f32 * 4.0),
                                                    egui::pos2(gx + 6.0, gy + k as f32 * 4.0),
                                                ],
                                                egui::Stroke::new(1.0, MUTED),
                                            );
                                        }
                                        // number
                                        p.text(
                                            egui::pos2(rect.left() + 24.0, rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            format!("{:>2}", i + 1),
                                            egui::FontId::monospace(11.0),
                                            MUTED,
                                        );
                                        p.text(
                                            egui::pos2(rect.left() + 46.0, rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            &labels[i],
                                            egui::FontId::proportional(12.5),
                                            if selected { TEXT } else { SUB },
                                        );
                                        if let Some((fi, at)) = flash {
                                            if fi == i && at.elapsed() < Duration::from_millis(900) {
                                                p.rect_stroke(
                                                    rect,
                                                    6.0,
                                                    egui::Stroke::new(1.0, ACCENT),
                                                );
                                            }
                                        }
                                        (rect, response)
                                    },
                                );
                                rects.push(inner.inner.0);
                                if inner.inner.1.clicked() {
                                    clicked = Some(i);
                                }
                                if ui.ctx().is_being_dragged(egui::Id::new(("wdrag", i))) {
                                    drag_id = Some(i);
                                }
                            }
                        },
                    );
                    if clicked.is_none() && ui.input(|i| i.pointer.primary_clicked()) {
                        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                            for (i, r) in rects.iter().enumerate() {
                                if r.contains(pos) {
                                    clicked = Some(i);
                                    break;
                                }
                            }
                        }
                    }
                    if let Some(c) = clicked {
                        self.sel = Some(c);
                    }
                    // insertion marker, snapped to the nearest gap between rows
                    if drag_id.is_some() {
                        if let Some(pos) = ui.input(|x| x.pointer.latest_pos()) {
                            if !rects.is_empty() {
                                let idx = rects
                                    .iter()
                                    .position(|r| pos.y < r.center().y)
                                    .unwrap_or(rects.len());
                                let y = if idx < rects.len() {
                                    rects[idx].top() - 1.0
                                } else {
                                    rects.last().map(|r| r.bottom() - 1.0).unwrap_or(0.0)
                                };
                                let x0 = rects[0].left();
                                let x1 = rects[0].right();
                                let p = ui.painter();
                                p.rect_filled(
                                    egui::Rect::from_min_max(
                                        egui::pos2(x0 - 4.0, y - 1.0),
                                        egui::pos2(x1 + 4.0, y + 1.0),
                                    ),
                                    1.0,
                                    ACCENT,
                                );
                                p.circle_filled(egui::pos2(x0 - 8.0, y), 3.0, ACCENT);
                            }
                        }
                    }
                    if let Some(src) = dropped {
                        let from = *src;
                        let to = if let Some(pos) = ui.input(|x| x.pointer.latest_pos()) {
                            let idx = rects
                                .iter()
                                .position(|r| pos.y < r.center().y)
                                .unwrap_or(rects.len());
                            if from < idx { idx - 1 } else { idx }
                        } else {
                            from
                        };
                        let to = to.min(self.widgets.len().saturating_sub(1));
                        if to != from {
                            let w = self.widgets.remove(from);
                            self.widgets.insert(to, w);
                            self.sel = Some(to);
                            self.list_flash = Some((to, Instant::now()));
                        }
                    }
                });
                ui.separator();

                if let Some(i) = self.sel {
                    if i < self.widgets.len() {
                        let kind = self.widgets[i].kind.clone();
                        let fonts = self.font_list.clone();
                        let accent = self.np_accent;
                        let w = &mut self.widgets[i];
                        egui::Grid::new("props").num_columns(2).show(ui, |ui| {
                            ui.label("x"); ui.add(egui::DragValue::new(&mut w.x)); ui.end_row();
                            ui.label("y"); ui.add(egui::DragValue::new(&mut w.y)); ui.end_row();
                            ui.label("w"); ui.add(egui::DragValue::new(&mut w.w).range(8..=480)); ui.end_row();
                            ui.label("h"); ui.add(egui::DragValue::new(&mut w.h).range(8..=480)); ui.end_row();
                            if matches!(kind.as_str(), "text" | "metric" | "clock") {
                                ui.label("size"); ui.add(egui::DragValue::new(&mut w.size).range(6.0..=120.0)); ui.end_row();
                            }
                            if matches!(kind.as_str(), "text" | "clock") {
                                ui.label("text"); ui.text_edit_singleline(w.text.get_or_insert_with(String::new)); ui.end_row();
                            }
                            if matches!(kind.as_str(), "clock") {
                                ui.label("format"); ui.text_edit_singleline(w.format.get_or_insert_with(String::new)); ui.end_row();
                            }
                            if matches!(kind.as_str(), "metric" | "bar" | "ring" | "graph") {
                                ui.label("metric");
                                let old_metric = w.metric.clone().unwrap_or_else(|| "cpu".into());
                                egui::ComboBox::from_id_salt("m")
                                    .selected_text(old_metric.clone())
                                    .show_ui(ui, |ui| {
                                        for m in ["cpu", "cpu_temp", "gpu", "gpu_temp", "gpu_power", "gpu_fan", "vram", "vram_pct", "ram", "ram_pct", "disk", "disk_pct", "uptime", "net_down", "net_up", "ping"] {
                                            ui.selectable_value(w.metric.get_or_insert_with(|| "cpu".into()), m.to_string(), m);
                                        }
                                    });
                                if w.metric.as_deref() != Some(old_metric.as_str()) {
                                    let cur = w.label.clone().unwrap_or_default();
                                    let auto = ["CPU", "GPU", "CPU TEMP", "GPU TEMP", "RAM", "DISK", ""];
                                    if auto.contains(&cur.as_str()) {
                                        w.label = Some(match w.metric.as_deref().unwrap_or("cpu") {
                                            "cpu" => "CPU",
                                            "cpu_temp" => "CPU TEMP",
                                            "gpu" => "GPU",
                                            "gpu_temp" => "GPU TEMP",
                                            "ram" | "ram_pct" => "RAM",
                                            "disk" | "disk_pct" => "DISK",
                                            _ => "UPTIME",
                                        }.to_string());
                                    }
                                }
                                ui.end_row();
                            }
                            if kind == "lyrics" {
                                ui.label("lines"); ui.add(egui::DragValue::new(w.lines.get_or_insert(3)).range(1..=8)); ui.end_row();
                                ui.label("active size"); ui.add(egui::DragValue::new(w.value_size.get_or_insert(26.0)).range(8.0..=72.0)); ui.end_row();
                                ui.label("other size"); ui.add(egui::DragValue::new(w.label_size.get_or_insert(18.0)).range(6.0..=48.0)); ui.end_row();
                                ui.label("fallback"); ui.text_edit_singleline(w.text.get_or_insert_with(|| "No lyrics".into())); ui.end_row();
                                color_row(ui, "highlight", &mut w.hl_bg, accent);
                                ui.label("highlight pad"); ui.add(egui::DragValue::new(w.hl_pad.get_or_insert(10)).range(0..=80)); ui.end_row();
                            }
                            if kind == "spectrum" {
                                ui.label("bars"); ui.add(egui::DragValue::new(w.bars.get_or_insert(32)).range(4..=64)); ui.end_row();
                                ui.label("style");
                                let mut st = w.style.clone().unwrap_or_else(|| "bars".into());
                                egui::ComboBox::from_id_salt("specst").selected_text(st.clone()).show_ui(ui, |ui| {
                                    ui.selectable_value(&mut st, "bars".to_string(), "Bars");
                                    ui.selectable_value(&mut st, "mirror".to_string(), "Mirror");
                                });
                                w.style = Some(st);
                                ui.end_row();
                                ui.label("gradient");
                                let mut g = w.gradient.unwrap_or(true);
                                if ui.checkbox(&mut g, "on").changed() { w.gradient = Some(g); }
                                ui.end_row();
                                color_row(ui, "to color", &mut w.gradient_color, accent);
                            }
                            if kind == "fps" {
                                ui.label("number size"); ui.add(egui::DragValue::new(w.value_size.get_or_insert(64.0)).range(10.0..=200.0)); ui.end_row();
                                ui.label("text size"); ui.add(egui::DragValue::new(w.label_size.get_or_insert(14.0)).range(6.0..=48.0)); ui.end_row();
                                ui.label("graph");
                                let mut g = w.show_graph.unwrap_or(true);
                                if ui.checkbox(&mut g, "on").changed() { w.show_graph = Some(g); }
                                ui.end_row();
                            }
                            if kind == "weather" {
                                ui.label("city");
                                ui.horizontal(|ui| {
                                    ui.add(egui::TextEdit::singleline(&mut self.wx_city).desired_width(100.0));
                                    if ui.button("Look up").clicked() {
                                        if let Some((lat, lon, name)) = weather::geocode(&self.wx_city) {
                                            let _ = weather::write_config(&app_dir(), &name, lat, lon, &self.wx_unit);
                                            self.wx_city = name.clone();
                                            self.status = format!("Weather: {name}");
                                        } else {
                                            self.status = "City not found".into();
                                        }
                                    }
                                });
                                ui.end_row();
                                ui.label("unit");
                                let before = self.wx_unit.clone();
                                egui::ComboBox::from_id_salt("wxu").selected_text(before.clone()).show_ui(ui, |ui| {
                                    ui.selectable_value(&mut self.wx_unit, "C".to_string(), "Celsius");
                                    ui.selectable_value(&mut self.wx_unit, "F".to_string(), "Fahrenheit");
                                });
                                if self.wx_unit != before {
                                    if let Some((lat, lon, _, _)) = weather::read_config(&app_dir()) {
                                        let _ = weather::write_config(&app_dir(), &self.wx_city, lat, lon, &self.wx_unit);
                                    }
                                }
                                ui.end_row();
                                ui.label("days"); ui.add(egui::DragValue::new(w.days.get_or_insert(3)).range(0..=3)); ui.end_row();
                                ui.label("temp size"); ui.add(egui::DragValue::new(w.value_size.get_or_insert(56.0)).range(8.0..=120.0)); ui.end_row();
                                ui.label("text size"); ui.add(egui::DragValue::new(w.label_size.get_or_insert(16.0)).range(6.0..=48.0)); ui.end_row();
                                ui.label("hum/wind");
                                let mut ex = w.show_value.unwrap_or(false);
                                if ui.checkbox(&mut ex, "on").changed() { w.show_value = Some(ex); }
                                ui.end_row();
                            }
                            if kind == "nowplaying" {
                                ui.label("fallback"); ui.text_edit_singleline(w.text.get_or_insert_with(|| "Nothing playing".into())); ui.end_row();
                                ui.label("title size"); ui.add(egui::DragValue::new(w.value_size.get_or_insert(24.0)).range(8.0..=72.0)); ui.end_row();
                                ui.label("artist size"); ui.add(egui::DragValue::new(w.label_size.get_or_insert(15.0)).range(6.0..=48.0)); ui.end_row();
                                ui.label("art size"); ui.add(egui::DragValue::new(w.art_size.get_or_insert(150)).range(0..=480)); ui.end_row();
                                for (lbl, field) in [("cover", 0), ("artist", 1), ("progress", 2)] {
                                    let mut v = match field {
                                        0 => w.show_art.unwrap_or(true),
                                        1 => w.show_artist.unwrap_or(true),
                                        _ => w.show_progress.unwrap_or(true),
                                    };
                                    ui.label(lbl);
                                    if ui.checkbox(&mut v, "on").changed() {
                                        match field {
                                            0 => w.show_art = Some(v),
                                            1 => w.show_artist = Some(v),
                                            _ => w.show_progress = Some(v),
                                        }
                                    }
                                    ui.end_row();
                                }
                            }
                            color_row(ui, "color", &mut w.color, accent);
                            if matches!(kind.as_str(), "bar" | "ring" | "graph" | "nowplaying") {
                                color_row(ui, "bg", &mut w.bg, accent);
                            }
                            if matches!(kind.as_str(), "bar" | "rect" | "ring") {
                                ui.label(if kind == "ring" { "corner" } else { "radius" });
                                ui.add(egui::DragValue::new(w.radius.get_or_insert(if kind == "ring" { 1 } else { 0 })).range(0..=60));
                                ui.end_row();
                            }
                            if matches!(kind.as_str(), "bar" | "ring") {
                                ui.label("gradient");
                                let mut g = w.gradient.unwrap_or(false);
                                if ui.checkbox(&mut g, "on").changed() {
                                    w.gradient = Some(g);
                                }
                                ui.end_row();
                                if w.gradient.unwrap_or(false) {
                                    color_row(ui, "to color", &mut w.gradient_color, accent);
                                }
                            }
                            if matches!(kind.as_str(), "ring" | "graph") {
                                color_row(ui, "value col", &mut w.value_color, accent);
                                color_row(ui, "label col", &mut w.label_color, accent);
                            }
                            if matches!(kind.as_str(), "ring" | "graph") {
                                ui.label("value sz");
                                ui.add(egui::DragValue::new(w.value_size.get_or_insert(18.0)).range(6.0..=80.0));
                                ui.end_row();
                                ui.label("label sz");
                                ui.add(egui::DragValue::new(w.label_size.get_or_insert(12.0)).range(6.0..=40.0));
                                ui.end_row();
                            }
                            if kind == "ring" {
                                ui.label("thick"); ui.add(egui::DragValue::new(w.thickness.get_or_insert(12)).range(2..=40)); ui.end_row();
                                ui.label("label"); ui.text_edit_singleline(w.label.get_or_insert_with(String::new)); ui.end_row();
                            }
                            ui.label("font");
                            let cur = w
                                .font
                                .as_deref()
                                .map(|p| std::path::Path::new(p).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string()))
                                .unwrap_or_else(|| "default".into());
                            egui::ComboBox::from_id_salt("font")
                                .selected_text(cur)
                                .width(220.0)
                                .show_ui(ui, |ui| {
                                    egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                                        if ui.selectable_label(w.font.is_none(), "(default)").clicked() {
                                            w.font = None;
                                        }
                                        for (name, path) in &fonts {
                                            if ui.selectable_label(w.font.as_deref() == Some(path.as_str()), name).clicked() {
                                                w.font = Some(path.clone());
                                            }
                                        }
                                    });
                                });
                            ui.end_row();
                            ui.label("style");
                            ui.horizontal(|ui| {
                                let mut b = w.bold.unwrap_or(false);
                                if ui.checkbox(&mut b, "B").changed() { w.bold = Some(b); }
                                let mut it = w.italic.unwrap_or(false);
                                if ui.checkbox(&mut it, "I").changed() { w.italic = Some(it); }
                                let mut un = w.underline.unwrap_or(false);
                                if ui.checkbox(&mut un, "U").changed() { w.underline = Some(un); }
                            });
                            ui.end_row();
                            ui.label("opacity");
                            ui.add(egui::Slider::new(w.opacity.get_or_insert(1.0), 0.0..=1.0));
                            ui.end_row();
                            if kind == "graph" {
                                ui.label("title"); ui.text_edit_singleline(w.title.get_or_insert_with(String::new)); ui.end_row();
                                ui.label("title pos");
                                egui::ComboBox::from_id_salt("tpos")
                                    .selected_text(w.title_pos.clone().unwrap_or_else(|| "tl".into()))
                                    .show_ui(ui, |ui| {
                                        for p in ["none", "tl", "tc", "tr", "bl", "bc", "br"] {
                                            ui.selectable_value(w.title_pos.get_or_insert_with(|| "tl".into()), p.to_string(), p);
                                        }
                                    });
                                ui.end_row();
                                ui.label("value");
                                let mut sv = w.show_value.unwrap_or(true);
                                if ui.checkbox(&mut sv, "show %").changed() { w.show_value = Some(sv); }
                                ui.end_row();
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui.button("Up Front").clicked() && i + 1 < self.widgets.len() {
                                self.widgets.swap(i, i + 1);
                                self.sel = Some(i + 1);
                            }
                            if ui.button("Down Back").clicked() && i > 0 {
                                self.widgets.swap(i, i - 1);
                                self.sel = Some(i - 1);
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui.button("Duplicate").clicked() {
                                let mut c = self.widgets[i].clone();
                                c.x += 12; c.y += 12;
                                self.widgets.push(c);
                                self.sel = Some(self.widgets.len() - 1);
                            }
                            if ui.button("Delete").clicked() {
                                self.widgets.remove(i);
                                self.sel = None;
                            }
                        });
                    }
                }

                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Background dim").size(11.0).color(MUTED));
                    ui.add(egui::Slider::new(&mut self.scrim, 0.0..=0.9).show_value(true));
                });
                ui.add_space(10.0);
                if ui
                    .checkbox(
                        &mut self.album,
                        egui::RichText::new("Tint accents from cover art").size(12.0),
                    )
                    .changed()
                {
                    // recolours saturated accents to the cover hue
                }
                ui.horizontal(|ui| {
                    ui.add_space(20.0);
                    match self.np_accent {
                        Some(a) => {
                            let (r, _) = ui.allocate_exact_size(
                                egui::vec2(12.0, 12.0),
                                egui::Sense::hover(),
                            );
                            ui.painter().rect_filled(r, 2.0, a);
                            ui.label(
                                egui::RichText::new(format!(
                                    "#{:02X}{:02X}{:02X}",
                                    a.r(),
                                    a.g(),
                                    a.b()
                                ))
                                .size(10.0)
                                .family(egui::FontFamily::Monospace)
                                .color(SUB),
                            );
                        }
                        None => {
                            ui.label(
                                egui::RichText::new("play a track with cover art to pick a hue")
                                    .size(10.0)
                                    .color(MUTED),
                            );
                        }
                    }
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Theme").size(11.0).color(MUTED));
                    ui.add(egui::TextEdit::singleline(&mut self.theme_name).desired_width(130.0));
                    if ghost_button(ui, "Save").clicked() {
                        self.save();
                    }
                });
                if !self.status.is_empty() {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(&self.status).size(11.0).color(MUTED));
                }
                ui.add_space(6.0);
                ui.label(egui::RichText::new("Drag a layer by its grip · drag the canvas to move · corner handle resizes").size(11.0).color(MUTED));
            });
        });
    }
}

fn preview_bg(src: &RgbImage, crop: Option<Crop>) -> RgbImage {
    use image::imageops::{crop_imm, overlay, resize, FilterType};
    match crop {
        Some(c) if c.size >= 8 => {
            let x = c.x.min(src.width().saturating_sub(1));
            let y = c.y.min(src.height().saturating_sub(1));
            let s = c.size.min(src.width() - x).min(src.height() - y).max(1);
            resize(&crop_imm(src, x, y, s, s).to_image(), 480, 480, FilterType::Lanczos3)
        }
        _ => {
            let scale = (480.0 / src.width() as f64).min(480.0 / src.height() as f64);
            let w = (src.width() as f64 * scale).round().max(1.0) as u32;
            let h = (src.height() as f64 * scale).round().max(1.0) as u32;
            let scaled = resize(src, w, h, FilterType::Lanczos3);
            let mut out = RgbImage::from_pixel(480, 480, image::Rgb([0, 0, 0]));
            overlay(&mut out, &scaled, ((480 - w) / 2) as i64, ((480 - h) / 2) as i64);
            out
        }
    }
}

fn fmt_time(s: f64) -> String {
    let v = s.max(0.0) as u64;
    format!("{}:{:02}", v / 60, v % 60)
}

fn wx_icon_gui(p: &egui::Painter, cx: f32, cy: f32, s: f32, code: i32, night: bool) {
    let k = weather::kind(code);
    let sun = if night {
        egui::Color32::from_rgb(205, 216, 238)
    } else {
        egui::Color32::from_rgb(255, 200, 61)
    };
    let cloud = egui::Color32::from_rgb(201, 212, 224);
    let rain = egui::Color32::from_rgb(78, 168, 255);
    let snow = egui::Color32::from_rgb(232, 244, 255);
    let bolt = egui::Color32::from_rgb(255, 211, 78);
    let circle = |c: egui::Pos2, r: f32, col: egui::Color32| p.circle_filled(c, r.max(1.0), col);
    let cloud_at = |cx: f32, cy: f32, w: f32, col: egui::Color32| {
        let r = w * 0.21;
        let by = cy + w * 0.05;
        circle(egui::pos2(cx - r, by), r, col);
        circle(egui::pos2(cx + r, by), r, col);
        circle(egui::pos2(cx, by - r * 0.5), r * 1.33, col);
        p.rect_filled(
            egui::Rect::from_min_max(egui::pos2(cx - r, by), egui::pos2(cx + r, by + r)),
            0.0,
            col,
        );
    };
    let sun_at = |cx: f32, cy: f32, s: f32, col: egui::Color32| {
        circle(egui::pos2(cx, cy), s * 0.28, col);
        for i in 0..8 {
            let a = i as f32 * std::f32::consts::PI / 4.0;
            p.line_segment(
                [
                    egui::pos2(cx + a.cos() * s * 0.38, cy + a.sin() * s * 0.38),
                    egui::pos2(cx + a.cos() * s * 0.50, cy + a.sin() * s * 0.50),
                ],
                egui::Stroke::new((s * 0.06).max(1.0), col),
            );
        }
    };
    if night && k <= 2 {
        circle(egui::pos2(cx, cy), s * 0.24, sun);
        for (dx, dy, r) in [(-0.36f32, -0.30f32, 0.07f32), (0.30, -0.26, 0.05), (0.26, 0.32, 0.055)] {
            circle(egui::pos2(cx + dx * s, cy + dy * s), r * s, sun);
        }
        return;
    }
    match k {
        0 => sun_at(cx, cy, s, sun),
        1 => {
            sun_at(cx - s * 0.16, cy - s * 0.16, s * 0.75, sun);
            cloud_at(cx + s * 0.12, cy + s * 0.20, s * 0.60, cloud);
        }
        2 => {
            sun_at(cx - s * 0.20, cy - s * 0.25, s * 0.50, sun);
            cloud_at(cx + s * 0.10, cy + s * 0.16, s * 0.80, cloud);
        }
        3 => cloud_at(cx, cy, s, cloud),
        4 => {
            cloud_at(cx, cy - s * 0.12, s, cloud);
            for i in 0..3 {
                let y = cy + s * 0.25 + i as f32 * s / 7.0;
                p.line_segment(
                    [egui::pos2(cx - s / 3.0, y), egui::pos2(cx + s / 3.0, y)],
                    egui::Stroke::new((s * 0.05).max(1.0), egui::Color32::from_rgb(150, 165, 180)),
                );
            }
        }
        5 | 6 => {
            cloud_at(cx, cy - s * 0.12, s, cloud);
            for i in 0..3 {
                let x0 = cx - s * 0.25 + i as f32 * s * 0.25;
                let y0 = cy + s * 0.20;
                p.line_segment(
                    [egui::pos2(x0, y0), egui::pos2(x0 - s / 14.0, y0 + s / 6.0)],
                    egui::Stroke::new((s * 0.05).max(1.0), rain),
                );
            }
        }
        7 => {
            cloud_at(cx, cy - s * 0.12, s, cloud);
            for i in 0..3 {
                circle(egui::pos2(cx - s * 0.25 + i as f32 * s * 0.25, cy + s * 0.25), s * 0.055, snow);
            }
        }
        _ => {
            cloud_at(cx, cy - s * 0.12, s, cloud);
            let b = egui::pos2(cx, cy + s * 0.20);
            let pts = vec![
                egui::pos2(b.x, b.y - s * 0.18),
                egui::pos2(b.x - s * 0.14, b.y + s * 0.10),
                egui::pos2(b.x - s * 0.02, b.y + s * 0.10),
                egui::pos2(b.x - s * 0.08, b.y + s * 0.28),
                egui::pos2(b.x + s * 0.16, b.y - s * 0.04),
                egui::pos2(b.x + s * 0.02, b.y - s * 0.04),
            ];
            p.add(egui::Shape::convex_polygon(pts, bolt, egui::Stroke::NONE));
        }
    }
}

/// Same heuristic as the daemon: the average of saturated, mid-bright pixels.
fn album_accent_rgb(img: &RgbImage) -> egui::Color32 {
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
        return egui::Color32::from_rgb(79, 191, 143);
    }
    egui::Color32::from_rgb((r / n) as u8, (g / n) as u8, (b / n) as u8)
}

/// Resolve symbolic `album` colours before painting so the preview matches the panel.
fn tint_widget(w: &W, accent: egui::Color32) -> W {
    let hex = format!("#{:02X}{:02X}{:02X}", accent.r(), accent.g(), accent.b());
    let (hue, asat, _) = rgb_hue(accent.r(), accent.g(), accent.b());
    let sat_floor = (asat * 0.9).max(0.4);
    let mut c = w.clone();
    let fix = |o: &mut Option<String>| match o.as_deref() {
        Some("album") => *o = Some(hex.clone()),
        Some(v) => {
            if let Some(nh) = tune_hex_to_hue(v, hue, sat_floor) {
                *o = Some(nh);
            }
        }
        None => {}
    };
    fix(&mut c.color);
    fix(&mut c.bg);
    fix(&mut c.label_color);
    fix(&mut c.value_color);
    fix(&mut c.gradient_color);
    c
}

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

fn paint_widgets(
    painter: &egui::Painter,
    rect: egui::Rect,
    widgets: &[W],
    accent: Option<egui::Color32>,
    stats: &serde_json::Value,
    hist: &HashMap<String, VecDeque<f32>>,
    np: &serde_json::Value,
    wx: &serde_json::Value,
    fpsv: &serde_json::Value,
    specv: &serde_json::Value,
    lyrv: &serde_json::Value,
) {
    let s = rect.width() / 480.0;
    let m = |x: i32, y: i32, w: i32, h: i32| {
        egui::Rect::from_min_size(
            rect.min + egui::vec2(x as f32 * s, y as f32 * s),
            egui::vec2(w.max(4) as f32 * s, h.max(4) as f32 * s),
        )
    };
    for w0 in widgets {
        let tinted;
        let w: &W = match accent {
            Some(a) => {
                tinted = tint_widget(w0, a);
                &tinted
            }
            None => w0,
        };
        let rr = m(w.x, w.y, w.w, w.h);
        let op = w.opacity.unwrap_or(1.0);
        let fsz = (w.h as f32 * 0.72 * s).max(6.0);
        match w.kind.as_str() {
            "text" | "clock" | "date" | "metric" => {
                let txt = match w.kind.as_str() {
                    "clock" => {
                        let f = w.format.clone().unwrap_or_else(|| "%H:%M".into());
                        chrono::Local::now().format(&f).to_string()
                    }
                    "date" => {
                        let f = w.format.clone().unwrap_or_else(|| "%a %d %b".into());
                        chrono::Local::now().format(&f).to_string()
                    }
                    "metric" => val_of(stats, w.metric.as_deref().unwrap_or("cpu")).0,
                    _ => w.text.clone().unwrap_or_default(),
                };
                painter.text(rr.min, egui::Align2::LEFT_TOP, txt, egui::FontId::proportional(fsz), c32a(&w.color, egui::Color32::WHITE, op));
            }
            "cores" => {
                let cores: Vec<f32> = stats
                    .get("cores")
                    .and_then(|x| x.as_array())
                    .map(|arr| arr.iter().filter_map(|v| v.as_f64()).map(|v| v as f32).collect())
                    .unwrap_or_default();
                let n = cores.len().max(1);
                let cols = w.bars.unwrap_or(4).clamp(1, 8) as usize;
                let rows = (n + cols - 1) / cols;
                let gap = 3.0 * s;
                let cw = (rr.width() - gap * (cols as f32 - 1.0)).max(1.0) / cols as f32;
                let ch = (rr.height() - gap * (rows as f32 - 1.0)).max(1.0) / rows as f32;
                let tcol = c32a(&w.bg, egui::Color32::from_rgb(27, 33, 38), op);
                let fcol = c32a(&w.color, ACCENT, op);
                for (i, v) in cores.iter().enumerate().take(cols * rows) {
                    let cx = (i % cols) as f32;
                    let cy = (i / cols) as f32;
                    let x0 = rr.min.x + cx * (cw + gap);
                    let y0 = rr.min.y + cy * (ch + gap);
                    painter.rect_filled(egui::Rect::from_min_size(egui::pos2(x0, y0), egui::vec2(cw, ch)), 2.0 * s, tcol);
                    let fh = (v.clamp(0.0, 100.0) / 100.0 * ch).max(0.0);
                    if fh > 0.5 {
                        let col = if *v >= 85.0 {
                            egui::Color32::from_rgb(216, 166, 87)
                        } else {
                            fcol
                        };
                        painter.rect_filled(
                            egui::Rect::from_min_max(egui::pos2(x0, y0 + ch - fh), egui::pos2(x0 + cw, y0 + ch)),
                            2.0 * s,
                            col,
                        );
                    }
                }
            }
            "net" => {
                let tcol = c32a(&w.color, egui::Color32::WHITE, op);
                let lcol = c32a(&w.label_color.clone().or_else(|| w.color.clone()), MUTED, op);
                let down = stats.get("net_down").and_then(|x| x.as_f64()).unwrap_or(0.0);
                let up = stats.get("net_up").and_then(|x| x.as_f64()).unwrap_or(0.0);
                let ping = stats.get("ping").and_then(|x| x.as_i64()).unwrap_or(0);
                let sz = (w.value_size.unwrap_or(22.0) * s).max(8.0);
                let lsz = (w.label_size.unwrap_or(11.0) * s).max(6.0);
                painter.text(
                    rr.min + egui::vec2(4.0 * s, 2.0 * s),
                    egui::Align2::LEFT_TOP,
                    format!("\u{2193} {:.1} MB/s", down),
                    egui::FontId::proportional(sz),
                    tcol,
                );
                painter.text(
                    rr.min + egui::vec2(4.0 * s, 2.0 * s + sz * 0.95),
                    egui::Align2::LEFT_TOP,
                    format!("\u{2191} {:.1} MB/s", up),
                    egui::FontId::proportional(sz),
                    tcol,
                );
                if ping > 0 {
                    painter.text(
                        rr.right_bottom() + egui::vec2(-4.0 * s, -2.0 * s),
                        egui::Align2::RIGHT_BOTTOM,
                        format!("{ping} ms"),
                        egui::FontId::proportional(lsz),
                        lcol,
                    );
                }
            }
            "lyrics" => {
                let n = w.lines.unwrap_or(3).clamp(1, 8) as usize;
                let lines: Vec<(f64, String)> = lyrv
                    .get("lines")
                    .and_then(|x| x.as_array())
                    .map(|arr| {
                        arr.iter()
                            .map(|l| {
                                (
                                    l.get("t").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                    l.get("rom")
                                        .and_then(|x| x.as_str())
                                        .filter(|s| !s.is_empty())
                                        .or_else(|| l.get("text").and_then(|x| x.as_str()))
                                        .unwrap_or("")
                                        .to_string(),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let pos = np.get("pos").and_then(|x| x.as_f64()).unwrap_or(0.0);
                let tcol = c32a(&w.color, egui::Color32::WHITE, op);
                let lcol = c32a(&w.label_color.clone().or_else(|| w.color.clone()), MUTED, op);
                let asz = (w.value_size.unwrap_or(26.0) * s).max(7.0);
                let isz = (w.label_size.unwrap_or(18.0) * s).max(6.0);
                let gap = (asz * 0.30).max(2.0);
                let pc = painter.with_clip_rect(rr);
                if lines.is_empty() {
                    pc.text(rr.center(), egui::Align2::CENTER_CENTER, w.text.clone().unwrap_or_else(|| "No lyrics".into()), egui::FontId::proportional(isz), lcol);
                } else {
                    let mut cur = 0usize;
                    for (k, (t, _)) in lines.iter().enumerate() {
                        if *t <= pos + 0.05 {
                            cur = k;
                        } else {
                            break;
                        }
                    }
                    let before = n.saturating_sub(1) / 2;
                    let synced = lines.first().map(|l| l.0 >= 0.0).unwrap_or(false);
                    let start = if synced { cur.saturating_sub(before) } else { 0 };
                    let end = (start + n).min(lines.len());
                    let mut yy = rr.center().y - asz / 2.0 - (cur.saturating_sub(start)) as f32 * (isz + gap);
                    for li in start..end {
                        let active = synced && li == cur;
                        let sz = if active { asz } else { isz };
                        let col = if active { tcol } else { lcol };
                        let galley = pc.layout_no_wrap(lines[li].1.clone(), egui::FontId::proportional(sz), col);
                        let tw = galley.size().x;
                        if active {
                            let padx = w.hl_pad.unwrap_or(10).clamp(0, 80) as f32 * s;
                            let pady = (padx / 3.0).max(1.0);
                            let bgc = c32a(&w.hl_bg, egui::Color32::from_black_alpha(176), 1.0);
                            let pr = egui::Rect::from_center_size(
                                egui::pos2(rr.center().x, yy + sz / 2.0),
                                egui::vec2(tw + padx * 2.0, sz + pady * 2.0),
                            );
                            pc.rect_filled(pr, egui::Rounding::same((sz / 2.0 + pady).max(2.0)), bgc);
                        }
                        pc.galley(egui::pos2(rr.center().x - tw / 2.0, yy), galley, col);
                        yy += sz + gap;
                    }
                }
            }
            "spectrum" => {
                let bands: Vec<f32> = specv
                    .get("bands")
                    .and_then(|x| x.as_array())
                    .map(|arr| arr.iter().filter_map(|v| v.as_f64()).map(|v| v as f32).collect())
                    .unwrap_or_default();
                let n = w.bars.unwrap_or(32).clamp(4, 64) as usize;
                let mirror = w.style.as_deref() == Some("mirror");
                let c1 = c32a(&w.color, ACCENT, op);
                let c2 = c32a(&w.gradient_color.clone().or_else(|| w.color.clone()), ACCENT, op);
                let src_n = bands.len().max(1);
                let gap = if rr.width() / n as f32 >= 6.0 * s { 1.0 * s } else { 0.0 };
                let bw = (rr.width() / n as f32 - gap).max(1.0);
                let grad = w.gradient.unwrap_or(true);
                for i in 0..n {
                    let bi = (i * src_n / n).min(src_n - 1);
                    let v = bands.get(bi).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                    let bx = rr.min.x + i as f32 * (bw + gap);
                    if bx >= rr.max.x {
                        break;
                    }
                    let bh = (v * rr.height()).max(1.0);
                    let (top, bot) = if mirror {
                        let cy = rr.center().y;
                        (cy - bh / 2.0, cy + bh / 2.0)
                    } else {
                        (rr.max.y - bh, rr.max.y)
                    };
                    let bar = egui::Rect::from_min_max(
                        egui::pos2(bx, top),
                        egui::pos2((bx + bw).min(rr.max.x), bot),
                    );
                    if grad {
                        let mut mesh = egui::Mesh::default();
                        let base = mesh.vertices.len() as u32;
                        mesh.colored_vertex(bar.left_bottom(), c1);
                        mesh.colored_vertex(bar.right_bottom(), c1);
                        mesh.colored_vertex(bar.right_top(), c2);
                        mesh.colored_vertex(bar.left_top(), c2);
                        mesh.add_triangle(base, base + 1, base + 2);
                        mesh.add_triangle(base, base + 2, base + 3);
                        painter.add(egui::Shape::mesh(mesh));
                    } else {
                        painter.rect_filled(bar, 0.0, c1);
                    }
                }
            }
            "fps" => {
                let shown = fpsv.get("fps").and_then(|x| x.as_f64()).unwrap_or(0.0);
                let name = fpsv.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let hist: Vec<f32> = fpsv
                    .get("hist")
                    .and_then(|x| x.as_array())
                    .map(|a| a.iter().filter_map(|v| v.as_f64()).map(|v| v as f32).collect())
                    .unwrap_or_default();
                let tcol = c32a(&w.color, ACCENT, op);
                let lcol = c32a(&w.label_color.clone().or_else(|| w.color.clone()), MUTED, op);
                let big = (w.value_size.unwrap_or(64.0) * s).max(9.0);
                let lsz = (w.label_size.unwrap_or(14.0) * s).max(6.0);
                let num = if shown > 0.0 { format!("{shown:.0}") } else { "--".to_string() };
                let nw = painter
                    .layout_no_wrap(num.clone(), egui::FontId::proportional(big), tcol)
                    .size()
                    .x;
                painter.text(
                    rr.min + egui::vec2(4.0 * s, 1.0 * s),
                    egui::Align2::LEFT_TOP,
                    &num,
                    egui::FontId::proportional(big),
                    tcol,
                );
                painter.text(
                    egui::pos2(rr.min.x + 6.0 * s + nw, rr.min.y + big - lsz - 2.0 * s),
                    egui::Align2::LEFT_TOP,
                    "FPS",
                    egui::FontId::proportional(lsz),
                    lcol,
                );
                if !name.is_empty() {
                    painter.text(
                        rr.min + egui::vec2(4.0 * s, big + 1.0 * s),
                        egui::Align2::LEFT_TOP,
                        name,
                        egui::FontId::proportional(lsz * 0.92),
                        lcol,
                    );
                }
                if w.show_graph.unwrap_or(true) && hist.len() > 1 && rr.height() > 56.0 * s {
                    let g = rr.height() * 0.30;
                    let top = rr.max.y - g;
                    let maxv = hist.iter().cloned().fold(60.0f32, f32::max);
                    let n = hist.len();
                    let mut pts = Vec::new();
                    for (k, v) in hist.iter().enumerate() {
                        pts.push(egui::pos2(
                            rr.min.x + k as f32 / (n - 1) as f32 * rr.width(),
                            top + g - (v / maxv).clamp(0.0, 1.0) * g,
                        ));
                    }
                    painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5 * s, tcol)));
                }
            }
            "weather" => {
                let code = wx.get("code").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                let night = wx.get("night").and_then(|x| x.as_bool()).unwrap_or(false);
                let unit = wx.get("unit").and_then(|x| x.as_str()).unwrap_or("C").to_string();
                let temp = wx.get("temp").and_then(|x| x.as_f64());
                let tf = temp.map(|t| if unit == "F" { t * 9.0 / 5.0 + 32.0 } else { t });
                let city = wx.get("city").and_then(|x| x.as_str()).unwrap_or("");
                let hum = wx.get("hum").and_then(|x| x.as_i64()).unwrap_or(0);
                let wind = wx.get("wind").and_then(|x| x.as_f64()).unwrap_or(0.0);
                let days_arr: Vec<(i32, f64, f64)> = wx
                    .get("days")
                    .and_then(|x| x.as_array())
                    .map(|arr| {
                        arr.iter()
                            .map(|d| {
                                (
                                    d.get("code").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
                                    d.get("hi").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                    d.get("lo").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let days_on = w.days.unwrap_or(3).clamp(0, 3) as usize;
                let show_days = days_on > 0 && rr.height() >= 104.0 * s && !days_arr.is_empty();
                let reserve = if show_days { (rr.height() * 0.34).max(34.0 * s) } else { 0.0 };
                let icon_s = ((rr.height() - reserve) * 0.60)
                    .min(rr.width() * 0.34)
                    .clamp(18.0 * s, 96.0 * s);
                wx_icon_gui(
                    painter,
                    rr.min.x + icon_s / 2.0 + 4.0 * s,
                    rr.min.y + icon_s / 2.0 + 4.0 * s,
                    icon_s,
                    code,
                    night,
                );
                let tx = rr.min.x + icon_s + 12.0 * s;
                let tsz = (w.value_size.unwrap_or(56.0) * s).max(10.0);
                let lsz = (w.label_size.unwrap_or(16.0) * s).max(7.0);
                let tcol = c32a(&w.color, egui::Color32::WHITE, op);
                let lcol = c32a(&w.label_color.clone().or_else(|| w.color.clone()), MUTED, op);
                let temp_s = match tf {
                    Some(t) => format!("{t:.0}\u{00b0}"),
                    None => "--\u{00b0}".to_string(),
                };
                painter.text(
                    egui::pos2(tx, rr.min.y + 2.0 * s),
                    egui::Align2::LEFT_TOP,
                    temp_s,
                    egui::FontId::proportional(tsz),
                    tcol,
                );
                let cond = if tf.is_some() {
                    weather::label(code).to_string()
                } else {
                    "Set a city".to_string()
                };
                painter.text(
                    egui::pos2(tx, rr.min.y + tsz + 3.0 * s),
                    egui::Align2::LEFT_TOP,
                    cond,
                    egui::FontId::proportional(lsz),
                    lcol,
                );
                if !city.is_empty() {
                    painter.text(
                        egui::pos2(tx, rr.min.y + tsz + lsz + 5.0 * s),
                        egui::Align2::LEFT_TOP,
                        city,
                        egui::FontId::proportional(lsz * 0.92),
                        lcol,
                    );
                }
                if w.show_value.unwrap_or(false) && tf.is_some() {
                    painter.text(
                        egui::pos2(tx, rr.min.y + tsz + lsz * 2.0 + 7.0 * s),
                        egui::Align2::LEFT_TOP,
                        format!("{hum}% \u{2022} {wind:.0} km/h"),
                        egui::FontId::proportional(lsz * 0.85),
                        lcol,
                    );
                }
                if show_days {
                    let n = days_on.min(days_arr.len());
                    let top = rr.max.y - reserve;
                    let cw = rr.width() / n.max(1) as f32;
                    for (di, (dcode, dhi, dlo)) in days_arr.iter().take(n).enumerate() {
                        let cx = rr.min.x + cw * di as f32 + cw / 2.0;
                        let isz = (reserve * 0.62).min(cw * 0.55);
                        wx_icon_gui(painter, cx, top + isz / 2.0 + 2.0 * s, isz, *dcode, false);
                        let hi = if unit == "F" { dhi * 9.0 / 5.0 + 32.0 } else { *dhi };
                        let lo = if unit == "F" { dlo * 9.0 / 5.0 + 32.0 } else { *dlo };
                        painter.text(
                            egui::pos2(cx, top + isz + 3.0 * s),
                            egui::Align2::CENTER_TOP,
                            format!("{hi:.0}\u{00b0}/{lo:.0}\u{00b0}"),
                            egui::FontId::proportional((reserve * 0.22).clamp(7.0 * s, 16.0 * s)),
                            tcol,
                        );
                    }
                }
            }
            "nowplaying" => {
                let art_on = w.show_art.unwrap_or(true);
                let art_s = if art_on {
                    match w.art_size.unwrap_or(0) {
                        n if n > 0 => (n as f32 * s).min(rr.height()),
                        _ => rr.height(),
                    }
                } else {
                    0.0
                };
                let gap = if art_on { 8.0 * s } else { 0.0 };
                if art_on {
                    let ar = egui::Rect::from_min_size(rr.min, egui::vec2(art_s, art_s));
                    painter.rect_filled(ar, egui::Rounding::same(w.radius.unwrap_or(0) as f32 * s), c32a(&w.bg, egui::Color32::from_rgb(30, 36, 46), op));
                }
                let title = np
                    .get("title")
                    .and_then(|x| x.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Nothing playing");
                let artist = np.get("artist").and_then(|x| x.as_str()).unwrap_or("");
                let len = np.get("len").and_then(|x| x.as_f64()).unwrap_or(0.0);
                let pos = np.get("pos").and_then(|x| x.as_f64()).unwrap_or(0.0);
                let ts = (w.value_size.unwrap_or(w.h as f32 * 0.17).max(9.0)) * s;
                let asz = (w.label_size.unwrap_or(w.h as f32 * 0.11).max(8.0)) * s;
                let tx = rr.min.x + if art_on { art_s + gap } else { 0.0 };
                let tw = (rr.width() - if art_on { art_s + gap } else { 0.0 }).max(10.0);
                let prog = w.show_progress.unwrap_or(true) && len > 0.5;
                let block = ts + if artist.is_empty() { 0.0 } else { asz + 2.0 * s };
                let top = rr.min.y + ((rr.height() - block - if prog { 10.0 * s } else { 0.0 }) / 2.0).max(0.0);
                painter.text(egui::pos2(tx, top), egui::Align2::LEFT_TOP, title, egui::FontId::proportional(ts), c32a(&w.color, egui::Color32::WHITE, op));
                if !artist.is_empty() && w.show_artist.unwrap_or(true) {
                    painter.text(egui::pos2(tx, top + ts + 2.0 * s), egui::Align2::LEFT_TOP, artist, egui::FontId::proportional(asz), c32a(&w.label_color.clone().or_else(|| w.color.clone()), MUTED, op));
                }
                if prog {
                    let bar = egui::Rect::from_min_size(egui::pos2(tx, rr.max.y - 3.0 * s), egui::vec2(tw, (3.0 * s).max(1.0)));
                    painter.rect_filled(bar, 1.0, c32a(&w.bg, egui::Color32::from_rgb(30, 36, 46), op));
                    let fw = tw * (pos / len).clamp(0.0, 1.0) as f32;
                    if fw > 0.5 {
                        painter.rect_filled(egui::Rect::from_min_size(bar.min, egui::vec2(fw, bar.height())), 1.0, c32a(&w.color, ACCENT, op));
                    }
                }
            }
            "bar" => {
                let (_, pct) = val_of(stats, w.metric.as_deref().unwrap_or("cpu"));
                painter.rect_filled(rr, egui::Rounding::same((w.radius.unwrap_or(0) as f32) * s), c32a(&w.bg, egui::Color32::from_rgb(30, 36, 46), op));
                let fw = rr.width() * (pct / 100.0).clamp(0.0, 1.0);
                painter.rect_filled(egui::Rect::from_min_size(rr.min, egui::vec2(fw, rr.height())), egui::Rounding::same((w.radius.unwrap_or(0) as f32) * s), c32a(&w.color, ACCENT, op));
            }
            "rect" => { painter.rect_filled(rr, egui::Rounding::same((w.radius.unwrap_or(0) as f32) * s), c32a(&w.color, egui::Color32::from_rgb(30, 36, 46), op)); }
            "ring" => {
                let mtr = w.metric.as_deref().unwrap_or("cpu");
                let (val, pct) = val_of(stats, mtr);
                let c = rr.center();
                let th = w.thickness.unwrap_or(12) as f32 * s;
                let rad = (rr.width().min(rr.height()) / 2.0 - th / 2.0).max(3.0);
                let band = |start: f32, sweep: f32, col: egui::Color32| {
                    let n = 64;
                    let ro = rad + th / 2.0;
                    let ri = (rad - th / 2.0).max(0.0);
                    for k in 0..n {
                        let a0 = (start + sweep * ((k as f32 - 0.4) / n as f32)).to_radians();
                        let a1 = (start + sweep * ((k as f32 + 1.4) / n as f32)).to_radians();
                        let quad = vec![
                            c + egui::vec2(ro * a0.cos(), ro * a0.sin()),
                            c + egui::vec2(ro * a1.cos(), ro * a1.sin()),
                            c + egui::vec2(ri * a1.cos(), ri * a1.sin()),
                            c + egui::vec2(ri * a0.cos(), ri * a0.sin()),
                        ];
                        painter.add(egui::Shape::convex_polygon(quad, col, egui::Stroke::NONE));
                    }
                };
                band(135.0, 270.0, c32a(&w.bg, egui::Color32::from_rgb(30, 36, 46), op));
                if pct > 0.5 {
                    band(135.0, 270.0 * (pct / 100.0).clamp(0.0, 1.0), c32a(&w.color, ACCENT, op));
                }
                let vs = (w.value_size.unwrap_or(rad * 0.45) * s).max(8.0);
                let label = w.label.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| match mtr {
                    "cpu" => "CPU".into(),
                    "cpu_temp" => "CPU TEMP".into(),
                    "gpu" => "GPU".into(),
                    "gpu_temp" => "GPU TEMP".into(),
                    "ram" | "ram_pct" => "RAM".into(),
                    "disk" | "disk_pct" => "DISK".into(),
                    _ => String::new(),
                });
                let show_value = w.show_value.unwrap_or(true);
                let show_label = w.show_label.unwrap_or(true) && !label.is_empty();
                match (show_value, show_label) {
                    (true, true) => {
                        painter.text(c + egui::vec2(0.0, -vs * 0.35), egui::Align2::CENTER_CENTER, val, egui::FontId::proportional(vs), c32a(&w.value_color.clone().or_else(|| w.color.clone()), egui::Color32::WHITE, op));
                        let ls = (w.label_size.unwrap_or(rad * 0.22) * s).max(7.0);
                        painter.text(c + egui::vec2(0.0, vs * 0.55), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(ls), c32a(&w.label_color, MUTED, op));
                    }
                    (true, false) => {
                        painter.text(c, egui::Align2::CENTER_CENTER, val, egui::FontId::proportional(vs), c32a(&w.value_color.clone().or_else(|| w.color.clone()), egui::Color32::WHITE, op));
                    }
                    (false, true) => {
                        let ls = (w.label_size.unwrap_or(rad * 0.30) * s).max(7.0);
                        painter.text(c, egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(ls), c32a(&w.label_color, MUTED, op));
                    }
                    _ => {}
                }
            }
            "graph" => {
                let mtr = w.metric.as_deref().unwrap_or("cpu");
                let (_, pct) = val_of(stats, mtr);
                painter.rect_filled(rr, 0.0, c32a(&w.bg, egui::Color32::from_rgb(21, 26, 34), op));
                if let Some(d) = hist.get(mtr) {
                    if d.len() > 1 {
                        let mut pts = Vec::new();
                        for (i2, v) in d.iter().enumerate() {
                            let px = rr.min.x + (i2 as f32 / (d.len() - 1) as f32) * rr.width();
                            let py = rr.max.y - (v / 100.0).clamp(0.0, 1.0) * rr.height();
                            pts.push(egui::pos2(px, py));
                        }
                        painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5, c32a(&w.color, ACCENT, op))));
                    }
                }
                let tpos = w.title_pos.clone().unwrap_or_else(|| "tl".into());
                let title = w.title.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| match mtr {
                    "cpu" => "CPU".into(),
                    "cpu_temp" => "CPU TEMP".into(),
                    "gpu" => "GPU".into(),
                    "gpu_temp" => "GPU TEMP".into(),
                    "ram" | "ram_pct" => "RAM".into(),
                    _ => String::new(),
                });
                let tsz = (w.h as f32 * 0.16 * s).clamp(7.0, 14.0);
                let p = match tpos.as_str() {
                    "tr" => rr.right_top() + egui::vec2(-5.0, 4.0),
                    "tc" => egui::pos2(rr.center().x, rr.top() + 4.0),
                    _ => rr.left_top() + egui::vec2(5.0, 4.0),
                };
                let al = if tpos == "tr" { egui::Align2::RIGHT_TOP } else if tpos == "tc" { egui::Align2::CENTER_TOP } else { egui::Align2::LEFT_TOP };
                if tpos != "none" && !title.is_empty() {
                    painter.text(p, al, title, egui::FontId::proportional(tsz), c32a(&w.label_color.clone().or_else(|| w.color.clone()), MUTED, op));
                }
                if w.show_value.unwrap_or(true) {
                    let vs = format!("{:.0}%", pct);
                    painter.text(rr.right_bottom() + egui::vec2(-5.0, -4.0), egui::Align2::RIGHT_BOTTOM, vs, egui::FontId::proportional(tsz), c32a(&w.value_color.clone().or_else(|| w.color.clone()), egui::Color32::WHITE, op));
                }
            }
            _ => {}
        }
    }
}

fn base_fonts() -> egui::FontDefinitions {
    let mut defs = egui::FontDefinitions::default();
    // Platform faces instead of egui's defaults: Segoe UI for chrome, Consolas for figures.
    if let Ok(data) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        defs.font_data.insert("ui-sans".into(), egui::FontData::from_owned(data));
        if let Some(f) = defs.families.get_mut(&egui::FontFamily::Proportional) {
            f.insert(0, "ui-sans".into());
        }
    }
    if let Ok(data) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
        defs.font_data.insert("ui-mono".into(), egui::FontData::from_owned(data));
        if let Some(f) = defs.families.get_mut(&egui::FontFamily::Monospace) {
            f.insert(0, "ui-mono".into());
        }
    }
    defs
}

fn style(ctx: &egui::Context) {
    ctx.set_fonts(base_fonts());
    // Never follow the OS theme: the product is a dark instrument panel.
    ctx.set_theme(egui::ThemePreference::Dark);

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = egui::Color32::from_rgb(9, 11, 13);
    visuals.faint_bg_color = RAISED;
    visuals.override_text_color = Some(TEXT);
    visuals.window_rounding = egui::Rounding::same(12.0);
    visuals.menu_rounding = egui::Rounding::same(10.0);
    visuals.window_shadow = egui::epaint::Shadow::NONE;
    visuals.popup_shadow = egui::epaint::Shadow::NONE;

    visuals.widgets.noninteractive.bg_fill = PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = PANEL;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, LINE);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, SUB);
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(10.0);

    visuals.widgets.inactive.bg_fill = RAISED;
    visuals.widgets.inactive.weak_bg_fill = RAISED;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, LINE);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT);
    visuals.widgets.inactive.rounding = egui::Rounding::same(8.0);

    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(30, 36, 41);
    visuals.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(30, 36, 41);
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(48, 57, 64));
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, TEXT);
    visuals.widgets.hovered.rounding = egui::Rounding::same(8.0);
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(36, 43, 49);
    visuals.widgets.active.weak_bg_fill = egui::Color32::from_rgb(36, 43, 49);
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(56, 66, 74));
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, TEXT);
    visuals.widgets.active.rounding = egui::Rounding::same(8.0);
    visuals.widgets.active.expansion = 0.0;

    visuals.selection.bg_fill = ACCENT.linear_multiply(0.26);
    visuals.selection.stroke = egui::Stroke::new(1.0, ACCENT);
    visuals.hyperlink_color = ACCENT;

    ctx.all_styles_mut(|style| {
        style.visuals = visuals.clone();
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(11.0, 6.0);
        style.spacing.window_margin = egui::Margin::same(16.0);
        style.spacing.menu_margin = egui::Margin::same(6.0);
        style.text_styles = [
            (egui::TextStyle::Heading, egui::FontId::new(20.0, egui::FontFamily::Proportional)),
            (egui::TextStyle::Body, egui::FontId::new(13.0, egui::FontFamily::Proportional)),
            (egui::TextStyle::Button, egui::FontId::new(13.0, egui::FontFamily::Proportional)),
            (egui::TextStyle::Small, egui::FontId::new(11.0, egui::FontFamily::Proportional)),
            (egui::TextStyle::Monospace, egui::FontId::new(12.0, egui::FontFamily::Monospace)),
        ]
        .into();
    });
}

fn main() -> eframe::Result<()> {
    std::panic::set_hook(Box::new(|info| glog(&format!("PANIC: {info}"))));
    glog("gui start");
    let opts = eframe::NativeOptions {
        vsync: true,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1220.0, 860.0])
            .with_min_inner_size([1000.0, 700.0])
            .with_title("Lovi Control"),
        ..Default::default()
    };
    eframe::run_native(
        "Lovi Control",
        opts,
        Box::new(|cc| {
            style(&cc.egui_ctx);
            Ok(Box::new(App::default()))
        }),
    )
}
















