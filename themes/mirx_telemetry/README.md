# `.mirx` 动态主题模块（`mirvm 0.65`）

**简体中文** · [English](#english)

`themes/mirx/`（以及 `%APPDATA%\aigo-rs\themes\`）是 **AIGO-RS** 轨道 B 动态主题扩展目录，支持放置编译好的 `.mirx` 字节码模块。仓库已内置可直接运行的示例模块：[aigo_vm_telemetry.mirx](../mirx/aigo_vm_telemetry.mirx)（约 2.3 KB）。

`aigo-render::MirxThemeManager` 提供以下完整能力：

1. **自动扫描发现**：自动识别目录下的 `*.mirx` 模块。
2. **字节码校验与沙箱限流**：通过 `mirvm::inspect_mirx` + `Module::probe_mirx` + `Module::from_mirx` 校验，运行期限制 `100,000` fuel 预算。
3. **实时遥测接入（严格只读）**：
   - **响应式模型**：新模块使用 `AigoTelemetryV1` 按字段声明，兼容 `Telemetry` 或 `AigoTelemetry`，详见[主题 SDK](../../docs/THEME_SDK.md)。通过模型即可自动同步 `i32` 字段（`cpu_usage`、`cpu_temp`、`cpu_freq`、`gpu_temp`、`gpu_usage`、`gpu_power`、`gpu_freq`、`mem_usage`、`disk_usage`、`uptime_secs`、`clock_hour`、`clock_min`、`clock_sec`、`frame_tick`）。
   - **原生只读接口**：`"aigo"` `NativeApi`（`version = 1`）提供上述指标的只读 getter，严禁暴露风扇/水泵/HID 写入接口。
4. **平滑 TrueType 抗锯齿渲染**：`mirui` 负责 Flex 布局与圆角矢量卡片光栅化，内置位图字通过 `NodeOpacity(0)` 屏蔽，文字统一由 `ab_glyph` 平滑 TrueType 渲染。
5. **原地热重载与故障隔离**：监测文件 `mtime` 并通过 `app.reload_module` 零重启热切换；坏包或 VM trap 会记录错误并安全回退至轨道 A JSON 主题。

### 快速体验

```powershell
# 导出示例 .mirx 动态主题预览图
.\target\release\aigo-rs.exe --export-preview mirx_preview.jpg --theme themes\mirx\aigo_vm_telemetry.mirx

# 也可在桌面端「自由排版 → 主题管理 → 动态模块 (.mirx)」中一键点击加载、热重载或退出
```

---

<a id="english"></a>

# Dynamic `.mirx` Theme Modules (`mirvm 0.65`)

[简体中文](#-mirx-动态主题模块mirvm-064) · **English**

`themes/mirx/` (and `%APPDATA%\aigo-rs\themes\`) is the Track B dynamic theme directory for **AIGO-RS**. A ready-to-run sample ships at [aigo_vm_telemetry.mirx](../mirx/aigo_vm_telemetry.mirx) (~2.3 KB).

`aigo-render::MirxThemeManager` provides:

1. **Auto-discovery** of `*.mirx` modules.
2. **Verification & sandbox** via `inspect_mirx` + `Module::probe_mirx` + `Module::from_mirx` with a `100,000` fuel budget.
3. **Read-only live telemetry**:
   - **Reactive model**: Export `AigoTelemetryV1` for field-based collection, or a legacy `Telemetry` or `AigoTelemetry` model with `i32` fields (`cpu_usage`, `cpu_temp`, `cpu_freq`, `gpu_temp`, `gpu_usage`, `gpu_power`, `gpu_freq`, `mem_usage`, `disk_usage`, `uptime_secs`, `clock_hour`, `clock_min`, `clock_sec`, `frame_tick`).
   - **Read-only `NativeApi`**: `"aigo"` (`version = 1`) exposes strictly read-only telemetry getters (zero fan/pump/HID write APIs).
4. **Smooth TrueType text overlay**: `mirui` computes flex layout and draws rounded cards while `NodeOpacity(0)` suppresses the embedded bitmap font; `ab_glyph` draws crisp anti-aliased TrueType text.
5. **In-place hot-reload & fault containment**: Polls `mtime` and calls `app.reload_module`; corrupt edits or VM traps fall back cleanly to Track A JSON.
