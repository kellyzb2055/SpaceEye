use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImage, Rgb, RgbImage};

use crate::config_types::ScalingOption;
use crate::custom_views::{crop_region_to_pixels, CropRegion, PixelRegion};
use crate::errors::{CoreError, Result};
use crate::wallpaper_layout::{
    compute_wallpaper_layout, get_display_canvas, get_display_safe_area, get_layout_hash,
    get_wallpaper_layout_key, stabilize_safe_area, DisplayGeometry, PixelSize, SAFE_AREA_TOLERANCE,
};

pub const WALLPAPER_JPEG_QUALITY: u8 = 95;
pub const THUMBNAIL_JPEG_QUALITY: u8 = 85;
pub const THUMBNAIL_WIDTH: u32 = 400;
pub const THUMBNAIL_HEIGHT: u32 = 240;

/// Computes the cached composed wallpaper path matching `wallpaper_composer.ts`.
pub fn get_composed_wallpaper_path(source_path: &Path, layout_key: &str) -> PathBuf {
    let hash = get_layout_hash(layout_key);
    let stem = source_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("wallpaper");
    let dir = source_path.parent().unwrap_or_else(|| Path::new("."));
    dir.join(format!("{stem}-{hash}.jpg"))
}

fn encode_jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>> {
    let rgb = img.to_rgb8();
    let mut buf = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut buf, quality);
    encoder.encode_image(&rgb)?;
    Ok(buf)
}

fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = PathBuf::from(format!("{}.download", dest.display()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, dest)?;
    Ok(())
}

/// Composes a satellite image onto a black canvas sized exactly to the display.
pub fn compose_wallpaper(
    source_path: &Path,
    display: &DisplayGeometry,
    scaling: ScalingOption,
    fit_scale: f64,
    last_safe_areas: &mut HashMap<String, PixelRegion>,
) -> Result<PathBuf> {
    let canvas = get_display_canvas(display);
    let display_key = format!(
        "{}:{}x{}",
        display.id.map(|i| i.to_string()).unwrap_or_default(),
        canvas.width,
        canvas.height
    );
    let safe_area = stabilize_safe_area(
        last_safe_areas.get(&display_key).copied(),
        get_display_safe_area(display),
        SAFE_AREA_TOLERANCE * display.scale_factor,
    );
    last_safe_areas.insert(display_key, safe_area);

    let layout_key = get_wallpaper_layout_key(canvas, safe_area, scaling, fit_scale);
    let composed_path = get_composed_wallpaper_path(source_path, &layout_key);
    if composed_path.exists() {
        return Ok(composed_path);
    }

    if !source_path.exists() {
        return Err(CoreError::FileDoesNotExist(
            source_path.display().to_string(),
        ));
    }

    let img = image::open(source_path)?;
    let layout = compute_wallpaper_layout(
        PixelSize {
            width: img.width(),
            height: img.height(),
        },
        canvas,
        safe_area,
        scaling,
        fit_scale,
    );

    let mut drawn = if layout.source.x != 0
        || layout.source.y != 0
        || layout.source.width != img.width()
        || layout.source.height != img.height()
    {
        img.crop_imm(
            layout.source.x.max(0) as u32,
            layout.source.y.max(0) as u32,
            layout.source.width,
            layout.source.height,
        )
    } else {
        img
    };

    if drawn.width() != layout.target.width || drawn.height() != layout.target.height {
        drawn = drawn.resize_exact(
            layout.target.width,
            layout.target.height,
            FilterType::Lanczos3,
        );
    }

    let output = if layout.target.x == 0
        && layout.target.y == 0
        && drawn.width() == canvas.width
        && drawn.height() == canvas.height
    {
        drawn
    } else {
        let mut canvas_img = RgbImage::from_pixel(canvas.width, canvas.height, Rgb([0, 0, 0]));
        let src_rgb = drawn.to_rgb8();
        let tx = layout.target.x.max(0) as u32;
        let ty = layout.target.y.max(0) as u32;
        let copy_w = src_rgb.width().min(canvas.width.saturating_sub(tx));
        let copy_h = src_rgb.height().min(canvas.height.saturating_sub(ty));
        let sub = image::imageops::crop_imm(&src_rgb, 0, 0, copy_w, copy_h).to_image();
        let _ = canvas_img.copy_from(&sub, tx, ty);
        DynamicImage::ImageRgb8(canvas_img)
    };

    let bytes = encode_jpeg(&output, WALLPAPER_JPEG_QUALITY)?;
    write_atomic(&composed_path, &bytes)?;
    Ok(composed_path)
}

