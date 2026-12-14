// Per-element styling for the procedural Digoo themes.
// Shared by the daemon (src/themes.rs) and the GUI editor (src/bin/lovi-gui.rs).
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// One element override. Every field is optional: absent = theme default.
#[derive(Deserialize, Serialize, Clone, Default, Debug)]
pub struct Elem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glow: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dx: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dy: Option<f32>,
}

impl Elem {
    pub fn is_empty(&self) -> bool {
        self.color.is_none()
            && self.alpha.is_none()
            && self.glow.is_none()
            && self.size.is_none()
            && self.hidden.is_none()
            && self.text.is_none()
            && self.dx.is_none()
            && self.dy.is_none()
    }
}

#[derive(Clone, Default)]
pub struct Style {
    map: HashMap<String, Elem>,
}

impl Style {
    pub fn new(map: HashMap<String, Elem>) -> Self {
        Self { map }
    }
    pub fn get(&self, id: &str) -> Option<&Elem> {
        self.map.get(id)
    }
    pub fn set(&mut self, id: &str, e: Elem) {
        if e.is_empty() {
            self.map.remove(id);
        } else {
            self.map.insert(id.to_string(), e);
        }
    }
    pub fn hidden(&self, id: &str) -> bool {
        self.map.get(id).and_then(|e| e.hidden).unwrap_or(false)
    }
    pub fn color(&self, id: &str) -> Option<image::Rgb<u8>> {
        self.map
            .get(id)
            .and_then(|e| e.color.as_deref())
            .and_then(parse_hex)
    }
    pub fn alpha(&self, id: &str) -> Option<u8> {
        self.map.get(id).and_then(|e| e.alpha)
    }
    pub fn glow(&self, id: &str) -> Option<f32> {
        self.map.get(id).and_then(|e| e.glow)
    }
    pub fn size(&self, id: &str) -> Option<f32> {
        self.map.get(id).and_then(|e| e.size)
    }
    pub fn text(&self, id: &str) -> Option<&str> {
        self.map.get(id).and_then(|e| e.text.as_deref())
    }
    /// Pixel offset for an element, in 480x480 space.
    pub fn offset(&self, id: &str) -> (f32, f32) {
        match self.map.get(id) {
            Some(e) => (
                e.dx.unwrap_or(0.0).clamp(-480.0, 480.0),
                e.dy.unwrap_or(0.0).clamp(-480.0, 480.0),
            ),
            None => (0.0, 0.0),
        }
    }
}

pub fn parse_hex(s: &str) -> Option<image::Rgb<u8>> {
    let s = s.trim().trim_start_matches('#');
    let v = |i: usize| u8::from_str_radix(s.get(i..i + 2)?, 16).ok();
    match s.len() {
        6 => Some(image::Rgb([v(0)?, v(2)?, v(4)?])),
        3 => {
            let n = |i: usize| {
                let c = s.get(i..i + 1)?;
                u8::from_str_radix(&format!("{c}{c}"), 16).ok()
            };
            Some(image::Rgb([n(0)?, n(1)?, n(2)?]))
        }
        _ => None,
    }
}

pub fn to_hex(c: image::Rgb<u8>) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

pub const COLOR: u8 = 1;
pub const ALPHA: u8 = 2;
pub const GLOW: u8 = 4;
pub const SIZE: u8 = 8;
pub const TEXT: u8 = 16;
pub const HIDE: u8 = 32;
pub const C: u8 = COLOR | HIDE;
pub const CA: u8 = COLOR | ALPHA | HIDE;
pub const CS: u8 = COLOR | SIZE | HIDE;
pub const CST: u8 = COLOR | SIZE | HIDE | TEXT;
pub const CSG: u8 = COLOR | SIZE | GLOW | HIDE;
pub const CSGT: u8 = COLOR | SIZE | GLOW | HIDE | TEXT;
pub const T: u8 = SIZE | HIDE | TEXT;

#[derive(Clone, Copy, Serialize, Deserialize, Debug)]
pub struct ElementBounds {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub order: u32,
}

#[derive(Clone, Copy)]
pub struct ElemDef {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub kinds: u8,
}

macro_rules! e {
    ($id:expr, $label:expr, $group:expr, $k:expr) => {
        ElemDef { id: $id, label: $label, group: $group, kinds: $k }
    };
}

