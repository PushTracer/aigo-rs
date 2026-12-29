//! VM instance, model updates and isolated rendering.
use super::*;

pub(super) struct MirxRuntimeState {
    pub(super) app: App<FramebufSurface<HeadlessFlush>, SwRendererFactory>,
    pub(super) root: Entity,
    width: u16,
    height: u16,
    pub(super) module_id: Option<ModuleId>,
    pub(super) mount_id: Option<MountId>,
    telemetry_binding: Option<(ModelSlotId, Vec<(u16, TelemetryFieldKind)>)>,
    last_tick_at: Instant,
    frame_tick: i32,
    pub(super) mask: TelemetryMask,
    allowed: u32,
}

impl MirxRuntimeState {
    pub(super) fn new(width: u16, height: u16) -> Result<Self, String> {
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
    }

    pub(super) fn teardown_module(&mut self) {
        if let Some(mount_id) = self.mount_id.take() {
            let _ = VmRuntime::unmount(&mut self.app.world, mount_id);
        }
        if let Some(module_id) = self.module_id.take() {
            let _ = self.app.unload_module(module_id);
        }
        self.telemetry_binding = None;
    }

    pub(super) fn bind_telemetry_model(&mut self, module_id: ModuleId) {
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

    pub(super) fn take_trap_error(&mut self) -> Option<String> {
        self.app
            .world
            .resource_mut::<VmRuntime>()
            .and_then(|rt| rt.take_last_trap())
            .map(|t| format!("mirvm trap {:?} at fn {}", t.code, t.function))
    }

    pub(super) fn push_telemetry(
        &mut self,
        snap: &TelemetrySnapshot,
        unit: TempUnit,
    ) -> Result<(), String> {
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

impl MirxThemeManager {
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
    pub(super) fn render_once(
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
