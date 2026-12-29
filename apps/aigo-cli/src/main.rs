//! Phase 0/1 diagnostic and control CLI for AIGO Bingpo R360 and compatible Byyeetek USB LCDs.

mod image_util;

use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aigo_proto::{
    find_device, is_forbidden_bootloader, Command, ControlRequest, Method, AIGO_VID, R360_HEIGHT,
    R360_PID, R360_WIDTH, TLV_MAX_CHUNK_LEN,
};
use aigo_transport::{running_aigo_pids, ClientConfig, DeviceBackend, DeviceClient, WinHidBackend};
use clap::{Parser, Subcommand, ValueEnum};

use image_util::{
    encode_baseline_jpeg, generate_test_pattern_rgb, load_and_fit_rgb, overlay_bench_bar,
    rotate_rgb,
};

#[derive(Parser)]
#[command(
    name = "aigo-cli",
    version,
    about = "Diagnostic & control CLI for AIGO Bingpo R360 USB LCD"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
enum PowerArg {
    Resume,
    Suspend,
}

#[derive(Clone, Copy, ValueEnum)]
enum ToggleArg {
    On,
    Off,
}

#[derive(Subcommand)]
enum Commands {
    /// Enumerate connected Byyeetek / AIGO (VID 0x1D6B) HID devices.
    List,

    /// Generate a 320x320 diagnostic baseline JPEG test image.
    GenerateTestImage {
        /// Output JPEG file path.
        #[arg(long, default_value = "assets/test_320.jpg")]
        output: PathBuf,
        /// Initial JPEG quality (30..=98).
        #[arg(long, default_value_t = 85)]
        quality: u8,
    },

    /// Connect via DeviceClient worker and report full ConnInfo metadata.
    Probe {
        /// Target USB PID (supports 0x011D or decimal).
        #[arg(long, value_parser = parse_u16_hex_or_dec, default_value_t = R360_PID)]
        pid: u16,
    },

    /// Handshake, enable realtimeDisplay, and push a 320x320 JPEG frame.
    PushImage {
        /// Optional input image path (PNG/JPEG). If omitted, uses built-in test pattern.
        path: Option<PathBuf>,
        /// Target USB PID (supports 0x011D or decimal).
        #[arg(long, value_parser = parse_u16_hex_or_dec, default_value_t = R360_PID)]
        pid: u16,
        /// Initial JPEG quality (30..=98).
        #[arg(long, default_value_t = 85)]
        quality: u8,
        /// Pre-rotate image clockwise before encoding (0, 90, 180, or 270).
        #[arg(long, default_value_t = 0)]
        rotate: u16,
        /// Number of frames to push in the initial burst.
        #[arg(long, default_value_t = 5)]
        frames: u32,
        /// Delay between burst frames in milliseconds.
        #[arg(long, default_value_t = 50)]
        interval_ms: u64,
        /// Seconds to hold the display alive with 1 Hz heartbeat + frame refresh.
        #[arg(long, default_value_t = 10)]
        hold_secs: u64,
    },

    /// Set screen brightness (0..=100).
    Brightness {
        level: u8,
        #[arg(long, value_parser = parse_u16_hex_or_dec, default_value_t = R360_PID)]
        pid: u16,
    },

    /// Set screen rotation angle (0, 90, 180, or 270).
    Rotate {
        degree: u16,
        #[arg(long, value_parser = parse_u16_hex_or_dec, default_value_t = R360_PID)]
        pid: u16,
    },

    /// Set screen sleep timeout in seconds.
    Timeout {
        seconds: u32,
        #[arg(long, value_parser = parse_u16_hex_or_dec, default_value_t = R360_PID)]
        pid: u16,
    },

    /// Send power resume or suspend event.
    Power {
        #[arg(value_enum)]
        state: PowerArg,
        #[arg(long, value_parser = parse_u16_hex_or_dec, default_value_t = R360_PID)]
        pid: u16,
    },

