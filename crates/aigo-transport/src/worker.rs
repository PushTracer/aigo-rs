//! Dedicated Device I/O worker thread with dual-priority scheduling,
//! automatic heartbeat, and hotplug/disconnect recovery.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aigo_proto::{
    decode_message_frame, encode_tlv_packets, is_forbidden_bootloader, Command, ConnInfo,
    ControlRequest, ControlResponse, AIGO_VID, R360_PID, TLV_MEDIA_REALTIME_JPEG,
};

use crate::error::TransportError;
use crate::frame_slot::{FramePayload, LatestFrameSlot};
use crate::traits::{DeviceBackend, DeviceSession, HidDeviceInfo};

/// Connection state machine of the Device I/O worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    Disconnected,
    Connecting,
    Handshaking,
    Ready,
    Streaming,
}

impl ConnectionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disconnected => "Disconnected",
            Self::Connecting => "Connecting",
            Self::Handshaking => "Handshaking",
            Self::Ready => "Ready",
            Self::Streaming => "Streaming",
        }
    }
}

/// Configuration for [`DeviceClient`].
#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub vid: u16,
    pub pid: u16,
    pub heartbeat_interval: Duration,
    pub reconnect_interval: Duration,
    pub control_timeout: Duration,
    pub write_timeout: Duration,
    pub auto_enable_realtime: bool,
    pub initial_display_in_sleep: Option<bool>,
    pub initial_timeout_secs: Option<u32>,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            vid: AIGO_VID,
            pid: R360_PID,
            heartbeat_interval: Duration::from_secs(1),
            reconnect_interval: Duration::from_millis(500),
            control_timeout: Duration::from_millis(1500),
            write_timeout: Duration::from_millis(1000),
            auto_enable_realtime: true,
            initial_display_in_sleep: None,
            initial_timeout_secs: None,
        }
    }
}

/// Snapshot of live worker state and counters.
#[derive(Debug, Clone)]
pub struct DeviceStatusSnapshot {
    pub state: ConnectionState,
    pub device_info: Option<HidDeviceInfo>,
    pub conn_info: Option<ConnInfo>,
    pub realtime_enabled: bool,
    pub frames_sent: u64,
    pub frames_dropped: u64,
    pub last_frame_ms: f64,
    pub reconnect_count: u64,
    pub last_error: Option<String>,
}

impl Default for DeviceStatusSnapshot {
    fn default() -> Self {
        Self {
            state: ConnectionState::Disconnected,
            device_info: None,
            conn_info: None,
            realtime_enabled: false,
            frames_sent: 0,
            frames_dropped: 0,
            last_frame_ms: 0.0,
            reconnect_count: 0,
            last_error: None,
        }
    }
}

struct ControlJob {
    req: ControlRequest,
    reply: mpsc::Sender<Result<ControlResponse, TransportError>>,
}

struct WakeSignal {
    flag: Mutex<bool>,
    cv: Condvar,
}

impl WakeSignal {
    fn new() -> Self {
        Self {
            flag: Mutex::new(false),
            cv: Condvar::new(),
        }
    }

    fn notify(&self) {
        let mut g = self.flag.lock().unwrap_or_else(|e| e.into_inner());
        *g = true;
        self.cv.notify_one();
    }

    fn wait_timeout(&self, duration: Duration) {
        let mut g = self.flag.lock().unwrap_or_else(|e| e.into_inner());
        if *g {
            *g = false;
            return;
        }
        let (mut g, _) = self
            .cv
            .wait_timeout(g, duration)
            .unwrap_or_else(|e| e.into_inner());
        *g = false;
    }
}

struct SharedState {
    wake: WakeSignal,
    shutdown: AtomicBool,
    streaming_paused: AtomicBool,
    control_queue: Mutex<VecDeque<ControlJob>>,
    frame_slot: LatestFrameSlot,
    status: Mutex<DeviceStatusSnapshot>,
    status_cv: Condvar,
}

