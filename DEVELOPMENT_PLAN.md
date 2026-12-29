# AIGO-RS：基于 Rust + `mirui` 的爱国者冰魄 R360 / Byyeetek 水冷屏原生替代方案开发文档

> **后续开发入口**　[全量任务与验收计划](docs/ROADMAP.md) · [Antigravity CLI 接力](docs/ANTIGRAVITY.md) · [自动检查更新设计](docs/UPDATE_CHECK.md)
>
> 下文保留 v1.0 历史设计与原版功能对照。后续任务以新计划和 [AGENTS.md](AGENTS.md) 的安全约束为准，历史对照中的危险设备操作不纳入实现。

> 版本：v1.0.0（2026-12-25）  
> 目标：以 **100% 功能对齐** AIGO v1.5.6 为前提，用 **Rust + [`W-Mai/mirui`](https://github.com/W-Mai/mirui)** 构建轻量、低延迟、可扩展的原生桌面控制软件。  
> 首选硬件验证目标：**爱国者冰魄 R360**（`VID 0x1D6B / PID 0x011D`，320×320，内置嵌入式 Linux `V1.2.7`）。  
> 开源协议仓库：`https://github.com/PushTracer/byyeetek-aigo-protocol`（双语文档站：`https://pushtracer.github.io/byyeetek-aigo-protocol/`）。

---

## 1. 项目背景与核心目标

### 1.1 原版 AIGO v1.5.6 现状剖析

通过对原版程序的静态与日志分析，原版软件存在以下典型工程问题：

| 维度 | 原版 AIGO v1.5.6 | 痛点 |
| --- | --- | --- |
| 架构栈 | Electron 25 + Chromium 114 + Node + Vue 3 + `@antv/x6` | 为了驱动一块 320×320 小屏常驻完整浏览器内核 |
| 渲染方式 | 隐藏 `graph.html` 网页窗口离屏渲染并截图编码 | 额外多开渲染进程，主题扩展封闭 |
| 捆绑依赖 | `AIGO.exe` (163 MB) + `app.asar` (125 MB) + `ffmpeg.exe` (81 MB) + OpenCV (`opencv_world430.dll` 29 MB + `opencv_videoio_ffmpeg430_64.dll` 22 MB) + FFmpeg DLL | 整包 **500+ MB**，冗余极重 |
| 监控采集 | `BYMonitor32/64.dll` + `node-hwinfo` + `PresentMon.exe` | 闭源黑盒，无法按需增删自定义指标 |
| 主题与插件 | 固定 JSON 模板 + Vue 前端编辑器 | 无法加载歌词、网络延迟、AI Agent 状态、自定义矢量动效等扩展 |
| 通信调试 | 主进程使用 Bytenode (`index.jsc`) 字节码封装 | 社区难以维护和定制 |

### 1.2 原生替代目标（Quantified Goals）

| 指标 | 目标值 |
| --- | --- |
| 安装包体积（不含可选外置 FFmpeg） | **< 15 MB**（Release `lto = true`） |
| 常驻内存（常规仪表盘 / 托盘后台） | **< 30 MB** |
| 常驻内存（1080p MP4 实时解码推流） | **< 80 MB** |
| 常驻 CPU（1s 监控刷新 / 静态或低帧率主题） | **< 2%**（9700X 基准） |
| 实时视频推流帧率（320×320 JPEG Q85） | **≥ 23~30 FPS**（对齐原版实测 **23.08 FPS**） |
| 启动到点亮首帧延迟 | **< 1.5 s** |
| 功能覆盖率 | **100% 覆盖 AIGO v1.5.6 全部 12 路由与日常使用功能** |
| UI 扩展性 | 兼容拖拽式 OSD 主题 + 支持 **`mirvm` `.mirx` 热插拔动态主题** |

### 1.3 兼容设备矩阵（10 款 Byyeetek / AIGO `VID 0x1D6B` 设备）

从原版设备配置表提取的全部 10 款设备标识如下（首期在 `0x011D` 上实机闭环，架构层直接数据驱动支持全部 10 款）：

| Project Code | VID | PID | 设备 OS | 已知比例 / 分辨率 | 验证状态 |
| --- | --- | --- | --- | --- | --- |
| `C03P02S1099` | `0x1D6B` | `0x0103` | Linux | — | 配置表已确认 |
| `C03P04S0600` | `0x1D6B` | `0x0113` | Linux | — | 配置表已确认 |
| **`C03P05S0273`** | **`0x1D6B`** | **`0x011D`** | **Linux** | **1:1 (`320×320`)** | **实机抓包 + 日志 100% 验证（冰魄 R360）** |
| `C03P06S0340` | `0x1D6B` | `0x0120` | Linux | — | 配置表已确认 |
| `C03P07S0599` | `0x1D6B` | `0x0136` | RTOS | 1:2 | 配置表已确认 |
| `C03P08S0400` | `0x1D6B` | `0x0137` | Linux | — | 配置表已确认 |
| `C03P09S0273` | `0x1D6B` | `0x0138` | Linux | — | 配置表已确认 |
| `C03P0AS0340` | `0x1D6B` | `0x0139` | Linux | — | 配置表已确认 |
| `C03P0ES1099` | `0x1D6B` | `0x0171` | Linux | — | 配置表已确认 |
| `C03P0FS0600` | `0x1D6B` | `0x0172` | Linux | — | 配置表已确认 |

> 此外原版内置默认素材覆盖 `320×320`、`480×480`、`1480×720`、`1920×462` 四种屏幕规格，且大尺寸副屏额外使用 ADB 通道（`adb.exe` + `socket/shtksk2023`）。本架构将传输层抽象为 `Transport` Trait，保留 HID、Serial、ADB 三类后端扩展点。

---

## 2. AIGO v1.5.6 完整功能清单与 1:1 替代映射表

覆盖原版全部 **12 个前端路由** 及核心 **IPC 能力**（来自 `preload/index.jsc` 311 条通道审计）：

| 原版路由 | 功能模块 | AIGO v1.5.6 具体功能 | `aigo-rs` 替代方案 | 对应 Crate | 优先级 |
| --- | --- | --- | --- | --- | --- |
| `/` | 总览首页 | 已连接设备卡片、当前主题预览、快速状态摘要、快速切换屏幕/主题 | `mirui` `wgpu` 仪表盘，实时镜像冷头输出帧与硬件状态 | `aigo-ui` | P1 |
| `/screen` | 屏幕控制 | 亮度调节、旋转（0/90/180/270°）、息屏/唤醒、休眠显示、超时熄屏/常亮、重启、恢复出厂、SN 读取/设置、自定义/全屏/分屏模式、风扇 LCD 模式 | 直接映射 `brightness` / `rotate` / `power` / `displayInSleep` / `timeout` / `reboot` / `recovery` / `mode` / `snSet` / `fanLCDSet` | `aigo-proto` + `aigo-transport` + `aigo-ui` | P0 |
| `/screen` | 媒体素材库 | 默认素材、添加图片/GIF/MP4、视频裁剪/补边/合并、视频转图、提取关键帧、缩放裁剪参数 (`cropSetting`)、缩略图生成、上传/删除设备端媒体、点阵/GIF 合成 | `image` + `gif` + 可选 FFmpeg CLI/lib 封装；本地素材库 JSON 持久化；支持设备文件分块上传与删除 | `aigo-media` + `aigo-ui` | P2 |
| `/screen` | 屏幕录制与实时投屏 | 窗口/显示器源枚举、区域抓屏实时推到副屏、录屏保存（开始/暂停/恢复/停止）、录屏路径配置、麦克风/扬声器枚举、鼠标穿透框选 | Windows Graphics Capture (`windows-capture`) / DXGI Desktop Duplication + `cpal`/WASAPI 音频录制（可选） | `aigo-media` + `aigo-ui` | P2 |
| `/themeCreator` & `/theme-editor` | 主题中心与可视化 OSD 编辑器 | 拖拽排版（位置/大小/层级/旋转）、系统字体枚举、文字/数值/进度条/指针/图标组件、背景图/MP4/GIF、最近使用、MCU 预设主题、主题导入/导出包、实时推流暂停/恢复、OSD 层独立开关 | **双轨主题引擎**：1) 可视化 JSON OSD 编辑器（直接编译为 `mirui` 组件树，兼容导入导出）；2) **`mirvm` `.mirx` 动态字节码主题**（热重载、沙箱安全、支持自定义矢量动效与外部数据） | `aigo-render` + `aigo-ui` | P2 |
| `/system-info` | 实时硬件监控 | 全部核心监控指标（见下表 39 项）、采样间隔、曲线/数值展示、同步到设备状态显示 (`STATE all`) | `sysinfo` + Windows PDH + `nvml-wrapper` + `PresentMon` + **LibreHardwareMonitor / HWiNFO 共享内存桥接** | `aigo-telemetry` + `aigo-ui` | P1 |
| `/system-specification` | 硬件规格详单 | CPU/GPU/内存/主板/BIOS/磁盘/网卡/显示器/音频设备详细属性与拓扑 | WMI (`wmi` crate) / SMBIOS / DXGI / Windows SetupAPI 一次性枚举缓存，零常驻开销 | `aigo-telemetry` + `aigo-ui` | P2 |
| `/serial` | 设备连接与诊断 | 设备发现、连接/断开/重连、状态监听、实时日志查看与级别调整、发送原始指令调试 | 内置协议调试台（复用 `aigo-proto` 帧编解码器，支持实时收发 Hex 检视与帧率/丢包统计） | `aigo-transport` + `aigo-ui` | P1 |
| `/pet` & `/role` | 桌面宠物 | 透明无边框置顶窗口、自由拖拽与位置记忆、缩放比例、固定模式、硬件信息气泡、角色切换、全部状态帧动画（`blink`, `happy`, `grievance`, `sleepy`, `swing`, `walk`, `wink`, `jumpOut`, `popOut`, `exit`） | 独立 `mirui` 透明置顶窗口 + 精灵帧/动画状态机（内存 <10 MB，告别第二个 Chromium 窗口） | `aigo-pet` | P3 |
| `/meme` | 表情包 | 浏览表情包列表、一键复制到剪贴板、另存为文件 | 本地资源目录扫描 + Windows 剪贴板图片写入（`arboard` / Win32） | `aigo-ui` | P3 |
| `/wallpaper` | 壁纸库 | 浏览本地/在线壁纸、下载壁纸、一键设为桌面壁纸 | `SystemParametersInfoW(SPI_SETDESKWALLPAPER)` + 异步下载缓存 | `aigo-ui` | P3 |
| `/setting` | 系统设置与工具 | 语言（EN / 简中 / 繁中）、温度单位（°C / °F）、采样等级（Low / Mid / High）、锁屏自动息屏、开机自启、关闭行为（最小化托盘/退出）、全局快捷键（最小化/录屏）、录屏保存路径、日志导出、系统音量/静音控制、开始菜单应用列表与快捷启动、软件/固件版本检测与 FAQ | `serde` + TOML/JSON 配置、计划任务或 `HKCU\Run` 自启、`WTSRegisterSessionNotification` 锁屏监听、`tray-icon`、`global-hotkey`、WASAPI `IAudioEndpointVolume`、Shell 应用枚举 | `apps/aigo-rs` + `aigo-ui` | P1 |

