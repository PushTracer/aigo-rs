# AIGO 主题开发与迁移

## 构建可复现示例

在仓库根目录运行。生成器使用 [demo.rs](../crates/aigo-render/src/mirx_host/demo.rs)，入口位于 [build_demo.rs](../crates/aigo-render/examples/build_demo.rs)。使用工作区锁文件中的 mirui、mirvm、mirx 和 schema 0.65.0。

```powershell
powershell -ExecutionPolicy Bypass -File .\build.ps1 run --locked -p aigo-render --example build_demo -- target/demo.mirx
powershell -ExecutionPolicy Bypass -File .\build.ps1 test --locked -p aigo-render shipped_mirx_is_reproducible
powershell -ExecutionPolicy Bypass -File .\build.ps1 build --release --locked -p aigo-rs --target-dir target\runtime
.\target\runtime\release\aigo-rs.exe --sample-preview --theme target/demo.mirx --export-preview target/demo.jpg
```

旧模块使用的 ABI 指纹是 `0xbc272af3480091ed`，本次验证的 0.65 模块使用 `0x1d7c173fe9ebc1b2`。第三方作者需要用匹配的 SDK 从源码重建。先保留原件，导出固定数据预览，再在工作室载入。禁止手改指纹或跳过校验。宿主依次优先选择 `main`、`root`、`theme` 组合入口。0.65 布局对齐枚举依次为 FlexStart 0、FlexEnd 1、Center 2、Stretch 3。

## 只读接口

通过 `AigoTelemetryV1` 模型声明所需的 i32 字段。宿主按字段计算托盘采集掩码，未声明的原生查询返回 -1。旧模型 `Telemetry`、`AigoTelemetry` 和只用原生 API 的旧模块保守采集全部来源。命名空间 `aigo` 版本 1，原生调用与模型共用数值转换。所有查询均无参数。窗口可见时仪表页可独立请求额外采集项。

| 字段 | 数据 |
| --- | --- |
| cpu_usage、gpu_usage、mem_usage、disk_usage | 百分比，取整 |
| cpu_temp、gpu_temp | 按用户温标取整 |
| cpu_freq、gpu_freq | MHz |
| gpu_power | W |
| uptime_secs | 秒，饱和到 i32 最大值 |
| clock_hour、clock_min、clock_sec | 本地时钟各分量 |
| frame_tick | 仅模型，逐帧递增，i32 回绕 |

可选温度、频率、GPU 负载和功耗缺测返回 -1。模块应显示缺测提示并跳过趋势点。无硬件写入、文件执行、固件或电源控制 API。

模块文件上限 4 MiB，最多 512 个 blueprint、32 个打包资源、32 个模型。单回调 fuel 100000。VM 字符串槽共 32 KiB，堆向量 16 KiB，VM 资源总预算 2 MiB，预解码缓存最多 16384 条指令。挂载和运行时检查带 Parent 的节点数量，超过 1024 拒绝，文字最多 256 个，每项不超过 4096 字节。这些是分项限制，进程总内存还含字体、帧缓冲和运行时开销。

mirvm 0.65 对包内图片另设单张 128 KiB、合计 512 KiB 的限制，按解码后的 RGBA 字节计算。256×128 正好达到单张上限，257×128 超限。8 张 128×128 正好达到合计上限，再加 1×1 也会被拒绝。压缩文件大小不能替代这些检查。文字限制按单项 UTF-8 字节计算。

v1.2.2 要求至少导出一个 compose。热重载先建立候选环境，挂载后用默认遥测在 320×320 画布上试绘一次，包含模型推送、文字布局和 TrueType 叠加。挂载时 frame_tick 为 0，试绘消耗第 1 帧，正式绘制从 2 继续。首帧失败保留原运行时。拒绝的文件修改时间与长度相同时不会反复装载。连续三次运行错误暂停 VM，切回 JSON 绘制。修改文件或手动热重载可重试。在工作室主题管理查看 R 成功装载次数、T 文字数、N 带父节点的实体数及最近帧耗时。重新启动仅恢复用户此前选择的活动模块，显式卸载会清空路径。

## JSON 和工作室

使用 `schema_version=1`。主题文件最多 2 MiB，最多 256 个唯一组件，画布每边最多 4096、总面积最多 2097152 像素。方向仅允许 0、90、180、270。桌面设备输出仅启用已验证的 320×320 型号，离线渲染另测 480×480、1480×720、1920×462。

