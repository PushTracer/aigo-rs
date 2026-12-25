# Changelog

All notable changes to **AIGO-RS** are documented in this file.

## [1.0.0] - 2026-12-25

### Added
- **Pure-Rust protocol crate (`aigo-proto`)**: `#![no_std]` + `alloc` implementation of `MessageFrame` (`0x5A` framing, `0x5B` escaping, checksum verification), HTTP/1-like control commands (all 18 commands enumerated), `DataFrameTLV` (`0x5C`) JPEG streaming encoder/reassembler, 10-device `VID 0x1D6B` compatibility matrix, and hard safety blocking of bootloader `VID 0x33C3 / PID 0x6677`.
- **Hardware-verified control schemas** on AIGO Bingpo R360 (`V1.2.7`):
  - `POST brightness 1`: `{"value": 0..100}`
  - `POST rotate 1`: `{"degree": 0|90|180|270}`
  - `POST timeout 1`: `{"value": <seconds>}`
  - `POST mode 1`: `{"value": <u8>}`
  - `POST displayInSleep 1`: `{"enable": true|false}`
- **Transport layer (`aigo-transport`)**: Pure-Rust Win32 HID overlapped I/O (`windows-sys 0.59`), drop-oldest `LatestFrameSlot`, dedicated auto-reconnecting worker thread with 1 Hz heartbeat and dual-priority scheduling (control preempts frames), plus in-memory `MockBackend`.
- **Read-only hardware telemetry (`aigo-telemetry`)**: Dynamic `nvml.dll` loader for NVIDIA GPU sensors (temperature, load, power, clock, VRAM, fan%), Win32 CPU/RAM/Disk/Network/RSS counters, strictly read-only HWiNFO64 / LibreHardwareMonitor shared memory bridge, and zero-WMI registry static hardware spec reader.
- **Media & screen casting (`aigo-media`)**: Image crop/zoom/pan/rotate, PNG thumbnail generation, GIF animation decoder/player, pure-Rust GIF recorder, optional external FFmpeg CLI detection & video decoding, Win32 GDI `BitBlt` region screen capturer, and persistent JSON media library.
- **Smooth `mirui 0.64` + `mirvm 0.64` render engine (`aigo-render`)**:
  - Anti-aliased `App::headless` + `Canvas` + `SwRenderer` vector dashboards (rounded borders, circular arc gauges, progress bars, live sparklines).
  - Smooth TrueType typography (`ab_glyph 0.2`) loading Windows `Segoe UI` + on-demand lazy-loaded `Microsoft YaHei` CJK fonts.
  - Dual-track themes: Track A JSON OSD manifests (3 built-in presets: `cyber`, `minimal`, `clock`) with undo/redo `OsdEditorState`, and Track B `mirvm 0.64` `.mirx` dynamic module discovery, verification, mtime hot-reload, and fault containment.
- **Native desktop Control Center (`aigo-ui`)**: `mirui 0.64` `SoftbufferHost` (1120×720) with anti-aliased rounded dark UI, 8 routes (Overview, Screen Control, Media & Cast, Theme Editor & `.mirx`, Telemetry, Hardware Specs, Diagnostics, Settings), native Chinese (Simplified & Traditional) and English i18n, and persistent JSON config.
- **Production desktop app (`aigo-rs`) & CLI (`aigo-cli`)**:
  - Official multi-size application icon (`assets/icon.ico`, embedded into `aigo-rs.exe` via pure-Rust x86_64 COFF `.rsrc` generator in `build.rs`).
  - Windows GUI subsystem release build (`windows_subsystem = "windows"`) with automatic `AttachConsole` for CLI flags (`--headless-demo`, `--export-preview`, `--help`).
  - Single-instance mutex guard, `HKCU\...\Run` autostart toggle, system tray icon, and `WM_WTSSESSION_CHANGE` / `WM_POWERBROADCAST` lock-screen auto-sleep & wake-resume watcher.
- **Zero-download toolchain shim (`tools/dlltool_shim.rs` + `build.ps1`)** enabling `raw-dylib` builds with Rust's bundled `lld-link.exe` on `x86_64-pc-windows-gnu`.
- **CI workflow** (`.github/workflows/ci.yml`) testing `no_std`, full workspace unit tests, and Windows Release builds.

### Performance (Release, AIGO Bingpo R360)
- Binary size: **`~5.1 MB`** (`aigo-rs.exe`) / **`~2.0 MB`** (`aigo-cli.exe`), compared to 500+ MB official Electron package.
- Streaming benchmark (`aigo-cli bench --fps 24 --secs 5`): **23.62 FPS**, **0 dropped frames** (30 KB/frame average).
- Render + JPEG encode: **~1.5 ms / frame** (320×320, Q=85, ~17 KB).
- USB HID transfer: **~4.5 ms / frame**.
