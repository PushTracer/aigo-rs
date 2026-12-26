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
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct LibraryFile {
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
            items: self.items.clone(),
        })
        .map_err(|e| format!("failed to serialize media library: {e}"))?;
        fs::write(&index_path, json)
            .map_err(|e| format!("failed to write {}: {e}", index_path.display()))
    }

    pub fn list_items(&self) -> &[MediaItem] {
        &self.items
    }

    pub fn import_file(&mut self, source: &Path, crop: CropSetting) -> Result<MediaItem, String> {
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
        let id = format!("media_{added_at_ms}_{}", self.items.len());

        let (mut width, mut height, mut thumbnail_path) = (0u32, 0u32, None);
        if matches!(kind, MediaKind::Image | MediaKind::Gif) {
            let img = image::open(source)
                .map_err(|e| format!("failed to open {}: {e}", source.display()))?;
            width = img.width();
            height = img.height();
            let thumbs_dir = self.root_dir.join("thumbnails");
            fs::create_dir_all(&thumbs_dir)
                .map_err(|e| format!("failed to create thumbnails dir: {e}"))?;
            let thumb_bytes = generate_thumbnail_png(&img, 160)?;
            let thumb_file = thumbs_dir.join(format!("{id}.png"));
            fs::write(&thumb_file, thumb_bytes)
                .map_err(|e| format!("failed to write thumbnail: {e}"))?;
            thumbnail_path = Some(thumb_file);
        }

        let item = MediaItem {
            id,
            name,
            path: source.to_path_buf(),
            kind,
            width,
            height,
            thumbnail_path,
            crop,
            added_at_ms,
        };
        self.items.push(item.clone());
        self.save()?;
        Ok(item)
    }

    pub fn remove_item(&mut self, id: &str) -> Result<bool, String> {
        let before = self.items.len();
        self.items.retain(|item| item.id != id);
        let removed = self.items.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }
}
