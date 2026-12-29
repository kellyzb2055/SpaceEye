use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use tokio::sync::mpsc as tokio_mpsc;

use egui::{Color32, ColorImage, Rect, Rounding, Sense, Stroke, TextureHandle, Vec2};
use spaceeye_core::app_config_store::AppConfig;
use spaceeye_core::custom_views::{
    drag_crop_region, get_centered_crop_region, is_custom_view_id, is_full_disk_view,
    CropDragTarget, CropRegion, PixelRegion,
};
use spaceeye_core::default_view::choose_default_view;
use spaceeye_core::display_targets::{get_enabled_displays, should_set_wallpaper, WallpaperTargetMode};
use spaceeye_core::gallery::{ViewFilter, ViewKind, VIEW_FILTERS};
use spaceeye_core::image_downloader::{build_http_client, download_bytes, download_to_path};
use spaceeye_core::image_processor::{
    compose_wallpaper, crop_image_to_file, crop_thumbnail_bytes, decode_rgba,
};
use spaceeye_core::localization::{format_duration, t, t_fmt, t_view_name, Language};
use spaceeye_core::paths::AppPaths;
use spaceeye_core::satellite_config_store::SatelliteConfigStore;
use spaceeye_core::{RootSatelliteConfig, ScalingOption};
use tokio_util::sync::CancellationToken;

use crate::platform::{self, ConnectedDisplay};
use crate::theme::{
    self, ACCENT, BG_WINDOW, ON_ACCENT, SEPARATOR, STATUS_DANGER, STATUS_SUCCESS, TEXT_PRIMARY,
    TEXT_SECONDARY, TEXT_TERTIARY,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Gallery,
    CustomView,
    Settings,
}

#[derive(Clone)]
struct GalleryEntry {
    id: i64,
    title: String,
    subtitle: String,
    is_full_disk: bool,
    kind: ViewKind,
}

pub enum BgEvent {
    ConfigLoaded(RootSatelliteConfig),
    ConfigFailed(String),
    ThumbnailReady { view_id: i64, width: u32, height: u32, rgba: Vec<u8> },
    DownloadProgress(Option<i32>),
    WallpaperUpdated { view_id: i64, update_interval_secs: u64 },
    StatusError(String),
}

pub enum BgCommand {
    RefreshConfig,
    DownloadThumbnail { view_id: i64, url: String, crop: Option<CropRegion> },
    SetWallpaper {
        view_id: i64,
        scaling: ScalingOption,
        fit_scale: f64,
        target_mode: WallpaperTargetMode,
        display_choices: Vec<spaceeye_core::display_targets::DisplayChoice>,
        custom_crop: Option<(i64, CropRegion)>,
    },
}

pub struct SpaceEyeApp {
    lang: Language,
    paths: AppPaths,
    config: AppConfig,
    sat_config: Option<RootSatelliteConfig>,
    config_error: Option<String>,
    displays: Vec<ConnectedDisplay>,
    page: Page,
    filter: ViewFilter,
    thumbnails: HashMap<i64, TextureHandle>,
    requested_thumbs: HashMap<i64, bool>,
    download_pct: Option<i32>,
    last_error: Option<String>,
    last_updated_at: Option<Instant>,
    active_update_interval_secs: u64,
    // Custom view editor state
    crop_source_view_id: Option<i64>,
    crop_region: CropRegion,
    crop_dragging: Option<(CropDragTarget, egui::Pos2, CropRegion)>,
    // Async bridge
    cmd_tx: tokio_mpsc::UnboundedSender<BgCommand>,
    evt_rx: Receiver<BgEvent>,
    // Background polling
    pending_scale_apply: Option<Instant>,
}

