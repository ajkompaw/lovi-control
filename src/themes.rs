//! Procedural port of the Digoo LCD Studio themes.
//! Pure Rust (tiny-skia paths + ab_glyph text); no Python and no external assets
//! beyond the bundled OFL fonts. Coordinates, colours and glow follow the
//! original drawings, with English labels and configurable accents.

use crate::{parse_color, Config, Hist, Painter, Stats, W, H};
use image::{Rgb, RgbImage};
use std::collections::VecDeque;
use chrono::{Datelike, Timelike};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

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
        }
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
        self.pm
            .as_mut()
            .fill_path(path, &pt(c, a), FillRule::Winding, Transform::identity(), None);
    }
    fn stroke_path(&mut self, path: &Path, c: Rgb<u8>, a: u8, w: f32) {
        let st = Stroke {
            width: w,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        self.pm
            .as_mut()
            .stroke_path(path, &pt(c, a), &st, Transform::identity(), None);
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
                self.pm
                    .as_mut()
                    .stroke_path(&p, &pt(c1, alpha), &st, Transform::identity(), None);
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
                self.pm
                    .as_mut()
                    .stroke_path(&p, &pt(col, alpha), &st, Transform::identity(), None);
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
    if !title.is_empty() {
        text_anchor(img, p, 24.0, 28.0, 24.0, &title, look.accent, &look.bold(), "lm", true);
    }
    text_anchor(img, p, 24.0, (W - 28) as f32, 24.0, &data.clock, look.text, &look.bold(), "rm", true);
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
    let mut cv = Cv::new(look.bg);
    cv.sparkline(0.0, 168.0, W as f32, 236.0, &data.hist_load, look.accent, 0.0, 100.0, 45, 2.0);
    let gpu_hist = data.hist_load.clone();
    cv.sparkline(0.0, 408.0, W as f32, 476.0, &data.hist_load2, look.accent2, 0.0, 100.0, 45, 2.0);
    cv.line(30.0, 240.0, (W - 30) as f32, 240.0, look.muted, 90, 2.0);
    let mut img = cv.finish();
    let extra_cpu = format!("{:.2} GHz", data.cpu_clock);
    let extra_gpu = data
        .gpu_power
        .map(|v| format!("{v} W"))
        .unwrap_or_else(|| "--".into());
    for (y0, label, temp, load, extra, col) in [
        (0.0, &look.cpu_label, data.cpu_temp, data.cpu_load, extra_cpu, look.accent),
        (240.0, &look.gpu_label, data.gpu_temp, data.gpu_load.unwrap_or(0.0), extra_gpu, look.accent2),
    ] {
        text_anchor(&mut img, p, 28.0, 30.0, y0 + 26.0, label, col, &look.bold(), "lm", true);
        text_anchor(&mut img, p, 24.0, (W - 30) as f32, y0 + 26.0, &extra, look.muted, &look.bold(), "rm", true);
        glow_text(&mut img, p, 112.0, 26.0, y0 + 150.0, &temp_str(temp, look), col, &look.bold(), "ls", 9, 1, look.glow);
        text_anchor(&mut img, p, 54.0, (W - 30) as f32, y0 + 118.0, &pct_str(Some(load)), look.text, &look.bold(), "rs", true);
        text_anchor(&mut img, p, 20.0, (W - 30) as f32, y0 + 144.0, "USE", look.muted, &look.semi(), "rs", true);
    }
    img
}

fn grade(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.bg);
    let pad = 14.0;
    let gap = 12.0;
    let tw = (W as f32 - pad * 2.0 - gap) / 2.0;
    let th = (H as f32 - pad * 2.0 - gap * 2.0) / 3.0;
    let cards = [
        (format!("{} TEMP", look.cpu_label), data.cpu_temp, Some(pct_temp(data.cpu_temp)), look.accent, temp_str(data.cpu_temp, look)),
        (format!("{} USE", look.cpu_label), None, Some(data.cpu_load / 100.0), look.accent, pct_str(Some(data.cpu_load))),
        (format!("{} TEMP", look.gpu_label), data.gpu_temp, data.gpu_temp.map(|_| pct_temp(data.gpu_temp)), look.accent2, temp_str(data.gpu_temp, look)),
        (format!("{} USE", look.gpu_label), None, data.gpu_load.map(|v| v / 100.0), look.accent2, pct_str(data.gpu_load)),
        ("RAM".into(), None, Some(data.ram_load / 100.0), Rgb([120, 230, 140]), pct_str(Some(data.ram_load))),
        ("DOWNLOAD".into(), None, Some((data.net_down * 10.0) / 100.0), Rgb([255, 190, 60]), rate_str(data.net_down)),
    ];
    for (i, (label, _tk, frac, col, _val)) in cards.iter().enumerate() {
        let x0 = pad + (i % 2) as f32 * (tw + gap);
        let y0 = pad + (i / 2) as f32 * (th + gap);
        cv.rrect(x0, y0, tw, th, 18.0, Rgb([255, 255, 255]), 14);
        cv.rrect_outline(x0, y0, tw, th, 18.0, *col, 70, 2.0);
        if let Some(f) = frac {
            cv.bar(x0 + 16.0, y0 + th - 22.0, x0 + tw - 16.0, y0 + th - 14.0, *f, *col, look.muted);
        }
    }
    let mut img = cv.finish();
    for (i, (label, _tk, _frac, col, val)) in cards.iter().enumerate() {
        let x0 = pad + (i % 2) as f32 * (tw + gap);
        let y0 = pad + (i / 2) as f32 * (th + gap);
        text_anchor(&mut img, p, 19.0, x0 + 16.0, y0 + 24.0, label, *col, &look.semi(), "lm", true);
        text_anchor(&mut img, p, 60.0, x0 + 16.0, y0 + 100.0, val, look.text, &look.bold(), "ls", true);
    }
    img
}

