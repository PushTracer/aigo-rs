//! Native `mirui 0.65` desktop UI, i18n, config persistence, and shared view state.

pub mod app;
pub mod config;
pub mod i18n;
pub mod state;

pub use app::launch_desktop_app;
pub use config::AppConfig;
pub use i18n::{Language, UiStrings};
pub use state::{AppRoute, UiCommand, UiSharedState};

#[cfg(test)]
mod tests {
    use super::*;
    use aigo_telemetry::TempUnit;

    #[test]
    fn i18n_language_cycle_and_strings() {
        let mut lang = Language::ZhCn;
        lang = lang.next();
        assert_eq!(lang, Language::ZhTw);
        lang = lang.next();
        assert_eq!(lang, Language::EnUs);
        lang = lang.next();
        assert_eq!(lang, Language::ZhCn);

        assert!(!UiStrings::for_lang(Language::EnUs).nav_overview.is_empty());
        assert!(!UiStrings::localized_title(Language::ZhCn).is_empty());
    }

    #[test]
    fn app_config_json_persistence() {
        let path = std::env::temp_dir().join("aigo_ui_cfg_test.json");
        let _ = std::fs::remove_file(&path);

        let cfg = AppConfig {
            brightness: 77,
            temp_unit: TempUnit::Fahrenheit,
            language: Language::EnUs,
            auto_check_updates: false,
            ..Default::default()
        };
        cfg.save(&path).expect("save config");

        let loaded = AppConfig::load_or_default(&path);
        assert_eq!(loaded.brightness, 77);
        assert!(!loaded.auto_check_updates);
        assert_eq!(loaded.temp_unit, TempUnit::Fahrenheit);
        assert_eq!(loaded.language, Language::EnUs);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ui_shared_state_logs_and_routes() {
        let mut st = UiSharedState::default();
        assert_eq!(AppRoute::ALL.len(), 5);
        assert_eq!(st.route, AppRoute::Overview);
        for i in 0..80 {
            st.push_log(format!("line {i}"));
        }
        assert!(st.logs.len() <= 64);
        assert_eq!(st.logs.back().map(String::as_str), Some("line 79"));
    }
}
