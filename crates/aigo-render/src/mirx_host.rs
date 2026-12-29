//! Track B dynamic `.mirx` plugin theme manager and sandboxed execution engine
//! powered by `mirvm 0.65` + `mirui 0.65` headless rendering.
//!
//! Features:
//! - Directory discovery for `*.mirx` modules.
//! - Strict bytecode verification (`inspect_mirx` + `Module::from_mirx`) with fuel limits.
//! - Read-only `"aigo"` `NativeApi` host bridge exposing live hardware telemetry getters
//!   (never exposes fan/pump/HID write APIs to scripts).
//! - Automatic reactive `Telemetry` model binding (updated each frame via `set_model_field`).
//! - Staged hot reload in a fresh runtime with fault containment
//!   (corrupt edits or VM traps preserve safety and fall back cleanly to Track A JSON).
//! - Built-in [`build_demo_telemetry_mirx`] generator producing a real reactive `.mirx` theme.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use aigo_telemetry::{TelemetryMask, TelemetrySnapshot, TempUnit};
use mirui::api::{CallableRef, NativeApi};
use mirui::app::{App, HeadlessFlush, SwRendererFactory};
use mirui::ecs::Entity;
use mirui::prelude::{LayoutStyle, Position};
use mirui::schema::prop::{PropId, PropertyEffectRole};
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::{Color, Dimension, Fixed};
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
    static CURRENT_TELEMETRY: RefCell<(TelemetrySnapshot, TempUnit,u32)> =
        RefCell::new((TelemetrySnapshot::default(), TempUnit::Celsius,0));
}

fn with_tel(kind: TelemetryFieldKind) -> i32 {
    CURRENT_TELEMETRY.with(|cell| {
        let g = cell.borrow();
        if g.2 & (1u32 << kind as u32) == 0 {
            return -1;
        }
        kind.value(&g.0, g.1, 0)
    })
}

fn parse_hms_part(hms: &str, idx: usize) -> i32 {
    hms.split(':')
        .nth(idx)
        .and_then(|p| p.parse::<i32>().ok())
        .unwrap_or(0)
}

mod bindings;
pub use bindings::aigo_api;
use bindings::TelemetryFieldKind;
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
    mask: TelemetryMask,
    allowed: u32,
}

impl MirxRuntimeState {
    fn new(width: u16, height: u16) -> Result<Self, String> {
        let mut app = App::headless(width, height);
        let vm = VmRuntime::new()
            .with_vm_limits(mirvm::VmLimits {
                fuel_per_callback: MIRX_FUEL_BUDGET,
                predecode_instructions: 16_384,
                string_bytes: 32 * 1024,
                heap_bytes: 16 * 1024,
                asset_bytes: 2 * 1024 * 1024,
                ..mirvm::VmLimits::desktop()
            })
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
            mask: TelemetryMask::ALL,
            allowed: u32::MAX,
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
            let declared = rt.find_model_slot(module_id, "AigoTelemetryV1");
            let slot_id = declared
                .or_else(|| rt.find_model_slot(module_id, "Telemetry"))
                .or_else(|| rt.find_model_slot(module_id, "AigoTelemetry"))?;
            let slot = rt.get_model_slot(slot_id)?;
            let mut fields = Vec::new();
            for (idx, field) in slot.fields.iter().enumerate() {
                if let Some(kind) = TelemetryFieldKind::from_name(&field.name) {
                    fields.push((idx as u16, kind));
                }
            }
            if declared.is_some() {
                self.mask = TelemetryMask::NONE;
                self.allowed = 0;
                for &(_, kind) in &fields {
                    self.mask |= kind.mask();
                    self.allowed |= 1u32 << kind as u32;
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
            *cell.borrow_mut() = (snap.clone(), unit, self.allowed);
        });
        let Some((slot_id, ref fields)) = self.telemetry_binding else {
            return Ok(());
        };
        for &(field_idx, kind) in fields {
            let val = kind.value(snap, unit, self.frame_tick);
            if let Err(err) =
                VmRuntime::set_model_field(&mut self.app.world, slot_id, field_idx, Val::i32(val))
            {
                return Err(format!("mirvm telemetry field sync failed: {err}"));
            }
        }
        Ok(())
    }
}

