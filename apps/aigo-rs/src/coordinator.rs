//! 4-thread application coordinator decoupling UI, Telemetry, Render+mirvm, and HID I/O.

mod catalog;
mod media;
mod pacing;
mod persistence;
mod schedule;
use pacing::HighResTimer;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aigo_media::{detect_ffmpeg, CropSetting, MediaKind, MediaLibrary};
use aigo_proto::{ControlRequest, AIGO_VID};
use aigo_render::pipeline::SceneBackup;
use aigo_render::{
    find_preset, preset_cyber_telemetry, BackgroundSpec, RenderEngine, ThemeManifest,
};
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

struct Services {
    visible: fn() -> bool,
    snapshot: fn(&TelemetryWorker) -> Arc<TelemetrySnapshot>,
    minute: fn() -> u16,
    foreground: fn() -> Option<String>,
    epoch: fn() -> Option<usize>,
    launch_updates: fn(Arc<Mutex<UiSharedState>>, Arc<AtomicBool>, PathBuf),
    ffmpeg_available: bool,
}

fn local_minute() -> u16 {
    let (_, clock, _, _) = aigo_telemetry::win_sysinfo::read_local_clock();
    clock
        .split_once(':')
        .and_then(|(h, m)| Some(h.parse::<u16>().ok()? * 60 + m.parse::<u16>().ok()?))
        .unwrap_or_default()
}

impl Coordinator {
    pub fn start(config: AppConfig, config_path: PathBuf) -> Self {
        let telemetry = TelemetryWorker::spawn_configured(
            config.sample_rate,
            config.gpu_id.as_deref(),
            config.network_adapter.clone(),
            config.sensor_sources.clone(),
        );
        let services = Services {
            visible: is_window_visible_now,
            snapshot: TelemetryWorker::latest_shared,
            minute: local_minute,
            foreground: crate::win_platform::foreground_name,
            epoch: crate::win_platform::interactive_epoch,
            launch_updates: crate::update::spawn,
            ffmpeg_available: detect_ffmpeg().is_some(),
        };
        Self::start_with(
            config,
            config_path,
            telemetry,
            aigo_transport::WinHidBackend,
            services,
        )
    }

