//! WASAPI loopback capture + FFT analyser for the spectrum widget.
//! Captures whatever the default output device is playing (no microphone access).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::core::{Interface, GUID};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_LOOPBACK,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};

// {BCDE0395-E52F-467C-8E3D-C4579291692E}
const CLSID_MMDEVICE_ENUMERATOR: GUID = GUID::from_u128(0xBCDE0395_E52F_467C_8E3D_C4579291692E);

pub struct Spectrum {
    pub bands: Arc<Mutex<Vec<f32>>>,
    pub running: Arc<AtomicBool>,
}

pub const BANDS: usize = 48;

impl Spectrum {
    pub fn snapshot(&self) -> Vec<f32> {
        self.bands
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| vec![0.0f32; BANDS])
    }
}

/// Start the capture thread. Fails silently: `running` stays false and the widget shows idle.
pub fn start() -> Spectrum {
    let bands = Arc::new(Mutex::new(vec![0.0f32; BANDS]));
    let running = Arc::new(AtomicBool::new(false));
    let b2 = bands.clone();
    let r2 = running.clone();
    std::thread::Builder::new()
        .name("audio-spectrum".into())
        .spawn(move || {
            if let Err(e) = run(b2, r2.clone()) {
                crate::log_line(&format!("audio: spectrum unavailable ({e})"));
                r2.store(false, Ordering::Relaxed);
            }
        })
        .ok();
    Spectrum { bands, running }
}

fn run(bands: Arc<Mutex<Vec<f32>>>, running: Arc<AtomicBool>) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let en: IMMDeviceEnumerator = CoCreateInstance(&CLSID_MMDEVICE_ENUMERATOR, None, CLSCTX_ALL)
            .map_err(|e| format!("device enumerator: {e}"))?;
        let dev = en
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| format!("default endpoint: {e}"))?;
        let client: IAudioClient = dev
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| format!("activate: {e}"))?;
        let fmt = client.GetMixFormat().map_err(|e| format!("mix format: {e}"))?;
        let wf = *fmt;
        let ok = client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                10_000_000,
                0,
                fmt,
                None,
            )
            .is_ok();
        if !ok {
            return Err("initialize failed".into());
        }
        let cap: IAudioCaptureClient = client
            .GetService()
            .map_err(|e| format!("capture service: {e}"))?;
        client.Start().map_err(|e| format!("start: {e}"))?;
        running.store(true, Ordering::Relaxed);

        let channels = wf.nChannels.max(1) as usize;
        let bits = wf.wBitsPerSample as usize;
        let rate = wf.nSamplesPerSec.max(8000) as f32;
        let mut ring: VecDeque<f32> = VecDeque::with_capacity(8192);
        let n = 1024usize;
        let mut smoothed = vec![0.0f32; BANDS];
        let mut last_calc = std::time::Instant::now();

        loop {
            let mut packet = cap.GetNextPacketSize().unwrap_or(0);
            while packet > 0 {
                let mut data: *mut u8 = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                if cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None).is_err() {
                    packet = 0;
                    break;
                }
                let silent = flags & 0x2 != 0; // AUDCLNT_BUFFERFLAGS_SILENT
                if !silent && !data.is_null() {
                    for i in 0..frames as usize {
                        let mut acc = 0.0f32;
                        for c in 0..channels {
                            let idx = i * channels + c;
                            let v = if bits >= 32 {
                                *(data.add(idx * 4) as *const f32)
                            } else {
                                (*(data.add(idx * 2) as *const i16) as f32) / 32768.0
                            };
                            acc += v;
                        }
                        ring.push_back(acc / channels as f32);
                    }
                }
                let _ = cap.ReleaseBuffer(frames);
                while ring.len() > 8192 {
                    ring.pop_front();
                }
                packet = cap.GetNextPacketSize().unwrap_or(0);
            }

            if last_calc.elapsed() >= Duration::from_millis(33) {
                last_calc = std::time::Instant::now();
                let mono: Vec<f32> = ring.iter().rev().take(n).rev().copied().collect();
                if mono.len() >= n {
                    let fresh = analyse(&mono, rate, &mut smoothed);
                    if let Ok(mut g) = bands.lock() {
                        g.copy_from_slice(&fresh[..]);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn analyse(samples: &[f32], rate: f32, smoothed: &mut [f32]) -> Vec<f32> {
    let n = samples.len();
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    for i in 0..n {
        // Hann window
        let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos();
        re[i] = samples[i] * w;
    }
    fft(&mut re, &mut im);

    let min_hz = 45.0f32;
    let max_hz = (rate / 2.0).min(16_000.0);
    let mut out = vec![0.0f32; smoothed.len()];
    for b in 0..smoothed.len() {
        let f0 = min_hz * (max_hz / min_hz).powf(b as f32 / smoothed.len() as f32);
        let f1 = min_hz * (max_hz / min_hz).powf((b + 1) as f32 / smoothed.len() as f32);
        let k0 = ((f0 / rate) * n as f32).max(1.0) as usize;
        let k1 = (((f1 / rate) * n as f32).ceil() as usize).min(n / 2);
        let mut sum = 0.0f32;
        let mut cnt = 0usize;
        for k in k0..k1.max(k0 + 1) {
            let mag = (re[k] * re[k] + im[k] * im[k]).sqrt() / n as f32;
            sum += mag;
            cnt += 1;
        }
        let mag = if cnt > 0 { sum / cnt as f32 } else { 0.0 };
        let db = 20.0 * (mag + 1e-7).log10();
        let norm = ((db + 82.0) / 82.0).clamp(0.0, 1.0);
        // fast attack, slow release so bars feel musical
        let prev = smoothed[b];
        let v = if norm > prev { norm } else { prev * 0.86 };
        smoothed[b] = v;
        out[b] = v;
    }
    out
}

/// In-place iterative radix-2 FFT.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let ang = -2.0 * std::f32::consts::PI / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        let mut i = 0usize;
        while i < n {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (ur, ui) = (re[i + k], im[i + k]);
                let (vr_, vi_) = (re[i + k + len / 2] * cr - im[i + k + len / 2] * ci,
                                 re[i + k + len / 2] * ci + im[i + k + len / 2] * cr);
                re[i + k] = ur + vr_;
                im[i + k] = ui + vi_;
                re[i + k + len / 2] = ur - vr_;
                im[i + k + len / 2] = ui - vi_;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
            i += len;
        }
        len <<= 1;
    }
}
