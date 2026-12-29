//! Portable JSON theme directories. The manifest names never become arbitrary write paths.
use aigo_media::MediaKind;
use aigo_render::{BackgroundSpec, RenderEngine, ThemeManifest};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use windows_sys::Win32::Security::Cryptography::{CryptHashCertificate2, BCRYPT_SHA256_ALGORITHM};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MAX: u64 = 128 * 1024 * 1024;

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
    let meta = fs::symlink_metadata(path)?;
    if meta.file_attributes() & 0x400 != 0 || !meta.is_file() || meta.len() > max {
        return Err("invalid package file".into());
    }
    let mut bytes = vec![];
    fs::File::open(path)?
        .take(max + 1)
        .read_to_end(&mut bytes)?;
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
    let tmp = parent.join(format!(
        ".aigo-package-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&tmp)?;
    let result = action(&tmp).and_then(|()| {
        fs::rename(&tmp, dest)?;
        Ok(())
    });
    if result.is_err() {
        // Only clean files we created, never recursively remove untrusted directories.
        if let Ok(entries) = fs::read_dir(tmp.join("assets")) {
            for e in entries.flatten() {
                if e.file_name().to_string_lossy().starts_with("background.") {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
        let _ = fs::remove_dir(tmp.join("assets"));
        for f in ["layout.json", "preview.jpg", "manifest.json"] {
            let _ = fs::remove_file(tmp.join(f));
        }
        let _ = fs::remove_dir(tmp);
    }
    result
}

pub fn export(mut theme: ThemeManifest, dest: &Path) -> Result<()> {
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
            put(&rel, &read_simple(Path::new(path), MAX)?)?;
            *path = rel;
        }
        put("layout.json", theme.export_bundle_json()?.as_bytes())?;
        let mut preview = theme.clone();
        if let Some((path, _)) = asset_name(&mut preview)? {
            *path = tmp.join(&*path).to_string_lossy().into_owned();
        }
        let frame = RenderEngine::try_new(preview, vec![])?.render_frame(
            &Default::default(),
            &[],
            Default::default(),
        )?;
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
    for path in [dir.to_owned(), dir.join("assets")] {
        let m = fs::symlink_metadata(path)?;
        if !m.is_dir() || m.file_attributes() & 0x400 != 0 {
            return Err("links are forbidden".into());
        }
    }
    let manifest: Manifest =
        serde_json::from_slice(&read_simple(&dir.join("manifest.json"), 16384)?)?;
    if manifest.version != 1
        || semver::Version::parse(&manifest.min_app)?
            > semver::Version::parse(env!("CARGO_PKG_VERSION"))?
    {
        return Err("unsupported package version".into());
    }
    let checked = |name: &str, limit: u64| -> Result<Vec<u8>> {
        let file = manifest
            .files
            .iter()
            .find(|f| f.path == name)
            .ok_or("missing entry")?;
        let data = read_simple(&dir.join(name), limit)?;
        if file.length != data.len() as u64 || file.sha256 != digest(&data)? {
            return Err("package checksum mismatch".into());
        }
        Ok(data)
    };
    let mut theme = ThemeManifest::import_bundle_json(std::str::from_utf8(&checked(
        "layout.json",
        2_097_152,
    )?)?)?;
    checked("preview.jpg", 4_194_304)?;
    let dest = root.join(format!("{}.aigo", theme.id));
    stage(&dest, |tmp| {
        let mut preview = theme.clone();
        let count = if let Some((path, kind)) = asset_name(&mut preview)? {
            if *path != asset_path(Path::new(path), kind)? {
                return Err("invalid asset path".into());
            }
            fs::create_dir(tmp.join("assets"))?;
            let staged = tmp.join(&*path);
            fs::write(&staged, checked(path, MAX)?)?;
            let (target, _) = asset_name(&mut theme)?.unwrap();
            *target = dest.join(&*target).to_string_lossy().into_owned();
            *path = staged.to_string_lossy().into_owned();
            3
        } else {
            2
        };
        if manifest.files.len() != count {
            return Err("duplicate or unsupported entries".into());
        }
        RenderEngine::try_new(preview, vec![])?;
        theme.save_to_json_file(&tmp.join("layout.json"))?;
        Ok(())
    })?;
    Ok(dest.join("layout.json"))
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
        export(theme.clone(), &dest).unwrap();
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
}
