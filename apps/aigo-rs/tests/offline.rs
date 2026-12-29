//! Never enter the normal coordinator startup path here.
use std::{fs, process::Command};

#[test]
fn isolated_preview_and_package_fail_closed() {
    let root = std::env::temp_dir().join(format!("aigo-gui-fixture-{}", std::process::id()));
    let settings = root.join("aigo-rs");
    fs::create_dir_all(&settings).unwrap();
    let config = settings.join("config.json");
    fs::write(&config, r#"{"auto_check_updates":false}"#).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_aigo-rs"))
            .env("APPDATA", &root)
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap()
            .status
            .code()
    };
    let preview = |theme: &str| {
        run(&[
            "--export-preview",
            "sample.jpg",
            "--sample-preview",
            "--theme",
            theme,
        ])
    };
    let path = root.join("sample.jpg");
    assert_eq!(preview("cyber"), Some(0));
    let first = fs::read(&path).unwrap();
    assert!(first.starts_with(&[255, 216]));
    assert_eq!(preview("cyber"), Some(0));
    assert_eq!(first, fs::read(&path).unwrap());
    fs::write(root.join("bad.mirx"), b"invalid module").unwrap();
    for bad in ["capture", "missing.json", "bad.mirx"] {
        assert_eq!(preview(bad), Some(1));
        assert_eq!(first, fs::read(&path).unwrap());
    }
    assert_eq!(
        run(&["--export-package", "portable", "--theme", "clock"]),
        Some(0)
    );
    fs::write(&config, b"{").unwrap();
    assert_eq!(run(&["--import-package", "portable"]), Some(1));
    assert_eq!(fs::read(&config).unwrap(), b"{");
    fs::write(&config, r#"{"auto_check_updates":false}"#).unwrap();
    assert_eq!(run(&["--import-package", "portable"]), Some(0));
    assert_eq!(run(&["--import-package", "portable"]), Some(1));
    assert!(!settings.join("update_state.json").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn shipped_previews_have_content_in_all_quadrants_and_keep_existing_output() {
    let root = std::env::temp_dir().join(format!("aigo-pixels-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let output = root.join("preview.jpg");
    let themes = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes");
    let export = |theme: &str| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_aigo-rs"));
        cmd.env("APPDATA", &root)
            .current_dir(&root)
            .args(["--sample-preview", "--theme", theme, "--export-preview"])
            .arg(&output);
        cmd
    };
    for (id, file, counts) in [
        ("cyber", "cyber_telemetry.json", [2212, 2639, 2869, 1193]),
        ("clock", "clean_clock.json", [719, 896, 312, 293]),
        ("minimal", "minimal_ring.json", [3198, 1003, 1821, 302]),
        ("", "mirx/aigo_vm_telemetry.mirx", [1245, 1259, 991, 872]),
    ] {
        assert!(export(themes.join(file).to_str().unwrap())
            .output()
            .unwrap()
            .status
            .success());
        let jpeg = fs::read(&output).unwrap();
        let img = image::load_from_memory(&jpeg).unwrap().into_rgb8();
        assert_eq!(img.dimensions(), (320, 320));
        let mut actual = [0; 4];
        for (x, y, p) in img.enumerate_pixels() {
            if p.0.into_iter().max().unwrap() > 160 {
                actual[(y / 160 * 2 + x / 160) as usize] += 1;
            }
        }
        for (observed, target) in actual.into_iter().zip(counts) {
            assert!(
                observed > target / 2 && observed < target * 2,
                "{file} {actual:?}"
            );
        }
        if !id.is_empty() {
            assert!(export(id).output().unwrap().status.success());
            assert_eq!(fs::read(&output).unwrap(), jpeg);
        }
    }
    let old = fs::read(&output).unwrap();
    let missing = export("cyber").env("SystemRoot", &root).output().unwrap();
    assert_eq!(missing.status.code(), Some(1));
    assert_eq!(fs::read(&output).unwrap(), old);
    assert!(!root.join("aigo-rs/update_state.json").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn portable_module_requires_explicit_selection_and_reports_a_real_frame() {
    use aigo_render::{preset_clean_clock, BackgroundSpec};
    let root = std::env::temp_dir().join(format!("aigo-sdk-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let settings = root.join("aigo-rs");
    let source = root.join("source");
    fs::create_dir(&settings).unwrap();
    fs::create_dir(&source).unwrap();
    let config = settings.join("config.json");
    let initial = br#"{"auto_check_updates":false}"#;
    fs::write(&config, initial).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_aigo-rs"))
            .env("APPDATA", &root)
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap()
    };
    let mut theme = preset_clean_clock();
    theme.background = BackgroundSpec::Image {
        path: "local.png".into(),
        crop: Default::default(),
    };
    image::RgbImage::from_pixel(32, 32, image::Rgb([32, 40, 96]))
        .save(source.join("local.png"))
        .unwrap();
    theme
        .save_to_json_file(&source.join("design.json"))
        .unwrap();
    let module = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../themes/mirx/aigo_vm_telemetry.mirx");
    let out = run(&[
        "--export-package",
        "portable",
        "--theme",
        "source/design.json",
        "--package-module",
        module.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{out:?}");
    let layout = fs::read_to_string(root.join("portable/layout.json")).unwrap();
    assert!(layout.contains("assets/background.png"));
    assert!(!layout.contains("local.png") && !layout.contains("aigo-sdk-"));
    fs::remove_dir_all(source).unwrap();
    let out = run(&["--import-package", "portable"]);
    assert!(out.status.success(), "{out:?}");
    fs::remove_dir_all(root.join("portable")).unwrap();
    let dir = settings.join("themes").join(format!("{}.aigo", theme.id));
    let mut modules = fs::read_dir(dir.join("modules")).unwrap();
    let selected = modules.next().unwrap().unwrap().path();
    assert!(modules.next().is_none());
    assert_eq!(fs::read(&selected).unwrap(), fs::read(module).unwrap());
    let preview = |path: &std::path::Path| {
        run(&[
            "--sample-preview",
            "--export-preview",
            "sample.jpg",
            "--theme",
            path.to_str().unwrap(),
            "--mirx-report",
        ])
    };
    let out = preview(&selected);
    assert!(out.status.success(), "{out:?}");
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(!report.to_string().contains("aigo-sdk-"));
    assert_eq!(report["schema"], 1);
    assert_eq!(report["loads"], 1);
    assert_eq!(report["paused"], false);
    assert_eq!(report["module_bytes"], selected.metadata().unwrap().len());
    for key in ["nodes", "texts", "models"] {
        assert!(report[key].as_u64().unwrap() > 0);
    }
    let output = root.join("sample.jpg");
    let bytes = fs::read(&output).unwrap();
    assert_eq!(report["jpeg_bytes"], bytes.len());
    assert_eq!(image::load_from_memory(&bytes).unwrap().width(), 320);
    assert!(!preview(&dir.join("layout.json")).status.success());
    assert_eq!(fs::read(output).unwrap(), bytes);
    assert_eq!(fs::read(config).unwrap(), initial);
    fs::remove_dir_all(root).unwrap();
}