- 方向键移动 1 像素，Shift 加方向键移动 10 像素。框选后 Ctrl+G 分组或取消分组。Ctrl+C、V、Z、Y 复制、粘贴、撤销、重做。输入时 Enter 提交，Esc 取消。暂停推送不会改变用户电源意图。
- 组件的可选 `options` 支持 `group`、`locked`、`variant`、`range`、`smooth` 和 `warn_at`。例如 `{"range":[0,3500],"warn_at":0.9}`，对应编辑器量程 `0,3500` 和阈值 `90`。温度量程以摄氏度设置，显示温标独立。
- v1.2.3 中，工作室的组件告警只对未锁定的数值组件开放。百分比按当前量程计算，达到阈值立即变色，缺测时不着色。指标文字、仪表弧线、读数和标签使用当前值。平滑只影响几何形状。提交空值可清除告警，重新绑定不同指标会清空旧量程和阈值。
- 全局温度告警在设置页开启，独立于 JSON 与动态主题。原始画面顶部 4 行为橙红色，随后才执行 JPEG 旋转和编码。显示温标不改变阈值判断。
- 选中仪表、进度条、曲线或指标，点中间的指标名进行搜索。支持简体、繁体、英文和键名。点击结果或输入后按 Enter 应用首项，Esc 取消。图形组件会过滤不能绘图的键。
- 图形组件可选 `"smooth":true`，默认为关闭。显示最近最多三个不同时间样本的均值，缺测、时钟倒退、相邻间隔超过 10 秒时断开。告警和数值依旧取当前读数。平滑需要历史记录，关闭后不额外采集。
- `variant` 为 0 时沿用原样式。圆弧的 1 和 2 对应整环和指针，进度条对应两种分段，趋势对应渐变与双曲线，时钟非零使用模拟表盘。无 SVG 的 Rect 变体 1 为背景圆形遮罩，最多一个。
- Rect 的可选 `svg` 仅接受如下单行子集。固定 24×24 viewBox，2–64 个整数点，每坐标 0–24，单项最多 1 KiB，整主题最多 1024 点。禁止脚本、额外属性、外部引用和嵌套元素。使用组件颜色、透明度与尺寸。

```xml
<svg viewBox="0 0 24 24"><polyline points="1,12 6,12 10,3 14,21 18,12 23,12"/></svg>
```

## 离线主题包与运行诊断

v1.2.3 正式版提供 `--package-module` 和 `--mirx-report`。使用发行包时，可跳过构建并将 `$exe` 指向已解压的程序。示例用新建的临时配置目录，避免写入日常主题库。路径按仓库根目录解析。

```powershell
powershell -ExecutionPolicy Bypass -File .\build.ps1 build --release --locked -p aigo-rs --target-dir target\roadmap-build
$exe = ".\target\roadmap-build\release\aigo-rs.exe"
$module = ".\themes\mirx\aigo_vm_telemetry.mirx"
$previous = $env:APPDATA
$run = Join-Path "$PWD\target" ("sdk-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $run | Out-Null
try {
    $env:APPDATA = $run
    & $exe --theme clock --export-package "$run\portable" --package-module $module | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Export failed" }
    & $exe --import-package "$run\portable" | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Import failed" }
    $selected = Get-Item "$run\aigo-rs\themes\*.aigo\modules\*.mirx"
    if (@($selected).Count -ne 1) { throw "Expected one module" }
    & $exe --sample-preview --theme $selected.FullName --export-preview "$run\frame.jpg" --mirx-report | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw "Preview failed" }
} finally {
    $env:APPDATA = $previous
}
```

### 目录和安装

