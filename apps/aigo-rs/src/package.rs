//! Portable JSON theme directories. The manifest names never become arbitrary write paths.
use aigo_media::MediaKind;
use aigo_render::{
    mirx_host::{validate_module, MAX_MODULE_BYTES},
    BackgroundSpec, RenderEngine, ThemeManifest,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
};
use windows_sys::Win32::Security::Cryptography::{CryptHashCertificate2, BCRYPT_SHA256_ALGORITHM};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MAX: u64 = 128 * 1024 * 1024;
const LAYOUT_MAX: u64 = 2 * 1024 * 1024;
const PREVIEW_MAX: u64 = 4 * 1024 * 1024;
const MODULE: &str = "modules/theme.mirx";
const TOTAL_MAX: u64 = MAX + LAYOUT_MAX + PREVIEW_MAX + MAX_MODULE_BYTES;

fn plain_dir(dir: &Path) -> Result<()> {
    let m = fs::symlink_metadata(dir)?;
    if !m.is_dir() || m.file_attributes() & 0x400 != 0 {
        return Err("expected plain directory".into());
    }
    Ok(())
}

// Only fixed, verified relative names reach path joins. Refuse undeclared files
// as well as invalid manifest entries. Never recurse into an unknown directory.
fn exact_entries(dir: &Path, expected: &[&str]) -> Result<()> {
    plain_dir(dir)?;
    let mut missing = expected.to_vec();
    for item in fs::read_dir(dir)? {
        let name = item?.file_name();
        let index = missing
            .iter()
            .position(|n| name == *n)
            .ok_or("unexpected package entry")?;
        missing.swap_remove(index);
    }
    if !missing.is_empty() {
        return Err("missing package entry".into());
    }
    Ok(())
}

fn verify_preview(data: &[u8], theme: &ThemeManifest) -> Result<()> {
    let (w, h) = if matches!(theme.rotation, 90 | 270) {
        (theme.height, theme.width)
    } else {
        (theme.width, theme.height)
    };
    if !data.ends_with(&[0xff, 0xd9]) {
        return Err("truncated JPEG preview".into());
    }
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(data), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(w.into());
    limits.max_image_height = Some(h.into());
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode()?;
    if image.width() != u32::from(w) || image.height() != u32::from(h) {
        return Err("preview dimensions do not match layout".into());
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    min_app: String,
    files: Vec<Entry>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: String,
    length: u64,
    sha256: String,
}

fn digest(bytes: &[u8]) -> Result<String> {
    let mut hash = [0u8; 32];
    let mut size = 32;
    // Both buffers remain live and the Windows API receives their exact byte counts.
    let ok = unsafe {
        CryptHashCertificate2(
            BCRYPT_SHA256_ALGORITHM,
            0,
            std::ptr::null(),
            bytes.as_ptr(),
            bytes.len().try_into()?,
            hash.as_mut_ptr(),
            &mut size,
        )
    };
    if ok == 0 || size != 32 {
        return Err("SHA-256 unavailable".into());
    }
    Ok(hash.iter().map(|v| format!("{v:02x}")).collect())
}

fn read_simple(path: &Path, max: u64) -> Result<Vec<u8>> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = file.metadata()?;
    let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // The opened file owns the handle for the call. A non-zero result initializes info.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    if unsafe { info.assume_init() }.nNumberOfLinks != 1 {
        return Err("linked package file".into());
    }
    if meta.file_attributes() & 0x400 != 0 || !meta.is_file() || meta.len() > max {
        return Err("invalid package file".into());
    }
    let mut bytes = vec![];
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() {
        return Err("file changed".into());
    }
    Ok(bytes)
}
fn asset_name(theme: &mut ThemeManifest) -> Result<Option<(&mut String, MediaKind)>> {
    Ok(match &mut theme.background {
        BackgroundSpec::Image { path, .. } => Some((path, MediaKind::Image)),
        BackgroundSpec::Video { path, .. } => Some((path, MediaKind::Video)),
        BackgroundSpec::Gif { path, .. } => Some((path, MediaKind::Gif)),
        BackgroundSpec::ScreenCapture { .. } => return Err("capture cannot be packaged".into()),
        _ => None,
    })
}
fn asset_path(source: &Path, kind: MediaKind) -> Result<String> {
    if MediaKind::from_path(source) != Some(kind) {
        return Err("unexpected media extension".into());
    }
    let ext = source
        .extension()
        .and_then(|s| s.to_str())
        .ok_or("missing extension")?;
    Ok(format!("assets/background.{}", ext.to_ascii_lowercase()))
}