fn graphs(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.bg);
    for (y0, _label, _tk, _lk, col) in [
        (64.0, "CPU", data.cpu_temp, Some(data.cpu_load), look.accent),
        (268.0, "GPU", data.gpu_temp, data.gpu_load, look.accent2),
    ] {
        cv.rrect(16.0, y0, (W - 16) as f32, 196.0, 18.0, Rgb([255, 255, 255]), 12);
        cv.rrect_outline(16.0, y0, (W - 16) as f32, 196.0, 18.0, col, 60, 2.0);
        for g in 1..4 {
            let yy = y0 + 60.0 + 130.0 * g as f32 / 4.0;
            cv.line(24.0, yy, (W - 24) as f32, yy, look.muted, 30, 1.0);
        }
        let load_hist = if y0 < 200.0 { &data.hist_load } else { &data.hist_load2 };
        let temp_hist = if y0 < 200.0 { &data.hist_temp } else { &data.hist_temp2 };
        cv.sparkline(24.0, y0 + 60.0, (W - 24) as f32, y0 + 190.0, load_hist, col, 0.0, 100.0, 55, 3.0);
        cv.sparkline(24.0, y0 + 60.0, (W - 24) as f32, y0 + 190.0, temp_hist, look.text, 20.0, 100.0, 0, 2.0);
    }
    let mut img = cv.finish();
    header(&mut img, p, look, data);
    for (y0, label, tk, lk, col) in [
        (64.0, &look.cpu_label, data.cpu_temp, Some(data.cpu_load), look.accent),
        (268.0, &look.gpu_label, data.gpu_temp, data.gpu_load, look.accent2),
    ] {
        text_anchor(&mut img, p, 28.0, 32.0, y0 + 30.0, label, col, &look.bold(), "lm", true);
        text_anchor(&mut img, p, 42.0, 250.0, y0 + 44.0, &temp_str(tk, look), temp_color(tk, look), &look.bold(), "rs", true);
        text_anchor(&mut img, p, 42.0, (W - 32) as f32, y0 + 44.0, &pct_str(lk), look.text, &look.bold(), "rs", true);
    }
    text_anchor(&mut img, p, 16.0, (W / 2) as f32, 470.0, "white line = temperature  |  area = use", look.muted, &look.semi(), "mm", false);
    img
}

fn aneis(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.bg);
    for (cx, cy, temp, load, col) in [
        (124.0, 196.0, data.cpu_temp, Some(data.cpu_load), look.accent),
        (356.0, 196.0, data.gpu_temp, data.gpu_load, look.accent2),
    ] {
        cv.arc(cx, cy, 104.0, 15.0, 135.0, 405.0, look.muted, look.muted, 55, true, false, 72);
        let frac = pct_temp(temp);
        if frac > 0.0 {
            let tc = temp_color(temp, look);
            cv.arc(cx, cy, 104.0, 15.0, 135.0, 135.0 + 270.0 * frac as f32, tc, tc, 255, true, false, 96);
        }
        cv.arc(cx, cy, 80.0, 6.0, 135.0, 405.0, look.muted, look.muted, 45, true, false, 72);
        if let Some(l) = load {
            let f = (l / 100.0).clamp(0.0, 1.0) as f32;
            cv.arc(cx, cy, 80.0, 6.0, 135.0, 135.0 + 270.0 * f, col, col, 230, true, false, 96);
        }
    }
    let y = 334.0;
    for (label, frac, col) in [
        ("RAM", data.ram_load / 100.0, look.accent),
        ("VRAM", data.vram_used.zip(data.vram_total).map(|(u, t)| if t > 0.0 { u / t } else { 0.0 }).unwrap_or(0.0), look.accent2),
    ] {
        cv.bar(28.0, y + 16.0, (W - 28) as f32, y + 26.0, frac, col, look.muted);
    }
    let mut img = cv.finish();
    header(&mut img, p, look, data);
    for (cx, cy, temp, load, col, label) in [
        (124.0, 196.0, data.cpu_temp, Some(data.cpu_load), look.accent, &look.cpu_label),
        (356.0, 196.0, data.gpu_temp, data.gpu_load, look.accent2, &look.gpu_label),
    ] {
        text_anchor(&mut img, p, 26.0, cx, cy - 50.0, label, col, &look.bold(), "mm", true);
        text_anchor(&mut img, p, 66.0, cx + 6.0, cy + 4.0, &temp_str(temp, look), look.text, &look.bold(), "mm", true);
        text_anchor(&mut img, p, 20.0, cx, cy + 58.0, &format!("USE {}", pct_str(load)), look.muted, &look.semi(), "mm", true);
    }
    text_anchor(&mut img, p, 20.0, 28.0, 334.0, "RAM", look.muted, &look.semi(), "lm", true);
    text_anchor(&mut img, p, 20.0, (W - 28) as f32, 334.0, &format!("{:.1} / {:.0} GB", data.ram_used, data.ram_total), look.text, &look.semi(), "rm", true);
    text_anchor(&mut img, p, 20.0, 28.0, 384.0, "VRAM", look.muted, &look.semi(), "lm", true);
    let vt = match (data.vram_used, data.vram_total) {
        (Some(u), Some(t)) => format!("{u:.1} / {t:.0} GB"),
        _ => "--".into(),
    };
    text_anchor(&mut img, p, 20.0, (W - 28) as f32, 384.0, &vt, look.text, &look.semi(), "rm", true);
    let left = format!("{}  {}%", look.cpu_label, data.cpu_load.round() as i64);
    let right = data.gpu_power.map(|v| format!("{}  {} W", look.gpu_label, v)).unwrap_or_default();
    text_anchor(&mut img, p, 22.0, 28.0, 448.0, &left, look.text, &look.semi(), "lm", true);
    text_anchor(&mut img, p, 22.0, (W - 28) as f32, 448.0, &right, look.text, &look.semi(), "rm", true);
    img
}

fn minimal(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.bg);
    cv.arc(240.0, 240.0, 226.0, 10.0, 0.0, 360.0, look.muted, look.muted, 40, false, false, 96);
    let frac = pct_temp(data.cpu_temp);
    if frac > 0.0 {
        let tc = temp_color(data.cpu_temp, look);
        cv.arc(240.0, 240.0, 226.0, 10.0, -90.0, -90.0 + 360.0 * frac as f32, tc, mix(tc, Rgb([255, 255, 255]), 0.25), 255, false, true, 120);
    }
    let mut img = cv.finish();
    text_anchor(&mut img, p, 40.0, 240.0, 96.0, &data.clock, look.muted, &look.bold(), "mm", true);
    text_anchor(&mut img, p, 30.0, 240.0, 158.0, &look.cpu_label, look.accent, &look.bold(), "mm", true);
    text_anchor(&mut img, p, 150.0, 250.0, 268.0, &temp_str(data.cpu_temp, look), look.text, &look.bold(), "mm", true);
    text_anchor(&mut img, p, 34.0, 240.0, 370.0, &format!("{}  {}", look.gpu_label, temp_str(data.gpu_temp, look)), look.accent2, &look.bold(), "mm", true);
    text_anchor(&mut img, p, 22.0, 240.0, 410.0, &format!("USE {}  |  {}", pct_str(Some(data.cpu_load)), pct_str(data.gpu_load)), look.muted, &look.semi(), "mm", true);
    img
}

