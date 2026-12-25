//! 4-thread application coordinator decoupling UI, Telemetry, Render+mirvm, and HID I/O.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aigo_media::{detect_ffmpeg, MediaLibrary};
use aigo_proto::AIGO_VID;
use aigo_render::{find_preset, preset_cyber_telemetry, RenderEngine};
use aigo_telemetry::TelemetryWorker;
use aigo_transport::{ClientConfig, DeviceClient};
use aigo_ui::{AppConfig, UiCommand, UiSharedState};

use crate::win_platform::set_autostart;

/// Running background threads powering the AIGO-RS desktop app.
pub struct Coordinator {
    pub shared: Arc<Mutex<UiSharedState>>,
    pub cmd_tx: mpsc::Sender<UiCommand>,
    shutdown: Arc<AtomicBool>,
    render_handle: Option<JoinHandle<()>>,
    telemetry: Option<TelemetryWorker>,
    device: Option<DeviceClient>,
}

impl Coordinator {
    pub fn start(config: AppConfig, config_path: PathBuf) -> Self {
        let telemetry = TelemetryWorker::spawn(config.sample_rate);
        let spec = telemetry.spec().clone();

        let shared = Arc::new(Mutex::new(UiSharedState::new(config.clone(), spec)));
        if let Ok(mut st) = shared.lock() {
            st.ffmpeg_available = detect_ffmpeg().is_some();
            if let Ok(lib) = MediaLibrary::load_or_create(config.media_dir.clone()) {
                st.media_items = lib.list_items().to_vec();
            }
            let cpu_msg = format!("Telemetry started: {}", st.spec.cpu_brand);
            st.push_log(cpu_msg);
        }

        let dev_cfg = ClientConfig {
            vid: AIGO_VID,
            pid: config.target_pid,
            ..ClientConfig::default()
        };
        let device = match DeviceClient::spawn_windows(dev_cfg) {
            Ok(c) => Some(c),
            Err(err) => {
                if let Ok(mut st) = shared.lock() {
                    st.push_log(format!("Device client error: {err}"));
                }
                None
            }
        };

        let (cmd_tx, cmd_rx) = mpsc::channel::<UiCommand>();
        let shutdown = Arc::new(AtomicBool::new(false));

        let initial_theme = find_preset(&config.active_theme_id).unwrap_or_else(preset_cyber_telemetry);
        let search_dirs = vec![config.theme_dir.clone(), PathBuf::from("themes/mirx")];
        let initial_rot = if config.rotation != 0 {
            Some(config.rotation)
        } else {
            None
        };

        let t_shared = Arc::clone(&shared);
        let t_shutdown = Arc::clone(&shutdown);

        let device_arc = device.map(Arc::new);
        let telemetry_arc = Arc::new(telemetry);

        let r_dev = device_arc.clone();
        let r_tel = Arc::clone(&telemetry_arc);
        let r_cfg_path = config_path;

        let render_handle = thread::Builder::new()
            .name("aigo-render".to_string())
            .spawn(move || {
                let mut engine = RenderEngine::new(initial_theme, search_dirs);
                engine.set_rotation_override(initial_rot);
                let mut library = MediaLibrary::load_or_create(config.media_dir.clone()).ok();
                let mut last_mirx_scan = Instant::now() - Duration::from_secs(10);

                while !t_shutdown.load(Ordering::Relaxed) {
                    let frame_start = Instant::now();

                    // Drain all queued UI commands without blocking UI thread.
                    while let Ok(cmd) = cmd_rx.try_recv() {
                        handle_command(
                            cmd,
                            &t_shared,
                            &mut engine,
                            &r_dev,
                            &r_tel,
                            &mut library,
                            &r_cfg_path,
                        );
                    }

                    // Periodically refresh .mirx theme discovery list.
                    if last_mirx_scan.elapsed() >= Duration::from_secs(3) {
                        last_mirx_scan = Instant::now();
                        let discovered = engine.mirx_manager().discover_themes();
                        if let Ok(mut st) = t_shared.lock() {
                            st.mirx_themes = discovered;
                            st.mirx_active_name = engine
                                .mirx_manager()
                                .active()
                                .map(|a| a.path.file_name().unwrap_or_default().to_string_lossy().into_owned());
                            st.mirx_error = engine.mirx_manager().last_error().map(str::to_string);
                        }
                    }

                    let snap = r_tel.latest();
                    let hist = r_tel.history();
                    let unit = t_shared
                        .lock()
                        .map(|s| s.config.temp_unit)
                        .unwrap_or_default();

                    match engine.render_frame(&snap, &hist, unit) {
                        Ok(frame) => {
                            if let Some(ref dev) = r_dev {
                                dev.push_jpeg(frame.jpeg.clone(), current_sec());
                            }
                            if let Ok(mut st) = t_shared.lock() {
                                st.telemetry = snap;
                                st.history = hist;
                                st.preview_rgb = frame.rgb;
                                st.preview_w = frame.width;
                                st.preview_h = frame.height;
                                st.render_ms = frame.render_ms;
                                st.jpeg_bytes = frame.jpeg.len();
                                st.is_capturing = engine.is_capturing();
                                if let Some(ref dev) = r_dev {
                                    st.device_status = dev.status();
                                }
                                if let Some(notice) = frame.mirx_fallback_notice {
                                    st.push_log(notice);
                                }
                                st.bump();
                            }
                        }
                        Err(err) => {
                            if let Ok(mut st) = t_shared.lock() {
                                st.push_log(format!("Render error: {err}"));
                            }
                        }
                    }

                    let target_fps = engine.target_fps().max(1);
                    let period = Duration::from_secs_f64(1.0 / target_fps as f64);
                    let spent = frame_start.elapsed();
                    if spent < period {
                        let rem = period - spent;
                        let mut slept = Duration::ZERO;
                        while slept < rem && !t_shutdown.load(Ordering::Relaxed) {
                            let step = (rem - slept).min(Duration::from_millis(25));
                            thread::sleep(step);
                            slept += step;
                        }
                    }
                }
            })
            .expect("spawn render thread");

        Self {
            shared,
            cmd_tx,
            shutdown,
            render_handle: Some(render_handle),
            telemetry: None,
            device: None,
        }
    }

    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(h) = self.render_handle.take() {
            let _ = h.join();
        }
        if let Some(t) = self.telemetry.take() {
            t.shutdown();
        }
        if let Some(d) = self.device.take() {
            d.shutdown();
        }
    }
}