    /// Toggle displayInSleep (on/off).
    DisplayInSleep {
        #[arg(value_enum)]
        state: ToggleArg,
        #[arg(long, value_parser = parse_u16_hex_or_dec, default_value_t = R360_PID)]
        pid: u16,
    },

    /// Set display mode integer.
    Mode {
        value: u8,
        #[arg(long, value_parser = parse_u16_hex_or_dec, default_value_t = R360_PID)]
        pid: u16,
    },

    /// Send a raw JSON control command (restricted to Phase 1 safe command allowlist).
    Raw {
        /// Method: POST, STATE, or GET.
        method: String,
        /// Command name (allowlisted safe commands only).
        command: String,
        /// Optional JSON body string.
        json: Option<String>,
        #[arg(long, value_parser = parse_u16_hex_or_dec, default_value_t = R360_PID)]
        pid: u16,
    },

    /// Stream animated frames through DeviceClient to benchmark sustained FPS.
    Bench {
        /// Target FPS.
        #[arg(long, default_value_t = 24)]
        fps: u32,
        /// Duration in seconds.
        #[arg(long, default_value_t = 5)]
        secs: u64,
        /// Initial JPEG quality (30..=98).
        #[arg(long, default_value_t = 85)]
        quality: u8,
        #[arg(long, value_parser = parse_u16_hex_or_dec, default_value_t = R360_PID)]
        pid: u16,
    },

    /// Monitor live worker connection state, heartbeat, and hotplug auto-reconnect.
    Watch {
        /// Seconds to watch (0 = run until Ctrl+C).
        #[arg(long, default_value_t = 15)]
        secs: u64,
        #[arg(long, value_parser = parse_u16_hex_or_dec, default_value_t = R360_PID)]
        pid: u16,
    },
}

fn main() {
    if let Err(err) = dispatch(Cli::parse(), WinHidBackend, running_aigo_pids, now_ms) {
        eprintln!("ERROR: {err}");
        std::process::exit(1);
    }
}

// Both real and offline commands use the same parser, validation and worker.
// The backend is fixed by the caller, never selected via an environment variable.
struct Target<B> {
    backend: B,
    pid: u16,
    processes: fn() -> Vec<u32>,
    clock: fn() -> u64,
}

fn dispatch(
    cli: Cli,
    backend: impl DeviceBackend,
    processes: fn() -> Vec<u32>,
    clock: fn() -> u64,
) -> Result<(), String> {
    let target = |backend, pid| Target {
        backend,
        pid,
        processes,
        clock,
    };
    match cli.command {
        Commands::List => cmd_list(&backend, processes()),
        Commands::GenerateTestImage { output, quality } => cmd_generate_test_image(output, quality),
        Commands::Probe { pid } => cmd_probe(target(backend, pid)),
        Commands::PushImage {
            path,
            pid,
            quality,
            rotate,
            frames,
            interval_ms,
            hold_secs,
        } => cmd_push_image(
            path,
            target(backend, pid),
            quality,
            rotate,
            frames,
            interval_ms,
            hold_secs,
        ),
        Commands::Brightness { level, pid } => cmd_brightness(target(backend, pid), level),
        Commands::Rotate { degree, pid } => cmd_rotate(target(backend, pid), degree),
        Commands::Timeout { seconds, pid } => cmd_timeout(target(backend, pid), seconds),
        Commands::Power { state, pid } => {
            cmd_power(target(backend, pid), matches!(state, PowerArg::Resume))
        }
        Commands::DisplayInSleep { state, pid } => {
            cmd_display_in_sleep(target(backend, pid), matches!(state, ToggleArg::On))
        }
        Commands::Mode { value, pid } => cmd_mode(target(backend, pid), value),
        Commands::Raw {
            method,
            command,
            json,
            pid,
        } => cmd_raw(target(backend, pid), &method, &command, json.as_deref()),
        Commands::Bench {
            fps,
            secs,
            quality,
            pid,
        } => cmd_bench(target(backend, pid), fps, secs, quality),
        Commands::Watch { secs, pid } => cmd_watch(target(backend, pid), secs),
    }
}