fn compact(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.bg);
    cv.rrect(330.0, 14.0, 136.0, 48.0, 16.0, Rgb([0, 0, 0]), 140);
    cv.rrect(14.0, 348.0, (W - 14) as f32, 118.0, 22.0, Rgb([0, 0, 0]), 150);
    cv.line(240.0, 362.0, 240.0, 452.0, look.muted, 80, 2.0);
    let half = ((W - 28) / 2) as i32;
    for (i, (lk, col)) in [(Some(data.cpu_load), look.accent), (data.gpu_load, look.accent2)].iter().enumerate() {
        let x0 = 14 + i as i32 * half;
        cv.bar((x0 + 22) as f32, 442.0, (x0 + half - 22) as f32, 450.0, lk.map(|v| v / 100.0).unwrap_or(0.0), *col, look.muted);
    }
    let mut img = cv.finish();
    text_anchor(&mut img, p, 30.0, (W - 24) as f32, 39.0, &data.clock, look.text, &look.bold(), "rm", true);
    for (i, (label, temp, load, col)) in [
        (&look.cpu_label, data.cpu_temp, Some(data.cpu_load), look.accent),
        (&look.gpu_label, data.gpu_temp, data.gpu_load, look.accent2),
    ].iter().enumerate() {
        let x0 = 14 + i as i32 * half;
        text_anchor(&mut img, p, 22.0, (x0 + 22) as f32, 362.0, label, *col, &look.bold(), "lm", true);
        text_anchor(&mut img, p, 40.0, (x0 + 22) as f32, 400.0, &temp_str(*temp, look), temp_color(*temp, look), &look.bold(), "mm", true);
        text_anchor(&mut img, p, 30.0, (x0 + half - 22) as f32, 396.0, &pct_str(*load), look.text, &look.bold(), "rs", true);
    }
    img
}

fn terminal(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(Rgb([2, 10, 4]));
    for y in (0..H).step_by(3) {
        cv.rect(0.0, y as f32, W as f32, 1.0, Rgb([0, 0, 0]), 70);
    }
    let mut img = cv.finish();
    let green = Rgb([64, 255, 120]);
    let dim = Rgb([30, 120, 60]);
    let mono = look.mono();
    text_anchor(&mut img, p, 26.0, 26.0, 30.0, &format!("> {}", look.title.to_uppercase()), green, &mono, "lm", false);
    text_anchor(&mut img, p, 26.0, (W - 26) as f32, 30.0, &data.clock, green, &mono, "rm", false);
    let rows = [
        ("CPU", format!("{}  {}", temp_str(data.cpu_temp, look), pct_str(Some(data.cpu_load)))),
        ("GPU", format!("{}  {}", temp_str(data.gpu_temp, look), pct_str(data.gpu_load))),
        ("RAM", pct_str(Some(data.ram_load))),
        ("VRAM", match (data.vram_used, data.vram_total) { (Some(u), Some(t)) => format!("{u:.1} / {t:.0} GB"), _ => "--".into() }),
        ("CLK", format!("{:.2} GHz", data.cpu_clock)),
        ("PWR", data.gpu_power.map(|v| format!("{v} W")).unwrap_or_else(|| "--".into())),
    ];
    for (i, (label, val)) in rows.iter().enumerate() {
        let y = 80.0 + i as f32 * 40.0;
        text_anchor(&mut img, p, 26.0, 26.0, y, label, green, &mono, "lm", false);
        text_anchor(&mut img, p, 26.0, 120.0, y, val, green, &mono, "lm", false);
    }
    for (i, key) in ["cpu_load", "gpu_load", "ram_load"].iter().enumerate() {
        let v = match *key {
            "cpu_load" => data.cpu_load,
            "gpu_load" => data.gpu_load.unwrap_or(0.0),
            _ => data.ram_load,
        };
        let n = ((v / 100.0).clamp(0.0, 1.0) * 14.0) as usize;
        let bar = "#".repeat(n) + &".".repeat(14 - n);
        text_anchor(&mut img, p, 20.0, 300.0, 110.0 + i as f32 * 40.0, &bar, dim, &mono, "lm", false);
    }
    text_anchor(&mut img, p, 26.0, 26.0, 420.0, "> _", green, &mono, "lm", false);
    img
}

fn hud(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(Rgb([8, 8, 14]));
    for y in (0..H).step_by(24) {
        cv.rect(0.0, y as f32, W as f32, 1.0, Rgb([255, 255, 255]), 10);
    }
    let yellow = Rgb([255, 214, 0]);
    let cyan = look.accent;
    cv.poly(&[(0.0, 0.0), (W as f32, 0.0), (W as f32, 50.0), (450.0, 64.0), (0.0, 64.0)], yellow, 255, true);
    let panel = |cv: &mut Cv, x0: f32, y0: f32, x1: f32, y1: f32, col: Rgb<u8>| {
        let pts = [
            (x0 + 18.0, y0), (x1, y0), (x1, y1 - 18.0), (x1 - 18.0, y1), (x0, y1), (x0, y0 + 18.0),
        ];
        cv.poly(&pts, col, 22, true);
        cv.poly(&pts, col, 230, false);
    };
    panel(&mut cv, 16.0, 86.0, 232.0, 290.0, cyan);
    panel(&mut cv, 248.0, 86.0, 464.0, 290.0, yellow);
    for (i, col) in [cyan, yellow].iter().enumerate() {
        let f = if i == 0 { data.cpu_load } else { data.gpu_load.unwrap_or(0.0) };
        let n = ((f / 100.0) * 10.0).round() as i32;
        for s in 0..10 {
            let on = s < n;
            cv.rect(34.0 + i as f32 * 232.0 + s as f32 * 18.0, 244.0, 12.0, 22.0, if on { *col } else { Rgb([60, 60, 70]) }, 255);
        }
    }
    panel(&mut cv, 16.0, 306.0, 464.0, 464.0, cyan);
    cv.bar(130.0, 332.0, 330.0, 340.0, data.ram_load / 100.0, yellow, look.muted);
    cv.bar(130.0, 374.0, 330.0, 382.0, data.vram_used.zip(data.vram_total).map(|(u, t)| if t > 0.0 { u / t } else { 0.0 }).unwrap_or(0.0), yellow, look.muted);
    cv.bar(130.0, 416.0, 330.0, 424.0, (data.net_down * 10.0) / 100.0, yellow, look.muted);
    let mut img = cv.finish();
    let title = if look.show_title {
        look.title.to_uppercase()
    } else {
        "SYSTEM".to_string()
    };
    text_anchor(&mut img, p, 28.0, 20.0, 32.0, &title, Rgb([10, 10, 14]), &look.bold(), "lm", true);
    text_anchor(&mut img, p, 26.0, (W - 44) as f32, 32.0, &data.clock, Rgb([10, 10, 14]), &look.bold(), "rm", true);
    for (i, (label, temp, load, col)) in [
        (&look.cpu_label, data.cpu_temp, Some(data.cpu_load), cyan),
        (&look.gpu_label, data.gpu_temp, data.gpu_load, yellow),
    ].iter().enumerate() {
        let x0 = 16.0 + i as f32 * 232.0;
        text_anchor(&mut img, p, 24.0, x0 + 18.0, 112.0, label, *col, &look.bold(), "lm", true);
        text_anchor(&mut img, p, 78.0, x0 + 18.0, 210.0, &temp_str(*temp, look), look.text, &look.bold(), "ls", true);
        text_anchor(&mut img, p, 22.0, x0 + 198.0, 112.0, &pct_str(*load), Rgb([220, 220, 230]), &look.semi(), "rm", true);
    }
    for (i, (label, val)) in [
        ("RAM", pct_str(Some(data.ram_load))),
        ("VRAM", match (data.vram_used, data.vram_total) { (Some(u), Some(t)) => format!("{u:.1} / {t:.0} GB"), _ => "--".into() }),
        ("NET", rate_str(data.net_down)),
    ].iter().enumerate() {
        let y = 340.0 + i as f32 * 42.0;
        text_anchor(&mut img, p, 22.0, 36.0, y, label, cyan, &look.bold(), "lm", true);
        text_anchor(&mut img, p, 22.0, (W - 36) as f32, y, val, look.text, &look.bold(), "rm", true);
    }
    img
}

