use super::*;
use crate::Language;

const LABELS: &[(&str, &str, &str)] = &[
    ("cpu_usage", "CPU 使用率", "CPU usage"),
    ("cpu_freq", "CPU 頻率", "CPU frequency"),
    ("cpu_temp", "CPU 溫度", "CPU temperature"),
    ("cpu_power", "CPU 功耗", "CPU power"),
    ("cpu_fan", "CPU 風扇", "CPU fan"),
    ("gpu_temp", "GPU 溫度", "GPU temperature"),
    ("gpu_usage", "GPU 負載", "GPU usage"),
    ("gpu_power", "GPU 功耗", "GPU power"),
    ("gpu_freq", "GPU 核心頻率", "GPU clock"),
    ("gpu_mem_freq", "顯示記憶體頻率", "VRAM clock"),
    ("gpu_mem", "顯示記憶體用量", "VRAM used"),
    ("gpu_mem_pct", "顯示記憶體占比", "VRAM usage"),
    ("gpu_mem_util", "記憶體控制器負載", "Memory controller load"),
    ("gpu_fan", "GPU 風扇", "GPU fan"),
    ("gpu_hotspot", "GPU 熱點", "GPU hotspot"),
    ("gpu_pstate", "GPU 功耗檔位", "GPU power state"),
    ("mem_usage", "記憶體使用率", "Memory usage"),
    ("mem_used", "已用記憶體", "Memory used"),
    ("mem_free", "可用記憶體", "Free memory"),
    ("disk_usage", "磁碟使用率", "Disk usage"),
    ("net_rx", "網路下載", "Network download"),
    ("net_tx", "網路上傳", "Network upload"),
    ("pump_rpm", "水泵轉速", "Pump speed"),
    ("fps", "遊戲幀率", "Game FPS"),
    ("ssd_temp", "固態硬碟溫度", "SSD temperature"),
    ("clock_hm", "時間 HH:MM", "Time HH:MM"),
    ("clock_hms", "時間 HH:MM:SS", "Time HH:MM:SS"),
    ("date", "日期", "Date"),
    ("uptime", "運行時間", "Uptime"),
];

pub(super) fn label(key: &str, lang: Language) -> &'static str {
    let Some(&(_, tw, en)) = LABELS.iter().find(|row| row.0 == key) else {
        return "—";
    };
    match lang {
        Language::ZhCn => aigo_telemetry::metric_label_zh(key),
        Language::ZhTw => tw,
        Language::EnUs => en,
    }
}

pub(super) fn searchable(kind: &WidgetKind) -> bool {
    matches!(
        kind,
        WidgetKind::Metric { .. }
            | WidgetKind::ProgressBar { .. }
            | WidgetKind::ArcGauge { .. }
            | WidgetKind::Sparkline { .. }
    )
}

pub(super) fn results(query: &str, kind: &WidgetKind) -> Vec<&'static str> {
    let q = query.trim().to_ascii_lowercase();
    let mut keys = Vec::new();
    for &(key, tw, en) in LABELS {
        if !matches!(kind, WidgetKind::Metric { .. })
            && matches!(
                key,
                "clock_hm" | "clock_hms" | "date" | "uptime" | "gpu_pstate"
            )
        {
            continue;
        }
        let words = [key, aigo_telemetry::metric_label_zh(key), tw, en];
        if words.iter().any(|word| word.eq_ignore_ascii_case(&q)) {
            keys.insert(0, key);
        } else if words
            .iter()
            .any(|word| word.to_ascii_lowercase().contains(&q))
        {
            keys.push(key);
        }
    }
    keys
}

#[test]
fn every_catalogue_entry_is_searchable_in_all_languages() {
    let kind = WidgetKind::Metric {
        key: String::new(),
        prefix: String::new(),
        suffix: String::new(),
        font_size: 12,
        color: [0; 3],
    };
    for &(key, _, _) in aigo_telemetry::METRIC_CATALOG {
        for lang in [Language::ZhCn, Language::ZhTw, Language::EnUs] {
            let text = label(key, lang);
            assert_ne!(text, "—");
            assert!(results(text, &kind).contains(&key));
        }
    }
    assert_eq!(results("Gpu TEM", &kind), ["gpu_temp"]);
    let kind = WidgetKind::Sparkline {
        key: "gpu_temp".into(),
        color: [0; 3],
        fill_alpha: 80,
    };
    assert!(results("clock_hm", &kind).is_empty());
}
