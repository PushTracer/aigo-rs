use super::*;
use aigo_ui::i18n::StudioNotice;
pub(super) fn handle_command(
    cmd: UiCommand,
    engine: &mut RenderEngine,
    library: &mpsc::SyncSender<media::Job>,
    ctx: &Commands,
) {
    let Commands {
        epoch: session_epoch,
        scenes,
        original,
        shared,
        device,
        telemetry,
        saves,
        themes,
        cmd_tx,
        files,
        loader,
    } = *ctx;
    let cmd = match cmd {
        UiCommand::SessionShortcut { epoch, menu_id } => {
            let Some(action) = crate::win_platform::menu_command(session_epoch(), epoch, menu_id)
            else {
                return;
            };
            action
        }
        other => other,
    };
    let mut log_msg: Option<String> = None;
    if let UiCommand::ConfirmedTheme(revision, _) = &cmd {
        if *revision != shared.lock().unwrap().load_revision {
            return;
        }
    }
    let before = shared.lock().unwrap().config.clone();
    let visual_edit = matches!(
        cmd,
        UiCommand::LoadSavedTheme(_)
            | UiCommand::ApplyPreset(_)
            | UiCommand::ApplyTheme(_)
            | UiCommand::ApplyMediaItem(_)
            | UiCommand::LoadMirx(_)
            | UiCommand::StartCapture(_)
            | UiCommand::ClearMediaBackground
            | UiCommand::UpdateMediaCrop(_)
            | UiCommand::ResetMediaCrop
            | UiCommand::StopCapture
            | UiCommand::ToggleOsdOverlay
    );
    let pause = matches!(cmd, UiCommand::SetPower(false));
    if pause {
        scenes.borrow_mut().pause();
    }
    let interrupt = pause || matches!(cmd, UiCommand::SetScenes(_) | UiCommand::SetBrightness(_));
    if visual_edit || interrupt && loader.is_scene(shared.lock().unwrap().load_revision) {
        loader.cancel();
        scenes.borrow_mut().invalidate_pending();
        let mut s = shared.lock().unwrap();
        s.load_revision = s.load_revision.wrapping_add(1);
    }
    if visual_edit
        || matches!(
            cmd,
            UiCommand::SetBrightness(_) | UiCommand::ConfirmedTheme(_, _)
        )
    {
        if !matches!(cmd, UiCommand::SetBrightness(_)) && scenes.borrow().active() {
            if let Some(dev) = device {
                let _ = dev.request_setting(ControlRequest::brightness(0, 0, before.brightness));
            }
            scenes.borrow_mut().reset();
        }
        scenes.borrow_mut().manual_override();
    }
    // A rejected manual candidate must leave the pre-scene view recoverable.
    let commit_manual = || {
        *original.borrow_mut() = media::OriginalView::default();
    };
    let slider = matches!(cmd, UiCommand::SetBrightness(_));
    let immediate = matches!(
        cmd,
        UiCommand::SaveConfig
            | UiCommand::SetAutoCheckUpdates(_)
            | UiCommand::ToggleTemperatureAlert
            | UiCommand::AdjustTemperatureAlert(_)
    );
    match cmd {
        UiCommand::SetBrightness(val) => {
            if let Ok(mut st) = shared.lock() {
                st.config.brightness = val.min(100);
            }
            if let Some(dev) = device {
                if let Err(e) = dev.request_setting(ControlRequest::brightness(0, 0, val)) {
                    log_msg = Some(e.to_string());
                }
            }
        }
        UiCommand::SetRotate(deg) => {
            if !matches!(deg, 0 | 90 | 180 | 270) {
                return;
            }
            if let Ok(mut st) = shared.lock() {
                st.config.rotation = deg;
            }

            if let Some(dev) = device {
                if let Err(e) = dev
                    .request_setting(ControlRequest::rotate(0, 0, deg).expect("validated rotation"))
                {
                    log_msg = Some(e.to_string());
                }
            }
        }
        UiCommand::SetTimeout(sec) => {
            if let Ok(mut st) = shared.lock() {
                st.config.timeout_secs = sec;
            }
            if let Some(dev) = device {
                if let Err(e) = dev.request_setting(ControlRequest::timeout(0, 0, sec)) {
                    log_msg = Some(e.to_string());
                }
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
                    log_msg = Some(format!(
                        "power={resume}: {:?}",
                        dev.set_power(resume).map(|r| r.status_code)
                    ));
                }
            }
        }
        UiCommand::SetDisplayInSleep(en) => {
            if let Ok(mut st) = shared.lock() {
                st.config.display_in_sleep = en;
            }
            if let Some(dev) = device {
                log_msg = Some(format!(
                    "displayInSleep={en}: {:?}",
                    dev.set_display_in_sleep(en).map(|r| r.status_code)
                ));
            }
        }
        UiCommand::SetMode(m) => {
            if let Ok(mut st) = shared.lock() {
                st.config.mode = m;
            }
            if let Some(dev) = device {
                log_msg = Some(format!(
                    "mode={m}: {:?}",
                    dev.set_mode(m).map(|r| r.status_code)
                ));
            }
        }
        UiCommand::SetRealtime(en) => {
            if let Some(dev) = device {
                log_msg = Some(format!(
                    "realtime={en}: {:?}",
                    dev.set_realtime_display(en).map(|r| r.status_code)
                ));
            }
        }
        UiCommand::ProbeDevice => {
            if let Some(dev) = device {
                match dev.probe_conn() {
                    Ok(info) => {
                        log_msg = Some(format!(
                            "PROBE OK: br={:?} deg={:?}",
                            info.brightness, info.degree
                        ))
                    }
                    Err(e) => log_msg = Some(format!("PROBE ERR: {e}")),
                }
            }
        }
        UiCommand::ApplyPreset(id) => {
            if let Some(preset) = find_preset(&id) {
                if engine.apply_theme(preset.clone()).is_err() {
                    let mut st = shared.lock().unwrap();
                    st.last_save_notice = Some(StudioNotice::ApplyError);
                    st.bump();
                    return;
                }
                commit_manual();
                let _ = themes.send((preset.clone(), false));
                if let Ok(mut st) = shared.lock() {
                    st.config.active_theme_id = preset.id.clone();
                    st.editor.set_theme(preset);
                    st.editor.mark_saved();
                    st.active_media_label = None;
                    st.push_log(format!("Applied preset: {id}"));
                }
            }
        }
        UiCommand::ApplyTheme(theme) => {
            if let Err(e) = engine.apply_theme(theme.clone()) {
                let mut st = shared.lock().unwrap();
                st.editor.set_theme(engine.active_theme().clone());
                st.last_save_notice = Some(StudioNotice::ApplyError);
                log_msg = Some(format!("ApplyTheme error: {e}"));
            } else {
                commit_manual();
                let _ = themes.send((theme.clone(), false));
                if let Ok(mut st) = shared.lock() {
                    st.active_media_label = media_label_from_bg(&theme.background);
                }
            }
        }
        UiCommand::SaveThemeJson(path) => {
            catalog::submit(
                files,
                catalog::Job::Save(path, engine.active_theme().clone(), false),
                shared,
            );
        }
        UiCommand::SaveConfirmed(path, theme) => {
            catalog::submit(files, catalog::Job::Save(path, theme, true), shared);
        }
        UiCommand::SaveThemeAsNew => {
            catalog::submit(
                files,
                catalog::Job::New(engine.active_theme().clone()),
                shared,
            );
        }
        UiCommand::SavedAs(original, saved) => {
            if engine.active_theme() == original.as_ref()
                && engine.mirx_manager().active().is_none()
                && shared.lock().unwrap().editor.theme() == original.as_ref()
                && engine.apply_theme(saved.clone()).is_ok()
            {
                let _ = themes.send((saved.clone(), true));
                let mut s = shared.lock().unwrap();
                s.config.active_theme_id = saved.id.clone();
                s.editor.set_theme(saved);
                s.editor.mark_saved();
                s.bump();
            }
        }
        UiCommand::ExportThemeDialog => {
            let theme = engine.active_theme().clone();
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
                        let _ = tx.send(UiCommand::SaveConfirmed(path, theme));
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
        UiCommand::LoadSavedTheme(path) => {
            let tx = cmd_tx.clone();
            let ui = shared.clone();
            let lang = before.language;
            let revision = shared.lock().unwrap().load_revision;
            thread::spawn(move || match ThemeManifest::load_from_json_file(&path) {
                Ok(theme) => {
                    if ui.lock().unwrap().load_revision != revision {
                        return;
                    }
                    if matches!(theme.background, BackgroundSpec::ScreenCapture { .. }) {
                        let prompt=match lang{aigo_ui::Language::EnUs=>"This theme shares a desktop region with the display. Allow capture?",aigo_ui::Language::ZhCn=>"此主题会把桌面区域投放到冷头屏，允许抓屏吗？",aigo_ui::Language::ZhTw=>"此主題會將桌面區域投放到冷頭螢幕，允許擷取嗎？"};
                        if !crate::win_platform::confirm(prompt) {
                            return;
                        }
                    }
                    let _ = tx.send(UiCommand::ConfirmedTheme(revision, theme));
                }
                Err(_) => {
                    let mut st = ui.lock().unwrap();
                    if st.load_revision != revision {
                        return;
                    }
                    st.last_save_notice = Some(StudioNotice::FileError);
                    st.bump();
                }
            });
        }
        UiCommand::ConfirmedTheme(revision, theme) => {
            if shared.lock().unwrap().load_revision != revision {
                return;
            }
            if matches!(theme.background, BackgroundSpec::ScreenCapture { .. })
                && crate::win_platform::session_locked()
            {
                return;
            }
            match engine.apply_theme(theme.clone()) {
                Ok(()) => {
                    commit_manual();
                    if !engine.is_capturing() {
                        let _ = themes.send((theme.clone(), true));
                    }
                    let mut st = shared.lock().unwrap();
                    st.media_crop = media_crop_from_bg(&theme.background);
                    st.active_media_label = media_label_from_bg(&theme.background);
                    st.config.active_theme_id = theme.id.clone();
                    st.last_save_notice = Some(StudioNotice::Loaded(theme.name.clone()));
                    st.editor.set_theme(theme);
                    st.editor.mark_saved();
                    st.bump();
                }
                Err(_) => {
                    let mut st = shared.lock().unwrap();
                    st.last_save_notice = Some(StudioNotice::ApplyError);
                    st.bump();
                }
            }
        }
        UiCommand::DeleteSavedTheme(path) => {
            let tx = cmd_tx.clone();
            let prompt = match before.language {
                aigo_ui::Language::EnUs => "Remove this saved theme?",
                aigo_ui::Language::ZhCn => "确认移除此主题？",
                aigo_ui::Language::ZhTw => "確認移除此主題？",
            };
            thread::spawn(move || {
                if crate::win_platform::confirm(prompt) {
                    let _ = tx.send(UiCommand::ConfirmedDelete(path));
                }
            });
        }
        UiCommand::ConfirmedDelete(path) => {
            catalog::submit(files, catalog::Job::Remove(path), shared);
        }
        UiCommand::OpenThemesFolder => {
            let dir = before.theme_dir.clone();
            thread::spawn(move || open_folder_in_explorer(&dir));
        }
        UiCommand::LoadMirx(path) => match engine.load_mirx_theme(path.clone()) {
            Ok(()) => {
                commit_manual();
                let fname = crate::package::display_name(&path);
                if let Ok(mut st) = shared.lock() {
                    st.config.active_mirx_path = Some(path.clone());
                    st.mirx_active_name = Some(fname.clone());
                    st.mirx_error = None;
                    st.push_log(format!("Loaded .mirx: {fname}"));
                    st.last_save_notice = Some(StudioNotice::Running(fname));
                }
            }
            Err(e) => {
                if let Ok(mut st) = shared.lock() {
                    st.mirx_error = Some(e.clone());
                    st.last_save_notice = Some(StudioNotice::ModuleError);
                    st.push_log(format!("MIRX rejected: {e}"));
                }
            }
        },
        UiCommand::ReloadMirx => {
            let _ = files.try_send(catalog::Job::Scan);
            let res = engine.mirx_manager_mut().retry_active();
            if let Ok(mut st) = shared.lock() {
                sync_vm_view(&mut st, engine.mirx_manager());
                match res {
                    Ok(true) => {
                        st.last_save_notice = Some(StudioNotice::Reloaded);
                        st.push_log("Hot-reloaded active .mirx theme");
                    }
                    Ok(false) => {
                        st.last_save_notice = Some(StudioNotice::Refreshed);
                        st.push_log("Refreshed .mirx list (no active change)");
                    }
                    Err(e) => {
                        st.last_save_notice = Some(StudioNotice::ReloadError);
                        st.push_log(format!("Hot-reload failed: {e}"));
                    }
                }
            }
        }
        UiCommand::UnloadMirx => {
            engine.unload_mirx();
            if let Ok(mut st) = shared.lock() {
                st.config.active_mirx_path = None;
                st.mirx_active_name = None;
                st.mirx_error = None;
                st.last_save_notice = Some(StudioNotice::Json);
                st.push_log("Unloaded .mirx theme (switched back to Track A JSON)");
            }
        }
        UiCommand::PickImageOrGif => {
            let tx = cmd_tx.clone();
            let _ = thread::Builder::new()
                .name("aigo-file-dialog".into())
                .spawn(move || {
                    if let Some(path) = pick_media_file(false) {
                        let _ = tx.send(UiCommand::ApplyMediaItem(path));
                    }
                });
        }
        UiCommand::PickVideo => {
            let tx = cmd_tx.clone();
            let _ = thread::Builder::new()
                .name("aigo-file-dialog".into())
                .spawn(move || {
                    if let Some(path) = pick_media_file(true) {
                        let _ = tx.send(UiCommand::ApplyMediaItem(path));
                    }
                });
        }
        UiCommand::ApplyMediaItem(path) => {
            let (revision, crop) = {
                let s = shared.lock().unwrap();
                (s.load_revision, s.media_crop.clone())
            };
            let theme = engine.active_theme();
            loader.request(revision, path, crop, (theme.width, theme.height));
        }
        UiCommand::MediaReady(revision) => {
            let Some((path, result, scene)) = loader.take(revision) else {
                return;
            };
            let enabled = {
                let st = shared.lock().unwrap();
                if revision != st.load_revision {
                    return;
                }
                st.user_power_on && st.config.scenes_enabled
            };
            if let Some(epoch) = scene {
                if !scenes
                    .borrow()
                    .accepts(&path, epoch, session_epoch(), enabled)
                {
                    scenes.borrow_mut().invalidate_pending();
                    return;
                }
                let theme = engine.active_theme().clone();
                let result = result.and_then(|image| {
                    original
                        .borrow_mut()
                        .backup
                        .apply(engine, theme, Some(image))
                });
                if result.is_err() {
                    scenes.borrow_mut().media_failed(path, Instant::now());
                }
                original.borrow_mut().scene_result(shared, engine, result);
                return;
            }
            let result = result.and_then(|image| engine.apply_prepared_media(image));
            if result.is_ok() {
                commit_manual();
            }
            media::finish(result, path, engine, library, ctx);
        }
        UiCommand::UpdateMediaCrop(crop) => {
            if let Err(e) = engine.update_media_crop(crop.clone()) {
                log_msg = Some(format!("裁剪更新失败: {e}"));
            } else {
                commit_manual();
                let saved = engine.active_theme().clone();
                let _ = themes.send((saved.clone(), false));
                if let Ok(mut st) = shared.lock() {
                    st.media_crop = crop;
                    st.editor.set_theme(saved);
                    st.bump_preview();
                }
            }
        }
        UiCommand::ResetMediaCrop => {
            let crop = CropSetting::default();
            if let Err(e) = engine.update_media_crop(crop.clone()) {
                shared
                    .lock()
                    .unwrap()
                    .push_log(format!("重置裁剪失败: {e}"));
                return;
            }
            commit_manual();
            let saved = engine.active_theme().clone();
            let _ = themes.send((saved.clone(), false));
            if let Ok(mut st) = shared.lock() {
                st.media_crop = crop;
                st.editor.set_theme(saved);
                st.push_log("已重置画面缩放与位置".to_string());
            }
        }
        UiCommand::ClearMediaBackground => {
            commit_manual();
            engine.clear_media_background();
            let saved = engine.active_theme().clone();
            let _ = themes.send((saved.clone(), false));
            if let Ok(mut st) = shared.lock() {
                st.editor.set_theme(saved);
                st.active_media_label = None;
                st.push_log("已恢复默认深色渐变背景".to_string());
            }
        }
        UiCommand::ToggleOsdOverlay => {
            let next = !engine.active_theme().osd_enabled;
            commit_manual();
            engine.set_osd_enabled(next);
            let saved = engine.active_theme().clone();
            let _ = themes.send((saved.clone(), false));
            if let Ok(mut st) = shared.lock() {
                st.editor.set_theme(saved);
                st.push_log(if next {
                    "已开启硬件数据叠加".to_string()
                } else {
                    "已关闭硬件数据叠加（纯净画面）".to_string()
                });
            }
        }
        UiCommand::MediaThumbnails(ids) => {
            let _ = library.try_send(media::Job::Thumbnails(ids));
        }
        UiCommand::FavoriteMedia(id) => {
            if library.try_send(media::Job::Favorite(id)).is_err() {
                log_msg = Some("素材库繁忙 / Media index busy".into());
            }
        }
        UiCommand::RenameMedia(id, name) => {
            if library.try_send(media::Job::Rename(id, name)).is_err() {
                log_msg = Some("素材库繁忙 / Media index busy".into());
            }
        }
        UiCommand::ConfirmedCopy(id) => {
            if library.try_send(media::Job::Copy(id)).is_err() {
                log_msg = Some("素材库繁忙 / Media index busy".into());
            }
        }
        UiCommand::ConfirmedRelink(id, path) => {
            if library.try_send(media::Job::Relink(id, path)).is_err() {
                log_msg = Some("素材库繁忙 / Media index busy".into());
            }
        }
        UiCommand::RelinkMedia(id, video) => {
            let tx = cmd_tx.clone();
            thread::spawn(move || {
                if let Some(path) = pick_media_file(video) {
                    let _ = tx.send(UiCommand::ConfirmedRelink(id, path));
                }
            });
        }
        UiCommand::CopyMedia(id) => {
            let tx = cmd_tx.clone();
            let prompt=match before.language{
                aigo_ui::Language::ZhCn=>"复制到素材库并将此条目指向副本？保留原件，移除条目不会删除副本。上限 1 GiB。",
                aigo_ui::Language::ZhTw=>"複製到素材庫並將此項目指向副本？保留原檔，移除項目不會刪除副本。上限 1 GiB。",
                aigo_ui::Language::EnUs=>"Point this entry to a library copy (up to 1 GiB)? Both files remain when you remove the entry.",
            };
            thread::spawn(move || {
                if crate::win_platform::confirm(prompt) {
                    let _ = tx.send(UiCommand::ConfirmedCopy(id));
                }
            });
        }
        UiCommand::DeleteMediaItem(id) => {
            let tx = cmd_tx.clone();
            let prompt = match before.language {
                aigo_ui::Language::ZhCn => "从素材库移除该条目？原文件会保留。",
                aigo_ui::Language::ZhTw => "從素材庫移除此項目？將保留原始檔案。",
                aigo_ui::Language::EnUs => {
                    "Remove this library entry? The original file will be kept."
                }
            };
            thread::spawn(move || {
                if crate::win_platform::confirm(prompt) {
                    let _ = tx.send(UiCommand::ConfirmedMediaRemoval(id));
                }
            });
        }
        UiCommand::ConfirmedMediaRemoval(id) => {
            if library.try_send(media::Job::Remove(id)).is_err() {
                log_msg = Some("素材库繁忙 / Media index busy".into());
            }
        }
        UiCommand::CycleMonitor => {
            let monitors = aigo_media::enumerate_monitors();
            let mut s = shared.lock().unwrap();
            s.monitor_index = match s.monitor_index {
                None if !monitors.is_empty() => Some(0),
                Some(n) if n + 1 < monitors.len() => Some(n + 1),
                _ => None,
            };
            s.capture_region = s
                .monitor_index
                .map(|index| {
                    let m = &monitors[index];
                    aigo_media::CaptureRegion {
                        x: m.x,
                        y: m.y,
                        width: m.width as u32,
                        height: m.height as u32,
                    }
                })
                .unwrap_or_default();
            s.bump();
        }
        UiCommand::StartCapture(region) => {
            if crate::win_platform::session_locked() {
                return;
            }
            log_msg = Some(match engine.start_screen_capture(region) {
                Ok(()) => {
                    commit_manual();
                    if let Ok(mut st) = shared.lock() {
                        st.active_media_label = Some("桌面区域实时捕捉".to_string());
                    }
                    "已开启桌面区域实时捕捉".to_string()
                }
                Err(e) => format!("Screen capture error: {e}"),
            });
        }
        UiCommand::StopCapture => {
            commit_manual();
            engine.stop_screen_capture();
            if let Ok(mut st) = shared.lock() {
                st.active_media_label = None;
            }
            log_msg = Some("已停止桌面区域捕捉".to_string());
        }
        UiCommand::ImportMedia(path) => {
            if library
                .try_send(media::Job::Index(path, Default::default()))
                .is_err()
            {
                log_msg = Some("素材库繁忙 / Media index busy".into());
            }
        }
        UiCommand::SetLanguage(lang) => {
            crate::win_platform::set_language(lang);
            crate::win_platform::set_title(aigo_ui::UiStrings::localized_title(lang));
            if let Ok(mut st) = shared.lock() {
                st.config.language = lang;
                st.push_log(format!("Language: {}", lang.label()));
            }
        }
        UiCommand::SetSensorSource(key, source) => {
            use aigo_telemetry::shared_mem::{valid_source, SENSOR_FIELDS};
            if !SENSOR_FIELDS.iter().any(|(k, _, _)| *k == key)
                || source.as_deref().is_some_and(|v| !valid_source(v))
            {
                return;
            }
            let mut st = shared.lock().unwrap();
            if let Some(value) = source {
                st.config.sensor_sources.insert(key, value);
            } else {
                st.config.sensor_sources.remove(&key);
            }
            telemetry.set_sensor_sources(st.config.sensor_sources.clone());
            st.bump();
        }
        UiCommand::SelectGpu(id) => {
            let mut s = shared.lock().unwrap();
            if !id.is_empty() && s.adapters.iter().any(|(key, _)| *key == id) {
                s.config.gpu_id = Some(id);
                s.bump();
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
            }
        }
        UiCommand::ToggleAutostart => {
            let next = shared.lock().map(|s| !s.config.autostart).unwrap_or(false);
            match set_autostart(next) {
                Ok(()) => {
                    if let Ok(mut st) = shared.lock() {
                        st.config.autostart = next;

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
            }
        }
        UiCommand::SetVideoFps(fps) => {
            let clamped = fps.clamp(5, 30);
            engine.set_video_fps(clamped);
            if let Ok(mut st) = shared.lock() {
                st.config.video_fps = clamped;

                st.push_log(format!("已设置视频帧率: {clamped} FPS"));
            }
        }
        UiCommand::ToggleTemperatureAlert => {
            let mut st = shared.lock().unwrap();
            st.temperature_hot = None;
            let cfg = &mut st.config;
            if let Some(value) = cfg.temperature_alert_c.take() {
                cfg.last_temperature_alert_c = value;
            } else {
                cfg.temperature_alert_c = Some(cfg.last_temperature_alert_c);
            }
        }
        UiCommand::AdjustTemperatureAlert(delta) => {
            let mut st = shared.lock().unwrap();
            if let Some(limit) = st.config.temperature_alert_c {
                let next = limit.saturating_add_signed(delta).clamp(40, 115);
                if next != limit {
                    st.temperature_hot = None;
                    st.config.temperature_alert_c = Some(next);
                    st.config.last_temperature_alert_c = next;
                }
            }
        }
        UiCommand::SetScenes(enable) => {
            if !enable {
                original.borrow_mut().restore(shared, engine);
                if let Some(dev) = device {
                    let _ =
                        dev.request_setting(ControlRequest::brightness(0, 0, before.brightness));
                }
            }
            scenes.borrow_mut().reset();
            shared.lock().unwrap().config.scenes_enabled = enable;
        }
        UiCommand::SessionShortcut { .. } => unreachable!("resolved before dispatch"),
        UiCommand::SaveConfig => {}
        UiCommand::SetAutoCheckUpdates(enabled) => {
            let mut st = shared.lock().unwrap();
            if st.config.auto_check_updates != enabled {
                st.update.generation = st.update.generation.wrapping_add(1);
                st.config.auto_check_updates = enabled;
                st.bump();
            }
        }
        UiCommand::CheckUpdatesNow => {
            let mut st = shared.lock().unwrap();
            if !st.update.busy {
                st.update.manual = true;
                st.bump();
            }
        }
        UiCommand::OpenReleasePage => {
            let ui = shared.clone();
            thread::spawn(move || {
                if !crate::update::open_release() {
                    let mut s = ui.lock().unwrap();
                    s.update.result = aigo_ui::state::UpdateResult::BrowserError;
                    s.bump();
                }
            });
        }
    }
    {
        let mut st = shared.lock().unwrap();
        if engine.mirx_manager().active().is_none() && st.mirx_active_name.is_some() {
            st.config.active_mirx_path = None;
            st.mirx_active_name = None;
        }
        if immediate || slider || st.config != before {
            // Preserve a previous error until the writer confirms a successful retry.
            if saves.send((st.config.clone(), immediate)).is_err() {
                st.unsaved = true;
                st.push_log("设置未保存 / Settings not saved");
            }
            st.bump();
        }
    }

    if let Some(msg) = log_msg {
        if let Ok(mut st) = shared.lock() {
            st.push_log(msg);
        }
    }
}
