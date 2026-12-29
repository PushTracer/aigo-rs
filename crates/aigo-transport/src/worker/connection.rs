//! Open and verify identity before sending a single handshake request.
use super::*;

pub(super) fn connect<B: DeviceBackend>(
    backend: &B,
    config: &ClientConfig,
    shared: &SharedState,
    settings: &mut [Option<ControlRequest>],
    next_seq: &mut u32,
    want_realtime: bool,
) -> Result<(Box<dyn DeviceSession>, ConnInfo, bool), TransportError> {
    shared.update_status(|s| {
        s.state = ConnectionState::Connecting;
        s.realtime_enabled = false;
    });

    let mut sess = backend.open(config.vid, config.pid).inspect_err(|_| {
        shared.update_status(|s| s.device_info = None);
    })?;
    let dev_info = sess.info().clone();
    if (dev_info.vid, dev_info.pid) != (config.vid, config.pid) {
        return Err(TransportError::SafetyBlocked(
            "unexpected session identity".into(),
        ));
    }
    shared.update_status(|s| {
        s.state = ConnectionState::Handshaking;
        s.device_info = Some(dev_info);
        s.last_error = None;
    });

    {
        let mut queued = shared.pending_settings.lock().unwrap();
        for (slot, pending) in settings.iter_mut().zip(queued.iter_mut()) {
            if let Some(value) = pending.take() {
                *slot = Some(value)
            }
        }
    }

    let (info, realtime) = perform_handshake(
        sess.as_mut(),
        config,
        next_seq,
        want_realtime,
        settings,
        shared,
    )?;
    Ok((sess, info, realtime))
}
