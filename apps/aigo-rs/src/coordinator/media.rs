//! Index mutations are serialized. A slow thumbnail decode cannot stall rendering.
use super::*;
pub(super) enum Job {
    Index(PathBuf, CropSetting),
    Remove(String),
    Favorite(String),
    Rename(String, String),
    Relink(String, PathBuf),
    Copy(String),
    Thumbnails(Vec<String>),
}
pub(super) fn start(
    root: PathBuf,
    ui: Arc<Mutex<UiSharedState>>,
) -> (mpsc::SyncSender<Job>, JoinHandle<()>) {
    let (tx, rx) = mpsc::sync_channel(16);
    let worker = thread::spawn(move || {
        let Ok(mut library) = MediaLibrary::load_or_create(root) else {
            ui.lock()
                .unwrap()
                .push_log("素材库不可用 / Media index unavailable");
            return;
        };
        let refresh = |lib: &MediaLibrary| {
            let mut items = lib.list_items().to_vec();
            items.sort_by_key(|item| std::cmp::Reverse(item.last_used_ms.max(item.added_at_ms)));
            let mut state = ui.lock().unwrap();
            state.media_items = Arc::new(items);
            state.media_notice = None;
            state.bump();
        };
        refresh(&library);
        while let Ok(job) = rx.recv() {
            let result = match job {
                Job::Index(path, crop) => {
                    if let Some(id) = library
                        .list_items()
                        .iter()
                        .find(|item| item.path == path)
                        .map(|item| item.id.clone())
                    {
                        library.mark_used(&id)
                    } else {
                        library.import_file(&path, crop).map(|_| ())
                    }
                }
                Job::Thumbnails(ids) => {
                    let previews = ids
                        .into_iter()
                        .take(5)
                        .filter_map(|id| library.thumbnail(&id).map(|rgb| (id, rgb)))
                        .collect();
                    let mut state = ui.lock().unwrap();
                    state.media_thumbnails = Arc::new(previews);
                    state.bump();
                    continue;
                }
                Job::Favorite(id) => library.toggle_favorite(&id),
                Job::Rename(id, name) => library.rename(&id, &name),
                Job::Relink(id, path) => library.relink(&id, &path),
                Job::Copy(id) => library.copy_into_library(&id),
                Job::Remove(id) => library.remove_item(&id).map(|_| ()),
            };
            match result {
                Ok(()) => refresh(&library),
                Err(_) => {
                    let mut s = ui.lock().unwrap();
                    let msg = match s.config.language {
                        aigo_ui::Language::ZhCn => "操作失败，请检查重名、源文件及写入权限",
                        aigo_ui::Language::ZhTw => "操作失敗，請檢查重名、來源檔及寫入權限",
                        aigo_ui::Language::EnUs => "Check name, file and write access",
                    };
                    s.push_log(msg);
                    s.media_notice = Some(msg.into());
                    s.bump();
                }
            }
        }
    });
    (tx, worker)
}

