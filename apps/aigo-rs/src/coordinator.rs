//! 4-thread application coordinator decoupling UI, Telemetry, Render+mirvm, and HID I/O.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aigo_media::{detect_ffmpeg, CropSetting, MediaKind, MediaLibrary};
use aigo_proto::AIGO_VID;
use aigo_render::{find_preset, preset_cyber_telemetry, BackgroundSpec, RenderEngine, ThemeManifest};
use aigo_telemetry::{TelemetryMask, TelemetrySnapshot, TelemetryWorker};
use aigo_transport::{ClientConfig, DeviceClient};
use aigo_ui::{AppConfig, UiCommand, UiSharedState};

use crate::win_platform::{
    open_folder_in_explorer, pick_media_file, pick_theme_open_file, pick_theme_save_file,
    set_autostart, set_minimize_to_tray_flag, set_sleep_on_lock_flag,
};

/// Running background threads powering the AIGO-RS desktop app.
pub struct Coordinator {
    pub shared: Arc<Mutex<UiSharedState>>,
    pub cmd_tx: mpsc::Sender<UiCommand>,
    shutdown: Arc<AtomicBool>,
    render_handle: Option<JoinHandle<()>>,
    telemetry: Option<Arc<TelemetryWorker>>,
    device: Option<Arc<DeviceClient>>,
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
            st.saved_themes = scan_saved_themes(&config.theme_dir);
            let cpu_msg = format!("Telemetry started: {}", st.spec.cpu_brand);
            st.push_log(cpu_msg);
        }

        let dev_cfg = ClientConfig {
            vid: AIGO_VID,
            pid: config.target_pid,
            initial_display_in_sleep: Some(config.display_in_sleep),
            initial_timeout_secs: Some(config.timeout_secs),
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

        let active_theme_path = config_path
            .parent()
            .map(|p| p.join("active_theme.json"))
            .unwrap_or_else(|| PathBuf::from("active_theme.json"));

        let initial_theme = if active_theme_path.is_file() {
            ThemeManifest::load_from_json_file(&active_theme_path)
                .unwrap_or_else(|_| find_preset(&config.active_theme_id).unwrap_or_else(preset_cyber_telemetry))
        } else {
            find_preset(&config.active_theme_id).unwrap_or_else(preset_cyber_telemetry)
        };
        if let Ok(mut st) = shared.lock() {
            st.media_crop = media_crop_from_bg(&initial_theme.background);
            st.editor.set_theme(initial_theme.clone());
            st.active_media_label = media_label_from_bg(&initial_theme.background);
        }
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
        let r_active_theme_path = active_theme_path;
        let r_cmd_tx = cmd_tx.clone();

        let render_handle = thread::Builder::new()
            .name("aigo-render".to_string())
            .spawn(move || {
                let mut engine = RenderEngine::new(initial_theme, search_dirs);
                engine.set_rotation_override(initial_rot);
                engine.set_video_fps(config.video_fps);
                let mut library = MediaLibrary::load_or_create(config.media_dir.clone()).ok();
                let initial_mirx = engine.mirx_manager().discover_themes();
                if let Ok(mut st) = t_shared.lock() {
                    st.mirx_themes = initial_mirx;
                }
                let mut last_mirx_scan = Instant::now();
                let mut last_tel_ts = 0u64;
                let mut last_dev_frames = 0u64;
                let mut last_dev_state = aigo_transport::ConnectionState::Disconnected;
                let mut hi_timer = HighResTimer::new();
                let mut next_tick = Instant::now();
                let mut last_target_fps = 0u8;
                let mut fps_frames = 0u32;
                let mut fps_win_start = Instant::now();
                let mut measured_fps = 0.0f32;
                let mut pending_cmd: Option<UiCommand> = None;
                let mut last_visible = true;
                let mut last_theme_mask = TelemetryMask::ALL;
                let mut cached_hist: Vec<TelemetrySnapshot> = Vec::new();
                let empty_snap = TelemetrySnapshot::default();

                while !t_shutdown.load(Ordering::Relaxed) {
                    // Drain all queued UI commands without blocking UI thread.
                    if let Some(cmd) = pending_cmd.take() {
                        handle_command(
                            cmd,
                            &t_shared,
                            &mut engine,
                            &r_dev,
                            &r_tel,
                            &mut library,
                            &r_cfg_path,
                            &r_active_theme_path,
                            &r_cmd_tx,
                        );
                    }
                    while let Ok(cmd) = cmd_rx.try_recv() {
                        handle_command(
                            cmd,
                            &t_shared,
                            &mut engine,
                            &r_dev,
                            &r_tel,
                            &mut library,
                            &r_cfg_path,
                            &r_active_theme_path,
                            &r_cmd_tx,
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

                    let visible = is_window_visible_now();
                    let theme_mask = engine.required_telemetry_mask();
                    if visible != last_visible {
                        r_tel.set_window_visible(visible);
                        last_visible = visible;
                    }
                    if theme_mask != last_theme_mask {
                        r_tel.set_theme_mask(theme_mask);
                        last_theme_mask = theme_mask;
                        if let Ok(mut st) = t_shared.lock() {
                            st.theme_telemetry_mask = theme_mask;
                            st.bump();
                        }
                    }

                    let need_tel = visible || !theme_mask.is_empty();
                    let need_hist = visible || theme_mask.contains(TelemetryMask::HISTORY);
                    let fetched_snap = if need_tel {
                        Some(r_tel.latest())
                    } else {
                        None
                    };
                    let snap_ref: &TelemetrySnapshot =
                        fetched_snap.as_ref().unwrap_or(&empty_snap);
                    let tel_changed = need_tel && snap_ref.timestamp_ms != last_tel_ts;
                    if need_hist && (tel_changed || cached_hist.is_empty()) {
                        cached_hist = r_tel.history();
                    }
                    let unit = t_shared
                        .lock()
                        .map(|s| s.config.temp_unit)
                        .unwrap_or_default();

                    match engine.render_frame(snap_ref, &cached_hist, unit) {
                        Ok(frame) => {
                            if let Some(ref dev) = r_dev {
                                dev.push_jpeg(frame.jpeg.clone(), current_sec());
                            }
                            fps_frames += 1;
                            let fps_elapsed = fps_win_start.elapsed();
                            if fps_elapsed >= Duration::from_millis(500) {
                                measured_fps = fps_frames as f32 / fps_elapsed.as_secs_f32();
                                fps_frames = 0;
                                fps_win_start = Instant::now();
                            }
                            if visible {
                                if let Ok(mut st) = t_shared.lock() {
                                    let dev_st = r_dev.as_ref().map(|d| d.status());
                                    let dev_changed = dev_st.as_ref().is_some_and(|d| {
                                        d.state != last_dev_state
                                            || (tel_changed && d.frames_sent != last_dev_frames)
                                    });
                                    if let Some(s) = fetched_snap {
                                        if tel_changed {
                                            last_tel_ts = s.timestamp_ms;
                                            st.telemetry = s;
                                            st.history = cached_hist.clone();
                                        }
                                    }
                                    if let Some(d) = dev_st {
                                        last_dev_state = d.state;
                                        if tel_changed {
                                            last_dev_frames = d.frames_sent;
                                        }
                                        st.device_status = d;
                                    }
                                    st.preview_rgb = frame.rgb;
                                    st.preview_w = frame.width;
                                    st.preview_h = frame.height;
                                    st.render_ms = frame.render_ms;
                                    st.jpeg_bytes = frame.jpeg.len();
                                    st.live_fps = measured_fps;
                                    st.is_capturing = engine.is_capturing();
                                    if let Some(notice) = frame.mirx_fallback_notice {
                                        st.push_log(notice);
                                    }
                                    if tel_changed || dev_changed {
                                        st.bump();
                                    } else {
                                        st.bump_preview();
                                    }
                                }
                            } else if let Some(notice) = frame.mirx_fallback_notice {
                                if let Ok(mut st) = t_shared.lock() {
                                    st.push_log(notice);
                                }
                            }
                        }
                        Err(err) => {
                            if let Ok(mut st) = t_shared.lock() {
                                st.push_log(format!("Render error: {err}"));
                            }
                        }
                    }

                    let target_fps = engine.target_fps().max(1);
                    hi_timer.set_active(target_fps >= 8);
                    if target_fps != last_target_fps {
                        last_target_fps = target_fps;
                        next_tick = Instant::now();
                    }
                    let period = Duration::from_secs_f64(1.0 / target_fps as f64);
                    next_tick += period;
                    if Instant::now() > next_tick + period * 2 {
                        next_tick = Instant::now();
                    }
                    while let Some(rem) = next_tick.checked_duration_since(Instant::now()) {
                        if t_shutdown.load(Ordering::Relaxed) {
                            break;
                        }
                        if rem > Duration::from_millis(3) {
                            let wait = (rem - Duration::from_millis(2)).min(Duration::from_millis(25));
                            match cmd_rx.recv_timeout(wait) {
                                Ok(cmd) => {
                                    pending_cmd = Some(cmd);
                                    break;
                                }
                                Err(mpsc::RecvTimeoutError::Timeout) => {
                                    if !last_visible && is_window_visible_now() {
                                        r_tel.set_window_visible(true);
                                        last_visible = true;
                                        break;
                                    }
                                }
                                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            }
                        } else if target_fps >= 8 {
                            thread::yield_now();
                        } else {
                            thread::sleep(rem);
                            break;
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
            telemetry: Some(telemetry_arc),
            device: device_arc,
        }
    }

    /// Returns a synchronous suspend callback safe to invoke from Win32 `WM_ENDSESSION`
    /// or `PBT_APMSUSPEND` handlers.
    pub fn make_shutdown_suspend_handler(&self) -> Arc<dyn Fn() + Send + Sync> {
        let dev = self.device.clone();
        let shared = Arc::clone(&self.shared);
        Arc::new(move || {
            if let Some(ref d) = dev {
                let keep_on = shared
                    .lock()
                    .map(|s| s.config.display_in_sleep && display_allowed(s.user_power_on))
                    .unwrap_or(false);
                d.suspend_for_shutdown(keep_on);
            }
        })
    }

    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(h) = self.render_handle.take() {
            let _ = h.join();
        }
        if let Some(ref d) = self.device {
            let keep_on = self
                .shared
                .lock()
                .map(|s| s.config.display_in_sleep && display_allowed(s.user_power_on))
                .unwrap_or(false);
            d.suspend_for_shutdown(keep_on);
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

fn display_allowed(user_on: bool) -> bool {
    user_on && !crate::win_platform::locked_for_sleep()
}

fn handle_command(
    cmd: UiCommand,
    shared: &Arc<Mutex<UiSharedState>>,
    engine: &mut RenderEngine,
    device: &Option<Arc<DeviceClient>>,
    telemetry: &Arc<TelemetryWorker>,
    library: &mut Option<MediaLibrary>,
    config_path: &PathBuf,
    active_theme_path: &PathBuf,
    cmd_tx: &mpsc::Sender<UiCommand>,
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
        UiCommand::SetPower(_) | UiCommand::SyncSessionPower => {
            let user_on = {
                let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                if let UiCommand::SetPower(on) = cmd {
                    st.user_power_on = on;
                }
                st.user_power_on
            };
            // System events can only remove their own reason for keeping the LCD dark.
            if let Some(dev) = device {
                if !crate::win_platform::system_suspended() {
                    let resume = display_allowed(user_on);
                    log_msg = Some(format!("power={resume}: {:?}", dev.set_power(resume).map(|r| r.status_code)));
                }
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
                let _ = preset.save_to_json_file(active_theme_path);
                if let Ok(mut st) = shared.lock() {
                    st.config.active_theme_id = preset.id.clone();
                    st.editor.set_theme(preset);
                    st.active_media_label = None;
                    st.push_log(format!("Applied preset: {id}"));
                }
            }
        }
        UiCommand::ApplyTheme(theme) => {
            if let Err(e) = engine.apply_theme(theme.clone()) {
                log_msg = Some(format!("ApplyTheme error: {e}"));
            } else {
                let _ = theme.save_to_json_file(active_theme_path);
                if let Ok(mut st) = shared.lock() {
                    st.active_media_label = media_label_from_bg(&theme.background);
                }
            }
        }
        UiCommand::SaveThemeJson(path) => {
            let _ = engine.active_theme().save_to_json_file(active_theme_path);
            let res = engine.active_theme().save_to_json_file(&path);
            match res {
                Ok(()) => {
                    let fname = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    if let Ok(mut st) = shared.lock() {
                        st.saved_themes = scan_saved_themes(&st.config.theme_dir);
                        st.last_save_notice = Some(format!("已保存：{fname}"));
                        st.push_log(format!("Saved theme: {}", path.display()));
                    }
                }
                Err(e) => {
                    if let Ok(mut st) = shared.lock() {
                        st.last_save_notice = Some(format!("保存失败：{e}"));
                        st.push_log(format!("Save theme error: {e}"));
                    }
                }
            }
        }
        UiCommand::SaveThemeAsNew => {
            let dir = shared
                .lock()
                .map(|s| s.config.theme_dir.clone())
                .unwrap_or_else(|_| PathBuf::from("themes"));
            let _ = std::fs::create_dir_all(&dir);
            let mut idx = 1usize;
            let (new_id, out_path) = loop {
                let id = format!("custom_{idx}");
                let p = dir.join(format!("{id}.json"));
                if !p.exists() {
                    break (id, p);
                }
                idx += 1;
            };
            let mut theme = engine.active_theme().clone();
            theme.id = new_id.clone();
            theme.name = format!("自定义主题 {idx}");
            match theme.save_to_json_file(&out_path) {
                Ok(()) => {
                    let _ = engine.apply_theme(theme.clone());
                    let _ = theme.save_to_json_file(active_theme_path);
                    if let Ok(mut st) = shared.lock() {
                        st.editor.set_theme(theme);
                        st.saved_themes = scan_saved_themes(&dir);
                        st.last_save_notice = Some(format!("已另存为：{new_id}.json"));
                        st.push_log(format!("Saved new theme: {}", out_path.display()));
                    }
                }
                Err(e) => log_msg = Some(format!("另存主题失败: {e}")),
            }
        }
        UiCommand::ExportThemeDialog => {
            let (dir, default_name) = shared
                .lock()
                .map(|s| {
                    (
                        s.config.theme_dir.clone(),
                        format!("{}.json", s.editor.theme().id),
                    )
                })
                .unwrap_or_else(|_| (PathBuf::from("themes"), "theme.json".to_string()));
            let tx = cmd_tx.clone();
            let _ = thread::Builder::new()
                .name("aigo-theme-export".into())
                .spawn(move || {
                    if let Some(path) = pick_theme_save_file(&dir, &default_name) {
                        let _ = tx.send(UiCommand::SaveThemeJson(path));
                    }
                });
        }
        UiCommand::ImportThemeDialog => {
            let dir = shared
                .lock()
                .map(|s| s.config.theme_dir.clone())
                .unwrap_or_else(|_| PathBuf::from("themes"));
            let tx = cmd_tx.clone();
            let _ = thread::Builder::new()
                .name("aigo-theme-import".into())
                .spawn(move || {
                    if let Some(path) = pick_theme_open_file(&dir) {
                        let _ = tx.send(UiCommand::LoadSavedTheme(path));
                    }
                });
        }
        UiCommand::LoadSavedTheme(path) => match ThemeManifest::load_from_json_file(&path) {
            Ok(theme) => {
                let res = engine.apply_theme(theme.clone());
                match res {
                    Ok(()) => {
                        let _ = theme.save_to_json_file(active_theme_path);
                        let fname = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        if let Ok(mut st) = shared.lock() {
                            st.media_crop = media_crop_from_bg(&theme.background);
                            st.active_media_label = media_label_from_bg(&theme.background);
                            st.editor.set_theme(theme);
                            st.last_save_notice = Some(format!("已加载：{fname}"));
                            st.push_log(format!("Loaded theme: {}", path.display()));
                        }
                    }
                    Err(e) => {
                        if let Ok(mut st) = shared.lock() {
                            st.last_save_notice = Some(format!("加载失败：{e}"));
                            st.push_log(format!("Load theme bg error: {e}"));
                        }
                    }
                }
            }
            Err(e) => {
                if let Ok(mut st) = shared.lock() {
                    st.last_save_notice = Some(format!("读取失败：{e}"));
                    st.push_log(format!("Load theme error: {e}"));
                }
            }
        },
        UiCommand::DeleteSavedTheme(path) => {
            if std::fs::remove_file(&path).is_ok() {
                if let Ok(mut st) = shared.lock() {
                    st.saved_themes = scan_saved_themes(&st.config.theme_dir);
                    st.last_save_notice = Some("已删除主题文件".to_string());
                    st.push_log(format!("Deleted theme: {}", path.display()));
                }
            }
        }
        UiCommand::OpenThemesFolder => {
            if let Ok(st) = shared.lock() {
                open_folder_in_explorer(&st.config.theme_dir);
            }
        }
        UiCommand::LoadMirx(path) => {
            match engine.load_mirx_theme(path.clone()) {
                Ok(()) => {
                    let fname = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    if let Ok(mut st) = shared.lock() {
                        st.mirx_active_name = Some(fname.clone());
                        st.mirx_error = None;
                        st.last_save_notice = Some(format!("已运行 .mirx：{fname}"));
                        st.push_log(format!("Loaded .mirx: {}", path.display()));
                    }
                }
                Err(e) => {
                    if let Ok(mut st) = shared.lock() {
                        st.mirx_error = Some(e.clone());
                        st.last_save_notice = Some(format!(".mirx 加载失败：{e}"));
                        st.push_log(format!("MIRX rejected: {e}"));
                    }
                }
            }
        }
        UiCommand::ReloadMirx => {
            let discovered = engine.mirx_manager().discover_themes();
            let res = engine.mirx_manager_mut().poll_hot_reload();
            if let Ok(mut st) = shared.lock() {
                st.mirx_themes = discovered;
                st.mirx_active_name = engine
                    .mirx_manager()
                    .active()
                    .map(|a| a.path.file_name().unwrap_or_default().to_string_lossy().into_owned());
                st.mirx_error = engine.mirx_manager().last_error().map(str::to_string);
                match res {
                    Ok(true) => {
                        st.last_save_notice = Some("已热重载 .mirx 模块".to_string());
                        st.push_log("Hot-reloaded active .mirx theme");
                    }
                    Ok(false) => {
                        st.last_save_notice = Some("已刷新 .mirx 列表（无变更）".to_string());
                        st.push_log("Refreshed .mirx list (no active change)");
                    }
                    Err(e) => {
                        st.last_save_notice = Some(format!("热重载失败：{e}"));
                        st.push_log(format!("Hot-reload failed: {e}"));
                    }
                }
            }
        }
        UiCommand::UnloadMirx => {
            engine.unload_mirx();
            if let Ok(mut st) = shared.lock() {
                st.mirx_active_name = None;
                st.mirx_error = None;
                st.last_save_notice = Some("已切换回 JSON 主题".to_string());
                st.push_log("Unloaded .mirx theme (switched back to Track A JSON)");
            }
        }
        UiCommand::PickImageOrGif => {
            let tx = cmd_tx.clone();
            let _ = thread::Builder::new().name("aigo-file-dialog".into()).spawn(move || {
                if let Some(path) = pick_media_file(false) {
                    let _ = tx.send(UiCommand::ApplyMediaItem(path));
                }
            });
        }
        UiCommand::PickVideo => {
            let tx = cmd_tx.clone();
            let _ = thread::Builder::new().name("aigo-file-dialog".into()).spawn(move || {
                if let Some(path) = pick_media_file(true) {
                    let _ = tx.send(UiCommand::ApplyMediaItem(path));
                }
            });
        }
        UiCommand::ApplyMediaItem(path) => {
            let Some(kind) = MediaKind::from_path(&path) else {
                if let Ok(mut st) = shared.lock() {
                    st.push_log(format!("不支持的文件格式: {}", path.display()));
                }
                return;
            };
            let path_str = path.to_string_lossy().into_owned();
            let crop = shared.lock().map(|s| s.media_crop.clone()).unwrap_or_default();
            let res = match kind {
                MediaKind::Image => engine.set_image_background(path_str.clone(), crop),
                MediaKind::Gif => engine.set_gif_background(path_str.clone(), crop),
                MediaKind::Video => engine.set_video_background(path_str.clone(), crop),
            };
            match res {
                Ok(()) => {
                    // Add to persistent media library if not already present.
                    if let Some(lib) = library.as_mut() {
                        if !lib.list_items().iter().any(|it| it.path == path) {
                            let _ = lib.import_file(&path, CropSetting::default());
                        }
                        if let Ok(mut st) = shared.lock() {
                            st.media_items = lib.list_items().to_vec();
                        }
                    }
                    let saved = engine.active_theme().clone();
                    let _ = saved.save_to_json_file(active_theme_path);
                    let label = media_label_from_bg(&saved.background);
                    if let Ok(mut st) = shared.lock() {
                        st.editor.set_theme(saved);
                        st.active_media_label = label.clone();
                        st.push_log(format!("已投放媒体: {}", label.unwrap_or(path_str)));
                    }
                }
                Err(e) => {
                    log_msg = Some(format!("媒体投放失败: {e}"));
                }
            }
        }
        UiCommand::UpdateMediaCrop(crop) => {
            if let Err(e) = engine.update_media_crop(crop.clone()) {
                log_msg = Some(format!("裁剪更新失败: {e}"));
            } else {
                let saved = engine.active_theme().clone();
                let _ = saved.save_to_json_file(active_theme_path);
                if let Ok(mut st) = shared.lock() {
                    st.media_crop = crop;
                    st.editor.set_theme(saved);
                    st.bump_preview();
                }
            }
        }
        UiCommand::ResetMediaCrop => {
            let crop = CropSetting::default();
            let _ = engine.update_media_crop(crop.clone());
            let saved = engine.active_theme().clone();
            let _ = saved.save_to_json_file(active_theme_path);
            if let Ok(mut st) = shared.lock() {
                st.media_crop = crop;
                st.editor.set_theme(saved);
                st.push_log("已重置画面缩放与位置".to_string());
            }
        }
        UiCommand::ClearMediaBackground => {
            engine.clear_media_background();
            let saved = engine.active_theme().clone();
            let _ = saved.save_to_json_file(active_theme_path);
            if let Ok(mut st) = shared.lock() {
                st.editor.set_theme(saved);
                st.active_media_label = None;
                st.push_log("已恢复默认深色渐变背景".to_string());
            }
        }
        UiCommand::ToggleOsdOverlay => {
            let next = !engine.active_theme().osd_enabled;
            engine.set_osd_enabled(next);
            let saved = engine.active_theme().clone();
            let _ = saved.save_to_json_file(active_theme_path);
            if let Ok(mut st) = shared.lock() {
                st.editor.set_theme(saved);
                st.push_log(if next {
                    "已开启硬件数据叠加".to_string()
                } else {
                    "已关闭硬件数据叠加（纯净画面）".to_string()
                });
            }
        }
        UiCommand::DeleteMediaItem(id) => {
            if let Some(lib) = library.as_mut() {
                if lib.remove_item(&id).unwrap_or(false) {
                    if let Ok(mut st) = shared.lock() {
                        st.media_items = lib.list_items().to_vec();
                        st.push_log("已从素材库移除".to_string());
                    }
                }
            }
        }
        UiCommand::StartCapture(region) => {
            log_msg = Some(match engine.start_screen_capture(region) {
                Ok(()) => {
                    if let Ok(mut st) = shared.lock() {
                        st.active_media_label = Some("桌面区域实时捕捉".to_string());
                    }
                    "已开启桌面区域实时捕捉".to_string()
                }
                Err(e) => format!("Screen capture error: {e}"),
            });
        }
        UiCommand::StopCapture => {
            engine.stop_screen_capture();
            if let Ok(mut st) = shared.lock() {
                st.active_media_label = None;
            }
            log_msg = Some("已停止桌面区域捕捉".to_string());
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
                set_sleep_on_lock_flag(st.config.sleep_on_lock);
                let _ = st.config.save(config_path);
            }
        }
        UiCommand::ToggleAutostart => {
            let next = shared.lock().map(|s| !s.config.autostart).unwrap_or(false);
            match set_autostart(next) {
                Ok(()) => {
                    if let Ok(mut st) = shared.lock() {
                        st.config.autostart = next;
                        let _ = st.config.save(config_path);
                        st.push_log(if next {
                            "已开启开机自启（启动后自动最小化到托盘）".to_string()
                        } else {
                            "已关闭开机自启".to_string()
                        });
                    }
                }
                Err(e) => log_msg = Some(format!("Autostart error: {e}")),
            }
        }
        UiCommand::ToggleMinimizeToTray => {
            if let Ok(mut st) = shared.lock() {
                st.config.minimize_to_tray = !st.config.minimize_to_tray;
                set_minimize_to_tray_flag(st.config.minimize_to_tray);
                let _ = st.config.save(config_path);
            }
        }
        UiCommand::SetVideoFps(fps) => {
            let clamped = fps.clamp(5, 30);
            engine.set_video_fps(clamped);
            if let Ok(mut st) = shared.lock() {
                st.config.video_fps = clamped;
                let _ = st.config.save(config_path);
                st.push_log(format!("已设置视频帧率: {clamped} FPS"));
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

fn scan_saved_themes(dir: &std::path::Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("json")) {
            let label = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "theme".to_string());
            out.push((label, p));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn media_crop_from_bg(bg: &BackgroundSpec) -> CropSetting {
    match bg {
        BackgroundSpec::Image { crop, .. }
        | BackgroundSpec::Gif { crop, .. }
        | BackgroundSpec::Video { crop, .. } => crop.clone(),
        _ => CropSetting::default(),
    }
}

fn media_label_from_bg(bg: &BackgroundSpec) -> Option<String> {
    match bg {
        BackgroundSpec::Image { path, .. } => {
            let name = std::path::Path::new(path).file_name()?.to_string_lossy();
            Some(format!("静态图片：{name}"))
        }
        BackgroundSpec::Gif { path, .. } => {
            let name = std::path::Path::new(path).file_name()?.to_string_lossy();
            Some(format!("GIF 循环：{name}"))
        }
        BackgroundSpec::Video { path, .. } => {
            let name = std::path::Path::new(path).file_name()?.to_string_lossy();
            Some(format!("视频自动循环：{name}"))
        }
        BackgroundSpec::ScreenCapture { .. } => Some("桌面区域实时捕捉".to_string()),
        BackgroundSpec::Solid { .. } | BackgroundSpec::Gradient { .. } => None,
    }
}

fn is_window_visible_now() -> bool {
    #[cfg(windows)]
    {
        crate::win_platform::is_main_window_visible()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

fn current_sec() -> u8 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.as_secs() % 60) as u8)
        .unwrap_or(0)
}

#[cfg(windows)]
struct HighResTimer {
    begin_fn: Option<unsafe extern "system" fn(u32) -> u32>,
    end_fn: Option<unsafe extern "system" fn(u32) -> u32>,
    active: bool,
}

#[cfg(windows)]
impl HighResTimer {
    fn new() -> Self {
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        let wide: Vec<u16> = "winmm.dll".encode_utf16().chain(Some(0)).collect();
        unsafe {
            let h = LoadLibraryW(wide.as_ptr());
            if h.is_null() {
                return Self {
                    begin_fn: None,
                    end_fn: None,
                    active: false,
                };
            }
            let begin_fn = GetProcAddress(h, c"timeBeginPeriod".as_ptr() as *const u8)
                .map(|p| std::mem::transmute_copy::<_, unsafe extern "system" fn(u32) -> u32>(&p));
            let end_fn = GetProcAddress(h, c"timeEndPeriod".as_ptr() as *const u8)
                .map(|p| std::mem::transmute_copy::<_, unsafe extern "system" fn(u32) -> u32>(&p));
            Self {
                begin_fn,
                end_fn,
                active: false,
            }
        }
    }

    fn set_active(&mut self, want: bool) {
        if want == self.active {
            return;
        }
        if want {
            if let Some(f) = self.begin_fn {
                unsafe {
                    let _ = f(1);
                }
            }
        } else if let Some(f) = self.end_fn {
            unsafe {
                let _ = f(1);
            }
        }
        self.active = want;
    }
}

#[cfg(windows)]
impl Drop for HighResTimer {
    fn drop(&mut self) {
        self.set_active(false);
    }
}

#[cfg(not(windows))]
struct HighResTimer;

#[cfg(not(windows))]
impl HighResTimer {
    fn new() -> Self {
        Self
    }
    fn set_active(&mut self, _want: bool) {}
}