/// Crops a full disk image file to a custom view crop region.
pub fn crop_image_to_file(source_path: &Path, dest_path: &Path, crop: CropRegion) -> Result<PathBuf> {
    if dest_path.exists() {
        return Ok(dest_path.to_path_buf());
    }
    if !source_path.exists() {
        return Err(CoreError::FileDoesNotExist(
            source_path.display().to_string(),
        ));
    }
    let img = image::open(source_path)?;
    let px = crop_region_to_pixels(crop, img.width(), img.height());
    let cropped = img.crop_imm(px.x.max(0) as u32, px.y.max(0) as u32, px.width, px.height);
    let bytes = encode_jpeg(&cropped, WALLPAPER_JPEG_QUALITY)?;
    write_atomic(dest_path, &bytes)?;
    Ok(dest_path.to_path_buf())
}

/// Crops an encoded thumbnail image in memory and scales it down for gallery display.
pub fn crop_thumbnail_bytes(data: &[u8], crop: CropRegion) -> Result<Vec<u8>> {
    let img = image::load_from_memory(data)?;
    let px = crop_region_to_pixels(crop, img.width(), img.height());
    let mut thumb = img.crop_imm(px.x.max(0) as u32, px.y.max(0) as u32, px.width, px.height);
    let scale = (THUMBNAIL_WIDTH as f64 / thumb.width() as f64)
        .max(THUMBNAIL_HEIGHT as f64 / thumb.height() as f64);
    if scale < 1.0 {
        let w = (thumb.width() as f64 * scale).round().max(1.0) as u32;
        let h = (thumb.height() as f64 * scale).round().max(1.0) as u32;
        thumb = thumb.resize_exact(w, h, FilterType::Lanczos3);
    }
    encode_jpeg(&thumb, THUMBNAIL_JPEG_QUALITY)
}

/// Decodes JPEG/PNG bytes directly into RGBA pixel buffer for UI texture upload.
pub fn decode_rgba(data: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let img = image::ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(CoreError::Io)?
        .decode()?;
    let rgba = img.to_rgba8();
    Ok((rgba.width(), rgba.height(), rgba.into_raw()))
}

/// Removes cached image files older than `max_age`.
pub fn clean_old_images(images_dir: &Path, max_age: Duration) -> Result<usize> {
    if !images_dir.exists() {
        return Ok(0);
    }
    let now = SystemTime::now();
    let mut removed = 0usize;
    for entry in std::fs::read_dir(images_dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if let Ok(age) = now.duration_since(modified) {
            if age > max_age && std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallpaper_layout::DisplayRectangle;

    #[test]
    fn test_compose_wallpaper_fit_creates_exact_canvas_jpeg() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("0-1700000000.jpg");
        let img = RgbImage::from_pixel(400, 400, Rgb([30, 120, 220]));
        img.save(&src).unwrap();

        let display = DisplayGeometry {
            id: Some(1),
            bounds: DisplayRectangle {
                x: 0.0,
                y: 0.0,
                width: 640.0,
                height: 360.0,
            },
            work_area: DisplayRectangle {
                x: 0.0,
                y: 0.0,
                width: 640.0,
                height: 320.0,
            },
            scale_factor: 1.0,
        };

        let mut safe_areas = HashMap::new();
        let out = compose_wallpaper(&src, &display, ScalingOption::Fit, 0.9, &mut safe_areas)
            .unwrap();
        assert!(out.exists());

        let decoded = image::open(&out).unwrap();
        assert_eq!(decoded.width(), 640);
        assert_eq!(decoded.height(), 360);
    }

    #[test]
    fn test_crop_thumbnail_scales_down() {
        let img = RgbImage::from_pixel(1000, 1000, Rgb([10, 90, 180]));
        let mut raw = Vec::new();
        JpegEncoder::new_with_quality(&mut raw, 90)
            .encode_image(&img)
            .unwrap();

        let out = crop_thumbnail_bytes(&raw, CropRegion::default()).unwrap();
        let decoded = image::load_from_memory(&out).unwrap();
        assert!(decoded.width() <= 400 || decoded.height() <= 240);
    }
}