impl SpaceEyeApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply_fluent_light(&cc.egui_ctx);

        let lang = platform::detect_system_language();

        let paths =
            AppPaths::discover().unwrap_or_else(|_| AppPaths::from_data_dir(PathBuf::from(".")));
        let _ = paths.ensure_dirs();
        let config = AppConfig::load(&paths.config_file);
        let displays = platform::enumerate_displays();

        let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel::<BgCommand>();
        let (evt_tx, evt_rx) = mpsc::channel::<BgEvent>();
        let ctx_clone = cc.egui_ctx.clone();
        let paths_clone = paths.clone();

        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("Failed to start Tokio runtime");
            rt.block_on(async move {
                background_worker(cmd_rx, evt_tx, ctx_clone, paths_clone).await;
            });
        });

        let _ = cmd_tx.send(BgCommand::RefreshConfig);

        Self {
            lang,
            paths,
            config,
            sat_config: None,
            config_error: None,
            displays,
            page: Page::Gallery,
            filter: ViewFilter::All,
            thumbnails: HashMap::new(),
            requested_thumbs: HashMap::new(),
            download_pct: None,
            last_error: None,
            last_updated_at: None,
            active_update_interval_secs: 1200,
            crop_source_view_id: None,
            crop_region: get_centered_crop_region(16.0 / 9.0, 0.5),
            crop_dragging: None,
            cmd_tx,
            evt_rx,
            pending_scale_apply: None,
        }
    }

    fn save_config(&self) {
        if let Err(e) = self.config.save(&self.paths.config_file) {
            tracing::warn!("Failed to save config: {e}");
        }
    }

    fn retry_config_load(&mut self) {
        self.config_error = None;
        self.last_error = None;
        let _ = self.cmd_tx.send(BgCommand::RefreshConfig);
    }

    fn request_active_wallpaper(&mut self) {
        if self.sat_config.is_none() {
            self.retry_config_load();
            return;
        }
        let Some(view_id) = self.config.current_view_id else {
            return;
        };
        let mut custom_crop = None;
        let mut scaling = ScalingOption::Fit;

        if is_custom_view_id(view_id) {
            if let Some(cv) = self.config.custom_views.iter().find(|v| v.id == view_id) {
                custom_crop = Some((cv.source_view_id, cv.crop));
                scaling = ScalingOption::Fill;
            } else {
                return;
            }
        } else if let Some(cfg) = &self.sat_config {
            for sat in &cfg.satellites {
                if let Some(v) = sat.views.iter().find(|v| v.id == view_id) {
                    if let Some(src) = v.image_sources.iter().find(|s| !s.is_thumbnail) {
                        scaling = src.default_scaling;
                    }
                }
            }
        }

        self.last_error = None;
        let _ = self.cmd_tx.send(BgCommand::SetWallpaper {
            view_id,
            scaling,
            fit_scale: self.config.full_disk_scale,
            target_mode: self.config.wallpaper_target_mode,
            display_choices: self.config.display_choices.clone(),
            custom_crop,
        });
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(evt) = self.evt_rx.try_recv() {
            match evt {
                BgEvent::ConfigLoaded(cfg) => {
                    self.config_error = None;
                    if self.config.current_view_id.is_none() {
                        let offset_min = chrono::Local::now().offset().local_minus_utc() / 60;
                        if let Some(default_view) = choose_default_view(&cfg, offset_min) {
                            self.config.current_view_id = Some(default_view.id);
                            self.save_config();
                        }
                    }
                    for sat in &cfg.satellites {
                        for view in &sat.views {
                            if !self.requested_thumbs.contains_key(&view.id) {
                                if let Some(thumb) = SatelliteConfigStore::find_thumbnail(view) {
                                    self.requested_thumbs.insert(view.id, true);
                                    let _ = self.cmd_tx.send(BgCommand::DownloadThumbnail {
                                        view_id: view.id,
                                        url: thumb.url.clone(),
                                        crop: None,
                                    });
                                }
                            }
                            if self.crop_source_view_id.is_none() && is_full_disk_view(view) {
                                self.crop_source_view_id = Some(view.id);
                            }
                        }
                    }
                    for cv in &self.config.custom_views {
                        if !self.requested_thumbs.contains_key(&cv.id) {
                            if let Some(url) = find_thumbnail_url(&cfg, cv.source_view_id) {
                                self.requested_thumbs.insert(cv.id, true);
                                let _ = self.cmd_tx.send(BgCommand::DownloadThumbnail {
                                    view_id: cv.id,
                                    url,
                                    crop: Some(cv.crop),
                                });
                            }
                        }
                    }
                    self.sat_config = Some(cfg);
                    if self.config.current_view_id.is_some() {
                        self.request_active_wallpaper();
                    }
                }
                BgEvent::ConfigFailed(err) => {
                    self.config_error = Some(err.clone());
                    self.last_error = Some(err);
                }
                BgEvent::ThumbnailReady {
                    view_id,
                    width,
                    height,
                    rgba,
                } => {
                    let img = ColorImage::from_rgba_unmultiplied(
                        [width as usize, height as usize],
                        &rgba,
                    );
                    let tex = ctx.load_texture(
                        format!("thumb-{view_id}"),
                        img,
                        egui::TextureOptions::LINEAR,
                    );
                    self.thumbnails.insert(view_id, tex);
                }
                BgEvent::DownloadProgress(pct) => {
                    self.download_pct = pct;
                }
                BgEvent::WallpaperUpdated {
                    view_id,
                    update_interval_secs,
                } => {
                    self.download_pct = None;
                    self.last_error = None;
                    self.last_updated_at = Some(Instant::now());
                    self.active_update_interval_secs = update_interval_secs;
                    tracing::info!("Wallpaper updated for view {view_id}");
                }
                BgEvent::StatusError(err) => {
                    self.download_pct = None;
                    self.last_error = Some(err);
                }
            }
        }
    }

    fn render_onboarding(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(140.0);
            ui.label(
                egui::RichText::new(t(self.lang, "Welcome to SpaceEye"))
                    .size(24.0)
                    .strong(),
            );
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new(t(self.lang, "Live Earth from space, on your desktop."))
                    .color(TEXT_SECONDARY)
                    .size(14.0),
            );
            ui.add_space(28.0);
            if theme::accent_button(ui, t(self.lang, "Get Started")).clicked() {
                self.config.first_run = false;
                self.save_config();
            }
        });
    }

    /// Minimalist Fluent header matching original SpaceEye Win11 (`image_2.png`).
    fn render_toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if self.page == Page::Gallery {
                // Draw subtle SpaceEye eye emblem using painter
                let (rect, _) = ui.allocate_exact_size(Vec2::new(20.0, 20.0), Sense::hover());
                let c = rect.center();
                let p = ui.painter();
                p.circle_stroke(c, 5.5, Stroke::new(1.6_f32, TEXT_PRIMARY));
                p.circle_filled(c, 2.2, TEXT_PRIMARY);
                ui.add_space(2.0);
                ui.label(egui::RichText::new("SpaceEye").size(15.0).strong());
            } else {
                let back = egui::Button::new(
                    egui::RichText::new(format!("← {}", t(self.lang, "Back"))).size(13.5),
                )
                .frame(false);
                if ui.add(back).clicked() {
                    self.page = Page::Gallery;
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if icon_button(ui, "⚙", t(self.lang, "Settings"), self.page == Page::Settings)
                    .clicked()
                {
                    self.page = if self.page == Page::Settings {
                        Page::Gallery
                    } else {
                        self.displays = platform::enumerate_displays();
                        Page::Settings
                    };
                }
                if icon_button(ui, "↻", t(self.lang, "Refresh"), false).clicked() {
                    self.request_active_wallpaper();
                }
                if icon_button(ui, "+", t(self.lang, "New View"), self.page == Page::CustomView)
                    .clicked()
                {
                    self.page = if self.page == Page::CustomView {
                        Page::Gallery
                    } else {
                        Page::CustomView
                    };
                }
            });
        });
    }

    fn build_gallery_entries(&self) -> Vec<GalleryEntry> {
        let mut entries = Vec::new();
        if self.filter.matches(ViewKind::Custom) {
            for cv in &self.config.custom_views {
                let sat_name = self
                    .sat_config
                    .as_ref()
                    .and_then(|cfg| {
                        cfg.satellites
                            .iter()
                            .find(|s| s.views.iter().any(|v| v.id == cv.source_view_id))
                            .map(|s| s.name.clone())
                    })
                    .unwrap_or_else(|| t(self.lang, "Custom").to_string());
                entries.push(GalleryEntry {
                    id: cv.id,
                    title: cv.name.clone(),
                    subtitle: sat_name,
                    is_full_disk: false,
                    kind: ViewKind::Custom,
                });
            }
        }
        if let Some(cfg) = &self.sat_config {
            for sat in &cfg.satellites {
                for view in &sat.views {
                    let is_fd = is_full_disk_view(view);
                    let kind = if is_fd {
                        ViewKind::FullDisk
                    } else {
                        ViewKind::Region
                    };
                    if self.filter.matches(kind) {
                        entries.push(GalleryEntry {
                            id: view.id,
                            title: t_view_name(self.lang, &view.name).to_string(),
                            subtitle: sat.name.clone(),
                            is_full_disk: is_fd,
                            kind,
                        });
                    }
                }
            }
        }
        entries
    }

    fn render_gallery(&mut self, ui: &mut egui::Ui) {
        // Underline Pivot filter tabs matching original Win11 (`image_2.png`)
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            for f in VIEW_FILTERS {
                let selected = self.filter == f;
                let color = if selected { TEXT_PRIMARY } else { TEXT_SECONDARY };
                let text = egui::RichText::new(f.label(self.lang))
                    .size(13.5)
                    .color(color);
                let text = if selected { text.strong() } else { text };
                let resp = ui.add(egui::Button::new(text).frame(false));
                if selected {
                    let r = resp.rect;
                    let bar_w = (r.width() * 0.55).max(16.0);
                    let bar = Rect::from_center_size(
                        egui::pos2(r.center().x, r.bottom() + 2.0),
                        Vec2::new(bar_w, 3.0),
                    );
                    ui.painter().rect_filled(bar, Rounding::same(1.5), ACCENT);
                }
                if resp.clicked() {
                    self.filter = f;
                }
            }
        });
        ui.add_space(10.0);

        let mut selected_to_apply: Option<i64> = None;
        let mut custom_to_delete: Option<i64> = None;
        let mut retry_clicked = false;
        let entries = self.build_gallery_entries();

        egui::ScrollArea::vertical()
            .id_salt("gallery_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let content_w = (ui.available_width() - 10.0).max(200.0);
                let col_gap = 12.0_f32;
                let card_w = ((content_w - col_gap) / 2.0).floor();

                if self.sat_config.is_some() {
                    // Flat 2-column grid matching original SpaceEye (no empty gaps)
                    for chunk in entries.chunks(2) {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = col_gap;
                            for entry in chunk {
                                let is_sel = self.config.current_view_id == Some(entry.id);
                                if self.render_gallery_tile(ui, entry, is_sel, card_w) {
                                    selected_to_apply = Some(entry.id);
                                }
                            }
                        });
                        ui.add_space(14.0);
                    }
                } else if let Some(err) = &self.config_error {
                    ui.add_space(32.0);
                    theme::fluent_card(ui, |ui| {
                        ui.set_width(content_w - 24.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new(t(self.lang, "Failed to load satellite views"))
                                    .size(14.0)
                                    .color(STATUS_DANGER)
                                    .strong(),
                            );
                            ui.add_space(6.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(err).size(11.5).color(TEXT_SECONDARY),
                                )
                                .wrap(),
                            );
                            ui.add_space(12.0);
                            if theme::accent_button(ui, t(self.lang, "Retry")).clicked() {
                                retry_clicked = true;
                            }
                        });
                    });
                } else {
                    ui.add_space(80.0);
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(t(self.lang, "Loading satellite views…"))
                                .color(TEXT_SECONDARY),
                        );
                    });
                }

                if let Some(id) = self.config.current_view_id {
                    if is_custom_view_id(id) && self.sat_config.is_some() {
                        ui.add_space(4.0);
                        if ui.button(t(self.lang, "Delete")).clicked() {
                            custom_to_delete = Some(id);
                        }
                    }
                }
            });

        if retry_clicked {
            self.retry_config_load();
        }
        if let Some(view_id) = selected_to_apply {
            self.config.current_view_id = Some(view_id);
            self.save_config();
            self.request_active_wallpaper();
        }
        if let Some(cv_id) = custom_to_delete {
            self.config.delete_custom_view(cv_id);
            self.thumbnails.remove(&cv_id);
            self.requested_thumbs.remove(&cv_id);
            self.save_config();
        }
    }

    /// Renders a borderless rounded tile with title + satellite subtitle strictly BELOW the image.
    /// Full disk images use `contain` on a black canvas so Earth stays a true circle.
    /// Regional/custom images use `cover` to fill the rounded tile cleanly.
    fn render_gallery_tile(
        &self,
        ui: &mut egui::Ui,
        entry: &GalleryEntry,
        selected: bool,
        width: f32,
    ) -> bool {
        let img_h = (width * 0.62).round();
        let mut clicked = false;

        ui.allocate_ui_with_layout(
            Vec2::new(width, img_h + 44.0),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, img_h), Sense::click());
                clicked = resp.clicked();

                let rounding = Rounding::same(6.0);
                let painter = ui.painter();
                painter.rect_filled(rect, rounding, Color32::BLACK);

                if let Some(tex) = self.thumbnails.get(&entry.id) {
                    let tex_size = tex.size_vec2();
                    if entry.is_full_disk || entry.kind == ViewKind::FullDisk {
                        // object-fit: contain (preserves circular Earth on black background)
                        let scale = (rect.width() / tex_size.x.max(1.0))
                            .min(rect.height() / tex_size.y.max(1.0));
                        let fit_size = tex_size * scale;
                        let draw_rect = Rect::from_center_size(rect.center(), fit_size);
                        painter.image(
                            tex.id(),
                            draw_rect,
                            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        // object-fit: cover (crops evenly via UV)
                        let box_ratio = rect.width() / rect.height().max(1.0);
                        let tex_ratio = tex_size.x / tex_size.y.max(1.0);
                        let uv = if tex_ratio > box_ratio {
                            let u_span = box_ratio / tex_ratio;
                            let u_pad = (1.0 - u_span) * 0.5;
                            Rect::from_min_max(
                                egui::pos2(u_pad, 0.0),
                                egui::pos2(1.0 - u_pad, 1.0),
                            )
                        } else {
                            let v_span = tex_ratio / box_ratio;
                            let v_pad = (1.0 - v_span) * 0.5;
                            Rect::from_min_max(
                                egui::pos2(0.0, v_pad),
                                egui::pos2(1.0, 1.0 - v_pad),
                            )
                        };
                        painter.image(tex.id(), rect, uv, Color32::WHITE);
                    }
                }

                // Subtle selection ring or hover border on the image itself
                if selected {
                    painter.rect_stroke(rect, rounding, Stroke::new(2.0_f32, ACCENT));
                } else if resp.hovered() {
                    painter.rect_stroke(rect, rounding, Stroke::new(1.0_f32, SEPARATOR));
                }

                ui.add_space(5.0);
                let label_resp = ui.add(
                    egui::Label::new(
                        egui::RichText::new(&entry.title)
                            .size(13.0)
                            .color(TEXT_PRIMARY),
                    )
                    .truncate(),
                );
                if label_resp.clicked() {
                    clicked = true;
                }
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&entry.subtitle)
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    )
                    .truncate(),
                );
            },
        );

        clicked
    }

    fn render_custom_view_page(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(t(self.lang, "Create Custom View"))
                .size(16.0)
                .strong(),
        );
        ui.add_space(6.0);

        let full_disks: Vec<(i64, String)> = self
            .sat_config
            .as_ref()
            .map(|cfg| {
                cfg.satellites
                    .iter()
                    .filter_map(|sat| {
                        sat.views
                            .iter()
                            .find(|v| is_full_disk_view(v))
                            .map(|v| (v.id, sat.name.clone()))
                    })
                    .collect()
            })
            .unwrap_or_default();

        if full_disks.is_empty() {
            ui.label(
                egui::RichText::new(t(self.lang, "Loading satellite views…"))
                    .color(TEXT_SECONDARY),
            );
            return;
        }

        let current_src = self.crop_source_view_id.unwrap_or(full_disks[0].0);
        let current_label = full_disks
            .iter()
            .find(|(id, _)| *id == current_src)
            .map(|(_, n)| n.as_str())
            .unwrap_or("");

        ui.horizontal(|ui| {
            ui.label(t(self.lang, "Source view"));
            egui::ComboBox::from_id_salt("crop_source_combo")
                .selected_text(current_label)
                .show_ui(ui, |ui| {
                    for (id, name) in &full_disks {
                        if ui.selectable_label(*id == current_src, name).clicked() {
                            self.crop_source_view_id = Some(*id);
                        }
                    }
                });
        });

        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(t(self.lang, "Drag to select a region"))
                .size(12.0)
                .color(TEXT_SECONDARY),
        );
        ui.add_space(6.0);

        let side = ui.available_width().min(360.0);
        let (img_rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::drag());

        if let Some(tex) = self.thumbnails.get(&current_src) {
            ui.painter().image(
                tex.id(),
                img_rect,
                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            ui.painter()
                .rect_filled(img_rect, Rounding::same(4.0), Color32::BLACK);
        }

        let crop_rect = Rect::from_min_size(
            egui::pos2(
                img_rect.min.x + self.crop_region.x as f32 * img_rect.width(),
                img_rect.min.y + self.crop_region.y as f32 * img_rect.height(),
            ),
            Vec2::new(
                self.crop_region.width as f32 * img_rect.width(),
                self.crop_region.height as f32 * img_rect.height(),
            ),
        );

        ui.painter()
            .rect_stroke(crop_rect, Rounding::same(2.0), Stroke::new(2.0_f32, ON_ACCENT));
        ui.painter().rect_stroke(
            crop_rect.expand(1.5),
            Rounding::same(2.0),
            Stroke::new(1.5_f32, ACCENT),
        );

        if resp.drag_started() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let target = if (pos - crop_rect.max).length() < 16.0 {
                    CropDragTarget::SE
                } else {
                    CropDragTarget::Move
                };
                self.crop_dragging = Some((target, pos, self.crop_region));
            }
        }
        if resp.dragged() {
            if let (Some((target, start_pos, start_crop)), Some(curr)) =
                (self.crop_dragging, resp.interact_pointer_pos())
            {
                let dx = ((curr.x - start_pos.x) / img_rect.width()) as f64;
                let dy = ((curr.y - start_pos.y) / img_rect.height()) as f64;
                self.crop_region = drag_crop_region(start_crop, target, dx, dy);
            }
        }
        if resp.drag_stopped() {
            self.crop_dragging = None;
        }

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if theme::accent_button(ui, t(self.lang, "Save")).clicked() {
                let cv = self
                    .config
                    .add_custom_view(current_src, self.crop_region, self.lang);
                self.config.current_view_id = Some(cv.id);
                self.save_config();
                if let Some(cfg) = &self.sat_config {
                    if let Some(url) = find_thumbnail_url(cfg, cv.source_view_id) {
                        self.requested_thumbs.insert(cv.id, true);
                        let _ = self.cmd_tx.send(BgCommand::DownloadThumbnail {
                            view_id: cv.id,
                            url,
                            crop: Some(cv.crop),
                        });
                    }
                }
                self.page = Page::Gallery;
                self.request_active_wallpaper();
            }
            if ui.button(t(self.lang, "Cancel")).clicked() {
                self.page = Page::Gallery;
            }
        });
    }

    fn render_settings(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        let mut changed = false;

        theme::fluent_card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(t(self.lang, "Full disk size")).strong());
            ui.add_space(4.0);
            let mut scale = self.config.full_disk_scale as f32;
            if ui
                .add(egui::Slider::new(&mut scale, 0.5..=1.0).text("×"))
                .changed()
            {
                self.config.set_full_disk_scale(scale as f64);
                self.pending_scale_apply = Some(Instant::now() + Duration::from_millis(300));
                changed = true;
            }
        });

        ui.add_space(8.0);

        theme::fluent_card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(t(self.lang, "Displays")).strong());
            ui.add_space(4.0);
            let infos: Vec<_> = self.displays.iter().map(|d| d.info.clone()).collect();
            let mut mode = self.config.wallpaper_target_mode;
            ui.horizontal(|ui| {
                if ui
                    .radio_value(
                        &mut mode,
                        WallpaperTargetMode::All,
                        t(self.lang, "All displays"),
                    )
                    .clicked()
                {
                    self.config.set_target_mode(WallpaperTargetMode::All, &infos);
                    changed = true;
                }
                if ui
                    .radio_value(
                        &mut mode,
                        WallpaperTargetMode::Selected,
                        t(self.lang, "Selected displays"),
                    )
                    .clicked()
                {
                    self.config
                        .set_target_mode(WallpaperTargetMode::Selected, &infos);
                    changed = true;
                }
            });

            if self.config.wallpaper_target_mode == WallpaperTargetMode::Selected {
                ui.add_space(4.0);
                let enabled = get_enabled_displays(
                    self.config.wallpaper_target_mode,
                    &infos,
                    &self.config.display_choices,
                );
                for (i, d) in self.displays.iter().enumerate() {
                    let mut is_on = enabled.get(i).copied().unwrap_or(true);
                    let label = format!("{} ({}×{})", d.info.label, d.info.width, d.info.height);
                    if ui.checkbox(&mut is_on, label).changed() {
                        self.config.set_display_enabled(&infos, d.info.id, is_on);
                        changed = true;
                    }
                }
            }
        });

        ui.add_space(8.0);

        theme::fluent_card(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut autostart = self.config.start_on_login.unwrap_or(false);
            if ui
                .checkbox(&mut autostart, t(self.lang, "Start on login"))
                .changed()
            {
                self.config.start_on_login = Some(autostart);
                let _ = platform::set_start_on_login(autostart);
                changed = true;
            }
            ui.add_space(4.0);
            if ui
                .checkbox(&mut self.config.auto_update, t(self.lang, "Automatic updates"))
                .changed()
            {
                changed = true;
            }
        });

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!(
                    "{} {}",
                    t(self.lang, "Version"),
                    env!("CARGO_PKG_VERSION")
                ))
                .size(12.0)
                .color(TEXT_TERTIARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(t(self.lang, "Quit")).clicked() {
                    platform::stop_daemon();
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });

        if changed {
            self.save_config();
        }
    }

    fn render_status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(err) = &self.last_error {
                ui.add(
                    egui::Label::new(egui::RichText::new(err).size(12.0).color(STATUS_DANGER))
                        .truncate(),
                )
                .on_hover_text(err);
            } else if let Some(pct) = self.download_pct {
                let text = if pct >= 0 {
                    format!("{} {pct}%", t(self.lang, "Downloading…"))
                } else {
                    t(self.lang, "Downloading…").to_string()
                };
                ui.label(egui::RichText::new(text).size(12.0).color(TEXT_SECONDARY));
            } else if let Some(updated_at) = self.last_updated_at {
                let elapsed_secs = updated_at.elapsed().as_secs();
                let left_text = if elapsed_secs < 60 {
                    t(self.lang, "Updated just now").to_string()
                } else {
                    let dur = format_duration(self.lang, elapsed_secs);
                    t_fmt(self.lang, "Updated {duration} ago", &[("duration", &dur)])
                };
                let right_text = if elapsed_secs >= self.active_update_interval_secs {
                    t(self.lang, "next image any moment").to_string()
                } else {
                    let remain = format_duration(
                        self.lang,
                        self.active_update_interval_secs - elapsed_secs,
                    );
                    t_fmt(
                        self.lang,
                        "next image in about {duration}",
                        &[("duration", &remain)],
                    )
                };
                ui.colored_label(STATUS_SUCCESS, "●");
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("{left_text} · {right_text}"))
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                    )
                    .truncate(),
                );
            } else {
                ui.label(
                    egui::RichText::new(t(self.lang, "No view selected"))
                        .size(12.0)
                        .color(TEXT_TERTIARY),
                );
            }
        });
    }
}

