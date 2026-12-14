# Changelog

## 0.7.2 — select and drag parts on the canvas

- **Click to select, drag to move.** In Designer, any part of a Digoo theme can now be picked directly on the 480x480 canvas. Hovering outlines the selectable parts; clicking selects one (accent outline + name) and highlights its row in the Elements list; dragging moves it.
- Hitboxes are measured by the renderer itself: every shape, stroke, text glyph and glow records its own rect, so selection matches what is actually drawn (topmost part wins).
- Dragging updates `dx` / `dy` live, writes the theme at ~80 ms intervals, re-renders the canvas and hot-reloads the panel. The X/Y fields stay in sync.
- Hover/selected boxes and the element name are drawn over the preview; the list uses a selectable row.
- `--render-theme <theme> <out.png> <bounds.json>` now also writes the per-element hitboxes.
- Defaults unchanged; the list still offers colours, alpha, glow, size, visibility, labels and exact X/Y.

## 0.7.1 — reposition every part

- **Move X / Y on every element.** Each part of each Digoo theme now has `x` and `y` offset fields (±240 px): drag them or type exact pixels. Offsets are stored as `dx` / `dy` in the theme's `elements` block.
- Offsets apply inside the native draw pipeline for shapes, gradient arcs, sparklines, bars, cards, ticks, needles, blips, glow text and RPG pixel art, so a moved part keeps its colours, glow and alpha.
- The Designer canvas renders saved overrides as soon as a theme opens, not only after the first edit.
- Right-click an element → **Reset this element** clears its position too; **Reset all** resets the theme.
- Defaults are unchanged until you move something.

## 0.7.0 — every Digoo element editable

- **Per-element editor.** Select a Digoo theme in Designer and the right panel lists every visual part of that theme (14–22 parts): rings, arcs, ticks, needles, cards, rows, bars, labels, values, units, clock, title, glow blobs and backgrounds.
- Each part supports **show/hide**, **custom colour**, **alpha**, **glow** (on glowing parts) and **size** (on text parts), per theme. Overrides are stored in the theme's `elements` block.
- **Live editing.** Changes are written to the theme JSON immediately, re-rendered into the Designer canvas by the native renderer, and hot-reloaded by the daemon so the LCD follows along.
- **Theme colours & labels** section: title, CPU/GPU labels, unit, background, accent, accent 2, muted, text and overall glow.
- **Reset per element** (right-click its name) and **Reset all**.
- Defaults are untouched: a theme renders exactly as before until you change a part.
- Element ids are stable and documented by example in the theme JSON (`"elements": {"cpu_temp": {"color": "#FF0000", "glow": 0.4}}`); text overrides use `"text": "..."`.

## 0.6.5

- **Glow toned down.** The clock time, the LED digits and the neon temperatures had a wide bloom that smeared the glyphs. The glow radius/strength is now scaled per theme, and the digits stay crisp with a tight halo.
- **New `"glow"` key** in renderer theme JSON: `0.0`–`2.0`, default `1.0`. Shipped values: `digoo-led` 0.35, `digoo-clock` 0.5, `digoo-neon` 0.7. Set `0` to disable the halo entirely.
- Previews and the README gallery were regenerated with the new glow.

## 0.6.4

- **“Apply to LCD” no longer overwrites procedural theme files.** `apply()` called `save()` first, which wrote the widget editor’s empty layout over the selected `digoo-*.json`, erasing its `renderer`. The daemon then fell back to overlay and kept playing your Media video. The procedural check now runs before saving, and `save()` refuses to write renderer themes.
- Restored all 20 Digoo theme configs on disk; applying a tile now writes `{"mode":"dashboard","theme":"digoo-…"}` and leaves the JSON intact.
- Verified in the GUI: select a tile → Apply → command is dashboard with that theme, renderer still present.

## 0.6.3

- **Procedural themes now actually reach the panel.** “Apply to LCD” was sending overlay mode with no media path; the overlay arm only sends when it has a video/image, so nothing was pushed. The GUI now writes `dashboard` mode for any theme with a `renderer`, and the daemon converts `overlay` without a path to `dashboard` as a fallback.
- **Designer canvas shows procedural themes.** The canvas loads the rendered preview for the selected renderer (`themes/previews/<renderer>.png`), so rings/gauges/radar/etc. are visible while editing instead of an empty canvas.
- Added renderer-named preview aliases (`neon.png`, `aneis.png`, `radar.png`, …) alongside the theme-named ones.

