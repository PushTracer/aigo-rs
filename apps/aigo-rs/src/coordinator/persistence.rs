use super::*;
pub(super) struct Writers {
    pub configs: Latest<AppConfig>,
    pub themes: Latest<ThemeManifest>,
    pub config_worker: JoinHandle<()>,
    pub theme_worker: JoinHandle<()>,
}
pub(super) fn start(
    shared: &Arc<Mutex<UiSharedState>>,
    config_path: PathBuf,
    active_theme_path: PathBuf,
) -> Writers {
    let save_shared = shared.clone();
    let (save_tx, writer) = latest_writer(move |cfg: AppConfig| {
        let failed = cfg.save(&config_path).is_err();
        if let Ok(mut st) = save_shared.lock() {
            if st.config == cfg {
                st.unsaved = failed;
                if failed {
                    st.push_log("设置未保存，请检查文件权限或配置版本");
                }
                st.bump();
            }
        }
    });
    let theme_ui = shared.clone();
    let (theme_tx, theme_writer) = latest_writer(move |theme: ThemeManifest| {
        use aigo_ui::i18n::StudioNotice;
        let failed = theme.save_to_json_file(&active_theme_path).is_err();
        let mut st = theme_ui.lock().unwrap();
        if failed {
            st.last_save_notice = Some(StudioNotice::WriteError);
            st.bump();
        } else if st.last_save_notice == Some(StudioNotice::WriteError) {
            st.last_save_notice = None;
            st.bump();
        }
    });
    Writers {
        configs: save_tx,
        themes: theme_tx,
        config_worker: writer,
        theme_worker: theme_writer,
    }
}

// Only active snapshots may supersede one another. Named saves use the
// separate ordered catalog. The disk writer never holds the slot while saving.
pub(super) struct Latest<T> {
    slot: Arc<Mutex<Option<(T, bool)>>>,
    wake: mpsc::SyncSender<()>,
}

impl<T> Latest<T> {
    pub(super) fn send(&self, (value, immediate): (T, bool)) -> Result<(), ()> {
        let mut slot = self.slot.lock().unwrap();
        let urgent = immediate || slot.as_ref().is_some_and(|(_, urgent)| *urgent);
        *slot = Some((value, urgent));
        match self.wake.try_send(()) {
            Err(mpsc::TrySendError::Disconnected(_)) => Err(()),
            _ => Ok(()),
        }
    }
}

fn latest_writer<T: Send + 'static>(
    mut save: impl FnMut(T) + Send + 'static,
) -> (Latest<T>, JoinHandle<()>) {
    let (wake, rx) = mpsc::sync_channel(1);
    let tx = Latest {
        slot: Arc::default(),
        wake,
    };
    let slot = tx.slot.clone();
    let writer = thread::spawn(move || {
        while rx.recv().is_ok() {
            loop {
                let Some(urgent) = slot.lock().unwrap().as_ref().map(|(_, u)| *u) else {
                    break;
                };
                if !urgent && rx.recv_timeout(Duration::from_millis(400)).is_ok() {
                    continue;
                }
                let pending = slot.lock().unwrap().take();
                if let Some((value, _)) = pending {
                    save(value);
                }
                break;
            }
        }
    });
    (tx, writer)
}

#[test]
fn slow_disk_coalesces_snapshots_and_flushes_on_exit() {
    let (seen, values) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let (tx, worker) = latest_writer(move |n: u32| {
        seen.send(n).unwrap();
        if n == 0 {
            gate.recv_timeout(Duration::from_secs(3)).unwrap();
        }
    });
    tx.send((0, true)).unwrap();
    assert_eq!(values.recv_timeout(Duration::from_secs(2)).unwrap(), 0);
    for n in 1..=10000 {
        tx.send((n, false)).unwrap();
    }
    drop(tx);
    release.send(()).unwrap();
    worker.join().unwrap();
    assert_eq!(values.into_iter().collect::<Vec<_>>(), [10000]);
}

#[test]
fn real_writers_flush_latest_settings_and_theme_on_shutdown() {
    let root = std::env::temp_dir().join(format!("aigo-persist-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let config = root.join("config.json");
    let theme = root.join("active.json");
    let shared = Arc::new(Mutex::new(UiSharedState::default()));
    let mut cfg = AppConfig::default();
    cfg.save(&config).unwrap();
    let mut active = preset_cyber_telemetry();
    active.save_to_json_file(&theme).unwrap();
    let Writers {
        configs,
        themes,
        config_worker,
        theme_worker,
    } = start(&shared, config.clone(), theme.clone());
    for value in 0..=100 {
        cfg.brightness = value;
        cfg.auto_check_updates = false;
        active.name = format!("step {value}");
        configs.send((cfg.clone(), value == 1)).unwrap();
        themes.send((active.clone(), false)).unwrap();
    }
    drop((configs, themes));
    config_worker.join().unwrap();
    theme_worker.join().unwrap();
    assert_eq!(AppConfig::load(&config).unwrap(), cfg);
    assert_eq!(ThemeManifest::load_from_json_file(&theme).unwrap(), active);
    assert!(AppConfig::load(&root.join("config.json.bak")).is_ok());
    assert!(ThemeManifest::load_from_json_file(&root.join("active.json.bak")).is_ok());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn blocked_backup_and_retry_report_actual_disk_state() {
    use aigo_ui::i18n::StudioNotice;
    let root = std::env::temp_dir().join(format!("aigo-retry-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let cfg_path = root.join("config.json");
    let theme_path = root.join("theme.json");
    let shared = Arc::new(Mutex::new(UiSharedState::default()));
    let mut cfg = AppConfig::default();
    cfg.save(&cfg_path).unwrap();
    let mut theme = preset_cyber_telemetry();
    theme.save_to_json_file(&theme_path).unwrap();
    cfg.auto_check_updates = false;
    theme.name = "retry".into();
    shared.lock().unwrap().config = cfg.clone();
    for blocked in [true, false] {
        for path in [&cfg_path, &theme_path] {
            let backup = path.with_extension("json.bak");
            if blocked {
                std::fs::create_dir(backup).unwrap();
            } else {
                std::fs::remove_dir(backup).unwrap();
            }
        }
        let Writers {
            configs,
            themes,
            config_worker,
            theme_worker,
        } = start(&shared, cfg_path.clone(), theme_path.clone());
        configs.send((cfg.clone(), true)).unwrap();
        themes.send((theme.clone(), true)).unwrap();
        drop((configs, themes));
        config_worker.join().unwrap();
        theme_worker.join().unwrap();
        let s = shared.lock().unwrap();
        assert_eq!(s.unsaved, blocked);
        assert!(!s.config.auto_check_updates);
        assert_eq!(
            s.last_save_notice,
            blocked.then_some(StudioNotice::WriteError)
        );
        assert_eq!(
            AppConfig::load(&cfg_path).unwrap().auto_check_updates,
            blocked
        );
        assert_eq!(
            ThemeManifest::load_from_json_file(&theme_path).unwrap() == theme,
            !blocked
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}
