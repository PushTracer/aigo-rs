//! Sibling temporary files keep replacements on one volume. One writer per destination.
use std::{
    fs,
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

pub fn replace(path: &Path, data: &[u8]) -> io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    // A previous process can leave a temporary file and Windows can reuse
    // its PID. Never truncate or delete that file. Reserve a different name.
    let (tmp, mut file) = (0..32)
        .find_map(|_| {
            let tmp = path.with_file_name(format!(
                ".aigo-{}-{}.tmp",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)
            {
                Ok(file) => Some(Ok((tmp, file))),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
                Err(e) => Some(Err(e)),
            }
        })
        .unwrap_or_else(|| {
            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "temporary file names unavailable",
            ))
        })?;
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn save_json(
    path: &Path,
    json: &str,
    validate: impl Fn(&str) -> Result<(), String>,
) -> Result<(), String> {
    save_checked(path, json.as_bytes(), |data| {
        validate(std::str::from_utf8(data).map_err(|e| e.to_string())?)
    })
}

/// Byte-level validation allows disposable caches to preserve and replace
/// malformed UTF-8. Configurations and user documents still require valid JSON.
pub fn save_checked(
    path: &Path,
    json: &[u8],
    validate: impl Fn(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    validate(json)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    match fs::read(path) {
        Ok(old) => {
            validate(&old)?;
            if old == json {
                return Ok(());
            }
            let mut backup = path.as_os_str().to_owned();
            backup.push(".bak");
            replace(Path::new(&backup), &old).map_err(|e| e.to_string())?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.to_string()),
    }
    replace(path, json).map_err(|e| e.to_string())
}

#[test]
fn invalid_old_data_is_not_replaced() {
    let dir = std::env::temp_dir().join(format!("aigo-save-{}", std::process::id()));
    let path = dir.join("index.json");
    let validate = |s: &str| {
        serde_json::from_str::<u32>(s)
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    save_json(&path, "1", validate).unwrap();
    save_json(&path, "2", validate).unwrap();
    assert_eq!(fs::read_to_string(dir.join("index.json.bak")).unwrap(), "1");
    fs::write(&path, "bad").unwrap();
    assert!(save_json(&path, "3", validate).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "bad");
    fs::remove_file(path).unwrap();
    fs::remove_file(dir.join("index.json.bak")).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn failed_backup_or_locked_destination_preserves_old_data() {
    let dir = std::env::temp_dir().join(format!("aigo-save-errors-{}", std::process::id()));
    let path = dir.join("settings.json");
    let backup = dir.join("settings.json.bak");
    fs::create_dir_all(&backup).unwrap();
    fs::write(&path, b"{}").unwrap();
    let write = || save_json(&path, r#"{"n":1}"#, |_| Ok(()));
    assert!(write().is_err());
    assert_eq!(fs::read(&path).unwrap(), b"{}");
    fs::remove_dir(&backup).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert!(write().is_err());
        assert_eq!(fs::read(&backup).unwrap(), b"{}");
        assert_eq!(fs::read(&path).unwrap(), b"{}");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    }
    write().unwrap();
    assert_eq!(fs::read(&backup).unwrap(), b"{}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn interrupted_temp_write_does_not_replace_or_block_existing_data() {
    let dir = std::env::temp_dir().join(format!("aigo-interrupted-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("config.json");
    let check = |s: &str| {
        serde_json::from_str::<u32>(s)
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    fs::write(&path, "7").unwrap();
    for i in 0..8 {
        fs::write(
            dir.join(format!(".aigo-{}-{i}.tmp", std::process::id())),
            "partial",
        )
        .unwrap();
    }
    save_json(&path, "8", check).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "8");
    assert_eq!(
        fs::read_to_string(dir.join("config.json.bak")).unwrap(),
        "7"
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 10);
    fs::remove_dir_all(dir).unwrap();
}