### 2.1 完整硬件监控指标清单（对齐原版全部 39 项）

- **CPU**：`CPU Brand Name`、`CPU Name`、`CPU Vendor`、`CPU ID`、`CPU Platform`、`CPU Usage`、`CPU Temperature`、`CPU Power`、`CPU Hz/HZ`、`CPU Turbo Max`、`CPU FAN`、`CPU Fans Speed`
- **GPU**：`GPU Name`、`GPU Usage`、`GPU Temperature`、`GPU Hot Spot Temperature`、`GPU Power`、`GPU Hz/HZ`、`GPU Fans Speed`
- **Memory**：`Memory Type`、`Memory Speed`、`Memory Total`、`Memory Used`、`Memory Free`、`Memory Usage`、`Memory Channels Active`、`Memory Channels Supported`
- **Storage & Network**：`Disk Name`、`Disk Temperature`、`Network Card`（及实时上下行速率）
- **Motherboard / Cooling / Game / System**：`Motherboard Name`、`Motherboard Chipset`、`Pump Speed`、`FPS`、`Date&Time`、`System Volume`、`Fan Control` / `Fan Speed Control`（注：风扇调速需主板 Super-IO/OEM 驱动接口支持，首期提供监控与策略告警，调速仅在存在安全公开接口时开启）。