## 0.6.2 — Digoo themes, batch 2

- **Eleven more system themes, procedural**: Velocity (gauge with ticks, hot zone and needle), Clock (glowing time, 60 ticks, seconds ring), Single Ring (CPU/GPU alternates every 6 s), Sensor List, Graph Cards, Thermometers, Chronograph (hands, subdials, needles), Radar (sweeping beam with fading trail and blips), Frosted Glass (blurred gradient + translucent cards), RPG 8-bit (160 px pixel art upscaled nearest) and Vertical Bars.
- **Engine additions**: filled pie slices, polygon needles/hands, clock faces, gradient bar segments, glass blur, sensor rows and pixel-art scaling.
- **Animation rate**: `radar`, `cronografo` and `anel_unico` render at 10 fps; all other procedural themes stay at 1 fps.
- **CPU (12-thread)**: list 0.41 %, radar 0.79 %, glass 0.26 %, chronograph 0.57 %.
- All 20 themes have previews (`themes/previews/`) shown in the Themes grid and LCD tab, and the README gallery is updated.

## 0.6.1 — Digoo themes redrawn properly

- **Batch 1 rebuilt as a procedural Rust renderer** instead of widget approximations. `tiny-skia` paths with anti-aliasing, round-capped gradient arcs, filled sparklines, exact panel outlines, scanlines, angled HUD polygons and **real glow text** (per-text layer, box blur, additive), at the original Digoo coordinates and colours. The Python project remains reference only.
- Same nine themes: Neon, Grade, Graphs, Rings, Minimal, Compact, Terminal, HUD, LED — now with English labels and configurable `accent`, `accent2`, `muted_color`, `text_color`, `bg`, `title`, `cpu_label`, `gpu_label`, `unit`, `clock_24h` in the theme JSON.
- Themes grid and LCD tab show the rendered preview (`themes/previews/*.png`); previews ship with the release.
- CPU measured: `digoo-rings` 0.51 %, `digoo-neon` 0.06 % of a 12-thread machine (1 fps static dashboard).
- Still queued: the style editor for procedural themes, the remaining gauge/thermometer/radar/vinyl widgets and the 14 music themes.

## 0.6.0 — Digoo themes, batch 1

- **Nine Digoo LCD Studio themes ported to native Rust** (the Python project is reference only — nothing from it runs): Neon, Grade, Graphs, Rings, Minimal, Compact, Terminal, HUD and LED. Same accent palette (`#00E5FF` / `#FF2E88` / `#8A93A6` / `#FFFFFF`, per-theme backgrounds), English labels, all widgets editable in the Designer.
- **Bundled OFL fonts** from the same visual family — Rajdhani, Share Tech Mono, Orbitron, Exo 2 — with licence files. Theme font paths may now be relative to the app folder (`assets/fonts/...`).
- **Engine support for the port:** metric aliases (`cpu_load`, `ram_load`, `vram_load`, `gpu_vram`, `cpu_temp_deg`, `gpu_temp_deg`, `gpu_power`, `net_down`), 8-digit alpha colours on `rect` (translucent panels over video), transparent `graph` backgrounds (`"bg": "none"`) for overlaying temperature over load, and `ring` `show_value` / `show_label` flags for dual-ring layouts.
- Measured `digoo-rings` as a static dashboard: **0.49%** of a 12-thread machine.
- Still to come in later batches: new widgets needed by the remaining themes — vertical bars, thermometer, analog clock face, radar, sensor list, LED glow, vinyl/cassette/radio, plus the 14 music themes.

## 0.5.17

- **Album art is cached, not re-scaled every frame.** The now-playing widget ran a Lanczos resize of the cover to its widget size on every composed frame. It is now cached per track + size (one cover retained).
- **Spectrum bars write directly into the pixel buffer** instead of `put_pixel` with per-pixel bounds checks.
- Measured on the 7-widget custom overlay at 20 fps (widgets composed at 10 fps): **1.46% → 1.02%** of a 12-thread machine. The remaining cost is the theme's widget mix (weather icons, rings, lyrics, spectrum), not the daemon loop.

## 0.5.16

