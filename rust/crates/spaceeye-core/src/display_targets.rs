use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Where SpaceEye sets the wallpaper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WallpaperTargetMode {
    /// On every connected display.
    #[default]
    All,
    /// Only on displays enabled by the user.
    Selected,
}

/// Information describing a connected display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayInfo {
    pub id: i64,
    #[serde(default)]
    pub label: String,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub is_internal: bool,
}

/// Saved enable/disable choice for a display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayChoice {
    pub id: i64,
    #[serde(default)]
    pub label: String,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub is_internal: bool,
    pub is_enabled: bool,
}

impl DisplayChoice {
    pub fn from_info(info: &DisplayInfo, is_enabled: bool) -> Self {
        Self {
            id: info.id,
            label: info.label.clone(),
            width: info.width,
            height: info.height,
            is_internal: info.is_internal,
            is_enabled,
        }
    }

    pub fn as_info(&self) -> DisplayInfo {
        DisplayInfo {
            id: self.id,
            label: self.label.clone(),
            width: self.width,
            height: self.height,
            is_internal: self.is_internal,
        }
    }
}

fn looks_like_same_display(a: &DisplayInfo, b: &DisplayInfo) -> bool {
    if a.is_internal != b.is_internal || a.label != b.label {
        return false;
    }
    !a.label.is_empty() || (a.width == b.width && a.height == b.height)
}

/// Matches connected displays against saved display choices.
pub fn match_display_choices(displays: &[DisplayInfo], saved: &[DisplayChoice]) -> Vec<Option<usize>> {
    let mut matches = vec![None; displays.len()];
    let mut used = HashSet::new();

    // First pass: exact ID match.
    for (i, display) in displays.iter().enumerate() {
        if let Some(j) = saved
            .iter()
            .enumerate()
            .position(|(j, choice)| !used.contains(&j) && choice.id == display.id)
        {
            matches[i] = Some(j);
            used.insert(j);
        }
    }

    // Second pass: fuzzy hardware match.
    for (i, display) in displays.iter().enumerate() {
        if matches[i].is_some() {
            continue;
        }
        if let Some(j) = saved.iter().enumerate().position(|(j, choice)| {
            !used.contains(&j) && looks_like_same_display(display, &choice.as_info())
        }) {
            matches[i] = Some(j);
            used.insert(j);
        }
    }

    matches
}

pub fn get_enabled_displays(
    mode: WallpaperTargetMode,
    displays: &[DisplayInfo],
    saved: &[DisplayChoice],
) -> Vec<bool> {
    if mode == WallpaperTargetMode::All {
        return vec![true; displays.len()];
    }
    match_display_choices(displays, saved)
        .into_iter()
        .map(|idx| idx.map(|j| saved[j].is_enabled).unwrap_or(false))
        .collect()
}

pub fn save_display_choice(
    displays: &[DisplayInfo],
    saved: &[DisplayChoice],
    display_id: i64,
    is_enabled: bool,
) -> Vec<DisplayChoice> {
    let Some(display_index) = displays.iter().position(|d| d.id == display_id) else {
        return saved.to_vec();
    };
    let choice = DisplayChoice::from_info(&displays[display_index], is_enabled);
    let saved_index = match_display_choices(displays, saved)[display_index];
    let mut next = saved.to_vec();
    match saved_index {
        Some(idx) => next[idx] = choice,
        None => next.push(choice),
    }
    next
}

pub fn enable_unknown_displays(
    displays: &[DisplayInfo],
    saved: &[DisplayChoice],
) -> Vec<DisplayChoice> {
    let matches = match_display_choices(displays, saved);
    let mut next = saved.to_vec();
    for (i, display) in displays.iter().enumerate() {
        if matches[i].is_none() {
            next.push(DisplayChoice::from_info(display, true));
        }
    }
    next
}

/// On Windows there is no per-virtual-desktop wallpaper API, so `has_desktops` is false.
pub fn should_set_wallpaper(
    mode: WallpaperTargetMode,
    is_enabled: bool,
    has_desktops: bool,
    is_showing_our_wallpaper: bool,
    is_requested: bool,
) -> bool {
    if mode == WallpaperTargetMode::All {
        return true;
    }
    if !is_enabled {
        return false;
    }
    if !has_desktops {
        return true;
    }
    is_showing_our_wallpaper || is_requested
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_all_mode_enables_every_display() {
        let displays = vec![
            DisplayInfo {
                id: 1,
                label: "Primary".into(),
                width: 2560,
                height: 1440,
                is_internal: false,
            },
            DisplayInfo {
                id: 2,
                label: "Secondary".into(),
                width: 1920,
                height: 1080,
                is_internal: false,
            },
        ];
        assert_eq!(
            get_enabled_displays(WallpaperTargetMode::All, &displays, &[]),
            vec![true, true]
        );
    }

    #[test]
    fn test_selected_mode_and_fallback_match() {
        let saved = vec![DisplayChoice {
            id: 99,
            label: "DELL U2720Q".into(),
            width: 3840,
            height: 2160,
            is_internal: false,
            is_enabled: true,
        }];
        let displays = vec![DisplayInfo {
            id: 1,
            label: "DELL U2720Q".into(),
            width: 3840,
            height: 2160,
            is_internal: false,
        }];
        assert_eq!(
            get_enabled_displays(WallpaperTargetMode::Selected, &displays, &saved),
            vec![true]
        );
    }
}
