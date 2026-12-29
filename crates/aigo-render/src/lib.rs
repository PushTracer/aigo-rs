//! `mirui 0.65` headless rendering pipeline, dual-track JSON OSD themes + editor,
//! and `mirvm 0.65` `.mirx` dynamic theme host for AIGO-RS.

mod alert;
pub use alert::TemperatureAlert;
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
    fn numeric_text_obeys_saved_range_alerts_in_both_units() {
        let mut editor = OsdEditorState::new(preset_cyber_telemetry());
        editor.clear_widgets();
        editor.add_metric_widget("gpu_temp", "GPU ", [0, 210, 255]);
        assert!(editor.edit_field(5, "50,100"));
        assert!(editor.edit_field(6, "70"));
        assert!(!editor.edit_field(6, "NaN"));
        let saved = serde_json::to_string(editor.theme()).unwrap();
        let mut theme: ThemeManifest = serde_json::from_str(&saved).unwrap();
        let mut surface = MiruiHeadlessSurface::new(320, 320);
        for unit in [TempUnit::Celsius, TempUnit::Fahrenheit] {
            for t in [Some(84.), Some(85.), Some(86.), None] {
                let snap = TelemetrySnapshot {
                    gpu_temp_c: t,
                    ..Default::default()
                };
                let actual = surface.render_theme(&theme, &snap, &[], unit, None);
                theme.widgets[0].options.warn_at = None;
                let normal = surface.render_theme(&theme, &snap, &[], unit, None);
                assert_eq!(actual != normal, t.is_some_and(|t| t >= 85.));
                theme.widgets[0].options.warn_at = Some(0.7);
            }
        }
        assert!(editor.edit_field(6, ""));
        assert!(editor.edit_field(4, "clock_hm"));
        assert!(!editor.edit_field(6, "70"));
        assert!(!editor.edit_field(5, "0,100"));
    }

    #[test]
    fn recycled_storage_matches_fresh_frames_without_stale_pixels() {
        let (snap, history) = sample_telemetry();
        let mut engine = RenderEngine::new(preset_cyber_telemetry(), vec![]);
        let mut rgb = vec![0xcc; 480 * 480 * 3];
        let mut jpeg = vec![0xcc; 100_000];
        let ptrs = (rgb.as_ptr(), jpeg.as_ptr());
        for theme in [
            preset_cyber_telemetry(),
            preset_minimal_ring(),
            preset_clean_clock(),
        ] {
            engine.apply_theme(theme).unwrap();
            let fresh = engine
                .render_frame(&snap, &history, TempUnit::Celsius)
                .unwrap();
            let recycled = engine
                .render_reusing(&snap, &history, TempUnit::Celsius, rgb, jpeg)
                .unwrap();
            assert_eq!(ptrs, (recycled.rgb.as_ptr(), recycled.jpeg.as_ptr()));
            assert!(recycled.rgb == fresh.rgb);
            assert!(recycled.jpeg == fresh.jpeg);
            (rgb, jpeg) = (recycled.rgb, recycled.jpeg);
        }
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
            for (w, h) in [(320u16, 320u16), (480u16, 480u16), (1480, 720), (1920, 462)] {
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
        for id in [
            "",
            "../outside",
            r"..\outside",
            r"C:\outside",
            "x:stream",
            "NUL",
            "com1.x",
            "lpt²",
        ] {
            theme.id = id.into();
            assert!(
                ThemeManifest::import_bundle_json(&theme.export_bundle_json().unwrap()).is_err()
            );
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
            options: Default::default(),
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
        draw_text_aa(
            &mut rgb,
            240,
            80,
            "50°C 实时监控",
            8,
            12,
            224,
            56,
            28.0,
            [255, 255, 255],
            true,
            true,
        );
        let intermediate = rgb
            .as_chunks::<3>()
            .0
            .iter()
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
                &mut rgb,
                320,
                100,
                "R360 45°C",
                8,
                10,
                304,
                80,
                24.0,
                [0, 220, 255],
                fam,
                true,
                true,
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
        assert!(mgr
            .telemetry_mask()
            .contains(aigo_telemetry::TelemetryMask::GPU_NVML));
        assert!(!mgr
            .telemetry_mask()
            .contains(aigo_telemetry::TelemetryMask::DISK));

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
        assert_ne!(
            frame1, frame2,
            "reactive Telemetry model update must change rendered pixels"
        );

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
        assert_ne!(
            frame2, frame3,
            "hot-reloaded module must change rendered output"
        );

        // Verify corrupt overwrite is rejected while keeping prior working runtime alive
        std::thread::sleep(std::time::Duration::from_millis(50));
        std::fs::write(&mod_path, b"CORRUPT").unwrap();
        assert!(mgr.poll_hot_reload().is_err());
        assert!(mgr.last_error().is_some());
        assert!(mgr
            .render_frame(320, 320, &s1, TempUnit::Celsius, None)
            .is_ok());

        mgr.unload();
        assert!(mgr.active().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod regressions {
    use super::*;
    use aigo_telemetry::{TelemetrySnapshot, TempUnit};
    #[test]
    fn shipped_mirx_is_reproducible() {
        let generated = build_demo_telemetry_mirx("AIGO-RS MIRVM").unwrap();
        assert!(
            generated == include_bytes!("../../../themes/mirx/aigo_vm_telemetry.mirx").as_slice()
        );
    }
    #[test]
    fn reject_canvas_and_widget_budget_before_allocating() {
        let mut t = preset_clean_clock();
        t.width = 4096;
        t.height = 4096;
        assert!(RenderEngine::try_new(t.clone(), vec![]).is_err());
        t.width = 320;
        t.height = 320;
        t.widgets.push(t.widgets[0].clone());
        assert!(t.validate().is_err());
        t.widgets.pop();
        t.widgets[0].options.range = Some([5., 5.]);
        assert!(t.validate().is_err());
    }
    #[test]
    fn missing_and_malformed_media_preserve_theme() {
        let mut e = RenderEngine::try_new(preset_clean_clock(), vec![]).unwrap();
        let old = e.active_theme().clone();
        for path in ["../bad.png", "//server/bad.png", "missing-aigo.png"] {
            assert!(e
                .set_image_background(path.into(), Default::default())
                .is_err());
        }
        let path = std::env::temp_dir().join(format!("aigo-broken-{}.gif", std::process::id()));
        std::fs::write(&path, b"GIF89a").unwrap();
        assert!(e
            .set_gif_background(path.to_string_lossy().into_owned(), Default::default())
            .is_err());
        assert_eq!(e.active_theme(), &old);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn prepared_images_need_no_second_read_and_reject_stale_sizes() {
        let path = std::env::temp_dir().join(format!("aigo-prepared-{}.png", std::process::id()));
        image::RgbImage::from_pixel(4, 4, image::Rgb([7, 8, 9]))
            .save(&path)
            .unwrap();
        let load =
            |size| crate::pipeline::PreparedMedia::load(&path, Default::default(), size).unwrap();
        let wrong = load((480, 480));
        let right = load((320, 320));
        std::fs::remove_file(path).unwrap();
        let mut theme = preset_clean_clock();
        theme.osd_enabled = false;
        let mut e = RenderEngine::try_new(theme.clone(), vec![]).unwrap();
        assert!(e.apply_prepared_media(wrong).is_err());
        assert_eq!(e.active_theme(), &theme);
        e.apply_prepared_media(right).unwrap();
        let frame = e
            .render_frame(&Default::default(), &[], Default::default())
            .unwrap();
        assert!(frame
            .rgb
            .as_chunks::<3>()
            .0
            .iter()
            .all(|pixel| *pixel == [7, 8, 9]));
    }
    #[test]
    fn resize_same_image_rebuilds_surface() {
        let path = std::env::temp_dir().join(format!("aigo-resize-{}.png", std::process::id()));
        image::RgbImage::from_pixel(1, 1, image::Rgb([4, 5, 6]))
            .save(&path)
            .unwrap();
        let mut theme = preset_clean_clock();
        theme.osd_enabled = false;
        theme.background = BackgroundSpec::Image {
            path: path.to_string_lossy().into_owned(),
            crop: Default::default(),
        };
        let mut e = RenderEngine::try_new(theme.clone(), vec![]).unwrap();
        theme.width = 480;
        theme.height = 480;
        e.apply_theme(theme).unwrap();
        let frame = e
            .render_frame(&TelemetrySnapshot::default(), &[], TempUnit::Celsius)
            .unwrap();
        assert_eq!(frame.rgb.len(), 480 * 480 * 3);
        assert_eq!(&frame.rgb[frame.rgb.len() - 3..], &[4, 5, 6]);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn hot_reload_rejects_once_and_recovers() {
        let path = std::env::temp_dir().join(format!("aigo-reload-{}.mirx", std::process::id()));
        let mut m = MirxThemeManager::default();
        let bytes = build_demo_telemetry_mirx("initial").unwrap();
        std::fs::write(&path, &bytes).unwrap();
        m.load_file(&path).unwrap();
        std::fs::write(&path, b"invalid").unwrap();
        assert!(m.poll_hot_reload().is_err());
        assert!(!m.poll_hot_reload().unwrap());
        assert_eq!(m.reload_count(), 1);
        assert!(m
            .render_frame(
                320,
                320,
                &TelemetrySnapshot::default(),
                TempUnit::Celsius,
                None
            )
            .is_ok());
        std::fs::write(
            &path,
            build_demo_telemetry_mirx("replacement title").unwrap(),
        )
        .unwrap();
        assert!(m.poll_hot_reload().unwrap());
        assert_eq!(m.reload_count(), 2);
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn decorations_roundtrip_and_mask_background() {
    let mut theme = preset_clean_clock();
    theme.widgets.clear();
    theme.background = BackgroundSpec::Solid {
        rgb: [255, 255, 255],
    };
    let mut e = OsdEditorState::new(theme);
    assert!(e.add_decoration(2));
    assert!(!e.add_decoration(2));
    let mut engine = RenderEngine::try_new(e.theme().clone(), vec![]).unwrap();
    let frame = engine
        .render_frame(&Default::default(), &[], Default::default())
        .unwrap();
    assert_eq!(&frame.rgb[..3], &[10, 13, 20]);
    let i = 3 * (320 * 160 + 160);
    assert_eq!(&frame.rgb[i..i + 3], &[255; 3]);
    for id in [0, 1, 3] {
        assert!(e.add_decoration(id));
    }
    assert_eq!(e.selected_ids().len(), 2);
    let theme =
        ThemeManifest::import_bundle_json(&e.theme().export_bundle_json().unwrap()).unwrap();
    assert_eq!(e.theme(), &theme);
    RenderEngine::try_new(theme, vec![]).unwrap();
}
