<div align="center">
  <img src="assets/icon.png" width="96" alt="AIGO-RS Icon" />
  <h1>AIGO-RS</h1>
  <p><a href="README.md">简体中文</a> · <strong>English</strong></p>
  <p><strong>Lightweight native Rust + <a href="https://github.com/W-Mai/mirui">mirui</a> control center for AIGO / Byyeetek USB AIO LCD displays</strong></p>
  <p>
    <a href="https://pushtracer.github.io/aigo-rs/?lang=en"><img alt="Website" src="https://img.shields.io/badge/website-pushtracer.github.io%2Faigo--rs-0071e3?style=flat-square" /></a>
    <a href="https://github.com/PushTracer/aigo-rs/releases"><img alt="Release" src="https://img.shields.io/badge/release-v1.2.3-00dcff?style=flat-square" /></a>
    <img alt="Rust" src="https://img.shields.io/badge/rust-tested%201.101.0-orange?style=flat-square" />
    <img alt="License" src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-green?style=flat-square" />
    <img alt="Platform" src="https://img.shields.io/badge/platform-Windows%20x64-blue?style=flat-square" />
  </p>
  <p><a href="https://pushtracer.github.io/aigo-rs/?lang=en"><strong>Official Website: https://pushtracer.github.io/aigo-rs/</strong></a></p>
</div>

---

<div align="center">
  <img src="assets/live_telemetry_preview.jpg" width="280" alt="AIGO-RS Live 320x320 Telemetry Dashboard" />
  <br />
  <sub>Hardware-rendered 320×320 anti-aliased live telemetry dashboard (Segoe UI + <code>mirui 0.65</code> vector arc gauges)</sub>
</div>

## Preview and temperature alerts

Fixed partial updates that stretched the preview across the desktop window. This fix covers the desktop preview. Physical LCD flicker remains unverified.

Enable **System → Preferences → Temperature alert** to start at 85 °C. Adjust in 1 °C steps from 40 to 115 °C. Fahrenheit display converts automatically. The hottest available CPU or GPU reading must reach the limit three times in a row to show the orange-red stripe at the top. Three readings at least 3 °C below the limit clear it. Missing readings or six seconds without fresh data clear the stripe and show a waiting state. The feature starts off, remembers the limit when disabled and sends no Windows notifications.

**Theme studio → Widget alert** changes the color of a numeric JSON widget at a percentage of its range. Press Enter to apply or submit an empty field to clear. Changing the bound metric resets that widget’s range and alert.

Portable themes now support an optional module. Import checks it without running it. Select it in Studio to run it. The [theme SDK](docs/THEME_SDK.md) covers packaging and offline diagnostics.

## v1.2.3 · Windows x64

