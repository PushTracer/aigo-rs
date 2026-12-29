//! Local, opt-in schedules. No process names are logged or sent to the network.
use aigo_ui::{AppConfig, UiCommand};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(PartialEq)]
enum Visual {
    Preset(String),
    Media(PathBuf),
}

#[derive(Default)]
pub struct Scenes {
    rule: Option<usize>,
    brightness: Option<u8>,
    visual: Option<Visual>,
    manual: bool,
    since: Option<Instant>,
    failed: HashMap<PathBuf, Instant>,
    epoch: Option<usize>,
    retry: bool,
}

fn matches_time(start: u16, end: u16, minute: u16) -> bool {
    if start == end {
        return true;
    }
    if start < end {
        (start..end).contains(&minute)
    } else {
        minute >= start || minute < end
    }
}

impl Scenes {
    pub fn active(&self) -> bool {
        self.rule.is_some()
    }
    pub fn has_visual(&self) -> bool {
        self.visual.is_some()
    }
    pub fn manual_override(&mut self) {
        self.manual = true;
    }
    pub fn automatic(&self) -> bool {
        !self.manual
    }
    pub fn reset(&mut self) {
        *self = Self::default()
    }
    pub fn pause(&mut self) {
        self.epoch = None;
        self.since = None;
    }
    pub fn invalidate_pending(&mut self) {
        self.retry = true;
    }
    pub fn accepts(
        &self,
        path: &Path,
        epoch: usize,
        current: Option<usize>,
        enabled: bool,
    ) -> bool {
        enabled
            && self.automatic()
            && current == Some(epoch)
            && self.epoch == current
            && matches!(&self.visual, Some(Visual::Media(target)) if target == path)
    }
    pub fn media_failed(&mut self, path: PathBuf, now: Instant) {
        if matches!(&self.visual, Some(Visual::Media(target)) if *target == path) {
            self.failed.insert(path, now);
        }
    }
    pub fn evaluate(
        &mut self,
        cfg: &AppConfig,
        minute: u16,
        app: Option<&str>,
        now: Instant,
        epoch: usize,
    ) -> Vec<UiCommand> {
        if !cfg.scenes_enabled || cfg.scenes.is_empty() || self.manual {
            return vec![];
        }
        let current = cfg
            .scenes
            .iter()
            .enumerate()
            .filter(|(_, s)| matches_time(s.start, s.end, minute))
            .filter(|(_, s)| {
                s.app
                    .as_deref()
                    .is_none_or(|name| app.is_some_and(|a| name.eq_ignore_ascii_case(a)))
            })
            .max_by_key(|(_, s)| s.app.is_some());
        let index = current.map(|(i, _)| i);
        if index != self.rule || self.epoch != Some(epoch) {
            self.rule = index;
            self.epoch = Some(epoch);
            self.since = Some(now);
            self.failed.clear();
        }
        let brightness = current.and_then(|(_, s)| s.brightness);
        let mut cmds = Vec::new();
        if self.brightness != brightness {
            cmds.push(UiCommand::SetBrightness(
                brightness.unwrap_or(cfg.brightness),
            ));
            self.brightness = brightness;
        }
        let visual = current.and_then(|(_, scene)| {
            let list = &scene.playlist;
            if !list.is_empty() {
                let elapsed = now
                    .saturating_duration_since(self.since.unwrap_or(now))
                    .as_secs();
                let idx = (elapsed / scene.seconds.max(5)) as usize % list.len();
                // No path metadata queries on the render thread. Give even a long
                // playlist time to fall through before retrying broken entries.
                let delay = Duration::from_secs(10.max(2 * list.len() as u64));
                self.failed
                    .retain(|_, t| now.saturating_duration_since(*t) < delay);
                if let Some(path) = list
                    .iter()
                    .cycle()
                    .skip(idx)
                    .take(list.len())
                    .find(|p| !self.failed.contains_key(*p))
                {
                    return Some(Visual::Media(path.clone()));
                }
            }
            scene.preset.clone().map(Visual::Preset)
        });
        if self.visual != visual || self.retry {
            self.retry = false;
            cmds.push(match &visual {
                Some(Visual::Media(path)) => UiCommand::ApplyMediaItem(path.clone()),
                Some(Visual::Preset(id)) => UiCommand::ApplyPreset(id.clone()),
                None => UiCommand::ApplyPreset(cfg.active_theme_id.clone()),
            });
            self.visual = visual;
        }
        cmds
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn midnight() {
        assert!(matches_time(1320, 360, 1));
        assert!(matches_time(1320, 360, 1320));
        assert!(!matches_time(1320, 360, 360));
        assert!(!matches_time(1320, 360, 719));
        assert!(matches_time(0, 0, 119));
    }
    #[test]
    fn priority_manual_and_pause() {
        let mut cfg:AppConfig=serde_json::from_str(r#"{"scenes_enabled":true,"scenes":[{"brightness":25},{"app":"game.exe","brightness":80}]}"#).unwrap();
        let mut s = Scenes::default();
        let now = Instant::now();
        assert!(matches!(
            s.evaluate(&cfg, 0, None, now, 1).as_slice(),
            [UiCommand::SetBrightness(25)]
        ));
        assert!(s.evaluate(&cfg, 0, None, now, 1).is_empty());
        assert!(matches!(
            s.evaluate(&cfg, 0, Some("GAME.EXE"), now, 1).as_slice(),
            [UiCommand::SetBrightness(80)]
        ));
        s.manual_override();
        assert!(s.evaluate(&cfg, 0, None, now, 1).is_empty());
        s.reset();
        cfg.scenes_enabled = false;
        assert!(s.evaluate(&cfg, 0, None, now, 1).is_empty());
    }
}

#[test]
fn brightness_only_rule_releases_previous_visual() {
    let cfg:AppConfig=serde_json::from_str(r#"{"scenes_enabled":true,"scenes":[{"start":0,"end":60,"preset":"clock"},{"start":60,"end":120,"brightness":30}]}"#).unwrap();
    let mut scenes = Scenes::default();
    let t = Instant::now();
    scenes.evaluate(&cfg, 0, None, t, 1);
    assert!(scenes.has_visual());
    let restore = scenes.evaluate(&cfg, 60, None, t, 1);
    assert!(matches!(
        restore.as_slice(),
        [UiCommand::SetBrightness(30), UiCommand::ApplyPreset(_)]
    ));
    assert!(!scenes.has_visual());
    assert!(matches!(
        scenes.evaluate(&cfg, 120, None, t, 1).first(),
        Some(UiCommand::SetBrightness(100))
    ));
    assert!(!scenes.active());
}

#[test]
fn playlist_restarts_on_rule_or_session_change_but_not_wall_clock_adjustment() {
    let cfg: AppConfig = serde_json::from_str(
        r#"{"scenes_enabled":true,"scenes":[
        {"start":1320,"end":360,"playlist":["a.gif","b.gif"],"seconds":5},
        {"app":"a.exe","preset":"clock"},
        {"app":"A.exe","playlist":["x.gif","y.gif"],"seconds":5},
        {"app":"b.exe","playlist":["x.gif","z.gif"],"brightness":42}
    ]}"#,
    )
    .unwrap();
    let mut s = Scenes::default();
    let t = Instant::now();
    let mut at = |sec, minute, app, epoch| {
        s.evaluate(&cfg, minute, app, t + Duration::from_secs(sec), epoch)
    };
    let plays = |cmds: Vec<UiCommand>, name: &str| {
        assert!(matches!(cmds.as_slice(),[UiCommand::ApplyMediaItem(p)] if p==Path::new(name)))
    };
    plays(at(0, 1439, None, 1), "a.gif");
    plays(at(5, 0, None, 1), "b.gif");
    assert!(at(6, 1430, None, 1).is_empty());
    plays(at(7, 1430, Some("a.exe"), 1), "x.gif");
    assert!(matches!(
        at(8, 1430, Some("b.exe"), 1).as_slice(),
        [UiCommand::SetBrightness(42)]
    ));
    assert!(matches!(
        at(9, 1430, Some("A.exe"), 1).as_slice(),
        [UiCommand::SetBrightness(100)]
    ));
    plays(at(14, 1431, Some("A.exe"), 1), "y.gif");
    plays(at(114, 1432, Some("A.exe"), 2), "x.gif");
    assert!(matches!(
        at(115, 360, None, 2).as_slice(),
        [UiCommand::ApplyPreset(_)]
    ));
    assert!(at(116, 361, None, 2).is_empty());
}

#[test]
fn failed_playlist_entries_fall_back_and_recover_without_io() {
    let cfg: AppConfig = serde_json::from_str(
        r#"{"scenes_enabled":true,"scenes":[
        {"playlist":["missing.gif","broken.gif"],"seconds":60,"preset":"clock"}
    ]}"#,
    )
    .unwrap();
    let mut s = Scenes::default();
    let now = Instant::now();
    let first = Path::new("missing.gif");
    let second = Path::new("broken.gif");
    s.evaluate(&cfg, 0, None, now, 1);
    assert!(s.accepts(first, 1, Some(1), true));
    for (current, on) in [(Some(2), true), (None, true), (Some(1), false)] {
        assert!(!s.accepts(first, 1, current, on));
    }
    s.media_failed(first.into(), now);
    assert!(
        matches!(s.evaluate(&cfg,0,None,now,1).as_slice(),[UiCommand::ApplyMediaItem(p)] if p==second)
    );
    assert!(!s.accepts(first, 1, Some(1), true));
    s.media_failed(second.into(), now);
    assert!(
        matches!(s.evaluate(&cfg,0,None,now,1).as_slice(),[UiCommand::ApplyPreset(id)] if id=="clock")
    );
    assert!(s
        .evaluate(&cfg, 0, None, now + Duration::from_secs(9), 1)
        .is_empty());
    assert!(
        matches!(s.evaluate(&cfg,0,None,now+Duration::from_secs(10),1).as_slice(),[UiCommand::ApplyMediaItem(p)] if p==first)
    );
    s.pause();
    assert!(!s.accepts(first, 1, Some(1), true));
    s.invalidate_pending();
    assert_eq!(s.evaluate(&cfg, 0, None, now, 2).len(), 1);
    s.manual_override();
    assert!(!s.accepts(first, 2, Some(2), true));
}
