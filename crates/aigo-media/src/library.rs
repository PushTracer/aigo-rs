//! Persistent local media library (JSON metadata + PNG thumbnails).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::crop::{generate_thumbnail_png, CropSetting};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaKind {
    Image,
    Gif,
    Video,
}

impl MediaKind {
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "png" | "jpg" | "jpeg" | "bmp" | "webp" => Some(Self::Image),
            "gif" => Some(Self::Gif),
            "mp4" | "mov" | "mkv" | "webm" | "avi" | "wmv" => Some(Self::Video),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaItem {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub kind: MediaKind,
    pub width: u32,
    pub height: u32,
    pub thumbnail_path: Option<PathBuf>,
    pub crop: CropSetting,
    pub added_at_ms: u64,
    #[serde(default)]
    pub last_used_ms: u64,
    #[serde(default)]
    pub favorite: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct LibraryFile {
    #[serde(default)]
    schema_version: u32,
    items: Vec<MediaItem>,
}

/// Manages persistent media assets and generated thumbnails in a directory.
pub struct MediaLibrary {
    root_dir: PathBuf,
    items: Vec<MediaItem>,
}

impl MediaLibrary {
    pub fn load_or_create(root_dir: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&root_dir)
            .map_err(|e| format!("failed to create media dir {}: {e}", root_dir.display()))?;
        let index_path = root_dir.join("media_library.json");
        let items = if index_path.exists() {
            let text = fs::read_to_string(&index_path)
                .map_err(|e| format!("failed to read {}: {e}", index_path.display()))?;
            let parsed: LibraryFile = serde_json::from_str(&text)
                .map_err(|e| format!("failed to parse {}: {e}", index_path.display()))?;
            if parsed.schema_version > 1 {
                return Err("unsupported media library version".into());
            }
            parsed.items
        } else {
            Vec::new()
        };
        Ok(Self { root_dir, items })
    }

    pub fn save(&self) -> Result<(), String> {
        fs::create_dir_all(&self.root_dir)
            .map_err(|e| format!("failed to create media dir: {e}"))?;
        let index_path = self.root_dir.join("media_library.json");
        let json = serde_json::to_string_pretty(&LibraryFile {
            schema_version: 1,
            items: self.items.clone(),
        })
        .map_err(|e| format!("failed to serialize media library: {e}"))?;
        crate::storage::save_json(&index_path, &json, |s| {
            let old: LibraryFile = serde_json::from_str(s).map_err(|e| e.to_string())?;
            if old.schema_version > 1 {
                Err("unsupported media library version".into())
            } else {
                Ok(())
            }
        })
    }

    pub fn list_items(&self) -> &[MediaItem] {
        &self.items
    }

    pub fn import_file(&mut self, source: &Path, crop: CropSetting) -> Result<MediaItem, String> {
        let item = self.prepare_item(source, crop)?;
        self.items.push(item.clone());
        if let Err(err) = self.save() {
            self.items.pop();
            self.cleanup_thumbnail(&item);
            return Err(err);
        }
        Ok(item)
    }

    fn prepare_item(&self, source: &Path, crop: CropSetting) -> Result<MediaItem, String> {
        let kind = MediaKind::from_path(source)
            .ok_or_else(|| format!("unsupported media format: {}", source.display()))?;
        let name = source
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "media".to_string());
        let added_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let mut serial = self.items.len();
        let id = loop {
            let id = format!("media_{added_at_ms}_{serial}");
            if !self.items.iter().any(|i| i.id == id)
                && !self
                    .root_dir
                    .join("thumbnails")
                    .join(format!("{id}.png"))
                    .exists()
            {
                break id;
            }
            serial += 1;
        };

        let (mut width, mut height, mut thumbnail_path) = (0u32, 0u32, None);
        if matches!(kind, MediaKind::Image | MediaKind::Gif) {
            let img = crate::crop::open_image(source)
                .map_err(|e| format!("failed to open {}: {e}", source.display()))?;
            width = img.width();
            height = img.height();
            let thumbs_dir = self.root_dir.join("thumbnails");
            fs::create_dir_all(&thumbs_dir)
                .map_err(|e| format!("failed to create thumbnails dir: {e}"))?;
            if !plain_directory(&thumbs_dir) {
                return Err("invalid thumbnail directory".into());
            }
            let thumb_bytes = generate_thumbnail_png(&img, 160)?;
            let thumb_file = thumbs_dir.join(format!("{id}.png"));
            use std::io::Write;
            let mut file = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&thumb_file)
                .map_err(|e| e.to_string())?;
            if let Err(e) = file.write_all(&thumb_bytes) {
                drop(file);
                let _ = fs::remove_file(&thumb_file);
                return Err(e.to_string());
            }
            thumbnail_path = Some(thumb_file);
        }