[Download for Windows x64](https://github.com/PushTracer/aigo-rs/releases/download/v1.2.3/aigo-rs-v1.2.3-windows-x64.zip) · [SHA-256](https://github.com/PushTracer/aigo-rs/releases/download/v1.2.3/aigo-rs-v1.2.3-windows-x64.zip.sha256) · [Changelog](CHANGELOG.en.md)

Back up settings and themes, exit the previous tray instance and close AIGO.exe. Extract the full archive to a new directory and run `aigo-rs.exe`.

Automatic scenes are off by default. Switching rules resets the playlist timer. Unreadable files are skipped and retried later. After changing brightness or a visual manually, toggle scenes off and on to resume the schedule. Temporary scenes keep their own undo history. If the tray icon cannot be restored, the main window remains accessible. Check the log for shortcut conflicts.

Studio preserves wide canvas proportions. Scroll over the image to zoom up to 8× and select **Fit canvas** to reset. Zoom affects the editor only. If a dynamic module disappears, the previous working version keeps running and the app retries when the file returns.

From a source checkout, run `python -B tools/run_offline.py` with cached build dependencies, Windows Media Foundation and an FFmpeg build with libx264. The script also supports imageio-ffmpeg. It uses synthetic media and mock HID.

This release uses mirui and mirvm 0.65.0. The bundled module has been rebuilt. Third-party modules targeting the previous ABI need recompilation. JSON themes continue to work. See the [validation report](docs/VALIDATION_0.65.md) and [theme SDK](docs/THEME_SDK.md) in Chinese.

This release prioritizes runtime performance with CPU-dispatched JPEG encoding, reusable frame buffers, on-demand redraws and background first-frame decoding for images, GIFs and videos. Browse media by category or page, favorite items, change display names, relink moved files or keep a managed copy. Studio includes multilingual metric search and optional graph smoothing.

Open Telemetry → Sources to change the preferred source for each of nine read-only metrics. HWiNFO sensor, instance and reading IDs distinguish identical labels. Preferences apply on the next sample with automatic fallback. GPU UUID changes still require a restart.

The v1.2.1 build was checked with synthetic H.264 content and simulated HID at all five output rates. The 1088×1088 and USB measurements below are historical. To roll back, exit the app and restore [v1.2.2](https://github.com/PushTracer/aigo-rs/releases/tag/v1.2.2) with its matching configuration and modules.

**Automatic update checks are on by default.** Turn them off under System → Preferences → Software updates. The setting persists and manual checks remain available. The primary desktop instance checks GitHub Releases when due, starting about 30 seconds after the UI is ready. A successful check is valid for 24 hours. Failures back off for 1 hour, 6 hours and then 24 hours. GitHub sees normal network metadata including IP address, time, app version and cache validator. The client sends no device ID, telemetry, file paths, screen content or themes. It only opens the fixed release page on request. There is no automated download, installation or firmware action.

Run `aigo-rs.exe --sample-preview --theme cyber --export-preview preview.jpg` to use fixed data without enumerating HID devices. Desktop streaming is enabled only for the verified 320×320 R360. Other sizes are supported for offline layout checks.

## Why AIGO-RS?

The official AIGO v1.5.6 client bundles Electron + Chromium + OpenCV + FFmpeg — over **500 MB** just to drive a 320×320 AIO cooler LCD. Built on the open reverse-engineered protocol [byyeetek-aigo-protocol](https://github.com/PushTracer/byyeetek-aigo-protocol), **AIGO-RS** is a lightweight native Rust replacement powered by **`mirui 0.65`** + **`mirvm 0.65`**:

| Metric | Official AIGO v1.5.6 | **AIGO-RS v1.2.3** |
| --- | --- | --- |
| Stack | Electron 25 + Chromium 114 + Vue | **Rust + `mirui 0.65` + `mirvm 0.65`** |
| Binary size | **500+ MB** | **`~12.1 MiB`** (`aigo-rs.exe`) |
| Video FPS (320×320) | 23.08 FPS | **Selectable 10 / 15 / 20 / 24 / 30 FPS (PTS-synced)** |
| Decode/render (1088×1088 MP4) | Offscreen browser capture | **`~9.6 ms` avg** (native Media Foundation + fixed-point scaler) |
| USB HID transfer | — | **`~4.5 ms` / frame** |
| Desktop UI | Heavy Electron web view | **4K HiDPI 5-tab obsidian UI (releases 4K buffer in tray)** |
| Typography | Browser font engine | **`ab_glyph` smooth TrueType (Segoe UI + single-file CJK synthetic bold)** |
| Background power | Constant full polling | **`TelemetryMask` on-demand polling (0 polls when OSD hidden)** |
| Themes | Fixed templates | **Freeform JSON Studio + sandboxed `mirvm` `.mirx` live execution & hot-reload** |
| Hardware safety | — | **Hard bootloader block + read-only sensors + auto-suspend on shutdown/sleep** |

## Features

- **Four core worker threads**: Main UI thread (`mirui 0.65` `SoftbufferHost`, direct 4K RGBA8888 + partial-blit preview) / on-demand telemetry thread / headless render & encode thread (1 ms phase-locked pacing) / isolated USB HID I/O thread (`LatestFrameSlot` drop-oldest + dual-priority control preemption + 10 ms heartbeat drain + 500 ms auto-reconnect).
- **Zero-dependency native video & live crop**: Plays and seamlessly loops MP4/MOV/MKV/AVI/WMV via Windows Media Foundation with selectable **10 / 15 / 20 / 24 / 30 FPS**, 1.0× real-time PTS sync, fixed-point bilinear scaling, drag-to-pan, and mouse-wheel zoom.
- **Read-only hardware monitoring (29 metrics)**: Dynamic `nvml.dll` loader for NVIDIA GPU sensors (temp/load/power/core & mem clocks/VRAM/fan/P-State); Win32 CPU load/freq/process CPU%/RAM/disk/network/uptime; automatic **read-only** bridge for **HWiNFO64 / AIDA64 / MSI Afterburner / LibreHardwareMonitor** CPU temp and pump RPM.
- **Background power saving & diagnostics**: Frees the 4K UI framebuffer when minimized to the system tray and disables unused sensor collectors based on visible theme widgets. **System & Diagnostics → Diagnostics & Resources** shows live process CPU%, total CPU%, render load, memory breakdown, and active sensors.
- **Shutdown / sleep auto-suspend**: Uses a hidden top-level window to receive `WM_QUERYENDSESSION` / `WM_ENDSESSION` / `PBT_APMSUSPEND` and synchronously executes `realtimeDisplay(false)` + `displayInSleep` + `power(suspend)` so the LCD does not keep looping the factory logo animation.
- **Dual-track theme engine**:
  - **Track A (JSON Studio)**: 3 built-in presets (`cyber` / `minimal` / `clock`), 3-tab inspector with drag-and-drop canvas, 29 bindable metrics, 7 TrueType fonts, save-as / import / export, and visible theme folder management.
  - **Track B (`.mirx` dynamic modules)**: Full sandboxed `mirvm 0.65` execution runtime (`100,000` fuel limit, read-only `"aigo"` `NativeApi`, reactive `Telemetry` model binding, smooth TrueType text overlay, staged hot reload, and fault-contained fallback), shipping with ready-to-run `themes/mirx/aigo_vm_telemetry.mirx`.
- **Full Windows desktop integration**: Embedded multi-size icon, GUI subsystem, single-instance mutex, tray context menu, `--minimized` autostart, lock-screen sleep/wake, and `ZhCn` / `ZhTw` / `En` i18n.

## Supported Devices (`VID 0x1D6B`)

| Project Code | VID | PID | OS | Verification Status |
| --- | --- | --- | --- | --- |
| **`C03P05S0273`** | **`0x1D6B`** | **`0x011D`** | **Linux** | **Fully verified on hardware (AIGO Bingpo R360, 320×320, V1.2.7)** |
| `C03P02S1099` | `0x1D6B` | `0x0103` | Linux | Listed in device table |
| `C03P04S0600` | `0x1D6B` | `0x0113` | Linux | Listed in device table |
| `C03P06S0340` | `0x1D6B` | `0x0120` | Linux | Listed in device table |
| `C03P07S0599` | `0x1D6B` | `0x0136` | RTOS | Listed in device table |
| `C03P08S0400` | `0x1D6B` | `0x0137` | Linux | Listed in device table |
| `C03P09S0273` | `0x1D6B` | `0x0138` | Linux | Listed in device table |
| `C03P0AS0340` | `0x1D6B` | `0x0139` | Linux | Listed in device table |
| `C03P0ES1099` | `0x1D6B` | `0x0171` | Linux | Listed in device table |
| `C03P0FS0600` | `0x1D6B` | `0x0172` | Linux | Listed in device table |

> **⚠️ Hardware Safety Policy**
> - Both protocol and transport layers strictly block the firmware bootloader (**`VID 0x33C3 / PID 0x6677`**).
> - All fan, pump, and temperature sensors are **strictly read-only**; `aigo-cli raw` is restricted to a safe allowlist.

## Quick Start

> Exit the official `AIGO.exe` first (Windows opens HID handles exclusively).

```powershell
# Launch desktop control center (with tray and shutdown/lock auto-suspend)
.\aigo-rs.exe

# Stream directly to the R360 (cyber / minimal / clock / capture / JSON / .mirx)
.\aigo-rs.exe --headless-demo 60 --theme cyber
.\aigo-rs.exe --headless-demo 60 --theme themes\mirx\aigo_vm_telemetry.mirx

# Export a 320x320 preview JPEG
.\aigo-rs.exe --export-preview preview.jpg --theme cyber
.\aigo-rs.exe --export-preview mirx_preview.jpg --theme themes\mirx\aigo_vm_telemetry.mirx

# CLI diagnostics and controls
.\aigo-cli.exe list
.\aigo-cli.exe probe
.\aigo-cli.exe brightness 80
.\aigo-cli.exe rotate 270
.\aigo-cli.exe bench --fps 24 --secs 5
```

## Build from Source

```powershell
# With MSVC toolchain:
cargo test --workspace
cargo build --release -p aigo-rs -p aigo-cli

# With x86_64-pc-windows-gnu toolchain (auto-compiles dlltool shim and filters conflicting LLVM-MinGW):
powershell -ExecutionPolicy Bypass -File .\build.ps1 test --workspace
powershell -ExecutionPolicy Bypass -File .\build.ps1 build --release -p aigo-rs -p aigo-cli
```

## Documentation

- **Development plans in Chinese** · [Roadmap and acceptance criteria](docs/ROADMAP.md) · [Antigravity CLI handoff](docs/ANTIGRAVITY.md) · [Update checks and privacy](docs/UPDATE_CHECK.md)

- **AI Agent Guide (Bilingual)**: [AGENTS.md](AGENTS.md)
- **Deep Technical Guide**: [简体中文](docs/AI_DEV_GUIDE.md) · [English](docs/AI_DEV_GUIDE.en.md)
- **USB Protocol Reference**: [简体中文](protocol.zh-CN.md) · [English](protocol.en.md) (full repo: [byyeetek-aigo-protocol](https://github.com/PushTracer/byyeetek-aigo-protocol))
- **Changelog**: [简体中文](CHANGELOG.md) · [English](CHANGELOG.en.md)
- **`.mirx` Dynamic Themes**: [themes/mirx_telemetry/README.md](themes/mirx_telemetry/README.md)

## License

Dual-licensed under **MIT** or **Apache-2.0**. See [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).