impl SharedState {
    fn update_status<F: FnOnce(&mut DeviceStatusSnapshot)>(&self, f: F) {
        let mut guard = self.status.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard);
        let (_, dropped) = self.frame_slot.stats();
        guard.frames_dropped = dropped;
        self.status_cv.notify_all();
    }

    fn fail_pending_controls(&self, err: &TransportError) {
        let mut queue = self.control_queue.lock().unwrap_or_else(|e| e.into_inner());
        while let Some(job) = queue.pop_front() {
            let _ = job.reply.send(Err(err.clone()));
        }
    }

    fn has_control_jobs(&self) -> bool {
        !self
            .control_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    fn pop_control_job(&self) -> Option<ControlJob> {
        self.control_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
    }
}

/// Handle to the background Device I/O worker thread.
pub struct DeviceClient {
    shared: Arc<SharedState>,
    control_timeout: Duration,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl DeviceClient {
    /// Spawns a worker backed by the native Windows HID transport.
    #[cfg(windows)]
    pub fn spawn_windows(config: ClientConfig) -> Result<Self, TransportError> {
        Self::spawn_with_backend(crate::win_hid::WinHidBackend, config)
    }

    /// Spawns a worker backed by any [`DeviceBackend`] (e.g., `MockBackend` in tests).
    pub fn spawn_with_backend<B: DeviceBackend>(
        backend: B,
        config: ClientConfig,
    ) -> Result<Self, TransportError> {
        if is_forbidden_bootloader(config.vid, config.pid) {
            return Err(TransportError::SafetyBlocked(
                "Refusing to start client targeting bootloader 0x33C3:0x6677.".to_string(),
            ));
        }
        if config.vid != AIGO_VID {
            return Err(TransportError::SafetyBlocked(format!(
                "Refusing to start client targeting unexpected VID 0x{:04X}.",
                config.vid
            )));
        }

        let control_timeout = config.control_timeout;
        let shared = Arc::new(SharedState {
            wake: WakeSignal::new(),
            shutdown: AtomicBool::new(false),
            streaming_paused: AtomicBool::new(false),
            control_queue: Mutex::new(VecDeque::new()),
            frame_slot: LatestFrameSlot::new(),
            status: Mutex::new(DeviceStatusSnapshot::default()),
            status_cv: Condvar::new(),
        });

        let worker_shared = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("aigo-device-io".to_string())
            .spawn(move || run_worker(backend, config, worker_shared))
            .map_err(|e| TransportError::Io(format!("failed to spawn worker thread: {e}")))?;

        Ok(Self {
            shared,
            control_timeout,
            worker: Mutex::new(Some(handle)),
        })
    }

    /// Returns a point-in-time snapshot of worker state and counters.
    pub fn status(&self) -> DeviceStatusSnapshot {
        let mut snap = self
            .shared
            .status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let (_, dropped) = self.shared.frame_slot.stats();
        snap.frames_dropped = dropped;
        snap
    }

    /// Blocks until the worker completes initial handshake (`Ready` or `Streaming`),
    /// returning the device's `ConnInfo`.
    pub fn wait_ready(&self, timeout: Duration) -> Result<ConnInfo, TransportError> {
        let deadline = Instant::now() + timeout;
        let mut guard = self.shared.status.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if matches!(
                guard.state,
                ConnectionState::Ready | ConnectionState::Streaming
            ) {
                if let Some(ref info) = guard.conn_info {
                    return Ok(info.clone());
                }
            }
            if self.shared.shutdown.load(Ordering::Relaxed) {
                return Err(TransportError::WorkerStopped);
            }
            let now = Instant::now();
            if now >= deadline {
                let reason = guard
                    .last_error
                    .clone()
                    .unwrap_or_else(|| "handshake not completed".to_string());
                return Err(TransportError::Timeout(reason));
            }
            let (new_guard, _) = self
                .shared
                .status_cv
                .wait_timeout(guard, deadline - now)
                .unwrap_or_else(|e| e.into_inner());
            guard = new_guard;
        }
    }

    /// Sends a high-priority control request and waits for the decoded response.
    pub fn send_request(&self, req: ControlRequest) -> Result<ControlResponse, TransportError> {
        let wait_limit = self.control_timeout + Duration::from_secs(2);
        self.send_request_timeout(req, wait_limit)
    }

