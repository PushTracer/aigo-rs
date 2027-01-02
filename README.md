<div align="center">
  <img src="assets/icon.png" width="96" alt="AIGO-RS Icon" />
  <h1>AIGO-RS</h1>
  <p><strong>简体中文</strong> · <a href="README.en.md">English</a></p>
  <p><strong>轻量、原生、低延迟的爱国者冰魄 R360 / Byyeetek 水冷屏控制软件（Rust + mirui）</strong></p>
  <p>
    <a href="https://pushtracer.github.io/aigo-rs/"><img alt="Website" src="https://img.shields.io/badge/官网-pushtracer.github.io%2Faigo--rs-0071e3?style=flat-square" /></a>
    <a href="https://github.com/PushTracer/aigo-rs/releases"><img alt="Release" src="https://img.shields.io/badge/release-v1.2.3-00dcff?style=flat-square" /></a>
    <img alt="Rust" src="https://img.shields.io/badge/rust-tested%201.101.0-orange?style=flat-square" />
    <img alt="License" src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-green?style=flat-square" />
    <img alt="Platform" src="https://img.shields.io/badge/platform-Windows%20x64-blue?style=flat-square" />
  </p>
  <p><a href="https://pushtracer.github.io/aigo-rs/"><strong>访问官网：https://pushtracer.github.io/aigo-rs/</strong></a></p>
</div>

---

<div align="center">
  <img src="assets/live_telemetry_preview.jpg" width="280" alt="AIGO-RS 实时 320x320 监控仪表盘" />
  <br />
  <sub>实机渲染的 320×320 平滑抗锯齿实时监控仪表盘（Segoe UI + <code>mirui 0.65</code> 矢量弧表）</sub>
</div>

## 预览与温度告警

修复桌面局部刷新时预览放大到整窗的问题。此项修复覆盖桌面预览，物理 LCD 是否另有闪烁仍待实机确认。

在 **系统与诊断 → 偏好设置 → 温度告警** 开启，初次默认 85 °C，可在 40–115 °C 调节。每次调整 1 °C，华氏显示时自动换算。CPU 和 GPU 中可用的最高温连续 3 次达到阈值，画面顶部显示橙红条。连续 3 次低于或等于阈值减 3 °C 时清除。数据全部缺失或 6 秒没有新样本时取消指示，显示等待状态。此功能默认关闭，关闭后仍记住阈值，不发送系统通知。

**自由排版 → 组件告警** 控制 JSON 数值组件的颜色。输入量程百分比并按 Enter 应用，留空按 Enter 清除。更换绑定指标会重置该组件的量程和告警。详见[离线验证](docs/VALIDATION_0.65.md)。

便携主题包可附带动态模块。导入时只做静态检查，需在工作室单独选中才会运行。打包与离线诊断命令见[主题 SDK](docs/THEME_SDK.md)。

## v1.2.3 · Windows x64

