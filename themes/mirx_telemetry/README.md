# Sample `.mirx` Dynamic Theme (`mirvm 0.64`)

This directory is the Track B dynamic theme extension point for **AIGO-RS**.

Drop any compiled `.mirx` bytecode module into `themes/mirx/` (or `%APPDATA%\aigo-rs\themes\`).
`aigo-render::MirxThemeManager` performs:

1. Automatic directory discovery (`*.mirx`).
2. Single-pass bytecode verification via `mirvm::inspect_mirx`.
3. File modification timestamp (`mtime`) polling for **zero-restart hot-reload**.
4. Fault containment: if a `.mirx` file fails verification or traps, `aigo-render` logs the error
   and falls back cleanly to the active Track A JSON OSD theme without crashing.

When authoring a `.mirx` theme with `mircc`, export a `#[compose(export)]` root component
consuming read-only host telemetry values (`cpu_usage`, `gpu_temp`, `gpu_usage`, `gpu_power`,
`mem_usage`, `clock_hms`).