impl<B: DeviceBackend> Target<B> {
    fn spawn(self) -> Result<DeviceClient, String> {
        safety_check_pid(self.pid)?;
        warn_if_aigo_running((self.processes)());
        let cfg = ClientConfig {
            vid: AIGO_VID,
            pid: self.pid,
            ..ClientConfig::default()
        };
        DeviceClient::spawn_with_backend(self.backend, cfg).map_err(|e| e.to_string())
    }
    fn connect(self) -> Result<DeviceClient, String> {
        let client = self.spawn()?;
        let _ = client
            .wait_ready(Duration::from_secs(5))
            .map_err(|e| format!("Failed to connect/handshake: {e}"))?;
        Ok(client)
    }
}

fn cmd_list(backend: &impl DeviceBackend, aigo_pids: Vec<u32>) -> Result<(), String> {
    if !aigo_pids.is_empty() {
        println!(
            "WARNING: AIGO.exe process(es) detected (PIDs: {:?}). If open fails with sharing error, close the main app.",
            aigo_pids
        );
    }

    let devices = backend.enumerate().map_err(|e| e.to_string())?;
    if devices.is_empty() {
        println!("No Byyeetek / AIGO (VID 0x1D6B) HID devices found.");
        return Ok(());
    }

    println!("Found {} AIGO/Byyeetek HID interface(s):", devices.len());
    for (idx, dev) in devices.iter().enumerate() {
        let project = find_device(dev.vid, dev.pid)
            .map(|s| format!("{} ({})", s.project_code, s.description))
            .unwrap_or_else(|| "Unknown 0x1D6B model".to_string());
        println!(
            "[{}] VID:PID = 0x{:04X}:0x{:04X} | {}",
            idx, dev.vid, dev.pid, project
        );
        println!(
            "    Manufacturer : {}",
            dev.manufacturer.as_deref().unwrap_or("<none>")
        );
        println!(
            "    Product      : {}",
            dev.product.as_deref().unwrap_or("<none>")
        );
        println!(
            "    Serial       : {}",
            dev.serial.as_deref().unwrap_or("<none>")
        );
        println!(
            "    Reports      : IN {}B / OUT {}B (usage 0x{:04X}:0x{:04X})",
            dev.input_report_len, dev.output_report_len, dev.usage_page, dev.usage
        );
        println!("    Path         : {}", dev.path);
    }

    Ok(())
}

fn cmd_generate_test_image(output: PathBuf, quality: u8) -> Result<(), String> {
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create directory {}: {e}", parent.display()))?;
        }
    }

    let rgb = generate_test_pattern_rgb(R360_WIDTH as u32, R360_HEIGHT as u32);
    let (jpeg, used_q) = encode_baseline_jpeg(&rgb, R360_WIDTH, R360_HEIGHT, quality)?;
    fs::write(&output, &jpeg).map_err(|e| format!("Failed to write {}: {e}", output.display()))?;

    let blocks = jpeg.len().div_ceil(TLV_MAX_CHUNK_LEN);
    println!(
        "Generated {} ({}x{}, Q={}, {} bytes, {} TLV packets, SOI=FF D8, EOI=FF D9)",
        output.display(),
        R360_WIDTH,
        R360_HEIGHT,
        used_q,
        jpeg.len(),
        blocks
    );
    Ok(())
}

