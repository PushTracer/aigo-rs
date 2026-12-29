//! Serialized explicit theme saves and directory scans. Neither file IO nor a
//! confirmation dialog holds the UI mutex or runs on the frame thread.
use super::*;
use aigo_ui::{i18n::StudioNotice, Language};
use std::path::Path;

pub(super) enum Job {
    Scan,
    Save(PathBuf, ThemeManifest, bool),
    New(ThemeManifest),
    Remove(PathBuf),
}

pub(super) fn submit(tx: &mpsc::SyncSender<Job>, job: Job, shared: &Arc<Mutex<UiSharedState>>) {
    if tx.try_send(job).is_err() {
        let mut s = shared.lock().unwrap();
        s.last_save_notice = Some(StudioNotice::Busy);
        s.bump();
    }
}

fn remove(dir: &Path, path: PathBuf) -> Result<(), String> {
    let item = if path.parent() == Some(dir) {
        path
    } else if path.file_name().is_some_and(|n| n == "layout.json")
        && path
            .parent()
            .is_some_and(|d| d.parent() == Some(dir) && d.extension().is_some_and(|e| e == "aigo"))
    {
        path.parent().unwrap().to_owned()
    } else {
        return Err("invalid theme path".into());
    };
    if !matches!(
        item.extension().and_then(|e| e.to_str()),
        Some("json" | "aigo")
    ) {
        return Err("invalid theme path".into());
    }
    let trash = dir.join(format!(
        ".removed-{}-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        item.file_stem().unwrap_or_default().to_string_lossy()
    ));

    std::fs::rename(item, trash).map_err(|e| e.to_string())
}

fn save_new(dir: &Path, theme: &ThemeManifest) -> Result<ThemeManifest, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for idx in 1..=100_000 {
        let id = format!("custom_{idx}");
        let path = dir.join(format!("{id}.json"));
        if path.try_exists().map_err(|e| e.to_string())? {
            continue;
        }
        let mut saved = theme.clone();
        saved.id = id;
        saved.name = format!("Custom {idx}");
        saved.save_to_json_file(&path)?;
        return Ok(saved);
    }
    Err("no free theme slot".into())
}

fn refresh(dir: &Path, manager: &aigo_render::MirxThemeManager, ui: &Mutex<UiSharedState>) {
    let saved = scan_saved_themes(dir);
    let modules = manager.discover_themes();
    let mut s = ui.lock().unwrap();
    if *s.saved_themes != saved || *s.mirx_themes != modules {
        s.saved_themes = Arc::new(saved);
        s.mirx_themes = Arc::new(modules);
        s.bump();
    }
}

pub(super) fn start(
    dirs: Vec<PathBuf>,
    ui: Arc<Mutex<UiSharedState>>,
    commands: mpsc::Sender<UiCommand>,
) -> (mpsc::SyncSender<Job>, JoinHandle<()>) {
    let (tx, rx) = mpsc::sync_channel(8);
    let worker = thread::spawn(move || {
        let dir = dirs[0].clone();
        let manager = aigo_render::MirxThemeManager::new(dirs);
        refresh(&dir, &manager, &ui);
        while let Ok(job) = rx.recv() {
            let lang = ui.lock().unwrap().config.language;
            let result = match job {
                Job::Scan => {
                    refresh(&dir, &manager, &ui);
                    continue;
                }
                Job::Remove(path) => remove(&dir, path).map(|_| StudioNotice::Removed),
                Job::New(theme) => save_new(&dir, &theme).map(|saved| {
                    let name = saved.id.clone();
                    let _ = commands.send(UiCommand::SavedAs(Box::new(theme), saved));
                    StudioNotice::Saved(format!("{name}.json"))
                }),
                Job::Save(path, theme, confirmed) => {
                    if !confirmed && path.try_exists().unwrap_or(true) {
                        let tx = commands.clone();
                        thread::spawn(move || {
                            let prompt=match lang {
                                Language::ZhCn=>"覆盖已有同名主题？上个版本将备份为 .bak。",
                                Language::ZhTw=>"覆寫現有同名主題？舊版本將備份為 .bak。",
                                Language::EnUs=>"Overwrite this saved theme? The previous version will be kept as .bak.",
                            };
                            if crate::win_platform::confirm(prompt) {
                                let _ = tx.send(UiCommand::SaveConfirmed(path, theme));
                            }
                        });
                        continue;
                    }
                    theme.save_to_json_file(&path).map(|_| {
                        let mut s = ui.lock().unwrap();
                        if s.editor.theme() == &theme {
                            s.editor.mark_saved();
                        }
                        StudioNotice::Saved(
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                        )
                    })
                }
            };
            refresh(&dir, &manager, &ui);
            let mut s = ui.lock().unwrap();
            s.last_save_notice = Some(result.unwrap_or(StudioNotice::FileError));
            s.bump();
        }
    });
    (tx, worker)
}

#[test]
fn queued_save_scan_and_remove_preserve_backup_and_new_edits() {
    let dir = std::env::temp_dir().join(format!("aigo-catalog-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ui = Arc::new(Mutex::new(UiSharedState::default()));
    let (cmd, rx) = mpsc::channel();
    let (jobs, h) = start(vec![dir.clone()], ui.clone(), cmd);
    let theme = preset_cyber_telemetry();
    let path = dir.join("custom_1.json");
    jobs.send(Job::Save(path.clone(), theme.clone(), true))
        .unwrap();
    jobs.send(Job::New(theme.clone())).unwrap();
    jobs.send(Job::Remove(path.clone())).unwrap();
    drop(jobs);
    h.join().unwrap();
    assert!(!path.exists());
    let UiCommand::SavedAs(old, new) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(*old, theme);
    assert_eq!(new.id, "custom_2");
    assert_eq!(ui.lock().unwrap().saved_themes.len(), 1);
    assert!(std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with(".removed-")));
    assert!(remove(&dir, dir.join("other.txt")).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