- **CJK lyrics are romanized.** Chinese lines become pinyin with tone marks (`nǐ hǎo shì jiè`), Japanese lines become Hepburn romaji with word spacing using IPADIC readings (`tōkyō wa kyō mo ame desu`), and Korean/Cyrillic/other scripts are transliterated. The original text is kept in `lyrics.json`; the panel and Designer/LCD preview render the romanized line.
- Anything that cannot be romanized falls back to **Microsoft YaHei**, so kanji/kana never render as empty boxes.
- Note: the Japanese dictionary is embedded (via `sabiyomi` / IPADIC), so the binary grows by ~42 MB. It loads lazily on the first Japanese line, so English/Chinese-only sessions do not pay the memory cost.

## 0.5.15

- **Fast lyrics no longer flash the previous line.** The Windows media-session position can lag the interpolated clock by up to one 0.9 s poll; when lyric lines are shorter than that, the index stepped back and showed the prior line before catching up. Backward jumps under 2.5 s on the same playing track are now ignored, while real seeks (larger rewinds) still apply. The corrected position is also what `nowplaying.json` publishes, so the Designer/LCD preview follows the panel.

## 0.5.14

- **Animated dashboards are capped at 10 fps, static ones at 1 fps.** Previously any spectrum widget forced the whole dashboard to render at ~22 fps even though only the bars change that often. Measured with the 7-widget spectrum theme: **1.48% → 0.40%** of a 12-thread machine. A static dashboard (18 widgets, 1 fps) is **0.10%**.
- **Overlay composition is capped at 10 per second regardless of video rate.** At 20 fps every second frame is composed; at 30 fps every third. The panel still receives the configured frame rate, reusing the previous JPEG in between.
- The daemon logs the active theme and widget count on theme switches (`theme: custom (7 widgets)`).
- RAM is unchanged (~40 MB); this changes how often pixels are drawn, not what is kept in memory (video frames stay on disk).

## 0.5.13

- **Overlay composes widgets every other frame.** On the in-between send the daemon reuses the previous JPEG instead of decoding, compositing, rotating and encoding again. The panel still receives frames at the configured rate (20 fps); visible content and widget values update at 10 fps. Measured on the 7-widget custom theme over a 445-frame clip: **1.79% → 0.53%** of a 12-thread machine.
- README "Why": the vendor comparison stays, but the Lovi column now reflects measured figures — dashboard 0.14%, 20 fps overlay 0.53%, RAM ~40 / ~53 MB — instead of the old dashboard-only numbers. Vendor figures unchanged.

## 0.5.12

- **Album tint is cached in hot loops.** Overlay and dashboard rendering recomputed the theme clone + HSL rotation for every frame whenever `palette: album` was active. It now recomputes only when the accent changes (per outer pass / track), cutting allocation churn.
- Removed temporary poll timing logs.

Measured on a 12-core machine at idle-load, with a 445-frame overlay:
`video` 0.09%, static dashboard 0.14%, overlay with the 7-widget custom theme at 20 fps 1.8% of total CPU (about 20% of one core). Overlay compositing — JPEG decode → scrim → widgets → rotate → JPEG encode → USB — is the cost, not a leak.

## 0.5.11

- **Cover-art tinting now applies on the panel in overlay mode.** The dashboard renderer applied `palette: album`, but the overlay paths called `widgets_only` with the raw theme, so video/photo overlays kept the un-tinted colours the preview had already changed.
- **Accent survives restarts without SMTC artwork.** The accent was only computed when the media session supplied a thumbnail; after a restart (or when the player exposes a title but no art) it stayed `None`, so the panel ignored `album` colours while the GUI preview — which reads `np-art.png` — looked tinted. The daemon now falls back to the last `np-art.png` on disk.
- Diagnostic log on accent changes: `overlay album tint: accent=Some(Rgb([r, g, b]))`.

## 0.5.10

- **Live preview no longer slides downward on portrait clips.** The player requested `scale=640:-2` (ffmpeg rounds 640×1024/576 up to 1138) but read frames using a truncated height (1136). Each frame left two rows unread, so the picture walked down the preview while the panel itself was fine. The player now passes an exact integer height to both `scale` and the frame reader, with the same rounding.

## 0.5.9

