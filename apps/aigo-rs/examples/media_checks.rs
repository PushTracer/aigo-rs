//! Isolated offline checks for streamed GIFs and the optional FFmpeg fallback.
use aigo_media::{ffmpeg::decode_cancellable, gif_player::GifStream, CropSetting};
use std::{
    cell::Cell,
    path::Path,
    time::{Duration, Instant},
};

fn private_mib() -> f32 {
    let private = aigo_telemetry::read_process_memory_mb().1;
    assert!(private > 0.);
    private
}
fn gif_check(path: &Path) {
    let colors = [22, 47, 66, 184, 91, 76, 35, 175, 98, 235, 227, 19];
    {
        let file = std::fs::File::create_new(path).unwrap();
        let mut enc = gif::Encoder::new(file, 320, 320, &colors).unwrap();
        for i in 0..1000 {
            let mut data = vec![(i % 3) as u8; 320 * 320];
            for row in data.as_chunks_mut::<320>().0 {
                row[..32].fill(3);
            }
            enc.write_frame(&gif::Frame {
                width: 320,
                height: 320,
                delay: if i % 2 == 0 { 4 } else { 8 },
                buffer: data.into(),
                ..Default::default()
            })
            .unwrap();
        }
    }
    let baseline = private_mib();
    let mut stream = GifStream::open(path, 320, 320, Default::default()).unwrap();
    let mut peak = private_mib();
    stream.start_playback();
    let mut t = Instant::now() + Duration::from_millis(5);
    for i in 0..=2000 {
        if i == 500 {
            stream.set_crop(CropSetting {
                zoom: 2.,
                ..Default::default()
            });
        }
        if i == 1500 {
            stream.set_crop(Default::default());
        }
        let frame = stream.frame(t).unwrap();
        let n = i % 1000 % 3 * 3;
        assert_eq!(frame.len(), 320 * 320 * 3);
        assert_eq!(frame[480..483], colors[n..n + 3]);
        let left = if (500..1500).contains(&i) { n } else { 9 };
        assert_eq!(frame[..3], colors[left..left + 3]);
        peak = peak.max(private_mib());
        t += Duration::from_millis(if i % 2 == 0 { 40 } else { 80 });
    }
    println!("gif frames=1000 loops=2 private_before_mib={baseline:.2} sampled_peak_mib={peak:.2} final_mib={:.2}",private_mib());
    assert!(peak - baseline < 32.);
}
fn main() {
    let mut args = std::env::args_os().skip(1);
    let mp4 = args.next().expect("marker MP4");
    let gif = args.next().expect("new GIF path");
    gif_check(Path::new(&gif));
    let path = Path::new(&mp4);
    let polls = Cell::new(0);
    let start = Instant::now();
    let cancelled = decode_cancellable(path, 1024, 1024, 30, 60, &|| {
        polls.set(polls.get() + 1);
        polls.get() >= 3
    });
    assert_eq!(cancelled.unwrap_err(), "decode cancelled");
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_secs(5));
    let clip = decode_cancellable(path, 1024, 1024, 30, 60, &|| false).unwrap();
    assert_eq!(clip.frames.len(), 64 / 3);
    assert!(clip.frames.iter().all(|f| f.rgb.len() == 1024 * 1024 * 3));
    drop(clip);
    assert_eq!(
        decode_cancellable(path, 320, 320, 30, 4, &|| false)
            .unwrap()
            .frames
            .len(),
        4
    );
    println!(
        "ffmpeg cancellation_ms={:.2} capped_frames=21 retry_frames=4",
        elapsed.as_secs_f64() * 1000.
    );
}
