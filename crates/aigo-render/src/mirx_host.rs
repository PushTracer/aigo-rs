//! Track B dynamic `.mirx` plugin theme manager powered by `mirvm 0.64`.
//!
//! Provides directory discovery, bytecode verification (`inspect_mirx`), mtime-based
//! zero-restart hot-reload, and strict fault containment (falls back cleanly to
//! Track A without crashing if a `.mirx` file is corrupt or fails verification).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use mirvm::{inspect_mirx, InspectReport};

/// Discovered `.mirx` theme entry on disk.
#[derive(Debug, Clone)]
pub struct MirxThemeEntry {
    pub name: String,
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    pub size_bytes: u64,
}

/// Active verified `.mirx` module loaded by [`MirxThemeManager`].
#[derive(Debug, Clone)]
pub struct LoadedMirxTheme {
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    pub report: InspectReport,
    pub raw_bytes: Vec<u8>,
}

/// Manages discovery, verification, hot-reload, and fault-contained loading of `.mirx` themes.
#[derive(Debug, Default)]
pub struct MirxThemeManager {
    search_dirs: Vec<PathBuf>,
    active: Option<LoadedMirxTheme>,
    last_error: Option<String>,
    reload_count: u64,
}

impl MirxThemeManager {
    pub fn new(search_dirs: Vec<PathBuf>) -> Self {
        Self {
            search_dirs,
            active: None,
            last_error: None,
            reload_count: 0,
        }
    }

    pub fn active(&self) -> Option<&LoadedMirxTheme> {
        self.active.as_ref()
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn reload_count(&self) -> u64 {
        self.reload_count
    }

    pub fn unload(&mut self) {
        self.active = None;
        self.last_error = None;
    }

    /// Scans all configured theme directories for `*.mirx` modules.
    pub fn discover_themes(&self) -> Vec<MirxThemeEntry> {
        let mut found = Vec::new();
        for dir in &self.search_dirs {
            let Ok(entries) = fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("mirx"))
                {
                    let meta = fs::metadata(&path).ok();
                    let name = path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "theme".to_string());
                    found.push(MirxThemeEntry {
                        name,
                        path,
                        modified: meta.as_ref().and_then(|m| m.modified().ok()),
                        size_bytes: meta.map_or(0, |m| m.len()),
                    });
                }
            }
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        found
    }

    /// Verifies and loads a `.mirx` package with fault containment.
    /// Returns `Err` with a descriptive message (and preserves prior state / fallback)
    /// when the file is unreadable or fails `mirvm` bytecode verification.
    pub fn load_file(&mut self, path: &Path) -> Result<&LoadedMirxTheme, String> {
        let raw_bytes = fs::read(path).map_err(|e| {
            let msg = format!("failed to read {}: {e}", path.display());
            self.last_error = Some(msg.clone());
            msg
        })?;

        let report = inspect_mirx(&raw_bytes).map_err(|e| {
            let msg = format!("mirvm verification rejected {}: {e}", path.display());
            self.last_error = Some(msg.clone());
            msg
        })?;

        let modified = fs::metadata(path).ok().and_then(|m| m.modified().ok());
        self.active = Some(LoadedMirxTheme {
            path: path.to_path_buf(),
            modified,
            report,
            raw_bytes,
        });
        self.last_error = None;
        self.reload_count += 1;
        Ok(self.active.as_ref().expect("active just set"))
    }

    /// Checks whether the active `.mirx` file changed on disk and hot-reloads it atomically.
    /// Returns `Ok(true)` if reloaded, `Ok(false)` if unchanged or none active.
    pub fn poll_hot_reload(&mut self) -> Result<bool, String> {
        let (path, prev_mtime) = match self.active {
            Some(ref a) => (a.path.clone(), a.modified),
            None => return Ok(false),
        };
        let curr_mtime = fs::metadata(&path).ok().and_then(|m| m.modified().ok());
        if curr_mtime.is_some() && curr_mtime != prev_mtime {
            self.load_file(&path)?;
            return Ok(true);
        }
        Ok(false)
    }
}