        Ok(MediaItem {
            id,
            name,
            path: source.to_path_buf(),
            kind,
            width,
            height,
            thumbnail_path,
            crop,
            added_at_ms,
            favorite: false,
            last_used_ms: added_at_ms,
        })
    }

    fn position(&self, id: &str) -> Result<usize, String> {
        self.items
            .iter()
            .position(|i| i.id == id)
            .ok_or_else(|| "missing library entry".into())
    }

    fn update(&mut self, idx: usize, item: MediaItem) -> Result<(), String> {
        let old = std::mem::replace(&mut self.items[idx], item);
        if let Err(error) = self.save() {
            let failed = std::mem::replace(&mut self.items[idx], old);
            self.cleanup_thumbnail(&failed);
            return Err(error);
        }
        self.cleanup_thumbnail(&old);
        Ok(())
    }

    pub fn mark_used(&mut self, id: &str) -> Result<(), String> {
        let idx = self.position(id)?;
        let mut item = self.items[idx].clone();
        item.last_used_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        self.update(idx, item)
    }

    pub fn toggle_favorite(&mut self, id: &str) -> Result<(), String> {
        let idx = self.position(id)?;
        let mut item = self.items[idx].clone();
        item.favorite = !item.favorite;
        self.update(idx, item)
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        let idx = self.position(id)?;
        let name = name.trim();
        if name.is_empty()
            || name.chars().count() > 96
            || name.chars().any(char::is_control)
            || self
                .items
                .iter()
                .any(|i| i.id != id && i.name.eq_ignore_ascii_case(name))
        {
            return Err("invalid or duplicate name".into());
        }
        let mut item = self.items[idx].clone();
        item.name = name.to_owned();
        self.update(idx, item)
    }

    /// Rebuild the thumbnail under a fresh ID before committing. Never edit a source file.
    pub fn relink(&mut self, id: &str, path: &Path) -> Result<(), String> {
        let idx = self.position(id)?;
        let old = &self.items[idx];
        if !path.is_file()
            || MediaKind::from_path(path) != Some(old.kind)
            || self.items.iter().any(|i| i.id != id && i.path == path)
        {
            return Err("missing, duplicate or incompatible source".into());
        }
        let mut item = self.prepare_item(path, old.crop.clone())?;
        item.favorite = old.favorite;
        item.name.clone_from(&old.name);
        item.added_at_ms = old.added_at_ms;
        item.last_used_ms = old.last_used_ms;
        self.update(idx, item)
    }

    /// Explicit opt-in. Keep managed copies even when the user removes the library entry.
    pub fn copy_into_library(&mut self, id: &str) -> Result<(), String> {
        use std::io::Read;
        let item = &self.items[self.position(id)?];
        let source = &item.path;
        let dir = self.root_dir.join("assets");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        if !plain_directory(&dir)
            || source.parent() == Some(&dir)
            || MediaKind::from_path(source) != Some(item.kind)
        {
            return Err("invalid managed copy".into());
        }
        let ext = source
            .extension()
            .and_then(|e| e.to_str())
            .ok_or("missing media extension")?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dest = dir.join(format!("asset_{stamp}.{ext}"));
        let file = fs::File::open(source).map_err(|e| e.to_string())?;
        let metadata = file.metadata().map_err(|e| e.to_string())?;
        let len = metadata.len();
        if !metadata.is_file() || len == 0 || len > 1024 * 1024 * 1024 {
            return Err("invalid copy size".into());
        }
        let mut output = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&dest)
            .map_err(|e| e.to_string())?;
        let result = (|| {
            let copied =
                std::io::copy(&mut file.take(len + 1), &mut output).map_err(|e| e.to_string())?;
            if copied != len {
                return Err("source changed during copy".into());
            }
            output.sync_all().map_err(|e| e.to_string())?;
            drop(output);
            self.relink(id, &dest)
        })();
        if result.is_err() {
            let _ = fs::remove_file(dest);
        }
        result
    }

    /// Decode only app-generated, bounded PNGs on the index thread.
    pub fn thumbnail(&self, id: &str) -> Option<Vec<u8>> {
        let item = &self.items[self.position(id).ok()?];
        let path = self.owned_thumbnail(item)?;
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > 512 * 1024 {
            return None;
        }
        let mut reader = image::ImageReader::open(path).ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(160);
        limits.max_image_height = Some(160);
        limits.max_alloc = Some(1024 * 1024);
        reader.limits(limits);
        Some(
            reader
                .decode()
                .ok()?
                .resize_to_fill(48, 48, image::imageops::FilterType::Triangle)
                .to_rgb8()
                .into_raw(),
        )
    }

    pub fn remove_item(&mut self, id: &str) -> Result<bool, String> {
        let Some(pos) = self.items.iter().position(|it| it.id == id) else {
            return Ok(false);
        };
        let item = self.items.remove(pos);
        if let Err(err) = self.save() {
            self.items.insert(pos, item);
            return Err(err);
        }
        self.cleanup_thumbnail(&item);
        Ok(true)
    }

    fn owned_thumbnail(&self, item: &MediaItem) -> Option<PathBuf> {
        let suffix = item.id.strip_prefix("media_")?;
        if !suffix.bytes().all(|b| b.is_ascii_digit() || b == b'_') {
            return None;
        }
        let dir = self.root_dir.join("thumbnails");
        let path = dir.join(format!("{}.png", item.id));
        (item.thumbnail_path.as_ref() == Some(&path) && plain_directory(&dir) && item.path != path)
            .then_some(path)
    }

    fn cleanup_thumbnail(&self, item: &MediaItem) {
        let Some(path) = self.owned_thumbnail(item) else {
            return;
        };
        if !self
            .items
            .iter()
            .any(|i| i.path == path || i.thumbnail_path.as_ref() == Some(&path))
        {
            let _ = fs::remove_file(path);
        }
    }
}

