//! `mirui 0.64` headless rendering pipeline, dual-track JSON OSD themes + editor,
//! and `mirvm 0.64` `.mirx` dynamic theme host for AIGO-RS.

pub mod bitmap_font;
pub mod editor;
pub mod mirui_headless;
pub mod mirx_host;
pub mod pipeline;
pub mod text_render;
pub mod theme;

pub use editor::OsdEditorState;
pub use mirui_headless::{encode_frame_jpeg, MiruiHeadlessSurface};
pub use mirx_host::{build_demo_telemetry_mirx, LoadedMirxTheme, MirxThemeEntry, MirxThemeManager};
pub use pipeline::{ActiveThemeSource, RenderEngine, RenderedFrame};
pub use text_render::{
    draw_text_aa, draw_text_aa_rgba, draw_text_aa_styled, font_family_label, has_system_fonts,
    normalize_font_px, FONT_FAMILIES,
};
pub use theme::{
    find_preset, preset_clean_clock, preset_cyber_telemetry, preset_minimal_ring, BackgroundSpec,
    OsdWidget, ThemeManifest, WidgetKind,
};

#[cfg(test)]
mod tests {
    use super::*;
    use aigo_telemetry::{TelemetrySnapshot, TempUnit};

    fn sample_telemetry() -> (TelemetrySnapshot, Vec<TelemetrySnapshot>) {
        let base = TelemetrySnapshot {
            clock_hm: "22:30".to_string(),
            clock_hms: "22:30:45".to_string(),
            date_str: "2026-12-25".to_string(),
            cpu_name: "AMD Ryzen 7 9700X".to_string(),
            cpu_usage_pct: 32.0,
            gpu_name: "NVIDIA GeForce RTX 5070 Ti".to_string(),
            gpu_usage_pct: Some(68.0),
            gpu_temp_c: Some(54.0),
            gpu_power_w: Some(165.0),
            mem_usage_pct: 74.0,
            mem_used_mb: 12000,
            mem_total_mb: 16000,
            ..TelemetrySnapshot::default()
        };
        let mut hist = Vec::new();
        for i in 0..20 {
            let mut s = base.clone();
            s.cpu_usage_pct = 15.0 + (i as f32 * 3.2).sin().abs() * 65.0;
            hist.push(s);
        }
        (base, hist)
    }

    #[test]
    fn all_presets_render_valid_jpeg_across_sizes_and_rotations() {
        let (snap, hist) = sample_telemetry();
        let presets = [
            preset_cyber_telemetry(),
            preset_minimal_ring(),
            preset_clean_clock(),
        ];

        for preset in presets {
            for (w, h) in [(320u16, 320u16), (480u16, 480u16)] {
                let mut theme = preset.clone();
                theme.width = w;
                theme.height = h;
                let mut surface = MiruiHeadlessSurface::new(w, h);
                let rgb = surface.render_theme(&theme, &snap, &hist, TempUnit::Celsius, None);
                assert_eq!(rgb.len(), (w as usize) * (h as usize) * 3);

                // Ensure non-blank pixel variance.
                let min_b = *rgb.iter().min().unwrap();
                let max_b = *rgb.iter().max().unwrap();
                assert!(max_b - min_b > 120, "preset {} appears blank", theme.id);

                for rot in [0u16, 90, 180, 270] {
                    let (jpeg, _q) = encode_frame_jpeg(&rgb, w, h, rot, 85).expect("encode jpeg");
                    assert!(jpeg.starts_with(&[0xFF, 0xD8]));
                    assert!(jpeg.ends_with(&[0xFF, 0xD9]));
                    assert!(
                        jpeg.len() <= 45_000,
                        "preset {} {}x{} rot {} too large: {} bytes",
                        theme.id,
                        w,
                        h,
                        rot,
                        jpeg.len()
                    );
                }
            }
        }
    }

    #[test]
    fn imported_theme_id_cannot_redirect_editor_saves() {
        let mut theme = preset_clean_clock();
        for id in ["", "../outside", r"..\outside", r"C:\outside", "x:stream", "NUL", "com1.x", "lpt²"] {
            theme.id = id.into();
            assert!(ThemeManifest::import_bundle_json(&theme.export_bundle_json().unwrap()).is_err());
        }
        theme.id = "时钟 1.0".into();
        assert!(ThemeManifest::import_bundle_json(&theme.export_bundle_json().unwrap()).is_ok());
    }

