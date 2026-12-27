<div align="center">
  <img src="assets/icon.png" width="96" alt="AIGO-RS Icon" />
  <h1>AIGO-RS</h1>
  <p><a href="README.md">简体中文</a> · <strong>English</strong></p>
  <p><strong>Lightweight native Rust + <a href="https://github.com/W-Mai/mirui">mirui</a> control center for AIGO / Byyeetek USB AIO LCD displays</strong></p>
  <p>
    <a href="https://github.com/PushTracer/aigo-rs/releases"><img alt="Release" src="https://img.shields.io/badge/release-v1.1.1-00dcff?style=flat-square" /></a>
    <img alt="Rust" src="https://img.shields.io/badge/rust-1.88+-orange?style=flat-square" />
    <img alt="License" src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-green?style=flat-square" />
    <img alt="Platform" src="https://img.shields.io/badge/platform-Windows%20x64-blue?style=flat-square" />
  </p>
</div>

---

<div align="center">
  <img src="assets/live_telemetry_preview.jpg" width="280" alt="AIGO-RS Live 320x320 Telemetry Dashboard" />
  <br />
  <sub>Hardware-rendered 320×320 anti-aliased live telemetry dashboard (Segoe UI + <code>mirui 0.64</code> vector arc gauges)</sub>
</div>

## Why AIGO-RS?

The official AIGO v1.5.6 client bundles Electron + Chromium + OpenCV + FFmpeg — over **500 MB** just to drive a 320×320 AIO cooler LCD. Built on the open reverse-engineered protocol [byyeetek-aigo-protocol](https://github.com/PushTracer/byyeetek-aigo-protocol), **AIGO-RS** is a lightweight native Rust replacement powered by **`mirui 0.64`** + **`mirvm 0.64`**:

| Metric | Official AIGO v1.5.6 | **AIGO-RS v1.1.1** |
| --- | --- | --- |
| Stack | Electron 25 + Chromium 114 + Vue | **Rust + `mirui 0.64` + `mirvm 0.64`** |
| Binary size | **500+ MB** | **`~10.7 MiB`** (`aigo-rs.exe`) |
| Video FPS (320×320) | 23.08 FPS | **Selectable 10 / 15 / 20 / 24 / 30 FPS (PTS-synced)** |
| Decode/render (1088×1088 MP4) | Offscreen browser capture | **`~9.6 ms` avg** (native Media Foundation + fixed-point scaler) |
| USB HID transfer | — | **`~4.5 ms` / frame** |
| Desktop UI | Heavy Electron web view | **4K HiDPI 5-tab obsidian UI (releases 4K buffer in tray)** |
| Typography | Browser font engine | **`ab_glyph` smooth TrueType (Segoe UI + single-file CJK synthetic bold)** |
| Background power | Constant full polling | **`TelemetryMask` on-demand polling (0 polls when OSD hidden)** |
| Themes | Fixed templates | **Freeform JSON Studio + sandboxed `mirvm` `.mirx` live execution & hot-reload** |
| Hardware safety | — | **Hard bootloader block + read-only sensors + auto-suspend on shutdown/sleep** |

## Features

- **4-thread low-latency architecture**: Main UI thread (`mirui 0.64` `SoftbufferHost`, direct 4K RGBA8888 + partial-blit preview) / on-demand telemetry thread / headless render & encode thread (1 ms phase-locked pacing) / isolated USB HID I/O thread (`LatestFrameSlot` drop-oldest + dual-priority control preemption + 10 ms heartbeat drain + 500 ms auto-reconnect).
- **Zero-dependency native video & live crop**: Plays and seamlessly loops MP4/MOV/MKV/AVI/WMV via Windows Media Foundation with selectable **10 / 15 / 20 / 24 / 30 FPS**, 1.0× real-time PTS sync, fixed-point bilinear scaling, drag-to-pan, and mouse-wheel zoom.
- **Read-only hardware monitoring (27 metrics)**: Dynamic `nvml.dll` loader for NVIDIA GPU sensors (temp/load/power/core & mem clocks/VRAM/fan/P-State); Win32 CPU load/freq/process CPU%/RAM/disk/network/uptime; automatic **read-only** bridge for **HWiNFO64 / AIDA64 / MSI Afterburner / LibreHardwareMonitor** CPU temp and pump RPM.
- **Background power saving & diagnostics**: Frees the 4K UI framebuffer when minimized to the system tray and disables unused sensor collectors based on visible theme widgets. **System & Diagnostics → Diagnostics & Resources** shows live process CPU%, total CPU%, render load, memory breakdown, and active sensors.
- **Shutdown / sleep auto-suspend**: Uses a hidden top-level window to receive `WM_QUERYENDSESSION` / `WM_ENDSESSION` / `PBT_APMSUSPEND` and synchronously executes `realtimeDisplay(false)` + `displayInSleep` + `power(suspend)` so the LCD does not keep looping the factory logo animation.
- **Dual-track theme engine**:
  - **Track A (JSON Studio)**: 3 built-in presets (`cyber` / `minimal` / `clock`), 3-tab inspector with drag-and-drop canvas, 27 bindable metrics, 7 TrueType fonts, save-as / import / export, and visible theme folder management.
  - **Track B (`.mirx` dynamic modules)**: Full sandboxed `mirvm 0.64` execution runtime (`100,000` fuel limit, read-only `"aigo"` `NativeApi`, reactive `Telemetry` model binding, smooth TrueType text overlay, mtime hot-reload, and fault-contained fallback), shipping with ready-to-run `themes/mirx/aigo_vm_telemetry.mirx`.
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

- **AI Agent Guide (Bilingual)**: [AGENTS.md](AGENTS.md)
- **Deep Technical Guide**: [简体中文](docs/AI_DEV_GUIDE.md) · [English](docs/AI_DEV_GUIDE.en.md)
- **USB Protocol Reference**: [简体中文](protocol.zh-CN.md) · [English](protocol.en.md) (full repo: [byyeetek-aigo-protocol](https://github.com/PushTracer/byyeetek-aigo-protocol))
- **Changelog**: [简体中文](CHANGELOG.md) · [English](CHANGELOG.en.md)
- **`.mirx` Dynamic Themes**: [themes/mirx_telemetry/README.md](themes/mirx_telemetry/README.md)

## License

Dual-licensed under **MIT** or **Apache-2.0**. See [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).