    /// Sends a high-priority control request with an explicit caller wait timeout.
    pub fn send_request_timeout(
        &self,
        req: ControlRequest,
        wait_limit: Duration,
    ) -> Result<ControlResponse, TransportError> {
        if self.shared.shutdown.load(Ordering::Relaxed) {
            return Err(TransportError::WorkerStopped);
        }
        let (tx, rx) = mpsc::channel();
        {
            let mut queue = self
                .shared
                .control_queue
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            queue.push_back(ControlJob { req, reply: tx });
        }
        self.shared.wake.notify();

        match rx.recv_timeout(wait_limit) {
            Ok(res) => res,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                Err(TransportError::Timeout("control job timed out".to_string()))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(TransportError::WorkerStopped),
        }
    }

    /// Queries device status via `POST conn 1` and returns parsed [`ConnInfo`].
    pub fn probe_conn(&self) -> Result<ConnInfo, TransportError> {
        let resp = self.send_request(ControlRequest::conn(0, now_ms()))?;
        resp.parse_conn_info()
            .map_err(|e| TransportError::Io(format!("invalid ConnInfo JSON: {e}")))
    }

    /// Sends `POST power 1` (`resume` or `suspend`).
    /// Suspending immediately pauses frame streaming and drains any queued frame so a late
    /// push cannot wake the LCD back up.
    pub fn set_power(&self, resume: bool) -> Result<ControlResponse, TransportError> {
        if !resume {
            self.shared.streaming_paused.store(true, Ordering::Relaxed);
            let _ = self.shared.frame_slot.take();
        } else {
            self.shared.streaming_paused.store(false, Ordering::Relaxed);
        }
        let req = if resume {
            ControlRequest::power_resume(0, now_ms())
        } else {
            ControlRequest::power_suspend(0, now_ms())
        };
        self.send_request(req)
    }

    /// Best-effort synchronous suspend sequence invoked on Windows shutdown, sleep, or clean exit.
    /// Stops frame pushing immediately, exits realtime JPEG mode, syncs `displayInSleep`,
    /// and sends `power: suspend` when `display_in_sleep` is `false`.
    pub fn suspend_for_shutdown(&self, display_in_sleep: bool) {
        self.shared.streaming_paused.store(true, Ordering::Relaxed);
        let _ = self.shared.frame_slot.take();
        let t = Duration::from_millis(300);
        let _ = self.send_request_timeout(ControlRequest::realtime_display(0, now_ms(), false), t);
        let _ = self.send_request_timeout(
            ControlRequest::display_in_sleep(0, now_ms(), display_in_sleep),
            t,
        );
        if !display_in_sleep {
            let _ = self.send_request_timeout(ControlRequest::power_suspend(0, now_ms()), t);
        }
    }

    /// Sends `POST realtimeDisplay 1` toggling realtime JPEG mode.
    pub fn set_realtime_display(&self, enable: bool) -> Result<ControlResponse, TransportError> {
        self.send_request(ControlRequest::realtime_display(0, now_ms(), enable))
    }

    /// Sends `POST brightness 1` (clamped to `0..=100`).
    pub fn set_brightness(&self, level: u8) -> Result<ControlResponse, TransportError> {
        self.send_request(ControlRequest::brightness(0, now_ms(), level))
    }

    /// Sends `POST rotate 1` (`0 | 90 | 180 | 270`).
    pub fn set_rotate(&self, degree: u16) -> Result<ControlResponse, TransportError> {
        let req = ControlRequest::rotate(0, now_ms(), degree)?;
        self.send_request(req)
    }

    /// Sends `POST timeout 1` in seconds.
    pub fn set_timeout(&self, seconds: u32) -> Result<ControlResponse, TransportError> {
        self.send_request(ControlRequest::timeout(0, now_ms(), seconds))
    }

    /// Sends `POST displayInSleep 1`.
    pub fn set_display_in_sleep(&self, enable: bool) -> Result<ControlResponse, TransportError> {
        self.send_request(ControlRequest::display_in_sleep(0, now_ms(), enable))
    }

    /// Sends `POST mode 1`.
    pub fn set_mode(&self, mode: u8) -> Result<ControlResponse, TransportError> {
        self.send_request(ControlRequest::mode(0, now_ms(), mode))
    }

    /// Submits a JPEG frame into the drop-oldest single-slot buffer (non-blocking).
    /// Ignored while streaming is paused (`power: suspend` / shutdown).
    pub fn push_jpeg(&self, jpeg: Vec<u8>, seq_sec: u8) {
        if self.shared.streaming_paused.load(Ordering::Relaxed) {
            return;
        }
        self.shared.frame_slot.push(FramePayload {
            jpeg,
            seq_sec,
            media_type: TLV_MEDIA_REALTIME_JPEG,
        });
        self.shared.wake.notify();
    }

