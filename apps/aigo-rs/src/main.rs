//! AIGO-RS desktop client entry point (`mirui 0.65` UI + 4-thread live telemetry pipeline).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod coordinator;
mod package;
mod scenes;
mod update;
#[cfg(windows)]
mod win_platform;

use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aigo_media::CaptureRegion;
use aigo_proto::AIGO_VID;
use aigo_render::{find_preset, preset_cyber_telemetry, RenderEngine, ThemeManifest};
use aigo_telemetry::{
    read_process_rss_mb, SampleRate, TelemetryCollector, TelemetryWorker, TempUnit,
};
use aigo_transport::{ClientConfig, DeviceClient};
use aigo_ui::{launch_desktop_app, AppConfig};
use clap::Parser;

#[derive(Parser)]
#[command(
    name = "aigo-rs",
    version,
    about = "Native Rust + mirui control center for AIGO Bingpo R360"
)]
struct Args {
    /// Run headless live telemetry pipeline directly to the physical R360 for N seconds.
    #[arg(long)]
    headless_demo: Option<u64>,

    /// Theme preset (`cyber`, `minimal`, `clock`, `capture`) or path to a JSON theme file.
    #[arg(long, default_value = "cyber")]
    theme: String,

    /// Optional FPS override for headless demo.
    #[arg(long)]
    fps: Option<u8>,

    /// Optional image rotation override (0, 90, 180, 270).
    #[arg(long)]
    rotate: Option<u16>,

    /// Render a single live telemetry preview frame to a JPEG file and exit.
    #[arg(long, conflicts_with = "headless_demo")]
    export_preview: Option<PathBuf>,

    /// Use fixed sample data without accessing the desktop, HID or live sensors.
    #[arg(long, requires = "export_preview")]
    sample_preview: bool,
    /// Print JSON runtime statistics instead of the usual sample preview summary.
    #[arg(long, requires = "sample_preview")]
    mirx_report: bool,

    /// Export a JSON theme and its background into a new portable directory.
    #[arg(long,conflicts_with_all=["export_preview","headless_demo","import_package"])]
    export_package: Option<PathBuf>,
    /// Include a separately selected, statically checked .mirx file. Never run it on import.
    #[arg(long, requires = "export_package")]
    package_module: Option<PathBuf>,
    /// Verify and install a portable theme directory into the local theme library.
    #[arg(long,conflicts_with_all=["export_preview","headless_demo"])]
    import_package: Option<PathBuf>,

    /// Start hidden in the system tray (used by Windows login autostart).
    #[arg(long)]
    minimized: bool,
}

