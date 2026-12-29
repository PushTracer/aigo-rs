//! Only non-device subcommands are safe in unattended tests.
use std::{fs, process::Command};

#[test]
fn offline_cli_generates_baseline_jpeg_and_reports_bad_arguments() {
    let root = std::env::temp_dir().join(format!("aigo-cli-fixture-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let output = root.join("test.jpg");
    let run = |quality: &str| {
        Command::new(env!("CARGO_BIN_EXE_aigo-cli"))
            .args(["generate-test-image", "--output"])
            .arg(&output)
            .args(["--quality", quality])
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(run("85"), Some(0));
    let bytes = fs::read(&output).unwrap();
    assert!(bytes.starts_with(&[255, 216]) && bytes.ends_with(&[255, 217]));
    assert!(bytes.windows(2).any(|pair| pair == [255, 192]));
    assert_eq!(image::image_dimensions(&output).unwrap(), (320, 320));
    assert_eq!(run("invalid"), Some(2));
    assert_eq!(fs::read(&output).unwrap(), bytes);
    fs::remove_dir_all(root).unwrap();
}