fn led(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(Rgb([6, 4, 4]));
    let mut img = cv.finish();
    let red = Rgb([255, 60, 40]);
    let cyan = Rgb([60, 220, 255]);
    for (i, (label, temp, load, col)) in [
        (&look.cpu_label, data.cpu_temp, Some(data.cpu_load), red),
        (&look.gpu_label, data.gpu_temp, data.gpu_load, cyan),
    ].iter().enumerate() {
        let y = 150.0 + i as f32 * 200.0;
        text_anchor(&mut img, p, 28.0, 30.0, y - 60.0, label, *col, &look.bold(), "lm", true);
        text_anchor(&mut img, p, 26.0, 30.0, y - 26.0, &pct_str(*load), Rgb([200, 200, 200]), &look.semi(), "lm", true);
        glow_text(&mut img, p, 130.0, (W - 110) as f32, y, &temp_str(*temp, look), *col, &look.bold(), "rm", 10, 2, look.glow);
        text_anchor(&mut img, p, 30.0, (W - 96) as f32, y - 44.0, &format!("\u{00b0}{}", look.unit), *col, &look.bold(), "lm", true);
    }
    text_anchor(&mut img, p, 30.0, (W / 2) as f32, 452.0, &data.clock, Rgb([255, 170, 60]), &look.bold(), "mm", true);
    img
}

fn velocimetro(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.bg);
    for (cx, cy, load, col) in [
        (124.0, 210.0, Some(data.cpu_load), look.accent),
        (356.0, 210.0, data.gpu_load, look.accent2),
    ] {
        let r = 100.0;
        cv.arc(cx, cy, r, 4.0, 150.0, 390.0, look.muted, look.muted, 90, false, false, 96);
        cv.arc(cx, cy, r, 4.0, 150.0 + 240.0 * 0.75, 390.0, Rgb([255, 59, 59]), Rgb([255, 59, 59]), 200, false, false, 72);
        for i in 0..=10 {
            let a = (150.0 + 24.0 * i as f32).to_radians();
            let r1 = r - 8.0;
            let r2 = r - if i % 5 == 0 { 22.0 } else { 15.0 };
            cv.line(cx + r1 * a.cos(), cy + r1 * a.sin(), cx + r2 * a.cos(), cy + r2 * a.sin(), look.text, 200, if i % 5 == 0 { 3.0 } else { 2.0 });
        }
        let frac = load.map(|l| (l / 100.0).clamp(0.0, 1.0) as f32).unwrap_or(0.0);
        cv.arc(cx, cy, r + 12.0, 8.0, 150.0, 150.0 + 240.0 * frac.max(0.01), col, col, 240, false, false, 96);
        let ang = (150.0 + 240.0 * frac).to_radians();
        let tip = (cx + (r - 26.0) * ang.cos(), cy + (r - 26.0) * ang.sin());
        let perp = ang + std::f32::consts::PI / 2.0;
        let base1 = (cx + 6.0 * perp.cos(), cy + 6.0 * perp.sin());
        let base2 = (cx - 6.0 * perp.cos(), cy - 6.0 * perp.sin());
        cv.poly(&[base1, tip, base2], col, 255, true);
        cv.circle(cx, cy, 11.0, look.text, 255);
    }
    let mut img = cv.finish();
    header(&mut img, p, look, data);
    for (cx, cy, temp, load, col, label) in [
        (124.0, 210.0, data.cpu_temp, Some(data.cpu_load), look.accent, &look.cpu_label),
        (356.0, 210.0, data.gpu_temp, data.gpu_load, look.accent2, &look.gpu_label),
    ] {
        text_anchor(&mut img, p, 24.0, cx, cy - 38.0, label, col, &look.bold(), "mm", true);
        text_anchor(&mut img, p, 34.0, cx, cy + 58.0, &pct_str(load), look.text, &look.bold(), "mm", true);
        text_anchor(&mut img, p, 52.0, cx, cy + 128.0, &temp_str(temp, look), temp_color(temp, look), &look.bold(), "mm", true);
    }
    text_anchor(&mut img, p, 22.0, (W / 2) as f32, 452.0, &format!("RAM {}   |   NET {}", pct_str(Some(data.ram_load)), rate_str(data.net_down)), look.muted, &look.semi(), "mm", true);
    img
}