    #[test]
    fn osd_editor_undo_redo_hit_test_and_json_roundtrip() {
        let mut editor = OsdEditorState::new(preset_cyber_telemetry());
        assert_eq!(editor.select_at(40, 80), Some("cpu_arc"));

        assert!(editor.move_selected(10, -4));
        assert_eq!(editor.selected_widget().unwrap().x, 30);
        assert!(editor.undo());
        assert_eq!(editor.selected_widget().unwrap().x, 20);
        assert!(editor.redo());
        assert_eq!(editor.selected_widget().unwrap().x, 30);

        let before_z = editor.selected_widget().unwrap().z_index;
        assert!(editor.bring_forward());
        assert_eq!(editor.selected_widget().unwrap().z_index, before_z + 1);
        assert!(editor.send_backward());
        assert_eq!(editor.selected_widget().unwrap().z_index, before_z);

        let count_before = editor.theme().widgets.len();
        editor.add_widget(OsdWidget {
            id: "extra_label".to_string(),
            x: 10,
            y: 10,
            w: 100,
            h: 20,
            visible: true,
            z_index: 9,
            kind: WidgetKind::Label {
                text: "NEW".to_string(),
                font_size: 2,
                color: [255, 255, 255],
            },
            font_family: String::new(),
            bold: true,
        });
        assert_eq!(editor.theme().widgets.len(), count_before + 1);
        assert!(editor.delete_selected());
        assert_eq!(editor.theme().widgets.len(), count_before);

        assert!(!editor.toggle_osd());
        assert!(editor.undo());
        assert!(editor.theme().osd_enabled);

        let json = editor.theme().export_bundle_json().expect("export json");
        let parsed = ThemeManifest::import_bundle_json(&json).expect("import json");
        assert_eq!(parsed, *editor.theme());
    }