fn cmd_probe(target: Target<impl DeviceBackend>) -> Result<(), String> {
    let client = target.connect()?;
    let info = client.probe_conn().map_err(|e| e.to_string())?;
    let snap = client.status();
    if let Some(dev) = snap.device_info {
        println!(
            "Device: 0x{:04X}:0x{:04X} (serial: {}, IN {}B / OUT {}B)",
            dev.vid,
            dev.pid,
            dev.serial.as_deref().unwrap_or("<none>"),
            dev.input_report_len,
            dev.output_report_len
        );
    }
    println!("State: {}", snap.state.as_str());
    println!("ConnInfo: {info:#?}");
    Ok(())
}

fn cmd_push_image(
    path: Option<PathBuf>,
    target: Target<impl DeviceBackend>,
    quality: u8,
    rotate: u16,
    frames: u32,
    interval_ms: u64,
    hold_secs: u64,
) -> Result<(), String> {
    let raw_rgb = match path {
        Some(ref p) => {
            println!("Loading image: {}", p.display());
            load_and_fit_rgb(p, R360_WIDTH as u32, R360_HEIGHT as u32)?
        }
        None => {
            println!("Using built-in 320x320 diagnostic test pattern");
            generate_test_pattern_rgb(R360_WIDTH as u32, R360_HEIGHT as u32)
        }
    };
    let rgb = rotate_rgb(&raw_rgb, R360_WIDTH as u32, R360_HEIGHT as u32, rotate)?;
    let (jpeg, used_q) = encode_baseline_jpeg(&rgb, R360_WIDTH, R360_HEIGHT, quality)?;
    let block_count = jpeg.len().div_ceil(TLV_MAX_CHUNK_LEN);
    println!(
        "Prepared baseline JPEG: {}x{}, rotate={}°, Q={}, {} bytes, {} TLV packets",
        R360_WIDTH,
        R360_HEIGHT,
        rotate,
        used_q,
        jpeg.len(),
        block_count
    );

    let clock = target.clock;
    let current_sec = || ((clock() / 1000) % 60) as u8;
    let client = target.connect()?;
    let rt = client
        .set_realtime_display(true)
        .map_err(|e| e.to_string())?;
    println!(
        "[POST realtimeDisplay 1 (enable=true)] status={} ack={:?}",
        rt.status_code, rt.ack_number
    );

    let total_frames = frames.max(1);
    for i in 0..total_frames {
        client.push_jpeg(jpeg.clone(), current_sec());
        if i + 1 < total_frames && interval_ms > 0 {
            thread::sleep(Duration::from_millis(interval_ms));
        }
    }
    thread::sleep(Duration::from_millis(60));
    let snap = client.status();
    println!(
        "Burst done: sent={}, dropped={}, last_frame={:.2} ms",
        snap.frames_sent, snap.frames_dropped, snap.last_frame_ms
    );

    if hold_secs > 0 {
        println!(
            "Holding display alive for {hold_secs}s (worker auto-heartbeat + 1 Hz refresh)..."
        );
        for _ in 0..hold_secs {
            thread::sleep(Duration::from_secs(1));
            client.push_jpeg(jpeg.clone(), current_sec());
        }
        let end = client.status();
        println!(
            "Hold finished: state={}, sent={}, dropped={}, reconnects={}",
            end.state.as_str(),
            end.frames_sent,
            end.frames_dropped,
            end.reconnect_count
        );
    }

    Ok(())
}

fn cmd_brightness(target: Target<impl DeviceBackend>, level: u8) -> Result<(), String> {
    let client = target.connect()?;
    let resp = client.set_brightness(level).map_err(|e| e.to_string())?;
    println!(
        "[brightness={}] status={} ack={:?} body={}",
        level.min(100),
        resp.status_code,
        resp.ack_number,
        resp.body_str().unwrap_or("<non-utf8>")
    );
    Ok(())
}

fn cmd_rotate(target: Target<impl DeviceBackend>, degree: u16) -> Result<(), String> {
    let req = ControlRequest::rotate(0, (target.clock)(), degree).map_err(|e| e.to_string())?;
    let client = target.connect()?;
    let resp = client.send_request(req).map_err(|e| e.to_string())?;
    println!(
        "[rotate={degree}] status={} ack={:?} body={}",
        resp.status_code,
        resp.ack_number,
        resp.body_str().unwrap_or("<non-utf8>")
    );
    Ok(())
}

