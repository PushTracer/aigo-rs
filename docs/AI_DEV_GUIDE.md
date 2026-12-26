# AIGO-RS 深度技术与 AI 开发指南

**简体中文** · [English](AI_DEV_GUIDE.en.md)

本文档配合根目录 [AGENTS.md](../AGENTS.md) 使用，记录已解决的关键边界条件、Win32 特性以及性能不变量，避免后续 AI 代理或贡献者重复踩坑。

---

## 1. 关机 / 睡眠 Logo 循环修复机制

### 根因分析（已在 v1.1.0 修复）
Windows 关机或睡眠后，主板 USB 待机供电（+5VSB）仍给冰魄 R360 供电，冷头屏持续循环出厂 Logo 动画，原因有四点：
1. `PlatformSessionHost` 原先创建的是**仅消息窗口（`HWND_MESSAGE`）**，Windows **不会**向 `HWND_MESSAGE` 广播 `WM_QUERYENDSESSION`、`WM_ENDSESSION` 或 `WM_POWERBROADCAST`。
2. `Coordinator::stop()` 中 `self.device` 曾始终为 `None`，退出程序时未下发 `realtimeDisplay(false)` 与 `power(suspend)`。
3. 渲染线程在 `power(suspend)` 之后推送的迟到 JPEG 会再次触发 `auto_enable_realtime`。
4. 建连/重连握手阶段未同步 `displayInSleep` 与 `timeout`。

### 当前实现
- **顶层隐藏窗口**：`PlatformSessionHost` 使用 `hWndParent = null_mut()`（不带 `WS_VISIBLE` 的顶层隐藏窗口），确保可靠接收关机/休眠广播消息。
- **双路监听 + 去重守卫**：`main_window_subclass_proc` 与 `session_wnd_proc` 均监听上述消息，通过 `SUSPENDED_GUARD: AtomicBool` 确保每次关机/睡眠周期只同步执行一次。
- **握手参数同步**：`ClientConfig` 新增 `initial_display_in_sleep` 与 `initial_timeout_secs`，每次建连与重连后立即下发。
- **推流闸门**：`set_power(false)` 与 `suspend_for_shutdown(display_in_sleep)` 立即置位 `streaming_paused = true` 并清空 `frame_slot`，`push_jpeg()` 变为 no-op 直至下次 `set_power(true)`。
- **快速同步息屏**：`suspend_for_shutdown` 单指令超时 `300 ms`（`realtimeDisplay(false)` → `displayInSleep(keep_on)` → `!keep_on` 时 `power(suspend)`），实机约 `15 ms` 完成且不拖慢关机。

---

## 2. 最小化按需采集（`TelemetryMask`）

1. `ThemeManifest::required_telemetry_mask()` 检查 `osd_enabled` 与所有**可见**组件，生成只包含必要采集源的位掩码（`CLOCK`、`CPU_USAGE`、`CPU_FREQ`、`GPU_NVML`、`EXT_SENSORS`、`MEMORY`、`NETWORK`、`DISK`、`UPTIME`、`PROCESS_DIAG`、`HISTORY`）。
2. 加载 `.mirx` 动态主题时，`RenderEngine::required_telemetry_mask()` 保守返回 `TelemetryMask::ALL`。
3. `TelemetryWorker` 在窗口可见时使用 `ALL`，最小化到托盘后使用 `theme_mask`；当掩码为空（如纯视频/图片且关闭 OSD）时在 `Condvar` 上休眠，**0 系统调用轮询**。
4. 最小化期间 `Coordinator` 跳过 `preview_rgb` 拷贝与 `history` 克隆；恢复窗口时立刻唤醒遥测线程与渲染睡眠。
5. 进程 CPU%（`TelemetrySnapshot::process_cpu_pct`）基于 Win32 `GetProcessTimes` 并按 `dwNumberOfProcessors` 归一化，口径与任务管理器一致。

---

## 3. 零依赖原生 Media Foundation 视频解码（`crates/aigo-media/src/mf_video.rs`）

- **全局单例 `OnceLock<MfRuntime>`**：进程内仅加载一次 `ole32.dll` / `mfplat.dll` / `mfreadwrite.dll`，按线程调用 `CoInitializeEx(COINIT_MULTITHREADED)`。
- **禁用音频流 + `MF_LOW_LATENCY`**：大幅降低 1080p/4K MP4 的解码重排缓冲内存。
- **关键 H.264 Stride 不变量**：H.264 宏块解码器会在第 0 帧触发 `MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED (0x0020)`（例如将 `1080×1080 / stride=4320` 改为 `1088×1088 / stride=4352`）。若不及时刷新媒体类型会导致严重斜切花屏！必须同时监听 `0x0010 | 0x0020` 与第 0 帧刷新，并将可见区域裁剪锁定在初始尺寸 `init_vis_w × init_vis_h`。
- **优先 2D 锁定**：优先调用 `IMF2DBuffer::Lock2D` 获取精确带符号 `pitch` 与顶行 `scanline0`（兼容正序与倒序 DIB）。
- **PTS 实时同步循环**：以 `playback_start` 与 `first_pts_100ns` 对齐真实时钟，掉队时跳过中间未转换帧（最多 8 帧），超前时复用当前帧，EOF 无缝归零重置，确保 10/15/20/24/30 FPS 均为 **1.0× 实时速度**。
- **定点双线性缩放**：`rot_ccw == 0` 时使用 X 查找表 + 行外提 8 位整数定点双线性（误差 ≤ 1 LSB，单帧约 1 ms）。

