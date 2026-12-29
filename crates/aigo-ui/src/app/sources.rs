use super::*;
use crate::Language;
use aigo_telemetry::shared_mem::SENSOR_FIELDS;

fn short(name: &str) -> String {
    if let Some(code) = name
        .strip_prefix("HWiNFO64#")
        .filter(|s| s.len() == 24 && s.is_ascii())
    {
        let n = |i| u32::from_str_radix(&code[i..i + 8], 16).unwrap_or_default();
        format!("HW {:X}·{:X}·{:X}", n(0), n(8), n(16))
    } else {
        name.to_string()
    }
}
impl DesktopPainter {
    pub(super) fn draw_sensor_sources(&mut self, st: &UiSharedState, cx: i32, cy: i32) {
        let lang = st.config.language;
        let labels=match lang{
            Language::ZhCn=>["监测指标","当前读数","实际来源","首选来源","自动","暂无数据","更新已超时","点击首选来源可切换，来源不可用时自动回退。HW 后依次为设备、实例和读数编号。"],
            Language::ZhTw=>["監測指標","目前讀數","實際來源","優先來源","自動","暫無資料","更新已逾時","點擊優先來源可切換，來源無法使用時自動回退。HW 後依序為裝置、實例和讀數編號。"],
            Language::EnUs=>["Metric","Reading","Active source","Preferred source","Auto","Unavailable","Stale","Click a preference to cycle sources. Missing sources fall back automatically. HW shows sensor, instance and reading IDs."],
        };
        let snap = &st.telemetry;
        self.card(cx, cy + 54, 840, 502, 16.);
        for (i, x) in [24, 200, 326, 590].into_iter().enumerate() {
            self.text(
                labels[i],
                cx + x,
                cy + 66,
                165,
                28,
                13.,
                TEXT_MUTED,
                true,
                false,
            );
        }
        for (i, &(key, metric, supported)) in SENSOR_FIELDS.iter().enumerate() {
            let y = cy + 101 + i as i32 * 50;
            let chosen = st.config.sensor_sources.get(key).map(String::as_str);
            let current = snap
                .sensor_sources
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, src)| src.as_str());
            let mut choices = supported.to_vec();
            for (_, id) in snap.sensor_choices.iter().filter(|(k, _)| k == key) {
                if !choices.contains(&id.as_str()) {
                    choices.push(id);
                }
            }
            let next = match chosen {
                None => choices.first(),
                Some(v) => choices
                    .iter()
                    .position(|&c| c == v)
                    .and_then(|j| choices.get(j + 1)),
            };
            let value = snap.metric_by_key(metric, st.config.temp_unit);
            self.text(
                metrics::label(metric, lang),
                cx + 24,
                y,
                170,
                36,
                14.,
                TEXT_PRI,
                true,
                false,
            );
            self.text(&value, cx + 200, y, 120, 36, 14., ACCENT, true, false);
            let active = short(current.unwrap_or(labels[5]));
            self.text(
                &active,
                cx + 326,
                y,
                244,
                36,
                12.5,
                if current.is_some() { GREEN } else { TEXT_MUTED },
                false,
                false,
            );
            self.btn(
                (cx + 576, y, 240, 36),
                &format!("{}   ›", short(chosen.unwrap_or(labels[4]))),
                BG_CTRL,
                HitAction::Send(UiCommand::SetSensorSource(
                    key.into(),
                    next.map(|v| (*v).into()),
                )),
            );
        }
        self.text(
            labels[7],
            cx + 10,
            cy + 563,
            820,
            24,
            12.,
            TEXT_MUTED,
            false,
            false,
        );
        if !snap.stale_sources.is_empty() {
            self.text(
                &format!("{}  ·  {}", labels[6], snap.stale_sources.join(" / ")),
                cx + 10,
                cy + 588,
                820,
                24,
                13.,
                AMBER,
                true,
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sources_cycle_and_stale_status_in_three_languages() {
        for lang in [Language::ZhCn, Language::ZhTw, Language::EnUs] {
            let mut st = UiSharedState {
                route: AppRoute::SystemInfo,
                ..Default::default()
            };
            st.config.language = lang;
            st.telemetry.cpu_temp_c = Some(54.);
            st.telemetry.cpu_power_w = Some(62.);
            st.telemetry.gpu_temp_c = Some(48.);
            st.telemetry.ssd_temp_c = Some(42.);
            st.telemetry.stale_sources = vec!["MSI Afterburner"];
            let hw = "HWiNFO64#0000012A00000001000000F2";
            st.telemetry.sensor_sources = vec![
                ("cpu_temp_c".into(), "LibreHardwareMonitor".into()),
                ("cpu_power_w".into(), "AIDA64".into()),
                ("gpu_temp_c".into(), "NVML".into()),
                ("ssd_temp_c".into(), hw.into()),
            ];
            st.config
                .sensor_sources
                .insert("ssd_temp_c".into(), hw.into());
            let shared = Arc::new(Mutex::new(st));
            let (tx, rx) = mpsc::channel();
            let mut p = DesktopPainter::new(shared, tx);
            p.sync_surface(2240, 1440, 1120, 720, 2.);
            p.repaint_if_needed().unwrap();
            let z = p
                .zones
                .iter()
                .find(|z| matches!(z.action, HitAction::SensorSources))
                .unwrap();
            p.handle_click(z.x + z.w / 2, z.y + z.h / 2);
            let (rgba, w, h) = p.repaint_if_needed().unwrap();
            if let Some(dir) = std::env::var_os("AIGO_TEST_SHOTS") {
                image::save_buffer(
                    std::path::Path::new(&dir).join(format!("sources-{lang:?}.png")),
                    &rgba,
                    w.into(),
                    h.into(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            let zones: Vec<_> = p
                .zones
                .iter()
                .filter(|z| matches!(z.action, HitAction::Send(UiCommand::SetSensorSource(..))))
                .collect();
            assert_eq!(zones.len(), 9);
            let z = zones[0];
            p.handle_click(z.x + z.w / 2, z.y + z.h / 2);
            assert!(
                matches!(rx.try_recv().unwrap(),UiCommand::SetSensorSource(k,Some(v)) if k=="cpu_temp_c" && v=="HWiNFO64")
            );
        }
    }
}