fn plain_directory(dir: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    meta.is_dir()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_index_commit_keeps_original_and_rolls_back() {
        let dir = std::env::temp_dir().join(format!("aigo-index-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("asset.png");
        image::RgbImage::new(8, 8).save(&source).unwrap();
        let mut lib = MediaLibrary::load_or_create(dir.clone()).unwrap();
        let item = lib.import_file(&source, Default::default()).unwrap();
        let index = dir.join("media_library.json");
        let good = fs::read(&index).unwrap();
        fs::write(&index, b"{").unwrap();
        assert!(lib.remove_item(&item.id).is_err());
        assert!(lib.import_file(&source, Default::default()).is_err());
        assert_eq!(lib.list_items().len(), 1);
        fs::write(index, good).unwrap();
        assert!(lib.remove_item(&item.id).unwrap());
        assert!(source.exists());
        assert!(!item.thumbnail_path.unwrap().exists());
        assert!(MediaLibrary::load_or_create(dir.clone())
            .unwrap()
            .list_items()
            .is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn library_actions_survive_reopen_and_keep_originals() {
    let root = std::env::temp_dir().join(format!("aigo-library-actions-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let a = root.join("a.png");
    let b = root.join("b.png");
    image::RgbImage::new(12, 9).save(&a).unwrap();
    image::RgbImage::new(15, 12).save(&b).unwrap();
    let mut lib = MediaLibrary::load_or_create(root.clone()).unwrap();
    let item = lib.import_file(&a, Default::default()).unwrap();
    lib.import_file(&b, Default::default()).unwrap();
    assert_eq!(lib.thumbnail(&item.id).unwrap().len(), 48 * 48 * 3);
    assert!(lib.rename(&item.id, "B.PNG").is_err());
    lib.rename(&item.id, "星空").unwrap();
    lib.toggle_favorite(&item.id).unwrap();
    let moved = root.join("moved.png");
    fs::rename(&a, &moved).unwrap();
    assert!(lib.relink(&item.id, &a).is_err());
    assert!(lib.relink(&item.id, &b).is_err());
    lib.relink(&item.id, &moved).unwrap();
    assert!(!item.thumbnail_path.unwrap().exists());
    let id = lib.items[0].id.clone();
    lib.copy_into_library(&id).unwrap();
    let mut lib = MediaLibrary::load_or_create(root.clone()).unwrap();
    let copy = lib.items[0].clone();
    assert!(copy.favorite);
    assert_eq!(copy.name, "星空");
    assert_eq!(fs::read(&copy.path).unwrap(), fs::read(&moved).unwrap());
    assert!(lib.copy_into_library(&copy.id).is_err());
    lib.remove_item(&copy.id).unwrap();
    assert!(copy.path.exists() && moved.exists() && b.exists());
    fs::remove_dir_all(root).unwrap();
}
