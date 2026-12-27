<div align="center">
  <img src="assets/icon.png" width="96" alt="AIGO-RS Icon" />
  <h1>AIGO-RS</h1>
  <p><strong>简体中文</strong> · <a href="README.en.md">English</a></p>
  <p><strong>轻量、原生、低延迟的爱国者冰魄 R360 / Byyeetek 水冷屏控制软件（Rust + mirui）</strong></p>
  <p>
    <a href="https://github.com/PushTracer/aigo-rs/releases"><img alt="Release" src="https://img.shields.io/badge/release-v1.1.1-00dcff?style=flat-square" /></a>
    <img alt="Rust" src="https://img.shields.io/badge/rust-1.88+-orange?style=flat-square" />
    <img alt="License" src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-green?style=flat-square" />
    <img alt="Platform" src="https://img.shields.io/badge/platform-Windows%20x64-blue?style=flat-square" />
  </p>
</div>

---

<div align="center">
  <img src="assets/live_telemetry_preview.jpg" width="280" alt="AIGO-RS 实时 320x320 监控仪表盘" />
  <br />
  <sub>实机渲染的 320×320 平滑抗锯齿实时监控仪表盘（Segoe UI + <code>mirui 0.64</code> 矢量弧表）</sub>
</div>

## 为什么做 AIGO-RS？

