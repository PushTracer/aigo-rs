//! Optional external FFmpeg CLI detection and video frame extraction.
//! Degrades gracefully with a clear message when `ffmpeg` is not installed.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::gif_player::{AnimatedMedia, DecodedFrame};

/// Searches `PATH` for an installed `ffmpeg` executable.
pub fn detect_ffmpeg() -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    #[cfg(windows)]
    let exe_name = "ffmpeg.exe";
    #[cfg(not(windows))]
    let exe_name = "ffmpeg";

    for dir in std::env::split_paths(&paths) {
        if !dir.is_absolute() {
            continue;
        }
        let candidate = dir.join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Decodes up to `max_frames` RGB24 frames from a video file using external `ffmpeg`.
pub fn decode_video_frames_via_ffmpeg(
    path: &Path,
    target_w: u32,
    target_h: u32,
    fps: u32,
    max_frames: usize,
) -> Result<AnimatedMedia, String> {
    decode_cancellable(path, target_w, target_h, fps, max_frames, &|| false)
}

/// The fallback produces a bounded, pre-cropped clip. Cancellation is checked
/// before process creation and during both decode and pipe drain.
pub fn decode_cancellable(
    path: &Path,
    target_w: u32,
    target_h: u32,
    fps: u32,
    max_frames: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<AnimatedMedia, String> {
    if cancelled() {
        return Err("decode cancelled".into());
    }
    if !path.is_file() {
        return Err("not a local video file".into());
    }
    let ffmpeg = detect_ffmpeg().ok_or_else(|| {
        "FfmpegNotInstalled: ffmpeg.exe was not found on PATH. Install FFmpeg to decode MP4/video backgrounds.".to_string()
    })?;

    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let frame_len = usize::try_from(u64::from(target_w) * u64::from(target_h))
        .ok()
        .and_then(|n| n.checked_mul(3))
        .filter(|&n| n > 0 && n <= 64 * 1024 * 1024)
        .ok_or("invalid FFmpeg frame dimensions")?;
    let max_frames = max_frames.min(64 * 1024 * 1024 / frame_len);
    if max_frames == 0 {
        return Err("empty frame budget".into());
    }
    let vf = format!(
        "scale={target_w}:{target_h}:force_original_aspect_ratio=increase,crop={target_w}:{target_h},fps={}",
        fps.max(1)
    );

    let mut command = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    let mut child = command
        .arg("-v")
        .arg("error")
        .args(["-nostdin", "-protocol_whitelist", "file,pipe"])
        .arg("-i")
        .arg(&path)
        .arg("-vf")
        .arg(vf)
        .arg("-frames:v")
        .arg(max_frames.max(1).to_string())
        .arg("-f")
        .arg("rawvideo")
        .arg("-pix_fmt")
        .arg("rgb24")
        .arg("-")
        .stdout(Stdio::piped())
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to launch ffmpeg: {e}"))?;

    let delay_ms = (1000 / fps.max(1)).max(16);
    let mut stdout = child.stdout.take().expect("piped stdout");
    let reader = std::thread::spawn(move || {
        let mut frames = Vec::new();
        while frames.len() < max_frames {
            let mut buf = vec![0u8; frame_len];
            match stdout.read_exact(&mut buf) {
                Ok(()) => frames.push(DecodedFrame { rgb: buf, delay_ms }),
                Err(_) => break,
            }
        }
        frames
    });
    let start = std::time::Instant::now();
    loop {
        let error = if cancelled() {
            Some("decode cancelled")
        } else if start.elapsed().as_secs() >= 15 {
            Some("FFmpeg decode timeout")
        } else {
            match child.try_wait() {
                Ok(Some(_)) if reader.is_finished() => break,
                Err(_) => Some("FFmpeg wait failed"),
                _ => None,
            }
        };
        if let Some(reason) = error {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            return Err(reason.into());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let frames = reader.join().map_err(|_| "FFmpeg reader stopped")?;
    if !child.wait().map_err(|e| e.to_string())?.success() || frames.is_empty() {
        return Err(format!("ffmpeg decoded 0 frames from {}", path.display()));
    }

    Ok(AnimatedMedia {
        width: target_w,
        height: target_h,
        frames,
    })
}

#[test]
fn cancelled_decode_never_needs_an_executable() {
    assert_eq!(
        decode_cancellable(Path::new("absent.mp4"), 320, 320, 30, 100, &|| true).unwrap_err(),
        "decode cancelled"
    );
}
