# Changelog

[简体中文](CHANGELOG.md) · **English**

All notable changes to **AIGO-RS** are documented in this file.

## [1.2.3] - 2026-12-29

- Fixed preview patches covering the entire window. Full and partial repaints share pixel bounds after scaling and tray restore. Dynamic previews omit JSON selection outlines.
- Added live temperature alert controls and persistent thresholds. Missing or stale samples, time reversal and suspension reset the counters. Alerts are visual only.
- Applied numeric warning colors to metric text and gauge readings. Only unlocked numeric widgets accept thresholds. Invalid edits stay open for correction.
- Added an opt-in hidden Windows window and mock HID rendering run. Retained mirui / mirvm 0.65.0.
- Checked portable theme paths, file integrity and previews before installation. Optional modules require explicit selection. Studio now saves edits to the installed layout.
- Added offline JSON diagnostics via `--mirx-report`. Paused modules fall back to the JSON theme’s telemetry requirements and reuse its render buffer.

## [1.2.2] - 2026-12-29

This release includes the v1.2.0 and v1.2.1 candidate changes below. Rebuild third-party dynamic themes for the mirui / mirvm 0.65.0 ABI. Automatic update checks are enabled by default and can be disabled under System → Preferences.

- Moved playlist file checks to the background decoder. Rule changes reset the timer and brightness-only changes preserve playback. The scheduler retains one original view and its editor state for restoration.
- Checked shortcut ownership, discarded queued shortcuts after lock or suspend, and added tray recovery when Explorer restarts. The main window remains accessible if icon registration fails.
- Rendered a reactive frame before accepting a new dynamic theme. Missing compose exports, oversized images and long text leave the working runtime intact.
- Added isolated coordinator startup, restart and scene recovery tests. Live telemetry tests require explicit opt-in. See the [validation report](docs/VALIDATION_0.65.md).

## [1.2.1] Local release candidate · 2026-12-29

- Preserved canvas proportions and added up to 8× wheel zoom in Studio. Clipped selections, guides and partial updates. Localized save status and shortened overflowing labels.
- Kept the working module when its file disappears or a candidate has no reachable exit or trips a memory budget. Preserved damaged update caches before rebuilding and discarded late responses after disabling checks or quitting.
- Fixed temporary file collisions, save retry status and stale temperature samples after changing alert thresholds. Preview exports use atomic replacement.
- Reused RGB storage during capture and fixed GDI bitmap selection and cleanup. Default tests use synthetic frames. Added repeatable GIF, FFmpeg, MF and mock HID checks.
- Automatic checks for desktop updates remain enabled by default. Disable them under System → Preferences. This local build has no new public release. See the [validation report](docs/VALIDATION_0.65.md) for hardware limitations.

## [1.2.0] Local release candidate · 2026-12-29

- Fixed repeated H.264 frames near keyframes and loop drift using sample durations on a continuous timeline.
- Moved manual and scheduled media preparation off the render thread. GIF playback handles transparent subframes and disposal. Fallback decoding supports cancellation.
- Coalesced pending settings and active theme writes to keep slow storage off the frame path. Named saves retain their own queue.
- Added a localized Sources tab with per-metric selection and HWiNFO IDs for duplicate labels. Hardware timing and vendor coverage are documented in the validation report.

- Updated mirui and mirvm to 0.65.0 and rebuilt the bundled theme. Modules using the old ABI need recompilation.
- Added opt-out automatic GitHub release checks and a manual check. No automatic installation or firmware changes.
- Added connection generations, settings restoration, configuration backups, staged theme loading and background media indexing.
- Added grouped editing, cards, restricted SVG, visual alerts, theme packages, optional hotkeys and local schedules.
- Added per-metric sensor preferences, experimental read-only ADLX and IGCL queries, deterministic preview export and stage timings. See [validation notes](docs/VALIDATION_0.65.md).
- Prioritized runtime performance with runtime-dispatched JPEG SIMD, reusable frame buffers, cached TrueType coverage and interruptible frame waits.
- Added multilingual metric search, optional graph smoothing, library pages, favorites, category filters, recent items, display names, relinking and managed copies.

## [1.1.1] - 2026-12-27

### Security fixes
- Windows checks device instance IDs before opening HID handles and skips bootloader, unknown and unidentified interfaces. Cancelled I/O completes before its buffers are released.
- Control requests check ACK numbers, status and body length. Expired jobs are discarded. Streaming waits for confirmation that realtime mode is enabled.
- The CLI and transport validate request methods, commands and JSON fields. The raw command no longer accepts `config` because its safe parameter schema is unknown.
- Bounded reads for all four external sensor mappings. Imported theme IDs cannot contain paths or reserved Windows device names.