- **Portrait (and any clip smaller than the 640 px preview) now loads.** The GUI picked the larger of `ffprobe` size and preview size as the "source" size. A portrait 448×832 clip is upscaled to 640×1188 for the preview, so the GUI believed the source was 640 wide and sent `crop size=640`; ffmpeg rejected `crop=640:640` on a 448 px frame and the panel stayed at 0 frames. ffprobe dimensions are now authoritative and the preview no longer upscales (`scale=w='min(640,iw)':h=-2`).
- **Daemon clamps the crop** to the probed source dimensions before extracting, logging `video crop clamped …` instead of failing, so a stale or out-of-range crop can never wedge the panel again.
- Verified: portrait 448×832 with a deliberately bad `640` crop → clamped to `448×448`, 201 frames in ~1 s, plays at 20 fps.

## 0.5.8

- **Fixed a race when switching videos quickly** (including a portrait clip right after a landscape one). Cancelling an extraction dropped the job but immediately started the next one into the same `frames-video` folder before the old ffmpeg had exited, so both wrote/cleared the directory and the new job failed — logged as `video extract failed` every ~0.5 s with a 0-frame loading screen. The worker is now joined on cancel, so only one writer ever touches the cache.
- **No more infinite retry spin.** A failed extraction waits 5 s before retrying and logs the real reason (`failed: …` / `no frames written`) instead of `video extract failed` every few hundred ms.
- Verified portrait 448×832: extracts 201 frames in ~1 s and plays at 20 fps.

## 0.5.7

- **Fullscreen `video` mode now re-encodes frames for the panel.** Overlay mode always re-encoded its composite (and worked), while plain video mode forwarded ffmpeg's raw JPEGs. ffmpeg's mjpeg output has no JFIF/APP0 header — this panel decodes our encoder's JPEGs but silently ignores those, so it stayed on the last frame it could show (the loading screen). Frames without APP0 (or over 48 KB) are now run through the same `encode_capped` encoder used by overlays and dashboards, capped at 60 KB.
- Brightness/shift/night paths also use the same 60 KB cap.

## 0.5.6

- **Choosing a video no longer freezes the app.** While the native file dialog was open, the live-preview ffmpeg kept decoding into an unbounded channel that the UI couldn't drain (the dialog blocks the event loop), so memory grew ~10 MB/s — 3 GB and climbing after a few minutes. The preview queue is now bounded to two frames (back-pressure stops ffmpeg instead of buffering), and the player is stopped before the dialog opens.
- **No eager proxy transcode.** The Media preview now streams from the source with the same 640 px / 15 fps filter instead of first transcoding the whole clip to `proxies/`. This removes the long background ffmpeg job that ran alongside panel extraction, plus the proxy cache files.
- **New video still reaches the panel** through the 0.5.4/0.5.5 path: async cancellable extraction, cached frames, recovery from a failed loading write, and a frame counter on the loading screen.

## 0.5.5

- **Recover from a desynced link during extraction.** Loading frames were sent with errors ignored; if one write failed, the panel could stay on the loading image while the daemon kept "sending" into a dead stream. A failed loading write now drops and reconnects the link instead of continuing.
- **Loading screen shows progress** — the panel now reads `20 fps - 1234 frames`, counting up, instead of an unchanging "preparing", so it's obvious work is happening.
- Startup with a matching cache resumes instantly (`reused N frames`), typically under a second.

## 0.5.4

- **Video extraction no longer freezes the daemon or the panel.** Frames are now produced on a worker thread behind a 0.7 s debounce, so the main loop keeps rendering the "preparing" animation and sending keepalive. Changing the crop/path cancels the old ffmpeg instead of waiting for it; switching to the dashboard during extraction now takes ~0.3 s (was ~2 s and a USB reconnect storm).
- **Frame caches survive restarts.** Each mode writes a `frames-*.key` sidecar with path/crop/fps/rotation; on start the daemon reuses a matching cache (your Ellen overlay was 445 frames, this 4K clip 2420) instead of re-extracting.
- **Extraction is ~2–3× faster:** frames are dropped *before* crop/scale (`fps` first), bilinear scaling, `-q:v 5`.
- **Live status during playback.** `status.json` now updates every 10 frames instead of only after a full pass, so the Panel tab and GUI show `video`/`overlay` + real fps from the first half-second.
- **Preview starts immediately.** The Media tab no longer waits for the proxy transcode before showing the video; the first frame appears at once and the live preview attaches when the proxy is ready. Proxies are written to a temp file then renamed, and both preview + proxy honour `-noautorotate` like the panel.