impl Drop for Coordinator {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_command(
    cmd: UiCommand,
    shared: &Arc<Mutex<UiSharedState>>,
    engine: &mut RenderEngine,
    device: &Option<Arc<DeviceClient>>,
    telemetry: &Arc<TelemetryWorker>,
    library: &mut Option<MediaLibrary>,
    config_path: &PathBuf,
) {
    let mut log_msg: Option<String> = None;
    match cmd {
        UiCommand::SetBrightness(val) => {
            if let Ok(mut st) = shared.lock() {
                st.config.brightness = val.min(100);
            }
            if let Some(dev) = device {
                log_msg = Some(format!("brightness={val}: {:?}", dev.set_brightness(val).map(|r| r.status_code)));
            }
        }
        UiCommand::SetRotate(deg) => {
            if let Ok(mut st) = shared.lock() {
                st.config.rotation = deg;
            }
            engine.set_rotation_override(Some(deg));
            if let Some(dev) = device {
                log_msg = Some(format!("rotate={deg}: {:?}", dev.set_rotate(deg).map(|r| r.status_code)));
            }
        }
        UiCommand::SetTimeout(sec) => {
            if let Ok(mut st) = shared.lock() {
                st.config.timeout_secs = sec;
            }
            if let Some(dev) = device {
                log_msg = Some(format!("timeout={sec}: {:?}", dev.set_timeout(sec).map(|r| r.status_code)));
            }
        }
        UiCommand::SetPower(resume) => {
            if let Some(dev) = device {
                log_msg = Some(format!("power={resume}: {:?}", dev.set_power(resume).map(|r| r.status_code)));
            }
        }
        UiCommand::SetDisplayInSleep(en) => {
            if let Ok(mut st) = shared.lock() {
                st.config.display_in_sleep = en;
            }
            if let Some(dev) = device {
                log_msg = Some(format!("displayInSleep={en}: {:?}", dev.set_display_in_sleep(en).map(|r| r.status_code)));
            }
        }
        UiCommand::SetMode(m) => {
            if let Ok(mut st) = shared.lock() {
                st.config.mode = m;
            }
            if let Some(dev) = device {
                log_msg = Some(format!("mode={m}: {:?}", dev.set_mode(m).map(|r| r.status_code)));
            }
        }
        UiCommand::SetRealtime(en) => {
            if let Some(dev) = device {
                log_msg = Some(format!("realtime={en}: {:?}", dev.set_realtime_display(en).map(|r| r.status_code)));
            }
        }
        UiCommand::ProbeDevice => {
            if let Some(dev) = device {
                match dev.probe_conn() {
                    Ok(info) => log_msg = Some(format!("PROBE OK: sn={:?} br={:?} deg={:?}", info.sn, info.brightness, info.degree)),
                    Err(e) => log_msg = Some(format!("PROBE ERR: {e}")),
                }
            }
        }
        UiCommand::ApplyPreset(id) => {
            if let Some(preset) = find_preset(&id) {
                let _ = engine.apply_theme(preset.clone());
                if let Ok(mut st) = shared.lock() {
                    st.config.active_theme_id = preset.id.clone();
                    st.editor.set_theme(preset);
                    st.push_log(format!("Applied preset: {id}"));
                }
            }
        }
        UiCommand::ApplyTheme(theme) => {
            if let Err(e) = engine.apply_theme(theme) {
                log_msg = Some(format!("ApplyTheme error: {e}"));
            }
        }
        UiCommand::SaveThemeJson(path) => {
            let res = engine.active_theme().save_to_json_file(&path);
            log_msg = Some(match res {
                Ok(()) => format!("Saved theme: {}", path.display()),
                Err(e) => format!("Save theme error: {e}"),
            });
        }
        UiCommand::LoadMirx(path) => {
            log_msg = Some(match engine.load_mirx_theme(path.clone()) {
                Ok(()) => format!("Loaded .mirx: {}", path.display()),
                Err(e) => format!("MIRX rejected: {e}"),
            });
        }
        UiCommand::ReloadMirx => {
            log_msg = Some(match engine.mirx_manager_mut().poll_hot_reload() {
                Ok(true) => "Hot-reloaded active .mirx theme".to_string(),
                Ok(false) => "No active .mirx change detected".to_string(),
                Err(e) => format!("Hot-reload failed: {e}"),
            });
        }
        UiCommand::StartCapture(region) => {
            log_msg = Some(match engine.start_screen_capture(region) {
                Ok(()) => "Started live screen capture casting".to_string(),
                Err(e) => format!("Screen capture error: {e}"),
            });
        }
        UiCommand::StopCapture => {
            engine.stop_screen_capture();
            log_msg = Some("Stopped screen capture casting".to_string());
        }
        UiCommand::ImportMedia(path) => {
            if let Some(lib) = library.as_mut() {
                match lib.import_file(&path, Default::default()) {
                    Ok(item) => {
                        if let Ok(mut st) = shared.lock() {
                            st.media_items = lib.list_items().to_vec();
                            st.push_log(format!("Imported media: {}", item.name));
                        }
                    }
                    Err(e) => log_msg = Some(format!("Import error: {e}")),
                }
            }
        }
        UiCommand::SetLanguage(lang) => {
            if let Ok(mut st) = shared.lock() {
                st.config.language = lang;
                st.push_log(format!("Language: {}", lang.label()));
            }
        }
        UiCommand::SetTempUnit(unit) => {
            if let Ok(mut st) = shared.lock() {
                st.config.temp_unit = unit;
                st.push_log(format!("Temp unit: {}", unit.suffix()));
            }
        }
        UiCommand::SetSampleRate(rate) => {
            telemetry.set_sample_rate(rate);
            if let Ok(mut st) = shared.lock() {
                st.config.sample_rate = rate;
                st.push_log(format!("Sample rate: {}", rate.as_str()));
            }
        }
        UiCommand::ToggleSleepOnLock => {
            if let Ok(mut st) = shared.lock() {
                st.config.sleep_on_lock = !st.config.sleep_on_lock;
            }
        }
        UiCommand::ToggleAutostart => {
            let next = shared.lock().map(|s| !s.config.autostart).unwrap_or(false);
            match set_autostart(next) {
                Ok(()) => {
                    if let Ok(mut st) = shared.lock() {
                        st.config.autostart = next;
                        st.push_log(format!("Autostart: {next}"));
                    }
                }
                Err(e) => log_msg = Some(format!("Autostart error: {e}")),
            }
        }
        UiCommand::ToggleMinimizeToTray => {
            if let Ok(mut st) = shared.lock() {
                st.config.minimize_to_tray = !st.config.minimize_to_tray;
            }
        }
        UiCommand::SaveConfig => {
            if let Ok(st) = shared.lock() {
                log_msg = Some(match st.config.save(config_path) {
                    Ok(()) => format!("Saved config to {}", config_path.display()),
                    Err(e) => format!("Save config error: {e}"),
                });
            }
        }
    }

    if let Some(msg) = log_msg {
        if let Ok(mut st) = shared.lock() {
            st.push_log(msg);
        }
    }
}

fn current_sec() -> u8 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.as_secs() % 60) as u8)
        .unwrap_or(0)
}
