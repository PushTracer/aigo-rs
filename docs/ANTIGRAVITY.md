# 用本机 Antigravity CLI 接续开发

[任务与进度](ROADMAP.md) · [更新专项](UPDATE_CHECK.md) · [启动脚本](../tools/agy-task.ps1)

本机已确认 `agy --version` 为 1.6.1，并核对 `--prompt-interactive` 参数。这里的“本机”指从本机启动 CLI。模型调用、联网、账号和额度遵循 Antigravity 的实际配置。预览和列任务只读取仓库文件，不会启动模型。脚本不会自行登录、安装工具、跳过权限、提交或推送。

## 快速开始

在仓库根目录执行。前三条仅供查看，第四条在准备开发时才执行。

```powershell
# 列出进度和未完成的前置任务
powershell -ExecutionPolicy Bypass -File .\tools\agy-task.ps1 -List

# 预览默认选择和传给 agy 的提示词
powershell -ExecutionPolicy Bypass -File .\tools\agy-task.ps1

# 只预览某一任务
powershell -ExecutionPolicy Bypass -File .\tools\agy-task.ps1 -Task S07

# 进入一次交互开发，首次默认选择 S01
powershell -ExecutionPolicy Bypass -File .\tools\agy-task.ps1 -Run
```

若优先开发更新功能，先用 `-Task S07 -Run` 实现配置可靠保存。完成后依次指定 `U01`、`U02`、`U03`，每次完成并验证一项。其他任务可依赖清单选取。没有 `-Run` 时总是预览。

| 标记 | 含义 | 脚本行为 |
| --- | --- | --- |
| `[ ]` | 待开始 | 默认选前置已完成的第一项 |
| `[~]` | 进行中，含会话中断 | 优先于待开始任务，先检查已有差异和交接记录 |
| `[!]` | 缺少条件 | 默认跳过，解决阻塞后可显式 `-Task 编号` 重试 |
| `[x]` | 已按任务验证并留证 | 跳过且不重复运行 |

`Waiting` 显示尚未完成的前置编号。脚本只读取进度，标记和证据由执行本项的开发者维护。没有可执行项时按提示查看阻塞，不得把未通过的依赖手动勾为完成。不要同时运行两个修改同一工作区的会话。

## 每次执行规则

1. 先读 [AGENTS.md](../AGENTS.md)，运行 `git status --short --branch`、`git diff --stat`，确认已有改动归属。保留用户文件和其他任务成果。只读 [开发计划](ROADMAP.md) 的公共约束、本项、对应交接记录和必要代码。涉及底层实现查 [技术指南](AI_DEV_GUIDE.md)，涉及线协议查 [协议](../protocol.zh-CN.md)，U 组必读 [更新设计](UPDATE_CHECK.md)。
2. 一次只做选中的编号。将本项标为 `[~]`，记录复现步骤或失败测试。已经做过的工作先验证再续接。先实现最小可验收改动，避免无关格式化、顺手升级和大范围重构。
3. 严守设备红线。默认只用 Mock HID、合成报文、临时配置、假时钟、伪更新服务和无设备预览。不要启动默认 GUI、`aigo-cli list/probe/bench/raw`、`--headless-demo` 或任何真实 HID 操作。实机验证由单独授权的正常模式测试完成。禁止触碰刷机设备，禁止写传感器和危险命令。不得上传仓库、私有配置、截图或凭据到外部服务。
4. 先跑目标包，再执行下方公共验证。若当前 CLI 遇到权限提示，按具体操作审核。不得绕过安全检查、关闭测试、隐瞒失败或清除用户改动。不要强制结束用户正在运行的 GUI，文件占用时使用独立构建目录验证并注明。
5. 按本项验收要求写入 ROADMAP 第 9 节，记录实际命令、测试数量、警告、实际观察、剩余条件。若本项必要验收仍缺环境，标为 `[!]` 并写清恢复条件。独立发布长测可以在发布阶段记录，未执行不得标为已测。通过后才标为 `[x]`。本次会话到此停止，使用简体中文报告变更与验证。不要连续启动任务或自动发布。
6. 如果额度耗尽或会话中断，下次先预览脚本。优先恢复 `[~]`，依据磁盘差异继续，避免依赖 CLI 最近一次会话恰好属于本仓库。遇到需要拆分的长任务，在交接记录写明完成的小步骤和下一项测试，保留原编号。

<a id="verify"></a>
## 公共验证

```powershell
# 目标包示例，换为本项涉及的包
powershell -ExecutionPolicy Bypass -File .\build.ps1 test -p aigo-transport

# 完整验证
powershell -ExecutionPolicy Bypass -File .\build.ps1 check -p aigo-proto --no-default-features
powershell -ExecutionPolicy Bypass -File .\build.ps1 test --workspace
powershell -ExecutionPolicy Bypass -File .\build.ps1 build --release -p aigo-rs -p aigo-cli
powershell -ExecutionPolicy Bypass -File .\build.ps1 fmt --all -- --check
powershell -ExecutionPolicy Bypass -File .\build.ps1 clippy --workspace --all-targets
git diff --check
git status --short
```

每条检查各自的退出码。工作区测试和构建须成功且编译器零警告。fmt、Clippy 的既有差异记录在计划第 1 节，逐项对比不增加新问题，由 Q01 清零后改为严格阻断。测试包含系统只读采样和桌面捕获自检，需在有桌面的 Windows 环境运行，不保存桌面内容。

视觉变更另做人工检查。以下示例仅向临时目录写入预览，不要提交生成的文件。

```powershell
$preview = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N'))
.\target\release\aigo-rs.exe --export-preview "$preview\cyber.jpg" --theme cyber
.\target\release\aigo-rs.exe --export-preview "$preview\mirx.jpg" --theme themes\mirx\aigo_vm_telemetry.mirx
powershell -ExecutionPolicy Bypass -File .\build.ps1 test -p aigo-ui all_5_redesigned_tabs_render_cleanly_at_2x
```

现有 UI 测试只检查基础像素和尺寸，不能替代视觉验收。桌面布局改动须在离线测试画布使用合成数据导出 2240×1440 快照，检查裁切、层叠、缺字和交互命中。主题检查 320×320 输出，必要时测试不同量程、温标和语言。没有快照导出能力时先补测试辅助函数。

## 接力记录示例

以下仅展示格式，不代表已开发。

```text
日期 | S01 | 修改文件和实现摘要 | 具体命令、结果、警告及相关测试名 | 若中断，写下一条可执行验证和所缺条件
```

脚本通过 PowerShell 调用 `agy.exe --prompt-interactive`，保留 CLI 正常的权限确认。若命令不可用，在相同终端用 `Get-Command agy.exe`、`agy --version`、`agy --help` 核对。也可直接在仓库根目录启动 `agy`，粘贴预览输出中的任务提示。