fn stage(dest: &Path, action: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    if dest.try_exists()? {
        return Err("destination already exists".into());
    }
    let parent = dest.parent().ok_or("missing destination parent")?;
    fs::create_dir_all(parent)?;
    if !parent.as_os_str().is_empty() {
        plain_dir(parent)?;
    }
    let tmp = parent.join(format!(
        ".aigo-package-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&tmp)?;
    let result = action(&tmp).and_then(|()| {
        if dest.as_os_str().as_encoded_bytes().contains(&0) {
            return Err("invalid destination".into());
        }
        // MoveFileW never replaces an existing file or directory, including
        // a destination that appeared between staging and commit.
        use std::os::windows::ffi::OsStrExt;
        let wide = |p: &Path| {
            p.as_os_str()
                .encode_wide()
                .chain(Some(0))
                .collect::<Vec<_>>()
        };
        let (src, dst) = (wide(&tmp), wide(dest));
        // Both paths are NUL-terminated and stay alive for the synchronous call.
        if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(src.as_ptr(), dst.as_ptr()) }
            == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    });
    if result.is_err() {
        // Only clean files we created, never recursively remove untrusted directories.
        for subdir in ["assets", "modules"] {
            let folder = tmp.join(subdir);
            if plain_dir(&folder).is_err() {
                continue;
            }
            if let Ok(entries) = fs::read_dir(&folder) {
                for e in entries.flatten() {
                    let name = e.file_name();
                    let name = name.to_string_lossy();
                    if (subdir == "assets" && name.starts_with("background."))
                        || (subdir == "modules"
                            && (name == "theme.mirx" || installed_module_name(&name)))
                    {
                        let _ = fs::remove_file(e.path());
                    }
                }
            }
            let _ = fs::remove_dir(folder);
        }
        for f in ["layout.json", "preview.jpg", "manifest.json"] {
            let _ = fs::remove_file(tmp.join(f));
        }
        let _ = fs::remove_dir(tmp);
    }
    result
}

pub fn export(
    mut theme: ThemeManifest,
    dest: &Path,
    module: Option<&Path>,
    source_dir: &Path,
) -> Result<()> {
    theme.validate()?;
    stage(dest, |tmp| {
        fs::create_dir(tmp.join("assets"))?;
        let mut files = vec![];
        let mut put = |name: &str, data: &[u8]| -> Result<()> {
            files.push(Entry {
                path: name.into(),
                length: data.len() as u64,
                sha256: digest(data)?,
            });
            fs::write(tmp.join(name), data)?;
            Ok(())
        };
        if let Some((path, kind)) = asset_name(&mut theme)? {
            let rel = asset_path(Path::new(path), kind)?;
            put(&rel, &read_simple(&source_dir.join(&*path), MAX)?)?;
            *path = rel;
        }
        if let Some(path) = module {
            let bytes = read_simple(path, MAX_MODULE_BYTES)?;
            validate_module(&bytes)?;
            fs::create_dir(tmp.join("modules"))?;
            put(MODULE, &bytes)?;
        }
        let layout = theme.export_bundle_json()?;
        if layout.len() as u64 > LAYOUT_MAX {
            return Err("package layout exceeds limit".into());
        }
        put("layout.json", layout.as_bytes())?;
        let mut preview = theme.clone();
        if let Some((path, _)) = asset_name(&mut preview)? {
            *path = tmp.join(&*path).to_string_lossy().into_owned();
        }
        let frame = RenderEngine::try_new(preview, vec![])?.render_frame(
            &Default::default(),
            &[],
            Default::default(),
        )?;
        if frame.jpeg.len() as u64 > PREVIEW_MAX {
            return Err("package preview exceeds limit".into());
        }
        put("preview.jpg", &frame.jpeg)?;
        fs::write(
            tmp.join("manifest.json"),
            serde_json::to_vec_pretty(&Manifest {
                version: 1,
                min_app: env!("CARGO_PKG_VERSION").into(),
                files,
            })?,
        )?;
        Ok(())
    })
}

pub fn install(dir: &Path, root: &Path) -> Result<PathBuf> {
    plain_dir(dir)?;
    let manifest: Manifest =
        serde_json::from_slice(&read_simple(&dir.join("manifest.json"), 16384)?)?;
    if manifest.version != 1
        || semver::Version::parse(&manifest.min_app)?
            > semver::Version::parse(env!("CARGO_PKG_VERSION"))?
    {
        return Err("unsupported package version".into());
    }
    let mut total = 0u64;
    let mut seen = std::collections::HashSet::new();
    for f in &manifest.files {
        total = total.checked_add(f.length).ok_or("invalid length")?;
        if total > TOTAL_MAX || !seen.insert(f.path.as_str()) || f.sha256.len() != 64 {
            return Err("duplicate or oversized package entry".into());
        }
    }
    let module = seen.contains(MODULE);
    let mut top = vec!["layout.json", "preview.jpg", "assets", "manifest.json"];
    if module {
        top.push("modules");
        exact_entries(&dir.join("modules"), &["theme.mirx"])?;
    }
    exact_entries(dir, &top)?;
    let checked = |name: &str, limit: u64| -> Result<Vec<u8>> {
        let file = manifest
            .files
            .iter()
            .find(|f| f.path == name)
            .ok_or("missing entry")?;
        if file.length > limit {
            return Err("entry exceeds budget".into());
        }
        let data = read_simple(&dir.join(name), file.length)?;
        if file.length != data.len() as u64 || file.sha256 != digest(&data)? {
            return Err("package checksum mismatch".into());
        }
        Ok(data)
    };
    let mut theme = ThemeManifest::import_bundle_json(std::str::from_utf8(&checked(
        "layout.json",
        LAYOUT_MAX,
    )?)?)?;
    verify_preview(&checked("preview.jpg", PREVIEW_MAX)?, &theme)?;
    let asset = if let Some((path, kind)) = asset_name(&mut theme)? {
        let rel = asset_path(Path::new(path), kind)?;
        if *path != rel {
            return Err("invalid asset path".into());
        }
        exact_entries(&dir.join("assets"), &[rel.strip_prefix("assets/").unwrap()])?;
        Some(rel)
    } else {
        exact_entries(&dir.join("assets"), &[])?;
        None
    };
    if seen.len() != 2 + usize::from(asset.is_some()) + usize::from(module) {
        return Err("unexpected manifest entry".into());
    }
    let root = std::path::absolute(root)?;
    if root.try_exists()? {
        plain_dir(&root)?;
    }
    let dest = root.join(format!("{}.aigo", theme.id));
    let json = root.join(format!("{}.json", theme.id));
    if json.try_exists()? || dest.try_exists()? {
        return Err("theme already exists".into());
    }
    let module = if module {
        let bytes = checked(MODULE, MAX_MODULE_BYTES)?;
        validate_module(&bytes)?;
        Some(bytes)
    } else {
        None
    };
    stage(&dest, |tmp| {
        if let Some(bytes) = module {
            fs::create_dir(tmp.join("modules"))?;
            // A different module must not reuse an old saved selection.
            let filename = format!("{}.mirx", digest(&bytes)?);
            fs::write(tmp.join("modules").join(filename), bytes)?;
        }
        let mut preview = theme.clone();
        if let Some(rel) = asset {
            fs::create_dir(tmp.join("assets"))?;
            let staged = tmp.join(&rel);
            fs::write(&staged, checked(&rel, MAX)?)?;
            *asset_name(&mut theme)?.unwrap().0 = dest
                .join(&rel)
                .to_str()
                .ok_or("invalid installation path")?
                .to_owned();
            *asset_name(&mut preview)?.unwrap().0 =
                staged.to_str().ok_or("invalid staging path")?.to_owned();
        }
        RenderEngine::try_new(preview, vec![])?;
        theme.save_to_json_file(&tmp.join("layout.json"))?;
        Ok(())
    })?;
    Ok(dest.join("layout.json"))
}

/// Resolve the studio save on its file worker, before asking to overwrite.
/// Never turn a pending confirmation into a new package after deletion.
pub fn save_target(root: &Path, requested: &Path, id: &str, confirmed: bool) -> Result<PathBuf> {
    let flat = root.join(format!("{id}.json"));
    let package = root.join(format!("{id}.aigo"));
    let layout = package.join("layout.json");
    if requested != layout
        && (confirmed || requested != flat || flat.try_exists()? || !package.try_exists()?)
    {
        // Explicit file-dialog exports keep their chosen destination.
        return Ok(requested.to_owned());
    }
    plain_dir(&package)?;
    let bytes = read_simple(&layout, LAYOUT_MAX)?;
    if ThemeManifest::import_bundle_json(std::str::from_utf8(&bytes)?)?.id != id {
        return Err("package identity mismatch".into());
    }
    Ok(layout)
}

fn installed_module_name(name: &str) -> bool {
    name.strip_suffix(".mirx")
        .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub fn display_name(path: &Path) -> String {
    if let Some(modules) = path.parent().filter(|p| p.ends_with("modules")) {
        if let Some(package) = modules
            .parent()
            .filter(|p| p.extension().is_some_and(|ext| ext == "aigo"))
        {
            return format!(
                "{}.mirx",
                package.file_name().unwrap_or_default().to_string_lossy()
            );
        }
    }
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Discover an installed companion without executing it or reading its body.
pub fn companion(layout: &Path) -> Option<aigo_render::MirxThemeEntry> {
    let dir = layout.parent()?;
    if layout.file_name()? != "layout.json" || dir.extension()? != "aigo" {
        return None;
    }
    plain_dir(dir).ok()?;
    let modules = dir.join("modules");
    plain_dir(&modules).ok()?;
    let mut entries = fs::read_dir(modules).ok()?;
    let entry = entries.next()?.ok()?;
    if entries.next().is_some() || !installed_module_name(entry.file_name().to_str()?) {
        return None;
    }
    let meta = entry.metadata().ok()?;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 || meta.len() > MAX_MODULE_BYTES {
        return None;
    }
    Some(aigo_render::MirxThemeEntry {
        name: dir.file_name()?.to_str()?.to_owned(),
        path: entry.path(),
        size_bytes: meta.len(),
        modified: meta.modified().ok(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transfer_and_reject_tampering() {
        let base = std::env::temp_dir().join(format!("aigo-transfer-{}", std::process::id()));
        let dest = base.join("bundle");
        let library = base.join("library");
        let theme = aigo_render::preset_clean_clock();
        export(theme.clone(), &dest, None, Path::new(".")).unwrap();
        let path = install(&dest, &library).unwrap();
        assert_eq!(ThemeManifest::load_from_json_file(&path).unwrap(), theme);
        assert!(install(&dest, &library).is_err());
        fs::write(dest.join("preview.jpg"), b"broken").unwrap();
        assert!(install(&dest, &base.join("copy")).is_err());
        assert!(!base.join("copy").exists());
        fs::remove_file(&path).unwrap();
        fs::remove_dir(path.parent().unwrap()).unwrap();
        fs::remove_dir(library).unwrap();
        for name in ["manifest.json", "layout.json", "preview.jpg"] {
            fs::remove_file(dest.join(name)).unwrap();
        }
        fs::remove_dir(dest.join("assets")).unwrap();
        fs::remove_dir(dest).unwrap();
        fs::remove_dir(base).unwrap();
    }

    fn fixture(label: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "aigo-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&p).unwrap();
        p
    }

    fn replace_entry(dir: &Path, name: &str, bytes: &[u8]) {
        let path = dir.join("manifest.json");
        let mut manifest: Manifest = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let file = manifest.files.iter_mut().find(|f| f.path == name).unwrap();
        file.length = bytes.len() as u64;
        file.sha256 = digest(bytes).unwrap();
        fs::write(dir.join(name), bytes).unwrap();
        fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    }

    #[test]
    #[ignore = "Requires permission to create an NTFS hard link"]
    fn rejects_hard_linked_preview() {
        let base = fixture("hardlink");
        let dir = base.join("portable");
        let lib = base.join("library");
        export(aigo_render::preset_clean_clock(), &dir, None, &base).unwrap();
        let other = base.join("outside.jpg");
        fs::hard_link(dir.join("preview.jpg"), &other).unwrap();
        assert_eq!(
            install(&dir, &lib).unwrap_err().to_string(),
            "linked package file"
        );
        assert!(!lib.exists());
        fs::remove_file(other).unwrap();
        install(&dir, &lib).unwrap();
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn checked_invalid_input_and_failed_commit_leave_no_partial_install() {
        let base = fixture("rollback");
        let dir = base.join("bundle");
        let lib = base.join("library");
        fs::create_dir(&lib).unwrap();
        let old = lib.join("existing.json");
        fs::write(&old, b"untouched").unwrap();
        let mut theme = aigo_render::preset_clean_clock();
        theme.background = BackgroundSpec::Image {
            path: "source.png".into(),
            crop: Default::default(),
        };
        let png = base.join("source.png");
        image::RgbImage::from_pixel(24, 16, image::Rgb([16, 32, 48]))
            .save(&png)
            .unwrap();
        let module = base.join("working.mirx");
        fs::write(
            &module,
            aigo_render::build_demo_telemetry_mirx("portable").unwrap(),
        )
        .unwrap();
        export(theme.clone(), &dir, Some(&module), &base).unwrap();
        let reject = || {
            assert!(install(&dir, &lib).is_err());
            assert_eq!(fs::read(&old).unwrap(), b"untouched");
            assert_eq!(fs::read_dir(&lib).unwrap().count(), 1);
        };
        let manifest = dir.join("manifest.json");
        let original = fs::read(&manifest).unwrap();
        for case in 0..5 {
            let mut m: serde_json::Value = serde_json::from_slice(&original).unwrap();
            match case {
                0 => m["min_app"] = "9999.0.0".into(),
                1 => m["files"][0]["length"] = u64::MAX.into(),
                2 => m["files"][0]["path"] = "../source.png".into(),
                3 => m["files"][0]["path"] = "layout.json".into(),
                _ => m["files"][0]["length"] = (MAX + 1).into(),
            }
            fs::write(&manifest, serde_json::to_vec(&m).unwrap()).unwrap();
            reject();
        }
        fs::write(&manifest, original).unwrap();
        let extra = dir.join("assets/other.png");
        fs::write(&extra, b"unlisted").unwrap();
        reject();
        fs::remove_file(extra).unwrap();
        let asset = dir.join("assets/background.png");
        fs::remove_file(&asset).unwrap();
        reject();
        fs::copy(&png, &asset).unwrap();
        for (name, bad) in [
            ("preview.jpg", &b"fake JPEG"[..]),
            (MODULE, b"invalid"),
            ("assets/background.png", b"not PNG"),
        ] {
            let good = fs::read(dir.join(name)).unwrap();
            replace_entry(&dir, name, bad);
            reject();
            replace_entry(&dir, name, &good);
        }
        let small = aigo_render::encode_frame_jpeg(&[0; 24 * 16 * 3], 24, 16, 0, 85)
            .unwrap()
            .0;
        let good = fs::read(dir.join("preview.jpg")).unwrap();
        replace_entry(&dir, "preview.jpg", &small);
        reject();
        replace_entry(&dir, "preview.jpg", &good);
        let rel = dir.join("layout.json");
        let valid = fs::read(&rel).unwrap();
        for path in [
            "other/background.png",
            "C:/example.png",
            "assets/../source.png",
        ] {
            let mut layout: serde_json::Value = serde_json::from_slice(&valid).unwrap();
            layout["background"]["path"] = path.into();
            replace_entry(&dir, "layout.json", &serde_json::to_vec(&layout).unwrap());
            reject();
        }
        replace_entry(&dir, "layout.json", &valid);
        let conflict = lib.join(format!("{}.json", theme.id));
        fs::write(&conflict, b"keep").unwrap();
        assert!(install(&dir, &lib).is_err());
        assert_eq!(fs::read(&conflict).unwrap(), b"keep");
        fs::remove_file(conflict).unwrap();
        let dest = lib.join("race.aigo");
        assert!(stage(&dest, |tmp| {
            fs::write(tmp.join("layout.json"), b"pending")?;
            fs::create_dir(&dest)?;
            fs::write(dest.join("layout.json"), b"winner")?;
            Ok(())
        })
        .is_err());
        assert_eq!(fs::read(dest.join("layout.json")).unwrap(), b"winner");
        assert_eq!(fs::read_dir(&lib).unwrap().count(), 2);
        let installed = install(&dir, &lib).unwrap();
        let companion = companion(&installed).unwrap();
        assert_eq!(
            display_name(&companion.path),
            format!("{}.aigo.mirx", theme.id)
        );
        assert_eq!(fs::read(companion.path).unwrap(), fs::read(module).unwrap());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn portable_gif_plays_after_removing_both_source_and_bundle() {
        let base = fixture("relocated");
        let dir = base.join("bundle");
        let source = base.join("old.gif");
        {
            let mut enc = gif::Encoder::new(
                fs::File::create(&source).unwrap(),
                2,
                2,
                &[255, 0, 0, 0, 255, 0],
            )
            .unwrap();
            for i in [0, 1] {
                enc.write_frame(&gif::Frame {
                    width: 2,
                    height: 2,
                    delay: 10,
                    buffer: vec![i; 4].into(),
                    ..Default::default()
                })
                .unwrap();
            }
        }
        let mut theme = aigo_render::preset_clean_clock();
        theme.osd_enabled = false;
        theme.rotation = 90;
        theme.width = 96;
        theme.height = 64;
        theme.background = BackgroundSpec::Gif {
            path: "old.gif".into(),
            crop: Default::default(),
        };
        export(theme, &dir, None, &base).unwrap();
        for name in ["layout.json", "manifest.json"] {
            let text = fs::read_to_string(dir.join(name)).unwrap();
            assert!(
                !text.contains("old.gif")
                    && !text.contains(base.file_name().unwrap().to_str().unwrap())
            );
        }
        fs::remove_file(source).unwrap();
        let relocated = base.join("moved");
        fs::rename(dir, &relocated).unwrap();
        let path = install(&relocated, &base.join("new")).unwrap();
        fs::remove_dir_all(relocated).unwrap();
        let theme = ThemeManifest::load_from_json_file(&path).unwrap();
        let mut engine = RenderEngine::try_new(theme, vec![]).unwrap();
        let mut colors = std::collections::HashSet::new();
        let start = std::time::Instant::now();
        while colors.len() < 2 && start.elapsed() < std::time::Duration::from_secs(3) {
            let frame = engine
                .render_frame(&Default::default(), &[], Default::default())
                .unwrap();
            colors.insert(frame.rgb[..3].to_owned());
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        assert!(colors.contains(&vec![255, 0, 0]) && colors.contains(&vec![0, 255, 0]));
        drop(engine);
        fs::remove_dir_all(base).unwrap();
    }
}
