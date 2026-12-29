//! Single-slot drop-oldest frame buffer preventing queue buildup during streaming.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

/// Encoded image frame waiting to be sent over `DataFrameTLV`.
#[derive(Debug, Clone)]
pub struct FramePayload {
    pub jpeg: Vec<u8>,
    pub seq_sec: u8,
    pub media_type: u8,
}

/// Lock-light single-slot container that always keeps the newest frame and drops stale ones.
#[derive(Default)]
pub struct LatestFrameSlot {
    slot: Mutex<Option<(Instant, FramePayload)>>,
    pushed_total: AtomicU64,
    dropped_total: AtomicU64,
}

impl LatestFrameSlot {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces any unconsumed frame with `frame`.
    /// Returns `true` if an older frame was dropped.
    pub fn push(&self, frame: FramePayload) -> bool {
        self.pushed_total.fetch_add(1, Ordering::Relaxed);
        let mut guard = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        let dropped = guard.replace((Instant::now(), frame)).is_some();
        if dropped {
            self.dropped_total.fetch_add(1, Ordering::Relaxed);
        }
        dropped
    }

    /// Takes the newest pending frame if available.
    pub fn take(&self) -> Option<FramePayload> {
        self.take_timed().map(|(_, f)| f)
    }

    pub(crate) fn take_timed(&self) -> Option<(Instant, FramePayload)> {
        let mut guard = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        guard.take()
    }

    /// Returns `(pushed_total, dropped_total)`.
    pub fn stats(&self) -> (u64, u64) {
        (
            self.pushed_total.load(Ordering::Relaxed),
            self.dropped_total.load(Ordering::Relaxed),
        )
    }

    /// Returns `true` if no frame is currently queued.
    pub fn is_empty(&self) -> bool {
        self.slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_none()
    }
}
