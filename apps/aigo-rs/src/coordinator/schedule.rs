//! Decide whether the next display tick needs new pixels. Hardware keepalive
//! still uses the theme cadence until physical display retention is measured.
use super::*;
use aigo_render::WidgetKind;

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
