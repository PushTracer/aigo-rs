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