    /// Signals the worker to exit and joins its thread cleanly.
    pub fn shutdown(&self) {
        self.shared.shutdown.store(true, Ordering::Relaxed);
        self.shared.wake.notify();
        if let Some(handle) = self.worker.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = handle.join();
        }
    }
}

impl Drop for DeviceClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_worker<B: DeviceBackend>(backend: B, config: ClientConfig, shared: Arc<SharedState>) {
    let mut session: Option<Box<dyn DeviceSession>> = None;
    let mut next_seq: u32 = 1;
    let mut last_heartbeat = Instant::now();
    let mut realtime_enabled = false;
    let mut want_realtime = false;
    let mut ever_connected = false;
    let mut reconnect_count: u64 = 0;
    let mut frames_sent: u64 = 0;

    while !shared.shutdown.load(Ordering::Relaxed) {
        // Phase A: Connect & Handshake when disconnected.
        if session.is_none() {
            realtime_enabled = false;
            shared.update_status(|s| {
                s.state = ConnectionState::Connecting;
                s.realtime_enabled = false;
            });

            match backend.open(config.vid, config.pid) {
                Ok(mut sess) => {
                    let dev_info = sess.info().clone();
                    shared.update_status(|s| {
                        s.state = ConnectionState::Handshaking;
                        s.device_info = Some(dev_info);
                        s.last_error = None;
                    });
                    next_seq = 1;

                    match perform_handshake(
                        sess.as_mut(),
                        &config,
                        &mut next_seq,
                        want_realtime,
                    ) {
                        Ok((conn_info, rt_on)) => {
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
                            shared.wake.wait_timeout(config.reconnect_interval);
                        }
                    }
                }
                Err(err) => {
                    shared.update_status(|s| {
                        s.state = ConnectionState::Disconnected;
                        s.device_info = None;
                        s.realtime_enabled = false;
                        s.last_error = Some(err.to_string());
                    });
                    if matches!(err, TransportError::SafetyBlocked(_)) {
                        shared.fail_pending_controls(&err);
                        break;
                    }
                    shared.fail_pending_controls(&err);
                    shared.wake.wait_timeout(config.reconnect_interval);
                }
            }
            continue;
        }

        let sess = session.as_mut().expect("session present");
        let mut disconnected = false;

        // Phase B: High-priority control queue (always drains before any frame work).
        while let Some(mut job) = shared.pop_control_job() {
            if job.req.seq_number == 0 {
                job.req.seq_number = next_seq;
                next_seq = next_seq.wrapping_add(1).max(1);
            } else {
                next_seq = next_seq.max(job.req.seq_number.wrapping_add(1));
            }

            let cmd = job.req.command;
            let body_copy = job.req.body.clone();
            match exchange_control(sess.as_mut(), &job.req, &config) {
                Ok(resp) => {
                    if cmd == Command::Conn {
                        if let Ok(info) = resp.parse_conn_info() {
                            shared.update_status(|s| s.conn_info = Some(info));
                        }
                    } else if cmd == Command::RealtimeDisplay && resp.status_code == 200 {
                        let enable = body_copy
                            .windows(4)
                            .any(|w| w == b"true");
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

        // Phase C: Periodic heartbeat (`STATE all 1 {"heartbeat":1}`).
        if last_heartbeat.elapsed() >= config.heartbeat_interval {
            let hb = ControlRequest::heartbeat(next_seq, now_ms());
            next_seq = next_seq.wrapping_add(1).max(1);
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
        if !shared.streaming_paused.load(Ordering::Relaxed) {
            if let Some(frame) = shared.frame_slot.take() {
                if !realtime_enabled && config.auto_enable_realtime {
                    let req = ControlRequest::realtime_display(next_seq, now_ms(), true);
                    next_seq = next_seq.wrapping_add(1).max(1);
                    match exchange_control(sess.as_mut(), &req, &config) {
                        Ok(resp) if resp.status_code == 200 => {
                            want_realtime = true;
                            realtime_enabled = true;
                        }
                        Ok(_) => {}
                        Err(err) if matches!(err, TransportError::Disconnected(_)) => {
                            shared.update_status(|s| {
                                s.state = ConnectionState::Disconnected;
                                s.realtime_enabled = false;
                                s.last_error = Some(err.to_string());
                            });
                            session = None;
                            shared.wake.wait_timeout(config.reconnect_interval);
                            continue;
                        }
                        Err(err) => {
                            shared.update_status(|s| s.last_error = Some(err.to_string()));
                        }
                    }
                }

                let t0 = Instant::now();
                match encode_tlv_packets(&frame.jpeg, frame.seq_sec, frame.media_type) {
                    Ok(packets) => {
                        let mut write_err = None;
                        for pkt in &packets {
                            if let Err(err) = sess.write_payload(pkt, config.write_timeout) {
                                write_err = Some(err);
                                break;
                            }
                        }
                        if let Some(err) = write_err {
                            if matches!(err, TransportError::Disconnected(_)) {
                                shared.update_status(|s| {
                                    s.state = ConnectionState::Disconnected;
                                    s.realtime_enabled = false;
                                    s.last_error = Some(err.to_string());
                                });
                                session = None;
                                shared.wake.wait_timeout(config.reconnect_interval);
                                continue;
                            }
                            shared.update_status(|s| s.last_error = Some(err.to_string()));
                        } else {
                            frames_sent += 1;
                            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
                            shared.update_status(|s| {
                                s.state = ConnectionState::Streaming;
                                s.realtime_enabled = realtime_enabled;
                                s.frames_sent = frames_sent;
                                s.last_frame_ms = elapsed_ms;
                            });
                        }
                    }
                    Err(err) => {
                        shared.update_status(|s| s.last_error = Some(err.to_string()));
                    }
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

    shared.update_status(|s| {
        s.state = ConnectionState::Disconnected;
        s.realtime_enabled = false;
    });
    shared.fail_pending_controls(&TransportError::WorkerStopped);
}

fn perform_handshake(
    sess: &mut dyn DeviceSession,
    config: &ClientConfig,
    next_seq: &mut u32,
    restore_realtime: bool,
) -> Result<(ConnInfo, bool), TransportError> {
    let conn_req = ControlRequest::conn(*next_seq, now_ms());
    *next_seq += 1;
    let conn_resp = exchange_control(sess, &conn_req, config)?;
    let conn_info = conn_resp
        .parse_conn_info()
        .map_err(|e| TransportError::Io(format!("invalid ConnInfo JSON: {e}")))?;

    let power_req = ControlRequest::power_resume(*next_seq, now_ms());
    *next_seq += 1;
    let _ = exchange_control(sess, &power_req, config)?;

    let hb_req = ControlRequest::heartbeat(*next_seq, now_ms());
    *next_seq += 1;
    let _ = exchange_control(sess, &hb_req, config)?;

    if let Some(en) = config.initial_display_in_sleep {
        let sleep_req = ControlRequest::display_in_sleep(*next_seq, now_ms(), en);
        *next_seq += 1;
        let _ = exchange_control(sess, &sleep_req, config);
    }

    if let Some(sec) = config.initial_timeout_secs {
        let tmo_req = ControlRequest::timeout(*next_seq, now_ms(), sec);
        *next_seq += 1;
        let _ = exchange_control(sess, &tmo_req, config);
    }

    let mut rt_on = false;
    if restore_realtime {
        let rt_req = ControlRequest::realtime_display(*next_seq, now_ms(), true);
        *next_seq += 1;
        let rt_resp = exchange_control(sess, &rt_req, config)?;
        rt_on = rt_resp.status_code == 200;
    }

    Ok((conn_info, rt_on))
}

fn exchange_control(
    sess: &mut dyn DeviceSession,
    req: &ControlRequest,
    config: &ClientConfig,
) -> Result<ControlResponse, TransportError> {
    let tx = req.to_hid_payload()?;
    sess.write_payload(&tx, config.write_timeout)?;
    let rx = sess
        .read_payload(config.control_timeout)?
        .ok_or_else(|| {
            TransportError::Timeout(format!(
                "no response for {} {} within {:?}",
                req.method.as_str(),
                req.command.as_str(),
                config.control_timeout
            ))
        })?;
    let payload = decode_message_frame(&rx)?;
    let resp = ControlResponse::parse(&payload)?;
    Ok(resp)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
