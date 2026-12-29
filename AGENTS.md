# AGENTS.md — AIGO-RS AI 开发代理指南

**简体中文** · [English](#english-guide)

> 修改本仓库代码前请先阅读此文件。更深入的子系统实现细节与踩坑记录见 [docs/AI_DEV_GUIDE.md](docs/AI_DEV_GUIDE.md)（[English](docs/AI_DEV_GUIDE.en.md)）。

## 项目概览

**AIGO-RS** 是面向 **AIGO（爱国者）/ Byyeetek** USB 一体式水冷屏的轻量原生 Rust（`mirui 0.65` + `mirvm 0.65`）控制中心，已在 **爱国者冰魄 R360**（`VID 0x1D6B / PID 0x011D`，`320×320`，嵌入式 Linux `V1.2.7`）实机验证，以约 `11.7 MiB` 原生程序替代 500+ MB 的 Electron 版 `AIGO.exe`。

```text
+-----------------------------------------------------------------------+
|                         aigo-rs (4 核心线程及后台任务)                           |
+-----------------+------------------+-----------------+----------------+
| UI 主线程        | Telemetry 线程   | Render 线程     | Device IO 线程 |
| mirui 0.65      | aigo-telemetry   | aigo-render +   | aigo-transport |
| SoftbufferHost  | NVML / Win32 /   | aigo-media (MF) | Overlapped HID |
| 直出 4K RGBA    | SHM（严格只读）   | 1ms 相位锁定    | 丢旧帧槽       |
+--------+--------+--------+---------+--------+--------+-------+--------+
         | UiCommand       ^ TelemetryMask    | JPEG TLV       | HID 1024B
         +-----------------+------------------+----------------+
                                     |
                    爱国者冰魄 R360 (0x1D6B:0x011D)
```

## 不可妥协的安全与风格红线

1. **硬拦截刷机模式**：**绝不**打开、探测或向固件刷写 Bootloader **`VID 0x33C3 / PID 0x6677`** 发送任何包，必须在 `aigo-proto` 与 `aigo-transport` 双层保持拦截。
2. **传感器严格只读**：所有 CPU/GPU/水泵/风扇/温度接口必须保持**只读**，严禁写入 Super-IO、MSR、风扇控制器或发送 `fanLCDSet`。
3. **禁止危险自动指令**：绝不自动执行 `reboot`、`recovery`、`snSet`、`mediaDelete`；`aigo-cli raw` 仅允许白名单安全指令。
4. **视觉风格红线**：**禁止像素风 UI 与位图字体。** 统一使用平滑抗锯齿 TrueType（`ab_glyph` + Segoe UI / `msyh.ttc`）与现代黑曜石（`#0A0D14`）+ 冰青（`#00D2FF`）圆角矢量风格。
5. **隐私保护**：绝不提交用户本地路径、个人密钥、构建产物（`target/`）或压缩包（`*.zip`）。
6. **零警告原则**：每次改动都必须保证 `powershell -ExecutionPolicy Bypass -File .\build.ps1 test --workspace` 全绿且 **0 编译器警告**。

## 工作区 Crate 地图

| 路径 | 职责 | 关键文件 |
| --- | --- | --- |
| `crates/aigo-proto` | 线协议（`MessageFrame`、`0x5B` 转义、校验和、类 HTTP/1 控制帧、`DataFrameTLV`、设备 PID 表、安全白名单） | `src/lib.rs`, `src/frame.rs`, `src/control.rs`, `src/tlv.rs`, `src/devices.rs` |
| `crates/aigo-transport` | Overlapped Win32 HID I/O、`LatestFrameSlot` 丢旧帧、双优先级控制抢占、握手同步（`displayInSleep`/`timeout`）、`suspend_for_shutdown`、自动重连、`MockBackend` | `src/worker.rs`, `src/win_hid.rs`, `src/frame_slot.rs`, `src/mock.rs` |
| `crates/aigo-telemetry` | 只读硬件遥测：`nvml.dll` 动态加载、Win32 CPU/进程 CPU%/内存/磁盘/网络/运行时间、4 源共享内存桥接（HWiNFO64/AIDA64/MSI Afterburner/LHM）、`TelemetryMask` 按需采集 | `src/model.rs`, `src/win_sysinfo.rs`, `src/nvml.rs`, `src/shared_mem.rs`, `src/worker.rs` |
| `crates/aigo-media` | 零依赖 Windows Media Foundation 无缝循环 MP4/MOV/MKV/AVI/WMV 解码（PTS 同步、定点缩放）、图片/GIF 裁剪缩放（`CropSetting`）、GDI 抓屏、媒体库 | `src/mf_video.rs`, `src/crop.rs`, `src/library.rs`, `src/capture.rs` |
| `crates/aigo-render` | `mirui 0.65` 无头画布、轨道 A JSON OSD 主题与编辑器（`OsdEditorState`）、轨道 B 沙箱化 `mirvm 0.65` `.mirx` 执行引擎/热重载/只读 `"aigo"` `NativeApi`、TrueType AA 文本渲染、`required_telemetry_mask()` | `src/pipeline.rs`, `src/theme.rs`, `src/editor.rs`, `src/text_render.rs`, `src/mirx_host.rs` |
| `crates/aigo-ui` | 5 标签桌面 UI（`冷头总览`/`画面裁剪`/`自由排版`/`硬件监控`/`系统与诊断`）、直出 4K HiDPI、局部直刷预览、托盘缓冲释放、`AppConfig`、三语 i18n | `src/app.rs`, `src/state.rs`, `src/config.rs`, `src/i18n.rs` |
| `apps/aigo-cli` | 独立 CLI（设备列表、探活、亮度/旋转/超时/电源、推流基准测试、白名单 raw 指令） | `src/main.rs` |
| `apps/aigo-rs` | 桌面主程序：四条核心线程及后台任务 `Coordinator`、1 ms 相位锁定循环、Win32 图标/托盘/自启/文件框/锁屏与关机（`WM_ENDSESSION` + `PBT_APMSUSPEND`）、COFF `.rsrc` 构建脚本 | `src/main.rs`, `src/coordinator.rs`, `src/win_platform.rs`, `build.rs` |

## Windows 构建、测试与运行

在 GNU Windows（`x86_64-pc-windows-gnu`）上请优先使用 `.\build.ps1`（自动编译零下载 `tools/bin/dlltool.exe` 垫片，并过滤冲突的 `LLVM-MinGW` `PATH` 项）：

```powershell
# 重链 Release 前先退出正在运行的 GUI 实例（避免 os error 5 文件占用）
Stop-Process -Name aigo-rs -Force -ErrorAction SilentlyContinue

# 全量单元测试（Mock HID、协议黄金向量、MF COM、.mirx 执行与热重载、2x HiDPI UI）
powershell -ExecutionPolicy Bypass -File .\build.ps1 test --workspace

# 构建优化 Release 二进制（~11.7 MiB，strip=true，lto=fat）
powershell -ExecutionPolicy Bypass -File .\build.ps1 build --release -p aigo-rs -p aigo-cli

# 无设备预览导出（支持预设与 .mirx 动态主题）
.\target\release\aigo-rs.exe --export-preview preview.jpg --theme cyber
.\target\release\aigo-rs.exe --export-preview mirx_preview.jpg --theme themes\mirx\aigo_vm_telemetry.mirx
.\target\release\aigo-cli.exe list
```

## 协议速查（`0x1D6B:0x011D`）

- **HID 报告**：Windows 每次写入 **1025 字节**（`0x00` Report ID + 1024 B 负载）。
- **控制帧（`MessageFrame`）**：`0x5A | total_len(u16BE = 未转义长度 + 5) | escaped(payload) | checksum | 0x5A`。转义：`0x5A -> 5B 01`，`0x5B -> 5B 02`。
- **严格校验 JSON 键名**：
  - `POST brightness 1`：`{"value": 0..100}`（**不能**写 `"brightness"`）
  - `POST timeout 1`：`{"value": <秒>}`（缺键会把固件置为 `2147483647`）
  - `POST mode 1`：`{"value": <u8>}`（缺键会把固件置为 `2147483647`）
  - `POST rotate 1`：`{"degree": 0|90|180|270}`
  - `POST displayInSleep 1`：`{"enable": true|false}`
  - `POST realtimeDisplay 1`：`{"enable": true|false}`
  - `POST power 1`：`{"event": "resume" | "suspend"}`
- **关机/睡眠息屏序列（`DeviceClient::suspend_for_shutdown`）**：
  1. 置位 `streaming_paused = true` 并清空 `frame_slot`，防止迟到帧重新唤醒实时显示。
  2. 同步发送 `realtimeDisplay(false)` → `displayInSleep(keep_on)` →（`!keep_on` 时）`power(suspend)`。
  3. 由 `WM_ENDSESSION`、`PBT_APMSUSPEND` 及 `Coordinator::stop()` 同步调用。
- **实时视频帧（`DataFrameTLV`）**：Tag `0x5C`、`length(u16BE = 21 + chunk_len)`、`seq_sec(0..59)`、`total_blocks`、`block_index`、`media_type(0x01)`、15×`0x00`、≤1000 B JPEG 分片，零填充至 1024 B。

## 常见扩展配方

- **新增只读遥测指标**：在 `crates/aigo-telemetry/src/model.rs` 更新 `TelemetrySnapshot`、`METRIC_CATALOG`、`metric_by_key`、`metric_ratio_by_key` 与 `TelemetryMask::for_metric_key` → 在 `src/worker.rs` 的 `sample_masked` 按掩码填充 → 在 `src/lib.rs` 补单元测试。
- **新增 OSD 组件类型**：扩展 `crates/aigo-render/src/theme.rs` 的 `WidgetKind` 与 `required_telemetry_mask()` → 在 `mirui_headless.rs` 绘制 → 在 `editor.rs` 与 `crates/aigo-ui/src/app.rs`（`draw_editor_style`）接入编辑逻辑。
- **新增 UI 设置/命令**：在 `AppConfig` 增加 `#[serde(default = "...")]` 字段保持旧配置兼容 → 扩展 `UiCommand` → 在 `coordinator.rs`（`handle_command`）处理并在 `app.rs` 绑定控件。
- **新增兼容 PID**：在 `crates/aigo-proto/src/devices.rs` 添加已验证项（严禁添加 `0x33C3:0x6677`）并同步更新 `README.md` / `README.en.md`。

## 提交前清单

1. `powershell -ExecutionPolicy Bypass -File .\build.ps1 test --workspace` 全绿且 **0 警告**。
2. `powershell -ExecutionPolicy Bypass -File .\build.ps1 build --release -p aigo-rs -p aigo-cli` 成功。
3. 无临时测试（`_tmp_*`）、草稿图片或硬编码本地路径残留（`git status --short`）。
4. 若修改了 UI 或 `.mirx` 渲染布局，视觉检查 2× HiDPI（`2240×1440`）快照或 `320×320` 预览图，确保无裁切、重叠或缺字框（`□`）。

---

<a id="english-guide"></a>

# AGENTS.md — AI Coding Agent Guide for AIGO-RS (English)

[简体中文](#agentsmd--aigo-rs-ai-开发代理指南) · **English**

> Read this before modifying code in this repository. For deep subsystem invariants, see [docs/AI_DEV_GUIDE.en.md](docs/AI_DEV_GUIDE.en.md).

## Non-Negotiable Safety & Style Rules

1. **Bootloader hard block**: NEVER open, probe, or send packets to **`VID 0x33C3 / PID 0x6677`**. Keep enforcement in both `aigo-proto` and `aigo-transport`.
2. **Read-only sensors**: ALL CPU/GPU/pump/fan/temperature APIs (and the `"aigo"` `NativeApi` for `.mirx`) must remain **strictly read-only**. Never write to Super-IO, MSR, fan controllers, or send `fanLCDSet`.
3. **No destructive auto-commands**: Never auto-execute `reboot`, `recovery`, `snSet`, or `mediaDelete`. Keep `aigo-cli raw` restricted to the safe allowlist.
4. **Visual style**: **Never use pixel-art UI or bitmap fonts.** Use smooth anti-aliased TrueType (`ab_glyph` + Segoe UI / `msyh.ttc`) and modern obsidian (`#0A0D14`) + icy-cyan (`#00D2FF`) rounded vector styling.
5. **Privacy**: Never commit user-specific local paths, tokens, `target/`, or `*.zip` archives.
6. **Zero warnings**: Keep `powershell -ExecutionPolicy Bypass -File .\build.ps1 test --workspace` green with 0 compiler warnings.

## Workspace Crate Map

- `crates/aigo-proto`: Wire protocol (`MessageFrame`, `0x5B` escape, checksum, HTTP/1-like control builders, `DataFrameTLV`, device PID table, safety allowlist).
- `crates/aigo-transport`: Overlapped Win32 HID I/O, drop-oldest `LatestFrameSlot`, control preemption, handshake sync (`displayInSleep`/`timeout`), `suspend_for_shutdown`, auto-reconnect, `MockBackend`.
- `crates/aigo-telemetry`: Read-only `nvml.dll`, Win32 CPU/process-CPU/mem/disk/net/uptime, 4-source SHM bridge (HWiNFO64/AIDA64/MSI Afterburner/LHM), `TelemetryMask` on-demand polling.
- `crates/aigo-media`: Zero-dependency Windows Media Foundation looping MP4/MOV/MKV/AVI/WMV player (PTS-synced, fixed-point scaler), image/GIF `CropSetting`, GDI screen capture, media library.
- `crates/aigo-render`: `mirui 0.65` headless surface, Track A JSON OSD themes + editor, Track B sandboxed `mirvm 0.65` `.mirx` execution engine + hot reload + read-only `"aigo"` `NativeApi` + TrueType AA text overlay, `required_telemetry_mask()`.
- `crates/aigo-ui`: 5-tab native desktop UI, direct RGBA8888 4K HiDPI rendering, partial-blit preview, tray backing release, `AppConfig`, `ZhCn`/`ZhTw`/`En` i18n.
- `apps/aigo-cli`: Standalone CLI (`list`, `probe`, `brightness`, `rotate`, `timeout`, `power`, `bench`, safe `raw`).
- `apps/aigo-rs`: `Coordinator` with four core threads and background jobs, 1 ms phase-locked render loop, Win32 icon/tray/autostart/dialogs/lock-screen/shutdown (`WM_ENDSESSION` + `PBT_APMSUSPEND`), COFF `.rsrc` build script.

## Build & Verify (Windows GNU)

Always use `powershell -ExecutionPolicy Bypass -File .\build.ps1 ...` (compiles `tools/bin/dlltool.exe` shim if missing and strips conflicting `LLVM-MinGW` entries from `PATH`):

```powershell
Stop-Process -Name aigo-rs -Force -ErrorAction SilentlyContinue
powershell -ExecutionPolicy Bypass -File .\build.ps1 test --workspace
powershell -ExecutionPolicy Bypass -File .\build.ps1 build --release -p aigo-rs -p aigo-cli
```

## Protocol Cheat Sheet (`0x1D6B:0x011D`)

- Windows HID write: **1025 bytes** (`0x00` Report ID + 1024 B payload).
- Control frame (`MessageFrame`): `0x5A | total_len(u16BE = unescaped + 5) | escaped(payload) | checksum | 0x5A` (`0x5A -> 5B 01`, `0x5B -> 5B 02`).
- Strict JSON keys: `brightness`→`{"value":0..100}`, `timeout`→`{"value":<secs>}`, `mode`→`{"value":<u8>}`, `rotate`→`{"degree":0|90|180|270}`, `displayInSleep`→`{"enable":bool}`, `realtimeDisplay`→`{"enable":bool}`, `power`→`{"event":"resume"|"suspend"}`.
- Shutdown suspend sequence: pause streaming & drain `frame_slot` → `realtimeDisplay(false)` → `displayInSleep(keep_on)` → (if `!keep_on`) `power(suspend)`.
- Realtime video (`DataFrameTLV`): `0x5C`, `length(u16BE = 21 + chunk_len)`, `seq_sec(0..59)`, `total_blocks`, `block_index`, `media_type(0x01)`, 15×`0x00`, ≤1000 B JPEG chunk, zero-padded to 1024 B.

## Pre-Commit Checklist

1. `test --workspace` green with **0 warnings**.
2. `build --release -p aigo-rs -p aigo-cli` succeeds.
3. No `_tmp_*` tests, scratch images, or hardcoded local paths (`git status --short`).
4. Visually inspect updated 2× HiDPI UI snapshots or 320×320 preview JPEGs for clipping/overlap/missing glyphs.
