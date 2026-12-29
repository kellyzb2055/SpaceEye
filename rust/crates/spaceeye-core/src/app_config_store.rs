use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::custom_views::{
    get_new_custom_view_name, get_next_custom_view_id, sanitize_crop_region, CropRegion, CustomView,
};
use crate::display_targets::{
    enable_unknown_displays, save_display_choice, DisplayChoice, DisplayInfo, WallpaperTargetMode,
};
use crate::errors::Result;
use crate::localization::Language;
use crate::wallpaper_layout::{sanitize_fit_scale, DEFAULT_FIT_SCALE};

/// Persistent application configuration.
///
/// Field names match the `electron-store` JSON keys used by SpaceEye Electron
/// so existing user settings can be migrated seamlessly.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(rename = "CURRENT_VIEW_ID", default)]
    pub current_view_id: Option<i64>,

    #[serde(rename = "START_ON_LOGIN", default)]
    pub start_on_login: Option<bool>,

    #[serde(rename = "FIRST_RUN", default = "default_true")]
    pub first_run: bool,

    #[serde(rename = "AUTO_UPDATE", default = "default_true")]
    pub auto_update: bool,

    #[serde(rename = "FULL_DISK_SCALE", default = "default_fit_scale")]
    pub full_disk_scale: f64,

    #[serde(rename = "WALLPAPER_TARGET_MODE", default)]
    pub wallpaper_target_mode: WallpaperTargetMode,

    #[serde(rename = "DISPLAY_CHOICES", default)]
    pub display_choices: Vec<DisplayChoice>,

    #[serde(rename = "CUSTOM_VIEWS", default)]
    pub custom_views: Vec<CustomView>,

    #[serde(rename = "NEXT_CUSTOM_VIEW_ID", default)]
    pub next_custom_view_id: i64,
}

fn default_true() -> bool {
    true
}

fn default_fit_scale() -> f64 {
    DEFAULT_FIT_SCALE
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            current_view_id: None,
            start_on_login: None,
            first_run: true,
            auto_update: true,
            full_disk_scale: DEFAULT_FIT_SCALE,
            wallpaper_target_mode: WallpaperTargetMode::All,
            display_choices: Vec::new(),
            custom_views: Vec::new(),
            next_custom_view_id: 0,
        }
    }
}

impl AppConfig {
    pub fn load(path: &Path) -> Self {
        let Ok(content) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut cfg: Self = serde_json::from_str(&content).unwrap_or_default();
        cfg.full_disk_scale = sanitize_fit_scale(cfg.full_disk_scale);
        cfg
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let data = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, data)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn set_full_disk_scale(&mut self, value: f64) {
        self.full_disk_scale = sanitize_fit_scale(value);
    }

    pub fn add_custom_view(
        &mut self,
        source_view_id: i64,
        crop: CropRegion,
        lang: Language,
    ) -> CustomView {
        let id = get_next_custom_view_id(&self.custom_views, self.next_custom_view_id);
        self.next_custom_view_id = id + 1;
        let view = CustomView {
            id,
            name: get_new_custom_view_name(&self.custom_views, lang),
            source_view_id,
            crop: sanitize_crop_region(crop),
        };
        self.custom_views.push(view.clone());
        view
    }

    pub fn delete_custom_view(&mut self, view_id: i64) -> bool {
        let before = self.custom_views.len();
        self.custom_views.retain(|v| v.id != view_id);
        if self.current_view_id == Some(view_id) {
            self.current_view_id = None;
        }
        self.custom_views.len() != before
    }

    pub fn set_target_mode(&mut self, mode: WallpaperTargetMode, displays: &[DisplayInfo]) {
        if mode == self.wallpaper_target_mode {
            return;
        }
        if mode == WallpaperTargetMode::Selected {
            self.display_choices = enable_unknown_displays(displays, &self.display_choices);
        }
        self.wallpaper_target_mode = mode;
    }

    pub fn set_display_enabled(
        &mut self,
        displays: &[DisplayInfo],
        display_id: i64,
        is_enabled: bool,
    ) {
        self.display_choices =
            save_display_choice(displays, &self.display_choices, display_id, is_enabled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_roundtrip_and_electron_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");

        let mut cfg = AppConfig::default();
        cfg.current_view_id = Some(2);
        cfg.set_full_disk_scale(0.85);
        let cv = cfg.add_custom_view(0, CropRegion::default(), Language::En);
        assert_eq!(cv.name, "Custom 1");
        cfg.save(&path).unwrap();

        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"CURRENT_VIEW_ID\": 2"));
        assert!(raw.contains("\"FULL_DISK_SCALE\": 0.85"));

        let loaded = AppConfig::load(&path);
        assert_eq!(loaded.current_view_id, Some(2));
        assert_eq!(loaded.custom_views.len(), 1);
    }
}