### 2.2 固件升级安全策略（重要）

- 原版包含 `upgcmd.exe` + `upgrade.bat` + `Byyeetek_Device_driver`（`VID_33C3&PID_6677` libusbK bootloader）。
- **安全原则**：刷机存在变砖风险，本软件**默认只实现固件/App 版本只读查询与升级提醒**，不自动触碰 bootloader 或刷写逻辑；确需固件升级时保留原版官方升级工具。

---

## 3. 系统总体架构与线程并发模型

### 3.1 分层架构图

```mermaid
flowchart TB
    subgraph UI["表现层 (Desktop & Pet)"]
        MainUI["aigo-ui<br/>mirui (wgpu) 主窗口 + OSD 编辑器 + 托盘"]
        PetUI["aigo-pet<br/>mirui 透明置顶桌宠窗口"]
    end

    subgraph Core["核心调度层 (apps/aigo-rs)"]
        Bus["状态快照 & 事件总线<br/>(tokio::sync::watch / crossbeam)"]
        Cfg["配置/主题/国际化/自启/锁屏监听"]
    end

    subgraph Engine["渲染与媒体层"]
        Render["aigo-render<br/>mirui::App::headless(W,H) + mirvm (.mirx) + JPEG 编码"]
        Media["aigo-media<br/>图片/GIF/MP4 解码裁剪 + 区域抓屏/录屏"]
    end

    subgraph Data["采集与协议层"]
        Tele["aigo-telemetry<br/>LHM/HWiNFO 共享内存 + NVML + PresentMon + PDH/WMI"]
        Proto["aigo-proto (no_std)<br/>MessageFrame + DataFrameTLV + 18 cmds + 设备表"]
        Trans["aigo-transport<br/>hidapi (1025B) / Serial / ADB 适配 + 热插拔"]
    end

    HW["爱国者冰魄 R360 (1D6B:011D)<br/>及其他 Byyeetek/AIGO 屏幕"]

    UI <--> Bus
    Cfg <--> Bus
    Tele --> Bus
    Media --> Render
    Bus --> Render
    Render -->|"最新帧 (Drop-Oldest 槽)"| Trans
    Bus -->|"控制指令队列 (高优)"| Trans
    Proto <--> Trans
    Trans <-->|"USB HID EP 0x01 / 0x81"| HW
```

