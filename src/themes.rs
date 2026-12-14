//! Procedural port of the Digoo LCD Studio themes.
//! Pure Rust (tiny-skia paths + ab_glyph text); no Python and no external assets
//! beyond the bundled OFL fonts. Coordinates, colours and glow follow the
//! original drawings, with English labels and configurable accents.

use crate::digoo_style::{ElementBounds, Style};
use std::collections::HashMap;
use crate::{parse_color, Config, Hist, Painter, Stats, W, H};
use image::{Rgb, RgbImage};
use std::collections::VecDeque;
use chrono::{Datelike, Timelike};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

// Current per-element translation. Set by Look's element getters (c/a/on/z/g/t/tc)
// and read by the drawing helpers, so every element can be nudged on its own.
thread_local! {
    static EL_OFF: std::cell::Cell<(f32, f32)> = std::cell::Cell::new((0.0, 0.0));
    static EL_ID: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
    static EL_BOUNDS: std::cell::RefCell<HashMap<String, ElementBounds>> =
        std::cell::RefCell::new(HashMap::new());
    static EL_ORDER: std::cell::Cell<u32> = std::cell::Cell::new(0);
    static EL_RECORD: std::cell::Cell<bool> = std::cell::Cell::new(false);
}

fn set_off(x: f32, y: f32) {
    EL_OFF.with(|c| c.set((x, y)));
}

fn off() -> (f32, f32) {
    EL_OFF.with(|c| c.get())
}

fn set_current(id: &str) {
    if !EL_RECORD.with(|c| c.get()) {
        return;
    }
    EL_ID.with(|c| {
        let mut c = c.borrow_mut();
        if c.as_str() != id {
            c.clear();
            c.push_str(id);
        }
    });
}

/// Union a part's drawn rectangle into its hitbox (logical 480-space).
fn add_bounds(x: f32, y: f32, w: f32, h: f32) {
    if !EL_RECORD.with(|c| c.get()) {
        return;
    }
    if !(w.is_finite() && h.is_finite()) || w <= 0.0 || h <= 0.0 {
        return;
    }
    let (ox, oy) = off();
    let (x, y) = (x + ox, y + oy);
    let (x1, y1) = (x + w, y + h);
    EL_ID.with(|idc| {
        let id = idc.borrow();
        if id.is_empty() {
            return;
        }
        EL_BOUNDS.with(|m| {
            let mut map = m.borrow_mut();
            if let Some(b) = map.get_mut(id.as_str()) {
                let nx = b.x.min(x);
                let ny = b.y.min(y);
                let nx1 = (b.x + b.w).max(x1);
                let ny1 = (b.y + b.h).max(y1);
                b.x = nx;
                b.y = ny;
                b.w = nx1 - nx;
                b.h = ny1 - ny;
            } else {
                let order = EL_ORDER.with(|o| {
                    let v = o.get();
                    o.set(v + 1);
                    v
                });
                map.insert(id.clone(), ElementBounds { x, y, w, h, order });
            }
        });
    });
}

pub fn enable_bounds() {
    EL_RECORD.with(|c| c.set(true));
    reset_bounds();
}

pub fn reset_bounds() {
    EL_BOUNDS.with(|m| m.borrow_mut().clear());
    EL_ORDER.with(|o| o.set(0));
    set_current("");
}

pub fn bounds() -> HashMap<String, ElementBounds> {
    EL_BOUNDS.with(|m| m.borrow().clone())
}

fn scale_bounds(f: f32) {
    EL_BOUNDS.with(|m| {
        for b in m.borrow_mut().values_mut() {
            b.x *= f;
            b.y *= f;
            b.w *= f;
            b.h *= f;
        }
    });
}

pub struct Look {
    pub accent: Rgb<u8>,
    pub accent2: Rgb<u8>,
    pub muted: Rgb<u8>,
    pub text: Rgb<u8>,
    pub bg: Rgb<u8>,
    pub bg2: Rgb<u8>,
    pub unit: String,
    pub title: String,
    pub cpu_label: String,
    pub gpu_label: String,
    pub font: Option<String>,
    pub mono: Option<String>,
    pub show_title: bool,
    pub clock24: bool,
    pub glow: f32,
    pub style: Style,
}

pub struct Data {
    pub cpu_temp: Option<u32>,
    pub gpu_temp: Option<u32>,
    pub cpu_load: f64,
    pub gpu_load: Option<f64>,
    pub ram_load: f64,
    pub disk_pct: f64,
    pub ram_used: f64,
    pub ram_total: f64,
    pub vram_used: Option<f64>,
    pub vram_total: Option<f64>,
    pub gpu_power: Option<u32>,
    pub cpu_clock: f64,
    pub net_down: f64,
    pub clock: String,
    pub date: String,
    pub now: chrono::DateTime<chrono::Local>,
    pub hist_load: Vec<f64>,
    pub hist_load2: Vec<f64>,
    pub hist_temp: Vec<f64>,
    pub hist_temp2: Vec<f64>,
}

impl Look {
    pub fn from_config(cfg: &Config) -> Self {
        let hex = |o: &Option<String>, d: Rgb<u8>| parse_color(o, d);
        let font = Some("assets/fonts/Rajdhani-SemiBold.ttf".to_string());
        Self {
            accent: hex(&cfg.accent, Rgb([0, 229, 255])),
            accent2: hex(&cfg.accent2, Rgb([255, 46, 136])),
            muted: hex(&cfg.muted_color, Rgb([138, 147, 166])),
            text: hex(&cfg.text_color, Rgb([255, 255, 255])),
            bg: hex(&cfg.bg, Rgb([5, 7, 13])),
            bg2: hex(&cfg.bg2, Rgb([20, 26, 46])),
            unit: cfg.unit.clone().unwrap_or_else(|| "C".into()),
            title: cfg.title.clone().unwrap_or_else(|| "DIGOO".into()),
            cpu_label: cfg.cpu_label.clone().unwrap_or_else(|| "CPU".into()),
            gpu_label: cfg.gpu_label.clone().unwrap_or_else(|| "GPU".into()),
            font: font.clone(),
            mono: Some("assets/fonts/ShareTechMono.ttf".into()),
            show_title: cfg.show_title.unwrap_or(true),
            clock24: cfg.clock_24h.unwrap_or(true),
            glow: cfg.glow.unwrap_or(1.0).clamp(0.0, 2.0),
            style: Style::new(cfg.elements.clone()),
        }
    }
    /// Set the current element translation (used before draws that carry no getter).
    pub fn el(&self, id: &str) {
        let (x, y) = self.style.offset(id);
        set_off(x, y);
        set_current(id);
    }
    /// Element colour override, else the renderer default.
    pub fn c(&self, id: &str, def: Rgb<u8>) -> Rgb<u8> {
        self.el(id);
        self.style.color(id).unwrap_or(def)
    }
    pub fn a(&self, id: &str, def: u8) -> u8 {
        self.el(id);
        self.style.alpha(id).unwrap_or(def)
    }
    pub fn on(&self, id: &str) -> bool {
        self.el(id);
        !self.style.hidden(id)
    }
    pub fn z(&self, id: &str, def: f32) -> f32 {
        self.el(id);
        def * self.style.size(id).unwrap_or(1.0)
    }
    pub fn g(&self, id: &str, def: f32) -> f32 {
        self.el(id);
        (self.glow * self.style.glow(id).unwrap_or(def)).clamp(0.0, 2.5)
    }
    pub fn t(&self, id: &str, def: &str) -> String {
        self.el(id);
        self.style.text(id).map(|s| s.to_string()).unwrap_or_else(|| def.to_string())
    }
    pub fn tc(&self, id: &str, v: Option<u32>) -> Rgb<u8> {
        self.el(id);
        self.style.color(id).unwrap_or_else(|| temp_color(v, self))
    }
    fn bold(&self) -> Option<String> {
        Some("assets/fonts/Rajdhani-Bold.ttf".into())
    }
    fn semi(&self) -> Option<String> {
        self.font.clone()
    }
    fn mono(&self) -> Option<String> {
        self.mono.clone()
    }
}

impl Data {
    pub fn from_stats(st: &Stats, hist: &Hist) -> Self {
        let now = chrono::Local::now();
        let take = |k: &str| -> Vec<f64> {
            hist.get(k)
                .map(|d: &VecDeque<f64>| d.iter().cloned().collect())
                .unwrap_or_default()
        };
        Self {
            cpu_temp: st.cpu_temp,
            gpu_temp: st.gpu_temp,
            cpu_load: st.cpu as f64,
            gpu_load: st.gpu.map(|v| v as f64),
            disk_pct: if st.disk_total > 0.0 { (1.0 - st.disk_free / st.disk_total) * 100.0 } else { 0.0 },
            ram_load: if st.mem_total > 0.0 {
                st.mem_used / st.mem_total * 100.0
            } else {
                0.0
            },
            ram_used: st.mem_used,
            ram_total: st.mem_total,
            vram_used: st.vram_used,
            vram_total: st.vram_total,
            gpu_power: st.gpu_power,
            cpu_clock: st.cpu_clock,
            net_down: st.net_down,
            clock: now.format("%H:%M").to_string(),
            now,
            date: now.format("%a %d %b").to_string(),
            hist_load: take("cpu"),
            hist_load2: take("gpu"),
            hist_temp: take("cpu_temp"),
            hist_temp2: take("gpu_temp"),
        }
    }
}

fn pt(c: Rgb<u8>, a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.anti_alias = true;
    p.set_color(Color::from_rgba8(c[0], c[1], c[2], a));
    p
}

fn mix(a: Rgb<u8>, b: Rgb<u8>, t: f32) -> Rgb<u8> {
    let t = t.clamp(0.0, 1.0);
    Rgb([
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t) as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t) as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t) as u8,
    ])
}

struct Cv {
    pm: Pixmap,
}