fn main() {
    #[cfg(windows)]
    if std::env::args_os().len() > 1 {
        win_platform::attach_parent_console();
    }

    let args = Args::parse();
    let cfg_path = AppConfig::default_config_path();
    let loaded = AppConfig::load(&cfg_path);
    let config_invalid = loaded.is_err();
    let mut cfg = loaded.unwrap_or_else(|_| AppConfig {
        auto_check_updates: false,
        ..Default::default()
    });
    if let Some(rot) = args.rotate {
        cfg.rotation = rot;
    }

    if let Some(path) = args.export_package {
        let result = resolve_theme(&args.theme).and_then(|(theme, module)| {
            if module.is_some() || args.theme == "capture" {
                return Err("Only JSON themes can be packaged".into());
            }
            package::export(
                theme,
                &path,
                args.package_module.as_deref(),
                std::path::Path::new(&args.theme)
                    .parent()
                    .unwrap_or(std::path::Path::new(".")),
            )
            .map_err(|e| e.to_string())
        });
        if let Err(e) = result {
            eprintln!("Package export failed: {e}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(dir) = args.import_package {
        if config_invalid {
            eprintln!("Invalid config");
            std::process::exit(1);
        }
        match package::install(&dir, &cfg.theme_dir) {
            Ok(path) => println!("Installed {}", path.display()),
            Err(e) => {
                eprintln!("Package rejected: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if let Some(preview_path) = args.export_preview {
        if let Err(err) = run_export_preview(
            &args.theme,
            args.rotate,
            preview_path,
            args.sample_preview,
            args.mirx_report,
        ) {
            eprintln!("ERROR: {err}");
            std::process::exit(1);
        }
        return;
    }

    if let Some(secs) = args.headless_demo {
        if let Err(err) = run_headless_demo(&cfg, &args.theme, args.fps, args.rotate, secs) {
            eprintln!("ERROR: {err}");
            std::process::exit(1);
        }
        return;
    }

    #[cfg(windows)]
    let _guard = match win_platform::SingleInstanceGuard::acquire("Local\\AigoRsSingleInstance") {
        Some(g) => g,
        None => {
            win_platform::wake_existing_instance();
            return;
        }
    };

    #[cfg(windows)]
    {
        cfg.autostart = win_platform::is_autostart_enabled();
        println!("{}", win_platform::init_platform_summary());
    }

    win_platform::set_language(cfg.language);
    let hotkeys = cfg.preset_hotkeys;
    let sleep_on_lock = cfg.sleep_on_lock;
    let minimize_to_tray = cfg.minimize_to_tray;
    let start_minimized = args.minimized;
    let coord = coordinator::Coordinator::start(cfg, cfg_path);
    if config_invalid {
        let mut s = coord.shared.lock().unwrap();
        s.unsaved = true;
        s.push_log("配置读取失败，已暂停自动检查更新，请检查配置文件");
    }
    #[cfg(windows)]
    win_platform::register_power_suspend_handler(coord.make_shutdown_suspend_handler());
    #[cfg(windows)]
    let _session_host = win_platform::PlatformSessionHost::spawn(
        coord.cmd_tx.clone(),
        sleep_on_lock,
        hotkeys,
        coord.shared.clone(),
    );
    let ready = coord.shared.clone();
    let ui_res = launch_desktop_app(
        coord.shared.clone(),
        coord.cmd_tx.clone(),
        move || {
            #[cfg(windows)]
            win_platform::attach_main_window_on_ui_thread(start_minimized, minimize_to_tray);
            ready.lock().unwrap().update.ready = true;
        },
        || {
            #[cfg(windows)]
            {
                win_platform::is_main_window_visible()
            }
            #[cfg(not(windows))]
            {
                true
            }
        },
    );
    if let Err(err) = ui_res {
        eprintln!("Desktop UI error: {err}");
        std::process::exit(1);
    }
}

fn resolve_theme(spec: &str) -> Result<(ThemeManifest, Option<PathBuf>), String> {
    if spec == "capture" {
        let mut t = preset_cyber_telemetry();
        t.target_fps = 24;
        return Ok((t, None));
    }
    if let Some(p) = find_preset(spec) {
        return Ok((p, None));
    }
    let path = PathBuf::from(spec);
    if path.is_file() {
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("mirx"))
        {
            return Ok((preset_cyber_telemetry(), Some(path)));
        }
        return ThemeManifest::load_from_json_file(&path).map(|t| (t, None));
    }
    Err(format!(
        "unknown theme '{spec}' (use cyber, minimal, clock, capture, or path to JSON/.mirx)"
    ))
}

fn run_export_preview(
    theme_spec: &str,
    rotate: Option<u16>,
    output: PathBuf,
    sample: bool,
    report: bool,
) -> Result<(), String> {
    if !aigo_render::has_system_fonts() {
        return Err("No supported TrueType system font available".into());
    }
    let (theme, mirx_path) = resolve_theme(theme_spec)?;
    if report && (!sample || mirx_path.is_none()) {
        return Err("--mirx-report requires a .mirx sample preview".into());
    }
    if (sample && theme_spec == "capture")
        || matches!(
            theme.background,
            aigo_render::BackgroundSpec::ScreenCapture { .. }
        )
    {
        return Err("use --theme capture explicitly with live preview to capture a screen".into());
    }
    let (s1, s2) = if sample {
        let frame = aigo_telemetry::TelemetrySnapshot {
            clock_hm: "12:30".into(),
            clock_hms: "12:30:45".into(),
            date_str: "2026-12-28".into(),
            cpu_usage_pct: 42.,
            cpu_temp_c: Some(49.),
            gpu_usage_pct: Some(62.),
            gpu_temp_c: Some(58.),
            gpu_power_w: Some(125.),
            mem_usage_pct: 55.,
            ..Default::default()
        };
        (frame.clone(), frame)
    } else {
        let mut collector = TelemetryCollector::new();
        let first = collector.sample();
        thread::sleep(Duration::from_millis(300));
        (first, collector.sample())
    };
    let history = vec![s1, s2.clone()];

    let mut engine = RenderEngine::try_new(theme, vec![PathBuf::from("themes/mirx")])?;
    engine.set_rotation_override(rotate);
    if let Some(mp) = mirx_path {
        engine.load_mirx_theme(mp)?;
    }
    if theme_spec == "capture" {
        engine.start_screen_capture(CaptureRegion {
            x: 0,
            y: 0,
            width: 640,
            height: 640,
        })?;
    }

    let frame = engine.render_frame(&s2, &history, TempUnit::Celsius)?;
    if let Some(error) = frame.mirx_fallback_notice.as_ref() {
        return Err(error.clone());
    }
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
        }
    }
    aigo_media::storage::replace(&output, &frame.jpeg)
        .map_err(|e| format!("failed to write {}: {e}", output.display()))?;

    if report {
        let vm = engine.mirx_manager();
        let active = vm.active().ok_or("no active module")?;
        println!(
            "{}",
            serde_json::json!({
                "schema":1,
                "module_bytes":active.raw_bytes.len(),
                "compose":active.compose_name,
                "blueprints":active.report.blueprint_count,
                "models":active.report.model_count,
                "assets":active.report.bundle_asset_count,
                "telemetry_mask":vm.telemetry_mask().0,
                "nodes":vm.node_count(),
                "texts":vm.text_count(),
                "loads":vm.reload_count(),
                "paused":vm.paused(),
                "frame_ms":frame.render_ms,
                "compose_ms":frame.compose_ms,
                "encode_ms":frame.encode_ms,
                "jpeg_bytes":frame.jpeg.len()
            })
        );
        return Ok(());
    }
    println!(
        "Exported preview {} ({}x{}, Q={}, {} bytes, render={:.2} ms)",
        output.display(),
        frame.width,
        frame.height,
        frame.quality,
        frame.jpeg.len(),
        frame.render_ms
    );
    println!(
        "Snapshot: CPU={:.1}% GPU={:?}°C / {:?}% / {:?}W RAM={:.1}% RSS={:.1}MB",
        s2.cpu_usage_pct,
        s2.gpu_temp_c,
        s2.gpu_usage_pct,
        s2.gpu_power_w,
        s2.mem_usage_pct,
        read_process_rss_mb()
    );
    Ok(())
}

fn run_headless_demo(
    cfg: &AppConfig,
    theme_spec: &str,
    fps_override: Option<u8>,
    rotate: Option<u16>,
    secs: u64,
) -> Result<(), String> {
    let (theme, mirx_path) = resolve_theme(theme_spec)?;
    if matches!(
        theme.background,
        aigo_render::BackgroundSpec::ScreenCapture { .. }
    ) {
        return Err("use --theme capture explicitly to share the desktop".into());
    }
    let capabilities = aigo_proto::find_device(AIGO_VID, cfg.target_pid)
        .and_then(|d| d.verified_display())
        .ok_or("no verified display profile")?;
    if capabilities.size != (theme.width, theme.height) {
        return Err("canvas and display resolution differ".into());
    }
    let mut engine = RenderEngine::try_new(theme, vec![PathBuf::from("themes/mirx")])?;
    engine.set_rotation_override(rotate);
    if let Some(mp) = mirx_path {
        engine.load_mirx_theme(mp)?;
    }
    if theme_spec == "capture" {
        engine.start_screen_capture(CaptureRegion {
            x: 0,
            y: 0,
            width: 640,
            height: 640,
        })?;
    }

    let telemetry = TelemetryWorker::spawn(SampleRate::High);
    let spec = telemetry.spec();
    println!(
        "Telemetry: CPU={} ({} threads), GPU={}",
        spec.cpu_brand, spec.cpu_cores, spec.gpu_name
    );

    let dev_cfg = ClientConfig {
        vid: AIGO_VID,
        pid: cfg.target_pid,
        ..ClientConfig::default()
    };
    let client = DeviceClient::spawn_windows(dev_cfg).map_err(|e| e.to_string())?;
    let info = client
        .wait_ready(Duration::from_secs(5))
        .map_err(|e| format!("device handshake failed: {e}"))?;
    let _ = client
        .set_realtime_display(true)
        .map_err(|e| format!("realtimeDisplay enable failed: {e}"))?;
    println!(
        "Connected R360: brightness={:?} degree={:?} timeout={:?}",
        info.brightness, info.degree, info.timeout
    );

    let fps = fps_override
        .unwrap_or_else(|| engine.target_fps())
        .clamp(1, 30);
    let period = Duration::from_secs_f64(1.0 / fps as f64);
    let total = Duration::from_secs(secs.max(1));
    let start = Instant::now();
    let mut last_print = start - Duration::from_secs(2);
    let mut rendered = 0u64;

    while start.elapsed() < total {
        let tick_start = Instant::now();
        let snap = telemetry.latest();
        let hist = telemetry.history();
        let frame = engine.render_frame(&snap, &hist, cfg.temp_unit)?;
        client.push_jpeg(frame.jpeg.clone(), current_sec());
        rendered += 1;

        if last_print.elapsed() >= Duration::from_secs(1) {
            last_print = Instant::now();
            let dev_st = client.status();
            println!(
                "[{:4.1}s] CPU={:4.1}% GPU={:?}C/{:?}%/{:?}W RAM={:4.1}% | render={:.2}ms jpeg={}B Q={} sent={} drop={} tx={:.2}ms RSS={:.1}MB",
                start.elapsed().as_secs_f32(),
                snap.cpu_usage_pct,
                snap.gpu_temp_c,
                snap.gpu_usage_pct,
                snap.gpu_power_w,
                snap.mem_usage_pct,
                frame.render_ms,
                frame.jpeg.len(),
                frame.quality,
                dev_st.frames_sent,
                dev_st.frames_dropped,
                dev_st.last_frame_ms,
                read_process_rss_mb()
            );
        }

        let spent = tick_start.elapsed();
        if spent < period {
            thread::sleep(period - spent);
        }
    }

    thread::sleep(Duration::from_millis(80));
    let end = client.status();
    println!(
        "Demo finished ({:.2}s): rendered={}, sent={}, dropped={}, reconnects={}, final_RSS={:.1}MB, last_error={:?}",
        start.elapsed().as_secs_f64(),
        rendered,
        end.frames_sent,
        end.frames_dropped,
        end.reconnect_count,
        read_process_rss_mb(),
        end.last_error
    );
    Ok(())
}

fn current_sec() -> u8 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.as_secs() % 60) as u8)
        .unwrap_or(0)
}

#[test]
fn sample_preview_never_enters_live_mode() {
    assert!(Args::try_parse_from(["aigo-rs", "--sample-preview"]).is_err());
    assert!(Args::try_parse_from([
        "aigo-rs",
        "--sample-preview",
        "--export-preview",
        "x.jpg",
        "--headless-demo",
        "1"
    ])
    .is_err());
    assert!(run_export_preview("capture", None, "unused.jpg".into(), true, false).is_err());
}
