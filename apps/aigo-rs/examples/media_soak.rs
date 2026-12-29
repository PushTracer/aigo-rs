//! Offline mixed-media soak. No desktop coordinator, network, or physical HID.
#[path = "../src/coordinator/pacing.rs"]
mod pacing;
use aigo_render::{pipeline::PreparedMedia, preset_clean_clock, RenderEngine};
use aigo_transport::{DeviceClient, MockBackend};
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::*,
        Threading::{GetCurrentProcess, GetProcessHandleCount},
    },
};

fn resources() -> (u32, u32) {
    // SAFETY: snapshot handle is closed here. Read only the thread owner ID
    // and count threads belonging to this benchmark process.
    unsafe {
        let mut handles = 0;
        assert_ne!(GetProcessHandleCount(GetCurrentProcess(), &mut handles), 0);
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        assert_ne!(snapshot, INVALID_HANDLE_VALUE);
        let mut item: THREADENTRY32 = std::mem::zeroed();
        item.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        let mut ok = Thread32First(snapshot, &mut item);
        let mut threads = 0;
        while ok != 0 {
            threads += u32::from(item.th32OwnerProcessID == std::process::id());
            item.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
            ok = Thread32Next(snapshot, &mut item);
        }
        CloseHandle(snapshot);
        assert!(threads > 0);
        (handles, threads)
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let video = std::path::absolute(args.next().expect("video_fixture.py MP4")).unwrap();
    let seconds = args
        .next()
        .map_or(120, |s| s.parse::<u64>().unwrap())
        .clamp(4, 86400);
    let folder = std::env::temp_dir().join(format!("aigo-soak-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let gif = folder.join("loop.gif");
    aigo_media::encode_gif_recording(
        &[
            [12, 50, 80].repeat(320 * 320),
            [44, 170, 199].repeat(320 * 320),
        ],
        320,
        320,
        5,
        &gif,
    )
    .unwrap();
    let module =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes/mirx/aigo_vm_telemetry.mirx");
    let mut timer = pacing::HighResTimer::new();
    timer.set_active(true);
    let (_tx, rx) = mpsc::channel::<()>();
    let mock = MockBackend::new();
    let client = DeviceClient::spawn_with_backend(mock.clone(), Default::default()).unwrap();
    client.wait_ready(Duration::from_secs(3)).unwrap();
    aigo_media::LoopingVideoPlayer::prepare_thread().unwrap();
    let mut engine = RenderEngine::try_new(preset_clean_clock(), vec![]).unwrap();
    engine.set_video_fps(30);
    let snap = Default::default();
    let (mut rgb, mut jpeg) = (Vec::new(), Vec::new());
    let start = Instant::now();
    let mut stage = None;
    let mut tick = 0u64;
    let mut submitted = 0u64;
    let mut next_report = 0;
    println!("second,rss_mib,private_mib,handles,threads,submitted,sent,dropped,outstanding,last_queue_ms,skipped_ticks");
    loop {
        let elapsed = start.elapsed();
        let t = elapsed.as_secs();
        mock.state.lock().unwrap().received_frames.clear();
        if t >= next_report || t >= seconds {
            let status = client.status();
            let (rss, private) = aigo_telemetry::read_process_memory_mb();
            let (handles, threads) = resources();
            println!(
                "{t},{rss:.2},{private:.2},{handles},{threads},{submitted},{},{},{},{:.3},{}",
                status.frames_sent,
                status.frames_dropped,
                submitted.saturating_sub(status.frames_sent + status.frames_dropped),
                status.last_queue_ms,
                tick - submitted
            );
            next_report = t + 60;
        }
        if t >= seconds {
            break;
        }
        let mode = t / 5 % 4;
        if stage != Some(mode) {
            match mode {
                0 | 1 => {
                    let path = if mode == 0 { &video } else { &gif };
                    let prepared = std::thread::scope(|s| {
                        s.spawn(|| PreparedMedia::load(path, Default::default(), (320, 320)))
                            .join()
                            .unwrap()
                            .unwrap()
                    });
                    engine.apply_prepared_media(prepared).unwrap();
                    if mode == 0 {
                        assert!(engine.using_media_foundation());
                    }
                }
                2 => engine.apply_theme(preset_clean_clock()).unwrap(),
                _ => engine.load_mirx_theme(module.clone()).unwrap(),
            }
            stage = Some(mode);
        }
        let frame = engine
            .render_reusing(&snap, &[], Default::default(), rgb, jpeg)
            .unwrap();
        assert!(
            frame.mirx_fallback_notice.is_none(),
            "{:?}",
            frame.mirx_fallback_notice
        );
        rgb = frame.rgb;
        jpeg = client.push_jpeg_recycling(frame.jpeg, (t % 60) as u8);
        submitted += 1;
        tick = (tick + 1).max((start.elapsed().as_secs_f64() * 30.).ceil() as u64);
        let due = start + Duration::from_secs_f64(tick as f64 / 30.);
        while let Some(rem) = due.checked_duration_since(Instant::now()) {
            let _ = pacing::wait(&rx, rem);
        }
    }
    client.shutdown();
    drop(engine);
    std::fs::remove_file(gif).unwrap();
    std::fs::remove_dir(folder).unwrap();
}