fn cmd_timeout(target: Target<impl DeviceBackend>, seconds: u32) -> Result<(), String> {
    let client = target.connect()?;
    let resp = client.set_timeout(seconds).map_err(|e| e.to_string())?;
    println!(
        "[timeout={seconds}] status={} ack={:?} body={}",
        resp.status_code,
        resp.ack_number,
        resp.body_str().unwrap_or("<non-utf8>")
    );
    Ok(())
}

fn cmd_power(target: Target<impl DeviceBackend>, resume: bool) -> Result<(), String> {
    let client = target.connect()?;
    let resp = client.set_power(resume).map_err(|e| e.to_string())?;
    let label = if resume { "resume" } else { "suspend" };
    println!(
        "[power={label}] status={} ack={:?} body={}",
        resp.status_code,
        resp.ack_number,
        resp.body_str().unwrap_or("<non-utf8>")
    );
    Ok(())
}

fn cmd_display_in_sleep(target: Target<impl DeviceBackend>, enable: bool) -> Result<(), String> {
    let client = target.connect()?;
    let resp = client
        .set_display_in_sleep(enable)
        .map_err(|e| e.to_string())?;
    println!(
        "[displayInSleep={enable}] status={} ack={:?} body={}",
        resp.status_code,
        resp.ack_number,
        resp.body_str().unwrap_or("<non-utf8>")
    );
    Ok(())
}

fn cmd_mode(target: Target<impl DeviceBackend>, mode: u8) -> Result<(), String> {
    let client = target.connect()?;
    let resp = client.set_mode(mode).map_err(|e| e.to_string())?;
    println!(
        "[mode={mode}] status={} ack={:?} body={}",
        resp.status_code,
        resp.ack_number,
        resp.body_str().unwrap_or("<non-utf8>")
    );
    Ok(())
}

fn cmd_raw(
    target: Target<impl DeviceBackend>,
    method_str: &str,
    cmd_str: &str,
    json: Option<&str>,
) -> Result<(), String> {
    let req = parse_raw(method_str, cmd_str, json, (target.clock)())?;
    let client = target.connect()?;
    let method = req.method;
    let cmd = req.command;
    let resp = client.send_request(req).map_err(|e| e.to_string())?;
    println!(
        "[{} {}] status={} ack={:?} body={}",
        method.as_str(),
        cmd.as_str(),
        resp.status_code,
        resp.ack_number,
        resp.body_str().unwrap_or("<non-utf8>")
    );
    Ok(())
}

fn parse_raw(
    method_str: &str,
    cmd_str: &str,
    json: Option<&str>,
    date_ms: u64,
) -> Result<ControlRequest, String> {
    let method = Method::from_str_name(method_str)
        .ok_or_else(|| format!("Invalid method '{method_str}' (use POST, STATE, or GET)"))?;
    let cmd =
        Command::from_str_name(cmd_str).ok_or_else(|| format!("Unknown command '{cmd_str}'"))?;
    let req = match json {
        Some(body) => ControlRequest::json(method, cmd, 0, date_ms, body.as_bytes()),
        None => ControlRequest {
            method,
            command: cmd,
            seq_number: 0,
            date_ms,
            content_type: None,
            body: Vec::new(),
        },
    };

    req.checked().map_err(|e| format!("SAFETY BLOCK: {e}"))
}

