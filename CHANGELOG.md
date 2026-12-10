# Changelog

## 0.1.0 — first public release

- Native Rust daemon for the LOVINGCOOL / TXW818 480×480 USB LCD (`33C3:7791`, CDC serial, 2 Mbaud).
- JPEG-only streaming with keepalive, 270° composite rotation, 2 fps dashboards and up to 20 fps video overlays.
- Theme engine: text, metric, bar, ring, graph, clock, date, image and rect widgets, animated bars/rings, gradients, opacity, per-part colours, system fonts.
- Designer: click-select, drag, resize (Shift = proportional), z-order, per-widget properties, named themes with live thumbnails, autostart toggle.
- Now playing widget with artwork and progress from the Windows media session (SMTC).
- Weather widget (Open-Meteo, no API key) with day/night icons and 3-day forecast.
- Game FPS widget fed by RTSS shared memory, with a frame-rate graph.
- Builds with `cargo build --release`; no runtime dependencies beyond ffmpeg (video), Afterburner/RTSS (CPU temp, FPS) and the NVIDIA driver (GPU stats).