### 3.2 四线程并发与背压模型

为了避免 USB HID 写入抖动阻塞 UI 或在推流时积压旧帧造成延迟升高，采用**严格解耦的 4 线程模型**：

1. **UI 主线程（Main / Event Loop）**
   - 驱动 `mirui` (`wgpu`) 主窗口事件循环、系统托盘菜单（`tray-icon`）、全局热键（`global-hotkey`）以及可选的 `aigo-pet` 透明窗口。
   - **绝不直接调用任何同步 HID I/O、FFmpeg 解码或阻塞 WMI 查询**。
2. **硬件采集线程（Telemetry Worker）**
   - 按设置间隔（High=500ms / Mid=1000ms / Low=2000ms）读取最新传感数据，写入 `ArcSwap` / `watch::Sender<TelemetrySnapshot>`（无锁分发）。
   - 硬件静态规格（`sysinfoSpec` / `sysInfoDetails`）仅在启动或用户手动刷新时执行一次。
3. **离屏渲染与编码线程（Render & Encode Worker）**
   - 持有 `mirui::App::headless(width, height)` 实例与可选的 `mirvm` 运行时。
   - 每帧从 `TelemetrySnapshot` + `MediaFrame`（视频/GIF/桌面捕获最新帧）合成画面 → 像素格式转换（RGBA8888 → RGB888）→ 按设备配置执行 0°/90°/180°/270° 旋转 → **TurboJPEG / `jpeg-encoder` 快速编码**（质量自适应，目标 `≤ 25 KB`，默认 Q=85）。
   - 写入单槽位 **`LatestFrameSlot`**（原子替换，旧帧直接丢弃，**零队列堆积、零延迟漂移**）。