fn cmd_bench(
    target: Target<impl DeviceBackend>,
    fps: u32,
    secs: u64,
    quality: u8,
) -> Result<(), String> {
    let target_fps = fps.clamp(1, 60);
    let duration = Duration::from_secs(secs.max(1));
    let frame_period = Duration::from_secs_f64(1.0 / target_fps as f64);

    let base_rgb = generate_test_pattern_rgb(R360_WIDTH as u32, R360_HEIGHT as u32);
    // Pre-encode a 40-frame animation cycle so bench measures transport throughput without CPU encode jitter.
    let mut cycle_jpegs = Vec::with_capacity(40);
    let mut avg_bytes = 0usize;
    for i in 0..40u64 {
        let rgb = overlay_bench_bar(&base_rgb, R360_WIDTH as u32, R360_HEIGHT as u32, i);
        let (jpeg, _) = encode_baseline_jpeg(&rgb, R360_WIDTH, R360_HEIGHT, quality)?;
        avg_bytes += jpeg.len();
        cycle_jpegs.push(jpeg);
    }
    avg_bytes /= cycle_jpegs.len();
    println!(
        "Prepared {} animated frames (avg {} bytes, target {} FPS for {:?})",
        cycle_jpegs.len(),
        avg_bytes,
        target_fps,
        duration
    );

    let clock = target.clock;
    let current_sec = || ((clock() / 1000) % 60) as u8;
    let client = target.connect()?;
    let _ = client
        .set_realtime_display(true)
        .map_err(|e| e.to_string())?;

    let start = Instant::now();
    let mut next_tick = start;
    let mut submitted = 0u64;
    let mut frame_ms_sum = 0.0f64;
    let mut frame_ms_samples = 0u64;

    while start.elapsed() < duration {
        let idx = (submitted as usize) % cycle_jpegs.len();
        client.push_jpeg(cycle_jpegs[idx].clone(), current_sec());
        submitted += 1;

        let snap = client.status();
        if snap.last_frame_ms > 0.0 {
            frame_ms_sum += snap.last_frame_ms;
            frame_ms_samples += 1;
        }

        next_tick += frame_period;
        let now = Instant::now();
        if next_tick > now {
            thread::sleep(next_tick - now);
        }
    }

    // Give worker a brief moment to flush the very last submitted frame
    thread::sleep(Duration::from_millis(80));
    let elapsed = start.elapsed().as_secs_f64();
    let end = client.status();
    let achieved_fps = end.frames_sent as f64 / elapsed;
    let avg_ms = if frame_ms_samples > 0 {
        frame_ms_sum / frame_ms_samples as f64
    } else {
        end.last_frame_ms
    };

    println!(
        "Bench complete ({:.2}s): submitted={}, sent={}, dropped={}, achieved={:.2} FPS, avg_transfer={:.2} ms, reconnects={}, last_error={:?}",
        elapsed,
        submitted,
        end.frames_sent,
        end.frames_dropped,
        achieved_fps,
        avg_ms,
        end.reconnect_count,
        end.last_error
    );
    Ok(())
}

fn cmd_watch(target: Target<impl DeviceBackend>, secs: u64) -> Result<(), String> {
    let pid = target.pid;
    let client = target.spawn()?;
    let start = Instant::now();
    println!("Watching 0x{AIGO_VID:04X}:0x{pid:04X} (unplug/replug to verify auto-reconnect)...");

    loop {
        let snap = client.status();
        println!(
            "[{:5.1}s] state={:<12} rt={} sent={} dropped={} reconnects={} last_err={}",
            start.elapsed().as_secs_f32(),
            snap.state.as_str(),
            snap.realtime_enabled,
            snap.frames_sent,
            snap.frames_dropped,
            snap.reconnect_count,
            snap.last_error.as_deref().unwrap_or("-")
        );
        if secs > 0 && start.elapsed() >= Duration::from_secs(secs) {
            break;
        }
        thread::sleep(Duration::from_secs(1));
    }

    Ok(())
}

