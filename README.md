# Lovi Control

A native Windows driver, dashboard and theme designer for the **LOVINGCOOL / TXW818 480×480 USB LCD** (the square pump-screen used on some AIO coolers).

No vendor software, no Electron, no background bloat: a small Rust daemon speaks the panel's serial protocol directly, and a second binary gives you a live designer.

<p align="center">
  <img src="docs/preview.png" width="440" alt="480x480 dashboard rendered by the daemon">
</p>

<p align="center">
  <img src="docs/designer.png" width="860" alt="Designer tab with canvas, layer list and properties"><br>
  <em>Designer → Design: canvas with registration ticks, a single Add widget menu, a reorderable layer list and the selected widget's properties.</em>
</p>

<p align="center">
  <img src="docs/album.png" width="860" alt="Cover-art palette with album chips and swatch"><br>
  <em>Cover-art palette: the switch rotates the theme's saturated colours — gradients included — to the current cover's hue, and each colour field has an <code>album</code> chip to pin it to the exact art colour.</em>
</p>

<p align="center">
  <img src="docs/themes.png" width="860" alt="Theme grid with live previews"><br>
  <em>Designer → Themes: saved layouts as a full-width grid with live previews; click one to load it, then save or apply.</em>
</p>

<p align="center">
  <img src="docs/media.png" width="860" alt="Media tab, empty state"><br>
  <em>Media: source, crop and output grouped into one quiet column; the canvas is the only saturated thing on screen.</em>
</p>

<p align="center">
  <img src="docs/lcd.png" width="860" alt="LCD tab showing the dashboard preview"><br>
  <em>LCD: pick what the panel shows — dashboard theme, photo or video.</em>
</p>

<p align="center">
  <img src="docs/photo.png" width="860" alt="Photo mode with widgets over a still image"><br>
  <em>Photo mode: any JPG/PNG goes behind the widgets. The bottom band is a translucent rect plus clock, date and two bars — nothing baked into the image.</em><br>
  <em>Demo art: Ellen Joe, Zenless Zone Zero (third-party wallpaper, used only to illustrate photo mode).</em>
</p>

<p align="center">
  <img src="docs/paper.png" width="860" alt="Paper theme in the LCD preview"><br>
  <em><code>paper</code>, the built-in light theme: paper-white ground, hairline rules, mono figures and a single accent bar.</em>
</p>

<p align="center">
  <img src="docs/panel.png" width="860" alt="Panel tab with link health, display and burn-in"><br>
  <em>Panel: link health and firmware, brightness and orientation, burn-in guard, built-in test patterns and a link event log.</em>
</p>

<p align="center">
  <img src="docs/widgets.png" width="440" alt="Per-core, network and GPU widgets"><br>
  <em>Per-core matrix, network throughput with ping, GPU power and VRAM — all fed by the same one-second sensor loop.</em>
</p>

<p align="center">
  <img src="docs/digoo-themes.png" width="860" alt="Digoo-style themes ported to native Rust"><br>
  <em>Digoo-style themes rendered by the native procedural engine — tiny-skia paths, gradient arcs, filled sparklines, real glow, needles, radar sweep and frosted glass. 20 system themes, same palette, English labels.</em>
</p>

<p align="center">
  <img src="docs/digoo-elements.png" width="860" alt="Per-element editor for the Digoo themes"><br>
  <em>Click any part in the canvas to select it, drag to move it; the same part stays lit in the list and saves into the theme. Colours, alpha, glow, size, labels and visibility live in the same panel.</em>
</p>

## Why

The vendor app that ships with these panels is a ~1 GB Electron bundle that idles at roughly **1/3 of a CPU core and ~850 MB of RAM**. This replacement renders the same 480x480 JPEG dashboard from **~40 MB**, and adds features the vendor app never had (theme designer, live media artwork, weather, FPS overlay).

Measured on the same machine:

| | Vendor app | Lovi Control (dashboard) | Lovi Control (video overlay) |
|---|---:|---:|---:|
| CPU | 2.50 % of 12 threads | **0.10 %** | **1.02 %** |
| RAM | 855 MB | **~40 MB** | **~53 MB** |
| Processes | 5 | **1** | **1** |

The overlay column is a 20 fps clip behind a 7-widget theme (cover art, spectrum, lyrics, weather, rings), with widgets composed at 10 fps. Without video, the dashboard figures apply. The daemon keeps frames on disk, so memory does not grow with clip length.

## Features

