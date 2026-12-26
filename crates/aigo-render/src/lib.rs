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
pub use mirx_host::{LoadedMirxTheme, MirxThemeEntry, MirxThemeManager};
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
}