原版 AIGO v1.5.6 基于 Electron + Chromium + OpenCV + FFmpeg，为了驱动一块 320×320 水冷屏，整包超过 **500 MB**。**AIGO-RS** 基于开源逆向协议 [byyeetek-aigo-protocol](https://github.com/PushTracer/byyeetek-aigo-protocol)，用纯 Rust + **`mirui 0.64`** + **`mirvm 0.64`** 从零实现轻量原生替代方案：

| 指标 | 原版 AIGO v1.5.6 | **AIGO-RS v1.1.1** |
| --- | --- | --- |
| 技术栈 | Electron 25 + Chromium 114 + Vue | **Rust + `mirui 0.64` + `mirvm 0.64`** |
| 主程序体积 | **500+ MB** | **`~10.7 MiB`**（`aigo-rs.exe`） |
| 视频推流帧率（320×320） | 23.08 FPS | **10 / 15 / 20 / 24 / 30 FPS 自选（PTS 实时同步）** |
| 单帧解码/渲染（1088×1088 MP4） | 隐藏浏览器离屏截图 | **`~9.6 ms` 均值**（原生 Media Foundation + 定点缩放） |
| 单帧 USB HID 传输 | — | **`~4.5 ms`** |
| 桌面界面 | Electron 网页（高内存） | **4K HiDPI 原生 5 标签黑曜石 UI（最小化自动释放 4K 帧缓冲）** |
| 字体渲染 | 网页渲染 | **`ab_glyph` 平滑 TrueType（Segoe UI + 单份微软雅黑合成粗体）** |
| 后台节能 | 持续全量轮询 | **`TelemetryMask` 最小化按需采集（纯画面 0 轮询）** |
| 扩展主题 | 固定模板 | **自由排版 JSON 工作室 + 沙箱化 `mirvm` `.mirx` 实时执行与热重载** |
| 硬件安全 | — | **硬拦截刷机 PID + 风扇/水泵严格只读 + 关机/睡眠自动息屏** |

## 核心特性

- **4 线程低延迟架构**：UI 主线程（`mirui 0.64` `SoftbufferHost` 直出 4K RGBA8888 + 局部直刷） / 按需硬件采集线程 / 无头渲染与编码线程（1 ms 相位锁定调度） / 独立 USB HID I/O 线程（`LatestFrameSlot` 丢旧帧 + 双优先级控制抢占 + 10 ms 实时心跳排空 + 500 ms 自动重连）。
- **原生零依赖视频与交互式裁剪**：基于 Windows Media Foundation 直接解码并无缝循环 MP4/MOV/MKV/AVI/WMV，支持 **10 / 15 / 20 / 24 / 30 FPS** 自选帧率、PTS 1.0× 实时同步、定点双线性缩放、鼠标拖拽平移与滚轮无级缩放。
- **只读硬件监控（27 项指标）**：动态加载 `nvml.dll` 读取 NVIDIA GPU 温度/负载/功耗/核心与显存频率/显存/风扇/档位；Win32 读取 CPU 占用/频率/本程序真实 CPU%/内存/磁盘/网络/运行时间；支持**只读**自动桥接 **HWiNFO64 / AIDA64 / MSI Afterburner / LibreHardwareMonitor** 补充 CPU 温度与水泵转速。
- **后台按需节能与资源诊断**：最小化至托盘后自动释放 4K UI 帧缓冲，并根据当前主题可见组件自动停用不需要的传感器采集；**「系统与诊断 → 诊断与资源占用」** 实时展示本程序 CPU%、系统总 CPU%、渲染负载、内存明细与活跃传感器列表。
- **关机 / 睡眠自动息屏**：使用顶层隐藏窗口接收 `WM_QUERYENDSESSION` / `WM_ENDSESSION` / `PBT_APMSUSPEND` 并同步执行 `realtimeDisplay(false)` + `displayInSleep` + `power(suspend)`，避免关机或休眠后冷头屏继续循环出厂 Logo 动画。
- **双轨主题引擎**：
  - **轨道 A（自由排版 JSON 工作室）**：内置 3 套预设（`cyber` / `minimal` / `clock`），3 栏精简检查器支持拖拽布局、27 项指标绑定、7 套 TrueType 字体、主题另存/导出/导入与可见目录管理。
  - **轨道 B（`.mirx` 动态模块沙箱）**：完整接入 `mirvm 0.64` 实时执行引擎（`100,000` fuel 限制、只读 `"aigo"` `NativeApi`、响应式 `Telemetry` 模型绑定、平滑 TrueType 文字覆盖、mtime 原地热重载与坏包隔离回退），内置可直接运行的示例主题 `themes/mirx/aigo_vm_telemetry.mirx`。
- **完整 Windows 体验**：原生内嵌多尺寸应用图标、无黑框 GUI 子系统、单实例互斥锁、系统托盘菜单、开机自启（`--minimized`）、锁屏自动息屏/解锁自动亮屏、简体中文 / 繁體中文 / English 三语支持。

## 兼容设备（`VID 0x1D6B`）

| 项目代号 | VID | PID | 系统 | 验证状态 |
| --- | --- | --- | --- | --- |
| **`C03P05S0273`** | **`0x1D6B`** | **`0x011D`** | **Linux** | **实机完全验证（爱国者冰魄 R360，320×320，V1.2.7）** |
| `C03P02S1099` | `0x1D6B` | `0x0103` | Linux | 设备表已收录 |
| `C03P04S0600` | `0x1D6B` | `0x0113` | Linux | 设备表已收录 |
| `C03P06S0340` | `0x1D6B` | `0x0120` | Linux | 设备表已收录 |
| `C03P07S0599` | `0x1D6B` | `0x0136` | RTOS | 设备表已收录 |
| `C03P08S0400` | `0x1D6B` | `0x0137` | Linux | 设备表已收录 |
| `C03P09S0273` | `0x1D6B` | `0x0138` | Linux | 设备表已收录 |
| `C03P0AS0340` | `0x1D6B` | `0x0139` | Linux | 设备表已收录 |
| `C03P0ES1099` | `0x1D6B` | `0x0171` | Linux | 设备表已收录 |
| `C03P0FS0600` | `0x1D6B` | `0x0172` | Linux | 设备表已收录 |

> **⚠️ 硬件安全红线**
> - 本软件在协议层与传输层双重硬拦截固件刷机 Bootloader（**`VID 0x33C3 / PID 0x6677`**），绝不向其发送任何数据。
> - 所有风扇、水泵与传感器接口**严格只读**，不写入任何调速/控制指令；`aigo-cli raw` 亦限制为安全白名单命令。

## 快速使用

> 使用前请先退出原版 `AIGO.exe`（Windows HID 句柄为独占模式）。

```powershell
# 启动桌面控制台（带托盘与锁屏/关机自动息屏）
.\aigo-rs.exe

# 无头模式直接推送实时主题（支持 cyber / minimal / clock / capture / JSON / .mirx）
.\aigo-rs.exe --headless-demo 60 --theme cyber
.\aigo-rs.exe --headless-demo 60 --theme themes\mirx\aigo_vm_telemetry.mirx

# 导出单帧 320x320 预览图
.\aigo-rs.exe --export-preview preview.jpg --theme cyber
.\aigo-rs.exe --export-preview mirx_preview.jpg --theme themes\mirx\aigo_vm_telemetry.mirx

# CLI 设备诊断与参数控制
.\aigo-cli.exe list
.\aigo-cli.exe probe
.\aigo-cli.exe brightness 80
.\aigo-cli.exe rotate 270
.\aigo-cli.exe bench --fps 24 --secs 5
```

## 从源码构建

```powershell
# 如果已安装 MSVC 工具链，直接执行：
cargo test --workspace
cargo build --release -p aigo-rs -p aigo-cli

# 如果使用 x86_64-pc-windows-gnu 工具链，使用自带零下载垫片（自动过滤冲突的 LLVM-MinGW）：
powershell -ExecutionPolicy Bypass -File .\build.ps1 test --workspace
powershell -ExecutionPolicy Bypass -File .\build.ps1 build --release -p aigo-rs -p aigo-cli
```

## 文档导航

- **AI 开发入口（中英双语）**：[AGENTS.md](AGENTS.md)
- **深度技术参考**：[简体中文](docs/AI_DEV_GUIDE.md) · [English](docs/AI_DEV_GUIDE.en.md)
- **USB 通信协议规范**：[简体中文](protocol.zh-CN.md) · [English](protocol.en.md)（完整逆向仓库：[byyeetek-aigo-protocol](https://github.com/PushTracer/byyeetek-aigo-protocol)）
- **更新日志**：[简体中文](CHANGELOG.md) · [English](CHANGELOG.en.md)
- **`.mirx` 动态主题说明**：[themes/mirx_telemetry/README.md](themes/mirx_telemetry/README.md)

## 许可协议

本项目采用双许可：**MIT** 或 **Apache-2.0**（任选其一）。详见 [LICENSE-MIT](LICENSE-MIT) 与 [LICENSE-APACHE](LICENSE-APACHE)。
