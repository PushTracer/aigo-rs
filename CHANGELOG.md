# 更新日志

**简体中文** · [English](CHANGELOG.en.md)

**AIGO-RS** 的重要变更记录如下。

## [未发布 / Unreleased]

### 新增
- **完整补全 `.mirx` 动态主题沙箱执行引擎（`mirvm 0.64`）**：
  - `MirxThemeManager` 惰性创建无头 `mirui` + `mirvm 0.64` 运行时（100,000 fuel 预算限流，切回 Track A JSON 即释放内存）。
  - 新增严格只读的 `"aigo"` `NativeApi`（`version = 1`），向脚本开放 13 项硬件遥测只读接口，绝不暴露风扇/水泵/HID 写入接口。
  - 自动绑定响应式 `Telemetry` / `AigoTelemetry` 模型并在每帧通过 `VmRuntime::set_model_field` 推送实时硬件数据。
  - 使用 `NodeOpacity(0)` 屏蔽 `mirui` 内置位图字，按 `ComputedRect` 叠加平滑抗锯齿 `ab_glyph` TrueType 文字，零像素重影。
  - 支持文件 `mtime` 原地原子热重载（`app.reload_module`）与坏包/trap 故障隔离回退。
  - 内置可直接运行的示例主题 `themes/mirx/aigo_vm_telemetry.mirx`（约 2.3 KB），桌面端「自由排版 → 主题管理」新增 `.mirx` 加载 / 热重载 / 退出控制，CLI 支持 `--theme *.mirx`。
- **文档全面中英双语化（中文优先）**：重写 `README.md` / `README.en.md`、`AGENTS.md`、`docs/AI_DEV_GUIDE.md` / `docs/AI_DEV_GUIDE.en.md`、`protocol.zh-CN.md` / `protocol.en.md`、`CHANGELOG.md` / `CHANGELOG.en.md` 及 `themes/mirx_telemetry/README.md`。

## [1.1.0] - 2026-12-26

### 新增
- **零依赖原生视频循环播放与自选帧率（10 / 15 / 20 / 24 / 30 FPS）**：基于 Windows Media Foundation 直接解码并循环播放 MP4/MOV/MKV/AVI/WMV，支持 PTS 1.0× 实时同步、定点双线性缩放、鼠标拖拽平移、滚轮缩放及 `1 ms` 相位锁定调度。
- **全新 4K HiDPI 5 标签黑曜石桌面 UI**：直出原生物理分辨率 `RGBA8888`、预览区局部直刷、托盘隐藏释放 4K 缓冲、自由排版 3 栏工作室（27 项指标、7 套 TrueType 字体、主题导入导出与目录管理）。
- **最小化按需采集节能（`TelemetryMask`）与资源诊断**：最小化后仅轮询当前主题可见组件所需的传感器（关闭 OSD 时 **0 轮询**）；新增Win32 `GetProcessTimes` 真实进程 CPU% 采样与双栏资源诊断面板。
- **4 源只读传感器桥接**：自动只读桥接 HWiNFO64 / AIDA64 / MSI Afterburner / LibreHardwareMonitor 补充 CPU 温度与水泵转速。
- **AI 开发文档与构建脚本加固**：新增 `AGENTS.md`、`docs/AI_DEV_GUIDE.md`，`build.ps1` 自动过滤冲突的 `LLVM-MinGW` `PATH` 项。

### 修复
- **修复关机 / 休眠 / 退出后冷头屏循环出厂 Logo 动画**：将 `PlatformSessionHost` 从 `HWND_MESSAGE` 改为顶层隐藏窗口以可靠接收 `WM_QUERYENDSESSION` / `WM_ENDSESSION` / `PBT_APMSUSPEND`；建连/重连自动同步 `displayInSleep` 与 `timeout`；挂起时置位 `streaming_paused` 并清空帧槽，同步下发 `realtimeDisplay(false)` → `displayInSleep` → `power(suspend)`。
- **修复 H.264 视频宏块 stride 变化导致的斜切花屏**：在第 0 帧及 `0x0010 | 0x0020` 媒体类型变化时刷新格式并锁定可见视口。
- **消除推流期间每秒一次的心跳顿挫**：实时推流模式下心跳 ACK 等待从 `120 ms` 缩短至 `10 ms`。

## [1.0.0] - 2026-12-25

### 新增
- 纯 Rust 协议 crate（`aigo-proto`）、Overlapped Win32 HID 传输层（`aigo-transport`）、`nvml.dll` + Win32 只读遥测（`aigo-telemetry`）、媒体与 GDI 抓屏（`aigo-media`）、`mirui 0.64` 无头渲染引擎（`aigo-render`）、桌面端 UI（`aigo-ui`）、CLI（`aigo-cli`）与主程序（`aigo-rs`）。
- 硬拦截固件刷机 Bootloader（`VID 0x33C3 / PID 0x6677`），所有传感器严格只读。
- 原生多尺寸 COFF `.rsrc` 图标、GUI 子系统（CLI 自动 `AttachConsole`）、单实例互斥锁、系统托盘、开机自启与锁屏自动息屏。
- 实机验证（爱国者冰魄 R360）：`~5.1 MB` 二进制、`23.62 FPS` / 0 丢帧推流、`~1.5 ms` 渲染 + JPEG、`~4.5 ms` HID 传输。