- 导出目标必须是新目录。默认仅包含 JSON 主题及其背景。背景的相对路径以源 JSON 所在目录为基准，打包后固定为 `assets/background.<扩展名>`。抓屏背景不可打包。自定义文案、模块字节和媒体元数据会保留，请在分发前自行检查隐私。
- `manifest.json` 上限 16 KiB，包含格式版本 1、最低应用版本和各文件的相对路径、字节数、SHA-256。校验值用于检查内容一致性，无法证明作者身份。文件预算分别为布局 2 MiB、JPEG 预览 4 MiB、单个背景 128 MiB、可选模块 4 MiB，总计最多 138 MiB，清单单独计量。
- 目录只接受 `manifest.json`、`layout.json`、`preview.jpg`、`assets/` 和可选的 `modules/theme.mirx`。检查重复项、遗漏、额外文件、链接、哈希、JPEG 解码和旋转后的尺寸。导入在同级临时目录中实际加载背景并试绘 JSON。既有同名 JSON 或目录会阻止安装。提交时禁止替换先到达的目标目录。
- 工作室将安装结果显示为 `<id>.aigo`。保存覆盖经确认后写入包内的 `layout.json`，有改动时保留 `layout.json.bak`。另存新主题会跳过已被包占用的编号。要再次分享，请从安装的布局重新导出。
- `--package-module` 仅用于显式附加模块。导入进行静态验证，不挂载、不改活动配置。安装后的文件名取模块内容的 SHA-256，工作室显示 `<id>.aigo.mirx`。点击该条目或像示例中那样单独指定模块才会执行。静态检查通过的模块仍可能在挂载或运行时报错。

### 读取诊断

`--mirx-report` 要求同时提供 `--sample-preview`、`--export-preview` 和 `.mirx` 主题。成功时标准输出是一条 JSON，失败时检查退出码和标准错误。固定样例不访问用户桌面或真实设备。时间取单次渲染的实测值，会随机器负载变化。

| 字段 | 含义 |
| --- | --- |
| `schema`、`module_bytes`、`compose` | 报告版本 1、模块长度、选择的入口 |
| `blueprints`、`models`、`assets` | 静态检查的蓝图、模型及资源数量 |
| `telemetry_mask`、`nodes`、`texts` | 模块采集掩码、带 Parent 的节点数、文字组件数 |
| `loads`、`paused` | 本进程成功装载次数和暂停状态。单帧报告只描述成功绘制的模块 |
| `frame_ms`、`compose_ms`、`encode_ms`、`jpeg_bytes` | 整帧、合成、编码耗时及输出长度，整帧包含子阶段 |

连续三次可观察的运行失败后，主题管理中的对应模块显示“已暂停”。此时回退 JSON 绘制和采集掩码，仍检查文件更新。修复后可以点“热重载”。列表按路径区分同名模块，最近错误和统计随可见预览同步。mirvm 0.65 的响应式 OutOfFuel 限制见文末。

## 本地媒体与主题

素材默认引用本地源文件。素材库按最近使用时间排序，点击分类按钮切换最近、收藏、图片、GIF、视频。左右箭头翻页。图片和 GIF 的缩略图由后台线程读取，每页最多五个。视频显示类型标记。

- 星号切换收藏。点“改名”后输入新显示名，Enter 保存，Esc 放弃。拒绝重名。不会重命名磁盘文件。
- 文件移动后点“定位”选择同类型新文件。点“复制”并确认后，素材库会把不超过 1 GiB 的本地文件复制到素材目录的 `assets`，将该条目指向副本。移除条目保留原件和副本，清理关联的自有缩略图。
- 定位与复制只更新库条目。要更新原先引用旧位置的主题，重新点击该条目投放并保存主题。导出便携包时仍按 128 MiB 限制校验。
- 工作室的星号提示主题有改动。保存已有同名 JSON 前需确认，保存失败时保留改动提示。删除后在主题目录保留 `.removed-` 开头的备份。主题与模块分别翻页。

## v1.2.1 工作室与动态模块恢复

工作室将原始画布等比居中，滚轮依次切换 1、2、4、8 倍，点击「适应画布」回到 1 倍。控件 X、Y、宽、高均为原画布像素，编辑缩放不会更改导出尺寸或设备旋转。画面边缘的留白不参与命中测试。

- 模块文件缺失时只提示一次，之前成功挂载的模块继续运行。文件重新出现时即使时间戳相同也会检查。文件存在但内容变化且长度和时间戳均不变时，请手动重载。
- 通过 mirvm 包校验后，宿主从每个函数入口遍历跳转、条件和 switch 分支。无可达返回或 trap 的函数会在挂载前被拒绝，包含未调用的函数。请给循环提供明确退出路径。
- 能到达退出指令并不保证运行时一定退出。直接调用的条件循环耗尽预算会返回 OutOfFuel。mirvm 0.65 的响应式回调未把该错误统一报告为 trap，三次异常暂停只适用于宿主观察到的失败。如遇不更新的组件，请修复后手动重载。
