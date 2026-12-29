use super::*;
pub(super) fn perform_handshake(
    sess: &mut dyn DeviceSession,
    config: &ClientConfig,
    next_seq: &mut u32,
    restore_realtime: bool,
    settings: &[Option<ControlRequest>],
    shared: &SharedState,
) -> Result<(ConnInfo, bool), TransportError> {
    let conn_req = ControlRequest::conn(take_sequence(next_seq), now_ms());
    let conn_resp = exchange_control(sess, &conn_req, config)?;
    let conn_info = conn_resp
        .parse_conn_info()
        .map_err(|e| TransportError::Io(format!("invalid ConnInfo JSON: {e}")))?;

    let gate = *shared.power();
    if !gate.paused || gate.resume_on_reconnect {
        let power_req = ControlRequest::power_resume(take_sequence(next_seq), now_ms());
        exchange_control(sess, &power_req, config)?;
        shared.confirm_resume(gate.epoch);
    } else {
        let off = ControlRequest::realtime_display(take_sequence(next_seq), now_ms(), false);
        exchange_control(sess, &off, config)?;
        // A manual power-off does not change the user's sleep-display preference.
        if let Some(keep_on) = gate.sleep_policy.or(config.initial_display_in_sleep) {
            let sleep =
                ControlRequest::display_in_sleep(take_sequence(next_seq), now_ms(), keep_on);
            exchange_control(sess, &sleep, config)?;
        }
        if gate.sleep_policy != Some(true) {
            let power = ControlRequest::power_suspend(take_sequence(next_seq), now_ms());
            exchange_control(sess, &power, config)?;
        }
    }

    let hb_req = ControlRequest::heartbeat(take_sequence(next_seq), now_ms());
    exchange_control(sess, &hb_req, config)?;

    if let Some(en) = config
        .initial_display_in_sleep
        .filter(|_| !shared.power().paused)
    {
        let sleep_req = ControlRequest::display_in_sleep(take_sequence(next_seq), now_ms(), en);
        exchange_control(sess, &sleep_req, config)?;
    }

    for req in settings.iter().flatten() {
        let mut tmo_req = req.clone();
        tmo_req.seq_number = take_sequence(next_seq);
        tmo_req.date_ms = now_ms();
        exchange_control(sess, &tmo_req, config)?;
    }

    let rt_on = restore_realtime && !shared.power().paused;
    if rt_on {
        let rt_req = ControlRequest::realtime_display(take_sequence(next_seq), now_ms(), true);
        exchange_control(sess, &rt_req, config)?;
    }
    Ok((conn_info, rt_on))
}

pub(super) fn take_sequence(next: &mut u32) -> u32 {
    let seq = *next;
    *next = seq.wrapping_add(1).max(1);
    seq
}

pub(super) fn exchange_control(
    sess: &mut dyn DeviceSession,
    req: &ControlRequest,
    config: &ClientConfig,
) -> Result<ControlResponse, TransportError> {
    let deadline = Instant::now() + config.write_timeout + config.control_timeout;
    exchange_until(sess, req, config, deadline)
}

pub(super) fn exchange_until(
    sess: &mut dyn DeviceSession,
    req: &ControlRequest,
    config: &ClientConfig,
    deadline: Instant,
) -> Result<ControlResponse, TransportError> {
    let tx = req.to_hid_payload()?;
    let budget = deadline.saturating_duration_since(Instant::now());
    if budget.is_zero() {
        return Err(TransportError::Timeout("expired before write".into()));
    }
    sess.write_payload(&tx, budget.min(config.write_timeout))?;
    let end = deadline.min(Instant::now() + config.control_timeout);
    let timeout = || {
        TransportError::Timeout(format!(
            "no matching ACK for {}, device state unknown",
            req.command.as_str()
        ))
    };
    loop {
        let remaining = end.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(timeout());
        }
        let rx = sess.read_payload(remaining)?.ok_or_else(timeout)?;
        let resp = ControlResponse::parse(&decode_message_frame(&rx)?)?;
        if resp.ack_number != Some(req.seq_number.wrapping_add(1)) {
            continue;
        }
        if resp.status_code != 200 {
            return Err(TransportError::Io(format!(
                "device rejected {} with status {}",
                req.command.as_str(),
                resp.status_code
            )));
        }
        return Ok(resp);
    }
}
