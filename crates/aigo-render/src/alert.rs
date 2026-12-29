//! Global temperature stripe. Only fresh measurements count, never render ticks.
use aigo_telemetry::TelemetrySnapshot;
use std::time::{Duration, Instant};

// Allow three intervals even at the slowest supported rate (2 s).
const MAX_GAP: Duration = Duration::from_secs(6);

#[derive(Default)]
pub struct TemperatureAlert {
    limit: Option<u8>,
    last: Option<(u64, Instant)>,
    count: u8,
    state: Option<bool>,
}

impl TemperatureAlert {
    /// None while disabled or waiting for a valid sample.
    pub fn state(&self) -> Option<bool> {
        self.state
    }

    pub fn suspend(&mut self, timestamp_ms: u64) {
        self.count = 0;
        self.state = None;
        self.last = Some((timestamp_ms, Instant::now()));
    }

    pub fn sample(&mut self, s: &TelemetrySnapshot, threshold: Option<u8>) -> bool {
        self.sample_at(s, threshold, Instant::now())
    }
    fn sample_at(&mut self, s: &TelemetrySnapshot, threshold: Option<u8>, now: Instant) -> bool {
        if self.limit != threshold {
            self.limit = threshold;
            self.state = None;
            self.count = 0;
        }
        let Some(limit) = threshold else {
            self.last = None;
            return false;
        };
        if let Some((stamp, seen)) = self.last {
            if now.saturating_duration_since(seen) >= MAX_GAP
                || s.timestamp_ms < stamp
                || s.timestamp_ms.saturating_sub(stamp) >= MAX_GAP.as_millis() as u64
            {
                self.state = None;
                self.count = 0;
            }
            if s.timestamp_ms == stamp {
                return self.state == Some(true);
            }
        }
        self.last = Some((s.timestamp_ms, now));
        let Some(t) = [s.cpu_temp_c, s.gpu_temp_c]
            .into_iter()
            .flatten()
            .filter(|t| t.is_finite())
            .reduce(f32::max)
        else {
            self.count = 0;
            self.state = None;
            return false;
        };
        let mut active = self.state.unwrap_or(false);
        let crossing = if active {
            t <= f32::from(limit) - 3.
        } else {
            t >= f32::from(limit)
        };
        if crossing {
            self.count += 1;
            if self.count == 3 {
                active = !active;
                self.count = 0;
            }
        } else {
            self.count = 0;
        }
        self.state = Some(active);
        active
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn threshold_needs_three_distinct_samples_and_hysteresis() {
        let mut a = TemperatureAlert::default();
        let mut sample = |timestamp_ms, t| {
            a.sample(
                &TelemetrySnapshot {
                    timestamp_ms,
                    gpu_temp_c: t,
                    ..Default::default()
                },
                Some(80),
            )
        };
        for ts in [1, 1, 2, 2] {
            assert!(!sample(ts, Some(82.)));
        }
        for ts in 3..=6 {
            assert!(sample(ts, Some(if ts == 3 { 80. } else { 78. })));
        }
        assert!(sample(7, Some(77.)));
        assert!(sample(8, Some(76.)));
        assert!(!sample(9, Some(76.)));
        for ts in 10..=12 {
            sample(ts, Some(81.));
        }
        assert!(!sample(13, None));
    }
    #[test]
    fn toggling_or_changing_alert_does_not_reuse_old_samples() {
        let mut alert = TemperatureAlert::default();
        let mut sample = TelemetrySnapshot {
            cpu_temp_c: Some(85.),
            ..Default::default()
        };
        for t in 1..=3 {
            sample.timestamp_ms = t;
            assert_eq!(alert.sample(&sample, Some(80)), t == 3);
        }
        assert!(!alert.sample(&sample, None));
        assert!(!alert.sample(&sample, Some(80)));
        sample.timestamp_ms = 4;
        assert!(!alert.sample(&sample, Some(80)));
        sample.timestamp_ms = 5;
        assert!(!alert.sample(&sample, Some(81)));
    }

    #[test]
    fn stale_samples_reversed_time_and_resume_cannot_trigger_or_latch() {
        let mut a = TemperatureAlert::default();
        let start = Instant::now();
        let sample = |stamp| TelemetrySnapshot {
            timestamp_ms: stamp,
            cpu_temp_c: Some(f32::NAN),
            gpu_temp_c: Some(85.),
            ..Default::default()
        };
        for stamp in [1, 2, 1, 2, 8000, 8001] {
            assert!(!a.sample_at(&sample(stamp), Some(85), start));
        }
        assert!(a.sample_at(&sample(8002), Some(85), start));
        assert!(!a.sample_at(&sample(8002), Some(85), start + MAX_GAP));
        assert_eq!(a.state(), None);
        for stamp in [8002, 8003, 8004] {
            assert!(!a.sample_at(&sample(stamp), Some(85), start + MAX_GAP));
        }
        a.suspend(8004);
        for stamp in [8004, 8005, 8006, 8007] {
            assert_eq!(a.sample(&sample(stamp), Some(85)), stamp == 8007);
        }
        assert!(!a.sample(&sample(8008), None));
        assert_eq!(a.state(), None);
    }
}