4. **设备通信线程（Device I/O Worker）**
   - 独占 `hidapi::HidDevice` 句柄（处理 `0x1D6B:0x011D` 及热插拔枚举）。
   - **双优先级发送调度**：控制命令通道（`conn` / `power` / `brightness` / `rotate` / `heartbeat`）优先级严格高于实时推帧通道；心跳周期性发送 `STATE all 1`。
   - 断线/休眠唤醒/锁屏解锁后自动执行状态机重连（`Disconnected → Connecting → Handshaking → Ready → Streaming`）。

---

## 4. Cargo Workspace 目录与 Crate 划分

项目根目录建议：`aigo-rs/`

```text
aigo-mirui/
├── Cargo.toml                  # Workspace 定义、统一依赖与 Release 优化配置
├── DEVELOPMENT_PLAN.md         # 本文档
├── assets/                     # 默认图标、字体 (Noto Sans SC 子集)、内置主题、桌宠精灵
├── themes/                     # 示例 JSON OSD 主题与 .mirx 动态主题源码
├── crates/
│   ├── aigo-proto/             # #![no_std] + alloc 友好：帧封装/转义/校验/TLV/指令/设备表
│   ├── aigo-transport/         # HID (1025B) / Serial / ADB 传输实现、设备热插拔与状态机
│   ├── aigo-telemetry/         # 硬件监控、NVML、PresentMon、LHM/HWiNFO 桥接、WMI 硬件详单
│   ├── aigo-media/             # 图片/GIF/MP4 解码裁剪、缩放缓存、区域抓屏投屏、录屏
│   ├── aigo-render/            # mirui headless 渲染管线、旋转、JPEG 编码、mirvm 主题托管
│   ├── aigo-ui/                # mirui (wgpu) 桌面界面、OSD 编辑器、托盘、i18n、系统工具
│   └── aigo-pet/               # mirui 透明置顶桌宠窗口、拖拽记忆、状态动画与硬件气泡
└── apps/
    ├── aigo-cli/               # Phase 0/1 最小验证 CLI（探活/握手/亮度/旋转/推静态图/压测）
    └── aigo-rs/                # 正式桌面客户端入口（单实例锁、配置、日志、锁屏监听、自启）
```

### Release 编译优化配置建议

```toml
[profile.release]
opt-level = 3
lto = "thin"
codegen-units = 1
strip = true
panic = "abort"
```

---

## 5. 通信协议设计摘要（已实机抓包 100% 验证）

以下全部关键细节均已通过 **本机日志校验 + `index.jsc` 静态分析 + 2026-12-25 实机 USBPcap 抓包（4,002 个包 / 98 帧完整 JPEG 还原）** 验证完毕：

### 5.1 USB 设备描述符（实测 `0x1D6B:0x011D`）

- USB 2.0 High-Speed (`bcdUSB = 0x0200`)，最大电流 `250 mA`
- Interface 0：HID Class `0x03`，SubClass `0x00`，Protocol `0x00`
  - `EP 0x81` **IN**（Interrupt，`wMaxPacketSize = 1024`，`bInterval = 4`）
  - `EP 0x01` **OUT**（Interrupt，`wMaxPacketSize = 1024`，`bInterval = 1`）
- Windows `hidapi` 写入缓冲区固定为 **1025 字节**：`[0x00 (Report ID)] + [1024 bytes payload]`（Report ID 由 Windows HID 栈剥离，USB 线上实际发 1024 字节）。

### 5.2 控制面：`MessageFrame`（类 HTTP/1 文本指令）

```text
[0x5A] [total_length: u16 BE] [escaped(payload)] [checksum: u8] [0x5A]
```

- `total_length = len(unescaped_payload) + 5`（固定字段长度，不含转义膨胀）
- **转义规则**（仅作用于 `payload`，也可检查 `total_length`/`checksum` 是否需转义）：
  - `0x5A → 0x5B 0x01`
  - `0x5B → 0x5B 0x02`
- **校验和**（5/5 实测帧 100% 匹配）：
  - `checksum = ((total_length >> 8) + (total_length & 0xFF) + sum(unescaped_payload)) & 0xFF`
