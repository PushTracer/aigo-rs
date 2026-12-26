# AGENTS.md — AI Coding Agent Guide for AIGO-RS

> Read this file first before modifying code in this repository. For deep subsystem internals, see [docs/AI_DEV_GUIDE.md](docs/AI_DEV_GUIDE.md).

## Project Overview

**AIGO-RS** is a lightweight, native Rust (`mirui 0.64` + `mirvm 0.64`) control center for **AIGO / Byyeetek** USB AIO cooler LCD displays, verified on **AIGO Bingpo R360** (`VID 0x1D6B / PID 0x011D`, `320×320`, embedded Linux `V1.2.7`). It replaces the 500+ MB Electron `AIGO.exe` with a ~5.8 MB native Windows binary.

```text
+-----------------------------------------------------------------------+
|                         aigo-rs (4-Thread App)                        |
+-----------------+------------------+-----------------+----------------+
| Main UI Thread  | Telemetry Thread | Render Thread   | Device IO      |
| mirui 0.64      | aigo-telemetry   | aigo-render +   | aigo-transport |
| SoftbufferHost  | NVML / Win32 /   | aigo-media (MF) | Overlapped HID |
| Direct RGBA8888 | SHM (read-only)  | 1ms phase-lock  | Drop-oldest    |
+--------+--------+--------+---------+--------+--------+-------+--------+
         | UiCommand       ^ TelemetryMask    | JPEG TLV       | HID 1024B
         +-----------------+------------------+----------------+
                                     |
                      AIGO Bingpo R360 (0x1D6B:0x011D)
```

## Non-Negotiable Safety & Style Rules

1. **Bootloader hard block**: NEVER open, probe, or send packets to firmware bootloader **`VID 0x33C3 / PID 0x6677`**. Keep enforcement in both `aigo-proto` and `aigo-transport`.
2. **Read-only sensors**: ALL CPU/GPU/pump/fan/temperature APIs must remain **strictly read-only**. Never write to Super-IO, MSR, fan controllers, or send `fanLCDSet`.
3. **No destructive auto-commands**: Never auto-execute `reboot`, `recovery`, `snSet`, or `mediaDelete`. Keep `aigo-cli raw` restricted to the safe allowlist.
4. **Visual style**: **Never use pixel-art UI or bitmap fonts.** Use smooth anti-aliased TrueType (`ab_glyph` + Segoe UI / `msyh.ttc`) and modern obsidian (`#0A0D14`) + icy-cyan (`#00D2FF`) rounded vector styling.
5. **Privacy**: Never commit user-specific local paths (e.g., `D:\picture\...`), personal tokens, build outputs (`target/`), or test archives (`*.zip`).
6. **Zero warnings**: Every change must keep `.\build.ps1 test --workspace` green with 0 compiler warnings.

## Workspace Crate Map

| Path | Responsibility | Key Files |
| --- | --- | --- |
| `crates/aigo-proto` | Wire protocol (`MessageFrame`, `0x5B` escaping, checksum, HTTP/1-like control builders, `DataFrameTLV`, device PID table, safety allowlist) | `src/lib.rs`, `src/frame.rs`, `src/control.rs`, `src/tlv.rs`, `src/devices.rs` |
| `crates/aigo-transport` | Overlapped Win32 HID I/O, `LatestFrameSlot` (drop-oldest), dual-priority control preemption, handshake sync (`displayInSleep`/`timeout`), `suspend_for_shutdown`, auto-reconnect, `MockBackend` | `src/worker.rs`, `src/win_hid.rs`, `src/frame_slot.rs`, `src/mock.rs` |
| `crates/aigo-telemetry` | Read-only hardware telemetry: `nvml.dll` loader, Win32 CPU/process-CPU/mem/disk/net/uptime, 4-source shared-memory bridge (HWiNFO64, AIDA64, MSI Afterburner, LHM), `TelemetryMask` on-demand polling | `src/model.rs`, `src/win_sysinfo.rs`, `src/nvml.rs`, `src/shared_mem.rs`, `src/worker.rs` |
| `crates/aigo-media` | Zero-dependency Windows Media Foundation looping MP4/MOV/MKV/AVI/WMV player (PTS-synced, fixed-point scaler), image/GIF crop & pan/zoom (`CropSetting`), GDI screen capture, media library | `src/mf_video.rs`, `src/crop.rs`, `src/library.rs`, `src/capture.rs` |
| `crates/aigo-render` | `mirui 0.64` headless surface (`App::headless`), Track A JSON OSD themes + editor (`OsdEditorState`), Track B `mirvm 0.64` `.mirx` host + hot reload, TrueType AA text renderer, `required_telemetry_mask()` | `src/pipeline.rs`, `src/theme.rs`, `src/editor.rs`, `src/text_render.rs`, `src/mirx_host.rs` |
| `crates/aigo-ui` | 5-tab native desktop UI (`冷头总览`, `画面裁剪`, `自由排版`, `硬件监控`, `系统与诊断`), direct-RGBA 4K HiDPI rendering, partial-blit preview, tray backing release, `AppConfig`, i18n (`ZhCn` / `ZhTw` / `En`) | `src/app.rs`, `src/state.rs`, `src/config.rs`, `src/i18n.rs` |
| `apps/aigo-cli` | Standalone CLI for device listing, probing, brightness/rotate/timeout/power, benchmarking, safe raw commands | `src/main.rs` |
| `apps/aigo-rs` | Desktop client entry point: 4-thread `Coordinator`, 1 ms phase-locked render loop, Win32 icon/tray/autostart/file dialogs/lock-screen/shutdown (`WM_ENDSESSION` + `PBT_APMSUSPEND`) integration, COFF `.rsrc` icon+manifest build script | `src/main.rs`, `src/coordinator.rs`, `src/win_platform.rs`, `build.rs` |

