//! Game FPS from the RivaTuner Statistics Server shared memory ("RTSSSharedMemoryV2").
//! RTSS ships with MSI Afterburner and hooks D3D/OpenGL/Vulkan apps.

use std::collections::HashSet;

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

pub struct State;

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
                out.push(Entry {
                    pid,
                    name,
                    frames: rd(e + 276),
                    time0: rd(e + 268),
                    time1: rd(e + 272),
                });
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

fn visible_pids() -> HashSet<u32> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, IsIconic, IsWindowVisible,
    };

    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != 0 {
                let set = &mut *(lparam as *mut HashSet<u32>);
                set.insert(pid);
            }
        }
        1
    }

    let mut set: HashSet<u32> = HashSet::new();
    unsafe {
        EnumWindows(Some(cb), &mut set as *mut _ as LPARAM);
    }
    set
}

impl State {
    pub fn new() -> Self {
        Self
    }

    /// FPS of the app in front of the user.
    ///
    /// RTSS keeps a rolling window (~1 s) per app: `dwFrames` counts the frames
    /// presented inside `dwTime0..dwTime1`, and the window then resets. The only
    /// stable measurement is therefore `frames / span` over that completed window.
    /// Returns None when nothing is rendering or RTSS is not running.
    pub fn sample(&mut self) -> Option<Sample> {
        let entries = read_entries()?;
        let fg = fg_pid();
        let visible = visible_pids();
        let newest_tick = entries.iter().map(|e| e.time1).max().unwrap_or(0);

        let mut best: Option<(f64, String, u8)> = None;
        for e in &entries {
            if e.pid == 0 {
                continue;
            }
            let span = e.time1.saturating_sub(e.time0) as f64;
            if span < 300.0 {
                continue;
            }
            // a closed app stops refreshing its window
            if newest_tick.saturating_sub(e.time1) > 2500 {
                continue;
            }
            if (e.frames as f64) < 8.0 {
                continue;
            }
            let fps = e.frames as f64 * 1000.0 / span;
            if !(8.0..=480.0).contains(&fps) {
                continue;
            }
            let base = e
                .name
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(&e.name)
                .to_string();
            if base.eq_ignore_ascii_case("lovi-gui.exe") || base.eq_ignore_ascii_case("lovi-rust.exe") {
                continue;
            }
            let fg_ok = e.pid == fg;
            let vis_ok = visible.contains(&e.pid);
            if !fg_ok && !vis_ok {
                continue;
            }
            let prio = if fg_ok { 2u8 } else { 1u8 };
            let better = match &best {
                None => true,
                Some((bfps, _, bprio)) => prio > *bprio || (prio == *bprio && fps > *bfps),
            };
            if better {
                best = Some((fps, base, prio));
            }
        }
        best.map(|(fps, name, _)| Sample {
            fps: fps.round(),
            name,
        })
    }
}
