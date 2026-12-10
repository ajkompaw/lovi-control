//! Game FPS from the RivaTuner Statistics Server shared memory ("RTSSSharedMemoryV2").
//! RTSS ships with MSI Afterburner and hooks D3D/OpenGL/Vulkan apps.

use std::collections::HashMap;
use std::time::Instant;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Memory::{
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

#[derive(Clone, Default)]
pub struct Sample {
    pub name: String,
    pub fps: f64,
}

pub struct State {
    prev: HashMap<u32, (u32, Instant)>,
}

struct Entry {
    pid: u32,
    name: String,
    frames: u32,
    time0: u32,
    time1: u32,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_entries() -> Option<Vec<Entry>> {
    unsafe {
        let name = wide("RTSSSharedMemoryV2");
        let h: HANDLE = OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr());
        if h.is_null() {
            return None;
        }
        let view = MapViewOfFile(h, FILE_MAP_READ, 0, 0, 0);
        if view.Value.is_null() {
            CloseHandle(h);
            return None;
        }
        let p = view.Value as *const u8;
        let rd = |off: usize| -> u32 { std::ptr::read_unaligned(p.add(off) as *const u32) };
        let entry_size = rd(8) as usize;
        let arr_off = rd(12) as usize;
        let arr_size = rd(16) as usize;
        let mut out = Vec::new();
        if entry_size >= 288 && entry_size < 1 << 16 && arr_off > 0 && arr_size > 0 && arr_size < 4096 {
            for i in 0..arr_size {
                let e = arr_off + i * entry_size;
                let pid = rd(e);
                if pid == 0 {
                    continue;
                }
                let name_bytes = std::slice::from_raw_parts(p.add(e + 4), 260);
                let end = name_bytes.iter().position(|&b| b == 0).unwrap_or(260);
                let name = String::from_utf8_lossy(&name_bytes[..end]).to_string();
                if name.is_empty() {
                    continue;
                }
                let frames = rd(e + 276);
                let time0 = rd(e + 268);
                let time1 = rd(e + 272);
                out.push(Entry { pid, name, frames, time0, time1 });
            }
        }
        UnmapViewOfFile(view);
        CloseHandle(h);
        Some(out)
    }
}

fn fg_pid() -> u32 {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return 0;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        pid
    }
}

impl State {
    pub fn new() -> Self {
        Self { prev: HashMap::new() }
    }

    /// Current FPS of the app the user is looking at (or the busiest one).
    pub fn sample(&mut self) -> Option<Sample> {
        let entries = read_entries()?;
        let now = Instant::now();
        let fg = fg_pid();
        let mut best: Option<(f64, String, bool)> = None;
        let mut next_prev = HashMap::new();

        for e in &entries {
            let fps = match self.prev.get(&e.pid) {
                Some((pf, at)) => {
                    let dt = now.duration_since(*at).as_secs_f64();
                    if dt >= 0.10 {
                        let df = e.frames.saturating_sub(*pf) as f64;
                        df / dt
                    } else {
                        continue;
                    }
                }
                None => {
                    let span = e.time1.saturating_sub(e.time0) as f64;
                    if span > 0.0 {
                        e.frames as f64 * 1000.0 / span
                    } else {
                        0.0
                    }
                }
            };
            next_prev.insert(e.pid, (e.frames, now));
            let base = e
                .name
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(&e.name)
                .to_string();
            if base.eq_ignore_ascii_case("lovi-gui.exe") || base.eq_ignore_ascii_case("lovi-rust.exe") {
                continue;
            }
            if !fps.is_finite() || fps < 5.0 || fps > 2000.0 {
                continue;
            }
            let is_fg = e.pid == fg;
            let better = match &best {
                None => true,
                Some((bf, _, bfg)) => (is_fg && !*bfg) || (is_fg == *bfg && fps > *bf),
            };
            if better {
                best = Some((fps, base, is_fg));
            }
        }
        self.prev = next_prev;
        best.map(|(fps, name, _)| Sample { name, fps })
    }
}