- **已验证指令**：
  - `POST conn 1` → 返回 JSON（`attribute`, `OS`, `productId`, `version`, `space`, `brightness`, `degree`, `sn`, `osdState`, `mode`, `logo`, `timeout`）
  - `POST power 1` + `{"event":"resume"}`（及对应 `suspend`/息屏事件）
  - `STATE all 1` + `{"heartbeat":1}`
  - `POST realtimeDisplay 1` + `{"enable":true|false}`
- **已确认枚举存在的全部命令**（共 18 个）：
  `conn`, `power`, `all`, `realtimeDisplay`, `brightness`, `rotate`, `mode`, `timeout`, `reboot`, `recovery`, `displayInSleep`, `sysinfoDisplay`, `config`, `waterBlockScreen`, `waterBlockScreenId`, `fanLCDSet`, `mediaDelete`, `snSet`。

### 5.3 数据面：`DataFrameTLV`（实机抓包 98/98 完整验证）

用于实时推送 `320×320` JPEG 帧（**无 `0x5A` 包裹、无转义、无校验和、无逐帧 ACK**，直接写入 1024 字节 Interrupt OUT）：

```text
偏移     长度    字段           说明
------   -----   ------------   ---------------------------------------------------
0x00     1       tag            0x5C（DataFrameTLV 起始标记）
0x01     2       length         u16 BE = 21 + chunk_len（满块时为 1021 = 0x03FD）
0x03     1       seq_sec        u8，实测与本机时钟秒数 0..59 完全一致（21:40:33->0x21）
0x04     2       total_blocks   u16 BE = ceil(jpeg_len / 1000)（如 19464B -> 20=0x0014）
0x06     2       block_index    u16 BE，从 0 到 total_blocks - 1
0x08     1       media_type     0x01（实时 JPEG 帧）
0x09     15      reserved       全 0x00
0x18     ≤1000   jpeg_chunk     原始 JPEG 字节流切片（SOI FF D8 ... EOI FF D9）
末尾     补齐    padding        补 0x00 至 1024 字节 HID 报告长度
```

实测基准性能（抓包 4.203 秒）：
- 重建帧数：**98 / 98 全部有效**（`SOF0 320×320 8-bit 3-channel`）
- 平均帧率：**23.08 FPS**
- 单帧体积：`19,389 ~ 20,536` 字节（均值 `19,950 B`，约 20~21 个 HID 包）
- 包间平均间隔：**0.25 ms**；帧间平均间隔：**38.38 ms**

> 注：非实时文件上传（`file Transport[1/2/3]`）以及 `brightness`/`rotate`/`timeout`/`displayInSleep` 的精确 JSON 字段名将在 Phase 1 对照原版操作抓一次控制包补齐并同步回开源仓库。

---

## 6. `mirui` 深度集成方案

### 6.1 `mirui` Feature 组合策略

- **桌面端主 UI（`aigo-ui`）**：`mirui` 开启 `["std", "wgpu", "sync", "persistence", "quad-aa"]`（如需音频提示可选 `cpal-audio`）。
- **无头渲染管线（`aigo-render`）**：使用 `App::headless(width, height)` + `SwRenderer` 软件光栅化（320×320 帧仅 `320×320×4 = 400 KB` 缓冲，单帧 CPU 渲染耗时通常 <2ms，且与主窗口预览 **100% 共享同一套 `#[compose]` / `#[model]` 组件树**）。
- **动态主题沙箱（进阶）**：接入仓库自带的 `mirvm` + `mircc`（`.mirx` 字节码模块），实现**无重编热替换主题与状态保存**。

### 6.2 双轨主题系统设计

1. **轨道 A：可视化 JSON OSD 主题（1:1 兼容原版体验）**
   - 用统一 `ThemeManifest` JSON 描述背景（纯色 / 图片 / GIF / MP4 + `cropSetting`）和 OSD 控件列表（文本、传感器数值、环形/条形仪表、时钟、图标、曲线图）。
   - `aigo-render` 将 `ThemeManifest` 动态挂载为 `mirui` 控件树；`aigo-ui` 提供拖拽式画布编辑器（支持选中、拖动、缩放、吸附辅助线、撤销/重做、实时推送预览、ZIP 导入/导出）。