fn relogio(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.bg);
    let sec = data.now.second() as f32 + data.now.nanosecond() as f32 / 1e9;
    cv.arc(240.0, 240.0, 222.0, 6.0, 0.0, 360.0, look.muted, look.muted, 40, false, false, 120);
    cv.arc(240.0, 240.0, 222.0, 6.0, -90.0, -90.0 + 360.0 * sec / 60.0, look.accent, look.accent, 255, false, false, 60);
    for i in 0..60 {
        let a = (-90.0 + i as f32 * 6.0).to_radians();
        let r1 = if i % 5 == 0 { 206.0 } else { 210.0 };
        let c = if i % 5 == 0 { look.text } else { look.muted };
        cv.line(240.0 + r1 * a.cos(), 240.0 + r1 * a.sin(), 240.0 + 214.0 * a.cos(), 240.0 + 214.0 * a.sin(), c, 200, 2.0);
    }
    let mut img = cv.finish();
    glow_text(&mut img, p, 128.0, 240.0, 222.0, &data.clock, look.text, &look.bold(), "mm", 8, 1, look.glow);
    let date = format!("{}, {:02} {}", data.now.format("%a").to_string().to_uppercase(), data.now.day(), data.now.format("%b").to_string().to_uppercase());
    text_anchor(&mut img, p, 30.0, 240.0, 300.0, &date, look.accent, &look.bold(), "mm", true);
    text_anchor(&mut img, p, 20.0, 176.0, 364.0, &look.cpu_label, look.muted, &look.bold(), "mm", true);
    text_anchor(&mut img, p, 32.0, 176.0, 392.0, &temp_str(data.cpu_temp, look), temp_color(data.cpu_temp, look), &look.bold(), "mm", true);
    text_anchor(&mut img, p, 20.0, 304.0, 364.0, &look.gpu_label, look.muted, &look.bold(), "mm", true);
    text_anchor(&mut img, p, 32.0, 304.0, 392.0, &temp_str(data.gpu_temp, look), temp_color(data.gpu_temp, look), &look.bold(), "mm", true);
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
    let mut cv = Cv::new(look.bg);
    cv.arc(240.0, 240.0, 206.0, 28.0, 0.0, 360.0, look.muted, look.muted, 38, false, false, 120);
    if frac > 0.0 {
        cv.arc(240.0, 240.0, 206.0, 28.0, -90.0, -90.0 + 360.0 * frac.max(0.02) as f32, c1, c2, 255, false, true, 120);
    }
    let mut img = cv.finish();
    text_anchor(&mut img, p, 34.0, 240.0, 142.0, label, c1, &look.bold(), "mm", true);
    text_anchor(&mut img, p, 150.0, 250.0, 300.0, &temp_str(temp, look), look.text, &look.bold(), "ms", true);
    text_anchor(&mut img, p, 28.0, 240.0, 350.0, &format!("USE {}", pct_str(load)), look.muted, &look.semi(), "mm", true);
    for i in 0..2 {
        let x = 228.0 + i as f32 * 24.0;
        let on = (i == 1) == gpu;
        let mut dot = Cv::from_rgb(&img);
        dot.circle(x, 395.0, 5.0, if on { c1 } else { look.muted }, if on { 255 } else { 90 });
        img = dot.finish();
    }
    img
}

fn lista(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(Rgb([8, 10, 14]));
    let mono = look.mono();
    let green = Rgb([120, 230, 140]);
    let rows = [
        ("TEMP", temp_str(data.cpu_temp, look), some_pct(data.cpu_temp.map(|t| ((t as f64 - 20.0) / 75.0).clamp(0.0, 1.0))), look.accent),
        ("USE", pct_str(Some(data.cpu_load)), Some(data.cpu_load / 100.0), look.accent),
        ("CLK", format!("{:.2} GHz", data.cpu_clock), Some((data.cpu_clock / 5.8).clamp(0.0, 1.0)), look.accent),
        ("TEMP", temp_str(data.gpu_temp, look), some_pct(data.gpu_temp.map(|t| ((t as f64 - 20.0) / 75.0).clamp(0.0, 1.0))), look.accent2),
        ("USE", pct_str(data.gpu_load), data.gpu_load.map(|v| v / 100.0), look.accent2),
        ("VRAM", match (data.vram_used, data.vram_total) { (Some(u), Some(t)) => format!("{u:.1} / {t:.0} GB"), _ => "--".into() }, data.vram_used.zip(data.vram_total).map(|(u, t)| if t > 0.0 { u / t } else { 0.0 }), green),
        ("PWR", data.gpu_power.map(|v| format!("{v} W")).unwrap_or_else(|| "--".into()), Some(data.gpu_power.unwrap_or(0) as f64 / 300.0), look.accent2),
        ("RAM", pct_str(Some(data.ram_load)), Some(data.ram_load / 100.0), green),
        ("DISK", pct_str(Some(data.disk_pct)), Some(data.disk_pct / 100.0), green),
        ("DOWN", rate_str(data.net_down), Some((data.net_down * 10.0) / 100.0), green),
    ];
    for (i, (_label, _v, frac, col)) in rows.iter().enumerate() {
        let y = 62.0 + i as f32 * 29.0;
        if i % 2 == 0 {
            cv.rect(12.0, y - 14.5, (W - 12) as f32, 29.0, Rgb([255, 255, 255]), 9);
        }
        if let Some(f) = frac {
            cv.bar(210.0, y - 4.0, 340.0, y + 4.0, *f, *col, look.muted);
        }
    }
    let mut img = cv.finish();
    text_anchor(&mut img, p, 19.0, 18.0, 24.0, "SENSORS", look.accent, &mono, "lm", false);
    text_anchor(&mut img, p, 19.0, (W - 18) as f32, 24.0, &data.clock, look.text, &mono, "rm", false);
    let mut y = 62.0;
    for (i, (label, val, _frac, col)) in rows.iter().enumerate() {
        let group = match i {
            0..=2 => look.cpu_label.as_str(),
            3..=4 | 6 => look.gpu_label.as_str(),
            _ => "",
        };
        text_anchor(&mut img, p, 19.0, 22.0, y, &format!("{} {}", group, label).trim().to_uppercase(), *col, &mono, "lm", false);
        text_anchor(&mut img, p, 19.0, (W - 22) as f32, y, val, look.text, &mono, "rm", false);
        y += 29.0;
    }
    img
}

fn some_pct(v: Option<f64>) -> Option<f64> {
    v
}