/// Elements a renderer exposes, in display order.
pub fn defs(renderer: &str) -> &'static [ElemDef] {
    match renderer {
        "neon" => &[
            e!("cpu_label", "CPU label", "CPU", CST),
            e!("cpu_temp", "CPU temperature", "CPU", CSG),
            e!("cpu_use", "CPU use %", "CPU", CS),
            e!("cpu_use_caption", "CPU use caption", "CPU", CST),
            e!("cpu_extra", "CPU clock", "CPU", CS),
            e!("cpu_graph", "CPU graph", "CPU", CA),
            e!("gpu_label", "GPU label", "GPU", CST),
            e!("gpu_temp", "GPU temperature", "GPU", CSG),
            e!("gpu_use", "GPU use %", "GPU", CS),
            e!("gpu_use_caption", "GPU use caption", "GPU", CST),
            e!("gpu_extra", "GPU power", "GPU", CS),
            e!("gpu_graph", "GPU graph", "GPU", CA),
            e!("divider", "Divider", "Frame", CA),
            e!("bg", "Background", "Frame", C),
        ],
        "grade" => &[
            e!("cpu_temp", "CPU temp card", "Cards", C),
            e!("cpu_use", "CPU use card", "Cards", C),
            e!("gpu_temp", "GPU temp card", "Cards", C),
            e!("gpu_use", "GPU use card", "Cards", C),
            e!("ram", "RAM card", "Cards", C),
            e!("net", "Download card", "Cards", C),
            e!("card_bg", "Card fill", "Frame", CA),
            e!("value", "Card values", "Text", CS),
            e!("bg", "Background", "Frame", C),
        ],
        "graphs" => &[
            e!("cpu_label", "CPU label", "CPU", CST),
            e!("cpu_temp", "CPU temperature", "CPU", CS),
            e!("cpu_use", "CPU use %", "CPU", CS),
            e!("cpu_graph", "CPU area graph", "CPU", CA),
            e!("cpu_temp_line", "CPU temperature line", "CPU", CA),
            e!("gpu_label", "GPU label", "GPU", CST),
            e!("gpu_temp", "GPU temperature", "GPU", CS),
            e!("gpu_use", "GPU use %", "GPU", CS),
            e!("gpu_graph", "GPU area graph", "GPU", CA),
            e!("gpu_temp_line", "GPU temperature line", "GPU", CA),
            e!("panel", "Panel fill", "Frame", CA),
            e!("grid", "Grid lines", "Frame", CA),
            e!("legend", "Legend", "Frame", CST),
            e!("title", "Title", "Header", CST),
            e!("clock", "Clock", "Header", CS),
            e!("bg", "Background", "Frame", C),
        ],
        "aneis" => &[
            e!("cpu_temp_ring", "CPU temperature ring", "CPU", C),
            e!("cpu_load_ring", "CPU load ring", "CPU", C),
            e!("cpu_label", "CPU label", "CPU", CST),
            e!("cpu_value", "CPU temperature value", "CPU", CS),
            e!("cpu_use", "CPU use", "CPU", CS),
            e!("gpu_temp_ring", "GPU temperature ring", "GPU", C),
            e!("gpu_load_ring", "GPU load ring", "GPU", C),
            e!("gpu_label", "GPU label", "GPU", CST),
            e!("gpu_value", "GPU temperature value", "GPU", CS),
            e!("gpu_use", "GPU use", "GPU", CS),
            e!("track", "Ring tracks", "Frame", CA),
            e!("ram_bar", "RAM bar", "Memory", C),
            e!("vram_bar", "VRAM bar", "Memory", C),
            e!("ram_text", "RAM text", "Memory", CS),
            e!("vram_text", "VRAM text", "Memory", CS),
            e!("footer", "Footer", "Frame", CS),
            e!("title", "Title", "Header", CST),
            e!("clock", "Clock", "Header", CS),
            e!("bg", "Background", "Frame", C),
        ],
        "minimal" => &[
            e!("ring", "Temperature ring", "Ring", C),
            e!("track", "Ring track", "Ring", CA),
            e!("clock", "Clock", "Text", CS),
            e!("cpu_label", "CPU label", "Text", CST),
            e!("cpu_value", "CPU temperature", "Text", CS),
            e!("gpu_line", "GPU line", "Text", CS),
            e!("use", "Use line", "Text", CS),
            e!("bg", "Background", "Frame", C),
        ],
        "compact" => &[
            e!("clock", "Clock", "Header", CS),
            e!("cpu_label", "CPU label", "CPU", CST),
            e!("cpu_value", "CPU temperature", "CPU", CS),
            e!("cpu_use", "CPU use %", "CPU", CS),
            e!("cpu_bar", "CPU bar", "CPU", C),
            e!("gpu_label", "GPU label", "GPU", CST),
            e!("gpu_value", "GPU temperature", "GPU", CS),
            e!("gpu_use", "GPU use %", "GPU", CS),
            e!("gpu_bar", "GPU bar", "GPU", C),
            e!("panel", "Panel fill", "Frame", CA),
            e!("divider", "Divider", "Frame", CA),
            e!("bg", "Background", "Frame", C),
        ],
        "terminal" => &[
            e!("title", "Title", "Header", CST),
            e!("clock", "Clock", "Header", CS),
            e!("cpu_row", "CPU row", "Rows", C),
            e!("gpu_row", "GPU row", "Rows", C),
            e!("ram_row", "RAM row", "Rows", C),
            e!("vram_row", "VRAM row", "Rows", C),
            e!("clk_row", "Clock row", "Rows", C),
            e!("pwr_row", "Power row", "Rows", C),
            e!("bars", "Hash bars", "Rows", CA),
            e!("prompt", "Prompt", "Frame", CS),
            e!("scanlines", "Scanlines", "Frame", CA),
            e!("bg", "Background", "Frame", C),
        ],
        "hud" => &[
            e!("title", "Title", "Header", CST),
            e!("clock", "Clock", "Header", CS),
            e!("top_bar", "Top bar", "Frame", CA),
            e!("panel_cpu", "CPU panel", "CPU", CA),
            e!("panel_gpu", "GPU panel", "GPU", CA),
            e!("panel_bottom", "Bottom panel", "Frame", CA),
            e!("cpu_label", "CPU label", "CPU", CST),
            e!("cpu_value", "CPU temperature", "CPU", CS),
            e!("cpu_use", "CPU use %", "CPU", CS),
            e!("gpu_label", "GPU label", "GPU", CST),
            e!("gpu_value", "GPU temperature", "GPU", CS),
            e!("gpu_use", "GPU use %", "GPU", CS),
            e!("segments_cpu", "CPU segments", "CPU", C),
            e!("segments_gpu", "GPU segments", "GPU", C),
            e!("ram", "RAM bar", "Memory", C),
            e!("vram", "VRAM bar", "Memory", C),
            e!("net", "NET bar", "Memory", C),
            e!("grid", "Grid lines", "Frame", CA),
            e!("bg", "Background", "Frame", C),
        ],
        "led" => &[
            e!("cpu_label", "CPU label", "CPU", CST),
            e!("cpu_use", "CPU use %", "CPU", CS),
            e!("cpu_temp", "CPU temperature", "CPU", CSG),
            e!("cpu_unit", "CPU unit", "CPU", CS),
            e!("gpu_label", "GPU label", "GPU", CST),
            e!("gpu_use", "GPU use %", "GPU", CS),
            e!("gpu_temp", "GPU temperature", "GPU", CSG),
            e!("gpu_unit", "GPU unit", "GPU", CS),
            e!("clock", "Clock", "Footer", CS),
            e!("bg", "Background", "Frame", C),
        ],
        "velocimetro" => &[
            e!("cpu_track", "CPU dial track", "CPU", CA),
            e!("cpu_hot", "CPU hot zone", "CPU", C),
            e!("cpu_ticks", "CPU ticks", "CPU", CA),
            e!("cpu_arc", "CPU load arc", "CPU", C),
            e!("cpu_needle", "CPU needle", "CPU", C),
            e!("cpu_hub", "CPU hub", "CPU", C),
            e!("cpu_label", "CPU label", "CPU", CST),
            e!("cpu_use", "CPU use %", "CPU", CS),
            e!("cpu_temp", "CPU temperature", "CPU", CS),
            e!("gpu_track", "GPU dial track", "GPU", CA),
            e!("gpu_hot", "GPU hot zone", "GPU", C),
            e!("gpu_ticks", "GPU ticks", "GPU", CA),
            e!("gpu_arc", "GPU load arc", "GPU", C),
            e!("gpu_needle", "GPU needle", "GPU", C),
            e!("gpu_hub", "GPU hub", "GPU", C),
            e!("gpu_label", "GPU label", "GPU", CST),
            e!("gpu_use", "GPU use %", "GPU", CS),
            e!("gpu_temp", "GPU temperature", "GPU", CS),
            e!("footer", "Footer", "Frame", CS),
            e!("title", "Title", "Header", CST),
            e!("clock", "Clock", "Header", CS),
            e!("bg", "Background", "Frame", C),
        ],
        "relogio" => &[
            e!("ring_track", "Seconds track", "Ring", CA),
            e!("ring_sec", "Seconds ring", "Ring", C),
            e!("tick_major", "Major ticks", "Ticks", CA),
            e!("tick_minor", "Minor ticks", "Ticks", CA),
            e!("time", "Time", "Text", CSG),
            e!("date", "Date", "Text", CS),
            e!("cpu_label", "CPU label", "Sensors", CST),
            e!("cpu_value", "CPU temperature", "Sensors", CS),
            e!("gpu_label", "GPU label", "Sensors", CST),
            e!("gpu_value", "GPU temperature", "Sensors", CS),
            e!("bg", "Background", "Frame", C),
        ],
        "anel_unico" => &[
            e!("track", "Ring track", "Ring", CA),
            e!("ring_start", "Ring start colour", "Ring", C),
            e!("ring_end", "Ring end colour", "Ring", C),
            e!("label", "Sensor label", "Text", CST),
            e!("value", "Temperature value", "Text", CS),
            e!("use", "Use line", "Text", CS),
            e!("dot_active", "Active dot", "Text", C),
            e!("dot_idle", "Inactive dot", "Text", C),
            e!("bg", "Background", "Frame", C),
        ],
        "lista" => &[
            e!("row_temp_cpu", "CPU temp row", "CPU", C),
            e!("row_use_cpu", "CPU use row", "CPU", C),
            e!("row_clk", "Clock row", "CPU", C),
            e!("row_temp_gpu", "GPU temp row", "GPU", C),
            e!("row_use_gpu", "GPU use row", "GPU", C),
            e!("row_vram", "VRAM row", "GPU", C),
            e!("row_pwr", "GPU power row", "GPU", C),
            e!("row_ram", "RAM row", "Memory", C),
            e!("row_disk", "Disk row", "Memory", C),
            e!("row_down", "Network row", "Memory", C),
            e!("band", "Row bands", "Frame", CA),
            e!("header", "Header text", "Header", CST),
            e!("clock", "Clock", "Header", CS),
            e!("value", "Values", "Text", CS),
            e!("bar_track", "Bar tracks", "Frame", CA),
            e!("bg", "Background", "Frame", C),
        ],
        "cartoes" => &[
            e!("cpu_temp", "CPU temp card", "Cards", C),
            e!("cpu_use", "CPU use card", "Cards", C),
            e!("gpu_temp", "GPU temp card", "Cards", C),
            e!("gpu_use", "GPU use card", "Cards", C),
            e!("ram", "RAM card", "Cards", C),
            e!("net", "Download card", "Cards", C),
            e!("card_bg", "Card fill", "Frame", CA),
            e!("value", "Card values", "Text", CS),
            e!("title", "Title", "Header", CST),
            e!("clock", "Clock", "Header", CS),
            e!("bg", "Background", "Frame", C),
        ],
        "termometro" => &[
            e!("cpu_tube", "CPU tube", "CPU", CA),
            e!("cpu_fill", "CPU fill", "CPU", C),
            e!("cpu_ticks", "CPU scale", "CPU", CA),
            e!("cpu_label", "CPU label", "CPU", CST),
            e!("cpu_value", "CPU temperature", "CPU", CS),
            e!("cpu_use", "CPU use", "CPU", CS),
            e!("gpu_tube", "GPU tube", "GPU", CA),
            e!("gpu_fill", "GPU fill", "GPU", C),
            e!("gpu_ticks", "GPU scale", "GPU", CA),
            e!("gpu_label", "GPU label", "GPU", CST),
            e!("gpu_value", "GPU temperature", "GPU", CS),
            e!("gpu_use", "GPU use", "GPU", CS),
            e!("title", "Title", "Header", CST),
            e!("clock", "Clock", "Header", CS),
            e!("bg", "Background", "Frame", C),
        ],
        "cronografo" => &[
            e!("dial", "Dial", "Frame", C),
            e!("tick_major", "Major ticks", "Ticks", CA),
            e!("tick_minor", "Minor ticks", "Ticks", CA),
            e!("numeral", "Numerals", "Ticks", CS),
            e!("sub_cpu", "CPU subdial", "Subdials", C),
            e!("sub_gpu", "GPU subdial", "Subdials", C),
            e!("sub_ram", "RAM subdial", "Subdials", C),
            e!("sub_cpu_label", "CPU subdial label", "Subdials", CST),
            e!("sub_gpu_label", "GPU subdial label", "Subdials", CST),
            e!("sub_ram_label", "RAM subdial label", "Subdials", CST),
            e!("sub_value", "Subdial values", "Subdials", CS),
            e!("hand_hour", "Hour hand", "Hands", C),
            e!("hand_min", "Minute hand", "Hands", C),
            e!("hand_sec", "Second hand", "Hands", C),
            e!("center", "Center cap", "Hands", C),
            e!("date", "Date", "Text", CS),
            e!("bg", "Background", "Frame", C),
        ],
        "radar" => &[
            e!("rings", "Rings", "Radar", CA),
            e!("cross", "Cross hairs", "Radar", CA),
            e!("sweep", "Sweep", "Radar", CA),
            e!("blips", "Blips", "Radar", C),
            e!("labels", "Blip labels", "Radar", CS),
            e!("title", "Title", "Header", CST),
            e!("clock", "Clock", "Header", CS),
            e!("bg", "Background", "Frame", C),
        ],
        "vidro" => &[
            e!("glow_a", "Glow top left", "Backdrop", CA),
            e!("glow_b", "Glow bottom right", "Backdrop", CA),
            e!("glow_c", "Glow top center", "Backdrop", CA),
            e!("card_fill", "Card fill", "Frame", CA),
            e!("card_outline", "Card outline", "Frame", CA),
            e!("title", "Title", "Header", CST),
            e!("clock", "Clock", "Header", CS),
            e!("cpu_label", "CPU label", "CPU", CST),
            e!("cpu_value", "CPU temperature", "CPU", CS),
            e!("cpu_use", "CPU use", "CPU", CS),
            e!("gpu_label", "GPU label", "GPU", CST),
            e!("gpu_value", "GPU temperature", "GPU", CS),
            e!("gpu_use", "GPU use", "GPU", CS),
            e!("ram_label", "RAM label", "Memory", CST),
            e!("ram_value", "RAM value", "Memory", CS),
            e!("vram_label", "VRAM label", "Memory", CST),
            e!("vram_value", "VRAM value", "Memory", CS),
            e!("net_label", "NET label", "Memory", CST),
            e!("net_value", "NET value", "Memory", CS),
            e!("bar", "Card bars", "Frame", C),
            e!("bg", "Background", "Frame", C),
        ],
        "rpg" => &[
            e!("bg_outer", "Outer background", "Frame", C),
            e!("bg_inner", "Inner background", "Frame", C),
            e!("frame_light", "Frame highlight", "Frame", C),
            e!("title", "Title", "Header", CST),
            e!("clock", "Clock", "Header", CS),
            e!("label", "Row labels", "Rows", CS),
            e!("value", "Row values", "Rows", CS),
            e!("bar_bg", "Bar background", "Bars", C),
            e!("bar_fill", "Bar fill", "Bars", C),
        ],
        "barras" => &[
            e!("cpu", "CPU bar", "Bars", C),
            e!("gpu", "GPU bar", "Bars", C),
            e!("ram", "RAM bar", "Bars", C),
            e!("vram", "VRAM bar", "Bars", C),
            e!("track", "Bar tracks", "Frame", CA),
            e!("percent", "Percent values", "Text", CS),
            e!("temp", "Temperatures", "Text", CS),
            e!("title", "Title", "Header", CST),
            e!("clock", "Clock", "Header", CS),
            e!("bg", "Background", "Frame", C),
        ],
        _ => &[],
    }
}

pub fn all_renderers() -> &'static [&'static str] {
    &[
        "neon", "grade", "graphs", "aneis", "minimal", "compact", "terminal", "hud", "led",
        "velocimetro", "relogio", "anel_unico", "lista", "cartoes", "termometro", "cronografo",
        "radar", "vidro", "rpg", "barras",
    ]
}
