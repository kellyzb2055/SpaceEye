use serde::{Deserialize, Serialize};

use crate::config_types::{ImageSource, SatelliteView};
use crate::localization::{t_fmt, Language};

/// Custom view IDs start here so they never collide with satellite config IDs.
pub const CUSTOM_VIEW_ID_OFFSET: i64 = 1_000_000;

/// Smallest width or height a crop region can have, as a fraction of the image.
pub const MIN_CROP_SIZE: f64 = 0.1;

/// Region of an image with values as fractions (0.0 to 1.0) of width/height.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CropRegion {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Default for CropRegion {
    fn default() -> Self {
        Self {
            x: 0.25,
            y: 0.25,
            width: 0.5,
            height: 0.5,
        }
    }
}

/// Region of an image in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PixelRegion {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// A user-defined crop of a satellite's full disk view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomView {
    pub id: i64,
    pub name: String,
    pub source_view_id: i64,
    pub crop: CropRegion,
}

/// Part of a crop region being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropDragTarget {
    Move,
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
}

pub fn clamp(value: f64, min: f64, max: f64) -> f64 {
    value.max(min).min(max)
}

pub fn is_custom_view_id(view_id: i64) -> bool {
    view_id >= CUSTOM_VIEW_ID_OFFSET
}

/// Returns a custom view ID that has never been used before.
pub fn get_next_custom_view_id(custom_views: &[CustomView], next_id: i64) -> i64 {
    let max_existing = custom_views.iter().map(|v| v.id + 1).max().unwrap_or(0);
    CUSTOM_VIEW_ID_OFFSET.max(next_id).max(max_existing)
}

/// Generates "Custom {number}" using the lowest unused number.
pub fn get_new_custom_view_name(custom_views: &[CustomView], lang: Language) -> String {
    let mut n = 1usize;
    loop {
        let candidate = t_fmt(lang, "Custom {number}", &[("number", &n.to_string())]);
        if !custom_views.iter().any(|v| v.name == candidate) {
            return candidate;
        }
        n += 1;
    }
}

pub fn is_full_disk_view(view: &SatelliteView) -> bool {
    view.name.trim().eq_ignore_ascii_case("full disk")
}

pub fn get_largest_image_source(view: &SatelliteView) -> Option<&ImageSource> {
    view.image_sources
        .iter()
        .max_by_key(|s| (s.dimensions[0] as u64) * (s.dimensions[1] as u64))
}

pub fn get_image_source_with_width(view: &SatelliteView, min_width: u32) -> Option<&ImageSource> {
    let mut sources: Vec<&ImageSource> = view.image_sources.iter().collect();
    sources.sort_by_key(|s| s.dimensions[0]);
    sources
        .iter()
        .copied()
        .find(|s| s.dimensions[0] >= min_width)
        .or_else(|| sources.last().copied())
}

/// Forces a crop region to stay within `[0, 1]` and be at least `MIN_CROP_SIZE`.
pub fn sanitize_crop_region(crop: CropRegion) -> CropRegion {
    let finite = |v: f64, fallback: f64| if v.is_finite() { v } else { fallback };
    let width = clamp(finite(crop.width, 1.0), MIN_CROP_SIZE, 1.0);
    let height = clamp(finite(crop.height, 1.0), MIN_CROP_SIZE, 1.0);
    CropRegion {
        x: clamp(finite(crop.x, 0.0), 0.0, 1.0 - width),
        y: clamp(finite(crop.y, 0.0), 0.0, 1.0 - height),
        width,
        height,
    }
}

/// Converts a normalized crop region to pixel coordinates within an image.
pub fn crop_region_to_pixels(crop: CropRegion, image_width: u32, image_height: u32) -> PixelRegion {
    let w_f = image_width as f64;
    let h_f = image_height as f64;
    let x = clamp((crop.x * w_f).round(), 0.0, (image_width.saturating_sub(1)) as f64) as i32;
    let y = clamp((crop.y * h_f).round(), 0.0, (image_height.saturating_sub(1)) as f64) as i32;
    let max_w = (image_width as i32 - x).max(1) as f64;
    let max_h = (image_height as i32 - y).max(1) as f64;
    PixelRegion {
        x,
        y,
        width: clamp((crop.width * w_f).round(), 1.0, max_w) as u32,
        height: clamp((crop.height * h_f).round(), 1.0, max_h) as u32,
    }
}

