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
    let ffmpeg = detect_ffmpeg().ok_or_else(|| {
        "FfmpegNotInstalled: ffmpeg.exe was not found on PATH. Install FFmpeg to decode MP4/video backgrounds.".to_string()
    })?;

    let vf = format!(
        "scale={target_w}:{target_h}:force_original_aspect_ratio=increase,crop={target_w}:{target_h},fps={}",
        fps.max(1)
    );

    let mut child = Command::new(ffmpeg)
        .arg("-v")
        .arg("error")
        .arg("-i")
        .arg(path)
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
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to launch ffmpeg: {e}"))?;

    let frame_len = (target_w * target_h * 3) as usize;
    let delay_ms = (1000 / fps.max(1)).max(16);
    let mut frames = Vec::new();

    if let Some(mut stdout) = child.stdout.take() {
        while frames.len() < max_frames {
            let mut buf = vec![0u8; frame_len];
            match stdout.read_exact(&mut buf) {
                Ok(()) => frames.push(DecodedFrame { rgb: buf, delay_ms }),
                Err(_) => break,
            }
        }
    }

    let _ = child.wait();
    if frames.is_empty() {
        return Err(format!(
            "ffmpeg decoded 0 frames from {}",
            path.display()
        ));
    }

    Ok(AnimatedMedia {
        width: target_w,
        height: target_h,
        frames,
    })
}
