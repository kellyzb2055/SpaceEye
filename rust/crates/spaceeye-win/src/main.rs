#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod platform;
mod theme;

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use app::SpaceEyeApp;
use spaceeye_core::app_config_store::AppConfig;
use spaceeye_core::custom_views::{is_custom_view_id, PixelRegion};
use spaceeye_core::display_targets::{get_enabled_displays, should_set_wallpaper};
use spaceeye_core::image_downloader::{build_http_client, download_to_path};
use spaceeye_core::image_processor::{clean_old_images, compose_wallpaper, crop_image_to_file};
use spaceeye_core::paths::AppPaths;
use spaceeye_core::satellite_config_store::SatelliteConfigStore;
use spaceeye_core::ScalingOption;
use theme::{WINDOW_HEIGHT, WINDOW_WIDTH};
use tokio_util::sync::CancellationToken;

const APP_ICON_PNG: &[u8] = include_bytes!("../../../../docs/img/icon.png");

fn load_window_icon() -> Option<egui::IconData> {
    let (width, height, rgba) = spaceeye_core::image_processor::decode_rgba(APP_ICON_PNG).ok()?;
    Some(egui::IconData {
        rgba,
        width,
        height,
    })
}

fn spawn_or_focus_ui(child_slot: &Arc<Mutex<Option<Child>>>) {
    if platform::focus_ui_window() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if let Ok(mut guard) = child_slot.lock() {
        // Reap previous child if it already exited
        if let Some(child) = guard.as_mut() {
            if matches!(child.try_wait(), Ok(None)) {
                return;
            }
        }
        if let Ok(child) = Command::new(exe).arg("--ui").spawn() {
            *guard = Some(child);
        }
    }
}

fn kill_ui_child(child_slot: &Arc<Mutex<Option<Child>>>) {
    if let Ok(mut guard) = child_slot.lock() {
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn run_ui() -> eframe::Result<()> {
    if !platform::ensure_single_instance("Local\\SpaceEye_Win11_UI") {
        let _ = platform::focus_ui_window();
        return Ok(());
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([WINDOW_WIDTH, WINDOW_HEIGHT])
        .with_min_inner_size([400.0, 520.0])
        .with_resizable(false)
        .with_title("SpaceEye");

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "SpaceEye",
        options,
        Box::new(|cc| Ok(Box::new(SpaceEyeApp::new(cc)))),
    )
}

/// Pure background daemon: NO OpenGL, NO winit, NO egui.
/// Consumes ~0.0% CPU and only a few MB of RAM while keeping wallpapers live.
fn run_daemon(open_ui_on_start: bool) {
    if !platform::ensure_single_instance("Local\\SpaceEye_Win11_Daemon") {
        // Daemon is already running silently in the background.
        // If the user manually launched SpaceEye (not --background), open the UI window.
        if open_ui_on_start {
            let _ = run_ui();
        }
        return;
    }

    let lang = platform::detect_system_language();
    let ui_child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));

    // Ensure existing autostart registry entries pick up the --background flag
    if let Ok(paths) = AppPaths::discover() {
        let cfg = AppConfig::load(&paths.config_file);
        if cfg.start_on_login == Some(true) {
            let _ = platform::set_start_on_login(true);
        }
    }

    // Background wallpaper updater thread using single-threaded Tokio
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        rt.block_on(daemon_wallpaper_loop());
    });

    // Only open the UI window on manual launch; autostart (--background) stays silent in tray
    if open_ui_on_start {
        spawn_or_focus_ui(&ui_child);
    }

    let open_child = ui_child.clone();
    let quit_child = ui_child.clone();
    platform::run_tray_daemon(
        lang,
        move || spawn_or_focus_ui(&open_child),
        move || kill_ui_child(&quit_child),
    );
    kill_ui_child(&ui_child);
}

