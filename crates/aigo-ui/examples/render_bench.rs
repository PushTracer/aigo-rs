//! Offline release benchmark. Arguments: warm-up seconds, seconds per round, rounds.
use aigo_render::{preset_cyber_telemetry, RenderEngine};
use aigo_telemetry::{TelemetrySnapshot, TempUnit};
use std::time::{Duration, Instant};

fn main() {
    let mut args = std::env::args().skip(1).map(|v| v.parse::<u64>().unwrap());
    let warm = args.next().unwrap_or(30);
    let seconds = args.next().unwrap_or(300);
    let rounds = args.next().unwrap_or(3);
    assert!(seconds > 0);
    let history: Vec<_> = (0..60)
        .map(|i| TelemetrySnapshot {
            clock_hm: "12:30".into(),
            clock_hms: format!("12:30:{i:02}"),
            date_str: "2026-12-28".into(),
            cpu_usage_pct: (i * 7 % 100) as f32,
            cpu_temp_c: Some(45.0),
            gpu_temp_c: Some(56.0),
            gpu_usage_pct: Some(68.0),
            gpu_power_w: Some(135.0),
            mem_usage_pct: 52.0,
            ..Default::default()
        })
        .collect();
    let mut engines = [
        RenderEngine::new(preset_cyber_telemetry(), vec![]),
        RenderEngine::new(preset_cyber_telemetry(), vec![]),
    ];
    engines[1]
        .load_mirx_theme(
            std::env::args_os()
                .nth(4)
                .map(Into::into)
                .unwrap_or_else(|| {
                    concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../../themes/mirx/aigo_vm_telemetry.mirx"
                    )
                    .into()
                }),
        )
        .unwrap();
    let mut buffers = [(Vec::new(), Vec::new()), (Vec::new(), Vec::new())];
    for r in 0..=rounds {
        let mut samples = [vec![], vec![]];
        let mut stages = [[0.0; 2]; 2];
        let start = Instant::now();
        let mut i = 0;
        while start.elapsed() < Duration::from_secs(if r == 0 { warm } else { seconds }) {
            for (j, engine) in engines.iter_mut().enumerate() {
                let (rgb, jpeg) = std::mem::take(&mut buffers[j]);
                let t = Instant::now();
                let frame = engine
                    .render_reusing(&history[i % 60], &history, TempUnit::Celsius, rgb, jpeg)
                    .unwrap();
                samples[j].push(t.elapsed().as_nanos() as u64);
                stages[j][0] += frame.compose_ms;
                stages[j][1] += frame.encode_ms;
                assert_eq!(frame.mirx_fallback_notice, None);
                assert_eq!(frame.rgb.len(), 320 * 320 * 3);
                assert!(frame.jpeg.starts_with(&[255, 216]));
                if i == 0 {
                    let hash = frame
                        .jpeg
                        .iter()
                        .fold(0u64, |a, &b| a.wrapping_mul(31).wrapping_add(b as u64));
                    println!("round={r} scene={j} first_jpeg={hash:x}");
                }
                buffers[j] = std::hint::black_box((frame.rgb, frame.jpeg));
            }
            i += 1;
        }
        for ((scene, mut v), [compose, encode]) in
            ["json", "mirx"].into_iter().zip(samples).zip(stages)
        {
            if v.is_empty() {
                continue;
            }
            v.sort_unstable();
            let n = v.len();
            println!(
                "round={r} {scene} n={n} mean_us={} p50_us={} p95_us={} mean_compose_us={:.1} mean_encode_us={:.1}",
                v.iter().sum::<u64>() / n as u64 / 1000,
                v[n / 2] / 1000,
                v[n * 95 / 100] / 1000,compose*1000./n as f64,encode*1000./n as f64
            );
        }
    }
}