fn cartoes(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.bg);
    let cards: [(String, Option<u32>, Option<f64>, String, Rgb<u8>, &Vec<f64>, f64, f64); 6] = [
        (format!("{} TEMP", look.cpu_label), data.cpu_temp, Some(pct_temp(data.cpu_temp)), temp_str(data.cpu_temp, look), look.accent, &data.hist_temp, 20.0, 100.0),
        (format!("{} USE", look.cpu_label), None, Some(data.cpu_load / 100.0), pct_str(Some(data.cpu_load)), look.accent, &data.hist_load, 0.0, 100.0),
        (format!("{} TEMP", look.gpu_label), data.gpu_temp, Some(pct_temp(data.gpu_temp)), temp_str(data.gpu_temp, look), look.accent2, &data.hist_temp2, 20.0, 100.0),
        (format!("{} USE", look.gpu_label), None, data.gpu_load.map(|v| v / 100.0), pct_str(data.gpu_load), look.accent2, &data.hist_load2, 0.0, 100.0),
        ("RAM".into(), None, Some(data.ram_load / 100.0), pct_str(Some(data.ram_load)), Rgb([120, 230, 140]), &data.hist_load, 0.0, 100.0),
        ("DOWNLOAD".into(), None, Some((data.net_down * 10.0) / 100.0), rate_str(data.net_down), Rgb([255, 190, 60]), &data.hist_load, 0.0, 100.0),
    ];
    for (i, (_label, _t, _frac, _v, col, hist, vmin, vmax)) in cards.iter().enumerate() {
        let x0 = 14.0 + (i % 2) as f32 * 230.0;
        let y0 = 58.0 + (i / 2) as f32 * 140.0;
        cv.rrect(x0, y0, 222.0, 132.0, 16.0, Rgb([255, 255, 255]), 14);
        cv.rrect_outline(x0, y0, 222.0, 132.0, 16.0, *col, 70, 2.0);
        cv.sparkline(x0 + 10.0, y0 + 76.0, x0 + 212.0, y0 + 122.0, hist, *col, *vmin, *vmax, 45, 2.0);
    }
    let mut img = cv.finish();
    header(&mut img, p, look, data);
    for (i, (label, _t, _frac, val, col, _h, _min, _max)) in cards.iter().enumerate() {
        let x0 = 14.0 + (i % 2) as f32 * 230.0;
        let y0 = 58.0 + (i / 2) as f32 * 140.0;
        text_anchor(&mut img, p, 18.0, x0 + 14.0, y0 + 20.0, label, *col, &look.semi(), "lm", true);
        text_anchor(&mut img, p, 42.0, x0 + 14.0, y0 + 66.0, val, look.text, &look.bold(), "ls", true);
    }
    img
}

fn termometro(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.bg);
    let top = 84.0;
    let bot = 340.0;
    for (x, label, temp, load, col) in [
        (150.0, &look.cpu_label, data.cpu_temp, Some(data.cpu_load), look.accent),
        (330.0, &look.gpu_label, data.gpu_temp, data.gpu_load, look.accent2),
    ] {
        let frac = pct_temp(temp) as f32;
        let tc = temp_color(temp, look);
        cv.rrect(x - 22.0, top, 44.0, bot + 10.0 - top, 22.0, Rgb([255, 255, 255]), 22);
        cv.rrect_outline(x - 22.0, top, 44.0, bot + 10.0 - top, 22.0, Rgb([255, 255, 255]), 90, 2.0);
        cv.circle(x, bot + 38.0, 44.0, Rgb([255, 255, 255]), 22);
        let lvl = bot - (bot - top - 16.0) * frac;
        cv.rrect(x - 13.0, lvl, 26.0, bot + 20.0 - lvl, 13.0, tc, 255);
        cv.circle(x, bot + 38.0, 35.0, tc, 255);
        cv.line(x - 8.0, top + 18.0, x - 8.0, bot - 10.0, Rgb([255, 255, 255]), 70, 4.0);
        for k in 0..8 {
            let yy = bot - (bot - top - 16.0) * (k as f32 * 10.0) / 75.0;
            cv.line(x + 28.0, yy, x + if k % 2 == 0 { 40.0 } else { 34.0 }, yy, Rgb([255, 255, 255]), 140, 2.0);
        }
        let _ = label;
        let _ = load;
        let _ = col;
    }
    let mut img = cv.finish();
    header(&mut img, p, look, data);
    for (x, label, temp, load, col) in [
        (150.0, &look.cpu_label, data.cpu_temp, Some(data.cpu_load), look.accent),
        (330.0, &look.gpu_label, data.gpu_temp, data.gpu_load, look.accent2),
    ] {
        for k in 0..8 {
            let yy = bot - (bot - top - 16.0) * (k as f32 * 10.0) / 75.0;
            if k % 2 == 0 {
                let v = if look.unit == "F" { (20 + k as i32 * 10) as f32 * 9.0 / 5.0 + 32.0 } else { (20 + k as i32 * 10) as f32 };
                text_anchor(&mut img, p, 16.0, x + 46.0, yy, &format!("{v:.0}"), look.muted, &look.semi(), "lm", true);
            }
        }
        text_anchor(&mut img, p, 30.0, x, bot + 38.0, &temp_str(temp, look), Rgb([255, 255, 255]), &look.bold(), "mm", true);
        text_anchor(&mut img, p, 26.0, x - 60.0, 66.0, label, col, &look.bold(), "lm", true);
        text_anchor(&mut img, p, 22.0, x, 450.0, &format!("USE {}", pct_str(load)), look.muted, &look.semi(), "mm", true);
    }
    img
}

fn cronografo(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.bg);
    cv.circle(240.0, 240.0, 222.0, Rgb([14, 16, 22]), 255);
    for i in 0..60 {
        let a = (-90.0 + i as f32 * 6.0).to_radians();
        let r1 = if i % 5 == 0 { 196.0 } else { 206.0 };
        let c = if i % 5 == 0 { look.text } else { look.muted };
        cv.line(240.0 + r1 * a.cos(), 240.0 + r1 * a.sin(), 240.0 + 214.0 * a.cos(), 240.0 + 214.0 * a.sin(), c, 230, if i % 5 == 0 { 3.0 } else { 1.0 });
    }
    for (sx, sy, load, temp, col) in [
        (150.0, 250.0, Some(data.cpu_load), data.cpu_temp, look.accent),
        (330.0, 250.0, data.gpu_load, data.gpu_temp, look.accent2),
        (240.0, 350.0, Some(data.ram_load), None, Rgb([120, 230, 140])),
    ] {
        cv.arc(sx, sy, 52.0, 4.0, 135.0, 405.0, look.muted, look.muted, 90, false, false, 48);
        let frac = if let Some(t) = temp { pct_temp(Some(t)) } else { pct_load(load) };
        cv.arc(sx, sy, 52.0, 4.0, 135.0, 135.0 + 270.0 * frac as f32, col, col, 255, false, false, 48);
        let ang = (135.0 + 270.0 * frac as f32).to_radians();
        cv.line(sx - 8.0 * ang.cos(), sy - 8.0 * ang.sin(), sx + 44.0 * ang.cos(), sy + 44.0 * ang.sin(), col, 255, 3.0);
    }
    let sec = data.now.second() as f32 + data.now.nanosecond() as f32 / 1e9;
    let mins = data.now.minute() as f32 + sec / 60.0;
    let hrs = (data.now.hour() % 12) as f32 + mins / 60.0;
    for (ang, len, w) in [((hrs * 30.0 - 90.0).to_radians(), 112.0, 10.0), ((mins * 6.0 - 90.0).to_radians(), 170.0, 6.0), ((sec * 6.0 - 90.0).to_radians(), 196.0, 2.0)] {
        cv.line(240.0 - 16.0 * ang.cos(), 240.0 - 16.0 * ang.sin(), 240.0 + len * ang.cos(), 240.0 + len * ang.sin(), if w < 3.0 { look.accent } else { look.text }, 255, w);
    }
    cv.circle(240.0, 240.0, 9.0, look.accent, 255);
    cv.circle(240.0, 240.0, 3.0, Rgb([20, 20, 24]), 255);
    let mut img = cv.finish();
    for (num, x, y) in [("12", 240.0, 70.0), ("3", 410.0, 240.0), ("9", 70.0, 240.0)] {
        text_anchor(&mut img, p, 30.0, x, y, num, look.text, &look.bold(), "mm", true);
    }
    for (sx, sy, label, temp, load, col) in [
        (150.0, 250.0, look.cpu_label.as_str(), data.cpu_temp, Some(data.cpu_load), look.accent),
        (330.0, 250.0, look.gpu_label.as_str(), data.gpu_temp, data.gpu_load, look.accent2),
        (240.0, 350.0, "RAM", None, Some(data.ram_load), Rgb([120, 230, 140])),
    ] {
        text_anchor(&mut img, p, 15.0, sx, sy - 18.0, label, col, &look.bold(), "mm", true);
        let v = if let Some(t) = temp { temp_str(Some(t), look) } else { pct_str(load) };
        text_anchor(&mut img, p, 17.0, sx, sy + 26.0, &v, look.text, &look.bold(), "mm", true);
    }
    let date = format!("{} {:02}", data.now.format("%a").to_string().to_uppercase(), data.now.day());
    text_anchor(&mut img, p, 18.0, 240.0, 150.0, &date, look.accent, &look.bold(), "mm", true);
    img
}