    #[test]
    fn mirx_theme_manager_discovers_and_contains_corrupt_files() {
        let dir = std::env::temp_dir().join("aigo_mirx_mgr_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let bad_file = dir.join("broken.mirx");
        std::fs::write(&bad_file, b"NOT_A_VALID_MIRX_CONTAINER").unwrap();

        let mut mgr = MirxThemeManager::new(vec![dir.clone()]);
        let list = mgr.discover_themes();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "broken");

        // Fault containment: must return Err without panicking and record last_error.
        let res = mgr.load_file(&bad_file);
        assert!(res.is_err());
        assert!(mgr.active().is_none());
        assert!(mgr.last_error().is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn truetype_text_renders_smooth_antialiasing_for_latin_and_cjk() {
        assert!(has_system_fonts(), "expected Windows TrueType fonts");
        let mut rgb = vec![0u8; 240 * 80 * 3];
        draw_text_aa(&mut rgb, 240, 80, "50°C 实时监控", 8, 12, 224, 56, 28.0, [255, 255, 255], true, true);
        let intermediate = rgb
            .chunks_exact(3)
            .filter(|px| px[0] > 15 && px[0] < 240)
            .count();
        assert!(
            intermediate > 50,
            "expected smooth anti-aliased edge pixels, found {intermediate}"
        );
    }

    #[test]
    fn multi_font_and_freeform_editor_operations() {
        let mut rgb = vec![0u8; 320 * 100 * 3];
        for (fam, _) in FONT_FAMILIES {
            draw_text_aa_styled(
                &mut rgb, 320, 100, "R360 45°C", 8, 10, 304, 80, 24.0, [0, 220, 255], fam, true, true,
            );
        }
        assert!(rgb.iter().any(|&b| b > 100));

        let mut editor = OsdEditorState::new(preset_cyber_telemetry());
        let orig_count = editor.theme().widgets.len();
        editor.add_metric_widget("gpu_freq", "CLK ", [255, 200, 60]);
        assert_eq!(editor.theme().widgets.len(), orig_count + 1);
        assert!(editor.cycle_selected_metric(1));
        assert!(editor.cycle_selected_font(1));
        assert!(editor.adjust_selected_font_size(4));
        assert!(editor.toggle_selected_bold());
        assert!(editor.center_selected_x());
        assert!(editor.resize_selected(12, 6));
        editor.begin_drag_snapshot();
        assert!(editor.set_selected_pos_live(40, 60));
        assert_eq!(editor.selected_widget().unwrap().x, 40);
        assert_eq!(editor.selected_widget().unwrap().y, 60);
        assert!(editor.undo());
        editor.clear_widgets();
        assert!(editor.theme().widgets.is_empty());
        assert!(editor.undo());
        assert!(!editor.theme().widgets.is_empty());

        // New composer controls: cycle, duplicate, hide/show, sparkline, card, style param
        assert!(editor.select_next_widget(1));
        assert!(editor.selected_index_info().is_some());
        let before = editor.theme().widgets.len();
        assert!(editor.duplicate_selected());
        assert_eq!(editor.theme().widgets.len(), before + 1);
        assert!(editor.toggle_selected_visible());
        assert!(!editor.selected_widget().unwrap().visible);
        editor.add_sparkline_widget("gpu_usage", [80, 240, 140]);
        assert!(editor.adjust_selected_style_param(2));
        editor.add_rect_widget([16, 26, 42]);
        assert!(editor.adjust_selected_style_param(-2));
    }

    #[test]
    fn required_telemetry_mask_tracks_active_visible_widgets() {
        use aigo_telemetry::TelemetryMask;
        let mut cyber = preset_cyber_telemetry();
        let mask = cyber.required_telemetry_mask();
        assert!(mask.contains(TelemetryMask::CPU_USAGE));
        assert!(mask.contains(TelemetryMask::GPU_NVML));
        assert!(mask.contains(TelemetryMask::MEMORY));
        assert!(mask.contains(TelemetryMask::CLOCK));
        assert!(mask.contains(TelemetryMask::HISTORY));
        assert!(!mask.contains(TelemetryMask::NETWORK));
        assert!(!mask.contains(TelemetryMask::DISK));
        assert!(!mask.contains(TelemetryMask::EXT_SENSORS));
        assert!(!mask.contains(TelemetryMask::CPU_FREQ));
        assert!(!mask.contains(TelemetryMask::UPTIME));

        cyber.osd_enabled = false;
        assert_eq!(cyber.required_telemetry_mask(), TelemetryMask::NONE);
    }

    #[test]
    fn mirx_module_executes_reactively_and_hot_reloads() {
        let dir = std::env::temp_dir().join("aigo_mirx_exec_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mod_path = dir.join("aigo_vm_telemetry.mirx");
        let bytes_v1 = build_demo_telemetry_mirx("AIGO-RS MIRVM").expect("build v1");
        std::fs::write(&mod_path, &bytes_v1).unwrap();

        let mut mgr = MirxThemeManager::new(vec![dir.clone()]);
        let loaded = mgr.load_file(&mod_path).expect("load demo mirx");
        assert_eq!(loaded.compose_name.as_deref(), Some("main"));

        let mut s1 = TelemetrySnapshot {
            clock_hms: "12:00:01".to_string(),
            cpu_usage_pct: 18.0,
            gpu_temp_c: Some(42.0),
            gpu_usage_pct: Some(25.0),
            gpu_power_w: Some(85.0),
            mem_usage_pct: 40.0,
            ..TelemetrySnapshot::default()
        };
        let frame1 = mgr
            .render_frame(320, 320, &s1, TempUnit::Celsius, None)
            .expect("render frame1");
        assert_eq!(frame1.len(), 320 * 320 * 3);
        let min_b = *frame1.iter().min().unwrap();
        let max_b = *frame1.iter().max().unwrap();
        assert!(max_b - min_b > 120, "mirx frame appears blank");

        s1.clock_hms = "12:00:09".to_string();
        s1.cpu_usage_pct = 88.0;
        s1.gpu_temp_c = Some(75.0);
        s1.gpu_power_w = Some(260.0);
        s1.mem_usage_pct = 78.0;
        let frame2 = mgr
            .render_frame(320, 320, &s1, TempUnit::Celsius, None)
            .expect("render frame2");
        assert_ne!(frame1, frame2, "reactive Telemetry model update must change rendered pixels");

        // Hot-reload with updated title bytes and fresh mtime
        std::thread::sleep(std::time::Duration::from_millis(50));
        let bytes_v2 = build_demo_telemetry_mirx("RELOADED VM").expect("build v2");
        std::fs::write(&mod_path, &bytes_v2).unwrap();
        let reloaded = mgr.poll_hot_reload().expect("hot-reload");
        assert!(reloaded, "expected mtime-triggered hot reload");
        assert_eq!(mgr.reload_count(), 2);

        let frame3 = mgr
            .render_frame(320, 320, &s1, TempUnit::Celsius, None)
            .expect("render frame3");
        assert_ne!(frame2, frame3, "hot-reloaded module must change rendered output");

        // Verify corrupt overwrite is rejected while keeping prior working runtime alive
        std::thread::sleep(std::time::Duration::from_millis(50));
        std::fs::write(&mod_path, b"CORRUPT").unwrap();
        assert!(mgr.poll_hot_reload().is_err());
        assert!(mgr.last_error().is_some());
        assert!(mgr.render_frame(320, 320, &s1, TempUnit::Celsius, None).is_ok());

        mgr.unload();
        assert!(mgr.active().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mirx_native_aigo_api_reads_live_telemetry() {
        use mirui::api::{CallableRef, NativeApi};
        use mirvm::format::{FunctionFlags, FunctionSlots, Inst, ModuleBuilder, Op};
        use mirvm::Val;

        let desc = mirx_host::aigo_api::AigoTelemetryApi::description();
        let cpu_id = desc
            .callables()
            .find_map(|(id, c)| match c {
                CallableRef::Fn { item, .. } if item.name == "cpu_usage" => Some(id),
                _ => None,
            })
            .expect("cpu_usage export");
        let gpu_id = desc
            .callables()
            .find_map(|(id, c)| match c {
                CallableRef::Fn { item, .. } if item.name == "gpu_temp" => Some(id),
                _ => None,
            })
            .expect("gpu_temp export");

        let mut b = ModuleBuilder::new();
        let dep = b.add_native_dependency(desc.namespace, desc.version, desc.fingerprint);
        let imp_cpu = b.add_native_import(dep, cpu_id, 0, 1);
        let imp_gpu = b.add_native_import(dep, gpu_id, 0, 1);
        let slots = FunctionSlots {
            param_slots: 0,
            ret_slots: 1,
            local_slots: 0,
            max_stack: 2,
        };
        b.add_function_slots(
            "get_cpu",
            FunctionFlags::NONE,
            slots,
            vec![Inst::new(Op::NativeCall, 0, imp_cpu), Inst::op(Op::Ret)],
        );
        b.add_function_slots(
            "get_gpu",
            FunctionFlags::NONE,
            slots,
            vec![Inst::new(Op::NativeCall, 0, imp_gpu), Inst::op(Op::Ret)],
        );
        let mirx_bytes = b.encode_mirx().expect("encode native api mirx");

        let dir = std::env::temp_dir().join("aigo_mirx_native_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("native_probe.mirx");
        std::fs::write(&path, mirx_bytes).unwrap();

        let mut mgr = MirxThemeManager::new(vec![dir.clone()]);
        mgr.load_file(&path).expect("load native probe");

        let snap = TelemetrySnapshot {
            cpu_usage_pct: 63.0,
            gpu_temp_c: Some(58.0),
            ..TelemetrySnapshot::default()
        };
        let cpu_val = mgr
            .call_fn("get_cpu", &[], &snap, TempUnit::Celsius)
            .expect("call get_cpu");
        let gpu_val = mgr
            .call_fn("get_gpu", &[], &snap, TempUnit::Celsius)
            .expect("call get_gpu");
        assert_eq!(cpu_val, Val::i32(63));
        assert_eq!(gpu_val, Val::i32(58));

        let gpu_f = mgr
            .call_fn("get_gpu", &[], &snap, TempUnit::Fahrenheit)
            .expect("call get_gpu F");
        assert_eq!(gpu_f, Val::i32(136));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