## Build, Test & Release (Windows)

Always prefer `.\build.ps1` over bare `cargo` on GNU Windows (`x86_64-pc-windows-gnu`): it compiles the zero-download `tools/bin/dlltool.exe` shim if missing AND filters conflicting `LLVM-MinGW` entries from `PATH` so Rust uses its self-contained GNU linker (`libgcc.a` / `libgcc_eh.a`).

```powershell
# Stop any running GUI instance before relinking release (avoids os error 5 lock)
Stop-Process -Name aigo-rs -Force -ErrorAction SilentlyContinue

# Run all unit tests (mocked HID, protocol vectors, MF COM, UI 2x HiDPI)
.\build.ps1 test --workspace

# Build optimized release binaries (~5.8 MB, strip=true, lto=thin)
.\build.ps1 build --release -p aigo-rs -p aigo-cli

# CLI sanity & preview export (no device required for --export-preview)
.\target\release\aigo-rs.exe --export-preview preview.jpg --theme cyber
.\target\release\aigo-cli.exe list
```

## Protocol Cheat Sheet (`0x1D6B:0x011D`)

- **Report layout**: Windows HID writes **1025 bytes** (`0x00` Report ID + 1024 B payload).
- **Control framing (`MessageFrame`)**: `0x5A | total_len(u16BE = unescaped + 5) | escaped(payload) | checksum | 0x5A`. Escape `0x5A -> 5B 01`, `0x5B -> 5B 02`.
- **Verified JSON keys** (strict!):
  - `POST brightness 1`: `{"value": 0..100}` (NOT `"brightness"`)
  - `POST timeout 1`: `{"value": <secs>}` (missing key sets `2147483647`!)
  - `POST mode 1`: `{"value": <u8>}` (missing key sets `2147483647`!)
  - `POST rotate 1`: `{"degree": 0|90|180|270}`
  - `POST displayInSleep 1`: `{"enable": true|false}`
  - `POST realtimeDisplay 1`: `{"enable": true|false}`
  - `POST power 1`: `{"event": "resume" | "suspend"}`
- **Shutdown / sleep suspend sequence** (`DeviceClient::suspend_for_shutdown`):
  1. Set `streaming_paused = true` and drain `frame_slot` so no late JPEG re-enables realtime display.
  2. Send `realtimeDisplay(false)` → `displayInSleep(keep_on)` → (if `!keep_on`) `power(suspend)`.
  3. Triggered synchronously from `WM_ENDSESSION`, `PBT_APMSUSPEND`, and `Coordinator::stop()`.
- **Realtime video (`DataFrameTLV`)**: Tag `0x5C`, `length(u16BE = 21 + chunk_len)`, `seq_sec(0..59)`, `total_blocks`, `block_index`, `media_type(0x01)`, 15×`0x00`, ≤1000 B JPEG chunk, zero-padded to 1024 B.

## Common Extension Recipes

- **Add a new read-only telemetry metric**:
  1. Add field to `TelemetrySnapshot` & entry to `METRIC_CATALOG` + `metric_by_key` + `metric_ratio_by_key` in `crates/aigo-telemetry/src/model.rs`.
  2. Map the key in `TelemetryMask::for_metric_key` (`crates/aigo-telemetry/src/model.rs`).
  3. Populate the field in `TelemetryCollector::sample_masked` (`crates/aigo-telemetry/src/worker.rs`) only when its mask bit is set.
  4. Add a unit test in `crates/aigo-telemetry/src/lib.rs`.
- **Add a new OSD widget kind**:
  1. Extend `WidgetKind` in `crates/aigo-render/src/theme.rs` and update `required_telemetry_mask()`.
  2. Render it in `crates/aigo-render/src/mirui_headless.rs`.
  3. Handle it in `crates/aigo-render/src/editor.rs` and `crates/aigo-ui/src/app.rs` (`draw_editor_style`).
- **Add a new UI setting / command**:
  1. Add `#[serde(default = "...")]` field to `AppConfig` (`crates/aigo-ui/src/config.rs`) for backward compatibility with existing `config.json`.
  2. Add variant to `UiCommand` (`crates/aigo-ui/src/state.rs`).
  3. Handle it in `handle_command` (`apps/aigo-rs/src/coordinator.rs`) and wire the UI control in `crates/aigo-ui/src/app.rs`.
- **Add a new AIGO / Byyeetek PID**:
  1. Add the verified entry to `crates/aigo-proto/src/devices.rs` (never add `0x33C3:0x6677`!).
  2. Update the compatibility table in `README.md`.

## Pre-Commit Checklist

1. `.\build.ps1 test --workspace` passes with **0 warnings**.
2. `.\build.ps1 build --release -p aigo-rs -p aigo-cli` succeeds.
3. No temporary debug tests (`_tmp_*`), scratch images, or hardcoded local paths remain (`git status --short`).
4. If UI layout changed, visually verify a 2× HiDPI (`2240×1440`) snapshot for clipping, overlap, and missing glyphs (avoid rare Unicode symbols that render as `□` in `segoeui.ttf` / `msyh.ttc`).