## 0.5.3

- **The cover-art switch now retints the whole theme, gradients included.** Previously only colours whose value was literally `album` changed, so a normal theme looked identical. Now, with *Tint accents from cover art* on, every saturated colour (including both ends of a gradient) is rotated to the cover's hue while keeping its lightness; near-grey text and near-black surfaces are left alone. `album` still means "exact cover colour".
- **One-click `album` chips** sit beside every colour field in the inspector, and the switch shows a live swatch + hex of the derived colour (or a hint when no cover art exists yet).
- **Layer rows now select on click.** The drag wrapper was swallowing the click, so the only way to pick a widget was to hit it on the canvas.

## 0.5.2

- **Album palette now previews in the Designer.** The canvas and LCD preview resolve `album` colours from the same `np-art.png` cover art the daemon uses, and the theme thumbnails do too, so what you see is what the panel shows.
- Loading a theme now restores its `palette` flag as well, so switching between themes doesn't leave tinting stuck on or off.

## 0.5.1

- **Panel tab scrolls.** The page sat directly in the central panel, so everything below "Burn-in guard" was clipped on shorter windows. It now lives in a page-level scroll area like the Designer, and the test patterns and Back to theme button are reachable.
- **Fixed garbled separators.** Earlier scripted edits double-encoded `·` and `°`, so the tab showed `Â·` / `Â°`. Characters are correct again.

## 0.5.0 — more sensors, more surfaces

- **GPU telemetry** — power draw (W), fan %, VRAM used/total from NVML, plus new metrics `gpu_power`, `gpu_fan`, `vram`, `vram_pct`.
- **Per-core matrix widget** — 1–8 columns of tiny bars for every logical core (12 here), amber at ≥85 %, optional background track. Column count is the widget's `bars` property.
- **Network widget** — download/upload in MB/s from the system network counters, with ping to `1.1.1.1` on a 5 s background thread; metrics `net_down`, `net_up`, `ping` also usable in text/bar widgets.
- **Album-art palette** — a theme can set `"palette": "album"`, and any colour written as `album` becomes the dominant hue of the current cover art. Designer has a *Tint accents from cover art* checkbox; type `album` into a colour field to opt that part in.
- **Boot splash** — a 1.2 s card with the product name on every daemon connect, so a restart isn't a flash of dashboard.
- **Idle attract screen** — after N idle minutes the panel fades to a large clock + date instead of burning a static dashboard (off by default, configurable in Panel → Burn-in).

## 0.4.1

- **Panel settings now take effect immediately.** The daemon only reloaded `panel-config.json` at the top of its main loop, which video overlays bypass for ~22 s. The reload now also runs inside the overlay, image and video loops (~every 0.5 s), so orientation and brightness changes land within a second or two.
- **Orientation survives reconnects.** A link drop used to reset rotation to the panel's native angle; the configured override is now re-applied at every connect.
- **Video mode re-extracts when rotation changes.** Its frame cache is keyed on the rotation, so switching 270 → 90 doesn't keep showing frames baked at the old angle.
- **Visible save affordance** in the Panel tab: "Changes apply immediately and save automatically", a `Save settings` button, and a green `Saved` confirmation for three seconds after a change.

## 0.4.0 — Panel tab

A fourth workspace tab for the hardware itself.

- **Link** — live state, port, firmware, model, UID, native angle and the panel's hardware brightness, read from the panel at connect (now retried up to three times, so the usual `fw ?` on the first try is gone).
- **Display** — software brightness (15–100%), applied in the daemon to every frame (dashboard, overlay, video and test patterns); orientation override 0/90/180/270 for a remounted panel.
- **Burn-in guard** — pixel shift every N minutes by N pixels, dim after idle for M minutes to a chosen level, and a night window that blanks the panel (`HH:MM` start/end, wraps midnight).
- **Test patterns** — colour bars (with a 0–100% grey strip), grayscale ramp, gamma steps, alignment grid, and solid white/grey/red/green/blue/black. One click sends it; *Back to theme* restores the current dashboard.
- **Link event log** — connects and link errors are appended to `link-events.jsonl` (last 120 kept) and shown newest-first in the tab.
- Settings live in `panel-config.json`; the daemon reloads them on change, no restart.