2. **轨道 B：`mirvm` `.mirx` 插件主题（超越原版的核心亮点）**
   - 宿主通过 `#[mirui::native]` 暴露只读模型（`TelemetryModel`、`MediaInfoModel`、`NowPlayingModel`、`CustomSlotModel`）。
   - 用户/社区只需写几十行 `ui!` + `#[compose(export)]` 打包成 `.mirx` 放入 `%APPDATA%\aigo-rs\themes\` 即可**零重启热切换**（例如：音乐封面+动态歌词、AI Agent 任务进度提醒、网络延迟瀑布图、像素风小动画）。

### 6.3 字体与像素管线

- 内置轻量无衬线字体（Latin + 等宽数字 + 常用简体中文字形子集），同时支持枚举系统字体（Windows DirectWrite / `font-kit`）供编辑器选择。
- 避免每帧重复解码背景视频：视频/GIF 解码器输出共享纹理槽，叠加 OSD 层后由 `mirui` 统一合成；JPEG 编码优先选用 **`jpeg-encoder`**（纯 Rust，SIMD 加速，320×320 编码 <1ms）或 `mozjpeg-sys`。

### 6.4 带宽与刷新策略

- USB 2.0 High-Speed Interrupt OUT 理论带宽上限：`1024 B × 8000 microframes/s ≈ 8 MB/s`（实测 `bInterval = 1` 且 0.25ms/包下单帧 20 包耗时约 `5 ms`）。
- 动态自适应帧率：
  - **静态/仪表主题**：仅在数据变化或时钟跳秒时渲染并推帧（1~2 FPS，CPU 几乎为 0%）。
  - **动画/GIF/MP4/投屏模式**：目标 `24~30 FPS`，单帧超过 `35 KB` 时自动下调 JPEG quality（85 → 75 → 65）。

---

## 7. 开发环境搭建与分阶段实施路线（Phase 0 ~ Phase 6）

### 7.1 环境准备

当前机器尚未安装 Rust 工具链，开始编码前需执行：

1. 安装 **Visual Studio Build Tools（C++ 桌面开发工作负载）**（MSVC 链接器）。
2. 安装 **Rustup**（stable toolchain，x86_64-pc-windows-msvc）：
   ```powershell
   winget install Rustlang.Rustup
   rustup default stable
   ```
3. 校验环境：`rustc --version`、`cargo --version`。
4. 可选工具：若需要完整 MP4/录屏硬编解码支持，可安装 `ffmpeg`（或动态检测系统 PATH，缺失时仅降级视频转码功能，不阻塞主程序）。

### 7.2 分阶段实施计划

| 阶段 | 核心交付物 | 完成判据（Exit Criteria） |
| --- | --- | --- |
| **Phase 0：环境与首帧点亮** | 安装 Rust；初始化 Workspace；完成 `aigo-proto`（含 5 组实测帧 + 98 帧 TLV 单测）与 `aigo-cli` | 关闭原版 `AIGO.exe` 后，运行 `cargo run -p aigo-cli -- push-image test_320.jpg`，冰魄 R360 物理屏幕成功显示自定义图片 |
| **Phase 1：完整设备控制层** | 补抓控制指令（亮度、旋转、超时、休眠显示、重启、恢复、模式）；实现 `aigo-transport` 异步 I/O 线程、心跳、热插拔与断线重连 | `aigo-cli` 完整控制 R360 各项参数；拔插 USB 或锁屏/休眠唤醒后 3 秒内自动恢复通信 |
| **Phase 2：无头渲染 + 硬件监控** | `aigo-render` 接入 `mirui::App::headless(320, 320)` + `jpeg-encoder`；`aigo-telemetry` 接入 PDH/NVML/PresentMon/LHM 共享内存 | 冷头屏稳定流畅显示实时 CPU/GPU 温度、占用率、功耗、FPS 与时钟，常驻内存 `< 25 MB`、CPU `< 2%` |
| **Phase 3：桌面主程序 MVP** | `aigo-ui`（`wgpu`）：总览 `/`、屏幕控制 `/screen`、实时监控 `/system-info`、硬件详单 `/system-specification`、诊断 `/serial`、设置 `/setting`；托盘、自启、锁屏自动息屏、EN/简中/繁中 | 可**完全卸载/退出原版 `AIGO.exe`**，日常使用零回归 |
| **Phase 4：媒体与投屏引擎** | `aigo-media`：图片/GIF/MP4 导入裁剪、缩略图、素材库、设备文件分块上传/删除、DXGI 区域实时抓屏投屏、录屏保存、点阵/GIF 合成 | 320×320 MP4 循环背景叠加 OSD 稳定 ≥ 24 FPS；实时抓屏延迟 < 100 ms |
| **Phase 5：OSD 编辑器 + `mirvm` 主题** | 可视化拖拽 OSD 主题编辑器、字体选择、撤销重做、主题导入/导出、MCU 预设、**`mirvm` `.mirx` 插件热加载与示例主题** | 用户能拖拽创建/导出主题并一键应用，且能热加载 `.mirx` 动态主题不重启程序 |
| **Phase 6：生态完善与发布** | `aigo-pet` 透明置顶桌宠、`/meme` 表情包、`/wallpaper` 壁纸、音量/应用快捷启动、版本检查、NSIS/WiX 打包 | 完整 1:1 覆盖原版全部 12 路由；安装包 `< 15 MB`；通过 24h 稳定性烤机测试 |

---

## 8. 关键技术风险、对策与测试策略

### 8.1 风险与对策

| 风险点 | 影响 | 缓解对策 |
| --- | --- | --- |
| Windows HID 句柄独占 | 与原版 `AIGO.exe` 同时运行会打开失败 | 启动时检测 `AIGO.exe` 并友好提示关闭；使用清晰错误码 |
| 无内核驱动难以读取 CPU 核心温度/风扇 RPM | 部分主板传感器读不到 | 首期通过可选桥接 **LibreHardwareMonitor / HWiNFO 共享内存**（零自研驱动、零签名成本）；同时保留 NVML（N 卡原生温度/功耗/转速）与 PDH 兜底 |
| 其余控制命令 JSON 字段未逐一抓包 | `brightness` / `rotate` 等参数格式可能微调 | Phase 1 在原版 UI 上各点击一次，用现成 `tools/parse_usbpcap.py` 10 分钟内补齐全部字段并更新至开源协议库 |
| 其他 9 款 PID（含 RTOS `0x0136` 和大屏 ADB）差异 | 跨设备兼容性 | 传输层与分辨率配置表全数据驱动，社区基于开源协议库提交抓包即可扩展 |
| 高帧率视频解码导致 CPU 偏高 | 影响游戏体验 | 预转码到目标分辨率（320×320）+ 缓存循环关键帧 + 检测到全屏游戏时可配置自动降帧/暂停背景动画 |
| 锁屏/休眠唤醒后屏幕卡在黑屏或断连 | 日常体验缺陷 | 监听 `WM_WTSSESSION_CHANGE` 与 `WM_POWERBROADCAST`，恢复时重新执行 `conn → power resume → realtimeDisplay` |

### 8.2 测试策略

1. **协议层单元测试（`aigo-proto`）**：以本次实机捕获的 5 组 `MessageFrame` 和 98 帧 `DataFrameTLV` 样本作为黄金测试向量（Golden Vectors），保证编解码、转义、校验和与零拷贝边界 100% 回归通过。
2. **模拟设备测试（Mock Transport）**：实现内存 Mock USB HID 后端，自动化校验断线重连、背压丢旧帧、指令优先级抢占。
3. **无头渲染快照测试（`aigo-render`）**：利用 `mirui` 原生无头渲染能力输出 PPM/PNG 快照，校验多分辨率（`320×320`、`480×480`、`1480×720`、`1920×462`）与四种旋转角度的布局正确性。
4. **24 小时稳定性与内存泄漏验收**：连续运行监控主题与 MP4 视频推流主题各 24 小时，验证 RSS 内存曲线平稳、无句柄泄漏、无掉帧冻结。

---

## 9. 附录：实测协议参考资源

- 开源协议仓库：`https://github.com/PushTracer/byyeetek-aigo-protocol`
- 参考编解码校验工具：`byyeetek-aigo-protocol/tools/verify_frame.py`
- USBPcap 解析工具：`byyeetek-aigo-protocol/tools/parse_usbpcap.py`
- 交互式双语协议查询网站：`byyeetek-aigo-protocol/docs/index.html`（上线后为 `https://pushtracer.github.io/byyeetek-aigo-protocol/`）
