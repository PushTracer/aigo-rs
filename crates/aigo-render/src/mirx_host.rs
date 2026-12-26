//! Track B dynamic `.mirx` plugin theme manager and sandboxed execution engine
//! powered by `mirvm 0.64` + `mirui 0.64` headless rendering.
//!
//! Features:
//! - Directory discovery for `*.mirx` modules.
//! - Strict bytecode verification (`inspect_mirx` + `Module::from_mirx`) with fuel limits.
//! - Read-only `"aigo"` `NativeApi` host bridge exposing live hardware telemetry getters
//!   (never exposes fan/pump/HID write APIs to scripts).
//! - Automatic reactive `Telemetry` model binding (updated each frame via `set_model_field`).
//! - Atomic mtime-based in-place hot-reload (`app.reload_module`) with fault containment
//!   (corrupt edits or VM traps preserve safety and fall back cleanly to Track A JSON).
//! - Built-in [`build_demo_telemetry_mirx`] generator producing a real reactive `.mirx` theme.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use aigo_telemetry::{TelemetrySnapshot, TempUnit};
use mirui::api::{CallableRef, NativeApi};
use mirui::app::{App, HeadlessFlush, SwRendererFactory};
use mirui::ecs::Entity;
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::{Color, Dimension, Fixed};
use mirui::prelude::{LayoutStyle, Position};
use mirui::schema::prop::{PropId, PropertyEffectRole};
use mirui::ui::theme::Theme;
use mirui::ui::widgets::Text;
use mirui::ui::{ComputedRect, FontSize, NodeOpacity, Parent, Style};
use mirvm::format::{
    BlueprintOp, CapabilityMask, ExportKind, FunctionFlags, FunctionSlots, Inst, ModelFieldSchema,
    ModuleBuilder, Op,
};
use mirvm::{
    inspect_mirx, InspectReport, MirvmAppExt, ModelSlotId, Module, ModuleId, MountId, Val,
    VmRuntime,
};

const MIRX_FUEL_BUDGET: u32 = 100_000;

thread_local! {
    static CURRENT_TELEMETRY: RefCell<(TelemetrySnapshot, TempUnit)> =
        RefCell::new((TelemetrySnapshot::default(), TempUnit::Celsius));
}

fn with_tel<R>(f: impl FnOnce(&TelemetrySnapshot, TempUnit) -> R) -> R {
    CURRENT_TELEMETRY.with(|cell| {
        let g = cell.borrow();
        f(&g.0, g.1)
    })
}

fn parse_hms_part(hms: &str, idx: usize) -> i32 {
    hms.split(':')
        .nth(idx)
        .and_then(|p| p.parse::<i32>().ok())
        .unwrap_or(0)
}

