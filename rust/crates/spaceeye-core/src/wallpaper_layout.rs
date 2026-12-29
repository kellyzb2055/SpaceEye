use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::config_types::ScalingOption;
use crate::custom_views::{clamp, PixelRegion};

pub const MIN_FIT_SCALE: f64 = 0.5;
pub const MAX_FIT_SCALE: f64 = 1.0;
pub const DEFAULT_FIT_SCALE: f64 = 1.0;
pub const SAFE_AREA_TOLERANCE: f64 = 16.0;
const MIN_SAFE_AREA_FRACTION: f64 = 0.5;
const COMPOSER_VERSION: u32 = 1;
const LAYOUT_HASH_LENGTH: usize = 10;

/// Size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PixelSize {
    pub width: u32,
    pub height: u32,
}

/// Rectangle in display coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DisplayRectangle {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Display geometry required to compose its wallpaper.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DisplayGeometry {
    pub id: Option<i64>,
    pub bounds: DisplayRectangle,
    pub work_area: DisplayRectangle,
    pub scale_factor: f64,
}

/// How a source image is cropped and placed onto a black canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WallpaperLayout {
    pub canvas: PixelSize,
    pub source: PixelRegion,
    pub target: PixelRegion,
}

pub fn sanitize_fit_scale(value: f64) -> f64 {
    if !value.is_finite() {
        return DEFAULT_FIT_SCALE;
    }
    clamp(value, MIN_FIT_SCALE, MAX_FIT_SCALE)
}

pub fn get_display_canvas(display: &DisplayGeometry) -> PixelSize {
    PixelSize {
        width: (display.bounds.width * display.scale_factor).round().max(1.0) as u32,
        height: (display.bounds.height * display.scale_factor).round().max(1.0) as u32,
    }
}

pub fn get_display_safe_area(display: &DisplayGeometry) -> PixelRegion {
    let canvas = get_display_canvas(display);
    let sf = display.scale_factor;
    let cw = canvas.width as f64;
    let ch = canvas.height as f64;

    let left = clamp(
        ((display.work_area.x - display.bounds.x) * sf).round(),
        0.0,
        cw,
    );
    let top = clamp(
        ((display.work_area.y - display.bounds.y) * sf).round(),
        0.0,
        ch,
    );
    let right = clamp(
        ((display.work_area.x + display.work_area.width - display.bounds.x) * sf).round(),
        left,
        cw,
    );
    let bottom = clamp(
        ((display.work_area.y + display.work_area.height - display.bounds.y) * sf).round(),
        top,
        ch,
    );

    if (right - left) < cw * MIN_SAFE_AREA_FRACTION
        || (bottom - top) < ch * MIN_SAFE_AREA_FRACTION
    {
        return PixelRegion {
            x: 0,
            y: 0,
            width: canvas.width,
            height: canvas.height,
        };
    }

    PixelRegion {
        x: left as i32,
        y: top as i32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    }
}

pub fn stabilize_safe_area(
    previous: Option<PixelRegion>,
    current: PixelRegion,
    tolerance: f64,
) -> PixelRegion {
    let Some(prev) = previous else {
        return current;
    };
    let prev_edges = [
        prev.x,
        prev.y,
        prev.x + prev.width as i32,
        prev.y + prev.height as i32,
    ];
    let curr_edges = [
        current.x,
        current.y,
        current.x + current.width as i32,
        current.y + current.height as i32,
    ];
    if prev_edges
        .iter()
        .zip(curr_edges.iter())
        .all(|(p, c)| ((*p - *c).abs() as f64) <= tolerance)
    {
        prev
    } else {
        current
    }
}

