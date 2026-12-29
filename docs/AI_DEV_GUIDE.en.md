# AIGO-RS Deep Technical & AI Developer Guide

[简体中文](AI_DEV_GUIDE.md) · **English**

This document complements [AGENTS.md](../AGENTS.md) with non-obvious invariants, Win32 quirks, and performance engineering details so future AI agents and human contributors don't accidentally reintroduce solved bugs.

## Workspace module map

- The [transport scheduler](../crates/aigo-transport/src/worker/scheduler.rs) owns the session and sequence numbers. See `connection.rs` for identity checks, `control.rs` for handshakes and replies, and `stream.rs` for per-packet pause checks. Only complete writes count and release their JPEG buffer for reuse.
- [MF decoding](../crates/aigo-media/src/mf_video/decode.rs) owns format negotiation, samples and locks. COM wrappers, timing and scaling live in `com.rs`, `pts.rs` and `scaler.rs`. Keep the buffer locked during conversion and use signed pitch for bottom-up frames.
- [Static module validation](../crates/aigo-render/src/mirx_host/validation.rs) runs during package import and runtime loading. Import never executes guest code. See `reload.rs` for candidate mounting and replacement, `runtime.rs` for VM state and rendering, `bindings.rs` for read-only interfaces and `demo.rs` for the example generator. See the [theme SDK](THEME_SDK.md).

---

## 1. Shutdown & Sleep Logo-Loop Prevention

### Root Cause (Fixed in v1.1.0)
When Windows shut down or slept, the Bingpo R360 stayed powered on via motherboard standby USB (+5VSB) and reverted to its looping factory logo animation because:
1. `PlatformSessionHost` previously created a **message-only window (`HWND_MESSAGE`)**. Windows **does not broadcast** `WM_QUERYENDSESSION`, `WM_ENDSESSION`, or `WM_POWERBROADCAST` to `HWND_MESSAGE` windows.
2. `Coordinator::stop()` stored `self.device = None`, so exiting the app dropped the HID worker without sending `realtimeDisplay(false)` or `power(suspend)`.
3. A late JPEG pushed from the render thread could race after `power(suspend)` and trigger `auto_enable_realtime` again.
4. `displayInSleep` and `timeout` were never synced during initial handshake/reconnect.

### Current Design
- **Hidden Top-Level Window**: `PlatformSessionHost` passes `hWndParent = null_mut()` (invisible top-level window without `WS_VISIBLE`) so Windows reliably delivers `WM_QUERYENDSESSION`, `WM_ENDSESSION`, and `WM_POWERBROADCAST` (`PBT_APMSUSPEND`, `PBT_APMRESUMESUSPEND`, `PBT_APMRESUMEAUTOMATIC`).
- **Dual Registration**: Both `main_window_subclass_proc` and `session_wnd_proc` handle shutdown/sleep and route through a single `SUSPENDED_GUARD: AtomicBool` so the synchronous suspend sequence runs **once** per shutdown/sleep cycle.
- **Handshake Sync**: `ClientConfig` includes `initial_display_in_sleep` and `initial_timeout_secs`, applied right after `conn` / `power(resume)` / `heartbeat` on every connect and reconnect.
- **Streaming Gate**: `DeviceClient::set_power(false)` and `suspend_for_shutdown(display_in_sleep)` immediately set `streaming_paused = true` and drain `frame_slot`. `push_jpeg()` becomes a no-op until `set_power(true)` clears the flag.
- **Fast Synchronous Sequence**: `suspend_for_shutdown` uses a `300 ms` per-command timeout (`realtimeDisplay(false)` → `displayInSleep(keep_on)` → `power(suspend)` if `!keep_on`), completing in ~15 ms on live hardware while never blocking Windows shutdown.

---

## 2. Minimized On-Demand Telemetry (`TelemetryMask`)

To keep background CPU usage near zero while minimized to the system tray:
1. `ThemeManifest::required_telemetry_mask()` inspects `self.osd_enabled` and every **visible** widget, returning a `TelemetryMask` bitmask covering only required collectors (`CLOCK`, `CPU_USAGE`, `CPU_FREQ`, `GPU_NVML`, `EXT_SENSORS`, `MEMORY`, `NETWORK`, `DISK`, `UPTIME`, `PROCESS_DIAG`, `HISTORY`).
2. `AigoTelemetryV1` declares the required fields. Older modules keep `TelemetryMask::ALL`.
3. `TelemetryWorker` uses:
   - `TelemetryMask::ALL` while the main window is visible.
   - `theme_mask` while minimized/hidden to the tray.
   - When `mask.is_empty()` (e.g., pure image/video with OSD disabled while minimized), the telemetry thread sleeps on a `Condvar` and performs **zero syscalls**.