fn safety_check_pid(pid: u16) -> Result<(), String> {
    if is_forbidden_bootloader(AIGO_VID, pid) || pid == 0x6677 {
        return Err("SAFETY BLOCK: Refusing to target firmware bootloader PID 0x6677.".to_string());
    }
    if find_device(AIGO_VID, pid).is_none() {
        return Err(format!("SAFETY BLOCK: unknown PID {pid:04X}"));
    }
    Ok(())
}

fn warn_if_aigo_running(pids: Vec<u32>) {
    if !pids.is_empty() {
        eprintln!(
            "WARNING: AIGO.exe process(es) detected (PIDs: {:?}). If open fails, exit official AIGO.exe.",
            pids
        );
    }
}

fn parse_u16_hex_or_dec(s: &str) -> Result<u16, String> {
    let trimmed = s.trim();
    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        u16::from_str_radix(hex, 16).map_err(|e| format!("Invalid hex PID '{s}': {e}"))
    } else {
        trimmed
            .parse::<u16>()
            .map_err(|e| format!("Invalid decimal PID '{s}': {e}"))
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsed_cli_dispatch_uses_only_the_injected_device() {
        let backend = aigo_transport::MockBackend::new();
        let run = |args: &[&str]| {
            let cli = Cli::try_parse_from(std::iter::once("aigo-cli").chain(args.iter().copied()))
                .unwrap();
            dispatch(cli, backend.clone(), Vec::new, || 61_000)
        };
        run(&["list"]).unwrap();
        for args in [
            &["probe", "--pid", "0xffff"][..],
            &["watch", "--pid", "0x6677"],
            &["rotate", "45"],
            &["raw", "POST", "brightness", "{}"],
        ] {
            assert!(run(args).is_err());
        }
        assert!(backend.state.lock().unwrap().received_commands.is_empty());
        run(&["probe", "--pid", "0x011D"]).unwrap();
        run(&["brightness", "45"]).unwrap();
        assert_eq!(backend.state.lock().unwrap().brightness, 45);
        run(&["rotate", "90"]).unwrap();
        assert_eq!(backend.state.lock().unwrap().degree, 90);
        run(&["raw", "POST", "brightness", r#"{"value":31}"#]).unwrap();
        assert_eq!(backend.state.lock().unwrap().brightness, 31);
        run(&["push-image", "--frames", "1", "--hold-secs", "0"]).unwrap();
        let state = backend.state.lock().unwrap();
        assert_eq!(state.received_frames.len(), 1);
        assert!(state.received_frames[0].starts_with(&[255, 216]));
    }

    #[test]
    fn validate_raw_before_connecting() {
        let parse_raw = |method: &str, command: &str, json: Option<&str>| {
            super::parse_raw(method, command, json, 1000)
        };
        assert!(parse_raw("POST", "conn", None).is_ok());
        assert!(parse_raw("STATE", "all", Some(r#"{"heartbeat":1}"#)).is_ok());
        let req = parse_raw("POST", "mode", Some(r#"{ "value" : 255 }"#)).unwrap();
        assert_eq!(req.body, br#"{"value":255}"#);
        for (cmd, json) in [
            ("mode", "{}"),
            ("timeout", r#"{"value":0,"value":1}"#),
            ("timeout", r#"{"value":-1}"#),
            ("timeout", r#"{"value":4294967296}"#),
            ("mode", r#"{"value":256}"#),
            ("brightness", r#"{"value":101}"#),
            ("rotate", r#"{"degree":91}"#),
            ("displayInSleep", r#"{"enable":1}"#),
            ("realtimeDisplay", r#"{"enable":true,"extra":0}"#),
            ("power", r#"{"event":"other"}"#),
            ("config", "{}"),
            ("fanLCDSet", "{}"),
            ("reboot", "{}"),
        ] {
            assert!(parse_raw("POST", cmd, Some(json)).is_err(), "{cmd}");
        }
        assert!(parse_raw("GET", "conn", None).is_err());
        assert!(parse_raw("POST", "mode", None).is_err());
        assert!(safety_check_pid(0xffff).is_err());
    }
}
