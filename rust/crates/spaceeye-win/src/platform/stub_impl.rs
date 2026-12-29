use std::path::Path;

use spaceeye_core::display_targets::DisplayInfo;
use spaceeye_core::localization::Language;
use spaceeye_core::wallpaper_layout::{DisplayGeometry, DisplayRectangle};
use spaceeye_core::ScalingOption;

use super::ConnectedDisplay;

pub fn detect_system_language() -> Language {
    Language::detect_system()
}

pub fn ensure_single_instance(_mutex_name: &str) -> bool {
    true
}

pub fn trim_memory() {}

pub fn focus_ui_window() -> bool {
    false
}

pub fn stop_daemon() {}

pub fn run_tray_daemon(
    _lang: Language,
    _on_open_ui: impl Fn() + Send + Sync + 'static,
    _on_quit: impl Fn() + Send + Sync + 'static,
) {
}

pub fn enumerate_displays() -> Vec<ConnectedDisplay> {
    vec![ConnectedDisplay {
        info: DisplayInfo {
            id: 0,
            label: "Simulated Display".into(),
            width: 1920,
            height: 1080,
            is_internal: false,
        },
        geometry: DisplayGeometry {
            id: Some(0),
            bounds: DisplayRectangle {
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0,
            },
            work_area: DisplayRectangle {
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 1032.0,
            },
            scale_factor: 1.0,
        },
        monitor_index: 0,
    }]
}

pub fn set_wallpaper(
    monitor_index: usize,
    path: &Path,
    scaling: ScalingOption,
) -> Result<(), String> {
    tracing::info!(
        "[stub] set_wallpaper monitor={} path={} scaling={:?}",
        monitor_index,
        path.display(),
        scaling
    );
    Ok(())
}

pub fn set_start_on_login(enabled: bool) -> Result<(), String> {
    tracing::info!("[stub] set_start_on_login enabled={enabled}");
    Ok(())
}