async fn daemon_wallpaper_loop() {
    let paths =
        AppPaths::discover().unwrap_or_else(|_| AppPaths::from_data_dir(PathBuf::from(".")));
    let _ = paths.ensure_dirs();
    let cache_path = paths.data_dir.join("satellite_config_cache.json");
    let ua = format!("SpaceEye/{} (win11-daemon)", env!("CARGO_PKG_VERSION"));
    let Ok(client) = build_http_client(&ua) else {
        return;
    };
    let mut store = SatelliteConfigStore::new();
    let _ = store.load_disk_cache(&cache_path);
    let mut last_safe_areas: HashMap<String, PixelRegion> = HashMap::new();
    let mut last_updated: Option<Instant> = None;
    let mut update_interval_secs: u64 = 1200;

    let _ = clean_old_images(&paths.images_dir, Duration::from_secs(24 * 3600));

    let mut tick = tokio::time::interval(Duration::from_secs(60));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tick.tick().await;

        let due = last_updated
            .map(|t| t.elapsed() >= Duration::from_secs(update_interval_secs))
            .unwrap_or(true);
        if !due {
            continue;
        }

        let app_cfg = AppConfig::load(&paths.config_file);
        let Some(view_id) = app_cfg.current_view_id else {
            continue;
        };

        let Ok(sat_cfg) = store.get_config(&client).await.cloned() else {
            continue;
        };
        store.save_disk_cache(&cache_path);

        let mut custom_crop = None;
        let mut scaling = ScalingOption::Fit;
        let source_view_id = if is_custom_view_id(view_id) {
            let Some(cv) = app_cfg.custom_views.iter().find(|v| v.id == view_id) else {
                continue;
            };
            custom_crop = Some(cv.crop);
            scaling = ScalingOption::Fill;
            cv.source_view_id
        } else {
            view_id
        };

        let displays = platform::enumerate_displays();
        let max_w = displays.iter().map(|d| d.info.width).max().unwrap_or(1920);
        let max_h = displays.iter().map(|d| d.info.height).max().unwrap_or(1080);

        let Some(src) = sat_cfg
            .satellites
            .iter()
            .flat_map(|s| &s.views)
            .find(|v| v.id == source_view_id)
            .and_then(|v| {
                if custom_crop.is_some() {
                    v.image_sources.iter().filter(|s| !s.is_thumbnail).last()
                } else {
                    SatelliteConfigStore::select_image_source(v, max_w, max_h)
                }
            })
            .cloned()
        else {
            continue;
        };
        if custom_crop.is_none() {
            scaling = src.default_scaling;
        }

        let ts = chrono::Utc::now().timestamp();
        let raw_path = paths.images_dir.join(format!("{source_view_id}-{ts}.jpg"));
        let Ok(raw_file) =
            download_to_path(&client, &src.url, &raw_path, CancellationToken::new(), |_| {}).await
        else {
            continue;
        };

        let working_path = if let Some(crop) = custom_crop {
            let cropped = paths.images_dir.join(format!("{view_id}-{ts}.jpg"));
            match crop_image_to_file(&raw_file, &cropped, crop) {
                Ok(p) => p,
                Err(_) => continue,
            }
        } else {
            raw_file
        };

        let infos: Vec<_> = displays.iter().map(|d| d.info.clone()).collect();
        let enabled = get_enabled_displays(
            app_cfg.wallpaper_target_mode,
            &infos,
            &app_cfg.display_choices,
        );

        for (i, d) in displays.iter().enumerate() {
            let is_enabled = enabled.get(i).copied().unwrap_or(true);
            if !should_set_wallpaper(app_cfg.wallpaper_target_mode, is_enabled, false, true, true)
            {
                continue;
            }
            if let Ok(composed) = compose_wallpaper(
                &working_path,
                &d.geometry,
                scaling,
                app_cfg.full_disk_scale,
                &mut last_safe_areas,
            ) {
                let _ = platform::set_wallpaper(d.monitor_index, &composed, scaling);
            }
        }

        update_interval_secs = src.update_interval.max(60);
        last_updated = Some(Instant::now());
        platform::trim_memory();
    }
}

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    let is_ui = std::env::args().any(|a| a == "--ui");
    let is_background = std::env::args().any(|a| a == "--background");
    if is_ui {
        run_ui()
    } else {
        run_daemon(!is_background);
        Ok(())
    }
}