fn icon_button(
    ui: &mut egui::Ui,
    glyph: &str,
    tooltip: &str,
    selected: bool,
) -> egui::Response {
    let color = if selected { ACCENT } else { TEXT_PRIMARY };
    let resp = ui.add_sized(
        Vec2::new(28.0, 28.0),
        egui::Button::new(egui::RichText::new(glyph).size(16.0).color(color))
            .frame(false)
            .rounding(Rounding::same(4.0)),
    );
    if resp.hovered() {
        ui.painter().rect_filled(
            resp.rect,
            Rounding::same(4.0),
            Color32::from_black_alpha(12),
        );
    }
    resp.on_hover_text(tooltip)
}

impl eframe::App for SpaceEyeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events(ctx);

        // Debounced full-disk scale update
        if let Some(due) = self.pending_scale_apply {
            if Instant::now() >= due {
                self.pending_scale_apply = None;
                self.request_active_wallpaper();
            }
        }

        if self.config.first_run {
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(BG_WINDOW).inner_margin(egui::Margin::same(16.0)))
                .show(ctx, |ui| self.render_onboarding(ui));
            return;
        }

        egui::TopBottomPanel::top("toolbar")
            .frame(
                egui::Frame::none()
                    .fill(BG_WINDOW)
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0)),
            )
            .show_separator_line(false)
            .show(ctx, |ui| self.render_toolbar(ui));

        egui::TopBottomPanel::bottom("status_bar")
            .frame(
                egui::Frame::none()
                    .fill(BG_WINDOW)
                    .inner_margin(egui::Margin::symmetric(14.0, 8.0)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| self.render_status_bar(ui));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG_WINDOW)
                    .inner_margin(egui::Margin::symmetric(14.0, 4.0)),
            )
            .show(ctx, |ui| match self.page {
                Page::Gallery => self.render_gallery(ui),
                Page::CustomView => self.render_custom_view_page(ui),
                Page::Settings => self.render_settings(ui),
            });
    }
}