- **Dashboards** — CPU/GPU/RAM/disk/uptime widgets, animated bars and rings, sparklines, clocks, text, images.
- **Theme designer** — drag/resize/select widgets on a 480×480 canvas, per-part colours, gradients, opacity (hex + alpha), installed system fonts with bold/italic/underline, z-order, named theme save/load with a live thumbnail grid.
- **Built-in themes** — `paper` (light), `midnight`, `neon`, `minimal`; anything you save joins them.
- **Digoo-style themes** - a native-Rust port of the Digoo LCD Studio palettes (`digoo-*`) drawn by a procedural engine (tiny-skia paths, gradient arcs, filled sparklines, glow text), with the original accent colours, bundled OFL fonts (Rajdhani, Share Tech Mono, Orbitron, Exo 2) and English labels. Batch 1 covers Neon, Grade, Graphs, Rings, Minimal, Compact, Terminal, HUD and LED; batch 2 adds Velocity, Clock, Single Ring, Sensor List, Cards, Thermometers, Chronograph, Radar, Frosted Glass, RPG 8-bit and Vertical Bars. The music themes follow.
- **Per-element Digoo editor** - select a Digoo theme in Designer and every visual part is listed in the Elements panel: rings, arcs, ticks, needles, cards, rows, labels, values, units, clock, title, glow blobs and backgrounds. **Click a part on the canvas to select it and drag to move it**, or use the X/Y fields for exact pixels. Each part can also be shown/hidden, recoloured, faded, given its own glow and resized, plus theme-wide title/labels/unit/palette. Edits are written to the theme JSON, re-rendered live in the canvas and hot-reloaded on the panel. Right-click a part to reset it; `elements` in the JSON holds the overrides (`color`, `alpha`, `glow`, `size`, `hidden`, `text`, `dx`, `dy`), so themes stay portable.
- **Cover-art palette** — a *Tint accents from cover art* switch retints the theme's saturated colours (gradients included) to the current cover's hue, with a live swatch; any colour field can also be pinned to the exact art colour with its `album` chip.
- **Panel tab** — link health, firmware, model and UID, brightness, orientation override, burn-in guard (pixel shift, idle dim, night off), built-in test patterns (colour bars, ramp, gamma steps, grid, solid fields) and a recent link-event log.
- **Video / image overlays** — play an MKV/MP4 clip behind your widgets, or use a still image, with crop.
- **Now playing** — title, artist, cover art and progress from the Windows media session (Spotify, YouTube Music, browsers, VLC…), via SMTC.
- **Audio spectrum** — WASAPI loopback capture (what the speakers are playing, not the microphone) → FFT → 4–64 bars, vertical or mirrored, optional gradient, rendered at 20 fps.
- **Synced lyrics** — LRCLIB lookup for the current track; the active line is highlighted on an optional translucent pill so it stays readable over video, and it follows playback, with plain-text fallback when no timings exist. Chinese is shown as pinyin, Japanese as Hepburn romaji, other scripts transliterated.
- **Weather** — current conditions + 3-day forecast from Open-Meteo (no API key), procedurally drawn icons with day/night variants.
- **Game FPS** — current FPS, source app and frame-rate sparkline read from the RivaTuner Statistics Server shared memory (ships with MSI Afterburner).
- **Autostart toggle** in the UI, and a single daemon that owns the USB port.

## Requirements

- Windows 10/11 (x64)
- Rust (stable) to build
- Optional: **ffmpeg** in `PATH` for video overlays
- Optional: **MSI Afterburner / RTSS** for FPS, and **MSI Afterburner** shared memory for CPU temperature
- Optional: **NVIDIA GPU + driver** for GPU stats (via NVML)

## Build

```powershell
cargo build --release
```

Binaries land in `target\release\`:

| Binary | Role |
|---|---|
| `lovi-rust.exe` | daemon: owns the panel, renders, streams |
| `lovi-gui.exe` | control panel + theme designer |

Run the daemon, then the GUI:

```powershell
.\lovi-rust.exe
.\lovi-gui.exe
```

The GUI writes `command.json`; the daemon watches it and switches modes instantly.

## Hardware / protocol

The panel enumerates as USB `33C3:7791`, a CDC serial port (e.g. `COM3`) at **2 Mbaud**.

- Command frames: `AA <len16> <cmd> <payload> <crc16>`
- Image frames: JPEG length-prefixed, with checksum
- Keepalive opcode `0x11` is required roughly every 1.5 s or the panel drops the link
- **JPEG only** — PNG either wedges the panel or renders as garbage
- Baseline JPEG, 4:2:0; 4:4:4 produces a checkerboard on this panel
- Panel is mounted rotated: the daemon rotates the composite by 270° before encoding
- Full 480×480 frames at 20 fps fit comfortably in the ~10 MB/s the link provides

## Configuration

Everything lives next to the executables:

| File | Purpose |
|---|---|
| `command.json` | current mode/theme/crop (written by the GUI) |
| `status.json` | live connection state |
| `stats.json` | sensor values |
| `themes/*.json` | saved themes |
| `weather-config.json` | city + unit for the weather widget |
| `lovi.log` | daemon log |

## Privacy

- No telemetry, no accounts, no analytics.
- Weather goes to Open-Meteo with only the coordinates **you** configure, cached locally for 15 minutes.
- Media metadata (title/artist/artwork) is read locally from the Windows media session and never leaves the machine.
- FPS is read from local shared memory.

## Credits

- Interface design pass follows [unslop](https://github.com/heydamir/unslop) by Damir Sokolovsky ([@heydamir](https://x.com/heydamir)), licensed CC BY 4.0.
- Panel protocol was reverse-engineered from the vendor client and verified against one panel model.

## Disclaimer

Unofficial, community-built and not affiliated with Dongguan Hongtai Technology, LOVINGCOOL, MSI, or RivaTuner. Use at your own risk — the protocol was reverse-engineered from the vendor client and verified against one panel model (`TXW818-ST7701S-4.0inch`, firmware 4.5). Other revisions may differ.