    fn start_with(
        config: AppConfig,
        config_path: PathBuf,
        telemetry: TelemetryWorker,
        backend: impl aigo_transport::DeviceBackend,
        services: Services,
    ) -> Self {
        let spec = telemetry.spec().clone();

        let shared = Arc::new(Mutex::new(UiSharedState::new(config.clone(), spec)));
        if let Ok(mut st) = shared.lock() {
            st.adapters = telemetry.adapters.clone();
            st.ffmpeg_available = services.ffmpeg_available;
            let cpu_msg = format!("Telemetry started: {}", st.spec.cpu_brand);
            st.push_log(cpu_msg);
        }

        let dev_cfg = ClientConfig {
            vid: AIGO_VID,
            pid: config.target_pid,
            initial_display_in_sleep: Some(config.display_in_sleep),
            initial_timeout_secs: Some(config.timeout_secs),
            initial_brightness: Some(config.brightness),
            initial_rotation: Some(config.rotation),
            ..ClientConfig::default()
        };
        let device = if aigo_proto::find_device(AIGO_VID, config.target_pid)
            .and_then(|d| d.verified_display())
            .is_none()
        {
            shared
                .lock()
                .unwrap()
                .push_log("未验证型号，仅启用离线预览");
            None
        } else {
            match DeviceClient::spawn_with_backend(backend, dev_cfg) {
                Ok(c) => Some(c),
                Err(err) => {
                    if let Ok(mut st) = shared.lock() {
                        st.push_log(format!("Device client error: {err}"));
                    }
                    None
                }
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
                .and_then(|t| {
                    if matches!(t.background, BackgroundSpec::ScreenCapture { .. }) {
                        Err("capture requires confirmation".into())
                    } else {
                        Ok(t)
                    }
                })
                .unwrap_or_else(|_| {
                    shared
                        .lock()
                        .unwrap()
                        .push_log("上次主题无法安全恢复，已切换至内置主题");
                    find_preset(&config.active_theme_id).unwrap_or_else(preset_cyber_telemetry)
                })
        } else {
            find_preset(&config.active_theme_id).unwrap_or_else(preset_cyber_telemetry)
        };
        if let Ok(mut st) = shared.lock() {
            st.media_crop = media_crop_from_bg(&initial_theme.background);
            st.editor.set_theme(initial_theme.clone());
            st.editor.mark_saved();
            st.active_media_label = media_label_from_bg(&initial_theme.background);
        }
        let search_dirs = vec![config.theme_dir.clone(), PathBuf::from("themes/mirx")];
        // Hardware rotates streamed frames. The offline preview uses software rotation.
        let initial_rot = Some(0);

        let t_shared = Arc::clone(&shared);
        let t_shutdown = Arc::clone(&shutdown);

        let device_arc = device.map(Arc::new);
        let telemetry_arc = Arc::new(telemetry);

        let r_dev = device_arc.clone();
        let r_tel = Arc::clone(&telemetry_arc);
        (services.launch_updates)(
            shared.clone(),
            shutdown.clone(),
            config_path.with_file_name("update_state.json"),
        );
        let persistence::Writers {
            configs: save_tx,
            themes: theme_tx,
            config_worker: writer,
            theme_worker: theme_writer,
        } = persistence::start(&shared, config_path, active_theme_path);
        let r_cmd_tx = cmd_tx.clone();

        let render_handle = thread::Builder::new()
            .name("aigo-render".to_string())
            .spawn(move || {
                let (files, catalog_worker) =
                    catalog::start(search_dirs.clone(), t_shared.clone(), r_cmd_tx.clone());
                let mut engine = RenderEngine::try_new(initial_theme, search_dirs.clone())
                    .unwrap_or_else(|_| {
                        let preset = preset_cyber_telemetry();
                        if let Ok(mut st) = t_shared.lock() {
                            st.editor.set_theme(preset.clone());
                            st.editor.mark_saved();
                            st.media_crop = Default::default();
                            st.active_media_label = None;
                            st.push_log("背景不可用，已回退至内置主题");
                        }
                        RenderEngine::new(preset, search_dirs)
                    });
                engine.set_rotation_override(initial_rot);
                engine.set_video_fps(config.video_fps);
                if let Some(path) = config.active_mirx_path.clone() {
                    if let Err(e) = engine.load_mirx_theme(path) {
                        if let Ok(mut st) = t_shared.lock() {
                            st.mirx_error = Some(e);
                            st.push_log(".mirx 不兼容或丢失，已恢复 JSON 主题");
                        }
                    }
                }
                let (loader, decoder) = media::MediaLoader::start(r_cmd_tx.clone());
                let (library, indexer) = media::start(config.media_dir.clone(), t_shared.clone());
                let mut last_mirx_scan = Instant::now();
                let mut last_tel_ts = 0u64;
                let mut last_dev_frames = 0u64;
                let mut last_dev_state = aigo_transport::ConnectionState::Disconnected;
                let mut hi_timer = HighResTimer::new();
                let mut next_tick = Instant::now();
                let mut alert = aigo_render::TemperatureAlert::default();
                let mut cached = None;
                let mut keepalive = Vec::new();
                let mut rgb_buffer = Vec::new();
                let mut jpeg_buffer = Vec::new();
                let mut last_target_fps = 0u8;
                let mut fps_frames = 0u32;
                let mut sent_base = 0u64;
                let mut sent_fps = 0.0;
                let mut fps_win_start = Instant::now();
                let mut measured_fps = 0.0f32;
                let mut pending_cmd: Option<UiCommand> = None;
                let mut last_visible = true;
                let mut last_theme_mask = TelemetryMask::ALL;
                let mut cached_hist: Arc<[TelemetrySnapshot]> = Arc::default();
                let empty_snap = TelemetrySnapshot::default();

                let scenes = std::cell::RefCell::new(crate::scenes::Scenes::default());
                let mut last_scene = None::<Instant>;
                let scene_original = std::cell::RefCell::new(media::OriginalView::default());
                let ctx = Commands {
                    epoch: services.epoch,
                    files: &files,
                    loader: &loader,
                    scenes: &scenes,
                    original: &scene_original,
                    shared: &t_shared,
                    device: &r_dev,
                    telemetry: &r_tel,
                    saves: &save_tx,
                    themes: &theme_tx,
                    cmd_tx: &r_cmd_tx,
                };
                loop {
                    if t_shutdown.load(Ordering::Acquire) {
                        while let Some(cmd) = pending_cmd.take().or_else(|| cmd_rx.try_recv().ok())
                        {
                            if matches!(
                                cmd,
                                UiCommand::SetAutoCheckUpdates(_)
                                    | UiCommand::SaveConfig
                                    | UiCommand::SaveThemeJson(_)
                                    | UiCommand::SaveConfirmed(_, _)
                                    | UiCommand::SaveThemeAsNew
                                    | UiCommand::SetLanguage(_)
                                    | UiCommand::ToggleTemperatureAlert
                                    | UiCommand::AdjustTemperatureAlert(_)
                                    | UiCommand::SetTempUnit(_)
                                    | UiCommand::SetSampleRate(_)
                                    | UiCommand::SetSensorSource(_, _)
                            ) {
                                handle_command(cmd, &mut engine, &library, &ctx);
                            }
                        }
                        break;
                    }
                    let mut deferred = pending_cmd.take();
                    for cmd in cmd_rx.try_iter().take(128) {
                        if let Some(old) = deferred.replace(cmd) {
                            if !coalesces(&old, deferred.as_ref().unwrap()) {
                                handle_command(old, &mut engine, &library, &ctx);
                            }
                        }
                    }
                    if let Some(cmd) = deferred {
                        cached = None;
                        handle_command(cmd, &mut engine, &library, &ctx);
                    }
                    if t_shutdown.load(Ordering::Acquire) {
                        break;
                    }
                    if !config.scenes.is_empty()
                        && last_scene.is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
                        && scenes.borrow().automatic()
                    {
                        last_scene = Some(Instant::now());
                        let enabled = {
                            let s = t_shared.lock().unwrap();
                            s.config.scenes_enabled && s.user_power_on
                        };
                        if let Some(epoch) = (services.epoch)().filter(|_| {
                            enabled
                                && engine.mirx_manager().active().is_none()
                                && !engine.is_capturing()
                        }) {
                            let minute = (services.minute)();
                            let app = if config.scenes.iter().any(|r| r.app.is_some()) {
                                (services.foreground)()
                            } else {
                                None
                            };
                            if (services.epoch)() != Some(epoch) {
                                continue;
                            }
                            let actions = scenes.borrow_mut().evaluate(
                                &t_shared.lock().unwrap().config,
                                minute,
                                app.as_deref(),
                                Instant::now(),
                                epoch,
                            );
                            for action in actions {
                                cached = None;
                                let revision = if matches!(
                                    action,
                                    UiCommand::ApplyPreset(_) | UiCommand::ApplyMediaItem(_)
                                ) {
                                    loader.cancel();
                                    let mut st = t_shared.lock().unwrap();
                                    st.load_revision = st.load_revision.wrapping_add(1);
                                    st.load_revision
                                } else {
                                    0
                                };
                                let result = match action {
                                    UiCommand::SetBrightness(val) => {
                                        if let Some(dev) = &r_dev {
                                            let _ = dev.request_setting(
                                                ControlRequest::brightness(0, 0, val),
                                            );
                                        }
                                        continue;
                                    }
                                    UiCommand::ApplyPreset(id) => {
                                        if !scenes.borrow().has_visual() {
                                            scene_original
                                                .borrow_mut()
                                                .restore(&t_shared, &mut engine);
                                            continue;
                                        } else {
                                            find_preset(&id)
                                                .ok_or_else(|| "invalid preset".to_owned())
                                                .and_then(|preset| {
                                                    scene_original.borrow_mut().backup.apply(
                                                        &mut engine,
                                                        preset,
                                                        None,
                                                    )
                                                })
                                        }
                                    }
                                    UiCommand::ApplyMediaItem(path) => {
                                        let theme = engine.active_theme();
                                        loader.request_scene(
                                            revision,
                                            epoch,
                                            path,
                                            (theme.width, theme.height),
                                        );
                                        continue;
                                    }
                                    _ => continue,
                                };
                                scene_original
                                    .borrow_mut()
                                    .scene_result(&t_shared, &engine, result);
                            }
                        }
                    }
                    // Periodically refresh .mirx theme discovery list.
                    if last_mirx_scan.elapsed() >= Duration::from_secs(3) {
                        last_mirx_scan = Instant::now();
                        if engine.is_capturing() {
                            let (index, r) = {
                                let s = t_shared.lock().unwrap();
                                (s.monitor_index, s.capture_region)
                            };
                            if index.is_some()
                                && !aigo_media::enumerate_monitors().iter().any(|m| {
                                    (m.x, m.y, m.width, m.height)
                                        == (r.x, r.y, r.width as i32, r.height as i32)
                                })
                            {
                                engine.stop_screen_capture();
                                let mut s = t_shared.lock().unwrap();
                                s.monitor_index = None;
                                s.capture_region = Default::default();
                                s.active_media_label = None;
                                s.push_log("显示器已断开，停止抓屏");
                            }
                        }
                        if (services.visible)()
                            && t_shared
                                .lock()
                                .is_ok_and(|st| st.route == aigo_ui::AppRoute::ThemeEditor)
                        {
                            let _ = files.try_send(catalog::Job::Scan);
                        }
                    }

                    let visible = (services.visible)();
                    let mut theme_mask = engine.required_telemetry_mask();
                    let (unit, limit, displayed_alert) = {
                        let st = t_shared.lock().unwrap();
                        (
                            st.config.temp_unit,
                            st.config.temperature_alert_c,
                            st.temperature_hot,
                        )
                    };
                    if limit.is_some() {
                        theme_mask |= TelemetryMask::EXT_SENSORS | TelemetryMask::GPU_NVML;
                    }
                    let asleep = crate::win_platform::system_suspended()
                        || crate::win_platform::session_locked() && engine.is_capturing();
                    let inactive = !visible
                        && (r_dev.as_ref().is_none_or(|d| {
                            !matches!(
                                d.status().state,
                                aigo_transport::ConnectionState::Ready
                                    | aigo_transport::ConnectionState::Streaming
                            )
                        }) || !t_shared
                            .lock()
                            .is_ok_and(|s| display_allowed(s.user_power_on)));
                    let collecting = visible && !asleep;
                    if asleep || inactive {
                        theme_mask = TelemetryMask::NONE;
                    }
                    r_tel.set_window_visible(collecting);
                    if visible != last_visible {
                        cached = None;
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

                    if asleep || inactive {
                        cached = None;
                        if alert.state().is_some() {
                            alert.suspend((services.snapshot)(&r_tel).timestamp_ms);
                            let mut st = t_shared.lock().unwrap();
                            st.temperature_hot = None;
                            st.bump();
                        }
                        hi_timer.set_active(false);
                        pending_cmd = cmd_rx.recv_timeout(Duration::from_millis(100)).ok();
                        next_tick = Instant::now();
                        fps_win_start = next_tick;
                        fps_frames = 0;
                        continue;
                    }
                    let need_tel = visible || !theme_mask.is_empty();
                    let need_hist = visible || theme_mask.contains(TelemetryMask::HISTORY);
                    let fetched_snap = if need_tel {
                        Some((services.snapshot)(&r_tel))
                    } else {
                        None
                    };
                    let snap_ref: &TelemetrySnapshot =
                        fetched_snap.as_deref().unwrap_or(&empty_snap);
                    let tel_changed = need_tel && snap_ref.timestamp_ms != last_tel_ts;
                    if need_hist && (tel_changed || cached_hist.is_empty()) {
                        cached_hist = r_tel.history().into();
                    }
                    if !visible && tel_changed {
                        last_tel_ts = snap_ref.timestamp_ms;
                    }
                    let hot = alert.sample(snap_ref, limit);

                    engine.set_temperature_warning(hot);
                    let next = schedule::stamp(&engine, snap_ref).map(|key| (key, hot));
                    let fps_elapsed = fps_win_start.elapsed();
                    if fps_elapsed >= Duration::from_millis(500) {
                        measured_fps = fps_frames as f32 / fps_elapsed.as_secs_f32();
                        let sent = r_dev.as_ref().map_or(0, |d| d.status().frames_sent);
                        sent_fps =
                            sent.saturating_sub(sent_base) as f32 / fps_elapsed.as_secs_f32();
                        sent_base = sent;
                        fps_frames = 0;
                        fps_win_start = Instant::now();
                    }
                    if next.is_some() && cached == next {
                        if let Some(dev) = &r_dev {
                            if !keepalive.is_empty()
                                && t_shared.lock().is_ok_and(|s| !s.pause_stream)
                            {
                                jpeg_buffer.clear();
                                jpeg_buffer.extend_from_slice(&keepalive);
                                jpeg_buffer = dev.push_jpeg_recycling(jpeg_buffer, current_sec());
                            }
                        }
                        if visible && (tel_changed || displayed_alert != alert.state()) {
                            let mut st = t_shared.lock().unwrap();
                            st.temperature_hot = alert.state();
                            last_tel_ts = snap_ref.timestamp_ms;
                            st.live_fps = measured_fps;
                            st.sent_fps = sent_fps;
                            st.telemetry = snap_ref.clone();
                            st.history = cached_hist.clone();
                            if let Some(dev) = &r_dev {
                                st.device_status = dev.status();
                            }
                            st.bump();
                        }
                    } else {
                        match engine.render_reusing(
                            snap_ref,
                            &cached_hist,
                            unit,
                            std::mem::take(&mut rgb_buffer),
                            std::mem::take(&mut jpeg_buffer),
                        ) {
                            Ok(frame) => {
                                cached = next;
                                keepalive.clear();
                                if cached.is_some()
                                    && r_dev.is_some()
                                    && (frame.width, frame.height)
                                        == (aigo_proto::R360_WIDTH, aigo_proto::R360_HEIGHT)
                                {
                                    keepalive.extend_from_slice(&frame.jpeg);
                                }
                                let jpeg_len = frame.jpeg.len();
                                jpeg_buffer = frame.jpeg;
                                rgb_buffer = frame.rgb;
                                if let Some(ref dev) = r_dev {
                                    if (frame.width, frame.height)
                                        == (aigo_proto::R360_WIDTH, aigo_proto::R360_HEIGHT)
                                        && t_shared.lock().is_ok_and(|s| !s.pause_stream)
                                    {
                                        jpeg_buffer =
                                            dev.push_jpeg_recycling(jpeg_buffer, current_sec());
                                    }
                                }
                                fps_frames += 1;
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
                                                st.telemetry = s.as_ref().clone();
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
                                        if let Some(prev) = Arc::get_mut(&mut st.preview_rgb) {
                                            std::mem::swap(prev, &mut rgb_buffer);
                                        } else {
                                            // The painter still owns the prior frame.
                                            st.preview_rgb =
                                                Arc::new(std::mem::take(&mut rgb_buffer));
                                        }
                                        st.preview_w = frame.width;
                                        st.preview_h = frame.height;
                                        st.render_ms = frame.render_ms;
                                        st.frame_stages_ms =
                                            [frame.decode_ms, frame.compose_ms, frame.encode_ms];
                                        st.jpeg_bytes = jpeg_len;
                                        st.live_fps = measured_fps;
                                        st.sent_fps = sent_fps;
                                        st.is_capturing = engine.is_capturing();
                                        if let Some(notice) = frame.mirx_fallback_notice {
                                            if st.logs.back() != Some(&notice) {
                                                st.push_log(notice);
                                            }
                                        }
                                        let diagnostics_changed =
                                            sync_vm_view(&mut st, engine.mirx_manager());
                                        st.temperature_hot = alert.state();
                                        if tel_changed
                                            || diagnostics_changed
                                            || dev_changed
                                            || displayed_alert != alert.state()
                                        {
                                            st.bump();
                                        } else {
                                            st.bump_preview();
                                        }
                                    }
                                } else if let Some(notice) = frame.mirx_fallback_notice {
                                    if let Ok(mut st) = t_shared.lock() {
                                        if st.logs.back() != Some(&notice) {
                                            st.push_log(notice);
                                        }
                                    }
                                }
                            }
                            Err(err) => {
                                if let Ok(mut st) = t_shared.lock() {
                                    st.push_log(format!("Render error: {err}"));
                                }
                            }
                        }
                    }
                    let target_fps = engine.target_fps().max(1);
                    hi_timer.set_active(cached.is_none() && target_fps >= 8);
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
                        // The absolute deadline absorbs timer jitter. Commands wake the
                        // render thread directly, including during the last milliseconds.
                        match pacing::wait(&cmd_rx, rem) {
                            Ok(cmd) => {
                                pending_cmd = Some(cmd);
                                next_tick = Instant::now();
                                break;
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                if !last_visible && (services.visible)() {
                                    cached = None;
                                    last_visible = true;
                                    next_tick = Instant::now();
                                    break;
                                }
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                }
                drop(loader);
                let _ = decoder.join();
                drop(files);
                let _ = catalog_worker.join();
                drop(library);
                let _ = indexer.join();
                drop(theme_tx);
                let _ = theme_writer.join();
                drop(save_tx);
                let _ = writer.join();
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

        if let Some(ref d) = self.device {
            let keep_on = self
                .shared
                .lock()
                .map(|s| s.config.display_in_sleep && display_allowed(s.user_power_on))
                .unwrap_or(false);
            d.suspend_for_shutdown(keep_on);
        }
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

fn display_allowed(user_on: bool) -> bool {
    user_on && !crate::win_platform::locked_for_sleep()
}

struct Commands<'a> {
    epoch: fn() -> Option<usize>,
    files: &'a mpsc::SyncSender<catalog::Job>,
    loader: &'a media::MediaLoader,
    original: &'a std::cell::RefCell<media::OriginalView>,
    scenes: &'a std::cell::RefCell<crate::scenes::Scenes>,
    shared: &'a Arc<Mutex<UiSharedState>>,
    device: &'a Option<Arc<DeviceClient>>,
    telemetry: &'a Arc<TelemetryWorker>,
    saves: &'a persistence::Latest<AppConfig>,
    themes: &'a persistence::Latest<ThemeManifest>,
    cmd_tx: &'a mpsc::Sender<UiCommand>,
}
mod commands;
use commands::handle_command;
/// Publish only changed VM diagnostics along with the associated preview.
/// The periodic catalogue scan is independent of module execution.
fn sync_vm_view(st: &mut UiSharedState, vm: &aigo_render::MirxThemeManager) -> bool {
    let stats = (vm.reload_count(), vm.text_count(), vm.node_count());
    if st.vm_stats == stats
        && st.vm_paused == vm.paused()
        && st.mirx_error.as_deref() == vm.last_error()
        && st.mirx_active_name.is_some() == vm.active().is_some()
    {
        return false;
    }
    st.vm_stats = stats;
    st.vm_paused = vm.paused();
    st.mirx_error = vm.last_error().map(str::to_owned);
    st.mirx_active_name = vm.active().map(|m| crate::package::display_name(&m.path));
    true
}

fn scan_saved_themes(dir: &std::path::Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().is_some_and(|e| e == "aigo") && p.join("layout.json").is_file() {
            if let Some(name) = p.file_stem().and_then(|s| s.to_str()) {
                out.push((name.into(), p.join("layout.json")));
            }
            continue;
        }
        if p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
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

fn coalesces(a: &UiCommand, b: &UiCommand) -> bool {
    use UiCommand::*;
    matches!(
        (a, b),
        (SetBrightness(_), SetBrightness(_))
            | (UpdateMediaCrop(_), UpdateMediaCrop(_))
            | (ApplyTheme(_), ApplyTheme(_))
    )
}

#[test]
fn preserve_command_barriers() {
    use UiCommand::*;
    assert!(coalesces(&SetBrightness(1), &SetBrightness(2)));
    for cmd in [SetPower(false), SaveConfig, CheckUpdatesNow] {
        assert!(!coalesces(&SetBrightness(1), &cmd));
    }
}

#[test]
fn isolated_coordinator_scene_shortcuts_shutdown_and_restart() {
    use aigo_transport::MockBackend;
    let root = std::env::temp_dir().join(format!(
        "aigo-coordinator-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("config.json");
    let active = root.join("active_theme.json");
    let mut config: AppConfig = serde_json::from_str(
        r#"{"auto_check_updates":false,"brightness":75,
        "scenes_enabled":true,"scenes":[{"start":1320,"end":360,"preset":"minimal"},
        {"app":"sample.exe","preset":"clock","brightness":32}]}"#,
    )
    .unwrap();
    config.media_dir = root.join("media");
    config.theme_dir = root.join("themes");
    static INDEX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    const TEMP: &[u8] = &[
        0, 84, 85, 85, 85, 83, 83, 83, 82, 82, 82, 85, 85, 85, 0, 85, 85, 85,
    ];
    let start = |cfg: AppConfig, backend: MockBackend| {
        let snapshot = TelemetrySnapshot {
            timestamp_ms: 777,
            cpu_usage_pct: 32.0,
            ..Default::default()
        };
        let telemetry =
            TelemetryWorker::from_snapshot(Default::default(), snapshot, cfg.sample_rate);
        Coordinator::start_with(
            cfg,
            path.clone(),
            telemetry,
            backend,
            Services {
                visible: || true,
                snapshot: |worker| {
                    let i = INDEX.load(Ordering::Acquire);
                    let mut s = worker.latest();
                    s.timestamp_ms += i as u64;
                    s.gpu_temp_c = (TEMP[i] != 0).then_some(TEMP[i] as f32);
                    Arc::new(s)
                },
                minute: || 5,
                foreground: || Some("SAMPLE.EXE".into()),
                epoch: || Some(8),
                launch_updates: |_, _, _| {},
                ffmpeg_available: false,
            },
        )
    };
    let wait = |ok: &dyn Fn() -> bool| {
        let until = Instant::now() + Duration::from_secs(5);
        while !ok() {
            assert!(Instant::now() < until, "mock coordinator did not settle");
            thread::sleep(Duration::from_millis(10));
        }
    };
    let mock = MockBackend::new();
    let mut app = start(config, mock.clone());
    wait(&|| {
        let s = app.shared.lock().unwrap();
        s.editor.theme().id == "clean_clock"
            && s.telemetry.timestamp_ms == 777
            && s.preview_rgb.len() == 320 * 320 * 3
    });
    wait(&|| {
        let state = mock.state.lock().unwrap();
        state.brightness == 32 && !state.received_frames.is_empty()
    });
    assert!(!active.exists());
    assert!(!app.shared.lock().unwrap().editor.is_dirty());
    assert!(!app.shared.lock().unwrap().editor.can_undo());
    assert_eq!(app.shared.lock().unwrap().config.brightness, 75);
    let tx = app.cmd_tx.clone();
    // Keep the clock unchanged to exercise the cached-frame path too.
    tx.send(UiCommand::ToggleTemperatureAlert).unwrap();
    wait(&|| app.shared.lock().unwrap().config.temperature_alert_c == Some(85));
    for (i, temp) in TEMP.iter().enumerate().skip(1) {
        INDEX.store(i, Ordering::Release);
        wait(&|| app.shared.lock().unwrap().telemetry.timestamp_ms == 777 + i as u64);
        let st = app.shared.lock().unwrap();
        let expected = matches!(i, 4..=9 | 13 | 17);
        assert_eq!(st.temperature_hot, (*temp != 0).then_some(expected));
        assert_eq!(
            st.preview_rgb[..320 * 4 * 3]
                .as_chunks::<3>()
                .0
                .iter()
                .all(|p| *p == [255, 76, 44]),
            expected,
            "step {i}"
        );
        assert!(st
            .theme_telemetry_mask
            .contains(TelemetryMask::EXT_SENSORS | TelemetryMask::GPU_NVML));
    }
    tx.send(UiCommand::ToggleTemperatureAlert).unwrap();
    wait(&|| {
        let st = app.shared.lock().unwrap();
        st.config.temperature_alert_c.is_none()
            && st.temperature_hot.is_none()
            && st.preview_rgb[..3] != [255, 76, 44]
    });
    tx.send(UiCommand::ToggleTemperatureAlert).unwrap();
    tx.send(UiCommand::AdjustTemperatureAlert(1)).unwrap();
    tx.send(UiCommand::AdjustTemperatureAlert(1)).unwrap();
    wait(&|| AppConfig::load(&path).is_ok_and(|cfg| cfg.temperature_alert_c == Some(87)));
    tx.send(UiCommand::ToggleTemperatureAlert).unwrap();
    wait(&|| {
        AppConfig::load(&path).is_ok_and(|cfg| {
            cfg.temperature_alert_c.is_none() && cfg.last_temperature_alert_c == 87
        })
    });
    tx.send(UiCommand::ToggleTemperatureAlert).unwrap();
    tx.send(UiCommand::AdjustTemperatureAlert(-2)).unwrap();
    wait(&|| app.shared.lock().unwrap().config.temperature_alert_c == Some(85));
    tx.send(UiCommand::ApplyMediaItem(root.join("missing.gif")))
        .unwrap();
    wait(&|| app.shared.lock().unwrap().media_notice.is_some());
    assert_eq!(app.shared.lock().unwrap().editor.theme().id, "clean_clock");
    tx.send(UiCommand::SetScenes(false)).unwrap();
    wait(&|| app.shared.lock().unwrap().editor.theme().id == "cyber_telemetry");
    wait(&|| mock.state.lock().unwrap().brightness == 75);
    assert!(!app.shared.lock().unwrap().editor.is_dirty());
    tx.send(UiCommand::SessionShortcut {
        epoch: 7,
        menu_id: 1020,
    })
    .unwrap();
    tx.send(UiCommand::SessionShortcut {
        epoch: 8,
        menu_id: 1011,
    })
    .unwrap();
    wait(&|| app.shared.lock().unwrap().editor.theme().id == "minimal_ring");
    assert_eq!(app.shared.lock().unwrap().config.brightness, 75);
    tx.send(UiCommand::SessionShortcut {
        epoch: 8,
        menu_id: 1021,
    })
    .unwrap();
    wait(&|| mock.state.lock().unwrap().brightness == 50);
    tx.send(UiCommand::SaveConfig).unwrap();
    app.stop();
    assert!(tx.send(UiCommand::SaveConfig).is_err());
    let cfg = AppConfig::load(&path).unwrap();
    assert!(!cfg.scenes_enabled && !cfg.auto_check_updates);
    assert_eq!(cfg.brightness, 50);
    assert_eq!(cfg.temperature_alert_c, Some(85));
    assert_eq!(
        ThemeManifest::load_from_json_file(&active).unwrap().id,
        "minimal_ring"
    );
    assert!(!mock.state.lock().unwrap().realtime_enabled);
    assert!(!mock.state.lock().unwrap().powered_on);
    let second = MockBackend::new();
    let mut app = start(cfg, second.clone());
    wait(&|| !second.state.lock().unwrap().received_frames.is_empty());
    assert_eq!(second.state.lock().unwrap().brightness, 50);
    wait(&|| app.shared.lock().unwrap().temperature_hot == Some(false));
    assert_eq!(
        app.shared.lock().unwrap().config.temperature_alert_c,
        Some(85)
    );
    assert_eq!(app.shared.lock().unwrap().editor.theme().id, "minimal_ring");
    app.stop();
    assert!(!root.join("update_state.json").exists());
    std::fs::remove_dir_all(&root).unwrap();
}