fn find_thumbnail_url(cfg: &RootSatelliteConfig, view_id: i64) -> Option<String> {
    for sat in &cfg.satellites {
        if let Some(v) = sat.views.iter().find(|v| v.id == view_id) {
            return SatelliteConfigStore::find_thumbnail(v).map(|s| s.url.clone());
        }
    }
    None
}

async fn background_worker(
    mut cmd_rx: tokio_mpsc::UnboundedReceiver<BgCommand>,
    evt_tx: Sender<BgEvent>,
    ctx: egui::Context,
    paths: AppPaths,
) {
    let ua = format!("SpaceEye/{} (win11-ui)", env!("CARGO_PKG_VERSION"));
    let client = match build_http_client(&ua) {
        Ok(c) => c,
        Err(e) => {
            let _ = evt_tx.send(BgEvent::ConfigFailed(e.to_string()));
            ctx.request_repaint();
            return;
        }
    };
    let mut store = SatelliteConfigStore::new();
    let cache_path = paths.data_dir.join("satellite_config_cache.json");
    let thumbs_dir = paths.data_dir.join("thumbs");
    let _ = std::fs::create_dir_all(&thumbs_dir);
    let mut last_safe_areas: HashMap<String, PixelRegion> = HashMap::new();
    let mut active_cancel: Option<CancellationToken> = None;

    if let Some(cached) = store.load_disk_cache(&cache_path) {
        let _ = evt_tx.send(BgEvent::ConfigLoaded(cached));
        ctx.request_repaint();
    }

    while let Some(cmd) = cmd_rx.recv().await {
        match cmd {
            BgCommand::RefreshConfig => match store.refresh(&client).await {
                Ok(()) => {
                    store.save_disk_cache(&cache_path);
                    if let Some(cfg) = store.cached().cloned() {
                        let _ = evt_tx.send(BgEvent::ConfigLoaded(cfg));
                        ctx.request_repaint();
                    }
                }
                Err(e) => {
                    let msg = e.to_string();
                    if store.cached().is_none() {
                        let _ = evt_tx.send(BgEvent::ConfigFailed(msg));
                    } else {
                        let _ = evt_tx.send(BgEvent::StatusError(msg));
                    }
                    ctx.request_repaint();
                }
            },
            BgCommand::DownloadThumbnail { view_id, url, crop } => {
                let thumb_file = thumbs_dir.join(format!("{view_id}.jpg"));
                let cached_bytes = std::fs::read(&thumb_file).ok();
                let bytes = match cached_bytes {
                    Some(b) => Some(b),
                    None => {
                        let token = CancellationToken::new();
                        match download_bytes(&client, &url, token).await {
                            Ok(raw) => {
                                let processed = if let Some(c) = crop {
                                    crop_thumbnail_bytes(&raw, c).unwrap_or(raw)
                                } else {
                                    raw
                                };
                                let _ = std::fs::write(&thumb_file, &processed);
                                Some(processed)
                            }
                            Err(_) => None,
                        }
                    }
                };
                if let Some(data) = bytes {
                    if let Ok((width, height, rgba)) = decode_rgba(&data) {
                        let _ = evt_tx.send(BgEvent::ThumbnailReady {
                            view_id,
                            width,
                            height,
                            rgba,
                        });
                        ctx.request_repaint();
                    }
                }
            }
            BgCommand::SetWallpaper {
                view_id,
                scaling,
                fit_scale,
                target_mode,
                display_choices,
                custom_crop,
            } => {
                if let Some(prev) = active_cancel.take() {
                    prev.cancel();
                }
                let cancel = CancellationToken::new();
                active_cancel = Some(cancel.clone());

                let source_view_id = custom_crop.map(|(id, _)| id).unwrap_or(view_id);
                let Ok(cfg) = store.get_config(&client).await else {
                    continue;
                };
                let displays = platform::enumerate_displays();
                let max_w = displays.iter().map(|d| d.info.width).max().unwrap_or(1920);
                let max_h = displays.iter().map(|d| d.info.height).max().unwrap_or(1080);

                let Some(src) = cfg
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

                let ts = chrono::Utc::now().timestamp();
                let raw_path = paths.images_dir.join(format!("{source_view_id}-{ts}.jpg"));
                let evt_progress = evt_tx.clone();
                let ctx_progress = ctx.clone();

                let downloaded =
                    download_to_path(&client, &src.url, &raw_path, cancel, move |pct| {
                        let _ = evt_progress.send(BgEvent::DownloadProgress(pct));
                        ctx_progress.request_repaint();
                    })
                    .await;

                let Ok(raw_file) = downloaded else {
                    continue;
                };

                let working_path = if let Some((_, crop)) = custom_crop {
                    let cropped_path = paths.images_dir.join(format!("{view_id}-{ts}.jpg"));
                    match crop_image_to_file(&raw_file, &cropped_path, crop) {
                        Ok(p) => p,
                        Err(e) => {
                            let _ = evt_tx.send(BgEvent::StatusError(e.to_string()));
                            ctx.request_repaint();
                            continue;
                        }
                    }
                } else {
                    raw_file
                };

                let infos: Vec<_> = display_choices_input(&displays);
                let enabled = get_enabled_displays(target_mode, &infos, &display_choices);

                for (i, d) in displays.iter().enumerate() {
                    let is_enabled = enabled.get(i).copied().unwrap_or(true);
                    if !should_set_wallpaper(target_mode, is_enabled, false, true, true) {
                        continue;
                    }
                    match compose_wallpaper(
                        &working_path,
                        &d.geometry,
                        scaling,
                        fit_scale,
                        &mut last_safe_areas,
                    ) {
                        Ok(composed) => {
                            if let Err(e) =
                                platform::set_wallpaper(d.monitor_index, &composed, scaling)
                            {
                                let _ = evt_tx.send(BgEvent::StatusError(e));
                            }
                        }
                        Err(e) => {
                            let _ = evt_tx.send(BgEvent::StatusError(e.to_string()));
                        }
                    }
                }

                let _ = evt_tx.send(BgEvent::WallpaperUpdated {
                    view_id,
                    update_interval_secs: src.update_interval.max(60),
                });
                ctx.request_repaint();
            }
        }
    }
}

fn display_choices_input(
    displays: &[ConnectedDisplay],
) -> Vec<spaceeye_core::display_targets::DisplayInfo> {
    displays.iter().map(|d| d.info.clone()).collect()
}
