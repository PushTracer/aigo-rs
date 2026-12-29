//! Offline wait-only A/B benchmark. No telemetry, rendering or HID enumeration.
#[path = "../src/coordinator/pacing.rs"]
mod pacing;

use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::Threading::{GetCurrentThread, GetThreadTimes},
};

fn cpu_ticks() -> u64 {
    let [mut created, mut exit, mut kernel, mut user] = [FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    }; 4];
    // SAFETY: the current thread pseudo-handle and all four outputs are valid.
    assert_ne!(
        unsafe {
            GetThreadTimes(
                GetCurrentThread(),
                &mut created,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        },
        0
    );
    let ticks = |v: FILETIME| ((v.dwHighDateTime as u64) << 32) | u64::from(v.dwLowDateTime);
    ticks(kernel) + ticks(user)
}

fn run(legacy: bool, frames: u32) {
    let (_tx, rx) = mpsc::channel::<()>();
    let mut late = Vec::with_capacity(frames as usize);
    let period = Duration::from_secs_f64(1. / 30.);
    let before = cpu_ticks();
    let start = Instant::now();
    for frame in 1..=frames {
        let deadline = start + period * frame;
        while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
            if legacy {
                if rem > Duration::from_millis(3) {
                    let _ = rx.recv_timeout(
                        (rem - Duration::from_millis(2)).min(Duration::from_millis(25)),
                    );
                } else {
                    std::thread::yield_now();
                }
            } else {
                let _ = pacing::wait(&rx, rem);
            }
        }
        late.push(deadline.elapsed().as_micros());
    }
    let elapsed = start.elapsed().as_secs_f64();
    let cpu_ms = (cpu_ticks() - before) as f64 / 10_000.;
    late.sort_unstable();
    println!("legacy={legacy} n={frames} wall_s={elapsed:.3} thread_ms={cpu_ms:.2} one_core_pct={:.3} lateness_p95_us={} worst_us={}",cpu_ms/elapsed/10.,late[late.len()*95/100],late.last().unwrap());
}

fn main() {
    let mut timer = pacing::HighResTimer::new();
    timer.set_active(true);
    for i in 0..3 {
        run(i % 2 == 0, 300);
        run(i % 2 != 0, 300);
    }
}
