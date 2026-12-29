//! One owner serializes control, heartbeat and latest-frame work.
use super::*;

pub(super) fn run_worker<B: DeviceBackend>(
    backend: B,
    mut config: ClientConfig,
    shared: Arc<SharedState>,
) {
    let mut session: Option<Box<dyn DeviceSession>> = None;
    let mut next_seq: u32 = 1;
    let mut settings = [
        config
            .initial_timeout_secs
            .map(|v| ControlRequest::timeout(0, 0, v)),
        config
            .initial_brightness
            .map(|v| ControlRequest::brightness(0, 0, v)),
        config
            .initial_rotation
            .and_then(|v| ControlRequest::rotate(0, 0, v).ok()),
    ];
    let mut last_heartbeat = Instant::now();
    let mut realtime_enabled = false;
    let mut want_realtime = false;
    let mut ever_connected = false;
    let mut reconnect_count: u64 = 0;

    while !shared.shutdown.load(Ordering::Relaxed) {
        // Phase A: Connect & Handshake when disconnected.
        if session.is_none() {
            realtime_enabled = false;
            match connection::connect(
                &backend,
                &config,
                &shared,
                &mut settings,
                &mut next_seq,
                want_realtime,
            ) {
                Ok((sess, conn_info, rt_on)) => {
                    if ever_connected {
                        reconnect_count += 1;
                    }
                    ever_connected = true;
                    realtime_enabled = rt_on;
                    last_heartbeat = Instant::now();
                    session = Some(sess);
                    shared.update_status(|s| {
                        s.state = if rt_on {
                            ConnectionState::Streaming
                        } else {
                            ConnectionState::Ready
                        };
                        s.conn_info = Some(conn_info);
                        s.realtime_enabled = rt_on;
                        s.reconnect_count = reconnect_count;
                        s.last_error = None;
                    });
                }

                Err(err) => {
                    shared.update_status(|s| {
                        s.state = ConnectionState::Disconnected;
                        s.last_error = Some(err.to_string());
                    });
                    shared.fail_pending_controls(&err);
                    if matches!(err, TransportError::SafetyBlocked(_)) {
                        break;
                    }
                    shared.wake.wait_timeout(config.reconnect_interval);
                }
            }
            continue;
        }

        let sess = session.as_mut().expect("session present");
        let mut disconnected = false;

        // Phase B: High-priority control queue (always drains before any frame work).
        while let Some(mut job) = shared.pop_control_job() {
            if job.generation != shared.generation.load(Ordering::Acquire) {
                let _ = job
                    .reply
                    .send(Err(TransportError::Disconnected("stale connection".into())));
                continue;
            }
            if Instant::now() >= job.deadline {
                let _ = job.reply.send(Err(TransportError::Timeout(
                    "expired before dispatch".into(),
                )));
                continue;
            }
            let cmd = job.req.command;
            let resume = cmd == Command::Power && job.req.body == br#"{"event":"resume"}"#;
            let enable_rt =
                cmd == Command::RealtimeDisplay && job.req.body == br#"{"enable":true}"#;
            let gate = *shared.power();
            if (resume && gate.epoch != job.power_epoch) || (enable_rt && gate.paused) {
                let _ = job
                    .reply
                    .send(Err(TransportError::SafetyBlocked("display paused".into())));
                continue;
            }
            // The worker owns the sequence space, including heartbeats and reconnects.
            job.req.seq_number = take_sequence(&mut next_seq);
            match exchange_until(sess.as_mut(), &job.req, &config, job.deadline) {
                Ok(resp) => {
                    if resume {
                        shared.confirm_resume(job.power_epoch);
                    }
                    if cmd == Command::Timeout {
                        settings[0] = Some(job.req);
                    } else if cmd == Command::Brightness {
                        settings[1] = Some(job.req);
                    } else if cmd == Command::Rotate {
                        settings[2] = Some(job.req);
                    } else if cmd == Command::DisplayInSleep {
                        config.initial_display_in_sleep =
                            Some(job.req.body == br#"{"enable":true}"#);
                    } else if cmd == Command::Power && !resume {
                        realtime_enabled = false;
                        want_realtime = false;
                        shared.update_status(|s| {
                            s.state = ConnectionState::Ready;
                            s.realtime_enabled = false;
                        });
                    } else if cmd == Command::Conn {
                        if let Ok(info) = resp.parse_conn_info() {
                            shared.update_status(|s| s.conn_info = Some(info));
                        }
                    } else if cmd == Command::RealtimeDisplay {
                        let enable = enable_rt;
                        want_realtime = enable;
                        realtime_enabled = enable;
                        shared.update_status(|s| {
                            s.realtime_enabled = enable;
                            s.state = if enable {
                                ConnectionState::Streaming
                            } else {
                                ConnectionState::Ready
                            };
                        });
                    }
                    let _ = job.reply.send(Ok(resp));
                }
                Err(err) => {
                    let is_disc = matches!(err, TransportError::Disconnected(_));
                    let _ = job.reply.send(Err(err.clone()));
                    if is_disc {
                        shared.update_status(|s| {
                            s.state = ConnectionState::Disconnected;
                            s.realtime_enabled = false;
                            s.last_error = Some(err.to_string());
                        });
                        shared.fail_pending_controls(&err);
                        disconnected = true;
                        break;
                    }
                }
            }
        }

        if disconnected {
            session = None;
            shared.wake.wait_timeout(config.reconnect_interval);
            continue;
        }

        // Process at most one pending setting between checks of the priority queue.
        if !shared.power().paused && !shared.has_control_jobs() {
            let next = shared
                .pending_settings
                .lock()
                .unwrap()
                .iter_mut()
                .enumerate()
                .find_map(|(i, slot)| slot.take().map(|v| (i, v)));
            if let Some((i, mut req)) = next {
                req.seq_number = take_sequence(&mut next_seq);
                req.date_ms = now_ms();
                match exchange_control(sess.as_mut(), &req, &config) {
                    Ok(_) => settings[i] = Some(req),
                    Err(err) => {
                        shared.update_status(|s| s.last_error = Some(err.to_string()));
                        if matches!(err, TransportError::Disconnected(_)) {
                            settings[i] = Some(req);
                            shared.update_status(|s| {
                                s.state = ConnectionState::Disconnected;
                                s.realtime_enabled = false;
                            });
                            shared.fail_pending_controls(&err);
                            session = None;
                        }
                    }
                }
                continue;
            }
        }
        // Phase C: Periodic heartbeat (`STATE all 1 {"heartbeat":1}`).
        if last_heartbeat.elapsed() >= config.heartbeat_interval {
            let hb = ControlRequest::heartbeat(take_sequence(&mut next_seq), now_ms());
            last_heartbeat = Instant::now();
            match hb.to_hid_payload() {
                Ok(payload) => {
                    if let Err(err) = sess.write_payload(&payload, config.write_timeout) {
                        if matches!(err, TransportError::Disconnected(_)) {
                            shared.update_status(|s| {
                                s.state = ConnectionState::Disconnected;
                                s.realtime_enabled = false;
                                s.last_error = Some(err.to_string());
                            });
                            shared.fail_pending_controls(&err);
                            session = None;
                            shared.wake.wait_timeout(config.reconnect_interval);
                            continue;
                        }
                    } else {
                        // Drain optional heartbeat ACK quickly without stalling streaming.
                        let hb_drain = if realtime_enabled {
                            Duration::from_millis(10)
                        } else {
                            Duration::from_millis(80)
                        };
                        match sess.read_payload(hb_drain) {
                            Ok(_) => {}
                            Err(err) if matches!(err, TransportError::Disconnected(_)) => {
                                shared.update_status(|s| {
                                    s.state = ConnectionState::Disconnected;
                                    s.realtime_enabled = false;
                                    s.last_error = Some(err.to_string());
                                });
                                shared.fail_pending_controls(&err);
                                session = None;
                                shared.wake.wait_timeout(config.reconnect_interval);
                                continue;
                            }
                            Err(_) => {}
                        }
                    }
                }
                Err(err) => {
                    shared.update_status(|s| s.last_error = Some(err.to_string()));
                }
            }
        }

        // Phase D: Low-priority latest frame slot (drop-oldest).
        let paused = shared.power().paused;
        if !paused {
            if let Some((queued, frame)) = shared.frame_slot.take_timed() {
                if !realtime_enabled && config.auto_enable_realtime {
                    let req = ControlRequest::realtime_display(
                        take_sequence(&mut next_seq),
                        now_ms(),
                        true,
                    );
                    match exchange_control(sess.as_mut(), &req, &config) {
                        Ok(_) => {
                            want_realtime = true;
                            realtime_enabled = true;
                        }
                        Err(err) if matches!(err, TransportError::Disconnected(_)) => {
                            shared.update_status(|s| {
                                s.state = ConnectionState::Disconnected;
                                s.realtime_enabled = false;
                                s.last_error = Some(err.to_string());
                            });
                            shared.fail_pending_controls(&err);
                            session = None;
                            shared.wake.wait_timeout(config.reconnect_interval);
                            continue;
                        }
                        Err(err) => {
                            shared.update_status(|s| s.last_error = Some(err.to_string()));
                        }
                    }
                }

                if !realtime_enabled || shared.power().paused {
                    continue;
                }
                if let Err(err) =
                    stream::send(sess.as_mut(), &shared, config.write_timeout, queued, frame)
                {
                    if matches!(err, TransportError::Disconnected(_)) {
                        shared.update_status(|s| {
                            s.state = ConnectionState::Disconnected;
                            s.realtime_enabled = false;
                            s.last_error = Some(err.to_string());
                        });
                        shared.fail_pending_controls(&err);
                        session = None;
                        shared.wake.wait_timeout(config.reconnect_interval);
                        continue;
                    }
                    shared.update_status(|s| s.last_error = Some(err.to_string()));
                }
                continue;
            }
        }

        // Phase E: Wait until next heartbeat or incoming control/frame signal.
        if !shared.has_control_jobs() && shared.frame_slot.is_empty() {
            let remaining = config
                .heartbeat_interval
                .saturating_sub(last_heartbeat.elapsed())
                .max(Duration::from_millis(10));
            shared.wake.wait_timeout(remaining);
        }
    }

    shared.shutdown.store(true, Ordering::Relaxed);
    shared.update_status(|s| {
        s.state = ConnectionState::Disconnected;
        s.realtime_enabled = false;
    });
    shared.fail_pending_controls(&TransportError::WorkerStopped);
}