fn radar(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(Rgb([0, 18, 14]));
    let (cx, cy, r) = (240.0, 254.0, 196.0);
    let green = look.accent;
    for f in [r / 3.0, 2.0 * r / 3.0, r] {
        cv.arc(cx, cy, f, 2.0, 0.0, 360.0, green, green, 90, false, false, 96);
    }
    cv.line(cx - r, cy, cx + r, cy, green, 60, 1.0);
    cv.line(cx, cy - r, cx, cy + r, green, 60, 1.0);
    let sweep = ((data.now.timestamp_millis() as f64 / 1000.0) * 90.0 % 360.0) as f32;
    for k in 0..18 {
        let a1 = sweep - k as f32 * 3.0;
        let alpha = (110.0 * (1.0 - k as f32 / 18.0).powi(2)) as u8;
        cv.pie(cx, cy, r, a1 - 3.0, a1, green, alpha);
    }
    let a = sweep.to_radians();
    cv.line(cx, cy, cx + r * a.cos(), cy + r * a.sin(), green, 255, 3.0);
    let pts: [(&str, Option<f64>, Option<u32>, f32); 6] = [
        (look.cpu_label.as_str(), Some(data.cpu_load), None, 200.0),
        (look.gpu_label.as_str(), data.gpu_load, None, 300.0),
        ("RAM", Some(data.ram_load), None, 60.0),
        ("VRAM", data.vram_used.zip(data.vram_total).map(|(u, t)| if t > 0.0 { u / t * 100.0 } else { 0.0 }), None, 130.0),
        (look.cpu_label.as_str(), None, data.cpu_temp, 250.0),
        (look.gpu_label.as_str(), None, data.gpu_temp, 20.0),
    ];
    for (label, load, temp, ang) in pts {
        let frac = if let Some(t) = temp { pct_temp(Some(t)) } else { pct_load(load) };
        let rr = r * frac.max(0.05) as f32 * 0.92;
        let (px, py) = (cx + rr * ang.to_radians().cos(), cy + rr * ang.to_radians().sin());
        let since = (sweep - ang).rem_euclid(360.0);
        let glow = (1.0 - since / 300.0).max(0.3);
        let col = mix(Rgb([0, 0, 0]), if since < 20.0 { Rgb([255, 255, 255]) } else { green }, glow);
        cv.circle(px, py, 6.0, col, 255);
    }
    let mut img = cv.finish();
    header(&mut img, p, look, data);
    for (label, load, temp, ang) in pts {
        let frac = if let Some(t) = temp { pct_temp(Some(t)) } else { pct_load(load) };
        let rr = r * frac.max(0.05) as f32 * 0.92;
        let (px, py) = (cx + rr * ang.to_radians().cos(), cy + rr * ang.to_radians().sin());
        let val = if let Some(t) = temp { temp_str(Some(t), look) } else { pct_str(load) };
        text_anchor(&mut img, p, 16.0, px + 10.0, py - 12.0, &format!("{label} {val}"), green, &look.bold(), "lm", true);
    }
    img
}

fn vidro(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(Rgb([10, 10, 18]));
    cv.circle(60.0, 120.0, 190.0, look.accent, 220);
    cv.circle(420.0, 380.0, 170.0, look.accent2, 220);
    cv.circle(300.0, 20.0, 130.0, mix(look.accent, look.accent2, 0.5), 180);
    let img = cv.finish();
    let blurred = blur(&img, 50);
    let mut cv = Cv::from_rgb(&blurred);
    let boxes = [(16.0, 60.0, 232.0, 290.0), (248.0, 60.0, 464.0, 290.0), (16.0, 306.0, 464.0, 464.0)];
    for (x0, y0, x1, y1) in boxes {
        cv.rrect(x0, y0, x1 - x0, y1 - y0, 22.0, Rgb([255, 255, 255]), 18);
        cv.rrect_outline(x0, y0, x1 - x0, y1 - y0, 22.0, Rgb([255, 255, 255]), 90, 2.0);
    }
    for (x0, y0, x1, _y1) in boxes.iter().take(2) {
        cv.bar(x0 + 24.0, y0 + 200.0, x1 - 24.0, y0 + 208.0, if *x0 < 100.0 { data.cpu_load / 100.0 } else { data.gpu_load.unwrap_or(0.0) / 100.0 }, Rgb([255, 255, 255]), Rgb([255, 255, 255]));
    }
    let mut img = cv.finish();
    let white = Rgb([255, 255, 255]);
    text_anchor(&mut img, p, 24.0, 28.0, 24.0, &look.title.to_uppercase(), white, &look.bold(), "lm", true);
    text_anchor(&mut img, p, 24.0, (W - 28) as f32, 24.0, &data.clock, white, &look.bold(), "rm", true);
    for (i, (x0, y0, x1, _y1)) in boxes.iter().take(2).enumerate() {
        let (label, temp, load) = if i == 0 { (&look.cpu_label, data.cpu_temp, Some(data.cpu_load)) } else { (&look.gpu_label, data.gpu_temp, data.gpu_load) };
        text_anchor(&mut img, p, 26.0, x0 + 20.0, y0 + 30.0, label, white, &look.bold(), "lm", true);
        text_anchor(&mut img, p, 84.0, (x0 + x1) / 2.0, y0 + 140.0, &temp_str(temp, look), white, &look.bold(), "ms", true);
        text_anchor(&mut img, p, 22.0, (x0 + x1) / 2.0, y0 + 178.0, &format!("USE {}", pct_str(load)), Rgb([235, 235, 245]), &look.semi(), "mm", true);
    }
    let (x0, y0, x1, _y1) = boxes[2];
    for (i, (label, val, frac)) in [
        ("RAM", pct_str(Some(data.ram_load)), data.ram_load / 100.0),
        ("VRAM", match (data.vram_used, data.vram_total) { (Some(u), Some(t)) => format!("{u:.1} / {t:.0}"), _ => "--".into() }, data.vram_used.zip(data.vram_total).map(|(u, t)| if t > 0.0 { u / t } else { 0.0 }).unwrap_or(0.0)),
        ("NET", rate_str(data.net_down), (data.net_down * 10.0) / 100.0),
    ].iter().enumerate() {
        let cxx = x0 + (x1 - x0) * (i as f32 + 0.5) / 3.0;
        text_anchor(&mut img, p, 20.0, cxx, y0 + 40.0, label, Rgb([235, 235, 245]), &look.bold(), "mm", true);
        text_anchor(&mut img, p, 40.0, cxx, y0 + 112.0, val, white, &look.bold(), "ms", true);
        let mut cv2 = Cv::from_rgb(&img);
        cv2.bar(cxx - 52.0, y0 + 124.0, cxx + 52.0, y0 + 130.0, *frac, white, white);
        img = cv2.finish();
    }
    img
}

