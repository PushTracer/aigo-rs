//! Exercise scene restoration with tools/video_fixture.py and a native MF decoder.
use aigo_render::{find_preset, pipeline::SceneBackup, preset_cyber_telemetry, RenderEngine};
use aigo_telemetry::{TelemetrySnapshot, TempUnit};
use std::time::{Duration, Instant};

fn marker(engine: &mut RenderEngine) -> i64 {
    let frame = engine
        .render_frame(&TelemetrySnapshot::default(), &[], TempUnit::Celsius)
        .unwrap();
    assert!(
        engine.using_media_foundation(),
        "native Media Foundation required"
    );
    let value = (0..6).fold(0i64, |n, b| {
        n | (i64::from(frame.rgb[(160 * 320 + 60 + 40 * b) * 3] > 128) << b)
    });
    assert!(value < 60);
    value
}

fn main() {
    let file = std::path::absolute(std::env::args().nth(1).expect("marker MP4")).unwrap();
    let mut base = preset_cyber_telemetry();
    base.osd_enabled = false;
    let mut engine = RenderEngine::try_new(base, vec![]).unwrap();
    engine
        .set_video_background(file.to_str().unwrap().to_owned(), Default::default())
        .unwrap();
    let mut saved = SceneBackup::default();
    let mut advance = 0;
    let mut max_jump = 0;
    for i in 0..12 {
        let start = marker(&mut engine);
        std::thread::sleep(Duration::from_millis(100));
        let t = Instant::now();
        let before = marker(&mut engine);
        let delta = (before - start).rem_euclid(60);
        assert!(
            (2..=6).contains(&delta),
            "unexpected playback advance {delta}"
        );
        advance += delta;
        let preset = find_preset(if i % 2 == 0 { "minimal" } else { "clock" }).unwrap();
        saved.apply(&mut engine, preset, None).unwrap();
        let overhead = t.elapsed();
        std::thread::sleep(Duration::from_millis(350));
        let t = Instant::now();
        assert!(saved.restore(&mut engine));
        let after = marker(&mut engine);
        let jump = (after - before).rem_euclid(60);
        let cost = overhead + t.elapsed();
        // Allow for candidate construction, rendering and frame rounding,
        // but never accept a jump across the 350 ms spent in the other scene.
        assert!(
            jump <= 4 && jump <= (cost.as_secs_f64() * 30.).ceil() as i64 + 1,
            "resume skipped frames {before} -> {after}"
        );
        max_jump = max_jump.max(jump);
    }
    println!("native_mf=true cycles=12 hold_ms=350 playback_advance={advance} max_resume_delta={max_jump}");
}