/// Strictly read-only `"aigo"` `NativeApi` exposed to sandboxed `.mirx` themes.
pub mod aigo_api {
    use super::{parse_hms_part, with_tel};

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn cpu_usage() -> i32 {
        with_tel(|s, _| s.cpu_usage_pct.round() as i32)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn cpu_temp() -> i32 {
        with_tel(|s, u| {
            s.cpu_temp_c
                .map(|c| u.convert_from_c(c).round() as i32)
                .unwrap_or(-1)
        })
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn cpu_freq() -> i32 {
        with_tel(|s, _| s.cpu_freq_mhz.unwrap_or(0) as i32)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn gpu_temp() -> i32 {
        with_tel(|s, u| {
            s.gpu_temp_c
                .map(|c| u.convert_from_c(c).round() as i32)
                .unwrap_or(-1)
        })
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn gpu_usage() -> i32 {
        with_tel(|s, _| s.gpu_usage_pct.map(|v| v.round() as i32).unwrap_or(-1))
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn gpu_power() -> i32 {
        with_tel(|s, _| s.gpu_power_w.map(|v| v.round() as i32).unwrap_or(-1))
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn gpu_freq() -> i32 {
        with_tel(|s, _| s.gpu_freq_mhz.unwrap_or(0) as i32)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn mem_usage() -> i32 {
        with_tel(|s, _| s.mem_usage_pct.round() as i32)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn disk_usage() -> i32 {
        with_tel(|s, _| s.disk_usage_pct.round() as i32)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn uptime_secs() -> i32 {
        with_tel(|s, _| s.uptime_secs.min(i32::MAX as u64) as i32)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn clock_hour() -> i32 {
        with_tel(|s, _| parse_hms_part(&s.clock_hms, 0))
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn clock_min() -> i32 {
        with_tel(|s, _| parse_hms_part(&s.clock_hms, 1))
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn clock_sec() -> i32 {
        with_tel(|s, _| parse_hms_part(&s.clock_hms, 2))
    }

    mirui::native_manifest! {
        pub AigoTelemetryApi;
        namespace = "aigo";
        version = 1;
        fns: [
            cpu_usage,
            cpu_temp,
            cpu_freq,
            gpu_temp,
            gpu_usage,
            gpu_power,
            gpu_freq,
            mem_usage,
            disk_usage,
            uptime_secs,
            clock_hour,
            clock_min,
            clock_sec,
        ];
    }
}

#[derive(Clone, Copy, Debug)]
enum TelemetryFieldKind {
    CpuUsage,
    CpuTemp,
    CpuFreq,
    GpuTemp,
    GpuUsage,
    GpuPower,
    GpuFreq,
    MemUsage,
    DiskUsage,
    UptimeSecs,
    ClockHour,
    ClockMin,
    ClockSec,
    FrameTick,
}

impl TelemetryFieldKind {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "cpu_usage" => Some(Self::CpuUsage),
            "cpu_temp" => Some(Self::CpuTemp),
            "cpu_freq" => Some(Self::CpuFreq),
            "gpu_temp" => Some(Self::GpuTemp),
            "gpu_usage" => Some(Self::GpuUsage),
            "gpu_power" => Some(Self::GpuPower),
            "gpu_freq" => Some(Self::GpuFreq),
            "mem_usage" => Some(Self::MemUsage),
            "disk_usage" => Some(Self::DiskUsage),
            "uptime_secs" => Some(Self::UptimeSecs),
            "clock_hour" => Some(Self::ClockHour),
            "clock_min" => Some(Self::ClockMin),
            "clock_sec" => Some(Self::ClockSec),
            "frame_tick" => Some(Self::FrameTick),
            _ => None,
        }
    }

    fn value(self, snap: &TelemetrySnapshot, unit: TempUnit, frame_tick: i32) -> i32 {
        match self {
            Self::CpuUsage => snap.cpu_usage_pct.round() as i32,
            Self::CpuTemp => snap
                .cpu_temp_c
                .map(|c| unit.convert_from_c(c).round() as i32)
                .unwrap_or(-1),
            Self::CpuFreq => snap.cpu_freq_mhz.unwrap_or(0) as i32,
            Self::GpuTemp => snap
                .gpu_temp_c
                .map(|c| unit.convert_from_c(c).round() as i32)
                .unwrap_or(-1),
            Self::GpuUsage => snap.gpu_usage_pct.map(|v| v.round() as i32).unwrap_or(-1),
            Self::GpuPower => snap.gpu_power_w.map(|v| v.round() as i32).unwrap_or(-1),
            Self::GpuFreq => snap.gpu_freq_mhz.unwrap_or(0) as i32,
            Self::MemUsage => snap.mem_usage_pct.round() as i32,
            Self::DiskUsage => snap.disk_usage_pct.round() as i32,
            Self::UptimeSecs => snap.uptime_secs.min(i32::MAX as u64) as i32,
            Self::ClockHour => parse_hms_part(&snap.clock_hms, 0),
            Self::ClockMin => parse_hms_part(&snap.clock_hms, 1),
            Self::ClockSec => parse_hms_part(&snap.clock_hms, 2),
            Self::FrameTick => frame_tick,
        }
    }
}

struct MirxRuntimeState {
    app: App<FramebufSurface<HeadlessFlush>, SwRendererFactory>,
    root: Entity,
    width: u16,
    height: u16,
    module_id: Option<ModuleId>,
    mount_id: Option<MountId>,
    telemetry_binding: Option<(ModelSlotId, Vec<(u16, TelemetryFieldKind)>)>,
    last_tick_at: Instant,
    frame_tick: i32,
}

impl MirxRuntimeState {
    fn new(width: u16, height: u16) -> Result<Self, String> {
        let mut app = App::headless(width, height);
        let vm = VmRuntime::new()
            .with_fuel(MIRX_FUEL_BUDGET)
            .with_native_api::<aigo_api::AigoTelemetryApi>()
            .map_err(|e| format!("failed to register read-only aigo NativeApi: {e:?}"))?;
        app.world.insert_resource(vm);

        let root = app.spawn_root().bg_color(Color::rgba(0, 0, 0, 0)).id();
        app.world.insert(
            root,
            LayoutStyle {
                position: Position::Absolute,
                width: Dimension::Px(Fixed::from_int(width as i32)),
                height: Dimension::Px(Fixed::from_int(height as i32)),
                ..LayoutStyle::default()
            },
        );
        Ok(Self {
            app,
            root,
            width,
            height,
            module_id: None,
            mount_id: None,
            telemetry_binding: None,
            last_tick_at: Instant::now(),
            frame_tick: 0,
        })
    }

    fn resize(&mut self, width: u16, height: u16) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        self.app.resize(width, height);
        if let Some(style) = self.app.world.get_mut::<LayoutStyle>(self.root) {
            style.width = Dimension::Px(Fixed::from_int(width as i32));
            style.height = Dimension::Px(Fixed::from_int(height as i32));
        }
    }

    fn teardown_module(&mut self) {
        if let Some(mount_id) = self.mount_id.take() {
            let _ = VmRuntime::unmount(&mut self.app.world, mount_id);
        }
        if let Some(module_id) = self.module_id.take() {
            let _ = self.app.unload_module(module_id);
        }
        self.telemetry_binding = None;
    }

    fn bind_telemetry_model(&mut self, module_id: ModuleId) {
        let binding = self.app.world.resource::<VmRuntime>().and_then(|rt| {
            let slot_id = rt
                .find_model_slot(module_id, "Telemetry")
                .or_else(|| rt.find_model_slot(module_id, "AigoTelemetry"))?;
            let slot = rt.get_model_slot(slot_id)?;
            let mut fields = Vec::new();
            for (idx, field) in slot.fields.iter().enumerate() {
                if let Some(kind) = TelemetryFieldKind::from_name(&field.name) {
                    fields.push((idx as u16, kind));
                }
            }
            Some((slot_id, fields))
        });
        self.telemetry_binding = binding;
    }

    fn take_trap_error(&mut self) -> Option<String> {
        self.app
            .world
            .resource_mut::<VmRuntime>()
            .and_then(|rt| rt.take_last_trap())
            .map(|t| format!("mirvm trap {:?} at fn {}", t.code, t.function))
    }

    fn push_telemetry(&mut self, snap: &TelemetrySnapshot, unit: TempUnit) -> Result<(), String> {
        CURRENT_TELEMETRY.with(|cell| {
            *cell.borrow_mut() = (snap.clone(), unit);
        });
        let Some((slot_id, ref fields)) = self.telemetry_binding else {
            return Ok(());
        };
        for &(field_idx, kind) in fields {
            let val = kind.value(snap, unit, self.frame_tick);
            if let Err(err) = VmRuntime::set_model_field(
                &mut self.app.world,
                slot_id,
                field_idx,
                Val::i32(val),
            ) {
                return Err(format!("mirvm telemetry field sync failed: {err}"));
            }
        }
        Ok(())
    }
}

/// Discovered `.mirx` theme entry on disk.
#[derive(Debug, Clone)]
pub struct MirxThemeEntry {
    pub name: String,
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    pub size_bytes: u64,
}

/// Active verified `.mirx` module loaded by [`MirxThemeManager`].
#[derive(Debug, Clone)]
pub struct LoadedMirxTheme {
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    pub report: InspectReport,
    pub compose_name: Option<String>,
    pub raw_bytes: Vec<u8>,
}

/// Manages discovery, verification, sandboxed execution, hot-reload, and fault-contained
/// fallback of `.mirx` themes.
pub struct MirxThemeManager {
    search_dirs: Vec<PathBuf>,
    active: Option<LoadedMirxTheme>,
    runtime: Option<MirxRuntimeState>,
    last_error: Option<String>,
    reload_count: u64,
}

impl Default for MirxThemeManager {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl std::fmt::Debug for MirxThemeManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MirxThemeManager")
            .field("search_dirs", &self.search_dirs)
            .field("active", &self.active.as_ref().map(|a| &a.path))
            .field("runtime_active", &self.runtime.is_some())
            .field("last_error", &self.last_error)
            .field("reload_count", &self.reload_count)
            .finish()
    }
}

impl MirxThemeManager {
    pub fn new(search_dirs: Vec<PathBuf>) -> Self {
        Self {
            search_dirs,
            active: None,
            runtime: None,
            last_error: None,
            reload_count: 0,
        }
    }

    pub fn active(&self) -> Option<&LoadedMirxTheme> {
        self.active.as_ref()
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn reload_count(&self) -> u64 {
        self.reload_count
    }

    pub fn unload(&mut self) {
        if let Some(mut rt) = self.runtime.take() {
            rt.teardown_module();
        }
        self.active = None;
        self.last_error = None;
    }

    /// Scans all configured theme directories for `*.mirx` modules.
    pub fn discover_themes(&self) -> Vec<MirxThemeEntry> {
        let mut found = Vec::new();
        for dir in &self.search_dirs {
            let Ok(entries) = fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("mirx"))
                {
                    let meta = fs::metadata(&path).ok();
                    let name = path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "theme".to_string());
                    found.push(MirxThemeEntry {
                        name,
                        path,
                        modified: meta.as_ref().and_then(|m| m.modified().ok()),
                        size_bytes: meta.map_or(0, |m| m.len()),
                    });
                }
            }
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        found
    }

    /// Verifies, instantiates, and mounts a `.mirx` package with fault containment.
    pub fn load_file(&mut self, path: &Path) -> Result<&LoadedMirxTheme, String> {
        let raw_bytes = fs::read(path).map_err(|e| {
            let msg = format!("failed to read {}: {e}", path.display());
            self.last_error = Some(msg.clone());
            msg
        })?;

        let report = inspect_mirx(&raw_bytes).map_err(|e| {
            let msg = format!("mirvm verification rejected {}: {e}", path.display());
            self.last_error = Some(msg.clone());
            msg
        })?;

        let meta = Module::probe_mirx(&raw_bytes).map_err(|e| {
            let msg = format!("mirvm probe failed for {}: {e}", path.display());
            self.last_error = Some(msg.clone());
            msg
        })?;

        let module = Module::from_mirx(raw_bytes.clone()).map_err(|e| {
            let msg = format!("mirvm module load failed for {}: {e}", path.display());
            self.last_error = Some(msg.clone());
            msg
        })?;

        let compose_name = pick_compose_export(&meta.composes);
        let mut rt = MirxRuntimeState::new(320, 320).map_err(|e| {
            self.last_error = Some(e.clone());
            e
        })?;

        let module_id = rt
            .app
            .load_module(&module)
            .map_err(|e| {
                let msg = format!("mirvm instantiate failed for {}: {e}", path.display());
                self.last_error = Some(msg.clone());
                msg
            })?
            .id();
        rt.module_id = Some(module_id);
        rt.bind_telemetry_model(module_id);

        if let Some(ref entry) = compose_name {
            match VmRuntime::mount(&mut rt.app.world, rt.root, module_id, entry, &[]) {
                Ok(mid) => rt.mount_id = Some(mid),
                Err(e) => {
                    rt.teardown_module();
                    let msg = format!("mirvm mount('{entry}') failed for {}: {e}", path.display());
                    self.last_error = Some(msg.clone());
                    return Err(msg);
                }
            }
        }

        rt.app.world.mark_subtree_dirty(rt.root);
        let _ = rt.app.tick();
        if let Some(trap_msg) = rt.take_trap_error() {
            rt.teardown_module();
            self.last_error = Some(trap_msg.clone());
            return Err(trap_msg);
        }

        if let Some(mut old) = self.runtime.take() {
            old.teardown_module();
        }
        self.runtime = Some(rt);

        let modified = fs::metadata(path).ok().and_then(|m| m.modified().ok());
        self.active = Some(LoadedMirxTheme {
            path: path.to_path_buf(),
            modified,
            report,
            compose_name,
            raw_bytes,
        });
        self.last_error = None;
        self.reload_count += 1;
        Ok(self.active.as_ref().expect("active just set"))
    }

    /// Checks whether the active `.mirx` file changed on disk and hot-reloads it in place.
    /// If the updated module fails verification or reload, preserves the previous working theme.
    pub fn poll_hot_reload(&mut self) -> Result<bool, String> {
        let (path, prev_mtime) = match self.active {
            Some(ref a) => (a.path.clone(), a.modified),
            None => return Ok(false),
        };
        let curr_mtime = fs::metadata(&path).ok().and_then(|m| m.modified().ok());
        if curr_mtime.is_none() || curr_mtime == prev_mtime {
            return Ok(false);
        }

        let raw_bytes = fs::read(&path).map_err(|e| {
            let msg = format!("hot-reload read failed {}: {e}", path.display());
            self.last_error = Some(msg.clone());
            msg
        })?;
        let report = inspect_mirx(&raw_bytes).map_err(|e| {
            let msg = format!("hot-reload rejected {}: {e}", path.display());
            self.last_error = Some(msg.clone());
            msg
        })?;
        let meta = Module::probe_mirx(&raw_bytes).map_err(|e| {
            let msg = format!("hot-reload probe failed {}: {e}", path.display());
            self.last_error = Some(msg.clone());
            msg
        })?;
        let new_module = Module::from_mirx(raw_bytes.clone()).map_err(|e| {
            let msg = format!("hot-reload load failed {}: {e}", path.display());
            self.last_error = Some(msg.clone());
            msg
        })?;

        if let Some(ref mut rt) = self.runtime {
            if let Some(module_id) = rt.module_id {
                rt.app.reload_module(module_id, &new_module).map_err(|e| {
                    let msg = format!("hot-reload swap failed {}: {e}", path.display());
                    self.last_error = Some(msg.clone());
                    msg
                })?;
                rt.bind_telemetry_model(module_id);
                rt.app.world.mark_subtree_dirty(rt.root);
                let _ = rt.app.tick();
                if let Some(trap_msg) = rt.take_trap_error() {
                    self.last_error = Some(trap_msg.clone());
                    return Err(trap_msg);
                }
            }
        }

        if let Some(ref mut active) = self.active {
            active.modified = curr_mtime;
            active.report = report;
            active.compose_name = pick_compose_export(&meta.composes);
            active.raw_bytes = raw_bytes;
        }
        self.last_error = None;
        self.reload_count += 1;
        Ok(true)
    }

    /// Executes one frame of the active `.mirx` module, injecting live telemetry,
    /// rendering `mirui` vector shapes/layout without bitmap fonts, and overlaying
    /// smooth anti-aliased TrueType text at each `Text` widget's computed rect.
    pub fn render_frame(
        &mut self,
        width: u16,
        height: u16,
        snap: &TelemetrySnapshot,
        unit: TempUnit,
        background_rgb: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        let Some(ref mut rt) = self.runtime else {
            return Err("no active .mirx runtime".to_string());
        };
        rt.resize(width, height);
        rt.frame_tick = rt.frame_tick.wrapping_add(1);
        rt.push_telemetry(snap, unit)?;

        let dt_ns = rt.last_tick_at.elapsed().as_nanos().min(200_000_000) as u64;
        rt.last_tick_at = Instant::now();
        let _ = rt.app.advance_frames(dt_ns);
        let _ = rt.app.tick();
        if let Some(trap_msg) = rt.take_trap_error() {
            self.last_error = Some(trap_msg.clone());
            return Err(trap_msg);
        }

        // Suppress mirui's embedded bitmap font via NodeOpacity(0) while preserving flex layout
        // and original Style::text_color so smooth anti-aliased TrueType renders with zero ghosting.
        let mut newly_suppressed = false;
        let mut text_entities = Vec::new();
        rt.app.world.for_each_stable::<Text>(|_world, entity| {
            text_entities.push(entity);
        });
        for &entity in &text_entities {
            if rt.app.world.get::<NodeOpacity>(entity).is_none_or(|o| o.0 != 0) {
                rt.app.world.insert(entity, NodeOpacity(0));
                rt.app.world.invalidate_visual(entity);
                newly_suppressed = true;
            }
        }
        if newly_suppressed {
            let _ = rt.app.tick();
        }

        // Collect all Text widget overlays using computed layout bounds & reactive content.
        let mut text_overlays: Vec<(i32, i32, u32, u32, String, f32, [u8; 3])> = Vec::new();
        let default_theme = Theme::default();
        for entity in text_entities {
            let (rect_opt, text_str, style_opt, parent_rect_opt) = {
                let rect = rt.app.world.get::<ComputedRect>(entity).map(|r| r.0);
                let txt = rt
                    .app
                    .world
                    .get::<Text>(entity)
                    .map(|t| t.resolve(None).into_owned());
                let style = rt.app.world.get::<Style>(entity).cloned();
                let prect = rt
                    .app
                    .world
                    .get::<Parent>(entity)
                    .and_then(|p| rt.app.world.get::<ComputedRect>(p.0))
                    .map(|r| r.0);
                (rect, txt, style, prect)
            };
            if let (Some(r), Some(msg)) = (rect_opt, text_str) {
                let (font_px, col) = if let Some(ref st) = style_opt {
                    let px = match st.font_size {
                        FontSize::Pixels(p) => p as f32,
                        _ => 15.0,
                    };
                    let c = st
                        .text_color
                        .map(|tc| tc.resolve(&default_theme))
                        .unwrap_or(Color::rgba(240, 246, 255, 255));
                    (px, [c.r, c.g, c.b])
                } else {
                    (15.0, [240, 246, 255])
                };
                // Center horizontally across parent bounds when wider, and only adopt parent
                // vertical bounds when the parent is a tight single-line card container.
                let self_y = r.y.to_int();
                let self_h = r.h.to_int().max(font_px.ceil() as i32 + 4).max(1);
                let (tx, ty, tw, th) = if let Some(pr) = parent_rect_opt {
                    let pw = pr.w.to_int();
                    let ph = pr.h.to_int();
                    let (hx, hw) = if pw > r.w.to_int() && pw <= width as i32 {
                        (pr.x.to_int(), pw.max(1) as u32)
                    } else {
                        (r.x.to_int(), r.w.to_int().max(1) as u32)
                    };
                    let tight_limit = r.h.to_int().max(font_px.ceil() as i32) * 3;
                    let (vy, vh) = if ph > 0 && ph <= tight_limit {
                        (pr.y.to_int(), ph.max(1) as u32)
                    } else {
                        (self_y, self_h as u32)
                    };
                    (hx, vy, hw, vh)
                } else {
                    (
                        r.x.to_int(),
                        self_y,
                        r.w.to_int().max(1) as u32,
                        self_h as u32,
                    )
                };
                if !msg.is_empty() {
                    text_overlays.push((tx, ty, tw, th, msg, font_px, col));
                }
            }
        }

        let w = width as usize;
        let h = height as usize;
        let mut out_rgb = if let Some(bg) = background_rgb {
            if bg.len() == w * h * 3 {
                bg.to_vec()
            } else {
                default_obsidian_bg(w, h)
            }
        } else {
            default_obsidian_bg(w, h)
        };

        let rgba = rt.app.backend.pixels();
        let px_count = (w * h).min(rgba.len() / 4);
        for i in 0..px_count {
            let a = rgba[i * 4 + 3] as u32;
            if a == 0 {
                continue;
            }
            let inv = 255 - a;
            let dst = i * 3;
            out_rgb[dst] = ((rgba[i * 4] as u32 * a + out_rgb[dst] as u32 * inv) / 255) as u8;
            out_rgb[dst + 1] =
                ((rgba[i * 4 + 1] as u32 * a + out_rgb[dst + 1] as u32 * inv) / 255) as u8;
            out_rgb[dst + 2] =
                ((rgba[i * 4 + 2] as u32 * a + out_rgb[dst + 2] as u32 * inv) / 255) as u8;
        }

        for (tx, ty, tw, th, msg, px, col) in text_overlays {
            crate::text_render::draw_text_aa_styled(
                &mut out_rgb,
                width as u32,
                height as u32,
                &msg,
                tx,
                ty,
                tw,
                th,
                px,
                col,
                "",
                true,
                true,
            );
        }
        Ok(out_rgb)
    }

    /// Invokes a named function on the currently loaded `.mirx` module with live telemetry set
    /// (useful for custom scripts and integration tests).
    pub fn call_fn(
        &mut self,
        fn_name: &str,
        args: &[Val],
        snap: &TelemetrySnapshot,
        unit: TempUnit,
    ) -> Result<Val, String> {
        let Some(ref mut rt) = self.runtime else {
            return Err("no active .mirx runtime".to_string());
        };
        let Some(module_id) = rt.module_id else {
            return Err("no active .mirx module".to_string());
        };
        rt.push_telemetry(snap, unit)?;
        rt.app
            .call_module_fn(module_id, fn_name, args)
            .map_err(|e| format!("mirvm call '{fn_name}' failed: {e}"))
    }
}

fn pick_compose_export(composes: &[String]) -> Option<String> {
    for preferred in ["main", "root", "theme"] {
        if composes.iter().any(|c| c == preferred) {
            return Some(preferred.to_string());
        }
    }
    composes.first().cloned()
}

fn default_obsidian_bg(w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 3];
    for y in 0..h {
        let t = y as f32 / (h.max(1) as f32);
        let r = (10.0 - 5.0 * t).round() as u8;
        let g = (14.0 - 6.0 * t).round() as u8;
        let b = (24.0 - 10.0 * t).round() as u8;
        for x in 0..w {
            let i = (y * w + x) * 3;
            out[i] = r;
            out[i + 1] = g;
            out[i + 2] = b;
        }
    }
    out
}

/// Builds a real, executable, reactive `320×320` `.mirx` telemetry theme package
/// demonstrating `mirvm 0.64` models, live formatting, and `mirui 0.64` layout widgets.
pub fn build_demo_telemetry_mirx(title: &str) -> Result<Vec<u8>, String> {
    let mut b = ModuleBuilder::new().with_capabilities(
        CapabilityMask::UI_TREE
            .union(CapabilityMask::MODELS)
            .union(CapabilityMask::HOST_WRITE),
    );
    b.set_module_name("aigo_vm_telemetry");

    // Observed Telemetry model synced automatically each frame by MirxThemeManager.
    b.add_model(
        "Telemetry",
        false,
        &[
            ("cpu_usage", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)),  // 0
            ("gpu_temp", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)),   // 1
            ("gpu_usage", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)),  // 2
            ("gpu_power", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)),  // 3
            ("mem_usage", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)),  // 4
            ("clock_hour", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)), // 5
            ("clock_min", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)),  // 6
            ("clock_sec", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)),  // 7
            ("frame_tick", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)), // 8
        ],
    );

    let mirui_desc = mirui::api::Mirui::description();
    let m_dep = b.add_native_dependency(
        mirui_desc.namespace,
        mirui_desc.version,
        mirui_desc.fingerprint,
    );
    let lang_dep = b.add_native_dependency(mirvm::lang::NAMESPACE, 0, 0);
    let fmt_i32 = b.add_native_import(
        lang_dep,
        mirvm::lang::intrinsic_id("fmt::i32").ok_or("missing fmt::i32")?,
        6,
        0,
    );
    let apply_text_id = mirui_desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::Fn { item, .. } if item.name == "apply_text_str" => Some(id),
            _ => None,
        })
        .ok_or("missing mirui::apply_text_str")?;
    let apply_text = b.add_native_import(m_dep, apply_text_id, 2, 1);

    let spawn_col = spawn_widget_fn(&mut b, m_dep, "Column")?;
    let spawn_text = spawn_widget_fn(&mut b, m_dep, "Text")?;

    // Formatting constants for mirvm::lang::fmt::i32
    let c_fill_space = b.add_const(Val::u32(' ' as u32));
    let c_flags_plain = b.add_const(Val::u32(0));
    let c_flags_zero = b.add_const(Val::u32(1 << 4));
    let c_w0 = b.add_const(Val::u32(0));
    let c_w2 = b.add_const(Val::u32(2));
    let c_no_prec = b.add_const(Val::u32(u32::MAX));

    // String constants
    let s_title = b.add_str(title);
    let c_title = b.add_const(Val::const_str(s_title));
    let s_sub = b.add_str("mirvm 0.64 Live Sandbox");
    let c_sub = b.add_const(Val::const_str(s_sub));
    let add_sc = |b: &mut ModuleBuilder, s: &str| {
        let si = b.add_str(s);
        b.add_const(Val::const_str(si))
    };
    let c_empty = add_sc(&mut b, "");
    let c_colon = add_sc(&mut b, ":");
    let c_cpu_pre = add_sc(&mut b, "CPU LOAD   ");
    let c_pct = add_sc(&mut b, "%");
    let c_gpu_pre = add_sc(&mut b, "GPU   ");
    let c_deg_sep = add_sc(&mut b, "°C  ·  ");
    let c_watt = add_sc(&mut b, "W");
    let c_mem_pre = add_sc(&mut b, "MEMORY     ");
    let c_load_pre = add_sc(&mut b, "GPU LOAD   ");

    let eff_flags = FunctionFlags(FunctionFlags::EFFECT.0 | FunctionFlags::SCOPED_STRINGS.0);
    let eff_slots = FunctionSlots {
        param_slots: 2,
        ret_slots: 0,
        local_slots: 2,
        max_stack: 12,
    };

    // Reactive Clock: "HH:MM:SS"
    let fn_clock = b.add_function_slots(
        "render_clock",
        eff_flags,
        eff_slots,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, c_empty),
            Inst::op(Op::StrNew),
            Inst::op(Op::Dup),
            Inst::new(Op::ModelLoadField, 0xff, 5),
            Inst::new(Op::PushConst, 0, c_fill_space),
            Inst::new(Op::PushConst, 0, c_flags_zero),
            Inst::new(Op::PushConst, 0, c_w2),
            Inst::new(Op::PushConst, 0, c_no_prec),
            Inst::new(Op::NativeCall, 0, fmt_i32),
            Inst::op(Op::Dup),
            Inst::new(Op::PushConst, 0, c_colon),
            Inst::op(Op::StrPush),
            Inst::op(Op::Dup),
            Inst::new(Op::ModelLoadField, 0xff, 6),
            Inst::new(Op::PushConst, 0, c_fill_space),
            Inst::new(Op::PushConst, 0, c_flags_zero),
            Inst::new(Op::PushConst, 0, c_w2),
            Inst::new(Op::PushConst, 0, c_no_prec),
            Inst::new(Op::NativeCall, 0, fmt_i32),
            Inst::op(Op::Dup),
            Inst::new(Op::PushConst, 0, c_colon),
            Inst::op(Op::StrPush),
            Inst::op(Op::Dup),
            Inst::new(Op::ModelLoadField, 0xff, 7),
            Inst::new(Op::PushConst, 0, c_fill_space),
            Inst::new(Op::PushConst, 0, c_flags_zero),
            Inst::new(Op::PushConst, 0, c_w2),
            Inst::new(Op::PushConst, 0, c_no_prec),
            Inst::new(Op::NativeCall, 0, fmt_i32),
            Inst::new(Op::NativeCall, 0, apply_text),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ],
    );

    // Reactive CPU: "CPU LOAD   XX%"
    let fn_cpu = b.add_function_slots(
        "render_cpu",
        eff_flags,
        eff_slots,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, c_cpu_pre),
            Inst::op(Op::StrNew),
            Inst::op(Op::Dup),
            Inst::new(Op::ModelLoadField, 0xff, 0),
            Inst::new(Op::PushConst, 0, c_fill_space),
            Inst::new(Op::PushConst, 0, c_flags_plain),
            Inst::new(Op::PushConst, 0, c_w0),
            Inst::new(Op::PushConst, 0, c_no_prec),
            Inst::new(Op::NativeCall, 0, fmt_i32),
            Inst::op(Op::Dup),
            Inst::new(Op::PushConst, 0, c_pct),
            Inst::op(Op::StrPush),
            Inst::new(Op::NativeCall, 0, apply_text),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ],
    );

    // Reactive GPU Temp & Power: "GPU TEMP   XXC  /  XXW"
    let fn_gpu = b.add_function_slots(
        "render_gpu",
        eff_flags,
        eff_slots,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, c_gpu_pre),
            Inst::op(Op::StrNew),
            Inst::op(Op::Dup),
            Inst::new(Op::ModelLoadField, 0xff, 1),
            Inst::new(Op::PushConst, 0, c_fill_space),
            Inst::new(Op::PushConst, 0, c_flags_plain),
            Inst::new(Op::PushConst, 0, c_w0),
            Inst::new(Op::PushConst, 0, c_no_prec),
            Inst::new(Op::NativeCall, 0, fmt_i32),
            Inst::op(Op::Dup),
            Inst::new(Op::PushConst, 0, c_deg_sep),
            Inst::op(Op::StrPush),
            Inst::op(Op::Dup),
            Inst::new(Op::ModelLoadField, 0xff, 3),
            Inst::new(Op::PushConst, 0, c_fill_space),
            Inst::new(Op::PushConst, 0, c_flags_plain),
            Inst::new(Op::PushConst, 0, c_w0),
            Inst::new(Op::PushConst, 0, c_no_prec),
            Inst::new(Op::NativeCall, 0, fmt_i32),
            Inst::op(Op::Dup),
            Inst::new(Op::PushConst, 0, c_watt),
            Inst::op(Op::StrPush),
            Inst::new(Op::NativeCall, 0, apply_text),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ],
    );

    // Reactive GPU Load: "GPU LOAD   XX%"
    let fn_gpu_load = b.add_function_slots(
        "render_gpu_load",
        eff_flags,
        eff_slots,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, c_load_pre),
            Inst::op(Op::StrNew),
            Inst::op(Op::Dup),
            Inst::new(Op::ModelLoadField, 0xff, 2),
            Inst::new(Op::PushConst, 0, c_fill_space),
            Inst::new(Op::PushConst, 0, c_flags_plain),
            Inst::new(Op::PushConst, 0, c_w0),
            Inst::new(Op::PushConst, 0, c_no_prec),
            Inst::new(Op::NativeCall, 0, fmt_i32),
            Inst::op(Op::Dup),
            Inst::new(Op::PushConst, 0, c_pct),
            Inst::op(Op::StrPush),
            Inst::new(Op::NativeCall, 0, apply_text),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ],
    );

    // Reactive RAM: "MEMORY     XX%"
    let fn_mem = b.add_function_slots(
        "render_mem",
        eff_flags,
        eff_slots,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, c_mem_pre),
            Inst::op(Op::StrNew),
            Inst::op(Op::Dup),
            Inst::new(Op::ModelLoadField, 0xff, 4),
            Inst::new(Op::PushConst, 0, c_fill_space),
            Inst::new(Op::PushConst, 0, c_flags_plain),
            Inst::new(Op::PushConst, 0, c_w0),
            Inst::new(Op::PushConst, 0, c_no_prec),
            Inst::new(Op::NativeCall, 0, fmt_i32),
            Inst::op(Op::Dup),
            Inst::new(Op::PushConst, 0, c_pct),
            Inst::op(Op::StrPush),
            Inst::new(Op::NativeCall, 0, apply_text),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ],
    );

    // Styling constants
    let c_320 = b.add_const(Val::dimension_px(320));
    let c_296 = b.add_const(Val::dimension_px(296));
    let c_276 = b.add_const(Val::dimension_px(276));
    let c_12 = b.add_const(Val::dimension_px(12));
    let c_8 = b.add_const(Val::dimension_px(8));
    let c_h_card = b.add_const(Val::dimension_px(40));
    let c_bg_root = b.add_const(Val::color(Color::rgba(10, 14, 22, 255)));
    let c_bg_card = b.add_const(Val::color(Color::rgba(18, 26, 40, 255)));
    let c_border = b.add_const(Val::color(Color::rgba(0, 210, 255, 255)));
    let c_border_dim = b.add_const(Val::color(Color::rgba(42, 62, 92, 255)));
    let c_bw2 = b.add_const(Val::fixed(Fixed::from_int(2)));
    let c_bw1 = b.add_const(Val::fixed(Fixed::from_int(1)));
    let c_rad16 = b.add_const(Val::fixed(Fixed::from_int(16)));
    let c_rad10 = b.add_const(Val::fixed(Fixed::from_int(10)));
    let c_cyan = b.add_const(Val::color(Color::rgba(0, 220, 255, 255)));
    let c_green = b.add_const(Val::color(Color::rgba(46, 232, 138, 255)));
    let c_amber = b.add_const(Val::color(Color::rgba(255, 198, 72, 255)));
    let c_violet = b.add_const(Val::color(Color::rgba(168, 136, 255, 255)));
    let c_white = b.add_const(Val::color(Color::rgba(240, 246, 255, 255)));
    let c_muted = b.add_const(Val::color(Color::rgba(130, 152, 184, 255)));
    let c_fs24 = b.add_const(Val::u32(24));
    let c_fs18 = b.add_const(Val::u32(18));
    let c_fs16 = b.add_const(Val::u32(16));
    let c_fs12 = b.add_const(Val::u32(12));
    let c_center = b.add_const(Val::u32(2)); // AlignItems::Center / JustifyContent::Center (0=Start, 1=End, 2=Center, 3=Stretch)

    let mut ops = vec![
        // Outer 320x320 dark obsidian frame
        BlueprintOp::SpawnNative { fn_idx: spawn_col },
        BlueprintOp::SetConstProp { prop_id: PropId::Width as u16, const_idx: c_320 },
        BlueprintOp::SetConstProp { prop_id: PropId::Height as u16, const_idx: c_320 },
        BlueprintOp::SetConstProp { prop_id: PropId::BackgroundColor as u16, const_idx: c_bg_root },
        BlueprintOp::SetConstProp { prop_id: PropId::BorderColor as u16, const_idx: c_border },
        BlueprintOp::SetConstProp { prop_id: PropId::BorderWidth as u16, const_idx: c_bw2 },
        BlueprintOp::SetConstProp { prop_id: PropId::BorderRadius as u16, const_idx: c_rad16 },
        BlueprintOp::SetConstProp { prop_id: PropId::AlignItems as u16, const_idx: c_center },
        BlueprintOp::SetConstProp { prop_id: PropId::JustifyContent as u16, const_idx: c_center },
        BlueprintOp::SetConstProp { prop_id: PropId::RowGap as u16, const_idx: c_8 },
        // Inner column container
        BlueprintOp::SpawnNative { fn_idx: spawn_col },
        BlueprintOp::SetConstProp { prop_id: PropId::Width as u16, const_idx: c_296 },
        BlueprintOp::SetConstProp { prop_id: PropId::AlignItems as u16, const_idx: c_center },
        BlueprintOp::SetConstProp { prop_id: PropId::RowGap as u16, const_idx: c_8 },
        // Title
        BlueprintOp::SpawnNative { fn_idx: spawn_text },
        BlueprintOp::SetConstProp { prop_id: PropId::TextContent as u16, const_idx: c_title },
        BlueprintOp::SetConstProp { prop_id: PropId::FontSize as u16, const_idx: c_fs18 },
        BlueprintOp::SetConstProp { prop_id: PropId::TextColor as u16, const_idx: c_cyan },
        BlueprintOp::PopWidget,
        // Live Clock
        BlueprintOp::SpawnNative { fn_idx: spawn_text },
        BlueprintOp::SetConstProp { prop_id: PropId::FontSize as u16, const_idx: c_fs24 },
        BlueprintOp::SetConstProp { prop_id: PropId::TextColor as u16, const_idx: c_white },
        BlueprintOp::BindNativeProp { fn_idx: fn_clock, role: PropertyEffectRole::Display },
        BlueprintOp::PopWidget,
    ];

    for (render_fn, text_col) in [
        (fn_cpu, c_cyan),
        (fn_gpu, c_green),
        (fn_gpu_load, c_amber),
        (fn_mem, c_violet),
    ] {
        ops.extend([
            BlueprintOp::SpawnNative { fn_idx: spawn_col },
            BlueprintOp::SetConstProp { prop_id: PropId::Width as u16, const_idx: c_276 },
            BlueprintOp::SetConstProp { prop_id: PropId::Height as u16, const_idx: c_h_card },
            BlueprintOp::SetConstProp { prop_id: PropId::BackgroundColor as u16, const_idx: c_bg_card },
            BlueprintOp::SetConstProp { prop_id: PropId::BorderColor as u16, const_idx: c_border_dim },
            BlueprintOp::SetConstProp { prop_id: PropId::BorderWidth as u16, const_idx: c_bw1 },
            BlueprintOp::SetConstProp { prop_id: PropId::BorderRadius as u16, const_idx: c_rad10 },
            BlueprintOp::SetConstProp { prop_id: PropId::AlignItems as u16, const_idx: c_center },
            BlueprintOp::SetConstProp { prop_id: PropId::JustifyContent as u16, const_idx: c_center },
            BlueprintOp::SpawnNative { fn_idx: spawn_text },
            BlueprintOp::SetConstProp { prop_id: PropId::FontSize as u16, const_idx: c_fs16 },
            BlueprintOp::SetConstProp { prop_id: PropId::TextColor as u16, const_idx: text_col },
            BlueprintOp::BindNativeProp { fn_idx: render_fn, role: PropertyEffectRole::Display },
            BlueprintOp::PopWidget,
            BlueprintOp::PopWidget,
        ]);
    }

    ops.extend([
        BlueprintOp::SpawnNative { fn_idx: spawn_text },
        BlueprintOp::SetConstProp { prop_id: PropId::TextContent as u16, const_idx: c_sub },
        BlueprintOp::SetConstProp { prop_id: PropId::FontSize as u16, const_idx: c_fs12 },
        BlueprintOp::SetConstProp { prop_id: PropId::TextColor as u16, const_idx: c_muted },
        BlueprintOp::PopWidget,
        BlueprintOp::PopWidget, // inner column
        BlueprintOp::PopWidget, // outer frame
        BlueprintOp::End,
    ]);
    let _ = c_12;

    let bp_idx = b.add_blueprint(ops);
    let compose_fn = b.add_function(
        "main",
        FunctionFlags::COMPOSE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, bp_idx),
            Inst::op(Op::ReturnVal),
        ],
    );
    b.add_export(ExportKind::Compose, "main", compose_fn, 0);

    b.encode_mirx()
        .map_err(|e| format!("failed to encode demo .mirx package: {e}"))
}

fn spawn_widget_fn(b: &mut ModuleBuilder, m_dep: u16, widget_name: &str) -> Result<u16, String> {
    let desc = mirui::api::Mirui::description();
    let callable_id = desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::WidgetSpawn(w) if w.name == widget_name => Some(id),
            _ => None,
        })
        .ok_or_else(|| format!("missing WidgetSpawn for {widget_name}"))?;
    let imp = b.add_native_import(m_dep, callable_id, 1, 1);
    Ok(b.add_function(
        widget_name,
        FunctionFlags::NONE,
        1,
        1,
        2,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, imp),
            Inst::op(Op::ReturnVal),
        ],
    ))
}