4. `Coordinator` also skips copying `frame.rgb` into `st.preview_rgb` and avoids cloning `history` while minimized. On restore, `set_window_visible(true)` signals the `Condvar` and breaks out of any render sleep immediately.
5. Process CPU% (`TelemetrySnapshot::process_cpu_pct`) uses Win32 `GetProcessTimes` normalized by `dwNumberOfProcessors` to match Windows Task Manager's scale.

---

## 3. Native Zero-Dependency Media Foundation Video (`crates/aigo-media/src/mf_video.rs`)

Instead of bundling FFmpeg (~100 MB) or keeping full decoded video frames in RAM:
- **Process-wide `OnceLock` `MfRuntime`** loads `ole32.dll`, `mfplat.dll`, `mfreadwrite.dll` once per process; per-thread `CoInitializeEx(COINIT_MULTITHREADED)` handles thread affinity safely.
- **File playback** deselects audio and disables `MF_LOW_LATENCY` to preserve H.264 B-frame reordering. Sample durations and a continuous loop clock determine frame selection.
- **Critical H.264 Stride Invariant**: H.264 macroblock decoders emit `MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED (0x0010)` on Frame 0 (e.g., changing a `1080×1080` video with `stride = 4320` into `1088×1088` with `stride = 4352`). Failure to refresh format on `0x0010 | 0x0020` and Frame 0 produces severe diagonal skew! Always keep visible aperture clamped to the initial logical frame dimensions (`init_vis_w`, `init_vis_h`).
- **Preferred Lock**: Always try `IMF2DBuffer::Lock2D` first to obtain the exact signed `pitch` and top-row `scanline0` pointer (supports both top-down and negative bottom-up DIBs).
- **PTS synchronization** uses monotonic time and sample durations. Read at most eight samples per call. Each loop starts at the previous final frame’s end, so seek time does not accumulate.
- **Fast Fixed-Point Scaler**: For `rot_ccw == 0`, an X-coordinate LUT + row-hoisted 8-bit integer bilinear filter (`>> 16`) matches the float reference within ≤ 1 LSB while running in ~1 ms per frame.
- **Live Crop**: `set_crop()` updates `CropSetting` (`Cover | Contain | Stretch`, `zoom 0.5..=4.0`, `offset_x/y`, `rotation`) immediately without restarting the decoder.

---

## 4. High-Precision Frame Pacing & USB Throughput

- **Single Clock Master**: Only `coordinator.rs` sleeps between frames using phase-locked deadlines (`next_tick += period`).
- **1 ms Windows Timer**: `HighResTimer` dynamically calls `winmm.dll!timeBeginPeriod(1)` / `timeEndPeriod(1)` only while `target_fps >= 8` (drops sleep jitter from ~15.6 ms to ~1 ms).
- **Adaptive JPEG Quality**: During high-FPS video/capture streaming (`>= 24 FPS`), `RenderEngine` caps JPEG quality at `75` so payloads stay compact (~11–25 KB) and USB HID transmission (~3–5 ms) never stalls.
- **Heartbeat Drain**: During `realtime_enabled`, `aigo-transport` drains optional heartbeat ACKs with a `10 ms` timeout (instead of `120 ms`) to avoid a once-per-second hitch.

---

## 5. `mirui 0.65` UI, 4K HiDPI & Memory Budget

- **Direct RGBA8888 Rendering**: `DesktopPainter` renders straight into physical pixels (`phys_w × phys_h`, e.g., `2240×1440` at 200% DPI) with logical `HitZone` coordinates. No duplicate RGB buffer exists.
- **Tray Memory Release**: When `!is_window_visible()`, `release_backing_for_tray()` frees the entire 4K UI framebuffer (`rgba.clear(); rgba.shrink_to_fit()`) and swaps the `mirui` `Image` widget to a `1×1` placeholder texture.
- **Partial-Blit Preview Fast Path**: When only `preview_revision` changes (and not `revision`, drag, or route), `repaint_if_needed()` blits only the `320×320` preview rect (using an exact 2× integer fast path at 200% DPI), skipping all SDF cards and TrueType text redraws.
- **Font Memory Optimization**: `crates/aigo-render/src/text_render.rs` prioritizes `segoeui.ttf` Regular, rounds pen positions to pixel boundaries, and synthesizes bold on `msyh.ttc` (`cov.powf(0.72)`) to avoid loading the duplicate 16.1 MB `msyhbd.ttc`.
- **Win32 Icon & PerMonitorV2 Manifest**: `apps/aigo-rs/build.rs` emits pure-Rust COFF `.rsrc` with `RT_ICON (3)`, `RT_GROUP_ICON (14)`, and `RT_MANIFEST (24)` in strictly ascending resource-type order. At runtime, `attach_main_window_on_ui_thread` injects resource ID 1 via `WM_SETICON` + `SetClassLongPtrW`.

---

## 6. `.mirx` Dynamic Theme Sandbox (`mirvm 0.65`)

