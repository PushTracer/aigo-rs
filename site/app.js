(function () {
  "use strict";

  const I18N = {
    zh: {
      __title: "AIGO-RS — 爱国者冰魄 R360 / Byyeetek 水冷屏开源轻量控制软件 (Rust + mirui)",
      __desc: "AIGO-RS 是基于纯 Rust + mirui 0.65 打造的爱国者冰魄 R360 与 Byyeetek USB 水冷屏开源原生控制软件。主程序仅约 12.1 MiB，支持 4K HiDPI 界面、10–30 FPS 原生视频循环、29 项只读硬件监控、自由排版与 .mirx 动态主题、关机睡眠自动息屏，硬拦截刷机模式。",
      "nav.overview": "概览",
      "nav.features": "特性",
      "nav.gallery": "界面",
      "nav.compare": "对比",
      "nav.devices": "兼容设备",
      "nav.faq": "常见问题",
      "nav.download": "下载 v1.2.3",
      "hero.eyebrow": "AIGO-RS v1.2.3 · 开源原生水冷屏控制中心",
      "hero.title1": "500 MB 缩至 12 MB。",
      "hero.title2": "水冷屏，本该如此轻盈。",
      "hero.subtitle": "基于纯 Rust 与 <code>mirui 0.65</code> / <code>mirvm 0.65</code> 从零打造的爱国者冰魄 R360 与 Byyeetek USB 水冷屏替代方案。4K HiDPI 锐利界面、五档原生视频循环、29 项只读硬件监控，关机睡眠自动息屏。",
      "hero.ctaPrimary": "免费下载 v1.2.3",
      "hero.ctaSecondary": "浏览 GitHub 源码",
      "hero.meta": "Windows 10/11 x64 · 6.4 MB 绿色便携包 · MIT / Apache-2.0 · 含 SHA-256 校验",
      "hero.tabTelemetry": "实时监控表盘",
      "hero.tabMirx": ".mirx 动态模块",
      "hero.captionTelemetry": "实机渲染 320×320 抗锯齿仪表盘 · Segoe UI + mirui 0.65 矢量弧表",
      "hero.captionMirx": "mirvm 0.65 沙箱执行 .mirx 动态模块 · 平滑 TrueType 文字叠加",
      "metrics.m1": "主程序体积 · 较 500+ MB 原版缩减 97%",
      "metrics.m2": "五档自选帧率 · PTS 1.0× 实时同步",
      "metrics.v3": "0 轮询",
      "metrics.m3": "最小化释放 4K 缓冲 · 按需采集传感器",
      "metrics.v4": "100% 只读",
      "metrics.m4": "硬拦截刷机模式 · 绝不写入风扇调速",
      "features.eyebrow": "重新设计",
      "features.title": "每一帧，都为轻快与克制而生。",
      "features.desc": "抛开沉重的浏览器壳，从 USB 协议、视频解码到桌面绘制全部原生重写。",
      "features.c1.kicker": "媒体引擎",
      "features.c1.title": "原生视频循环与手势裁剪",
      "features.c1.text": "直接调用 Windows Media Foundation 无缝循环解码 MP4、MOV、MKV、AVI、WMV、GIF 与静态图片，无需额外安装 FFmpeg。支持 10 / 15 / 20 / 24 / 30 FPS 五档自选、PTS 1.0× 实时同步、鼠标拖拽平移与滚轮缩放，配合后台首帧解码与按处理器能力启用的 JPEG 编码加速。",
      "features.c1.chip2": "零 FFmpeg 依赖",
      "features.c1.chip3": "拖拽 / 滚轮缩放",
      "features.c1.chip4": "分类素材库",
      "features.c2.kicker": "视觉体验",
      "features.c2.title": "4K HiDPI 黑曜石原生界面",
      "features.c2.text": "<code>mirui 0.65</code> 直出 4K RGBA8888 物理像素，搭配 <code>ab_glyph</code> 平滑抗锯齿 TrueType 字体。拒绝发糊与像素风，最小化至系统托盘后自动释放 4K 帧缓冲。",
      "features.c3.kicker": "电源管理",
      "features.c3.title": "关机、睡眠与锁屏自动息屏",
      "features.c3.text": "接管 <code>WM_QUERYENDSESSION</code>、<code>WM_ENDSESSION</code>、<code>PBT_APMSUSPEND</code> 与锁屏事件，同步暂停推流并发送息屏序列，告别关机后冷头持续循环出厂 Logo。",
      "features.c4.kicker": "双轨主题引擎",
      "features.c4.title": "自由排版工作室与 .mirx 动态沙箱",
      "features.c4.text": "轨道 A 提供拖拽排版、宽屏比例保持、最高 8 倍画布缩放、三语指标搜索、组件告警与便携主题包；轨道 B 完整集成 <code>mirvm 0.65</code> 沙箱引擎，支持只读 <code>\"aigo\"</code> API、100,000 fuel 限制、原子热重载与故障自动隔离回退。",
      "features.c4.chip1": "8× 编辑缩放",
      "features.c4.chip2": "7 套 TrueType 字体",
      "features.c4.chip3": "温度告警 40–115 °C",
      "features.c4.chip4": ".mirx 热重载",
      "features.c5.kicker": "硬件遥测",
      "features.c5.title": "29 项只读监控与多源优选",
      "features.c5.text": "直连 <code>nvml.dll</code> 与 Win32 只读 API，支持 HWiNFO64、AIDA64、MSI Afterburner、LibreHardwareMonitor 共享内存桥接；9 项指标可逐项指定首选来源并在失效时自动回退。",
      "features.c6.kicker": "安全与自动化",
      "features.c6.title": "双层硬拦截与自动场景",
      "features.c6.text": "协议与传输层双重屏蔽 Bootloader <code>0x33C3:0x6677</code>，所有传感器严格只读。支持自动场景轮播（默认关闭）及零遥测可选 GitHub 更新检查。",
      "gallery.eyebrow": "界面一览",
      "gallery.title": "4K 原生渲染，每一个像素都清晰锐利。",
      "gallery.desc": "以下是 AIGO-RS 桌面控制中心的 2× HiDPI 实拍截图。",
      "gallery.t1": "冷头总览",
      "gallery.t2": "画面裁剪与帧率",
      "gallery.t3": "自由排版工作室",
      "gallery.t4": "CPU 与内存诊断",
      "gallery.c1": "冷头总览 — 一眼掌握设备连接、亮度、旋转、电源策略与实时预览画面。",
      "compare.eyebrow": "规格对比",
      "compare.title": "轻到看不见，强到刚刚好。",
      "compare.desc": "与原版 AIGO v1.5.6 官方控制软件的核心指标对照。",
      "compare.colMetric": "对比项目",
      "compare.colOfficial": "原版 AIGO v1.5.6",
      "compare.colOurs": "AIGO-RS v1.2.3",
      "compare.r1.k": "技术架构",
      "compare.r1.a": "Electron 25 + Chromium 114 + OpenCV + FFmpeg",
      "compare.r1.b": "纯 Rust + mirui 0.65 + mirvm 0.65",
      "compare.r2.k": "主程序体积",
      "compare.r2.a": "500+ MB",
      "compare.r2.b": "~12.1 MiB（压缩包 6.4 MB）",
      "compare.r3.k": "视频推流帧率",
      "compare.r3.a": "23.08 FPS（离屏截图）",
      "compare.r3.b": "10 / 15 / 20 / 24 / 30 FPS 自选（PTS 实时同步）",
      "compare.r4.k": "桌面 4K 清晰度",
      "compare.r4.a": "网页缩放易发糊、高内存",
      "compare.r4.b": "直出 4K HiDPI + 平滑抗锯齿 TrueType",
      "compare.r5.k": "后台节能策略",
      "compare.r5.a": "持续全量轮询",
      "compare.r5.b": "释放 4K 缓冲 + TelemetryMask 按需采集（纯画面 0 轮询）",
      "compare.r6.k": "主题与扩展能力",
      "compare.r6.a": "固定模板",
      "compare.r6.b": "自由排版 JSON 工作室 + 沙箱化 .mirx 热重载",
      "compare.r7.k": "关机 / 睡眠息屏",
      "compare.r7.a": "常遇关机循环出厂 Logo",
      "compare.r7.b": "接管系统电源与锁屏事件，同步发送息屏序列",
      "compare.r8.k": "硬件安全与许可",
      "compare.r8.a": "闭源商业软件",
      "compare.r8.b": "硬拦截 0x33C3:0x6677 · 只读传感器 · MIT / Apache-2.0",
      "compare.footnote": "注：v1.2.1 起以合成 H.264 与模拟 HID 验证五档播放；1088×1088 单帧 ~9.6 ms 与 ~4.5 ms USB 时延来自历史实机记录（冰魄 R360）。",
      "devices.eyebrow": "兼容与安全",
      "devices.title": "为爱国者冰魄 R360 验证，为同系设备而生。",
      "devices.verified": "实机完全验证",
      "devices.r360Title": "爱国者冰魄 R360 · 320×320",
      "devices.r360Desc": "项目代号 <code>C03P05S0273</code> · 嵌入式 Linux <code>V1.2.7</code> · 实时推流、亮度、旋转、电源控制与关机息屏均已验证。",
      "safety.title": "不可妥协的硬件安全红线",
      "safety.desc": "协议层（<code>aigo-proto</code>）与传输层（<code>aigo-transport</code>）双重硬拦截固件刷写 Bootloader（<strong>VID 0x33C3 / PID 0x6677</strong>），绝不向其发送任何数据包。所有 CPU / GPU / 水泵 / 风扇传感器接口严格只读，绝不写入 Super-IO、MSR 或风扇控制器；默认自动更新检查仅按需访问 GitHub Releases，不发送设备标识、传感器、路径或画面。",
      "start.title": "三步上手，绿色免安装",
      "start.s1.t": "退出原版 AIGO.exe",
      "start.s1.d": "Windows HID 句柄为独占模式，运行前请先从系统托盘退出旧版与原版 AIGO.exe。",
      "start.s2.t": "解压便携压缩包",
      "start.s2.d": "下载 6.4 MB 的 Windows x64 压缩包，完整解压到任意新目录（升级前建议备份设置与主题）。",
      "start.s3.t": "运行 aigo-rs.exe",
      "start.s3.d": "双击启动控制台，即可使用托盘、开机自启（--minimized）以及锁屏/关机自动息屏。",
      "cli.code": ".\\aigo-cli.exe list             # 列出兼容设备\n.\\aigo-cli.exe probe            # 探活与固件信息\n.\\aigo-cli.exe brightness 80    # 调整屏幕亮度\n.\\aigo-cli.exe rotate 270       # 旋转画面方向",
      "faq.eyebrow": "常见问题",
      "faq.title": "你想知道的，都在这里。",
      "faq.q1": "原版 AIGO.exe 占内存且 4K 屏发糊，AIGO-RS 改善了什么？",
      "faq.a1": "AIGO-RS 使用纯 Rust 与 mirui 0.65 原生渲染，主程序约 12.1 MiB（压缩包 6.4 MB），取代 500+ MB 的 Electron 套件。桌面界面直出 4K HiDPI RGBA8888 像素，搭配平滑 TrueType 字体，并在最小化至托盘时自动释放 4K 帧缓冲与按需停用不需要的传感器轮询。",
      "faq.q2": "关机或睡眠后冷头还在循环出厂 Logo 怎么办？",
      "faq.a2": "AIGO-RS 通过隐藏顶层窗口接管 Windows WM_QUERYENDSESSION、WM_ENDSESSION、PBT_APMSUSPEND 及锁屏事件，同步暂停推流并发送 realtimeDisplay(false)、displayInSleep 与 power(suspend) 息屏序列，告别关机后持续循环 Logo 动画。如主板开启关机 USB 常供电，建议配合关闭休眠保持显示并开启 BIOS ErP。",
      "faq.q3": "如何显示 CPU 温度和水泵转速？会改写硬件参数吗？",
      "faq.a3": "NVIDIA 显卡通过 nvml.dll 直接读取，CPU 占用、内存、磁盘、网络通过 Win32 只读 API 获取。若需补充 CPU 温度、功耗或水泵转速，只需开启 HWiNFO64、AIDA64、MSI Afterburner 或 LibreHardwareMonitor 共享内存，软件即可只读桥接，并在硬件监控面板为 9 项指标逐项选择首选来源。绝不写入 Super-IO、MSR 或风扇控制器。",
      "faq.q4": "AIGO-RS 会不会误刷固件或损坏水冷？",
      "faq.a4": "不会。软件在协议层与传输层双重硬拦截固件刷写 Bootloader（VID 0x33C3 / PID 0x6677），绝不向其打开或发送任何数据包；所有传感器与风扇接口严格只读；不自动执行 reboot、recovery、snSet 或 mediaDelete。",
      "faq.q5": "播放 MP4 等视频需要自己安装 FFmpeg 吗？",
      "faq.a5": "不需要。AIGO-RS 直接调用 Windows 原生 Media Foundation 无缝循环解码 MP4、MOV、MKV、AVI、WMV 以及 GIF 和静态图片，支持 10 / 15 / 20 / 24 / 30 FPS 五档自选、PTS 1.0× 实时同步、鼠标拖拽平移和滚轮无级缩放。",
      "faq.q6": "支持哪些型号？如何升级或回退版本？",
      "faq.a6": "目前已在爱国者冰魄 R360（VID 0x1D6B / PID 0x011D，320×320，固件 V1.2.7）实机完整验证，设备表同时收录 0x0103 至 0x0172 共 10 个同系 PID。软件为绿色便携包，升级前建议备份配置与主题，退出旧版及原版 AIGO.exe，解压到新目录运行即可；如需回退到 v1.2.2，解压对应版本并搭配匹配配置与动态模块。",
      "cta.title": "现在就让水冷屏轻盈起来。",
      "cta.desc": "免费、开源、无广告、绿色免安装。专为 Windows 10 / 11 x64 打造。",
      "cta.primary": "下载 Windows x64 便携包 (v1.2.3)",
      "cta.sha": "SHA-256 校验",
      "footer.note": "AIGO-RS 与爱国者（AIGO）/ Byyeetek 官方无隶属关系。本项目为社区开源替代软件，基于 MIT / Apache-2.0 双许可协议发布。",
      "footer.protocol": "协议逆向仓库",
      "footer.agents": "AI 开发指南",
      "footer.changelog": "更新日志"
    },
    en: {
      __title: "AIGO-RS — Lightweight Open-Source Control Center for AIGO Bingpo R360 / Byyeetek AIO LCDs",
      __desc: "AIGO-RS is a native Rust + mirui 0.65 control center for AIGO Bingpo R360 and Byyeetek USB AIO LCD displays. ~12.1 MiB binary, 4K HiDPI UI, 10–30 FPS native video looping, 29 read-only sensors, Theme Studio & .mirx hot-reload, auto screen-off on shutdown.",
      "nav.overview": "Overview",
      "nav.features": "Features",
      "nav.gallery": "Interface",
      "nav.compare": "Compare",
      "nav.devices": "Devices",
      "nav.faq": "FAQ",
      "nav.download": "Download v1.2.3",
      "hero.eyebrow": "AIGO-RS v1.2.3 · Open-Source Native AIO LCD Control Center",
      "hero.title1": "From 500 MB to 12 MB.",
      "hero.title2": "AIO LCDs, effortlessly light.",
      "hero.subtitle": "Built from scratch in pure Rust with <code>mirui 0.65</code> / <code>mirvm 0.65</code> as a native replacement for AIGO Bingpo R360 and Byyeetek USB AIO screens. Crisp 4K HiDPI UI, 5-tier video looping, 29 read-only metrics, and auto screen-off on shutdown.",
      "hero.ctaPrimary": "Download v1.2.3 Free",
      "hero.ctaSecondary": "View on GitHub",
      "hero.meta": "Windows 10/11 x64 · 6.4 MB Portable ZIP · MIT / Apache-2.0 · SHA-256 Verified",
      "hero.tabTelemetry": "Live Telemetry",
      "hero.tabMirx": ".mirx Module",
      "hero.captionTelemetry": "Hardware-rendered 320×320 anti-aliased dashboard · Segoe UI + mirui 0.65 arcs",
      "hero.captionMirx": "Sandboxed mirvm 0.65 .mirx module · Smooth TrueType overlay",
      "metrics.m1": "Binary size · 97% smaller than 500+ MB Electron app",
      "metrics.m2": "5 selectable frame rates · Real-time PTS 1.0× sync",
      "metrics.v3": "0 Polling",
      "metrics.m3": "Frees 4K framebuffer in tray · On-demand sensors",
      "metrics.v4": "100% Read-Only",
      "metrics.m4": "Bootloader hard-blocked · Never writes fan curves",
      "features.eyebrow": "Reimagined",
      "features.title": "Every frame crafted for speed and restraint.",
      "features.desc": "No bloated browser shell—rebuilt natively from USB HID protocol and video decoding to desktop UI.",
      "features.c1.kicker": "Media Engine",
      "features.c1.title": "Native Video Loop & Gesture Crop",
      "features.c1.text": "Seamless looping via Windows Media Foundation for MP4, MOV, MKV, AVI, WMV, GIF, and images—zero FFmpeg required. Pick 10 / 15 / 20 / 24 / 30 FPS with PTS 1.0× sync, drag-to-pan, scroll-to-zoom, background first-frame decode, and CPU-dispatched JPEG encoding.",
      "features.c1.chip2": "Zero FFmpeg",
      "features.c1.chip3": "Drag & Zoom",
      "features.c1.chip4": "Media Library",
      "features.c2.kicker": "Visual Fidelity",
      "features.c2.title": "4K HiDPI Obsidian Native UI",
      "features.c2.text": "<code>mirui 0.65</code> renders native 4K RGBA8888 pixels with smooth anti-aliased <code>ab_glyph</code> TrueType typography. No blurry web scaling or pixel art—releases its 4K framebuffer when minimized to tray.",
      "features.c3.kicker": "Power Management",
      "features.c3.title": "Auto Screen-Off on Shutdown & Sleep",
      "features.c3.text": "Handles <code>WM_QUERYENDSESSION</code>, <code>WM_ENDSESSION</code>, <code>PBT_APMSUSPEND</code>, and lock-screen events, pausing streaming and sending the suspend sequence so the factory logo never loops after shutdown.",
      "features.c4.kicker": "Dual-Track Themes",
      "features.c4.title": "Theme Studio & .mirx Sandbox",
      "features.c4.text": "Track A offers drag-and-drop JSON layout, wide canvas aspect preservation, up to 8× editor zoom, trilingual search, alerts, and portable packages. Track B embeds sandboxed <code>mirvm 0.65</code> with read-only <code>\"aigo\"</code> API, 100k fuel cap, atomic hot-reload, and fault fallback.",
      "features.c4.chip1": "8× Studio Zoom",
      "features.c4.chip2": "7 TrueType Fonts",
      "features.c4.chip3": "Temp Alert 40–115 °C",
      "features.c4.chip4": ".mirx Hot-Reload",
      "features.c5.kicker": "Telemetry",
      "features.c5.title": "29 Read-Only Metrics & Source Picker",
      "features.c5.text": "Direct <code>nvml.dll</code> and Win32 APIs plus read-only shared memory bridges for HWiNFO64, AIDA64, MSI Afterburner, and LibreHardwareMonitor. Choose preferred sources per metric across 9 readings with automatic fallback.",
      "features.c6.kicker": "Safety & Automation",
      "features.c6.title": "Hard Safety Guards & Auto Scenes",
      "features.c6.text": "Dual-layer block on bootloader <code>0x33C3:0x6677</code> with strictly read-only sensors. Includes optional automatic scene playlists (off by default) and zero-telemetry update checks.",
      "gallery.eyebrow": "Interface",
      "gallery.title": "Native 4K rendering. Sharp in every pixel.",
      "gallery.desc": "Real 2× HiDPI captures from the AIGO-RS desktop control center.",
      "gallery.t1": "Overview",
      "gallery.t2": "Media & FPS",
      "gallery.t3": "Theme Studio",
      "gallery.t4": "CPU & Memory",
      "gallery.c1": "Overview — Connection status, brightness, rotation, power policy, and live preview at a glance.",
      "compare.eyebrow": "Comparison",
      "compare.title": "Light enough to forget. Strong enough to enjoy.",
      "compare.desc": "Side-by-side comparison against the official AIGO v1.5.6 client.",
      "compare.colMetric": "Specification",
      "compare.colOfficial": "Official AIGO v1.5.6",
      "compare.colOurs": "AIGO-RS v1.2.3",
      "compare.r1.k": "Tech Stack",
      "compare.r1.a": "Electron 25 + Chromium 114 + OpenCV + FFmpeg",
      "compare.r1.b": "Pure Rust + mirui 0.65 + mirvm 0.65",
      "compare.r2.k": "Binary Size",
      "compare.r2.a": "500+ MB",
      "compare.r2.b": "~12.1 MiB (6.4 MB ZIP)",
      "compare.r3.k": "Video Frame Rate",
      "compare.r3.a": "23.08 FPS (offscreen screenshot)",
      "compare.r3.b": "10 / 15 / 20 / 24 / 30 FPS (PTS 1.0× sync)",
      "compare.r4.k": "4K Sharpness",
      "compare.r4.a": "Blurry web scaling, high RAM",
      "compare.r4.b": "Native 4K HiDPI + anti-aliased TrueType",
      "compare.r5.k": "Background Power",
      "compare.r5.a": "Continuous full polling",
      "compare.r5.b": "Releases 4K buffer + TelemetryMask (0 polling on pure video)",
      "compare.r6.k": "Customization",
      "compare.r6.a": "Fixed templates",
      "compare.r6.b": "Drag-and-drop JSON Studio + sandboxed .mirx hot-reload",
      "compare.r7.k": "Shutdown / Sleep",
      "compare.r7.a": "Factory logo often keeps looping",
      "compare.r7.b": "Hooks OS power & lock events for sync screen-off",
      "compare.r8.k": "Safety & License",
      "compare.r8.a": "Closed-source",
      "compare.r8.b": "Blocks 0x33C3:0x6677 · Read-only sensors · MIT / Apache-2.0",
      "compare.footnote": "Note: Since v1.2.1, all five playback rates are verified with synthetic H.264 & mock HID. The ~9.6 ms (1088×1088) and ~4.5 ms USB figures are historical R360 hardware records.",
      "devices.eyebrow": "Compatibility & Safety",
      "devices.title": "Verified on Bingpo R360. Built for the family.",
      "devices.verified": "Hardware Verified",
      "devices.r360Title": "AIGO Bingpo R360 · 320×320",
      "devices.r360Desc": "Codename <code>C03P05S0273</code> · Embedded Linux <code>V1.2.7</code> · Live streaming, brightness, rotation, power control, and shutdown screen-off verified on real hardware.",
      "safety.title": "Non-Negotiable Hardware Safety",
      "safety.desc": "Both <code>aigo-proto</code> and <code>aigo-transport</code> hard-block firmware flashing bootloader <strong>VID 0x33C3 / PID 0x6677</strong>. All CPU, GPU, pump, and fan APIs are strictly read-only—never writing to Super-IO, MSR, or fan controllers. Optional update checks contact GitHub Releases only with zero device IDs, telemetry, paths, or screen data.",
      "start.title": "Three steps. Zero installer.",
      "start.s1.t": "Exit official AIGO.exe",
      "start.s1.d": "Windows HID handles are exclusive. Close the previous tray instance and AIGO.exe before launching.",
      "start.s2.t": "Extract portable ZIP",
      "start.s2.d": "Download the 6.4 MB Windows x64 archive and extract it to a new directory (back up settings first when upgrading).",
      "start.s3.t": "Launch aigo-rs.exe",
      "start.s3.d": "Start the desktop console with system tray, optional autostart (--minimized), and auto screen-off.",
      "cli.code": ".\\aigo-cli.exe list             # List compatible devices\n.\\aigo-cli.exe probe            # Probe device & firmware info\n.\\aigo-cli.exe brightness 80    # Set screen brightness\n.\\aigo-cli.exe rotate 270       # Rotate display orientation",
      "faq.eyebrow": "FAQ",
      "faq.title": "Answers to common questions.",
      "faq.q1": "What does AIGO-RS improve over the official AIGO.exe?",
      "faq.a1": "Built with pure Rust and mirui 0.65, AIGO-RS trims a 500+ MB Electron bundle down to ~12.1 MiB (6.4 MB ZIP). It renders crisp native 4K HiDPI pixels with smooth TrueType fonts, frees its 4K framebuffer in the tray, and stops polling unused sensors when minimized.",
      "faq.q2": "How does it stop the factory logo from looping after shutdown?",
      "faq.a2": "A hidden top-level window handles Windows WM_QUERYENDSESSION, WM_ENDSESSION, PBT_APMSUSPEND, and lock events, pausing streaming and sending realtimeDisplay(false), displayInSleep, and power(suspend) synchronously. If your motherboard keeps USB powered while off, pair this with disabling Keep-On-In-Sleep and enabling BIOS ErP.",
      "faq.q3": "How do CPU temperature and pump RPM work without writing hardware registers?",
      "faq.a3": "NVIDIA GPUs use nvml.dll and OS metrics use read-only Win32 APIs. For CPU temperature, power, or pump RPM, enable shared memory in HWiNFO64, AIDA64, MSI Afterburner, or LibreHardwareMonitor. You can pick preferred sources per metric across 9 readings—zero writes to Super-IO, MSR, or fan controllers.",
      "faq.q4": "Can AIGO-RS brick my cooler or flash firmware by accident?",
      "faq.a4": "No. Bootloader VID 0x33C3 / PID 0x6677 is hard-blocked in both the protocol and transport layers. Sensors and fan controllers are strictly read-only, and commands like reboot, recovery, snSet, and mediaDelete are never run automatically.",
      "faq.q5": "Do I need to install FFmpeg to play MP4 videos?",
      "faq.a5": "No. AIGO-RS uses Windows Media Foundation natively for seamless looping of MP4, MOV, MKV, AVI, WMV, GIF, and static images, with 10 / 15 / 20 / 24 / 30 FPS selection, PTS 1.0× sync, drag-to-pan, and scroll-to-zoom.",
      "faq.q6": "Which models are supported and how do I upgrade or roll back?",
      "faq.a6": "The AIGO Bingpo R360 (VID 0x1D6B / PID 0x011D, 320×320, V1.2.7) is fully hardware-verified, with 10 sibling PIDs (0x0103–0x0172) in the device table. Because it is portable, back up settings and themes, exit the old version and AIGO.exe, and extract the new archive to a fresh folder. Roll back to v1.2.2 by restoring its matching config and modules.",
      "cta.title": "Make your AIO LCD feel effortless.",
      "cta.desc": "Free, open-source, ad-free, and portable. Built for Windows 10 / 11 x64.",
      "cta.primary": "Download Windows x64 ZIP (v1.2.3)",
      "cta.sha": "SHA-256 Checksum",
      "footer.note": "AIGO-RS is an independent community open-source project and is not affiliated with AIGO or Byyeetek. Dual-licensed under MIT / Apache-2.0.",
      "footer.protocol": "Protocol Repo",
      "footer.agents": "AI Dev Guide",
      "footer.changelog": "Changelog"
    }
  };

  let currentLang = "zh";

  function detectInitialLang() {
    try {
      const params = new URLSearchParams(window.location.search);
      const q = (params.get("lang") || "").toLowerCase();
      if (q === "en" || q === "zh") return q;
      const saved = localStorage.getItem("aigo-rs-lang");
      if (saved === "en" || saved === "zh") return saved;
    } catch (_) {
      // ignore storage errors
    }
    return "zh";
  }

  function applyLang(lang) {
    currentLang = lang === "en" ? "en" : "zh";
    const dict = I18N[currentLang];
    document.documentElement.lang = currentLang === "en" ? "en" : "zh-CN";
    document.title = dict.__title;
    const descMeta = document.querySelector('meta[name="description"]');
    if (descMeta) descMeta.setAttribute("content", dict.__desc);

    document.querySelectorAll("[data-i18n]").forEach((el) => {
      const key = el.getAttribute("data-i18n");
      if (key && dict[key] !== undefined) {
        el.innerHTML = dict[key];
      }
    });

    // Sync active hero caption & gallery caption
    const activeHero = document.querySelector(".pump-showcase .seg-btn.is-active");
    const heroCap = document.getElementById("hero-screen-caption");
    const heroImg = document.getElementById("hero-screen-img");
    if (activeHero && heroCap && heroImg) {
      const isMirx = activeHero.getAttribute("data-screen").includes("mirx");
      heroCap.textContent = isMirx ? dict["hero.captionMirx"] : dict["hero.captionTelemetry"];
      heroImg.alt = activeHero.getAttribute(currentLang === "en" ? "data-alt-en" : "data-alt-zh") || heroImg.alt;
    }

    const activeGallery = document.querySelector(".gallery-tabs .seg-btn.is-active");
    const galleryCap = document.getElementById("gallery-caption");
    const galleryImg = document.getElementById("gallery-img");
    if (activeGallery && galleryCap && galleryImg) {
      const cap = activeGallery.getAttribute(currentLang === "en" ? "data-caption-en" : "data-caption-zh");
      if (cap) {
        galleryCap.textContent = cap;
        galleryImg.alt = cap;
      }
    }

    try {
      localStorage.setItem("aigo-rs-lang", currentLang);
    } catch (_) {
      // ignore storage errors
    }
  }

  // Hero cold-head screen switcher
  function initHeroSwitcher() {
    const img = document.getElementById("hero-screen-img");
    const cap = document.getElementById("hero-screen-caption");
    const buttons = document.querySelectorAll(".pump-showcase .seg-btn");
    if (!img || !cap || !buttons.length) return;

    buttons.forEach((btn) => {
      btn.addEventListener("click", () => {
        buttons.forEach((b) => {
          b.classList.remove("is-active");
          b.setAttribute("aria-selected", "false");
        });
        btn.classList.add("is-active");
        btn.setAttribute("aria-selected", "true");
        const src = btn.getAttribute("data-screen");
        const isMirx = src.includes("mirx");
        img.style.opacity = "0.25";
        window.setTimeout(() => {
          img.src = src;
          img.alt = btn.getAttribute(currentLang === "en" ? "data-alt-en" : "data-alt-zh") || "";
          cap.textContent = isMirx ? I18N[currentLang]["hero.captionMirx"] : I18N[currentLang]["hero.captionTelemetry"];
          img.style.opacity = "1";
        }, 110);
      });
    });
  }

  // Gallery tab switcher
  function initGallery() {
    const img = document.getElementById("gallery-img");
    const cap = document.getElementById("gallery-caption");
    const buttons = document.querySelectorAll(".gallery-tabs .seg-btn");
    if (!img || !cap || !buttons.length) return;

    buttons.forEach((btn) => {
      btn.addEventListener("click", () => {
        buttons.forEach((b) => {
          b.classList.remove("is-active");
          b.setAttribute("aria-selected", "false");
        });
        btn.classList.add("is-active");
        btn.setAttribute("aria-selected", "true");
        const src = btn.getAttribute("data-img");
        const text = btn.getAttribute(currentLang === "en" ? "data-caption-en" : "data-caption-zh") || "";
        img.style.opacity = "0.25";
        window.setTimeout(() => {
          img.src = src;
          img.alt = text;
          cap.textContent = text;
          img.style.opacity = "1";
        }, 110);
      });
    });
  }

  // Scroll reveal (safe opt-in: always reveals visible/above-fold immediately)
  function initReveal() {
    const items = document.querySelectorAll(".reveal");
    if (!items.length || !("IntersectionObserver" in window)) return;
    if (window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;

    document.documentElement.classList.add("js-anim");

    const observer = new IntersectionObserver(
      (entries, obs) => {
        entries.forEach((entry) => {
          if (entry.isIntersecting || entry.boundingClientRect.top < window.innerHeight) {
            entry.target.classList.add("is-visible");
            obs.unobserve(entry.target);
          }
        });
      },
      { threshold: 0.08, rootMargin: "0px 0px -40px 0px" }
    );

    items.forEach((el) => {
      if (el.getBoundingClientRect().top < window.innerHeight * 0.95) {
        el.classList.add("is-visible");
      } else {
        observer.observe(el);
      }
    });
  }

  document.addEventListener("DOMContentLoaded", () => {
    initHeroSwitcher();
    initGallery();
    initReveal();

    const initial = detectInitialLang();
    if (initial !== "zh") {
      applyLang(initial);
    }

    const langBtn = document.getElementById("lang-toggle");
    if (langBtn) {
      langBtn.addEventListener("click", () => {
        applyLang(currentLang === "zh" ? "en" : "zh");
      });
    }
  });
})();