fn rpg(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut small = RgbImage::new(160, 160);
    fill_img_rect(&mut small, 0, 0, 160, 160, Rgb([24, 32, 120]));
    fill_img_rect(&mut small, 3, 3, 154, 154, Rgb([248, 248, 248]));
    fill_img_rect(&mut small, 6, 6, 148, 148, Rgb([24, 32, 120]));
    fill_img_rect(&mut small, 6, 6, 148, 1, Rgb([150, 150, 200]));
    let mono = look.mono();
    p.text(&mut small, 13.0, 12, 8, "STATUS", Rgb([255, 220, 80]), &mono, Some(true), None, None);
    text_anchor(&mut small, p, 11.0, 148.0, 12.0, &data.now.format("%H:%M").to_string(), Rgb([248, 248, 248]), &mono, "ra", false);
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
        let col = if hp > 0.5 { Rgb([80, 220, 80]) } else if hp > 0.2 { Rgb([240, 200, 40]) } else { Rgb([230, 50, 40]) };
        p.text(&mut small, 11.0, 12, y, &label[..label.len().min(4)].to_uppercase(), Rgb([248, 248, 248]), &mono, Some(true), None, None);
        let right = if let Some(t) = temp { format!("{} {:.0}/100", temp_str(Some(*t), look), frac * 100.0) } else { format!("{:.0}/100", frac * 100.0) };
        text_anchor(&mut small, p, 11.0, 148.0, y as f32 + 4.0, &right, Rgb([248, 248, 248]), &mono, "ra", false);
        fill_img_rect(&mut small, 12, y + 14, 136, 5, Rgb([10, 10, 40]));
        fill_img_rect(&mut small, 12, y + 14, 136, 1, Rgb([248, 248, 248]));
        let w = ((136.0 * hp) as i32).max(0);
        if w > 0 {
            fill_img_rect(&mut small, 13, y + 15, w - 1, 3, col);
        }
    }
    image::imageops::resize(&small, W as u32, H as u32, image::imageops::FilterType::Nearest)
}

fn fill_img_rect(img: &mut RgbImage, x: i32, y: i32, w: i32, h: i32, c: Rgb<u8>) {
    for yy in y..y + h {
        for xx in x..x + w {
            if xx >= 0 && yy >= 0 && (xx as u32) < img.width() && (yy as u32) < img.height() {
                img.put_pixel(xx as u32, yy as u32, c);
            }
        }
    }
}

fn barras(look: &Look, data: &Data, p: &Painter) -> RgbImage {
    let mut cv = Cv::new(look.bg);
    let items = [
        (look.cpu_label.clone(), data.cpu_load / 100.0, data.cpu_temp, look.accent),
        (look.gpu_label.clone(), data.gpu_load.unwrap_or(0.0) / 100.0, data.gpu_temp, look.accent2),
        ("RAM".into(), data.ram_load / 100.0, None, Rgb([120, 230, 140])),
        ("VRAM".into(), data.vram_used.zip(data.vram_total).map(|(u, t)| if t > 0.0 { u / t } else { 0.0 }).unwrap_or(0.0), None, Rgb([255, 190, 60])),
    ];
    let (bw, gap, top, bottom) = (84.0, 28.0, 120.0, 400.0);
    let x0 = (W as f32 - (4.0 * bw + 3.0 * gap)) / 2.0;
    for (i, (_label, frac, _temp, col)) in items.iter().enumerate() {
        let x = x0 + i as f32 * (bw + gap);
        cv.rrect(x, top, bw, bottom - top, 14.0, look.muted, 35);
        let h = (bottom - top) * frac.clamp(0.02, 1.0) as f32;
        let steps = 18;
        for s in 0..steps {
            let y1 = bottom - h * s as f32 / steps as f32;
            let y0 = bottom - h * (s + 1) as f32 / steps as f32;
            let cc = mix(*col, Rgb([255, 255, 255]), (s as f32 / steps as f32) * 0.35);
            cv.rect(x, y0, bw, y1 - y0 + 1.0, cc, 235);
        }
    }
    let mut img = cv.finish();
    header(&mut img, p, look, data);
    for (i, (label, frac, temp, col)) in items.iter().enumerate() {
        let x = x0 + i as f32 * (bw + gap);
        text_anchor(&mut img, p, 26.0, x + bw / 2.0, top - 22.0, &format!("{:.0}%", frac * 100.0), look.text, &look.bold(), "mm", true);
        text_anchor(&mut img, p, 22.0, x + bw / 2.0, bottom + 26.0, label, *col, &look.bold(), "mm", true);
        if let Some(t) = temp {
            text_anchor(&mut img, p, 26.0, x + bw / 2.0, bottom + 56.0, &temp_str(Some(*t), look), temp_color(Some(*t), look), &look.bold(), "mm", true);
        }
    }
    img
}

pub fn animated(name: &str) -> bool {
    matches!(name, "radar" | "cronografo" | "anel_unico")
}

pub fn render(name: &str, look: &Look, data: &Data, p: &Painter) -> Option<RgbImage> {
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