#[test]
fn ordered_import_and_removal_preserve_source() {
    let root = std::env::temp_dir().join(format!("aigo-index-worker-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("media.mp4");
    std::fs::write(&path, b"synthetic index fixture").unwrap();
    let ui = Arc::new(Mutex::new(UiSharedState::default()));
    let (tx, h) = start(root.clone(), ui.clone());
    for _ in 0..2 {
        tx.send(Job::Index(path.clone(), Default::default()))
            .unwrap();
    }
    drop(tx);
    h.join().unwrap();
    let id = {
        let s = ui.lock().unwrap();
        assert_eq!(s.media_items.len(), 1);
        s.media_items[0].id.clone()
    };
    let (tx, h) = start(root.clone(), ui.clone());
    tx.send(Job::Remove(id)).unwrap();
    drop(tx);
    h.join().unwrap();
    assert!(ui.lock().unwrap().media_items.is_empty());
    assert!(path.exists());
    std::fs::remove_dir_all(root).unwrap();
}

pub(super) fn finish(
    result: Result<(), String>,
    path: PathBuf,
    engine: &RenderEngine,
    library: &mpsc::SyncSender<Job>,
    ctx: &Commands,
) {
    if let Err(e) = result {
        let mut s = ctx.shared.lock().unwrap();
        s.media_notice = Some(
            match s.config.language {
                aigo_ui::Language::EnUs => "Cannot open file. Use Locate to select its new path.",
                aigo_ui::Language::ZhCn => "文件无法打开，可用“定位”重新选择",
                aigo_ui::Language::ZhTw => "檔案無法開啟，可用「定位」重新選擇",
            }
            .into(),
        );
        s.push_log(format!("Media error: {e}"));
        return;
    }
    let busy = library
        .try_send(Job::Index(path, engine.current_media_crop()))
        .is_err();
    let saved = engine.active_theme().clone();
    let _ = ctx.themes.send((saved.clone(), false));
    let label = media_label_from_bg(&saved.background);
    let mut st = ctx.shared.lock().unwrap();
    st.media_notice = None;
    st.editor.set_theme(saved);
    st.active_media_label = label;
    if busy {
        st.push_log("已投放，素材库繁忙 / Media index busy");
    }
    st.bump();
}

use aigo_render::pipeline::PreparedMedia;
type Request = (u64, PathBuf, CropSetting, (u16, u16));
type Completion = (PathBuf, Result<PreparedMedia, String>, Option<usize>);
type Response = (u64, PathBuf, Result<PreparedMedia, String>);

/// One decode in flight, one replaceable request and one completion. A slow
/// decode cannot publish pixels into a newer theme or grow the UI command queue.
pub(super) struct MediaLoader {
    pending: Arc<Mutex<Option<Request>>>,
    completed: Arc<Mutex<Option<Response>>>,
    wake: mpsc::SyncSender<()>,
    revision: Arc<std::sync::atomic::AtomicU64>,
    scene: std::cell::Cell<Option<(u64, usize)>>,
}

impl MediaLoader {
    pub(super) fn start(tx: mpsc::Sender<UiCommand>) -> (Self, JoinHandle<()>) {
        let (wake, rx) = mpsc::sync_channel(1);
        let loader = Self {
            pending: Arc::default(),
            completed: Arc::default(),
            revision: Arc::default(),
            scene: std::cell::Cell::new(None),
            wake,
        };
        let pending = loader.pending.clone();
        let completed = loader.completed.clone();
        let revision = loader.revision.clone();
        let worker = thread::spawn(move || {
            while rx.recv().is_ok() {
                let Some((rev, path, crop, size)) = pending.lock().unwrap().take() else {
                    continue;
                };
                let cancelled = || revision.load(Ordering::Acquire) != rev;
                let image = PreparedMedia::load_cancellable(&path, crop, size, &cancelled);
                {
                    let mut ready = completed.lock().unwrap();
                    if cancelled() {
                        continue;
                    }
                    *ready = Some((rev, path, image));
                }
                if tx.send(UiCommand::MediaReady(rev)).is_err() {
                    break;
                }
            }
        });
        (loader, worker)
    }
    pub(super) fn cancel(&self) {
        self.revision.fetch_add(1, Ordering::AcqRel);
        self.scene.set(None);
        self.pending.lock().unwrap().take();
        self.completed.lock().unwrap().take();
    }
    pub(super) fn request_scene(&self, rev: u64, epoch: usize, path: PathBuf, size: (u16, u16)) {
        self.request(rev, path, Default::default(), size);
        self.scene.set(Some((rev, epoch)));
    }
    pub(super) fn is_scene(&self, rev: u64) -> bool {
        self.scene.get().is_some_and(|(r, _)| r == rev)
    }
    pub(super) fn request(&self, rev: u64, path: PathBuf, crop: CropSetting, size: (u16, u16)) {
        #[cfg(windows)]
        if MediaKind::from_path(&path) == Some(MediaKind::Video) {
            // Join the shared COM apartment before accepting a decoder.
            let _ = aigo_media::LoopingVideoPlayer::prepare_thread();
        }
        self.scene.set(None);
        self.revision.store(rev, Ordering::Release);
        self.completed.lock().unwrap().take();
        *self.pending.lock().unwrap() = Some((rev, path, crop, size));
        let _ = self.wake.try_send(());
    }
    pub(super) fn take(&self, rev: u64) -> Option<Completion> {
        let mut guard = self.completed.lock().unwrap();
        guard
            .take_if(|r| r.0 == rev)
            .map(|(_, path, result)| (path, result, self.scene.take().map(|(_, epoch)| epoch)))
    }
}

#[test]
fn slow_image_requests_cannot_replace_a_later_choice() {
    let (tx, rx) = mpsc::channel();
    let (loader, worker) = MediaLoader::start(tx);
    for rev in 0..100 {
        loader.request(
            rev,
            PathBuf::from("nonexistent-image.png"),
            Default::default(),
            (320, 320),
        );
    }
    while let UiCommand::MediaReady(rev) = rx.recv_timeout(Duration::from_secs(3)).unwrap() {
        if rev == 99 {
            assert!(loader.take(98).is_none());
            assert!(loader.take(99).unwrap().1.is_err());
            break;
        }
    }
    drop(loader);
    worker.join().unwrap();
}

impl Drop for MediaLoader {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[derive(Default)]
pub(super) struct OriginalView {
    pub(super) backup: SceneBackup,
    editor: Option<aigo_render::OsdEditorState>,
}

impl OriginalView {
    pub(super) fn restore(&mut self, shared: &Mutex<UiSharedState>, engine: &mut RenderEngine) {
        if self.backup.restore(engine) {
            let mut st = shared.lock().unwrap();
            st.media_crop = engine.current_media_crop();
            if let Some(editor) = self.editor.take() {
                st.editor = editor;
            }
            st.active_media_label = media_label_from_bg(&engine.active_theme().background);
            st.bump();
        }
    }

    pub(super) fn scene_result(
        &mut self,
        shared: &Mutex<UiSharedState>,
        engine: &RenderEngine,
        result: Result<(), String>,
    ) {
        let mut st = shared.lock().unwrap();
        if result.is_ok() {
            st.media_crop = engine.current_media_crop();
            // Keep automatic switches out of the user's undo history.
            let temporary = aigo_render::OsdEditorState::new(engine.active_theme().clone());
            let previous = std::mem::replace(&mut st.editor, temporary);
            self.editor.get_or_insert(previous);
            st.active_media_label = media_label_from_bg(&engine.active_theme().background);
            st.bump();
        } else {
            let language = st.config.language;
            st.push_log(match language {
                aigo_ui::Language::ZhCn => "自动场景加载失败，保留原画面",
                aigo_ui::Language::ZhTw => "自動場景載入失敗，保留原畫面",
                aigo_ui::Language::EnUs => "Scene unavailable. Previous view retained.",
            });
        }
    }
}

#[test]
fn cancelled_scene_cannot_overwrite_manual_gif() {
    let path = std::env::temp_dir().join(format!("aigo-worker-{}.gif", std::process::id()));
    aigo_media::encode_gif_recording(&[vec![255, 0, 0], vec![0, 255, 0]], 1, 1, 10, &path).unwrap();
    let (tx, rx) = mpsc::channel();
    let (loader, worker) = MediaLoader::start(tx);
    loader.request_scene(1, 1, path.clone(), (320, 320));
    loader.cancel();
    loader.request(2, path.clone(), Default::default(), (320, 320));
    loop {
        if let UiCommand::MediaReady(2) = rx.recv_timeout(Duration::from_secs(3)).unwrap() {
            break;
        }
    }
    assert!(loader.take(1).is_none());
    assert!(!loader.is_scene(2));
    let media = loader.take(2).unwrap().1.unwrap();
    let mut engine = RenderEngine::try_new(preset_cyber_telemetry(), vec![]).unwrap();
    engine.apply_prepared_media(media).unwrap();
    assert!(engine.is_playing_video());
    drop(engine);
    drop(loader);
    worker.join().unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn scene_worker_repairs_corrupt_gif_and_restores_original_without_disk() {
    let base = std::env::temp_dir().join(format!("aigo-scene-{}", std::process::id()));
    let path = base.with_extension("gif");
    let source = base.with_extension("png");
    image::RgbImage::from_pixel(3, 3, image::Rgb([55, 100, 220]))
        .save(&source)
        .unwrap();
    let mut theme = preset_cyber_telemetry();
    theme.background = BackgroundSpec::Image {
        path: source.to_str().unwrap().to_owned(),
        crop: Default::default(),
    };
    let mut engine = RenderEngine::try_new(theme.clone(), vec![]).unwrap();
    let mut saved = SceneBackup::default();
    let render = |engine: &mut RenderEngine| {
        engine
            .render_frame(
                &TelemetrySnapshot::default(),
                &[],
                aigo_telemetry::TempUnit::Celsius,
            )
            .unwrap()
            .rgb
    };
    let original = render(&mut engine);
    std::fs::remove_file(source).unwrap();
    std::fs::write(&path, b"not a GIF").unwrap();
    let (tx, rx) = mpsc::channel();
    let (loader, worker) = MediaLoader::start(tx);
    let decode = |revision| {
        loader.request_scene(revision, 17, path.clone(), (320, 320));
        assert!(
            matches!(rx.recv_timeout(Duration::from_secs(3)), Ok(UiCommand::MediaReady(rev)) if rev==revision)
        );
        assert!(loader.take(revision - 1).is_none());
        assert!(loader.is_scene(revision));
        let (file, result, epoch) = loader.take(revision).unwrap();
        assert_eq!(file, path);
        assert_eq!(epoch, Some(17));
        assert!(!loader.is_scene(revision));
        result
    };
    assert!(decode(1).is_err());
    assert!(!saved.restore(&mut engine));
    assert_eq!(render(&mut engine), original);
    aigo_media::encode_gif_recording(&[vec![0, 0, 0], vec![255, 0, 0]], 1, 1, 10, &path).unwrap();
    let frame = decode(2).unwrap();
    saved
        .apply(&mut engine, theme.clone(), Some(frame))
        .unwrap();
    assert!(engine.is_playing_video());
    saved
        .apply(&mut engine, find_preset("clock").unwrap(), None)
        .unwrap();
    assert_ne!(engine.active_theme(), &theme);
    assert!(saved.restore(&mut engine));
    assert!(!saved.restore(&mut engine));
    assert_eq!(engine.active_theme(), &theme);
    assert_eq!(render(&mut engine), original);
    drop(loader);
    worker.join().unwrap();
    std::fs::remove_file(path).unwrap();
}
