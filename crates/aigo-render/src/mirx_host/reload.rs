//! Discovery, candidate preflight and hot reload.
use super::*;

impl MirxThemeManager {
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

    /// Verifies, instantiates, and mounts a `.mirx` package with fault containment.
    pub fn load_file(&mut self, path: &Path) -> Result<&LoadedMirxTheme, String> {
        use std::io::Read;
        let mut raw_bytes = Vec::new();
        fs::File::open(path)
            .and_then(|file| file.take(MAX_MODULE_BYTES + 1).read_to_end(&mut raw_bytes))
            .map_err(|e| {
                let msg = format!("failed to read module: {e}");
                self.last_error = Some(msg.clone());
                msg
            })?;

        let (module, report, compose) =
            validation::verified(&raw_bytes).inspect_err(|e| self.last_error = Some(e.clone()))?;
        let mut rt = MirxRuntimeState::new(320, 320).inspect_err(|e| {
            self.last_error = Some(e.clone());
        })?;

        // The candidate must not observe thread-local data left by another module.
        CURRENT_TELEMETRY.with(|cell| cell.borrow_mut().2 = 0);
        let module_id = rt
            .app
            .load_module(&module)
            .map_err(|e| {
                let msg = format!("mirvm instantiate failed: {e}");
                self.last_error = Some(msg.clone());
                msg
            })?
            .id();
        rt.module_id = Some(module_id);
        rt.bind_telemetry_model(module_id);
        rt.push_telemetry(&TelemetrySnapshot::default(), TempUnit::Celsius)
            .inspect_err(|e| self.last_error = Some(e.clone()))?;

        {
            let entry = &compose;
            match VmRuntime::mount(&mut rt.app.world, rt.root, module_id, entry, &[]) {
                Ok(mid) => rt.mount_id = Some(mid),
                Err(e) => {
                    rt.teardown_module();
                    let msg = format!("mirvm mount failed: {e}");
                    self.last_error = Some(msg.clone());
                    return Err(msg);
                }
            }
        }

        rt.app.world.mark_subtree_dirty(rt.root);
        let _ = rt.app.tick();
        if let Some(trap_msg) = rt.take_trap_error() {
            rt.teardown_module();
            self.last_error = Some(trap_msg.clone());
            return Err(trap_msg);
        }

        let mut entities = 0;
        rt.app.world.for_each_stable::<Parent>(|_, _| entities += 1);
        if entities > 1024 {
            rt.teardown_module();
            self.last_error = Some("too many UI nodes".into());
            return Err("too many UI nodes".into());
        }
        let mut count = 0;
        let mut oversized = false;
        rt.app.world.for_each_stable::<Text>(|world, entity| {
            count += 1;
            oversized |= world
                .get::<Text>(entity)
                .is_some_and(|t| t.resolve(None).len() > 4096);
        });
        if count > 256 || oversized {
            rt.teardown_module();
            let error = if oversized {
                "VM text size exceeded"
            } else {
                "too many text widgets"
            };
            self.last_error = Some(error.into());
            return Err(error.into());
        }
        // Mounting only exercises frame_tick=0. Preflight the first model
        // update, layout and TrueType overlay before touching the working VM.
        let mut candidate = Self {
            runtime: Some(rt),
            ..Self::default()
        };
        if let Err(error) = candidate.render_once(
            (320, 320),
            &TelemetrySnapshot::default(),
            TempUnit::Celsius,
            None,
            Vec::new(),
        ) {
            candidate.unload();
            self.last_error = Some(error.clone());
            return Err(error);
        }
        self.node_count = candidate.node_count;
        self.text_count = candidate.text_count;
        if let Some(mut old) = self.runtime.take() {
            old.teardown_module();
        }
        self.runtime = candidate.runtime.take();

        let modified = fs::metadata(path).ok().and_then(|m| m.modified().ok());
        self.active = Some(LoadedMirxTheme {
            path: path.to_path_buf(),
            modified,
            report,
            compose_name: Some(compose),
            raw_bytes,
        });
        self.last_error = None;
        self.failures = 0;
        self.unavailable = false;
        self.rejected = None;
        self.reload_count += 1;
        Ok(self.active.as_ref().expect("active just set"))
    }

    /// Checks whether the active `.mirx` file changed on disk and hot-reloads it in place.
    /// If the updated module fails verification or reload, preserves the previous working theme.
    pub fn poll_hot_reload(&mut self) -> Result<bool, String> {
        let (path, prev_mtime) = match self.active {
            Some(ref a) => (a.path.clone(), a.modified),
            None => return Ok(false),
        };
        let (meta, time) = match fs::metadata(&path).and_then(|m| m.modified().map(|t| (m, t))) {
            Ok(pair) => pair,
            Err(_) if self.unavailable => return Ok(false),
            Err(_) => {
                self.unavailable = true;
                self.rejected = None;
                let message = "Module unavailable. Keeping the last working version.".to_owned();
                self.last_error = Some(message.clone());
                return Err(message);
            }
        };
        // Editors may restore the original timestamp when replacing a deleted file.
        let restored = std::mem::take(&mut self.unavailable);
        if (!restored
            && Some(time) == prev_mtime
            && self
                .active
                .as_ref()
                .is_some_and(|a| a.raw_bytes.len() as u64 == meta.len()))
            || self.rejected == Some((time, meta.len()))
        {
            return Ok(false);
        }
        // Mount into a separate runtime. A trap on the first tick must leave the old VM alive.
        if let Err(e) = self.load_file(&path) {
            self.last_error = Some(e.clone());
            self.rejected = Some((time, meta.len()));
            return Err(e);
        }
        Ok(true)
    }
}