## 0.3.8

- **Layer list is now a real reorder surface.** Rows are 32 px, numbered 1-N, each with a grip handle on the left. Seven rows fit before scrolling.
- **Snapping while you drag.** The insertion point comes from row centres, so it lands in a gap between rows; it draws a 2 px mint line with a dot at that gap while the drag is held.
- **Drop confirmation.** The moved row flashes a mint outline for ~0.9 s and stays selected, so you can see where it landed.
- Hover tints a row, the selected row has a mint edge bar, and the hint explains how to reorder.

## 0.3.7

- **Apply to LCD is now in the Design view**, pinned to the top row next to Add widget, so it is reachable without scrolling past a long property list. Theme name and Save stay at the bottom of the inspector.

## 0.3.6

- **Fixed the video jumping 180 degrees after "Apply to LCD".** Video mode and overlay mode both extracted frames into the same `frames\` folder while keeping separate caches keyed only by path/crop/fps. Playing the video, then applying a theme, meant the overlay reused its stale key, skipped re-extraction, and read frames that had already been rotated by the video pipeline, then rotated them again at composite. Each mode now owns its cache (`frames-video\`, `frames-overlay\`).

## 0.3.5

- New built-in theme **`paper`**: a light, minimalist dashboard on a paper-white ground with a huge clock, long date, three metric rows with hairline rules, mono figures and a single mint bar as the only accent.
- `paper` is selectable everywhere the built-ins are (LCD tab, Media tab, daemon `--theme paper`) and is hidden from the user-theme gallery, like the other built-ins.
## 0.3.4

- **FPS reading corrected for RTSS's rolling window.** RTSS does not expose a cumulative frame counter: each entry holds `dwFrames` for the window `dwTime0..dwTime1` (~1 s), and the window then resets. The previous delta-based sampler therefore saw resets and reported garbage (20 fps for a 200 fps game).
- The sampler now divides frames by the window span, requires a span of at least 300 ms, ignores entries whose window has not refreshed in 2.5 s (closed apps), clamps to 8–480 fps, and still prefers the foreground app.
- Verified live with Forza Horizon 6: 209 → 219 → 213 fps, reported as `forzahorizon6.exe`, ~1 s updates.

## 0.3.3

- **FPS numbers are real now.** The sampler had two sources of garbage:
  - a startup fallback that estimated FPS from RTSS's own window (`frames / span`), which produced one-frame spikes like 1738 fps;
  - background compositors with a visible window but no game, which outbid the actual game.
- The sampler now only measures counters between two of our own samples (needs ≥ 5 frames and ≥ 0.4 s), clamps to a plausible 8–480 fps, ignores our own processes, and prefers the foreground app — falling back to the busiest app that has a **visible, non-minimised** window (enumerated via `EnumWindows`).
- With nothing rendering it reports `--` and the history stays empty, instead of showing a made-up number.

## 0.3.2

- **Themes moved out of the property column.** The Designer tab now has two views, `Design` and `Themes`, switched at the top of the page.
  - `Design` keeps the canvas, the Add widget menu, layers and properties — the gallery no longer competes with them for height.
  - `Themes` is a full-width grid of 196 px live previews, with the name field, Save theme and Apply to LCD at the top. Clicking a tile loads it and returns to Design.
- The Designer remembers which view you were in (also across restarts).

## 0.3.1

- **Designer scrolling.** With a tall widget selected (weather has ~10 property rows) the inspector ran past the window and could not be reached. The Designer page now scrolls as a whole, so every property, the theme gallery and the Apply action stay reachable at any window size.
- The inspector keeps its full width while scrolling instead of being squeezed by a nested scroll container.

## 0.3.0 — designed, not vibecoded

Full interface pass following the unslop method ([heydamir/unslop](https://github.com/heydamir/unslop), CC BY 4.0).

- **Shell**: a 248 px navigation rail replaces the top bar and tab strip. Brand, workspace, three destinations, and a footer with the live link status in mono plus the autostart toggle.
- **Type**: Segoe UI for the interface and Consolas for figures, five sizes, no uppercase tracked labels, sentence case throughout.
- **Colour**: one graphite ramp (background, panel, raised, hairline), three text roles, one mint accent. The OS light theme can no longer leak in.
- **Surfaces**: controls sit at radius 8, grouped columns at 12; borders are hairlines instead of white 2 px frames.
- **Canvas signature**: every panel preview now has registration ticks and a hairline frame — the one detail that belongs to this product.
- **Designer**: thirteen equal buttons became one `Add widget` menu; layers are reorderable rows with a quiet selection bar; `Apply to LCD` is the single primary action.
- **Media / LCD**: source, crop, output and theme grouped into labelled sections with aligned mono values; primary actions are off-white, secondary actions are ghost buttons.
- Copy: "SHOW ON LCD" → "Output", "THEMES" → "Themes", "DEFAULT DASHBOARD" → "Dashboard", no ellipsis buttons, no exclamation.

## 0.2.3

- **Fixed the panel blinking.** Two causes, both fixed:
  - every reconnect called the panel's *clear* command, so a dropped link blanked the screen and repainted it — that was the visible on/off flash. Reconnects no longer clear; the next full frame simply repaints.
  - a heavy theme (spectrum + rings + cover art + lyrics) over 4K video at 20 fps was bursting 220 KB JPEGs and overrunning the panel's USB buffer (`semaphore timeout`, os error 121 every ~5 s). The overlay budget is now 70 KB/frame, which the link sustains indefinitely.
- Overlay streams are also verified to run 90 s+ with zero send errors at 20 fps (~1 % of one core, 55 MB).

## 0.2.2

- **Lyrics readability**: the active line now sits on a translucent rounded highlight (default `#000000B0`), so it stays legible over video or busy artwork. The colour — including the alpha byte — and the padding are configurable per widget; set alpha to `00` to turn it off.

