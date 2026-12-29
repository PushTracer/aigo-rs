//! Decide whether the next display tick needs new pixels. Hardware keepalive
//! still uses the theme cadence until physical display retention is measured.
use super::*;
use aigo_render::WidgetKind;

#[derive(Default)]
pub(super) struct Alert {
    limit: Option<u8>,
    last: Option<u64>,
    count: u8,
    active: bool,
}

impl Alert {
    pub(super) fn sample(&mut self, s: &TelemetrySnapshot, threshold: Option<u8>) -> bool {
        if self.limit != threshold {
            *self = Self {
                limit: threshold,
                ..Self::default()
            };
        }
        let Some(limit) = threshold else { return false };
        if self.last == Some(s.timestamp_ms) {
            return self.active;
        }
        self.last = Some(s.timestamp_ms);
        let hottest = [s.cpu_temp_c, s.gpu_temp_c]
            .into_iter()
            .flatten()
            .filter(|t| t.is_finite())
            .reduce(f32::max);
        let Some(t) = hottest else {
            self.count = 0;
            self.active = false;
            return false;
        };
        let target = if self.active {
            t > limit as f32 - 3.
        } else {
            t >= limit as f32
        };
        if target == self.active {
            self.count = 0;
        } else {
            self.count += 1;
            if self.count >= 3 {
                self.active = target;
                self.count = 0;
            }
        }
        self.active
    }
}

#[derive(PartialEq, Debug)]
pub(super) enum Stamp {
    Still,
    Clock(String, String),
    Sample(u64),
}
pub(super) fn stamp(engine: &RenderEngine, s: &TelemetrySnapshot) -> Option<Stamp> {
    if engine.is_capturing()
        || engine.is_playing_video()
        || engine.mirx_manager().active().is_some()
    {
        return None;
    }
    let mask = engine.required_telemetry_mask();
    if mask.is_empty() {
        return Some(Stamp::Still);
    }
    if mask != TelemetryMask::CLOCK {
        return Some(Stamp::Sample(s.timestamp_ms));
    }
    let seconds = engine
        .active_theme()
        .widgets
        .iter()
        .filter(|w| w.visible)
        .any(|w| match &w.kind {
            WidgetKind::Clock { show_seconds, .. } => *show_seconds || w.options.variant != 0,
            WidgetKind::Metric { key, .. } => key == "clock_hms",
            _ => false,
        });
    Some(Stamp::Clock(
        s.date_str.clone(),
        if seconds {
            s.clock_hms.clone()
        } else {
            s.clock_hm.clone()
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn threshold_needs_three_distinct_samples_and_hysteresis() {
        let mut a = Alert::default();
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
    fn clock_and_static_skip_unchanged_pixels() {
        let mut theme = preset_cyber_telemetry();
        theme.widgets.truncate(1);
        theme.widgets[0].kind = WidgetKind::Clock {
            show_seconds: false,
            font_size: 18,
            color: [255; 3],
        };
        let mut e = RenderEngine::try_new(theme.clone(), vec![]).unwrap();
        let mut s = TelemetrySnapshot {
            clock_hm: "10:23".into(),
            clock_hms: "10:23:00".into(),
            ..Default::default()
        };
        let a = stamp(&e, &s);
        s.timestamp_ms += 1000;
        s.clock_hms = "10:23:01".into();
        assert_eq!(stamp(&e, &s), a);
        s.clock_hm = "09:00".into();
        assert_ne!(stamp(&e, &s), a);
        theme.osd_enabled = false;
        e.apply_theme(theme).unwrap();
        assert_eq!(stamp(&e, &s), Some(Stamp::Still));
    }
}

#[test]
fn toggling_or_changing_alert_does_not_reuse_old_samples() {
    let mut alert = Alert::default();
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
