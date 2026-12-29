//! Timed Windows MF -> RGB markers -> JPEG -> mock HID. No real device discovery.
#[path = "../src/coordinator/pacing.rs"]
mod pacing;
use aigo_render::{preset_cyber_telemetry, RenderEngine};
use aigo_telemetry::{TelemetrySnapshot, TempUnit};
use aigo_transport::{DeviceClient, MockBackend};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

fn stats(mut values: Vec<f64>) -> String {
    values.sort_unstable_by(f64::total_cmp);
    format!(
        "{:.3}/{:.3}/{:.3}",
        values.iter().sum::<f64>() / values.len() as f64,
        values[(values.len() * 95).div_ceil(100) - 1],
        values.last().unwrap()
    )
}
fn main() {
    let mut args = std::env::args().skip(1);
    let file = std::path::absolute(args.next().expect("MP4 from tools/video_fixture.py")).unwrap();
    let seconds = args
        .next()
        .map_or(8, |v| v.parse::<u64>().unwrap())
        .clamp(2, 3600);
    let rates: Vec<u8> = args.map(|v| v.parse().unwrap()).collect();
    let mut timer = pacing::HighResTimer::new();
    timer.set_active(true);
    let (_tx, rx) = mpsc::channel::<()>();
    for fps in if rates.is_empty() {
        vec![10, 15, 20, 24, 30]
    } else {
        rates
    } {
        assert!((5..=30).contains(&fps));
        let backend = MockBackend::new();
        let client = DeviceClient::spawn_with_backend(backend.clone(), Default::default()).unwrap();
        client.wait_ready(Duration::from_secs(3)).unwrap();
        let mut engine = RenderEngine::try_new(preset_cyber_telemetry(), vec![]).unwrap();
        engine.set_osd_enabled(false);
        engine.set_video_fps(fps);
        aigo_media::LoopingVideoPlayer::prepare_thread().unwrap();
        let prepared = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    aigo_render::pipeline::PreparedMedia::load(
                        &file,
                        Default::default(),
                        (320, 320),
                    )
                })
                .join()
                .unwrap()
                .unwrap()
        });
        engine.apply_prepared_media(prepared).unwrap();
        assert!(engine.using_media_foundation(), "MF required");
        let mut previous = None;
        let (mut duplicates, mut wrong, mut max_error, mut loops) = (0, 0, 0, 0);
        let (mut decoded, mut rendered, mut queues, mut writes) = (vec![], vec![], vec![], vec![]);
        let (mut rgb, mut jpeg) = (vec![], vec![]);
        let snap = TelemetrySnapshot::default();
        let start = Instant::now();
        let count = seconds * u64::from(fps);
        let mut received = 0;
        let mut sent = 0;
        for i in 0..=count {
            let due = start + Duration::from_secs_f64(i as f64 / f64::from(fps));
            while let Some(left) = due.checked_duration_since(Instant::now()) {
                let _ = pacing::wait(&rx, left);
            }
            let status = client.status();
            if status.frames_sent > sent {
                sent = status.frames_sent;
                queues.push(status.last_queue_ms);
                writes.push(status.last_frame_ms);
            }
            {
                let mut st = backend.state.lock().unwrap();
                received += st.received_frames.len();
                st.received_frames.clear();
            }
            if i == count {
                break;
            }
            let frame = engine
                .render_reusing(&snap, &[], TempUnit::Celsius, rgb, jpeg)
                .unwrap();
            assert!(
                frame.mirx_fallback_notice.is_none(),
                "{:?}",
                frame.mirx_fallback_notice
            );
            decoded.push(frame.decode_ms);
            rendered.push(frame.render_ms);
            rgb = frame.rgb;
            let marker = (0..6).fold(0i64, |n, b| {
                n | (i64::from(rgb[(160 * 320 + 60 + 40 * b) * 3] > 128) << b)
            });
            assert!(marker < 60);
            if cfg!(debug_assertions) {
                eprintln!("index {i} marker {marker}");
            }
            duplicates += i32::from(previous == Some(marker));
            loops += i32::from(previous.is_some_and(|old| marker < old));
            previous = Some(marker);
            let expected = (i * 30 / u64::from(fps) % 60) as i64;
            let delta = (marker - expected).abs();
            wrong += i32::from(delta != 0);
            max_error = max_error.max(delta.min(60 - delta));
            jpeg = client.push_jpeg_recycling(frame.jpeg, (i / u64::from(fps) % 60) as u8);
        }
        let elapsed = start.elapsed().as_secs_f64();
        println!("fps={fps} elapsed={elapsed:.3} scheduled={count} sent={sent} received={received} dropped={} repeat={duplicates} loops={loops} off_grid={wrong} max_frame_error={max_error} mean/p95/max_ms decode={} render={} queue={} mock={}",client.status().frames_dropped,stats(decoded),stats(rendered),stats(queues),stats(writes));
        let dropped = client.status().frames_dropped;
        client.shutdown();
        assert_eq!(
            (sent, received as u64, dropped),
            (count, count, 0),
            "incomplete mock transport"
        );
        assert_eq!(
            (duplicates, wrong, max_error),
            (0, 0, 0),
            "video marker drift"
        );
    }
}