---

## 4. 高精度帧率调度与 USB 吞吐

- **单一时钟源**：仅由 `coordinator.rs` 做相位锁定调度（`next_tick += period`）。
- **1 ms 定时器**：`HighResTimer` 仅在 `target_fps >= 8` 时通过 `winmm.dll!timeBeginPeriod(1)` 降低 Windows 默认 15.6 ms 休眠抖动。
- **自适应 JPEG 质量**：高帧率视频/抓屏推流（≥ 24 FPS）时将质量上限收紧至 `75`，确保 USB HID 传输稳定在 `3–5 ms`。
- **实时心跳快速排空**：`realtime_enabled` 期间心跳 ACK 等待缩短为 `10 ms`（非实时 `80 ms`），消除每秒一次的卡顿。

---

## 5. `mirui 0.64` 桌面 UI、4K HiDPI 与内存控制

- **直出 RGBA8888**：`DesktopPainter` 直接按物理像素（如 200% DPI 下的 `2240×1440`）绘制，逻辑坐标处理命中测试，无重复 RGB 缓冲。
- **托盘内存释放**：隐藏到托盘时 `release_backing_for_tray()` 清空并 `shrink_to_fit()` 4K 缓冲，同时将 `mirui` `Image` 替换为 `1×1` 占位纹理。
- **局部直刷快路径**：仅 `preview_revision` 变化时直接覆盖 `320×320` 预览区（200% DPI 走 2× 整数直写快路径），跳过整窗 SDF 与字体重绘。
- **单份字体合成粗体**：`text_render.rs` 优先 `segoeui.ttf`，对 `msyh.ttc` 采用 `cov.powf(0.72)` 合成粗体，省去 16.1 MB 重复的 `msyhbd.ttc`。
- **COFF `.rsrc` 图标与清单**：`apps/aigo-rs/build.rs` 以纯 Rust 按类型升序写入 `RT_ICON (3)`、`RT_GROUP_ICON (14)`、`RT_MANIFEST (24, PerMonitorV2)`，运行时经 `WM_SETICON` + `SetClassLongPtrW` 注入。

---

## 6. `.mirx` 动态主题沙箱执行引擎（`mirvm 0.64`）

`MirxThemeManager`（`crates/aigo-render/src/mirx_host.rs`）提供完整的惰性无头 `mirui` + `mirvm 0.64` 运行时（使用 Track A JSON 时零额外内存）：
- **校验与沙箱**：扫描 `themes/mirx` 与 `%APPDATA%\aigo-rs\themes`，通过 `inspect_mirx` + `Module::probe_mirx` + `Module::from_mirx` 三重校验，设置 `MIRX_FUEL_BUDGET = 100_000` 防止死循环；遇到坏包或 VM trap 时记录 `last_error` 并安全回退 Track A JSON。
- **响应式 `Telemetry` 模型**：自动绑定导出的 `Telemetry` 或 `AigoTelemetry` 模型，每帧通过 `VmRuntime::set_model_field` 同步 `i32` 字段（`cpu_usage`、`cpu_temp`、`cpu_freq`、`gpu_temp`、`gpu_usage`、`gpu_power`、`gpu_freq`、`mem_usage`、`disk_usage`、`uptime_secs`、`clock_hour`、`clock_min`、`clock_sec`、`frame_tick`）。
- **只读 `"aigo"` `NativeApi`（`version = 1`）**：提供与上述指标对应的严格只读 getter，严禁向脚本暴露风扇/水泵/HID 写入接口。
- **平滑 TrueType 文字覆盖（禁用位图字）**：`render_frame` 中给所有 `Text` 实体挂载 `NodeOpacity(0)`（保留精确 Flex 布局 `ComputedRect` 与 `Style::text_color`，同时彻底屏蔽 `mirui` 硬编码 `opa: 255` 的像素位图字重影），再由 `ab_glyph`（`draw_text_aa_styled`）叠加平滑抗锯齿 TrueType 文字（水平方向可借用父容器居中，垂直方向仅在单行紧凑卡片内借用父容器高度）。
- **原地热重载与内置示例**：`poll_hot_reload()` 监测文件 `mtime` 并通过 `app.reload_module` 原地热切换；内置示例 `themes/mirx/aigo_vm_telemetry.mirx` 由 `build_demo_telemetry_mirx` 生成。
- **对齐枚举编码提醒**：`mirui-schema 0.64` 中 `AlignItems` / `JustifyContent` 的 wire code 为 `FlexStart = 0`、`FlexEnd = 1`、**`Center = 2`**、`Stretch = 3`。

---

## 7. Windows GNU 工具链注意点

- `x86_64-pc-windows-gnu` 构建 `windows_x86_64_gnu` 需要 `dlltool.exe`；`.\build.ps1` 会自动编译零下载垫片 `tools/dlltool_shim.rs`。
- 若本机 WinGet 安装的 `MartinStorsjo.LLVM-MinGW.UCRT` 出现在 `PATH` 中，其 `clang/lld` 封装会找不到 `-lgcc` / `-lgcc_eh`；`.\build.ps1` 会自动从当前进程 `PATH` 中过滤 `*LLVM-MinGW*`，回退到 Rust 自带 GNU 链接器。
