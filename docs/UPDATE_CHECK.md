# 桌面程序自动检查更新

对应 [开发计划](ROADMAP.md) U01–U03。桌面版自 v1.2.2 起已接入。本文保留设计和验收口径，实际覆盖见[验证记录](VALIDATION_0.65.md)。**自动检查默认开启，用户可关闭，关闭后跨重启生效。** 其余频率、超时和提示方式是本期实现约定，可依据测试调整。

## 当前实现与复测

桌面主实例在 UI 就绪后启动后台调度。实现位于 `apps/aigo-rs/src/update.rs` 和 `update/http.rs`。配置通过 `AppConfig` 的结构级 `serde(default)` 迁移，独立缓存位于配置同目录的 `update_state.json`。开关关闭后，自动任务在发出请求前、分块读取间和提交结果时复核代次。同步 WinHTTP 已经发出的系统调用可能等到超时才返回，退出和息屏不等待该线程。缓存文件损坏时重新取得版本，未来版本缓存不覆盖。

常规测试不请求 GitHub。仅在需要验证远端且有网络时执行下列命令。此命令不读取设备、保存配置或展示通知。

```powershell
powershell -ExecutionPolicy Bypass -File .\build.ps1 test -p aigo-rs --locked --features online-test github_latest_smoke -- --ignored --nocapture
```

2026-12-28 实测首次请求返回 HTTP 403，GitHub 公共额度为 0/60。限额重置后重试返回 HTTP 200，解析出 `v1.1.1`。托盘通知由 Windows 决定实际展示效果，仍需交互式验证。

v1.2.0 增加 `update::offline::disabled_manual_offline_resume_and_conditional_revalidation`。通过注入单调时间、UTC、休眠代次、HTTP 响应及通知器，直接运行生产调度逻辑。临时目录核验最后成功时间、条件请求、失败计数和通知去重。未触发真实浏览器或托盘通知。下方验收矩阵还包含需要交互桌面或专用网络环境的场景。

## 1. 用户可见行为

在「系统与诊断 → 偏好设置」现有常规卡片下增加「软件更新」。保持窗口大小和原有操作入口，较长状态允许换行。三语文案走 `UiStrings`，不要在绘制函数拼接固定中文。

| 简体中文 | 繁體中文 | English |
| --- | --- | --- |
| 软件更新 | 軟體更新 | Software updates |
| 自动检查更新 | 自動檢查更新 | Automatically check for updates |
| 立即检查 | 立即檢查 | Check now |
| 正在检查… | 正在檢查… | Checking… |
| 已是最新稳定版 | 已是最新穩定版 | Up to date |
| 发现新版本 {version} | 發現新版本 {version} | Version {version} available |
| 查看发布页 | 檢視發行頁 | View release |
| 暂时无法检查，请稍后重试 | 暫時無法檢查，請稍後重試 | Could not check. Try again later. |
| 自动检查已关闭 | 自動檢查已關閉 | Automatic checks are off |

