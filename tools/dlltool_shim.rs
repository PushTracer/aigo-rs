//! Minimal zero-dependency `dlltool.exe` shim forwarding `rustc`'s `raw-dylib`
//! import-library generation to Rust's bundled `lld-link.exe /lib`.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::{exit, Command};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut def_path: Option<String> = None;
    let mut out_path: Option<String> = None;
    let mut dll_name: Option<String> = None;
    let mut machine = "x64".to_string();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-d" | "--input-def" if i + 1 < args.len() => {
                def_path = Some(args[i + 1].clone());
                i += 2;
            }
            "-l" | "--output-lib" if i + 1 < args.len() => {
                out_path = Some(args[i + 1].clone());
                i += 2;
            }
            "-D" | "--dllname" if i + 1 < args.len() => {
                dll_name = Some(args[i + 1].clone());
                i += 2;
            }
            "-m" | "--machine" if i + 1 < args.len() => {
                machine = match args[i + 1].as_str() {
                    "i386:x86-64" | "x86_64" | "x64" => "x64".to_string(),
                    "i386" | "x86" => "x86".to_string(),
                    "arm64" | "aarch64" => "arm64".to_string(),
                    other => other.to_string(),
                };
                i += 2;
            }
            "-f" | "--as-flags" | "--temp-prefix" | "-t" if i + 1 < args.len() => {
                i += 2;
            }
            _ => {
                i += 1;
            }
        }
    }

    let (Some(def), Some(out)) = (def_path, out_path) else {
        eprintln!("dlltool_shim: missing -d <def> or -l <out>; args={args:?}");
        exit(2);
    };

    let lld_link = find_lld_link().unwrap_or_else(|| {
        eprintln!("dlltool_shim: could not locate bundled lld-link.exe");
        exit(3);
    });

    // If -D <dll_name> is passed and the .def file lacks a LIBRARY header, prepend it.
    let mut temp_def: Option<PathBuf> = None;
    let effective_def = if let Some(ref name) = dll_name {
        let content = fs::read_to_string(&def).unwrap_or_else(|e| {
            eprintln!("dlltool_shim: failed to read def '{def}': {e}");
            exit(4);
        });
        let has_library = content
            .lines()
            .any(|l| l.trim_start().to_ascii_uppercase().starts_with("LIBRARY "));
        if has_library {
            def.clone()
        } else {
            let tmp = PathBuf::from(format!("{out}.shim.def"));
            let patched = format!("LIBRARY \"{name}\"\n{content}");
            fs::write(&tmp, patched).unwrap_or_else(|e| {
                eprintln!("dlltool_shim: failed to write temp def: {e}");
                exit(5);
            });
            temp_def = Some(tmp.clone());
            tmp.to_string_lossy().into_owned()
        }
    } else {
        def.clone()
    };

    let status = Command::new(&lld_link)
        .arg("/lib")
        .arg(format!("/machine:{machine}"))
        .arg(format!("/def:{effective_def}"))
        .arg(format!("/out:{out}"))
        .status();

    if let Some(tmp) = temp_def {
        let _ = fs::remove_file(tmp);
    }

    match status {
        Ok(s) => exit(s.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("dlltool_shim: failed to invoke {}: {e}", lld_link.display());
            exit(6);
        }
    }
}

fn find_lld_link() -> Option<PathBuf> {
    if let Ok(output) = Command::new("rustc").args(["--print", "sysroot"]).output() {
        if output.status.success() {
            let sysroot = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let candidate = PathBuf::from(sysroot)
                .join("lib")
                .join("rustlib")
                .join("x86_64-pc-windows-gnu")
                .join("bin")
                .join("gcc-ld")
                .join("lld-link.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    if let Ok(rustup_home) = env::var("RUSTUP_HOME") {
        let tc_dir = PathBuf::from(rustup_home).join("toolchains");
        if let Ok(entries) = fs::read_dir(tc_dir) {
            for entry in entries.flatten() {
                let candidate = entry
                    .path()
                    .join("lib")
                    .join("rustlib")
                    .join("x86_64-pc-windows-gnu")
                    .join("bin")
                    .join("gcc-ld")
                    .join("lld-link.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    None
}