[下载 Windows x64 压缩包](https://github.com/PushTracer/aigo-rs/releases/download/v1.2.3/aigo-rs-v1.2.3-windows-x64.zip) · [SHA-256](https://github.com/PushTracer/aigo-rs/releases/download/v1.2.3/aigo-rs-v1.2.3-windows-x64.zip.sha256) · [更新日志](CHANGELOG.md)

升级前请备份设置和主题，从托盘退出旧版和原版 AIGO.exe。将压缩包完整解压到新目录，运行 `aigo-rs.exe`。

自动场景默认关闭。启用后，切换规则会从新列表开头计时，遇到损坏素材会跳过并稍后重试。手动调整画面或亮度后，关闭再开启场景即可恢复自动化。临时场景独立于编辑器撤销历史。托盘重建失败时可从主窗口继续使用，快捷键冲突可在日志中查看。配置示例见[本地设置](docs/VALIDATION_0.65.md#本地设置与使用)。

工作室按原比例显示宽屏主题。将鼠标移入画面滚动，可放大至 8 倍，点击「适应画布」复位。缩放只影响编辑器。缺少动态主题文件时继续显示上一次成功加载的版本，文件恢复后自动重试。

在源码目录运行 `python -B tools/run_offline.py` 可重现离线媒体回归。需有本机依赖缓存、Windows Media Foundation 及带 libx264 的 FFmpeg，支持 Python 的 imageio-ffmpeg。只用合成素材与 Mock HID。

v1.2.3 使用 mirui / mirvm 0.65.0，已重新生成随附的 `.mirx`。旧 ABI 模块须由作者重新构建，JSON 主题仍可使用。[构建、功能说明与基准实测](docs/VALIDATION_0.65.md) · [主题 SDK](docs/THEME_SDK.md)

本版优先优化运行性能，支持按处理器能力启用 JPEG 加速、复用预览和编码缓冲、按需绘制和图片、GIF 和视频后台首帧解码。素材库支持分类、翻页、收藏、改显示名、定位和复制入库。工作室支持三语搜索及可选图形平滑。

在「硬件监控 → 传感器来源」中点击首选来源，逐项切换九种只读指标的来源。可用设备编号区分同名 HWiNFO 读数。切换后下次采样生效，来源失效时自动回退。显卡 UUID 的选择仍需重启。

v1.2.1 已用合成 H.264 视频及模拟 HID 验证五档播放。下表的 1088×1088 及 USB 时延来自旧版实机记录，本次未复测真实设备。如需回退，请退出程序，恢复 [v1.2.2](https://github.com/PushTracer/aigo-rs/releases/tag/v1.2.2) 及对应配置和模块。

**自动检查更新默认开启**。在「系统与诊断 → 偏好设置 → 软件更新」中关闭后会记住选择，仍可点击「立即检查」。桌面主实例就绪约 30 秒后按需访问 GitHub Releases，成功后 24 小时内不再自动查询，失败按 1 小时、6 小时、24 小时退避。GitHub 可见来源 IP、时间、应用版本和缓存验证标记。请求不发送设备标识、传感器、路径、屏幕或主题内容。仅点击按钮才打开固定发布页，不下载或安装程序，也不操作固件。

离线验证可用 `aigo-rs.exe --sample-preview --theme cyber --export-preview preview.jpg`。只用固定示例数据，不枚举 HID。正常推送仅对已验证的 R360 320×320 开启。其他尺寸供离线排版验证。

## 为什么做 AIGO-RS？

原版 AIGO v1.5.6 基于 Electron + Chromium + OpenCV + FFmpeg，为了驱动一块 320×320 水冷屏，整包超过 **500 MB**。**AIGO-RS** 基于开源逆向协议 [byyeetek-aigo-protocol](https://github.com/PushTracer/byyeetek-aigo-protocol)，用纯 Rust + **`mirui 0.65`** + **`mirvm 0.65`** 从零实现轻量原生替代方案：

| 指标 | 原版 AIGO v1.5.6 | **AIGO-RS v1.2.3** |
| --- | --- | --- |
| 技术栈 | Electron 25 + Chromium 114 + Vue | **Rust + `mirui 0.65` + `mirvm 0.65`** |
| 主程序体积 | **500+ MB** | **`~12.1 MiB`**（`aigo-rs.exe`） |
| 视频推流帧率（320×320） | 23.08 FPS | **10 / 15 / 20 / 24 / 30 FPS 自选（PTS 实时同步）** |
| 单帧解码/渲染（1088×1088 MP4） | 隐藏浏览器离屏截图 | **`~9.6 ms` 均值**（原生 Media Foundation + 定点缩放） |
| 单帧 USB HID 传输 | — | **`~4.5 ms`** |
| 桌面界面 | Electron 网页（高内存） | **4K HiDPI 原生 5 标签黑曜石 UI（最小化自动释放 4K 帧缓冲）** |
| 字体渲染 | 网页渲染 | **`ab_glyph` 平滑 TrueType（Segoe UI + 单份微软雅黑合成粗体）** |
| 后台节能 | 持续全量轮询 | **`TelemetryMask` 最小化按需采集（纯画面 0 轮询）** |
| 扩展主题 | 固定模板 | **自由排版 JSON 工作室 + 沙箱化 `mirvm` `.mirx` 实时执行与热重载** |
| 硬件安全 | — | **硬拦截刷机 PID + 风扇/水泵严格只读 + 关机/睡眠自动息屏** |

## 核心特性

- **四条核心工作线程**：UI 主线程（`mirui 0.65` `SoftbufferHost` 直出 4K RGBA8888 + 局部直刷） / 按需硬件采集线程 / 无头渲染与编码线程（1 ms 相位锁定调度） / 独立 USB HID I/O 线程（`LatestFrameSlot` 丢旧帧 + 双优先级控制抢占 + 10 ms 实时心跳排空 + 500 ms 自动重连）。
- **原生零依赖视频与交互式裁剪**：基于 Windows Media Foundation 直接解码并无缝循环 MP4/MOV/MKV/AVI/WMV，支持 **10 / 15 / 20 / 24 / 30 FPS** 自选帧率、PTS 1.0× 实时同步、定点双线性缩放、鼠标拖拽平移与滚轮无级缩放。
- **只读硬件监控（29 项指标）**：动态加载 `nvml.dll` 读取 NVIDIA GPU 温度/负载/功耗/核心与显存频率/显存/风扇/档位；Win32 读取 CPU 占用/频率/本程序真实 CPU%/内存/磁盘/网络/运行时间；支持**只读**自动桥接 **HWiNFO64 / AIDA64 / MSI Afterburner / LibreHardwareMonitor** 补充 CPU 温度与水泵转速。
- **后台按需节能与资源诊断**：最小化至托盘后自动释放 4K UI 帧缓冲，并根据当前主题可见组件自动停用不需要的传感器采集；**「系统与诊断 → 诊断与资源占用」** 实时展示本程序 CPU%、系统总 CPU%、渲染负载、内存明细与活跃传感器列表。
- **关机 / 睡眠自动息屏**：使用顶层隐藏窗口接收 `WM_QUERYENDSESSION` / `WM_ENDSESSION` / `PBT_APMSUSPEND` 并同步执行 `realtimeDisplay(false)` + `displayInSleep` + `power(suspend)`，避免关机或休眠后冷头屏继续循环出厂 Logo 动画。
- **双轨主题引擎**：
  - **轨道 A（自由排版 JSON 工作室）**：内置 3 套预设（`cyber` / `minimal` / `clock`），3 栏精简检查器支持拖拽布局、29 项指标绑定、7 套 TrueType 字体、主题另存/导出/导入与可见目录管理。
  - **轨道 B（`.mirx` 动态模块沙箱）**：完整接入 `mirvm 0.65` 实时执行引擎（`100,000` fuel 限制、只读 `"aigo"` `NativeApi`、响应式 `Telemetry` 模型绑定、平滑 TrueType 文字覆盖、候选运行时热重载与坏包隔离回退），内置可直接运行的示例主题 `themes/mirx/aigo_vm_telemetry.mirx`。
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

- **后续开发**　[任务与验收计划](docs/ROADMAP.md) · [Antigravity CLI 接力](docs/ANTIGRAVITY.md) · [自动检查更新与隐私](docs/UPDATE_CHECK.md)

- **AI 开发入口（中英双语）**：[AGENTS.md](AGENTS.md)
- **深度技术参考**：[简体中文](docs/AI_DEV_GUIDE.md) · [English](docs/AI_DEV_GUIDE.en.md)
- **USB 通信协议规范**：[简体中文](protocol.zh-CN.md) · [English](protocol.en.md)（完整逆向仓库：[byyeetek-aigo-protocol](https://github.com/PushTracer/byyeetek-aigo-protocol)）
- **更新日志**：[简体中文](CHANGELOG.md) · [English](CHANGELOG.en.md)
- **`.mirx` 动态主题说明**：[themes/mirx_telemetry/README.md](themes/mirx_telemetry/README.md)

## 许可协议

本项目采用双许可：**MIT** 或 **Apache-2.0**（任选其一）。详见 [LICENSE-MIT](LICENSE-MIT) 与 [LICENSE-APACHE](LICENSE-APACHE)。
