//! Windows 11 Fluent Light theme tokens ported directly from `src/renderer/skin.ts`.

use egui::{Color32, FontData, FontDefinitions, FontFamily, Rounding, Stroke, Vec2, Visuals};

pub const WINDOW_WIDTH: f32 = 460.0;
pub const WINDOW_HEIGHT: f32 = 680.0;

pub const BG_WINDOW: Color32 = Color32::from_rgb(243, 243, 243);
pub const BG_CARD: Color32 = Color32::WHITE;
pub const BG_CONTROL: Color32 = Color32::from_rgb(252, 252, 252);
pub const BG_CONTROL_HOVER: Color32 = Color32::from_rgb(245, 245, 245);
pub const BG_DIALOG: Color32 = Color32::from_rgb(249, 249, 249);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(26, 26, 26);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(97, 97, 97);
pub const TEXT_TERTIARY: Color32 = Color32::from_rgb(140, 140, 140);

pub const ACCENT: Color32 = Color32::from_rgb(0, 95, 184); // #005fb8
pub const ACCENT_PRESSED: Color32 = Color32::from_rgb(0, 76, 150);
pub const ACCENT_SUBTLE: Color32 = Color32::from_rgb(225, 238, 252);
pub const ON_ACCENT: Color32 = Color32::WHITE;

pub const SEPARATOR: Color32 = Color32::from_rgb(224, 224, 224);
pub const BORDER_HOVER: Color32 = Color32::from_rgb(190, 190, 190);
pub const STATUS_SUCCESS: Color32 = Color32::from_rgb(15, 123, 15);
pub const STATUS_DANGER: Color32 = Color32::from_rgb(196, 43, 28);

/// Applies Windows 11 Fluent Light visuals to the egui context.
pub fn apply_fluent_light(ctx: &egui::Context) {
    let mut visuals = Visuals::light();
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.panel_fill = BG_WINDOW;
    visuals.window_fill = BG_DIALOG;
    visuals.extreme_bg_color = Color32::WHITE;
    visuals.faint_bg_color = Color32::from_rgb(236, 236, 236);
    visuals.hyperlink_color = ACCENT;

    // Subtle Fluent selection fill so selected tabs/chips stay legible with dark text
    visuals.selection.bg_fill = ACCENT_SUBTLE;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);

    visuals.window_rounding = Rounding::same(8.0);
    visuals.window_stroke = Stroke::new(1.0_f32, SEPARATOR);

    let radius = Rounding::same(4.0);
    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, SEPARATOR);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.rounding = radius;

    visuals.widgets.inactive.bg_fill = BG_CONTROL;
    visuals.widgets.inactive.weak_bg_fill = BG_CONTROL;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, SEPARATOR);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = radius;

    visuals.widgets.hovered.bg_fill = BG_CONTROL_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_CONTROL_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_HOVER);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.rounding = radius;

    visuals.widgets.active.bg_fill = ACCENT_PRESSED;
    visuals.widgets.active.weak_bg_fill = ACCENT_PRESSED;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, ON_ACCENT);
    visuals.widgets.active.rounding = radius;

    ctx.set_visuals(visuals);

    // Consistent Fluent spacing
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.scroll.bar_width = 8.0;
    ctx.set_style(style);

    load_cjk_fallback_fonts(ctx);
}

/// Attempts to register system CJK fonts so Simplified Chinese renders cleanly.
fn load_cjk_fallback_fonts(ctx: &egui::Context) {
    let candidates = [
        // Windows 11
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyhbd.ttc",
        r"C:\Windows\Fonts\simsun.ttc",
        // Linux dev fallback
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ];

    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = FontDefinitions::default();
            fonts
                .font_data
                .insert("cjk_fallback".to_owned(), FontData::from_owned(bytes));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .push("cjk_fallback".to_owned());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("cjk_fallback".to_owned());
            ctx.set_fonts(fonts);
            tracing::info!("Loaded CJK fallback font from {path}");
            return;
        }
    }
}

/// Renders a Fluent Light surface card container.
pub fn fluent_card<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, SEPARATOR))
        .rounding(Rounding::same(6.0))
        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
        .show(ui, add_contents)
        .inner
}

/// Renders a Fluent Light accent primary button.
pub fn accent_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(text).color(ON_ACCENT).strong())
        .fill(ACCENT)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(4.0));
    ui.add(btn)
}