/// Discovered `.mirx` theme entry on disk.
#[derive(Debug, Clone, PartialEq)]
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
    failures: u8,
    text_count: usize,
    node_count: usize,
    unavailable: bool,
    rejected: Option<(std::time::SystemTime, u64)>,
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
            failures: 0,
            text_count: 0,
            node_count: 0,
            unavailable: false,
            rejected: None,
        }
    }

    pub fn active(&self) -> Option<&LoadedMirxTheme> {
        self.active.as_ref()
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn telemetry_mask(&self) -> TelemetryMask {
        self.runtime.as_ref().map_or(TelemetryMask::ALL, |r| r.mask)
    }

    pub fn paused(&self) -> bool {
        self.failures >= 3
    }
    pub fn node_count(&self) -> usize {
        self.node_count
    }
    pub fn text_count(&self) -> usize {
        self.text_count
    }
    pub fn retry_active(&mut self) -> Result<bool, String> {
        let Some(path) = self.active.as_ref().map(|a| a.path.clone()) else {
            return Ok(false);
        };
        self.load_file(&path)?;
        Ok(true)
    }

    pub fn reload_count(&self) -> u64 {
        self.reload_count
    }

    pub fn unload(&mut self) {
        if let Some(mut rt) = self.runtime.take() {
            rt.teardown_module();
        }
        self.failures = 0;
        self.node_count = 0;
        self.text_count = 0;
        self.unavailable = false;
        self.rejected = None;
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
        use std::io::Read;
        const LIMIT: u64 = 4 * 1024 * 1024;
        let mut raw_bytes = Vec::new();
        fs::File::open(path)
            .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut raw_bytes))
            .map_err(|e| {
                let msg = format!("failed to read {}: {e}", path.display());
                self.last_error = Some(msg.clone());
                msg
            })?;

        if raw_bytes.len() as u64 > LIMIT {
            self.last_error = Some("module exceeds 4 MiB".into());
            return Err("module exceeds 4 MiB".into());
        }
        let report = inspect_mirx(&raw_bytes).map_err(|e| {
            let msg = format!("mirvm verification rejected {}: {e}", path.display());
            self.last_error = Some(msg.clone());
            msg
        })?;

        if report.blueprint_count > 512 || report.bundle_asset_count > 32 || report.model_count > 32
        {
            self.last_error = Some("VM package budget exceeded".into());
            return Err("VM package budget exceeded".into());
        }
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

        verify_callback_exits(&module).inspect_err(|e| self.last_error = Some(e.clone()))?;
        let compose_name = pick_compose_export(&meta.composes);
        if compose_name.is_none() {
            let error = "VM theme has no compose export".to_owned();
            self.last_error = Some(error.clone());
            return Err(error);
        }
        let mut rt = MirxRuntimeState::new(320, 320).inspect_err(|e| {
            self.last_error = Some(e.clone());
        })?;

        // The candidate must not observe thread-local data left by another module.
        CURRENT_TELEMETRY.with(|cell| cell.borrow_mut().2 = 0);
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
        rt.push_telemetry(&TelemetrySnapshot::default(), TempUnit::Celsius)
            .inspect_err(|e| self.last_error = Some(e.clone()))?;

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

        let mut entities = 0;
        rt.app.world.for_each_stable::<Parent>(|_, _| entities += 1);
        if entities > 1024 {
            rt.teardown_module();
            self.last_error = Some("too many UI nodes".into());
            return Err("too many UI nodes".into());
        }
        let mut count = 0;
        let mut oversized = false;
        rt.app.world.for_each_stable::<Text>(|world, entity| {
            count += 1;
            oversized |= world
                .get::<Text>(entity)
                .is_some_and(|t| t.resolve(None).len() > 4096);
        });
        if count > 256 || oversized {
            rt.teardown_module();
            let error = if oversized {
                "VM text size exceeded"
            } else {
                "too many text widgets"
            };
            self.last_error = Some(error.into());
            return Err(error.into());
        }
        // Mounting only exercises frame_tick=0. Preflight the first model
        // update, layout and TrueType overlay before touching the working VM.
        let mut candidate = Self {
            runtime: Some(rt),
            ..Self::default()
        };
        if let Err(error) = candidate.render_once(
            (320, 320),
            &TelemetrySnapshot::default(),
            TempUnit::Celsius,
            None,
            Vec::new(),
        ) {
            candidate.unload();
            self.last_error = Some(error.clone());
            return Err(error);
        }
        self.node_count = candidate.node_count;
        self.text_count = candidate.text_count;
        if let Some(mut old) = self.runtime.take() {
            old.teardown_module();
        }
        self.runtime = candidate.runtime.take();

        let modified = fs::metadata(path).ok().and_then(|m| m.modified().ok());
        self.active = Some(LoadedMirxTheme {
            path: path.to_path_buf(),
            modified,
            report,
            compose_name,
            raw_bytes,
        });
        self.last_error = None;
        self.failures = 0;
        self.unavailable = false;
        self.rejected = None;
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
        let (meta, time) = match fs::metadata(&path).and_then(|m| m.modified().map(|t| (m, t))) {
            Ok(pair) => pair,
            Err(_) if self.unavailable => return Ok(false),
            Err(_) => {
                self.unavailable = true;
                self.rejected = None;
                let message = "Module unavailable. Keeping the last working version.".to_owned();
                self.last_error = Some(message.clone());
                return Err(message);
            }
        };
        // Editors may restore the original timestamp when replacing a deleted file.
        let restored = std::mem::take(&mut self.unavailable);
        if (!restored
            && Some(time) == prev_mtime
            && self
                .active
                .as_ref()
                .is_some_and(|a| a.raw_bytes.len() as u64 == meta.len()))
            || self.rejected == Some((time, meta.len()))
        {
            return Ok(false);
        }
        // Mount into a separate runtime. A trap on the first tick must leave the old VM alive.
        if let Err(e) = self.load_file(&path) {
            self.last_error = Some(e.clone());
            self.rejected = Some((time, meta.len()));
            return Err(e);
        }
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
        self.render_reusing((width, height), snap, unit, background_rgb, Vec::new())
    }

    pub(crate) fn render_reusing(
        &mut self,
        size: (u16, u16),
        snap: &TelemetrySnapshot,
        unit: TempUnit,
        background_rgb: Option<&[u8]>,
        buffer: Vec<u8>,
    ) -> Result<Vec<u8>, String> {
        if self.paused() {
            return Err("VM paused after three failures".into());
        }
        let result = self.render_once(size, snap, unit, background_rgb, buffer);
        if let Err(ref e) = result {
            self.failures = self.failures.saturating_add(1);
            self.last_error = Some(e.clone());
        } else {
            self.failures = 0;
        }
        result
    }
    fn render_once(
        &mut self,
        (width, height): (u16, u16),
        snap: &TelemetrySnapshot,
        unit: TempUnit,
        background_rgb: Option<&[u8]>,
        mut out_rgb: Vec<u8>,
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
        let mut nodes = 0;
        rt.app.world.for_each_stable::<Parent>(|_, _| nodes += 1);
        if nodes > 1024 {
            return Err("VM node budget exceeded".into());
        }
        self.node_count = nodes;
        let mut newly_suppressed = false;
        let mut text_entities = Vec::new();
        rt.app.world.for_each_stable::<Text>(|_world, entity| {
            if text_entities.len() <= 256 {
                text_entities.push(entity);
            }
        });
        if text_entities.len() > 256 {
            return Err("VM text count exceeded".into());
        }
        self.text_count = text_entities.len();
        for &entity in &text_entities {
            if rt
                .app
                .world
                .get::<NodeOpacity>(entity)
                .is_none_or(|o| o.0 != 0)
            {
                rt.app.world.insert(entity, NodeOpacity(0));
                rt.app.world.invalidate_visual(entity);
                newly_suppressed = true;
            }
        }
        if newly_suppressed {
            let _ = rt.app.tick();
            if let Some(error) = rt.take_trap_error() {
                return Err(error);
            }
        }

        // Collect all Text widget overlays using computed layout bounds & reactive content.
        type TextOverlay = (i32, i32, u32, u32, String, f32, [u8; 3]);
        let mut text_overlays: Vec<TextOverlay> = Vec::new();
        let default_theme = Theme::default();
        for entity in text_entities {
            let (rect_opt, text_str, style_opt, parent_rect_opt) = {
                let rect = rt.app.world.get::<ComputedRect>(entity).map(|r| r.0);
                let txt = rt
                    .app
                    .world
                    .get::<Text>(entity)
                    .map(|t| {
                        let value = t.resolve(None);
                        if value.len() > 4096 {
                            return Err("VM text size exceeded".to_string());
                        }
                        Ok(value.into_owned())
                    })
                    .transpose()?;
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
        if let Some(bg) = background_rgb.filter(|bg| bg.len() == w * h * 3) {
            out_rgb.clear();
            out_rgb.extend_from_slice(bg);
        } else {
            out_rgb.resize(w * h * 3, 0);
            default_obsidian_bg(w, h, &mut out_rgb);
        }
        crate::mirui_headless::composite(&mut out_rgb, rt.app.backend.pixels());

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

// mirvm 0.65 stops exhausted callbacks, but OutOfFuel is not a TrapCode.
// Reject bytecode with no reachable exit before replacing the working module.
// Data-dependent loops still rely on the runtime instruction budget.
fn verify_callback_exits(module: &Module) -> Result<(), String> {
    let view = module.view().ok_or("missing verified module")?;
    let mut seen = Vec::new();
    let mut pending = Vec::new();
    for index in 0..view.function_count() {
        let code = view
            .get_function(index)
            .and_then(|header| view.function_code(header))
            .ok_or("invalid function")?;
        let (words, tail) = code.as_chunks::<4>();
        if !tail.is_empty() {
            return Err("unaligned function".into());
        }
        if words.is_empty() {
            continue;
        }
        seen.clear();
        seen.resize(words.len(), false);
        pending.clear();
        pending.push(0usize);
        let mut exit = false;
        while let Some(pc) = pending.pop() {
            if pc >= words.len() || seen[pc] {
                continue;
            }
            seen[pc] = true;
            let inst = Inst::from_bytes(words[pc]).ok_or("invalid instruction")?;
            match inst.op {
                Op::Return | Op::ReturnVal | Op::Ret | Op::Trap => {
                    exit = true;
                    break;
                }
                Op::Switch => {
                    let table = words
                        .get(pc + 1..=pc + 1 + usize::from(inst.imm))
                        .ok_or("invalid switch table")?;
                    for entry in table {
                        let target = Inst::from_bytes(*entry)
                            .filter(|i| i.op == Op::CaseTarget)
                            .ok_or("invalid switch target")?;
                        pending.push(usize::from(target.imm));
                    }
                }
                Op::Jump => pending.push(usize::from(inst.imm)),
                Op::JumpIfFalse | Op::JumpIfTrue => {
                    pending.push(usize::from(inst.imm));
                    pending.push(pc + 1);
                }
                _ => pending.push(pc + 1),
            }
        }
        if !exit {
            return Err(format!(
                "VM function {index} has no reachable exit before fuel exhaustion"
            ));
        }
    }
    Ok(())
}

fn default_obsidian_bg(w: usize, h: usize, out: &mut [u8]) {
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
}

mod demo;
pub use demo::build_demo_telemetry_mirx;

#[test]
fn undeclared_native_fields_are_unavailable_even_with_live_data() {
    let snap = TelemetrySnapshot {
        gpu_usage_pct: Some(82.),
        cpu_usage_pct: 12.,
        ..Default::default()
    };
    CURRENT_TELEMETRY.with(|cell| {
        *cell.borrow_mut() = (
            snap,
            TempUnit::Celsius,
            1 << TelemetryFieldKind::CpuUsage as u32,
        )
    });
    assert_eq!(aigo_api::gpu_usage(), -1);
    assert_eq!(aigo_api::cpu_usage(), 12);
}

#[test]
fn missing_module_restored_with_original_timestamp_reloads_once() {
    let root = std::env::temp_dir().join(format!("aigo-module-restore-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let path = root.join("panel.mirx");
    let parked = root.join("parked");
    fs::write(&path, build_demo_telemetry_mirx("test").unwrap()).unwrap();
    let mut vm = MirxThemeManager::default();
    vm.load_file(&path).unwrap();
    assert!(vm.node_count() > 0);
    for lap in 1..=5 {
        fs::rename(&path, &parked).unwrap();
        assert!(vm.poll_hot_reload().is_err());
        assert!(!vm.poll_hot_reload().unwrap());
        vm.render_frame(320, 320, &Default::default(), TempUnit::Celsius, None)
            .unwrap();
        assert!(vm.last_error().is_some());
        fs::rename(&parked, &path).unwrap();
        assert!(vm.poll_hot_reload().unwrap());
        assert!(!vm.poll_hot_reload().unwrap());
        assert!(vm.last_error().is_none());
        assert_eq!(vm.reload_count(), lap + 1);
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn oversized_module_does_not_replace_runtime() {
    let path = std::env::temp_dir().join(format!("aigo-big-{}.mirx", std::process::id()));
    fs::write(&path, build_demo_telemetry_mirx("safe").unwrap()).unwrap();
    let mut vm = MirxThemeManager::default();
    vm.load_file(&path).unwrap();
    fs::File::create(&path)
        .unwrap()
        .set_len(4 * 1024 * 1024 + 1)
        .unwrap();
    assert!(vm.poll_hot_reload().unwrap_err().contains("4 MiB"));
    assert!(!vm.poll_hot_reload().unwrap());
    assert_eq!(vm.reload_count(), 1);
    assert!(vm
        .render_frame(320, 320, &Default::default(), TempUnit::Celsius, None)
        .is_ok());
    fs::remove_file(path).unwrap();
}

#[test]
fn candidate_asset_and_text_budgets_keep_working_vm_and_allow_repair() {
    use mirvm::ModulePackage;
    let path = std::env::temp_dir().join(format!("aigo-assets-{}.mirx", std::process::id()));
    let demo = Module::from_mirx(build_demo_telemetry_mirx("ok").unwrap()).unwrap();
    let pack = |n: u32| {
        let mut pkg = ModulePackage::new(demo.mrvm_slice());
        for i in 0..n {
            let side = if i < 8 { 128u32 } else { 1 };
            pkg = pkg.with_image_rgba(
                format!("panel_{i}"),
                side,
                side,
                vec![40; (side * side * 4) as usize],
            );
        }
        pkg.encode_mirx().unwrap()
    };
    assert_eq!(
        mirvm::runtime::MAX_BUNDLED_TOTAL_IMAGE_DECODED_BYTES,
        512 * 1024
    );
    assert_eq!(mirvm::runtime::MAX_BUNDLED_IMAGE_DECODED_BYTES, 128 * 1024);
    let single = |width: u32| {
        ModulePackage::new(demo.mrvm_slice())
            .with_image_rgba("panel", width, 128, vec![40; (width * 128 * 4) as usize])
            .encode_mirx()
            .unwrap()
    };
    let valid = pack(8);
    let over = pack(9);
    assert!(over.len() < 4 * 1024 * 1024);
    let mut vm = MirxThemeManager::default();
    fs::write(&path, single(256)).unwrap();
    vm.load_file(&path).unwrap();
    fs::write(&path, &valid).unwrap();
    vm.load_file(&path).unwrap();
    for (bad, reason) in [
        (ModuleBuilder::new().encode_mirx().unwrap(), "no compose"),
        (single(257), "bundled module asset"),
        (over, "bundled module asset"),
        (
            build_demo_telemetry_mirx(&"A".repeat(4097)).unwrap(),
            "text size",
        ),
    ] {
        fs::write(&path, bad).unwrap();
        let error = vm
            .poll_hot_reload()
            .expect_err("over-budget candidate was accepted");
        assert!(error.contains(reason), "{error}");
        assert!(!vm.poll_hot_reload().unwrap());
        assert_eq!(vm.reload_count(), 2);
        assert!(vm.active().unwrap().raw_bytes == valid);
        assert_eq!(
            vm.render_frame(320, 320, &Default::default(), TempUnit::Celsius, None)
                .unwrap()
                .len(),
            320 * 320 * 3
        );
    }
    fs::write(&path, build_demo_telemetry_mirx("repaired").unwrap()).unwrap();
    assert!(vm.poll_hot_reload().unwrap());
    assert!(vm.last_error().is_none());
    fs::remove_file(path).unwrap();
}