### Power and reconnects
- Preserve manual display-off and lock state across system wake, deduplicate resume notifications and restore timeout and sleep-display preferences after reconnecting.

### Added
- **Completed `.mirx` dynamic theme execution sandbox (`mirvm 0.64`)**:
  - Lazy headless `mirui` + `mirvm 0.64` runtime in `MirxThemeManager` (`100,000` fuel budget, freed when switching back to Track A JSON).
  - Strictly read-only `"aigo"` `NativeApi` (`version = 1`) exposing 13 live hardware telemetry getters (zero fan/pump/HID write APIs).
  - Automatic reactive binding for `Telemetry` / `AigoTelemetry` models updated every frame via `VmRuntime::set_model_field`.
  - Smooth anti-aliased `ab_glyph` TrueType text overlay over `mirui` flex layouts (`NodeOpacity(0)` suppresses the embedded bitmap font without ghosting).
  - Atomic mtime-based in-place hot-reload (`app.reload_module`) with fault-contained fallback on corrupt packages or VM traps.
  - Built-in runnable sample `themes/mirx/aigo_vm_telemetry.mirx` (~2.3 KB), UI load/hot-reload/unload controls, and CLI `--theme *.mirx` support.
- **Bilingual Chinese-first documentation**: Updated `README.md` / `README.en.md`, `AGENTS.md`, `docs/AI_DEV_GUIDE.md` / `docs/AI_DEV_GUIDE.en.md`, `protocol.zh-CN.md` / `protocol.en.md`, `CHANGELOG.md` / `CHANGELOG.en.md`, and `themes/mirx_telemetry/README.md`.

## [1.1.0] - 2026-12-26

### Added
- **Zero-dependency native looping video & selectable FPS (`10 / 15 / 20 / 24 / 30`)**: Windows Media Foundation playback for MP4/MOV/MKV/AVI/WMV with 1.0× real-time PTS sync, fixed-point bilinear scaling, drag-to-pan, wheel zoom, and 1 ms phase-locked pacing.
- **Redesigned 4K HiDPI 5-tab obsidian UI**: Direct physical-pixel `RGBA8888`, partial-blit preview fast path, tray backing buffer release, and 3-tab Theme Studio (27 metrics, 7 TrueType fonts, save-as / import / export, visible folder).
- **Minimized on-demand polling (`TelemetryMask`) & CPU diagnostics**: Polls only sensors needed by visible theme widgets while minimized (0 polls when OSD disabled); added Win32 `GetProcessTimes` process CPU% and dual-card resource diagnostics.
- **4-source read-only sensor bridge**: HWiNFO64, AIDA64, MSI Afterburner, and LibreHardwareMonitor.
- **AI dev docs & hardened `build.ps1`**: Added `AGENTS.md` and `docs/AI_DEV_GUIDE.md`; `build.ps1` auto-filters conflicting `LLVM-MinGW` entries from `PATH`.

### Fixed
- **Shutdown / sleep / exit factory logo loop**: Replaced `HWND_MESSAGE` with a hidden top-level window to receive `WM_QUERYENDSESSION` / `WM_ENDSESSION` / `PBT_APMSUSPEND`, synced `displayInSleep` & `timeout` on handshake, gated late frames with `streaming_paused`, and ran synchronous `realtimeDisplay(false)` → `displayInSleep` → `power(suspend)`.
- **H.264 macroblock stride skew**: Refreshed format on Frame 0 and `0x0010 | 0x0020` flags and locked visible aperture.
- **1 Hz streaming hitch**: Reduced realtime heartbeat ACK drain from `120 ms` to `10 ms`.

## [1.0.0] - 2026-12-25

### Added
- Initial pure-Rust workspace (`aigo-proto`, `aigo-transport`, `aigo-telemetry`, `aigo-media`, `aigo-render`, `aigo-ui`, `aigo-cli`, `aigo-rs`) with bootloader hard block (`0x33C3:0x6677`), read-only telemetry, COFF `.rsrc` icon, tray/autostart/lock-screen integration, and CI workflow.
- Verified on AIGO Bingpo R360: `~5.1 MB` binary, `23.62 FPS` / 0 drops, `~1.5 ms` render + JPEG, `~4.5 ms` HID tx.
