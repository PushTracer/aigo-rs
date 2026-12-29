# 更新日志

**简体中文** · [English](CHANGELOG.en.md)

**AIGO-RS** 的重要变更记录如下。

## [1.2.2] - 2026-12-29

本次发布包含下方 v1.2.0 和 v1.2.1 的全部候选版改动。升级到 mirui / mirvm 0.65.0 后，旧 ABI 的第三方动态主题需要重新编译。自动检查更新默认开启，可在「系统与诊断 → 偏好设置」关闭。

- 轮播文件的可读性和解码检查移到后台。新规则独立计时，亮度单独变化时继续播放。切换期间仅保留一份原画面和编辑状态，退出自动场景时直接恢复。
- 热键只响应成功注册的组合，退出时仅注销持有项。锁屏和睡眠使排队的旧快捷操作失效。Explorer 重建托盘后重新添加图标，失败时保留主窗口入口。
- 动态主题先试绘首个响应帧，拒绝无组合入口、图片超限及过长文字，保留旧运行时。
- 新增隔离协调器启动与重启回归、场景恢复测试。真实遥测测试改为显式启用。详见[验证记录](docs/VALIDATION_0.65.md)。

## [1.2.1] 本地候选版 · 2026-12-29

- 工作室按比例显示不同尺寸的画布，滚轮可放大至 8 倍。选框、辅助线和局部刷新限制在画面内。补齐三语保存状态和长标签省略。
- 动态模块文件消失、无可达出口或触发内存预算错误时保留旧画面。更新缓存损坏后保留原始字节再重建，关闭检查或退出后丢弃迟到的响应。
- 修复临时文件冲突、保存重试状态、调整温度告警后沿用旧采样的问题。预览导出改为同目录原子替换。
- 抓屏复用 RGB 缓冲，修正 GDI 位图选择与释放顺序。默认测试改用合成画面。新增可重复的 GIF、FFmpeg、MF 与模拟 HID 回归。
- 自动检查桌面更新默认开启，可在「系统与诊断 → 偏好设置」关闭。未发布，实机验证范围见[验证记录](docs/VALIDATION_0.65.md)。

## [1.2.0] 本地候选版 · 2026-12-29

- 修复 H.264 关键帧附近的重复画面和循环漂移。使用连续时间轴，按样本时长选帧。
- 手动选取和场景轮播共用后台解码。GIF 支持局部帧、透明叠加和恢复前帧，切换文件可取消后备解码。
- 设置和活动主题只保留最新待写快照，避免慢磁盘阻塞渲染。显式另存独立排队。
- 硬件监控新增三语来源页，支持按指标切换和按硬件编号绑定 HWiNFO 同名读数。

- 升级到 mirui / mirvm 0.65.0，重建随附主题。旧 ABI 模块需重新编译。
- 加入默认开启、可关闭的 GitHub 稳定版检查，支持手动查询，无自动安装或固件操作。
- 增加连接代次、重连设置同步、配置备份、主题切换回滚与素材索引后台处理。
- 新增分组排版、组合卡片、受限 SVG、温度画面告警、主题包、可选热键和本地场景。
- 增加只读遥测来源选择、实验性 ADLX 和 IGCL 读取、离线示例预览和分阶段计时。详见[验证记录](docs/VALIDATION_0.65.md)。
- Release 以运行性能为优先。按 CPU 能力启用 JPEG SIMD，复用帧缓冲与 TrueType 字形覆盖，移除帧末忙等。
- 工作室支持三语搜索、曲线平滑和主题翻页。素材支持收藏、分类、最近使用、改名、重新定位和复制入库。

## [1.1.1] - 2026-12-27

### 安全修复
- Windows 枚举在打开 HID 句柄前核对设备实例 ID，跳过刷机设备、未知型号和身份不明的接口。异步读写取消后等待操作完成，再释放缓冲区。
- 控制请求匹配 ACK 序号、状态码和正文长度，过期任务不再下发。实时模式未确认时不发送视频帧。
- CLI 和传输层统一校验方法、命令及 JSON 参数。`raw` 不再允许无明确安全参数定义的 `config` 指令。
- 限制四种外部传感器共享内存的读取范围。导入主题时拒绝含路径或 Windows 保留文件名的 ID。

### 电源与重连
- 区分手动息屏、锁屏和系统挂起，合并重复唤醒广播。重连时保留息屏意图、息屏超时和睡眠显示设置。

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