## 0.2.1

- **Lyrics fix**: players often publish a channel in the artist field (e.g. title `"Skusta Clee - Kalimutan Ka (Lyrics)"`, artist `"GOLDY LYRICS"`), which never matches any lyrics database. Lookup now builds candidates — splits `Artist - Title` in the title field, strips `(Lyrics)`, `(Official Video)`, `VEVO`, `- Topic` etc., and tries exact `get` → track/artist `search` → free-text `q=`, preferring synced results with the closest duration.
- Lyrics now refresh during video/image overlays too, not only between dashboard frames.

## 0.2.0

- **Audio spectrum** widget: WASAPI loopback capture of the default output device, 1024-point FFT, 48 log-spaced bands, 4–64 bars, vertical or mirrored, optional gradient. Dashboards containing a spectrum widget render at 20 fps (2 fps otherwise).
- **Synced lyrics** widget: LRCLIB lookup with `get` → `search` fallback, LRC parsing, active line follows the interpolated player position, 1–8 lines visible; plain lyrics are shown statically when the database has no timings.
- Designer: Spectrum and Lyrics widgets with live previews (bands come from `spectrum.json`, lyrics from `lyrics.json`).
- Fixed mojibake labels (`480 x 480`, `LCD: dashboard - 2 fps`, `30-60 s`).
- GUI remembers the last tab.
- Diagnostics: `--spectrum-test`, `--lyrics-test`, `--fps-test`, `--wx-test`, `--np-test`, `--render <theme> <out.png>`.

## 0.1.0 — first public release

- Native Rust daemon for the LOVINGCOOL / TXW818 480×480 USB LCD (`33C3:7791`, CDC serial, 2 Mbaud).
- JPEG-only streaming with keepalive, 270° composite rotation, 2 fps dashboards and up to 20 fps video overlays.
- Theme engine: text, metric, bar, ring, graph, clock, date, image and rect widgets, animated bars/rings, gradients, opacity, per-part colours, system fonts.
- Designer: click-select, drag, resize (Shift = proportional), z-order, per-widget properties, named themes with live thumbnails, autostart toggle.
- Now playing widget with artwork and progress from the Windows media session (SMTC).
- Weather widget (Open-Meteo, no API key) with day/night icons and 3-day forecast.
- Game FPS widget fed by RTSS shared memory, with a frame-rate graph.
- Builds with `cargo build --release`; no runtime dependencies beyond ffmpeg (video), Afterburner/RTSS (CPU temp, FPS) and the NVIDIA driver (GPU stats).