impl Cv {
    fn new(bg: Rgb<u8>) -> Self {
        let mut pm = Pixmap::new(W as u32, H as u32).unwrap();
        pm.fill(Color::from_rgba8(bg[0], bg[1], bg[2], 255));
        Self { pm }
    }
    fn from_rgb(img: &RgbImage) -> Self {
        let mut data = Vec::with_capacity((W * H * 4) as usize);
        for px in img.pixels() {
            data.extend_from_slice(&[px[0], px[1], px[2], 255]);
        }
        let pm = Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(W as u32, H as u32).unwrap()).unwrap();
        Self { pm }
    }
    fn pie(&mut self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, c: Rgb<u8>, a: u8) {
        let n = 30;
        let mut pts = vec![(cx, cy)];
        for i in 0..=n {
            let ang = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
            pts.push((cx + r * ang.cos(), cy + r * ang.sin()));
        }
        self.poly(&pts, c, a, true);
    }
    fn finish(self) -> RgbImage {
        let data = self.pm.take();
        let mut rgb = Vec::with_capacity((W * H * 3) as usize);
        for px in data.chunks_exact(4) {
            rgb.push(px[0]);
            rgb.push(px[1]);
            rgb.push(px[2]);
        }
        RgbImage::from_raw(W as u32, H as u32, rgb).unwrap()
    }
    fn fill_path(&mut self, path: &Path, c: Rgb<u8>, a: u8) {
        let b = path.bounds();
        add_bounds(b.x(), b.y(), b.width(), b.height());
        let (ox, oy) = off();
        let t = Transform::from_translate(ox, oy);
        self.pm
            .as_mut()
            .fill_path(path, &pt(c, a), FillRule::Winding, t, None);
    }
    fn stroke_path(&mut self, path: &Path, c: Rgb<u8>, a: u8, w: f32) {
        let b = path.bounds();
        let h = w / 2.0;
        add_bounds(b.x() - h, b.y() - h, b.width() + w, b.height() + w);
        let st = Stroke {
            width: w,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        let (ox, oy) = off();
        let t = Transform::from_translate(ox, oy);
        self.pm
            .as_mut()
            .stroke_path(path, &pt(c, a), &st, t, None);
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgb<u8>, a: u8) {
        if let Some(r) = Rect::from_xywh(x, y, w, h) {
            let mut pb = PathBuilder::new();
            pb.push_rect(r);
            if let Some(p) = pb.finish() {
                self.fill_path(&p, c, a);
            }
        }
    }
    fn rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb<u8>, a: u8) {
        if let Some(p) = round_rect_path(x, y, w, h, r) {
            self.fill_path(&p, c, a);
        }
    }
    fn rrect_outline(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb<u8>, a: u8, lw: f32) {
        if let Some(p) = round_rect_path(x, y, w, h, r) {
            self.stroke_path(&p, c, a, lw);
        }
    }
    fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb<u8>, a: u8, w: f32) {
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(p) = pb.finish() {
            self.stroke_path(&p, c, a, w);
        }
    }
    fn circle(&mut self, cx: f32, cy: f32, r: f32, c: Rgb<u8>, a: u8) {
        let mut pb = PathBuilder::new();
        pb.push_circle(cx, cy, r);
        if let Some(p) = pb.finish() {
            self.fill_path(&p, c, a);
        }
    }
    fn poly(&mut self, pts: &[(f32, f32)], c: Rgb<u8>, a: u8, close: bool) {
        if pts.len() < 2 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0].0, pts[0].1);
        for p in &pts[1..] {
            pb.line_to(p.0, p.1);
        }
        if close {
            pb.close();
        }
        if let Some(p) = pb.finish() {
            if close {
                self.fill_path(&p, c, a);
            } else {
                self.stroke_path(&p, c, a, 1.0);
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn arc(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        width: f32,
        start: f32,
        end: f32,
        c1: Rgb<u8>,
        c2: Rgb<u8>,
        alpha: u8,
        caps: bool,
        grad: bool,
        steps: usize,
    ) {
        if end <= start || width <= 0.0 {
            return;
        }
        let n = steps.max(8);
        if !grad {
            let mut pb = PathBuilder::new();
            for i in 0..=n {
                let a = (start + (end - start) * i as f32 / n as f32).to_radians();
                let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
                if i == 0 {
                    pb.move_to(x, y);
                } else {
                    pb.line_to(x, y);
                }
            }
            if let Some(p) = pb.finish() {
                let mut st = Stroke::default();
                st.width = width;
                st.line_cap = if caps { LineCap::Round } else { LineCap::Butt };
                st.line_join = LineJoin::Round;
                let (ox, oy) = off();
                let b = p.bounds();
                let h = width / 2.0;
                add_bounds(b.x() - h, b.y() - h, b.width() + width, b.height() + width);
                self.pm
                    .as_mut()
                    .stroke_path(&p, &pt(c1, alpha), &st, Transform::from_translate(ox, oy), None);
            }
            return;
        }
        let step = (end - start) / n as f32;
        for i in 0..n {
            let a0 = start + step * i as f32;
            let a1 = a0 + step + 0.6;
            let (p0, p1) = (a0.to_radians(), a1.to_radians());
            let mut pb = PathBuilder::new();
            pb.move_to(cx + r * p0.cos(), cy + r * p0.sin());
            pb.line_to(cx + r * p1.cos(), cy + r * p1.sin());
            if let Some(p) = pb.finish() {
                let col = if grad {
                    mix(c1, c2, i as f32 / (n - 1).max(1) as f32)
                } else {
                    c1
                };
                let mut st = Stroke::default();
                st.width = width;
                st.line_cap = LineCap::Butt;
                st.line_join = LineJoin::Round;
                let (ox, oy) = off();
                let b = p.bounds();
                let h = width / 2.0;
                add_bounds(b.x() - h, b.y() - h, b.width() + width, b.height() + width);
                self.pm
                    .as_mut()
                    .stroke_path(&p, &pt(col, alpha), &st, Transform::from_translate(ox, oy), None);
            }
        }
        if caps {
            for ang in [start, end] {
                let a = ang.to_radians();
                self.circle(
                    cx + r * a.cos(),
                    cy + r * a.sin(),
                    width / 2.0,
                    if grad && ang == end { c2 } else { c1 },
                    alpha,
                );
            }
        }
    }
    fn bar(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, frac: f64, col: Rgb<u8>, muted: Rgb<u8>) {
        let r = (y1 - y0) / 2.0;
        self.rrect(x0, y0, x1 - x0, y1 - y0, r, muted, 40);
        if frac > 0.0 {
            let xe = x0 + (x1 - x0) * (frac as f32).clamp(0.0, 1.0);
            if xe - x0 >= 2.0 * r {
                self.rrect(x0, y0, xe - x0, y1 - y0, r, col, 255);
            } else {
                self.circle(x0 + r, y0 + r, r, col, 255);
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn sparkline(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        values: &[f64],
        col: Rgb<u8>,
        vmin: f64,
        vmax: f64,
        fill_alpha: u8,
        width: f32,
    ) {
        let vals: Vec<(f32, f32)> = values
            .iter()
            .enumerate()
            .filter(|(_, v)| v.is_finite())
            .map(|(i, v)| {
                let x = x0 + (x1 - x0) * i as f32 / (values.len().max(2) - 1) as f32;
                let t = ((v - vmin) / (vmax - vmin).max(1e-9)).clamp(0.0, 1.0) as f32;
                (x, y1 - (y1 - y0) * t)
            })
            .collect();
        if vals.len() < 2 {
            return;
        }
        if fill_alpha > 0 {
            let mut pts = vals.clone();
            pts.push((vals.last().unwrap().0, y1));
            pts.push((vals[0].0, y1));
            self.poly(&pts, col, fill_alpha, true);
        }
        let mut pb = PathBuilder::new();
        pb.move_to(vals[0].0, vals[0].1);
        for p in &vals[1..] {
            pb.line_to(p.0, p.1);
        }
        if let Some(p) = pb.finish() {
            self.stroke_path(&p, col, 255, width);
        }
    }
}

fn round_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

fn text_top(p: &Painter, size: f32, s: &str, font: &Option<String>, bold: bool) -> (i32, i32) {
    let f = p.font(font, Some(bold), None);
    let (w, h) = imageproc::drawing::text_size(ab_glyph::PxScale::from(size), &f, s);
    (w as i32, h as i32)
}

#[allow(clippy::too_many_arguments)]
fn text_anchor(
    img: &mut RgbImage,
    p: &Painter,
    size: f32,
    x: f32,
    y: f32,
    s: &str,
    col: Rgb<u8>,
    font: &Option<String>,
    anchor: &str,
    bold: bool,
) {
    if s.is_empty() {
        return;
    }
    let (w, h) = text_top(p, size, s, font, bold);
    let (tx, ty) = match anchor {
        "mm" | "center" => (x - w as f32 / 2.0, y - h as f32 / 2.0),
        "lm" | "left" => (x, y - h as f32 / 2.0),
        "rm" | "right" => (x - w as f32, y - h as f32 / 2.0),
        "ls" => (x, y - h as f32),
        "rs" => (x - w as f32, y - h as f32),
        "ra" => (x - w as f32, y),
        "ma" => (x - w as f32 / 2.0, y),
        "ms" => (x - w as f32 / 2.0, y - h as f32),
        _ => (x, y),
    };
    add_bounds(tx, ty, w as f32, h as f32);
    let (ox, oy) = off();
    let (tx, ty) = (tx + ox, ty + oy);
    p.text(
        img,
        size,
        tx as i32,
        ty as i32,
        s,
        col,
        font,
        Some(bold),
        None,
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn glow_text(
    img: &mut RgbImage,
    p: &Painter,
    size: f32,
    x: f32,
    y: f32,
    s: &str,
    col: Rgb<u8>,
    font: &Option<String>,
    anchor: &str,
    radius: i32,
    strength: i32,
    scale: f32,
) {
    let (w, h) = text_top(p, size, s, font, true);
    if scale <= 0.01 {
        text_anchor(img, p, size, x, y, s, col, font, anchor, true);
        return;
    }
    let (tx, ty) = match anchor {
        "mm" | "center" => (x - w as f32 / 2.0, y - h as f32 / 2.0),
        "lm" | "left" => (x, y - h as f32 / 2.0),
        "rm" | "right" => (x - w as f32, y - h as f32 / 2.0),
        "ls" => (x, y - h as f32),
        "rs" => (x - w as f32, y - h as f32),
        "ra" => (x - w as f32, y),
        "ms" => (x - w as f32 / 2.0, y - h as f32),
        _ => (x, y),
    };
    let pad_b = (radius.max(1) * 3) as f32;
    add_bounds(tx - pad_b, ty - pad_b, w as f32 + pad_b * 2.0, h as f32 + pad_b * 2.0);
    let (ox, oy) = off();
    let (tx, ty) = (tx + ox, ty + oy);
    let scale = scale.clamp(0.0, 2.0);
    let radius = ((radius as f32 * scale).round() as i32).max(1);
    let strength = ((strength as f32 * scale).round() as i32).max(1);
    let pad = radius * 3;
    let x0 = (tx as i32 - pad).max(0);
    let y0 = (ty as i32 - pad).max(0);
    let x1 = (tx as i32 + w + pad).min(W as i32);
    let y1 = (ty as i32 + h + pad).min(H as i32);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let mut layer = RgbImage::new((x1 - x0) as u32, (y1 - y0) as u32);
    p.text(
        &mut layer,
        size,
        tx as i32 - x0,
        ty as i32 - y0,
        s,
        col,
        font,
        Some(true),
        None,
        None,
    );
    let blurred = blur(&layer, radius.max(1) as u32);
    for _ in 0..strength.max(1) {
        for (i, px) in blurred.pixels().enumerate() {
            let (lx, ly) = ((i % (x1 - x0) as usize) as u32, (i / (x1 - x0) as usize) as u32);
            let (dx, dy) = (x0 as u32 + lx, y0 as u32 + ly);
            if dx < W as u32 && dy < H as u32 {
                let d = img.get_pixel_mut(dx, dy);
                for k in 0..3 {
                    d[k] = d[k].saturating_add(px[k]);
                }
            }
        }
    }
    p.text(
        img,
        size,
        tx as i32,
        ty as i32,
        s,
        col,
        font,
        Some(true),
        None,
        None,
    );
}

fn blur(src: &RgbImage, radius: u32) -> RgbImage {
    let (w, h) = (src.width() as i32, src.height() as i32);
    let r = radius as i32;
    let win = (2 * r + 1) as u32;
    let mut tmp = RgbImage::new(w as u32, h as u32);
    for y in 0..h {
        let mut sum = [0u32; 3];
        for x in -r..=r {
            let xx = x.clamp(0, w - 1) as u32;
            let px = src.get_pixel(xx, y as u32);
            for k in 0..3 {
                sum[k] += px[k] as u32;
            }
        }
        for x in 0..w {
            let p = tmp.get_pixel_mut(x as u32, y as u32);
            for k in 0..3 {
                p[k] = (sum[k] / win) as u8;
            }
            let add = (x + r + 1).clamp(0, w - 1) as u32;
            let sub = (x - r).clamp(0, w - 1) as u32;
            let pa = src.get_pixel(add, y as u32);
            let ps = src.get_pixel(sub, y as u32);
            for k in 0..3 {
                sum[k] += pa[k] as u32;
                sum[k] -= ps[k] as u32;
            }
        }
    }
    let mut out = RgbImage::new(w as u32, h as u32);
    for x in 0..w {
        let mut sum = [0u32; 3];
        for y in -r..=r {
            let yy = y.clamp(0, h - 1) as u32;
            let px = tmp.get_pixel(x as u32, yy);
            for k in 0..3 {
                sum[k] += px[k] as u32;
            }
        }
        for y in 0..h {
            let p = out.get_pixel_mut(x as u32, y as u32);
            for k in 0..3 {
                p[k] = (sum[k] / win) as u8;
            }
            let add = (y + r + 1).clamp(0, h - 1) as u32;
            let sub = (y - r).clamp(0, h - 1) as u32;
            let pa = tmp.get_pixel(x as u32, add);
            let ps = tmp.get_pixel(x as u32, sub);
            for k in 0..3 {
                sum[k] += pa[k] as u32;
                sum[k] -= ps[k] as u32;
            }
        }
    }
    out
}

fn temp_color(v: Option<u32>, look: &Look) -> Rgb<u8> {
    let Some(v) = v else { return look.muted };
    let f = v as f32;
    if f <= 50.0 {
        look.accent
    } else if f <= 70.0 {
        mix(look.accent, Rgb([255, 196, 0]), (f - 50.0) / 20.0)
    } else {
        mix(Rgb([255, 196, 0]), Rgb([255, 59, 59]), (f - 70.0) / 18.0)
    }
}

fn tval(v: Option<u32>, look: &Look) -> Option<f32> {
    v.map(|t| if look.unit == "F" { t as f32 * 9.0 / 5.0 + 32.0 } else { t as f32 })
}

fn temp_str(v: Option<u32>, look: &Look) -> String {
    match tval(v, look) {
        Some(t) => format!("{t:.0}\u{00b0}"),
        None => "--".into(),
    }
}

fn pct_str(v: Option<f64>) -> String {
    match v {
        Some(v) => format!("{v:.0}%"),
        None => "--".into(),
    }
}

fn rate_str(v: f64) -> String {
    if v >= 1024.0 {
        format!("{:.1} GB/s", v / 1024.0)
    } else {
        format!("{v:.1} MB/s")
    }
}

fn header(img: &mut RgbImage, p: &Painter, look: &Look, data: &Data) {
    let title = if look.show_title {
        look.title.to_uppercase()
    } else {
        String::new()
    };
    if !title.is_empty() && look.on("title") {
        let t = look.t("title", &title);
        text_anchor(img, p, look.z("title", 24.0), 28.0, 24.0, &t, look.c("title", look.accent), &look.bold(), "lm", true);
    }
    if look.on("clock") {
        let t = look.t("clock", &data.clock);
        text_anchor(img, p, look.z("clock", 24.0), (W - 28) as f32, 24.0, &t, look.c("clock", look.text), &look.bold(), "rm", true);
    }
}

fn pct_temp(v: Option<u32>) -> f64 {
    v.map(|t| ((t as f64 - 20.0) / 75.0).clamp(0.0, 1.0))
        .unwrap_or(0.0)
}

fn pct_load(v: Option<f64>) -> f64 {
    v.map(|v| (v / 100.0).clamp(0.0, 1.0)).unwrap_or(0.0)
}

/* ------------------------------- themes --------------------------------- */

fn neon(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", look.bg));
    if look.on("cpu_graph") {
        cv.sparkline(0.0, 168.0, W as f32, 236.0, &data.hist_load, look.c("cpu_graph", look.accent), 0.0, 100.0, look.a("cpu_graph", 45), 2.0);
    }
    if look.on("gpu_graph") {
        cv.sparkline(0.0, 408.0, W as f32, 476.0, &data.hist_load2, look.c("gpu_graph", look.accent2), 0.0, 100.0, look.a("gpu_graph", 45), 2.0);
    }
    if look.on("divider") {
        cv.line(30.0, 240.0, (W - 30) as f32, 240.0, look.c("divider", look.muted), look.a("divider", 90), 2.0);
    }
    let mut img = cv.finish();
    let extra_cpu = format!("{:.2} GHz", data.cpu_clock);
    let extra_gpu = data
        .gpu_power
        .map(|v| format!("{v} W"))
        .unwrap_or_else(|| "--".into());
    for (y0, side, label, temp, load, extra, col) in [
        (0.0, "cpu", &look.cpu_label, data.cpu_temp, data.cpu_load, extra_cpu, look.accent),
        (240.0, "gpu", &look.gpu_label, data.gpu_temp, data.gpu_load.unwrap_or(0.0), extra_gpu, look.accent2),
    ] {
        let id_label = format!("{side}_label");
        let id_temp = format!("{side}_temp");
        let id_use = format!("{side}_use");
        let id_cap = format!("{side}_use_caption");
        let id_extra = format!("{side}_extra");
        if look.on(&id_label) {
            text_anchor(&mut img, p, look.z(&id_label, 28.0), 30.0, y0 + 26.0, &look.t(&id_label, label), look.c(&id_label, col), &look.bold(), "lm", true);
        }
        if look.on(&id_extra) {
            text_anchor(&mut img, p, look.z(&id_extra, 24.0), (W - 30) as f32, y0 + 26.0, &extra, look.c(&id_extra, look.muted), &look.bold(), "rm", true);
        }
        if look.on(&id_temp) {
            glow_text(&mut img, p, look.z(&id_temp, 112.0), 26.0, y0 + 150.0, &temp_str(temp, look), look.c(&id_temp, col), &look.bold(), "ls", 9, 1, look.g(&id_temp, 1.0));
        }
        if look.on(&id_use) {
            text_anchor(&mut img, p, look.z(&id_use, 54.0), (W - 30) as f32, y0 + 118.0, &pct_str(Some(load)), look.c(&id_use, look.text), &look.bold(), "rs", true);
        }
        if look.on(&id_cap) {
            text_anchor(&mut img, p, look.z(&id_cap, 20.0), (W - 30) as f32, y0 + 144.0, &look.t(&id_cap, "USE"), look.c(&id_cap, look.muted), &look.semi(), "rs", true);
        }
    }
    img
}

fn grade(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", look.bg));
    let pad = 14.0;
    let gap = 12.0;
    let tw = (W as f32 - pad * 2.0 - gap) / 2.0;
    let th = (H as f32 - pad * 2.0 - gap * 2.0) / 3.0;
    let cards = [
        ("cpu_temp", format!("{} TEMP", look.cpu_label), Some(pct_temp(data.cpu_temp)), look.accent, temp_str(data.cpu_temp, look)),
        ("cpu_use", format!("{} USE", look.cpu_label), Some(data.cpu_load / 100.0), look.accent, pct_str(Some(data.cpu_load))),
        ("gpu_temp", format!("{} TEMP", look.gpu_label), data.gpu_temp.map(|_| pct_temp(data.gpu_temp)), look.accent2, temp_str(data.gpu_temp, look)),
        ("gpu_use", format!("{} USE", look.gpu_label), data.gpu_load.map(|v| v / 100.0), look.accent2, pct_str(data.gpu_load)),
        ("ram", "RAM".into(), Some(data.ram_load / 100.0), Rgb([120, 230, 140]), pct_str(Some(data.ram_load))),
        ("net", "DOWNLOAD".into(), Some((data.net_down * 10.0) / 100.0), Rgb([255, 190, 60]), rate_str(data.net_down)),
    ];
    for (i, (id, _label, frac, base, _val)) in cards.iter().enumerate() {
        let x0 = pad + (i % 2) as f32 * (tw + gap);
        let y0 = pad + (i / 2) as f32 * (th + gap);
        let col = look.c(id, *base);
        if look.on("card_bg") {
            cv.rrect(x0, y0, tw, th, 18.0, look.c("card_bg", Rgb([255, 255, 255])), look.a("card_bg", 14));
        }
        if !look.on(id) {
            continue;
        }
        cv.rrect_outline(x0, y0, tw, th, 18.0, col, 70, 2.0);
        if let Some(f) = frac {
            cv.bar(x0 + 16.0, y0 + th - 22.0, x0 + tw - 16.0, y0 + th - 14.0, *f, col, look.muted);
        }
    }
    let mut img = cv.finish();
    for (i, (id, label, _frac, base, val)) in cards.iter().enumerate() {
        if !look.on(id) {
            continue;
        }
        let x0 = pad + (i % 2) as f32 * (tw + gap);
        let y0 = pad + (i / 2) as f32 * (th + gap);
        text_anchor(&mut img, p, 19.0, x0 + 16.0, y0 + 24.0, label, look.c(id, *base), &look.semi(), "lm", true);
        text_anchor(&mut img, p, look.z("value", 60.0), x0 + 16.0, y0 + 100.0, val, look.c("value", look.text), &look.bold(), "ls", true);
    }
    img
}

fn graphs(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", look.bg));
    for (y0, side, _label, _tk, _lk, base) in [
        (64.0, "cpu", "CPU", data.cpu_temp, Some(data.cpu_load), look.accent),
        (268.0, "gpu", "GPU", data.gpu_temp, data.gpu_load, look.accent2),
    ] {
        let id_graph = format!("{side}_graph");
        let id_line = format!("{side}_temp_line");
        let col = look.c(&id_graph, base);
        if look.on("panel") {
            cv.rrect(16.0, y0, (W - 16) as f32, 196.0, 18.0, look.c("panel", Rgb([255, 255, 255])), look.a("panel", 12));
        }
        if look.on(&id_graph) {
            cv.rrect_outline(16.0, y0, (W - 16) as f32, 196.0, 18.0, col, 60, 2.0);
        }
        if look.on("grid") {
            for g in 1..4 {
                let yy = y0 + 60.0 + 130.0 * g as f32 / 4.0;
                cv.line(24.0, yy, (W - 24) as f32, yy, look.c("grid", look.muted), look.a("grid", 30), 1.0);
            }
        }
        let load_hist = if y0 < 200.0 { &data.hist_load } else { &data.hist_load2 };
        let temp_hist = if y0 < 200.0 { &data.hist_temp } else { &data.hist_temp2 };
        if look.on(&id_graph) {
            cv.sparkline(24.0, y0 + 60.0, (W - 24) as f32, y0 + 190.0, load_hist, col, 0.0, 100.0, 55, 3.0);
        }
        if look.on(&id_line) {
            cv.sparkline(24.0, y0 + 60.0, (W - 24) as f32, y0 + 190.0, temp_hist, look.c(&id_line, look.text), 20.0, 100.0, 0, 2.0);
        }
    }
    let mut img = cv.finish();
    header(&mut img, p, look, data);
    for (y0, side, label, tk, lk, base) in [
        (64.0, "cpu", &look.cpu_label, data.cpu_temp, Some(data.cpu_load), look.accent),
        (268.0, "gpu", &look.gpu_label, data.gpu_temp, data.gpu_load, look.accent2),
    ] {
        let id_graph = format!("{side}_graph");
        let id_label = format!("{side}_label");
        let id_temp = format!("{side}_temp");
        let id_use = format!("{side}_use");
        let col = look.c(&id_graph, base);
        if look.on(&id_label) {
            text_anchor(&mut img, p, look.z(&id_label, 28.0), 32.0, y0 + 30.0, &look.t(&id_label, label), look.c(&id_label, col), &look.bold(), "lm", true);
        }
        if look.on(&id_temp) {
            text_anchor(&mut img, p, look.z(&id_temp, 42.0), 250.0, y0 + 44.0, &temp_str(tk, look), look.tc(&id_temp, tk), &look.bold(), "rs", true);
        }
        if look.on(&id_use) {
            text_anchor(&mut img, p, look.z(&id_use, 42.0), (W - 32) as f32, y0 + 44.0, &pct_str(lk), look.c(&id_use, look.text), &look.bold(), "rs", true);
        }
    }
    if look.on("legend") {
        text_anchor(&mut img, p, look.z("legend", 16.0), (W / 2) as f32, 470.0, &look.t("legend", "white line = temperature  |  area = use"), look.c("legend", look.muted), &look.semi(), "mm", false);
    }
    img
}

fn aneis(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", look.bg));
    for (cx, cy, side, temp, load, base) in [
        (124.0, 196.0, "cpu", data.cpu_temp, Some(data.cpu_load), look.accent),
        (356.0, 196.0, "gpu", data.gpu_temp, data.gpu_load, look.accent2),
    ] {
        let id_temp = format!("{side}_temp_ring");
        let id_load = format!("{side}_load_ring");
        let frac = pct_temp(temp);
        if look.on(&id_temp) {
            cv.arc(cx, cy, 104.0, 15.0, 135.0, 405.0, look.c("track", look.muted), look.c("track", look.muted), look.a("track", 55), true, false, 72);
            if frac > 0.0 {
                let tc = look.tc(&id_temp, temp);
                cv.arc(cx, cy, 104.0, 15.0, 135.0, 135.0 + 270.0 * frac as f32, tc, tc, 255, true, false, 96);
            }
        }
        if look.on(&id_load) {
            cv.arc(cx, cy, 80.0, 6.0, 135.0, 405.0, look.c("track", look.muted), look.c("track", look.muted), look.a("track", 45), true, false, 72);
            if let Some(l) = load {
                let f = (l / 100.0).clamp(0.0, 1.0) as f32;
                let col = look.c(&id_load, base);
                cv.arc(cx, cy, 80.0, 6.0, 135.0, 135.0 + 270.0 * f, col, col, 230, true, false, 96);
            }
        }
    }
    if look.on("ram_bar") {
        cv.bar(28.0, 350.0, (W - 28) as f32, 360.0, data.ram_load / 100.0, look.c("ram_bar", look.accent), look.muted);
    }
    if look.on("vram_bar") {
        let frac = data.vram_used.zip(data.vram_total).map(|(u, t)| if t > 0.0 { u / t } else { 0.0 }).unwrap_or(0.0);
        cv.bar(28.0, 400.0, (W - 28) as f32, 410.0, frac, look.c("vram_bar", look.accent2), look.muted);
    }
    let mut img = cv.finish();
    header(&mut img, p, look, data);
    for (cx, cy, side, temp, load, base) in [
        (124.0, 196.0, "cpu", data.cpu_temp, Some(data.cpu_load), look.accent),
        (356.0, 196.0, "gpu", data.gpu_temp, data.gpu_load, look.accent2),
    ] {
        let id_label = format!("{side}_label");
        let id_value = format!("{side}_value");
        let id_use = format!("{side}_use");
        if look.on(&id_label) {
            let label = if side == "cpu" { &look.cpu_label } else { &look.gpu_label };
            text_anchor(&mut img, p, look.z(&id_label, 26.0), cx, cy - 50.0, &look.t(&id_label, label), look.c(&id_label, base), &look.bold(), "mm", true);
        }
        if look.on(&id_value) {
            text_anchor(&mut img, p, look.z(&id_value, 66.0), cx + 6.0, cy + 4.0, &temp_str(temp, look), look.c(&id_value, look.text), &look.bold(), "mm", true);
        }
        if look.on(&id_use) {
            text_anchor(&mut img, p, look.z(&id_use, 20.0), cx, cy + 58.0, &format!("USE {}", pct_str(load)), look.c(&id_use, look.muted), &look.semi(), "mm", true);
        }
    }
    if look.on("ram_text") {
        text_anchor(&mut img, p, look.z("ram_text", 20.0), 28.0, 334.0, &look.t("ram_text", "RAM"), look.c("ram_text", look.muted), &look.semi(), "lm", true);
        text_anchor(&mut img, p, look.z("ram_text", 20.0), (W - 28) as f32, 334.0, &format!("{:.1} / {:.0} GB", data.ram_used, data.ram_total), look.c("ram_text", look.text), &look.semi(), "rm", true);
    }
    if look.on("vram_text") {
        text_anchor(&mut img, p, look.z("vram_text", 20.0), 28.0, 384.0, &look.t("vram_text", "VRAM"), look.c("vram_text", look.muted), &look.semi(), "lm", true);
        let vt = match (data.vram_used, data.vram_total) {
            (Some(u), Some(t)) => format!("{u:.1} / {t:.0} GB"),
            _ => "--".into(),
        };
        text_anchor(&mut img, p, look.z("vram_text", 20.0), (W - 28) as f32, 384.0, &vt, look.c("vram_text", look.text), &look.semi(), "rm", true);
    }
    if look.on("footer") {
        let left = format!("{}  {}%", look.cpu_label, data.cpu_load.round() as i64);
        let right = data.gpu_power.map(|v| format!("{}  {} W", look.gpu_label, v)).unwrap_or_default();
        text_anchor(&mut img, p, look.z("footer", 22.0), 28.0, 448.0, &left, look.c("footer", look.text), &look.semi(), "lm", true);
        text_anchor(&mut img, p, look.z("footer", 22.0), (W - 28) as f32, 448.0, &right, look.c("footer", look.text), &look.semi(), "rm", true);
    }
    img
}

fn minimal(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", look.bg));
    if look.on("ring") || look.on("track") {
        cv.arc(240.0, 240.0, 226.0, 10.0, 0.0, 360.0, look.c("track", look.muted), look.c("track", look.muted), look.a("track", 40), false, false, 96);
    }
    if look.on("ring") {
        let frac = pct_temp(data.cpu_temp);
        if frac > 0.0 {
            let tc = look.tc("ring", data.cpu_temp);
            cv.arc(240.0, 240.0, 226.0, 10.0, -90.0, -90.0 + 360.0 * frac as f32, tc, mix(tc, Rgb([255, 255, 255]), 0.25), 255, false, true, 120);
        }
    }
    let mut img = cv.finish();
    if look.on("clock") {
        text_anchor(&mut img, p, look.z("clock", 40.0), 240.0, 96.0, &look.t("clock", &data.clock), look.c("clock", look.muted), &look.bold(), "mm", true);
    }
    if look.on("cpu_label") {
        text_anchor(&mut img, p, look.z("cpu_label", 30.0), 240.0, 158.0, &look.t("cpu_label", &look.cpu_label), look.c("cpu_label", look.accent), &look.bold(), "mm", true);
    }
    if look.on("cpu_value") {
        text_anchor(&mut img, p, look.z("cpu_value", 150.0), 250.0, 268.0, &temp_str(data.cpu_temp, look), look.c("cpu_value", look.text), &look.bold(), "mm", true);
    }
    if look.on("gpu_line") {
        text_anchor(&mut img, p, look.z("gpu_line", 34.0), 240.0, 370.0, &format!("{}  {}", look.gpu_label, temp_str(data.gpu_temp, look)), look.c("gpu_line", look.accent2), &look.bold(), "mm", true);
    }
    if look.on("use") {
        text_anchor(&mut img, p, look.z("use", 22.0), 240.0, 410.0, &format!("USE {}  |  {}", pct_str(Some(data.cpu_load)), pct_str(data.gpu_load)), look.c("use", look.muted), &look.semi(), "mm", true);
    }
    img
}

fn compact(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", look.bg));
    if look.on("panel") {
        cv.rrect(330.0, 14.0, 136.0, 48.0, 16.0, look.c("panel", Rgb([0, 0, 0])), look.a("panel", 140));
        cv.rrect(14.0, 348.0, (W - 14) as f32, 118.0, 22.0, look.c("panel", Rgb([0, 0, 0])), look.a("panel", 150));
    }
    if look.on("divider") {
        cv.line(240.0, 362.0, 240.0, 452.0, look.c("divider", look.muted), look.a("divider", 80), 2.0);
    }
    let half = ((W - 28) / 2) as i32;
    for (i, (side, lk, base)) in [
        ("cpu", Some(data.cpu_load), look.accent),
        ("gpu", data.gpu_load, look.accent2),
    ].iter().enumerate() {
        let id = format!("{side}_bar");
        if !look.on(&id) {
            continue;
        }
        let x0 = 14 + i as i32 * half;
        cv.bar((x0 + 22) as f32, 442.0, (x0 + half - 22) as f32, 450.0, lk.map(|v| v / 100.0).unwrap_or(0.0), look.c(&id, *base), look.muted);
    }
    let mut img = cv.finish();
    if look.on("clock") {
        text_anchor(&mut img, p, look.z("clock", 30.0), (W - 24) as f32, 39.0, &look.t("clock", &data.clock), look.c("clock", look.text), &look.bold(), "rm", true);
    }
    for (i, (side, label, temp, load, base)) in [
        ("cpu", &look.cpu_label, data.cpu_temp, Some(data.cpu_load), look.accent),
        ("gpu", &look.gpu_label, data.gpu_temp, data.gpu_load, look.accent2),
    ].iter().enumerate() {
        let x0 = 14 + i as i32 * half;
        let id_label = format!("{side}_label");
        let id_value = format!("{side}_value");
        let id_use = format!("{side}_use");
        if look.on(&id_label) {
            text_anchor(&mut img, p, look.z(&id_label, 22.0), (x0 + 22) as f32, 362.0, &look.t(&id_label, label), look.c(&id_label, *base), &look.bold(), "lm", true);
        }
        if look.on(&id_value) {
            text_anchor(&mut img, p, look.z(&id_value, 40.0), (x0 + 22) as f32, 400.0, &temp_str(*temp, look), look.tc(&id_value, *temp), &look.bold(), "mm", true);
        }
        if look.on(&id_use) {
            text_anchor(&mut img, p, look.z(&id_use, 30.0), (x0 + half - 22) as f32, 396.0, &pct_str(*load), look.c(&id_use, look.text), &look.bold(), "rs", true);
        }
    }
    img
}

fn terminal(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", Rgb([2, 10, 4])));
    if look.on("scanlines") {
        for y in (0..H).step_by(3) {
            cv.rect(0.0, y as f32, W as f32, 1.0, look.c("scanlines", Rgb([0, 0, 0])), look.a("scanlines", 70));
        }
    }
    let mut img = cv.finish();
    let green = Rgb([64, 255, 120]);
    let dim = Rgb([30, 120, 60]);
    let mono = look.mono();
    if look.on("title") {
        let t = format!("> {}", look.t("title", &look.title.to_uppercase()));
        text_anchor(&mut img, p, look.z("title", 26.0), 26.0, 30.0, &t, look.c("title", green), &mono, "lm", false);
    }
    if look.on("clock") {
        text_anchor(&mut img, p, look.z("clock", 26.0), (W - 26) as f32, 30.0, &look.t("clock", &data.clock), look.c("clock", green), &mono, "rm", false);
    }
    let rows = [
        ("cpu_row", "CPU", format!("{}  {}", temp_str(data.cpu_temp, look), pct_str(Some(data.cpu_load)))),
        ("gpu_row", "GPU", format!("{}  {}", temp_str(data.gpu_temp, look), pct_str(data.gpu_load))),
        ("ram_row", "RAM", pct_str(Some(data.ram_load))),
        ("vram_row", "VRAM", match (data.vram_used, data.vram_total) { (Some(u), Some(t)) => format!("{u:.1} / {t:.0} GB"), _ => "--".into() }),
        ("clk_row", "CLK", format!("{:.2} GHz", data.cpu_clock)),
        ("pwr_row", "PWR", data.gpu_power.map(|v| format!("{v} W")).unwrap_or_else(|| "--".into())),
    ];
    for (i, (id, label, val)) in rows.iter().enumerate() {
        if !look.on(id) {
            continue;
        }
        let y = 80.0 + i as f32 * 40.0;
        let col = look.c(id, green);
        text_anchor(&mut img, p, look.z(id, 26.0), 26.0, y, label, col, &mono, "lm", false);
        text_anchor(&mut img, p, look.z(id, 26.0), 120.0, y, val, col, &mono, "lm", false);
    }
    if look.on("bars") {
        for (i, key) in ["cpu_load", "gpu_load", "ram_load"].iter().enumerate() {
            let v = match *key {
                "cpu_load" => data.cpu_load,
                "gpu_load" => data.gpu_load.unwrap_or(0.0),
                _ => data.ram_load,
            };
            let n = ((v / 100.0).clamp(0.0, 1.0) * 14.0) as usize;
            let bar = "#".repeat(n) + &".".repeat(14 - n);
            text_anchor(&mut img, p, look.z("bars", 20.0), 300.0, 110.0 + i as f32 * 40.0, &bar, look.c("bars", dim), &mono, "lm", false);
        }
    }
    if look.on("prompt") {
        text_anchor(&mut img, p, look.z("prompt", 26.0), 26.0, 420.0, "> _", look.c("prompt", green), &mono, "lm", false);
    }
    img
}

fn hud(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", Rgb([8, 8, 14])));
    if look.on("grid") {
        for y in (0..H).step_by(24) {
            cv.rect(0.0, y as f32, W as f32, 1.0, look.c("grid", Rgb([255, 255, 255])), look.a("grid", 10));
        }
    }
    let yellow = Rgb([255, 214, 0]);
    let cyan = look.accent;
    let panel_cpu = look.c("panel_cpu", cyan);
    let panel_gpu = look.c("panel_gpu", yellow);
    let panel_bottom = look.c("panel_bottom", cyan);
    if look.on("top_bar") {
        cv.poly(&[(0.0, 0.0), (W as f32, 0.0), (W as f32, 50.0), (450.0, 64.0), (0.0, 64.0)], look.c("top_bar", yellow), look.a("top_bar", 255), true);
    }
    let panel = |cv: &mut Cv, x0: f32, y0: f32, x1: f32, y1: f32, col: Rgb<u8>, alpha: u8| {
        let pts = [
            (x0 + 18.0, y0), (x1, y0), (x1, y1 - 18.0), (x1 - 18.0, y1), (x0, y1), (x0, y0 + 18.0),
        ];
        cv.poly(&pts, col, 22, true);
        cv.poly(&pts, col, alpha, false);
    };
    if look.on("panel_cpu") {
        panel(&mut cv, 16.0, 86.0, 232.0, 290.0, panel_cpu, 230);
    }
    if look.on("panel_gpu") {
        panel(&mut cv, 248.0, 86.0, 464.0, 290.0, panel_gpu, 230);
    }
    for (side, col, f) in [("cpu", panel_cpu, data.cpu_load), ("gpu", panel_gpu, data.gpu_load.unwrap_or(0.0))] {
        let id = format!("segments_{side}");
        if !look.on(&id) {
            continue;
        }
        let col = look.c(&id, col);
        let n = ((f / 100.0) * 10.0).round() as i32;
        for s in 0..10 {
            let on = s < n;
            cv.rect(34.0 + (side == "gpu") as i32 as f32 * 232.0 + s as f32 * 18.0, 244.0, 12.0, 22.0, if on { col } else { Rgb([60, 60, 70]) }, 255);
        }
    }
    if look.on("panel_bottom") {
        panel(&mut cv, 16.0, 306.0, 464.0, 464.0, panel_bottom, 230);
    }
    let bars = [
        ("ram", 332.0, data.ram_load / 100.0),
        ("vram", 374.0, data.vram_used.zip(data.vram_total).map(|(u, t)| if t > 0.0 { u / t } else { 0.0 }).unwrap_or(0.0)),
        ("net", 416.0, (data.net_down * 10.0) / 100.0),
    ];
    for (id, y, frac) in bars {
        if look.on(id) {
            cv.bar(130.0, y, 330.0, y + 8.0, frac, look.c(id, yellow), look.muted);
        }
    }
    let mut img = cv.finish();
    let title = if look.show_title {
        look.title.to_uppercase()
    } else {
        "SYSTEM".to_string()
    };
    if look.on("title") {
        text_anchor(&mut img, p, look.z("title", 28.0), 20.0, 32.0, &look.t("title", &title), look.c("title", Rgb([10, 10, 14])), &look.bold(), "lm", true);
    }
    if look.on("clock") {
        text_anchor(&mut img, p, look.z("clock", 26.0), (W - 44) as f32, 32.0, &look.t("clock", &data.clock), look.c("clock", Rgb([10, 10, 14])), &look.bold(), "rm", true);
    }
    for (i, (side, label, temp, load, base)) in [
        ("cpu", &look.cpu_label, data.cpu_temp, Some(data.cpu_load), panel_cpu),
        ("gpu", &look.gpu_label, data.gpu_temp, data.gpu_load, panel_gpu),
    ].iter().enumerate() {
        let x0 = 16.0 + i as f32 * 232.0;
        let id_label = format!("{side}_label");
        let id_value = format!("{side}_value");
        let id_use = format!("{side}_use");
        if look.on(&id_label) {
            text_anchor(&mut img, p, look.z(&id_label, 24.0), x0 + 18.0, 112.0, &look.t(&id_label, label), look.c(&id_label, *base), &look.bold(), "lm", true);
        }
        if look.on(&id_value) {
            text_anchor(&mut img, p, look.z(&id_value, 78.0), x0 + 18.0, 210.0, &temp_str(*temp, look), look.c(&id_value, look.text), &look.bold(), "ls", true);
        }
        if look.on(&id_use) {
            text_anchor(&mut img, p, look.z(&id_use, 22.0), x0 + 198.0, 112.0, &pct_str(*load), look.c(&id_use, Rgb([220, 220, 230])), &look.semi(), "rm", true);
        }
    }
    for (i, (id, label, val)) in [
        ("ram", "RAM", pct_str(Some(data.ram_load))),
        ("vram", "VRAM", match (data.vram_used, data.vram_total) { (Some(u), Some(t)) => format!("{u:.1} / {t:.0} GB"), _ => "--".into() }),
        ("net", "NET", rate_str(data.net_down)),
    ].iter().enumerate() {
        if !look.on(id) {
            continue;
        }
        let y = 340.0 + i as f32 * 42.0;
        text_anchor(&mut img, p, 22.0, 36.0, y, label, cyan, &look.bold(), "lm", true);
        text_anchor(&mut img, p, 22.0, (W - 36) as f32, y, val, look.text, &look.bold(), "rm", true);
    }
    img
}

fn led(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", Rgb([6, 4, 4])));
    let mut img = cv.finish();
    let red = Rgb([255, 60, 40]);
    let cyan = Rgb([60, 220, 255]);
    for (i, (side, label, temp, load, base)) in [
        ("cpu", &look.cpu_label, data.cpu_temp, Some(data.cpu_load), red),
        ("gpu", &look.gpu_label, data.gpu_temp, data.gpu_load, cyan),
    ].iter().enumerate() {
        let y = 150.0 + i as f32 * 200.0;
        let id_label = format!("{side}_label");
        let id_use = format!("{side}_use");
        let id_temp = format!("{side}_temp");
        let id_unit = format!("{side}_unit");
        if look.on(&id_label) {
            text_anchor(&mut img, p, look.z(&id_label, 28.0), 30.0, y - 60.0, &look.t(&id_label, label), look.c(&id_label, *base), &look.bold(), "lm", true);
        }
        if look.on(&id_use) {
            text_anchor(&mut img, p, look.z(&id_use, 26.0), 30.0, y - 26.0, &pct_str(*load), look.c(&id_use, Rgb([200, 200, 200])), &look.semi(), "lm", true);
        }
        if look.on(&id_temp) {
            glow_text(&mut img, p, look.z(&id_temp, 130.0), (W - 110) as f32, y, &temp_str(*temp, look), look.c(&id_temp, *base), &look.bold(), "rm", 10, 2, look.g(&id_temp, 1.0));
        }
        if look.on(&id_unit) {
            let unit = format!("\u{00b0}{}", look.unit);
            text_anchor(&mut img, p, look.z(&id_unit, 30.0), (W - 96) as f32, y - 44.0, &look.t(&id_unit, &unit), look.c(&id_unit, *base), &look.bold(), "lm", true);
        }
    }
    if look.on("clock") {
        text_anchor(&mut img, p, look.z("clock", 30.0), (W / 2) as f32, 452.0, &look.t("clock", &data.clock), look.c("clock", Rgb([255, 170, 60])), &look.bold(), "mm", true);
    }
    img
}

fn velocimetro(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", look.bg));
    for (cx, cy, side, load, base) in [
        (124.0, 210.0, "cpu", Some(data.cpu_load), look.accent),
        (356.0, 210.0, "gpu", data.gpu_load, look.accent2),
    ] {
        let r = 100.0;
        let id_track = format!("{side}_track");
        let id_hot = format!("{side}_hot");
        let id_ticks = format!("{side}_ticks");
        let id_arc = format!("{side}_arc");
        let id_needle = format!("{side}_needle");
        let id_hub = format!("{side}_hub");
        if look.on(&id_track) {
            cv.arc(cx, cy, r, 4.0, 150.0, 390.0, look.c(&id_track, look.muted), look.c(&id_track, look.muted), look.a(&id_track, 90), false, false, 96);
        }
        if look.on(&id_hot) {
            cv.arc(cx, cy, r, 4.0, 150.0 + 240.0 * 0.75, 390.0, look.c(&id_hot, Rgb([255, 59, 59])), look.c(&id_hot, Rgb([255, 59, 59])), 200, false, false, 72);
        }
        if look.on(&id_ticks) {
            for i in 0..=10 {
                let a = (150.0 + 24.0 * i as f32).to_radians();
                let r1 = r - 8.0;
                let r2 = r - if i % 5 == 0 { 22.0 } else { 15.0 };
                cv.line(cx + r1 * a.cos(), cy + r1 * a.sin(), cx + r2 * a.cos(), cy + r2 * a.sin(), look.c(&id_ticks, look.text), look.a(&id_ticks, 200), if i % 5 == 0 { 3.0 } else { 2.0 });
            }
        }
        let frac = load.map(|l| (l / 100.0).clamp(0.0, 1.0) as f32).unwrap_or(0.0);
        if look.on(&id_arc) {
            let col = look.c(&id_arc, base);
            cv.arc(cx, cy, r + 12.0, 8.0, 150.0, 150.0 + 240.0 * frac.max(0.01), col, col, 240, false, false, 96);
        }
        if look.on(&id_needle) {
            let ang = (150.0 + 240.0 * frac).to_radians();
            let tip = (cx + (r - 26.0) * ang.cos(), cy + (r - 26.0) * ang.sin());
            let perp = ang + std::f32::consts::PI / 2.0;
            let base1 = (cx + 6.0 * perp.cos(), cy + 6.0 * perp.sin());
            let base2 = (cx - 6.0 * perp.cos(), cy - 6.0 * perp.sin());
            cv.poly(&[base1, tip, base2], look.c(&id_needle, base), 255, true);
        }
        if look.on(&id_hub) {
            cv.circle(cx, cy, 11.0, look.c(&id_hub, look.text), 255);
        }
    }
    let mut img = cv.finish();
    header(&mut img, p, look, data);
    for (cx, cy, side, temp, load, base) in [
        (124.0, 210.0, "cpu", data.cpu_temp, Some(data.cpu_load), look.accent),
        (356.0, 210.0, "gpu", data.gpu_temp, data.gpu_load, look.accent2),
    ] {
        let id_label = format!("{side}_label");
        let id_use = format!("{side}_use");
        let id_temp = format!("{side}_temp");
        let label = if side == "cpu" { &look.cpu_label } else { &look.gpu_label };
        if look.on(&id_label) {
            text_anchor(&mut img, p, look.z(&id_label, 24.0), cx, cy - 38.0, &look.t(&id_label, label), look.c(&id_label, base), &look.bold(), "mm", true);
        }
        if look.on(&id_use) {
            text_anchor(&mut img, p, look.z(&id_use, 34.0), cx, cy + 58.0, &pct_str(load), look.c(&id_use, look.text), &look.bold(), "mm", true);
        }
        if look.on(&id_temp) {
            text_anchor(&mut img, p, look.z(&id_temp, 52.0), cx, cy + 128.0, &temp_str(temp, look), look.tc(&id_temp, temp), &look.bold(), "mm", true);
        }
    }
    if look.on("footer") {
        text_anchor(&mut img, p, look.z("footer", 22.0), (W / 2) as f32, 452.0, &format!("RAM {}   |   NET {}", pct_str(Some(data.ram_load)), rate_str(data.net_down)), look.c("footer", look.muted), &look.semi(), "mm", true);
    }
    img
}

fn relogio(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", look.bg));
    let sec = data.now.second() as f32 + data.now.nanosecond() as f32 / 1e9;
    if look.on("ring_track") {
        cv.arc(240.0, 240.0, 222.0, 6.0, 0.0, 360.0, look.c("ring_track", look.muted), look.c("ring_track", look.muted), look.a("ring_track", 40), false, false, 120);
    }
    if look.on("ring_sec") {
        cv.arc(240.0, 240.0, 222.0, 6.0, -90.0, -90.0 + 360.0 * sec / 60.0, look.c("ring_sec", look.accent), look.c("ring_sec", look.accent), 255, false, false, 60);
    }
    for i in 0..60 {
        let major = i % 5 == 0;
        let id = if major { "tick_major" } else { "tick_minor" };
        if !look.on(id) {
            continue;
        }
        let a = (-90.0 + i as f32 * 6.0).to_radians();
        let r1 = if major { 206.0 } else { 210.0 };
        let c = look.c(id, if major { look.text } else { look.muted });
        cv.line(240.0 + r1 * a.cos(), 240.0 + r1 * a.sin(), 240.0 + 214.0 * a.cos(), 240.0 + 214.0 * a.sin(), c, look.a(id, 200), 2.0);
    }
    let mut img = cv.finish();
    if look.on("time") {
        glow_text(&mut img, p, look.z("time", 128.0), 240.0, 222.0, &data.clock, look.c("time", look.text), &look.bold(), "mm", 8, 1, look.g("time", 1.0));
    }
    if look.on("date") {
        let date = format!("{}, {:02} {}", data.now.format("%a").to_string().to_uppercase(), data.now.day(), data.now.format("%b").to_string().to_uppercase());
        text_anchor(&mut img, p, look.z("date", 30.0), 240.0, 300.0, &look.t("date", &date), look.c("date", look.accent), &look.bold(), "mm", true);
    }
    for (x, side, label, temp, base) in [
        (176.0, "cpu", &look.cpu_label, data.cpu_temp, look.muted),
        (304.0, "gpu", &look.gpu_label, data.gpu_temp, look.muted),
    ] {
        let id_label = format!("{side}_label");
        let id_value = format!("{side}_value");
        if look.on(&id_label) {
            text_anchor(&mut img, p, look.z(&id_label, 20.0), x, 364.0, &look.t(&id_label, label), look.c(&id_label, base), &look.bold(), "mm", true);
        }
        if look.on(&id_value) {
            text_anchor(&mut img, p, look.z(&id_value, 32.0), x, 392.0, &temp_str(temp, look), look.c(&id_value, look.text), &look.bold(), "mm", true);
        }
    }
    img
}

fn anel_unico(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let gpu = (data.now.timestamp() / 6) % 2 == 1;
    let (label, temp, load, c1, c2) = if gpu {
        (&look.gpu_label, data.gpu_temp, data.gpu_load, look.accent2, look.accent)
    } else {
        (&look.cpu_label, data.cpu_temp, Some(data.cpu_load), look.accent, look.accent2)
    };
    let frac = pct_temp(temp);
    let mut cv = Cv::new(look.c("bg", look.bg));
    if look.on("track") {
        cv.arc(240.0, 240.0, 206.0, 28.0, 0.0, 360.0, look.c("track", look.muted), look.c("track", look.muted), look.a("track", 38), false, false, 120);
    }
    if look.on("ring_start") || look.on("ring_end") {
        if frac > 0.0 {
            let s = look.c("ring_start", c1);
            let e = look.c("ring_end", c2);
            cv.arc(240.0, 240.0, 206.0, 28.0, -90.0, -90.0 + 360.0 * frac.max(0.02) as f32, s, e, 255, false, true, 120);
        }
    }
    let mut img = cv.finish();
    if look.on("label") {
        text_anchor(&mut img, p, look.z("label", 34.0), 240.0, 142.0, &look.t("label", label), look.c("label", c1), &look.bold(), "mm", true);
    }
    if look.on("value") {
        text_anchor(&mut img, p, look.z("value", 150.0), 250.0, 300.0, &temp_str(temp, look), look.c("value", look.text), &look.bold(), "ms", true);
    }
    if look.on("use") {
        text_anchor(&mut img, p, look.z("use", 28.0), 240.0, 350.0, &format!("USE {}", pct_str(load)), look.c("use", look.muted), &look.semi(), "mm", true);
    }
    for i in 0..2 {
        let on = (i == 1) == gpu;
        let id = if on { "dot_active" } else { "dot_idle" };
        if !look.on(id) {
            continue;
        }
        let x = 228.0 + i as f32 * 24.0;
        let base = if on { c1 } else { look.muted };
        let mut dot = Cv::from_rgb(&img);
        dot.circle(x, 395.0, 5.0, look.c(id, base), if on { 255 } else { 90 });
        img = dot.finish();
    }
    img
}

fn lista(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", Rgb([8, 10, 14])));
    let mono = look.mono();
    let green = Rgb([120, 230, 140]);
    let rows = [
        ("row_temp_cpu", "TEMP", temp_str(data.cpu_temp, look), some_pct(data.cpu_temp.map(|t| ((t as f64 - 20.0) / 75.0).clamp(0.0, 1.0))), look.accent),
        ("row_use_cpu", "USE", pct_str(Some(data.cpu_load)), Some(data.cpu_load / 100.0), look.accent),
        ("row_clk", "CLK", format!("{:.2} GHz", data.cpu_clock), Some((data.cpu_clock / 5.8).clamp(0.0, 1.0)), look.accent),
        ("row_temp_gpu", "TEMP", temp_str(data.gpu_temp, look), some_pct(data.gpu_temp.map(|t| ((t as f64 - 20.0) / 75.0).clamp(0.0, 1.0))), look.accent2),
        ("row_use_gpu", "USE", pct_str(data.gpu_load), data.gpu_load.map(|v| v / 100.0), look.accent2),
        ("row_vram", "VRAM", match (data.vram_used, data.vram_total) { (Some(u), Some(t)) => format!("{u:.1} / {t:.0} GB"), _ => "--".into() }, data.vram_used.zip(data.vram_total).map(|(u, t)| if t > 0.0 { u / t } else { 0.0 }), green),
        ("row_pwr", "PWR", data.gpu_power.map(|v| format!("{v} W")).unwrap_or_else(|| "--".into()), Some(data.gpu_power.unwrap_or(0) as f64 / 300.0), look.accent2),
        ("row_ram", "RAM", pct_str(Some(data.ram_load)), Some(data.ram_load / 100.0), green),
        ("row_disk", "DISK", pct_str(Some(data.disk_pct)), Some(data.disk_pct / 100.0), green),
        ("row_down", "DOWN", rate_str(data.net_down), Some((data.net_down * 10.0) / 100.0), green),
    ];
    for (i, (id, _label, _v, frac, base)) in rows.iter().enumerate() {
        if !look.on(id) {
            continue;
        }
        let y = 62.0 + i as f32 * 29.0;
        if i % 2 == 0 && look.on("band") {
            cv.rect(12.0, y - 14.5, (W - 12) as f32, 29.0, look.c("band", Rgb([255, 255, 255])), look.a("band", 9));
        }
        if let Some(f) = frac {
            cv.bar(210.0, y - 4.0, 340.0, y + 4.0, *f, look.c(id, *base), look.c("bar_track", look.muted));
        }
    }
    let mut img = cv.finish();
    if look.on("header") {
        text_anchor(&mut img, p, look.z("header", 19.0), 18.0, 24.0, &look.t("header", "SENSORS"), look.c("header", look.accent), &mono, "lm", false);
    }
    if look.on("clock") {
        text_anchor(&mut img, p, look.z("clock", 19.0), (W - 18) as f32, 24.0, &look.t("clock", &data.clock), look.c("clock", look.text), &mono, "rm", false);
    }
    let mut y = 62.0;
    for (i, (id, label, val, _frac, base)) in rows.iter().enumerate() {
        let group = match i {
            0..=2 => look.cpu_label.as_str(),
            3..=4 | 6 => look.gpu_label.as_str(),
            _ => "",
        };
        if look.on(id) {
            text_anchor(&mut img, p, look.z(id, 19.0), 22.0, y, &format!("{} {}", group, label).trim().to_uppercase(), look.c(id, *base), &mono, "lm", false);
            text_anchor(&mut img, p, look.z("value", 19.0), (W - 22) as f32, y, val, look.c("value", look.text), &mono, "rm", false);
        }
        y += 29.0;
    }
    img
}

fn some_pct(v: Option<f64>) -> Option<f64> {
    v
}

fn cartoes(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", look.bg));
    let cards: [(String, Option<f64>, String, Rgb<u8>, &Vec<f64>, f64, f64); 6] = [
        (format!("{} TEMP", look.cpu_label), Some(pct_temp(data.cpu_temp)), temp_str(data.cpu_temp, look), look.accent, &data.hist_temp, 20.0, 100.0),
        (format!("{} USE", look.cpu_label), Some(data.cpu_load / 100.0), pct_str(Some(data.cpu_load)), look.accent, &data.hist_load, 0.0, 100.0),
        (format!("{} TEMP", look.gpu_label), Some(pct_temp(data.gpu_temp)), temp_str(data.gpu_temp, look), look.accent2, &data.hist_temp2, 20.0, 100.0),
        (format!("{} USE", look.gpu_label), data.gpu_load.map(|v| v / 100.0), pct_str(data.gpu_load), look.accent2, &data.hist_load2, 0.0, 100.0),
        ("RAM".into(), Some(data.ram_load / 100.0), pct_str(Some(data.ram_load)), Rgb([120, 230, 140]), &data.hist_load, 0.0, 100.0),
        ("DOWNLOAD".into(), Some((data.net_down * 10.0) / 100.0), rate_str(data.net_down), Rgb([255, 190, 60]), &data.hist_load, 0.0, 100.0),
    ];
    let ids = ["cpu_temp", "cpu_use", "gpu_temp", "gpu_use", "ram", "net"];
    for (i, (_label, _frac, _v, base, hist, vmin, vmax)) in cards.iter().enumerate() {
        let x0 = 14.0 + (i % 2) as f32 * 230.0;
        let y0 = 58.0 + (i / 2) as f32 * 140.0;
        if look.on("card_bg") {
            cv.rrect(x0, y0, 222.0, 132.0, 16.0, look.c("card_bg", Rgb([255, 255, 255])), look.a("card_bg", 14));
        }
        let id = ids[i];
        if !look.on(id) {
            continue;
        }
        let col = look.c(id, *base);
        cv.rrect_outline(x0, y0, 222.0, 132.0, 16.0, col, 70, 2.0);
        cv.sparkline(x0 + 10.0, y0 + 76.0, x0 + 212.0, y0 + 122.0, hist, col, *vmin, *vmax, 45, 2.0);
    }
    let mut img = cv.finish();
    header(&mut img, p, look, data);
    for (i, (label, _frac, val, base, _h, _min, _max)) in cards.iter().enumerate() {
        let id = ids[i];
        if !look.on(id) {
            continue;
        }
        let x0 = 14.0 + (i % 2) as f32 * 230.0;
        let y0 = 58.0 + (i / 2) as f32 * 140.0;
        text_anchor(&mut img, p, 18.0, x0 + 14.0, y0 + 20.0, label, look.c(id, *base), &look.semi(), "lm", true);
        text_anchor(&mut img, p, look.z("value", 42.0), x0 + 14.0, y0 + 66.0, val, look.c("value", look.text), &look.bold(), "ls", true);
    }
    img
}

fn termometro(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", look.bg));
    let top = 84.0;
    let bot = 340.0;
    for (x, side, temp, base) in [
        (150.0, "cpu", data.cpu_temp, look.accent),
        (330.0, "gpu", data.gpu_temp, look.accent2),
    ] {
        let id_tube = format!("{side}_tube");
        let id_fill = format!("{side}_fill");
        let id_ticks = format!("{side}_ticks");
        let frac = pct_temp(temp) as f32;
        let tc = look.tc(&id_fill, temp);
        if look.on(&id_tube) {
            let tube = look.c(&id_tube, Rgb([255, 255, 255]));
            let a = look.a(&id_tube, 22);
            cv.rrect(x - 22.0, top, 44.0, bot + 10.0 - top, 22.0, tube, a);
            cv.rrect_outline(x - 22.0, top, 44.0, bot + 10.0 - top, 22.0, tube, 90, 2.0);
            cv.circle(x, bot + 38.0, 44.0, tube, a);
            cv.line(x - 8.0, top + 18.0, x - 8.0, bot - 10.0, tube, 70, 4.0);
        }
        if look.on(&id_fill) {
            let lvl = bot - (bot - top - 16.0) * frac;
            cv.rrect(x - 13.0, lvl, 26.0, bot + 20.0 - lvl, 13.0, tc, 255);
            cv.circle(x, bot + 38.0, 35.0, tc, 255);
        }
        if look.on(&id_ticks) {
            for k in 0..8 {
                let yy = bot - (bot - top - 16.0) * (k as f32 * 10.0) / 75.0;
                cv.line(x + 28.0, yy, x + if k % 2 == 0 { 40.0 } else { 34.0 }, yy, look.c(&id_ticks, Rgb([255, 255, 255])), look.a(&id_ticks, 140), 2.0);
            }
        }
        let _ = base;
    }
    let mut img = cv.finish();
    header(&mut img, p, look, data);
    for (x, side, label, temp, load, base) in [
        (150.0, "cpu", &look.cpu_label, data.cpu_temp, Some(data.cpu_load), look.accent),
        (330.0, "gpu", &look.gpu_label, data.gpu_temp, data.gpu_load, look.accent2),
    ] {
        let id_ticks = format!("{side}_ticks");
        let id_label = format!("{side}_label");
        let id_value = format!("{side}_value");
        let id_use = format!("{side}_use");
        if look.on(&id_ticks) {
            for k in 0..8 {
                let yy = bot - (bot - top - 16.0) * (k as f32 * 10.0) / 75.0;
                if k % 2 == 0 {
                    let v = if look.unit == "F" { (20 + k as i32 * 10) as f32 * 9.0 / 5.0 + 32.0 } else { (20 + k as i32 * 10) as f32 };
                    text_anchor(&mut img, p, 16.0, x + 46.0, yy, &format!("{v:.0}"), look.c(&id_ticks, look.muted), &look.semi(), "lm", true);
                }
            }
        }
        if look.on(&id_value) {
            text_anchor(&mut img, p, look.z(&id_value, 30.0), x, bot + 38.0, &temp_str(temp, look), look.c(&id_value, look.text), &look.bold(), "mm", true);
        }
        if look.on(&id_label) {
            text_anchor(&mut img, p, look.z(&id_label, 26.0), x - 60.0, 66.0, &look.t(&id_label, label), look.c(&id_label, base), &look.bold(), "lm", true);
        }
        if look.on(&id_use) {
            text_anchor(&mut img, p, look.z(&id_use, 22.0), x, 450.0, &format!("USE {}", pct_str(load)), look.c(&id_use, look.muted), &look.semi(), "mm", true);
        }
    }
    img
}

fn cronografo(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", look.bg));
    if look.on("dial") {
        cv.circle(240.0, 240.0, 222.0, look.c("dial", Rgb([14, 16, 22])), 255);
    }
    for i in 0..60 {
        let major = i % 5 == 0;
        let id = if major { "tick_major" } else { "tick_minor" };
        if !look.on(id) {
            continue;
        }
        let a = (-90.0 + i as f32 * 6.0).to_radians();
        let r1 = if major { 196.0 } else { 206.0 };
        let c = look.c(id, if major { look.text } else { look.muted });
        cv.line(240.0 + r1 * a.cos(), 240.0 + r1 * a.sin(), 240.0 + 214.0 * a.cos(), 240.0 + 214.0 * a.sin(), c, look.a(id, 230), if major { 3.0 } else { 1.0 });
    }
    for (sx, sy, side, load, temp, base) in [
        (150.0, 250.0, "sub_cpu", Some(data.cpu_load), data.cpu_temp, look.accent),
        (330.0, 250.0, "sub_gpu", data.gpu_load, data.gpu_temp, look.accent2),
        (240.0, 350.0, "sub_ram", Some(data.ram_load), None, Rgb([120, 230, 140])),
    ] {
        if !look.on(side) {
            continue;
        }
        let col = look.c(side, base);
        cv.arc(sx, sy, 52.0, 4.0, 135.0, 405.0, look.muted, look.muted, 90, false, false, 48);
        let frac = if let Some(t) = temp { pct_temp(Some(t)) } else { pct_load(load) };
        cv.arc(sx, sy, 52.0, 4.0, 135.0, 135.0 + 270.0 * frac as f32, col, col, 255, false, false, 48);
        let ang = (135.0 + 270.0 * frac as f32).to_radians();
        cv.line(sx - 8.0 * ang.cos(), sy - 8.0 * ang.sin(), sx + 44.0 * ang.cos(), sy + 44.0 * ang.sin(), col, 255, 3.0);
    }
    let sec = data.now.second() as f32 + data.now.nanosecond() as f32 / 1e9;
    let mins = data.now.minute() as f32 + sec / 60.0;
    let hrs = (data.now.hour() % 12) as f32 + mins / 60.0;
    for (id, ang, len, w, base) in [
        ("hand_hour", (hrs * 30.0 - 90.0).to_radians(), 112.0, 10.0, look.text),
        ("hand_min", (mins * 6.0 - 90.0).to_radians(), 170.0, 6.0, look.text),
        ("hand_sec", (sec * 6.0 - 90.0).to_radians(), 196.0, 2.0, look.accent),
    ] {
        if look.on(id) {
            cv.line(240.0 - 16.0 * ang.cos(), 240.0 - 16.0 * ang.sin(), 240.0 + len * ang.cos(), 240.0 + len * ang.sin(), look.c(id, base), 255, w);
        }
    }
    if look.on("center") {
        cv.circle(240.0, 240.0, 9.0, look.c("center", look.accent), 255);
        cv.circle(240.0, 240.0, 3.0, Rgb([20, 20, 24]), 255);
    }
    let mut img = cv.finish();
    if look.on("numeral") {
        for (num, x, y) in [("12", 240.0, 70.0), ("3", 410.0, 240.0), ("9", 70.0, 240.0)] {
            text_anchor(&mut img, p, look.z("numeral", 30.0), x, y, num, look.c("numeral", look.text), &look.bold(), "mm", true);
        }
    }
    for (sx, sy, id, label, temp, load, base) in [
        (150.0, 250.0, "sub_cpu", look.cpu_label.as_str(), data.cpu_temp, Some(data.cpu_load), look.accent),
        (330.0, 250.0, "sub_gpu", look.gpu_label.as_str(), data.gpu_temp, data.gpu_load, look.accent2),
        (240.0, 350.0, "sub_ram", "RAM", None, Some(data.ram_load), Rgb([120, 230, 140])),
    ] {
        if !look.on(id) {
            continue;
        }
        let id_label = match id {
            "sub_cpu" => "sub_cpu_label",
            "sub_gpu" => "sub_gpu_label",
            _ => "sub_ram_label",
        };
        let col = look.c(id, base);
        if look.on(id_label) {
            text_anchor(&mut img, p, 15.0, sx, sy - 18.0, &look.t(id_label, label), look.c(id_label, col), &look.bold(), "mm", true);
        }
        let v = if let Some(t) = temp { temp_str(Some(t), look) } else { pct_str(load) };
        text_anchor(&mut img, p, look.z("sub_value", 17.0), sx, sy + 26.0, &v, look.c("sub_value", look.text), &look.bold(), "mm", true);
    }
    if look.on("date") {
        let date = format!("{} {:02}", data.now.format("%a").to_string().to_uppercase(), data.now.day());
        text_anchor(&mut img, p, look.z("date", 18.0), 240.0, 150.0, &look.t("date", &date), look.c("date", look.accent), &look.bold(), "mm", true);
    }
    img
}

fn radar(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", Rgb([0, 18, 14])));
    let (cx, cy, r) = (240.0, 254.0, 196.0);
    let green = look.accent;
    if look.on("rings") {
        for f in [r / 3.0, 2.0 * r / 3.0, r] {
            cv.arc(cx, cy, f, 2.0, 0.0, 360.0, look.c("rings", green), look.c("rings", green), look.a("rings", 90), false, false, 96);
        }
    }
    if look.on("cross") {
        cv.line(cx - r, cy, cx + r, cy, look.c("cross", green), look.a("cross", 60), 1.0);
        cv.line(cx, cy - r, cx, cy + r, look.c("cross", green), look.a("cross", 60), 1.0);
    }
    let sweep = ((data.now.timestamp_millis() as f64 / 1000.0) * 90.0 % 360.0) as f32;
    if look.on("sweep") {
        let sc = look.c("sweep", green);
        let max_a = look.a("sweep", 110) as f32;
        for k in 0..18 {
            let a1 = sweep - k as f32 * 3.0;
            let alpha = (max_a * (1.0 - k as f32 / 18.0).powi(2)) as u8;
            cv.pie(cx, cy, r, a1 - 3.0, a1, sc, alpha);
        }
        let a = sweep.to_radians();
        cv.line(cx, cy, cx + r * a.cos(), cy + r * a.sin(), sc, 255, 3.0);
    }
    let pts: [(&str, Option<f64>, Option<u32>, f32); 6] = [
        (look.cpu_label.as_str(), Some(data.cpu_load), None, 200.0),
        (look.gpu_label.as_str(), data.gpu_load, None, 300.0),
        ("RAM", Some(data.ram_load), None, 60.0),
        ("VRAM", data.vram_used.zip(data.vram_total).map(|(u, t)| if t > 0.0 { u / t * 100.0 } else { 0.0 }), None, 130.0),
        (look.cpu_label.as_str(), None, data.cpu_temp, 250.0),
        (look.gpu_label.as_str(), None, data.gpu_temp, 20.0),
    ];
    if look.on("blips") {
        for (label, load, temp, ang) in pts {
            let frac = if let Some(t) = temp { pct_temp(Some(t)) } else { pct_load(load) };
            let rr = r * frac.max(0.05) as f32 * 0.92;
            let (px, py) = (cx + rr * ang.to_radians().cos(), cy + rr * ang.to_radians().sin());
            let since = (sweep - ang).rem_euclid(360.0);
            let glow = (1.0 - since / 300.0).max(0.3);
            let base = if since < 20.0 { Rgb([255, 255, 255]) } else { green };
            let col = if let Some(c) = look.style.color("blips") { c } else { mix(Rgb([0, 0, 0]), base, glow) };
            cv.circle(px, py, 6.0, col, 255);
        }
    }
    let mut img = cv.finish();
    header(&mut img, p, look, data);
    if look.on("labels") {
        for (label, load, temp, ang) in pts {
            let frac = if let Some(t) = temp { pct_temp(Some(t)) } else { pct_load(load) };
            let rr = r * frac.max(0.05) as f32 * 0.92;
            let (px, py) = (cx + rr * ang.to_radians().cos(), cy + rr * ang.to_radians().sin());
            let val = if let Some(t) = temp { temp_str(Some(t), look) } else { pct_str(load) };
            text_anchor(&mut img, p, look.z("labels", 16.0), px + 10.0, py - 12.0, &format!("{label} {val}"), look.c("labels", green), &look.bold(), "lm", true);
        }
    }
    img
}

fn vidro(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", Rgb([10, 10, 18])));
    if look.on("glow_a") {
        cv.circle(60.0, 120.0, 190.0, look.c("glow_a", look.accent), look.a("glow_a", 220));
    }
    if look.on("glow_b") {
        cv.circle(420.0, 380.0, 170.0, look.c("glow_b", look.accent2), look.a("glow_b", 220));
    }
    if look.on("glow_c") {
        cv.circle(300.0, 20.0, 130.0, look.c("glow_c", mix(look.accent, look.accent2, 0.5)), look.a("glow_c", 180));
    }
    let img = cv.finish();
    let blurred = blur(&img, 50);
    let mut cv = Cv::from_rgb(&blurred);
    let boxes = [(16.0, 60.0, 232.0, 290.0), (248.0, 60.0, 464.0, 290.0), (16.0, 306.0, 464.0, 464.0)];
    for (x0, y0, x1, y1) in boxes {
        if look.on("card_fill") {
            cv.rrect(x0, y0, x1 - x0, y1 - y0, 22.0, look.c("card_fill", Rgb([255, 255, 255])), look.a("card_fill", 18));
        }
        if look.on("card_outline") {
            cv.rrect_outline(x0, y0, x1 - x0, y1 - y0, 22.0, look.c("card_outline", Rgb([255, 255, 255])), look.a("card_outline", 90), 2.0);
        }
    }
    if look.on("bar") {
        for (x0, y0, x1, _y1) in boxes.iter().take(2) {
            cv.bar(x0 + 24.0, y0 + 200.0, x1 - 24.0, y0 + 208.0, if *x0 < 100.0 { data.cpu_load / 100.0 } else { data.gpu_load.unwrap_or(0.0) / 100.0 }, look.c("bar", Rgb([255, 255, 255])), look.c("bar", Rgb([255, 255, 255])));
        }
    }
    let mut img = cv.finish();
    let white = Rgb([255, 255, 255]);
    if look.on("title") {
        text_anchor(&mut img, p, look.z("title", 24.0), 28.0, 24.0, &look.t("title", &look.title.to_uppercase()), look.c("title", white), &look.bold(), "lm", true);
    }
    if look.on("clock") {
        text_anchor(&mut img, p, look.z("clock", 24.0), (W - 28) as f32, 24.0, &look.t("clock", &data.clock), look.c("clock", white), &look.bold(), "rm", true);
    }
    for (i, (x0, y0, x1, _y1)) in boxes.iter().take(2).enumerate() {
        let side = if i == 0 { "cpu" } else { "gpu" };
        let (label, temp, load) = if i == 0 { (&look.cpu_label, data.cpu_temp, Some(data.cpu_load)) } else { (&look.gpu_label, data.gpu_temp, data.gpu_load) };
        let id_label = format!("{side}_label");
        let id_value = format!("{side}_value");
        let id_use = format!("{side}_use");
        if look.on(&id_label) {
            text_anchor(&mut img, p, 26.0, x0 + 20.0, y0 + 30.0, &look.t(&id_label, label), look.c(&id_label, white), &look.bold(), "lm", true);
        }
        if look.on(&id_value) {
            text_anchor(&mut img, p, look.z(&id_value, 84.0), (x0 + x1) / 2.0, y0 + 140.0, &temp_str(temp, look), look.c(&id_value, white), &look.bold(), "ms", true);
        }
        if look.on(&id_use) {
            text_anchor(&mut img, p, look.z(&id_use, 22.0), (x0 + x1) / 2.0, y0 + 178.0, &format!("USE {}", pct_str(load)), look.c(&id_use, Rgb([235, 235, 245])), &look.semi(), "mm", true);
        }
    }
    let (x0, y0, x1, _y1) = boxes[2];
    for (i, (id, label, val, frac)) in [
        ("ram", "RAM", pct_str(Some(data.ram_load)), data.ram_load / 100.0),
        ("vram", "VRAM", match (data.vram_used, data.vram_total) { (Some(u), Some(t)) => format!("{u:.1} / {t:.0}"), _ => "--".into() }, data.vram_used.zip(data.vram_total).map(|(u, t)| if t > 0.0 { u / t } else { 0.0 }).unwrap_or(0.0)),
        ("net", "NET", rate_str(data.net_down), (data.net_down * 10.0) / 100.0),
    ].iter().enumerate() {
        let id_label = format!("{id}_label");
        let id_value = format!("{id}_value");
        let cxx = x0 + (x1 - x0) * (i as f32 + 0.5) / 3.0;
        if look.on(&id_label) {
            text_anchor(&mut img, p, look.z(&id_label, 20.0), cxx, y0 + 40.0, &look.t(&id_label, label), look.c(&id_label, Rgb([235, 235, 245])), &look.bold(), "mm", true);
        }
        if look.on(&id_value) {
            text_anchor(&mut img, p, look.z(&id_value, 40.0), cxx, y0 + 112.0, val, look.c(&id_value, white), &look.bold(), "ms", true);
        }
        if look.on("bar") {
            let mut cv2 = Cv::from_rgb(&img);
            cv2.bar(cxx - 52.0, y0 + 124.0, cxx + 52.0, y0 + 130.0, *frac, look.c("bar", white), look.c("bar", white));
            img = cv2.finish();
        }
    }
    img
}

fn rpg(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut small = RgbImage::new(160, 160);
    look.el("bg_outer");
    let outer = look.c("bg_outer", Rgb([24, 32, 120]));
    fill_img_rect(&mut small, 0, 0, 160, 160, outer);
    fill_img_rect(&mut small, 3, 3, 154, 154, look.c("bg_inner", Rgb([248, 248, 248])));
    look.el("bg_outer");
    fill_img_rect(&mut small, 6, 6, 148, 148, outer);
    fill_img_rect(&mut small, 6, 6, 148, 1, look.c("frame_light", Rgb([150, 150, 200])));
    let mono = look.mono();
    if look.on("title") {
        let t = look.t("title", "STATUS");
        text_anchor(&mut small, p, 13.0, 12.0, 8.0, &t, look.c("title", Rgb([255, 220, 80])), &mono, "tl", true);
    }
    if look.on("clock") {
        let t = look.t("clock", &data.now.format("%H:%M").to_string());
        text_anchor(&mut small, p, 11.0, 148.0, 12.0, &t, look.c("clock", Rgb([248, 248, 248])), &mono, "ra", false);
    }
    let rows = [
        (look.cpu_label.as_str(), data.cpu_temp, Some(data.cpu_load)),
        (look.gpu_label.as_str(), data.gpu_temp, data.gpu_load),
        ("RAM", None, Some(data.ram_load)),
        ("VRAM", None, data.vram_used.zip(data.vram_total).map(|(u, t)| if t > 0.0 { u / t * 100.0 } else { 0.0 })),
    ];
    for (i, (label, temp, load)) in rows.iter().enumerate() {
        let y = 34 + i as i32 * 29;
        let frac = if let Some(t) = temp { pct_temp(Some(*t)) } else { pct_load(*load) };
        let hp = 1.0 - frac;
        let col = if let Some(c) = look.style.color("bar_fill") {
            c
        } else if hp > 0.5 {
            Rgb([80, 220, 80])
        } else if hp > 0.2 {
            Rgb([240, 200, 40])
        } else {
            Rgb([230, 50, 40])
        };
        if look.on("label") {
            text_anchor(&mut small, p, 11.0, 12.0, y as f32, &label[..label.len().min(4)].to_uppercase(), look.c("label", Rgb([248, 248, 248])), &mono, "tl", true);
        }
        if look.on("value") {
            let right = if let Some(t) = temp { format!("{} {:.0}/100", temp_str(Some(*t), look), frac * 100.0) } else { format!("{:.0}/100", frac * 100.0) };
            text_anchor(&mut small, p, 11.0, 148.0, y as f32 + 4.0, &right, look.c("value", Rgb([248, 248, 248])), &mono, "ra", false);
        }
        if look.on("bar_bg") {
            fill_img_rect(&mut small, 12, y + 14, 136, 5, look.c("bar_bg", Rgb([10, 10, 40])));
            fill_img_rect(&mut small, 12, y + 14, 136, 1, look.c("bar_bg", Rgb([248, 248, 248])));
        }
        let w = ((136.0 * hp) as i32).max(0);
        if w > 0 && look.on("bar_fill") {
            fill_img_rect(&mut small, 13, y + 15, w - 1, 3, col);
        }
    }
    scale_bounds(3.0);
    image::imageops::resize(&small, W as u32, H as u32, image::imageops::FilterType::Nearest)
}

fn fill_img_rect(img: &mut RgbImage, x: i32, y: i32, w: i32, h: i32, c: Rgb<u8>) {
    add_bounds(x as f32, y as f32, w as f32, h as f32);
    let (ox, oy) = off();
    let x = x + ox as i32;
    let y = y + oy as i32;
    for yy in y..y + h {
        for xx in x..x + w {
            if xx >= 0 && yy >= 0 && (xx as u32) < img.width() && (yy as u32) < img.height() {
                img.put_pixel(xx as u32, yy as u32, c);
            }
        }
    }
}

fn barras(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.c("bg", look.bg));
    let items = [
        ("cpu", look.cpu_label.clone(), data.cpu_load / 100.0, data.cpu_temp, look.accent),
        ("gpu", look.gpu_label.clone(), data.gpu_load.unwrap_or(0.0) / 100.0, data.gpu_temp, look.accent2),
        ("ram", "RAM".into(), data.ram_load / 100.0, None, Rgb([120, 230, 140])),
        ("vram", "VRAM".into(), data.vram_used.zip(data.vram_total).map(|(u, t)| if t > 0.0 { u / t } else { 0.0 }).unwrap_or(0.0), None, Rgb([255, 190, 60])),
    ];
    let (bw, gap, top, bottom) = (84.0, 28.0, 120.0, 400.0);
    let x0 = (W as f32 - (4.0 * bw + 3.0 * gap)) / 2.0;
    for (i, (id, _label, frac, _temp, base)) in items.iter().enumerate() {
        if !look.on(id) {
            continue;
        }
        let x = x0 + i as f32 * (bw + gap);
        let col = look.c(id, *base);
        if look.on("track") {
            cv.rrect(x, top, bw, bottom - top, 14.0, look.c("track", look.muted), look.a("track", 35));
        }
        look.el(id);
        let h = (bottom - top) * frac.clamp(0.02, 1.0) as f32;
        let steps = 18;
        for s in 0..steps {
            let y1 = bottom - h * s as f32 / steps as f32;
            let y0 = bottom - h * (s + 1) as f32 / steps as f32;
            let cc = mix(col, Rgb([255, 255, 255]), (s as f32 / steps as f32) * 0.35);
            cv.rect(x, y0, bw, y1 - y0 + 1.0, cc, 235);
        }
    }
    let mut img = cv.finish();
    header(&mut img, p, look, data);
    for (i, (id, label, frac, temp, base)) in items.iter().enumerate() {
        if !look.on(id) {
            continue;
        }
        let x = x0 + i as f32 * (bw + gap);
        if look.on("percent") {
            text_anchor(&mut img, p, look.z("percent", 26.0), x + bw / 2.0, top - 22.0, &format!("{:.0}%", frac * 100.0), look.c("percent", look.text), &look.bold(), "mm", true);
        }
        text_anchor(&mut img, p, 22.0, x + bw / 2.0, bottom + 26.0, label, look.c(id, *base), &look.bold(), "mm", true);
        if let (Some(t), true) = (temp, look.on("temp")) {
            text_anchor(&mut img, p, look.z("temp", 26.0), x + bw / 2.0, bottom + 56.0, &temp_str(Some(*t), look), look.tc("temp", Some(*t)), &look.bold(), "mm", true);
        }
    }
    img
}

pub fn animated(name: &str) -> bool {
    matches!(name, "radar" | "cronografo" | "anel_unico")
}

pub fn render(name: &str, look: &Look, data: &Data, p: &Painter) -> Option<RgbImage> {
    reset_bounds();
    Some(match name {
        "neon" => neon(look, data, p),
        "grade" => grade(look, data, p),
        "graphs" => graphs(look, data, p),
        "aneis" => aneis(look, data, p),
        "minimal" => minimal(look, data, p),
        "compact" => compact(look, data, p),
        "terminal" => terminal(look, data, p),
        "hud" => hud(look, data, p),
        "led" => led(look, data, p),
        "velocimetro" => velocimetro(look, data, p),
        "relogio" => relogio(look, data, p),
        "anel_unico" => anel_unico(look, data, p),
        "lista" => lista(look, data, p),
        "cartoes" => cartoes(look, data, p),
        "termometro" => termometro(look, data, p),
        "cronografo" => cronografo(look, data, p),
        "radar" => radar(look, data, p),
        "vidro" => vidro(look, data, p),
        "rpg" => rpg(look, data, p),
        "barras" => barras(look, data, p),
        _ => return None,
    })
}