- 显示本机版本、开关、手动按钮、上次成功时间和最近结果。首次使用显示「尚未检查」。说明每天访问 GitHub Releases 检查稳定版，关闭后仅手动检查。UI 以当前开关值为准，手动结果不改变偏好。
- 自动发现新版时在设置页显示版本和入口，窗口隐藏时可发一条非阻塞托盘通知。不抢前台、不唤醒窗口、不改变冷头显示。相同版本自动提示一次，手动检查仍展示结果。锁屏、睡眠与退出期间禁止弹出通知。
- 只在用户主动点击时用系统默认浏览器打开固定 [正式版发布页](https://github.com/PushTracer/aigo-rs/releases/latest)。禁止自动下载、安装、执行文件、替换 exe、调用包管理器或修改固件。不要使用仓库中会创建目录的 `open_folder_in_explorer` 处理 URL。
- 仅桌面主实例启用，涵盖 `--minimized` 自启。`aigo-cli`、第二实例、`--headless-demo`、`--export-preview` 和普通单元测试均不触发更新网络。此设置不改变已有本机只读传感器连接。

## 2. 数据模型与接入边界

| 文件 | 责任 |
| --- | --- |
| `crates/aigo-ui/src/config.rs` | AppConfig 默认值、迁移和可靠保存。沿用 S07 的写入者 |
| `crates/aigo-ui/src/state.rs` | 新增 `SetAutoCheckUpdates(bool)`、`CheckUpdatesNow`、`OpenReleasePage` 以及更新视图状态。使用明确的目标值避免重复事件反转 |
| `crates/aigo-ui/src/app.rs`、`i18n.rs` | draw_settings、点击区域、三语状态和错误。检查期间防重复提交，开关始终可用 |
| `apps/aigo-rs/src/update.rs` 或同名目录 | 版本、调度、受限 HTTPS 客户端、取消、缓存。将网络与纯逻辑隔离 |
| `apps/aigo-rs/src/main.rs`、`coordinator.rs` | 只在主实例读取配置成功后启动调度，后台消息触发 UI bump，退出停止。不得把 HTTP 放进 render_frame 或阻塞 handle_command |
| `apps/aigo-rs/src/win_platform.rs` | 已有托盘与电源事件接入。用固定 HTTPS 常量交给 ShellExecuteW，失败给出可复制的固定地址 |

新增配置示意，两个默认入口均须覆盖。旧配置中显式的 false 必须保留。

```rust
fn default_auto_check_updates() -> bool { true }

// AppConfig 结构体内
#[serde(default = "default_auto_check_updates")]
pub auto_check_updates: bool,

// AppConfig::default() 的结构体初始化中
auto_check_updates: default_auto_check_updates(),
```

调度缓存单独放在应用数据目录的 `update_state.json`，无需为时钟或 HTTP 结果改写整份用户配置。示意数据仅用于测试。

```json
{
  "schema_version": 1,
  "last_attempt_utc": null,
  "last_success_utc": null,
  "next_allowed_utc": null,
  "etag": null,
  "latest_stable_tag": null,
  "last_notified_tag": null,
  "consecutive_failures": 0
}
```

缓存时间统一使用 UTC Unix 秒，显示时转换成本地时间，持续时间使用单调时钟。缓存损坏可重建，用户开关只能来自配置。**首次运行、有效旧配置缺字段**使用 true。若读取配置失败或文件损坏且无法从有效备份恢复，则暂停自动联网并提示恢复，避免误覆盖曾关闭的偏好。

## 3. 调度与并发

把 `enabled`、`in_flight`、`last_result` 和 `generation` 分开管理。结果可为从未检查、已是最新、本地版本更高、有新版、暂不可用或被限流。工作线程通过消息返回 `{generation, trigger, result}`。使用假时钟与可替换的 ReleaseClient 测试。

| 事件 | 行为 |
| --- | --- |
| 首次启动或启用且已到期 | UI 就绪并延迟约 30 秒，在独立任务检查一次。正常成功后 24 小时内不重复自动检查，跨进程重启沿用 |
| 连续运行、系统恢复 | 等待下一期限或设置变化，恢复时合并错过的检查，最多补一次。系统时钟回拨后校正无效未来时间，禁止紧密重试 |
| 关闭开关 | 立即禁止新的自动请求、递增代次、取消排队及在途自动任务。已发请求无法撤回，丢弃迟到自动结果及通知。立即保存 false，失败显示未保存并可重试，本会话保持关闭 |
| 重新开启 | 保存 true，尊重已有成功间隔和退避，过期才调度。快速切换只保留最后意图 |
| 手动检查 | 用户动作可绕过普通 24 小时间隔及普通网络退避，不绕过服务端限流。关闭自动时也能发起一次。与进行中的有效检查合并，不发并行请求。成功更新时间但不修改开关 |
| 自动失败 | 保留上次成功结果并注明时间，不将失败显示成最新。按 1 h、6 h、24 h 上限退避，跨重启生效，成功清零 |
| 退出、关机、睡眠 | 停止调度并使旧回调失效，取消工作。不得延迟息屏、持锁 join 或等待 DNS 完成才发电源指令 |

关闭期间不轮询更新接口、不解析 GitHub 域名、不启动自动任务。自动任务出队、发送前、交付结果与触发通知前均检查代次及开关。手动请求携带独立触发类型，不能被先前的失效回调覆盖。仅在成功展示自动提示后记录已通知版本。

## 4. 取数、版本与隐私

以 Cargo 仓库元数据和 origin 为依据，固定请求以下端点。

```http
GET /repos/PushTracer/aigo-rs/releases/latest HTTP/1.1
Host: api.github.com
Accept: application/vnd.github+json
User-Agent: AIGO-RS/<CARGO_PKG_VERSION>
```

- 仅 HTTPS 443，使用系统根证书、主机名校验和系统代理。Windows 优先评估 WinHTTP 与 `windows-sys` 对应 feature，封装 RAII 句柄与取消。采用其他成熟客户端需记录新增体积。禁止忽略证书错误、自动跨域重定向和回退明文。
- 不需要 GitHub 令牌，不发送序列号、硬件指标、用户路径、用户名、截屏、主题内容或设备 ID。文档说明 GitHub 可见常规网络信息，如来源 IP、请求时间和应用版本。错误日志只留分类和状态码。
- 建议连接超时 5 秒，总期限 15 秒，限制实际读取正文 ≤ 256 KiB，包括分块响应。只读取 `tag_name`、`draft`、`prerelease` 等必要字段，忽略远端链接、安装包和 Markdown。验证响应字段类型，缓存 ETag 限长并拒绝换行。
- 当前版本使用 `env!("CARGO_PKG_VERSION")`。远端标签允许一个前导 v，按 SemVer 比较主、次、修订号，构建元数据不影响先后。优先复用成熟 semver 解析库。只接受正式稳定版，拒绝 draft、prerelease、带预发布后缀或格式异常标签。更新条件为远端严格大于本地。禁止按字符串排序及自动降级。
- 200 且有效时同步保存 tag 和 ETag。仅有同一端点的有效缓存时发送 If-None-Match。304 复用已校验版本，仍与当前二进制重新比较。无缓存的 304 视为异常并清除条件头。403 限流或 429 尊重有效 Retry-After / X-RateLimit-Reset，无有效期限走退避。区分其他 403、404、5xx、离线、证书错误、响应超限及解析失败。不以错误响应更新成功时间。

## 5. 离线验收矩阵

默认测试使用可控时钟、伪 HTTP、内存或临时目录存储和记录调用的伪通知器。禁止通过真实 GitHub 是否可达判断测试通过。

| 组 | 输入或操作 | 必须观察到的结果 |
| --- | --- | --- |
| A 配置 | 全新、老配置缺字段、显式 false、损坏、保存失败、重启 | 前两者开启，false 重启保留，损坏不擅自联网，保存失败可见 |
| B 版本 | 1.9.0 对 v1.10.0、相等、旧版、仅 build 不同、本地 RC 对同版正式版、远端 beta、草稿、乱码 | 仅新稳定版可提示，非法响应不误报 |
| C 时钟 | 29 s、30 s、23 h、24 h、反复启动、时钟回拨、连续睡眠恢复 | 到期一次、跨重启限频、无忙循环，关闭后推进 7 天自动请求仍为 0 |
| D 网络 | 200/304、缓存丢失、403/429、5xx、超限、无效证书、重定向、断网 | 版本缓存一致，限流生效，错误可恢复，未泄露请求数据 |
| E 并发 | 关闭发生在延迟期、发送前、传输中、回调前；连点手动；关闭后手动；请求中退出 | 未发请求为 0，已发迟到不提示，手动只查一次且开关仍关，退出不阻塞 HID |
| F 界面 | 三语、四种 DPI、托盘启动、同版重复检查、下一个新版本、浏览器打开失败 | 状态可读、无重叠、每版自动提示一次、仅点击打开固定页 |
| G 集成 | 主实例、第二实例、CLI、导出、headless、离线播放视频、关机广播 | 只有允许的桌面路径会调度，断网不阻塞视频、遥测、推流和息屏 |

发布说明写明默认行为和关闭位置。真实联网冒烟单列，记录请求次数、状态分类与时间，不保存响应正文或用户数据。

## 6. 本地回归补充

v1.2.1 默认测试通过假时钟、假 HTTP 和临时目录覆盖请求中关闭自动检查、退出、休眠代次变化、恢复、条件请求与通知去重。损坏的缓存可在新检查完成后重建，原文件按字节备份到同目录 .bak。即使未来版本的字段类型发生改变，也不会用旧缓存覆盖。用户配置沿用严格校验，配置损坏时保持自动检查关闭。写入失败会保留未保存提示，直到当前配置成功写入。系统证书、代理及实际 Windows 通知仍需单独验证。