- `MirxThemeManager` (`crates/aigo-render/src/mirx_host.rs`) provides a complete, lazy-initialized headless `mirui` + `mirvm 0.65` execution runtime (0 extra RAM when Track A JSON is active):
  - **Verification & Sandbox**: Scans `themes/mirx` and `%APPDATA%\aigo-rs\themes`, validates containers with `inspect_mirx` + `Module::probe_mirx` + `Module::from_mirx`, enforces `MIRX_FUEL_BUDGET = 100_000`, and isolates VM traps/corrupt files by preserving `last_error` and falling back cleanly to Track A JSON.
  - **Reactive `Telemetry` Model**: Automatically binds any module exporting a model named `Telemetry` or `AigoTelemetry` and updates recognized `i32` fields (`cpu_usage`, `cpu_temp`, `cpu_freq`, `gpu_temp`, `gpu_usage`, `gpu_power`, `gpu_freq`, `mem_usage`, `disk_usage`, `uptime_secs`, `clock_hour`, `clock_min`, `clock_sec`, `frame_tick`) each frame via `VmRuntime::set_model_field`.
  - **Read-Only `"aigo"` `NativeApi` (`version = 1`)**: Exposes strictly read-only telemetry getters matching the fields above. Never expose fan/pump/HID write APIs to `.mirx` scripts.
  - **Smooth TrueType Overlay (No Bitmap Fonts)**: During `render_frame`, `mirui` computes exact flex layout (`ComputedRect`) and rasterizes cards/borders/shapes while `Text` entities are suppressed via `NodeOpacity(0)` (preserving `Style::text_color`); `ab_glyph` (`draw_text_aa_styled`) then renders crisp anti-aliased TrueType text at each entity's computed rect (adopting parent horizontal bounds for centering, and parent vertical bounds only for tight single-line cards).
  - **Atomic Hot-Reload & Sample Theme**: `poll_hot_reload()` checks modification time and length, then replaces the VM only after a successful candidate mount and first tick. `themes/mirx/aigo_vm_telemetry.mirx` (generated by `build_demo_telemetry_mirx`) ships as a working reactive sample (`--export-preview out.jpg --theme themes/mirx/aigo_vm_telemetry.mirx`).
  - **Alignment Wire Codes**: In `mirui-schema 0.65`, `AlignItems` / `JustifyContent` discriminants are `FlexStart = 0`, `FlexEnd = 1`, **`Center = 2`**, `Stretch = 3`.

---

## 7. Windows GNU Toolchain Quirks

- `x86_64-pc-windows-gnu` requires `dlltool.exe` for import libraries from `windows_x86_64_gnu`. `tools/dlltool_shim.rs` provides a zero-download shim compiled automatically by `.\build.ps1`.
- If `MartinStorsjo.LLVM-MinGW.UCRT` is installed via WinGet and appears in `PATH`, its `x86_64-w64-mingw32-gcc.exe` (`clang` + `lld`) fails looking for `-lgcc` / `-lgcc_eh`. `.\build.ps1` automatically filters `*LLVM-MinGW*` from the process `PATH` so Rust uses its self-contained GNU linker cleanly.


## v1.2.2 with mirui / mirvm 0.65

See the [validation record](VALIDATION_0.65.md) and [theme SDK](THEME_SDK.md). UI page drawing, components, input and painting live in `aigo-ui/src/app/`. Commands, scheduling, persistence and media indexing are separate modules under `apps/aigo-rs/src/coordinator/`. The scheduler reuses unchanged JPEGs for static content and clock or telemetry intervals. Dynamic media retains playback pacing. The transport keeps its existing refresh cadence pending device retention tests.

WinHTTP runs independently of rendering and power transitions. Disabling automatic checks invalidates stale results. The session window unregisters global shortcuts. Optional ADLX and IGCL readers are created and released on the telemetry thread and expose queries only.

### Runtime performance and ownership

- Pass owned RGB and JPEG buffers to `render_reusing`. Painting uses Arc snapshots outside the UI lock. Only reuse the previous preview when unique. Device writes return at most one completed JPEG buffer up to 512 KiB after the final packet.
- Cache TrueType glyph coverage per thread, keyed by font, glyph, size, horizontal subpixel position and synthetic bold. Limit coverage to 2 MiB and 2048 entries plus index overhead. Release the UI cache on tray hide.
- `pacing.rs` waits for commands up to the absolute frame deadline. High-rate playback requests 1 ms timer resolution. An empty telemetry mask sleeps on a condition variable. Automatic VM file checks run at most every 250 ms. Manual reload remains immediate.
- `catalog.rs` serializes directory scans, explicit theme saves and removals. The loader holds one replaceable request for images, GIFs or video and rejects stale revisions. The background worker prepares the first Media Foundation frame and transfers playback ownership to the render thread.
