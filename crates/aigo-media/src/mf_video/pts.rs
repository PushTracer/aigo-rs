//! Media Foundation timestamps are in 100 ns units. The origin never moves
//! on a normal loop, so seek and decoder latency do not accumulate.
#[derive(Default)]
pub(super) struct Timeline {
    first: Option<i64>,
    origin: i64,
    end: i64,
}

impl Timeline {
    pub(super) fn due(&self, elapsed: i64) -> bool {
        // Permit rounding of rational frame rates to whole MF ticks.
        elapsed.saturating_add(2) >= self.end
    }

    pub(super) fn observe(&mut self, timestamp: i64, duration: i64) {
        let first = *self.first.get_or_insert(timestamp);
        let start = self
            .origin
            .saturating_add(timestamp.saturating_sub(first).max(0));
        self.end = start.saturating_add(duration.max(1));
    }

    pub(super) fn rewind(&mut self) {
        self.origin = self.end;
        self.first = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeks_preserve_phase_and_last_frame_duration() {
        let mut clock = Timeline::default();
        for lap in 0..1000 {
            let start = lap * 1_000_000;
            assert!(clock.due(start));
            clock.observe(42_000, 333_333);
            assert!(!clock.due(start + 300_000));
            clock.observe(375_333, 666_667);
            assert!(!clock.due(start + 999_990));
            clock.rewind();
        }
    }
    #[test]
    fn mixed_output_rates_select_the_current_source_frame() {
        for fps in [10, 15, 20, 24, 30] {
            let mut clock = Timeline::default();
            let mut n = 0;
            for tick in 0..fps * 8 {
                let now = tick * 10_000_000 / fps + 15_000;
                while clock.due(now) {
                    if n != 0 && n % 60 == 0 {
                        clock.rewind()
                    }
                    let pts = n % 60 * 10_000_000 / 30;
                    clock.observe(pts, (n % 60 + 1) * 10_000_000 / 30 - pts);
                    n += 1;
                }
                assert_eq!(n - 1, tick * 30 / fps);
            }
        }
    }
}
