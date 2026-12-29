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
use mirui::schema::prop::{PropId, PropertyEffectRole};
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::{Color, Fixed};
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
mod runtime;
use runtime::MirxRuntimeState;
mod reload;
mod validation;
pub use validation::{validate_module, MAX_MODULE_BYTES};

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