/// Computes the crop region resulting from dragging part of it.
pub fn drag_crop_region(
    start: CropRegion,
    target: CropDragTarget,
    dx: f64,
    dy: f64,
) -> CropRegion {
    if target == CropDragTarget::Move {
        return CropRegion {
            x: clamp(start.x + dx, 0.0, 1.0 - start.width),
            y: clamp(start.y + dy, 0.0, 1.0 - start.height),
            ..start
        };
    }

    let mut left = start.x;
    let mut top = start.y;
    let mut right = start.x + start.width;
    let mut bottom = start.y + start.height;

    if matches!(target, CropDragTarget::W | CropDragTarget::NW | CropDragTarget::SW) {
        left = clamp(left + dx, 0.0, right - MIN_CROP_SIZE);
    }
    if matches!(target, CropDragTarget::E | CropDragTarget::NE | CropDragTarget::SE) {
        right = clamp(right + dx, left + MIN_CROP_SIZE, 1.0);
    }
    if matches!(target, CropDragTarget::N | CropDragTarget::NW | CropDragTarget::NE) {
        top = clamp(top + dy, 0.0, bottom - MIN_CROP_SIZE);
    }
    if matches!(target, CropDragTarget::S | CropDragTarget::SW | CropDragTarget::SE) {
        bottom = clamp(bottom + dy, top + MIN_CROP_SIZE, 1.0);
    }

    CropRegion {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

/// Returns a centered crop region with the requested aspect ratio.
pub fn get_centered_crop_region(aspect_ratio: f64, size: f64) -> CropRegion {
    let ratio = if aspect_ratio.is_finite() && aspect_ratio > 0.0 {
        aspect_ratio
    } else {
        1.0
    };
    let width = if ratio >= 1.0 { size } else { size * ratio };
    let height = if ratio >= 1.0 { size / ratio } else { size };
    sanitize_crop_region(CropRegion {
        x: (1.0 - width) / 2.0,
        y: (1.0 - height) / 2.0,
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_crop_region_clamps_bounds() {
        let out = sanitize_crop_region(CropRegion {
            x: 0.95,
            y: -0.2,
            width: 0.02,
            height: 2.0,
        });
        assert!((out.width - MIN_CROP_SIZE).abs() < 1e-9);
        assert!((out.height - 1.0).abs() < 1e-9);
        assert!((out.x - 0.9).abs() < 1e-9);
        assert!((out.y - 0.0).abs() < 1e-9);
    }

    #[test]
    fn test_crop_region_to_pixels() {
        let px = crop_region_to_pixels(
            CropRegion {
                x: 0.25,
                y: 0.5,
                width: 0.5,
                height: 0.25,
            },
            1000,
            800,
        );
        assert_eq!(
            px,
            PixelRegion {
                x: 250,
                y: 400,
                width: 500,
                height: 200
            }
        );
    }

    #[test]
    fn test_drag_crop_region_move_and_resize() {
        let start = CropRegion {
            x: 0.2,
            y: 0.2,
            width: 0.4,
            height: 0.4,
        };
        let moved = drag_crop_region(start, CropDragTarget::Move, 0.9, -0.5);
        assert!((moved.x - 0.6).abs() < 1e-9);
        assert!((moved.y - 0.0).abs() < 1e-9);

        let resized = drag_crop_region(start, CropDragTarget::SE, -0.35, 0.5);
        assert!((resized.width - MIN_CROP_SIZE).abs() < 1e-9);
        assert!((resized.height - 0.8).abs() < 1e-9);
    }

    #[test]
    fn test_next_custom_view_id_never_reuses() {
        let views = vec![CustomView {
            id: 1_000_002,
            name: "Custom 1".into(),
            source_view_id: 0,
            crop: CropRegion::default(),
        }];
        assert_eq!(get_next_custom_view_id(&views, 1_000_005), 1_000_005);
        assert_eq!(get_next_custom_view_id(&views, 0), 1_000_003);
    }
}
