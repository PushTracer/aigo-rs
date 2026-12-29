//! Desktop-only update scheduler. The worker owns the cache and never holds UI locks over IO.
mod http;
use aigo_ui::{state::UpdateResult as ResultView, UiSharedState};
pub use http::open_release;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const LIMIT: usize = 256 * 1024;
const DAY: u64 = 86400;
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}
struct Response {
    status: u16,
    body: Vec<u8>,
    etag: Option<String>,
    limited: bool,
    retry: Option<u64>,
}

fn stable(tag: &str) -> Option<Version> {
    if tag.len() > 96 {
        return None;
    }
    let v = Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()?;
    v.pre.is_empty().then_some(v)
}
fn safe_etag(tag: &str) -> bool {
    let inner = tag.strip_prefix("W/").unwrap_or(tag);
    tag.len() <= 200
        && inner.len() >= 2
        && inner.starts_with('"')
        && inner.ends_with('"')
        && inner[1..inner.len() - 1]
            .bytes()
            .all(|b| b.is_ascii_graphic() && b != b'"')
}
fn classify(tag: &str, current: &str) -> Option<ResultView> {
    let remote = stable(tag)?;
    let local = Version::parse(current).ok()?;
    Some(if remote.cmp_precedence(&local).is_gt() {
        ResultView::Available(format!("v{remote}"))
    } else {
        ResultView::Current
    })
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Cache {
    schema_version: u32,
    last_attempt_utc: u64,
    last_success_utc: u64,
    next_allowed_utc: u64,
    limited_until: u64,
    last_notified_tag: Option<String>,
    etag: Option<String>,
    latest_stable_tag: Option<String>,
    consecutive_failures: u8,
}
impl Cache {
    fn due(&self, t: u64, elapsed: u64, enabled: bool, manual: bool) -> bool {
        (manual
            || (enabled
                && elapsed >= 30
                && (self.last_attempt_utc > t || t >= self.next_allowed_utc)))
            && (self.last_attempt_utc > t || t >= self.limited_until)
    }
    fn validator(&self) -> Option<&str> {
        stable(self.latest_stable_tag.as_deref()?)?;
        self.etag.as_deref().filter(|s| safe_etag(s))
    }
    fn finish(&mut self, r: Option<Response>, t: u64) -> ResultView {
        self.last_attempt_utc = t;
        self.schema_version = 1;
        let mut limited = false;
        let mut retry = None;
        let valid = r.and_then(|r| {
            limited = r.limited;
            retry = r.retry;
            match r.status {
                200 if r.body.len() <= LIMIT => {
                    let release: Release = serde_json::from_slice(&r.body).ok()?;
                    if release.draft || release.prerelease {
                        return None;
                    }
                    stable(&release.tag_name)?;
                    self.etag = r.etag.filter(|s| safe_etag(s));
                    self.latest_stable_tag = Some(release.tag_name);
                }
                304 if self.validator().is_some() => (),
                304 => {
                    self.etag = None;
                    return None;
                }
                _ => return None,
            }
            classify(
                self.latest_stable_tag.as_deref()?,
                env!("CARGO_PKG_VERSION"),
            )
        });
        if let Some(v) = valid {
            self.last_success_utc = t;
            self.next_allowed_utc = t.saturating_add(DAY);
            self.limited_until = 0;
            self.consecutive_failures = 0;
            return v;
        }
        let backoff = match self.consecutive_failures {
            0 => 3600,
            1 => 21600,
            _ => DAY,
        };
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        self.next_allowed_utc = t.saturating_add(backoff);
        if limited {
            self.limited_until = retry.filter(|&n| n > t).unwrap_or(self.next_allowed_utc);
            self.next_allowed_utc = self.limited_until;
            ResultView::Limited
        } else {
            ResultView::Failed
        }
    }
    fn last_time(&self) -> String {
        if self.last_success_utc == 0 {
            String::new()
        } else {
            http::local_time(self.last_success_utc).unwrap_or_default()
        }
    }
}

fn request_valid(s: &UiSharedState, generation: u64, manual: bool, awake: bool) -> bool {
    awake
        && s.update.ready
        && (manual || (s.update.generation == generation && s.config.auto_check_updates))
}

pub fn spawn(shared: Arc<Mutex<UiSharedState>>, shutdown: Arc<AtomicBool>, path: PathBuf) {
    thread::spawn(move || run(shared, shutdown, path, Desktop(Instant::now())));
}

trait Runtime {
    fn tick(&mut self) -> bool;
    fn monotonic(&self) -> Duration;
    fn utc(&self) -> u64;
    fn epoch(&self) -> Option<usize>;
    fn get(&self, etag: Option<&str>, valid: &dyn Fn() -> bool) -> Option<Response>;
    fn notify(&self, message: &str) -> bool;
}
struct Desktop(Instant);
impl Runtime for Desktop {
    fn tick(&mut self) -> bool {
        thread::sleep(Duration::from_millis(500));
        true
    }
    fn monotonic(&self) -> Duration {
        self.0.elapsed()
    }
    fn utc(&self) -> u64 {
        now()
    }
    fn epoch(&self) -> Option<usize> {
        (!crate::win_platform::system_suspended()).then(crate::win_platform::sleep_epoch)
    }
    fn get(&self, etag: Option<&str>, valid: &dyn Fn() -> bool) -> Option<Response> {
        http::get(etag, valid)
    }
    fn notify(&self, message: &str) -> bool {
        crate::win_platform::notify_update(message)
    }
}

fn run(
    shared: Arc<Mutex<UiSharedState>>,
    shutdown: Arc<AtomicBool>,
    path: PathBuf,
    mut runtime: impl Runtime,
) {
    let mut cache: Cache = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Cache>(&s).ok())
        .filter(|c| c.schema_version == 1)
        .unwrap_or_default();
    if let Ok(mut s) = shared.lock() {
        s.update.last_success = cache.last_time();
        if let Some(v) = cache
            .latest_stable_tag
            .as_deref()
            .and_then(|tag| classify(tag, env!("CARGO_PKG_VERSION")))
        {
            s.update.result = if cache.consecutive_failures > 0 {
                ResultView::Failed
            } else {
                v
            };
        }
        s.bump();
    }
    let mut start = runtime.monotonic();
    let mut last_gen = 0;
    while !shutdown.load(Ordering::Acquire) {
        if !runtime.tick() || shutdown.load(Ordering::Acquire) {
            break;
        }
        let sleep_epoch = runtime.epoch();
        let (generation, manual) = {
            let Ok(mut s) = shared.lock() else { break };
            if !s.update.ready || sleep_epoch.is_none() {
                s.update.manual = false;
                start = runtime.monotonic();
                continue;
            }
            if last_gen != s.update.generation {
                start = runtime.monotonic();
                last_gen = s.update.generation;
            }
            let manual = std::mem::take(&mut s.update.manual);
            if !cache.due(
                runtime.utc(),
                runtime.monotonic().saturating_sub(start).as_secs(),
                s.config.auto_check_updates,
                manual,
            ) {
                if manual {
                    s.update.result = ResultView::Limited;
                    s.bump();
                }
                continue;
            }
            s.update.busy = true;
            s.bump();
            (last_gen, manual)
        };
        let valid = || {
            !shutdown.load(Ordering::Acquire)
                && runtime.epoch().is_some()
                && shared.lock().is_ok_and(|s| {
                    request_valid(&s, generation, manual, sleep_epoch == runtime.epoch())
                })
        };
        let r = runtime.get(cache.validator(), &valid);
        let Ok(mut s) = shared.lock() else { break };
        s.update.busy = false;
        s.bump();
        if sleep_epoch != runtime.epoch()
            || shutdown.load(Ordering::Acquire)
            || runtime.epoch().is_none()
            || !request_valid(&s, generation, manual, true)
        {
            start = runtime.monotonic();
            continue;
        }
        s.update.result = cache.finish(r, runtime.utc());
        s.update.last_success = cache.last_time();
        let notice = match &s.update.result {
            ResultView::Available(version)
                if !manual && cache.last_notified_tag.as_ref() != Some(version) =>
            {
                Some((
                    version.clone(),
                    format!(
                        "{} {version}",
                        aigo_ui::UiStrings::updates(s.config.language)[5]
                    ),
                ))
            }
            _ => None,
        };
        drop(s);
        if let Some((version, message)) = notice {
            if valid() && runtime.notify(&message) {
                cache.last_notified_tag = Some(version);
            }
        }
        if let Ok(json) = serde_json::to_string_pretty(&cache) {
            if aigo_media::storage::save_checked(&path, json.as_bytes(), |old| {
                if serde_json::from_slice::<serde_json::Value>(old).is_ok_and(|c| {
                    c.get("schema_version")
                        .is_some_and(|v| !matches!(v.as_u64(), Some(0 | 1)))
                }) {
                    Err("unsupported update cache".into())
                } else {
                    Ok(())
                }
            })
            .is_err()
            {
                if let Ok(mut ui) = shared.lock() {
                    ui.push_log("更新缓存未保存 / Update cache unavailable");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn response(status: u16) -> Response {
        Response {
            status,
            etag: Some("\"test\"".into()),
            limited: status == 429,
            retry: None,
            body: br#"{"tag_name":"v9.10.0","draft":false,"prerelease":false}"#.to_vec(),
        }
    }
    #[test]
    fn delayed_request_cannot_outlive_switch() {
        let mut s = UiSharedState::default();
        assert!(!request_valid(&s, 0, false, true));
        s.update.ready = true;
        assert!(request_valid(&s, 0, false, true));
        s.config.auto_check_updates = false;
        s.update.generation += 1;
        assert!(!request_valid(&s, 0, false, true));
        assert!(request_valid(&s, 1, true, true));
        s.config.auto_check_updates = true;
        s.update.generation += 1;
        assert!(!request_valid(&s, 0, false, true));
        assert!(!request_valid(&s, 2, true, false));
    }
    #[test]
    fn cancellation_before_send() {
        let mut attempts = 0;
        for manual in [false, true] {
            let mut s = UiSharedState::default();
            s.update.ready = true;
            if request_valid(&s, 1, manual, false) {
                attempts += 1;
            }
        }
        assert_eq!(attempts, 0);
        assert!(http::get(None, &|| false).is_none());
    }
    #[test]
    fn stable_only() {
        for bad in ["v", "vv1.0.0", "1.0", "1.0.0-beta", "1.2.3\n", "1.0.00"] {
            assert!(stable(bad).is_none())
        }
    }
    #[test]
    fn numerical_order() {
        for (a, b) in [("v1.10.0", "1.9.0"), ("1.0.0", "1.0.0-rc.1")] {
            assert!(matches!(classify(a, b), Some(ResultView::Available(_))));
        }
        for a in ["1.0.0+new", "v0.9.0", "v1.0.0"] {
            assert_eq!(classify(a, "1.0.0+old"), Some(ResultView::Current))
        }
    }
    #[test]
    fn disabled_and_delay() {
        let c = Cache::default();
        for t in 0..=7 * 24 {
            assert!(!c.due(t * 3600, t * 3600, false, false))
        }
        assert!(c.due(1, 1, false, true));
        assert!(!c.due(29, 29, true, false));
        assert!(c.due(30, 30, true, false));
    }
    #[test]
    fn persist_daily_and_revalidate() {
        let mut c = Cache::default();
        assert_eq!(c.finish(Some(response(304)), 1), ResultView::Failed);
        let result = c.finish(Some(response(200)), 10);
        assert!(matches!(result, ResultView::Available(_)));
        let mut c: Cache = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert!(!c.due(10 + 23 * 3600, 30, true, false));
        assert!(c.due(10 + DAY, 30, true, false));
        assert!(c.due(5, 30, true, false));
        assert_eq!(c.finish(Some(response(304)), 20), result);
        assert_eq!(c.last_success_utc, 20);
    }
    #[test]
    fn reject_headers() {
        for tag in ["", "a", "\"x\r\nHost: example\"", "\"a\"b\""] {
            assert!(!safe_etag(tag))
        }
        assert!(safe_etag("W/\"a\""));
    }
    #[test]
    fn offline_and_limits() {
        let mut c = Cache::default();
        for d in [3600, 21600, 86400, 86400] {
            assert_eq!(c.finish(None, 1), ResultView::Failed);
            assert_eq!(c.next_allowed_utc, d + 1)
        }
        let mut r = response(429);
        r.retry = Some(200);
        assert_eq!(c.finish(Some(r), 100), ResultView::Limited);
        assert!(!c.due(199, 100, false, true));
        assert!(c.due(200, 100, false, true));
    }
    #[test]
    fn reject_responses() {
        let mut c = Cache::default();
        for code in [301, 403, 404, 500] {
            assert_eq!(c.finish(Some(response(code)), 100), ResultView::Failed)
        }
        for body in [
            vec![0; LIMIT + 1],
            br#"{"tag_name":"2.0.0","draft":true,"prerelease":false}"#.to_vec(),
            br#"{"tag_name":"2.0.0","draft":false,"prerelease":true}"#.to_vec(),
        ] {
            let mut r = response(200);
            r.body = body;
            assert_eq!(c.finish(Some(r), 101), ResultView::Failed);
        }
        assert_eq!(c.last_success_utc, 0);
    }
}

/// Explicit network smoke test. Excluded from offline workspace tests.
#[cfg(all(test, feature = "online-test"))]
#[ignore = "explicit GitHub network request"]
#[test]
fn github_latest_smoke() {
    let response = http::get(None, &|| true).expect("WinHTTP did not return a response");
    assert_eq!(
        response.status, 200,
        "rate limited = {}, retry UTC = {:?}",
        response.limited, response.retry
    );
    let mut cache = Cache::default();
    cache.finish(Some(response), now());
    let tag = cache.latest_stable_tag.expect("missing stable tag");
    println!("GitHub latest = {tag}");
}

#[cfg(test)]
mod offline {
    use super::*;
    use std::cell::Cell;
    struct Script<'a> {
        ui: &'a Mutex<UiSharedState>,
        step: u64,
        calls: &'a Cell<u32>,
        notices: &'a Cell<u32>,
        epoch: Cell<usize>,
    }
    impl Runtime for Script<'_> {
        fn tick(&mut self) -> bool {
            self.step += 1;
            let mut ui = self.ui.lock().unwrap();
            assert!(!ui.update.busy);
            match self.step {
                1 => ui.update.ready = true,
                2 => {
                    assert_eq!(self.calls.get(), 0);
                    ui.update.manual = true;
                }
                3 => {
                    assert_eq!(ui.update.result, ResultView::Failed);
                    ui.config.auto_check_updates = true;
                    ui.update.generation += 1;
                }
                4 => assert_eq!(self.calls.get(), 1),
                5 => assert_eq!(ui.update.result, ResultView::Failed),
                6 => assert_eq!(ui.update.result, ResultView::Available("v9.10.0".into())),
                7 => {
                    assert_eq!(self.notices.get(), 1);
                    return false;
                }
                _ => unreachable!(),
            }
            true
        }
        fn monotonic(&self) -> Duration {
            Duration::from_secs(self.step * DAY)
        }
        fn utc(&self) -> u64 {
            1_800_000_000 + self.monotonic().as_secs()
        }
        fn epoch(&self) -> Option<usize> {
            Some(self.epoch.get())
        }
        fn get(&self, etag: Option<&str>, valid: &dyn Fn() -> bool) -> Option<Response> {
            assert!(valid());
            assert!(self.ui.lock().unwrap().update.busy);
            self.calls.set(self.calls.get() + 1);
            match self.step {
                2 => None,
                4 => {
                    self.epoch.set(1);
                    assert!(!valid());
                    Some(tests::response(200))
                }
                5 => {
                    assert!(etag.is_none());
                    Some(tests::response(200))
                }
                6 => {
                    assert_eq!(etag, Some("\"test\""));
                    Some(tests::response(304))
                }
                _ => panic!("unexpected network request"),
            }
        }
        fn notify(&self, msg: &str) -> bool {
            assert!(msg.contains("v9.10.0"));
            self.notices.set(self.notices.get() + 1);
            true
        }
    }
    #[test]
    fn disabled_manual_offline_resume_and_conditional_revalidation() {
        let root =
            std::env::temp_dir().join(format!("aigo-fake-update-{}-{}", std::process::id(), now()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("cache.json");
        let ui = Arc::new(Mutex::new(UiSharedState::default()));
        ui.lock().unwrap().config.auto_check_updates = false;
        let (calls, notices) = (Cell::new(0), Cell::new(0));
        run(
            ui.clone(),
            Arc::default(),
            path.clone(),
            Script {
                ui: &ui,
                step: 0,
                calls: &calls,
                notices: &notices,
                epoch: Cell::new(0),
            },
        );
        assert_eq!((calls.get(), notices.get()), (4, 1));
        let cache: Cache = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(cache.last_success_utc, 1_800_000_000 + 6 * DAY);
        assert_eq!(cache.last_notified_tag.as_deref(), Some("v9.10.0"));
        assert_eq!(cache.consecutive_failures, 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn damaged_caches_recover_future_layouts_and_late_responses_are_preserved() {
        struct Once<'a> {
            ui: &'a Mutex<UiSharedState>,
            shutdown: &'a AtomicBool,
            step: u64,
            mode: u8,
            notices: &'a Cell<u32>,
        }
        impl Runtime for Once<'_> {
            fn tick(&mut self) -> bool {
                self.step += 1;
                self.step == 1
            }
            fn monotonic(&self) -> Duration {
                Duration::from_secs(self.step * 31)
            }
            fn utc(&self) -> u64 {
                1_800_000_000
            }
            fn epoch(&self) -> Option<usize> {
                Some(0)
            }
            fn get(&self, etag: Option<&str>, valid: &dyn Fn() -> bool) -> Option<Response> {
                assert!(etag.is_none() && valid());
                match self.mode {
                    3 => {
                        let mut s = self.ui.lock().unwrap();
                        s.config.auto_check_updates = false;
                        s.update.generation += 1;
                    }
                    4 => self.shutdown.store(true, Ordering::Release),
                    _ => (),
                }
                assert_eq!(valid(), self.mode < 3);
                Some(tests::response(200))
            }
            fn notify(&self, _: &str) -> bool {
                self.notices.set(self.notices.get() + 1);
                true
            }
        }
        let root = std::env::temp_dir().join(format!("aigo-cache-recovery-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        for (mode, old) in [
            b"{".as_slice(),
            &[255, 254],
            br#"{"schema_version":22,"etag":{}}"#,
            b"{}",
            b"{}",
        ]
        .into_iter()
        .enumerate()
        {
            let path = root.join(format!("{mode}.json"));
            std::fs::write(&path, old).unwrap();
            let ui = Arc::new(Mutex::new(UiSharedState::default()));
            ui.lock().unwrap().update.ready = true;
            let shutdown = Arc::new(AtomicBool::new(false));
            let notices = Cell::new(0);
            run(
                ui.clone(),
                shutdown.clone(),
                path.clone(),
                Once {
                    ui: &ui,
                    shutdown: &shutdown,
                    step: 0,
                    mode: mode as u8,
                    notices: &notices,
                },
            );
            let data = std::fs::read(&path).unwrap();
            if mode < 2 {
                assert_eq!(
                    serde_json::from_slice::<Cache>(&data)
                        .unwrap()
                        .schema_version,
                    1
                );
                assert_eq!(std::fs::read(path.with_extension("json.bak")).unwrap(), old);
            } else {
                assert_eq!(data, old);
            }
            assert_eq!(notices.get(), u32::from(mode < 3));
            let s = ui.lock().unwrap();
            assert!(!s.update.busy);
            assert_eq!(s.update.last_success.is_empty(), mode >= 3);
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