pub fn compute_wallpaper_layout(
    image: PixelSize,
    canvas: PixelSize,
    safe_area: PixelRegion,
    scaling: ScalingOption,
    fit_scale: f64,
) -> WallpaperLayout {
    if scaling == ScalingOption::Fill {
        let canvas_ratio = canvas.width as f64 / canvas.height as f64;
        let mut width = image.width;
        let mut height = image.height;
        if (image.width as f64 / image.height as f64) > canvas_ratio {
            width = clamp(
                (image.height as f64 * canvas_ratio).round(),
                1.0,
                image.width as f64,
            ) as u32;
        } else {
            height = clamp(
                (image.width as f64 / canvas_ratio).round(),
                1.0,
                image.height as f64,
            ) as u32;
        }
        return WallpaperLayout {
            canvas,
            source: PixelRegion {
                x: ((image.width - width) as f64 / 2.0).round() as i32,
                y: ((image.height - height) as f64 / 2.0).round() as i32,
                width,
                height,
            },
            target: PixelRegion {
                x: 0,
                y: 0,
                width: canvas.width,
                height: canvas.height,
            },
        };
    }

    let scale = (safe_area.width as f64 / image.width as f64)
        .min(safe_area.height as f64 / image.height as f64)
        * sanitize_fit_scale(fit_scale);
    let width = clamp(
        (image.width as f64 * scale).round(),
        1.0,
        safe_area.width as f64,
    ) as u32;
    let height = clamp(
        (image.height as f64 * scale).round(),
        1.0,
        safe_area.height as f64,
    ) as u32;

    WallpaperLayout {
        canvas,
        source: PixelRegion {
            x: 0,
            y: 0,
            width: image.width,
            height: image.height,
        },
        target: PixelRegion {
            x: safe_area.x + ((safe_area.width - width) as f64 / 2.0).round() as i32,
            y: safe_area.y + ((safe_area.height - height) as f64 / 2.0).round() as i32,
            width,
            height,
        },
    }
}

pub fn get_wallpaper_layout_key(
    canvas: PixelSize,
    safe_area: PixelRegion,
    scaling: ScalingOption,
    fit_scale: f64,
) -> String {
    if scaling == ScalingOption::Fill {
        return format!("fill:{}x{}", canvas.width, canvas.height);
    }
    format!(
        "fit:{}x{}:{},{},{}x{}:{:.3}",
        canvas.width,
        canvas.height,
        safe_area.x,
        safe_area.y,
        safe_area.width,
        safe_area.height,
        sanitize_fit_scale(fit_scale)
    )
}

/// Computes the deterministic layout hash suffix matching `src/main/wallpaper_composer.ts`.
pub fn get_layout_hash(layout_key: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("{COMPOSER_VERSION}:{layout_key}").as_bytes());
    let digest = hasher.finalize();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    hex[..LAYOUT_HASH_LENGTH].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fit_layout_respects_taskbar_safe_area_and_scale() {
        let canvas = PixelSize {
            width: 1920,
            height: 1080,
        };
        let safe = PixelRegion {
            x: 0,
            y: 0,
            width: 1920,
            height: 1032,
        };
        let layout = compute_wallpaper_layout(
            PixelSize {
                width: 2000,
                height: 2000,
            },
            canvas,
            safe,
            ScalingOption::Fit,
            0.8,
        );
        // 1032 * 0.8 = 825.6 -> 826
        assert_eq!(layout.target.width, 826);
        assert_eq!(layout.target.height, 826);
        assert_eq!(layout.target.x, (1920 - 826) / 2);
        assert_eq!(layout.target.y, (1032 - 826) / 2);
    }

    #[test]
    fn test_fill_layout_crops_center() {
        let layout = compute_wallpaper_layout(
            PixelSize {
                width: 2000,
                height: 2000,
            },
            PixelSize {
                width: 1920,
                height: 1080,
            },
            PixelRegion {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            ScalingOption::Fill,
            1.0,
        );
        assert_eq!(layout.source.width, 2000);
        assert_eq!(layout.source.height, 1125);
        assert_eq!(layout.target.width, 1920);
        assert_eq!(layout.target.height, 1080);
    }

    #[test]
    fn test_layout_key_and_hash_stability() {
        let key = get_wallpaper_layout_key(
            PixelSize {
                width: 1920,
                height: 1080,
            },
            PixelRegion {
                x: 0,
                y: 0,
                width: 1920,
                height: 1032,
            },
            ScalingOption::Fit,
            1.0,
        );
        assert_eq!(key, "fit:1920x1080:0,0,1920x1032:1.000");
        assert_eq!(get_layout_hash(&key).len(), 10);
    }
}
