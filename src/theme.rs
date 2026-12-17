//! Farben und Grundstil. Die App ist absichtlich dunkel, wie ein Kino.

use eframe::egui::{self, Color32, Rounding, Stroke, TextStyle, FontId, vec2};

pub const ACCENT: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x3D);
pub const ACCENT_DARK: Color32 = Color32::from_rgb(0xCF, 0x4A, 0x1F);
pub const BG: Color32 = Color32::from_rgb(0x0B, 0x0B, 0x0F);
pub const SURFACE: Color32 = Color32::from_rgb(0x14, 0x14, 0x1B);
pub const SURFACE_VARIANT: Color32 = Color32::from_rgb(0x1E, 0x1E, 0x28);
pub const HOVER: Color32 = Color32::from_rgb(0x2A, 0x2A, 0x38);
pub const TEXT: Color32 = Color32::from_rgb(0xED, 0xED, 0xF2);
pub const MUTED: Color32 = Color32::from_rgb(0xB9, 0xB9, 0xC6);
pub const OUTLINE: Color32 = Color32::from_rgb(0x3A, 0x3A, 0x48);
pub const DANGER: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x6B);
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x0B, 0x0B, 0x0F);

pub fn setup(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = SURFACE;
    visuals.extreme_bg_color = SURFACE_VARIANT;
    visuals.faint_bg_color = SURFACE;
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0_f32, ON_ACCENT);
    visuals.window_rounding = Rounding::same(12.0);
    visuals.window_stroke = Stroke::new(1.0_f32, OUTLINE);

    let w = &mut visuals.widgets;
    w.noninteractive.bg_fill = SURFACE;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, OUTLINE);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.noninteractive.rounding = Rounding::same(8.0);
    w.inactive.bg_fill = SURFACE_VARIANT;
    w.inactive.weak_bg_fill = SURFACE_VARIANT;
    w.inactive.bg_stroke = Stroke::NONE;
    w.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.inactive.rounding = Rounding::same(18.0);
    w.hovered.bg_fill = HOVER;
    w.hovered.weak_bg_fill = HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    w.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.hovered.rounding = Rounding::same(18.0);
    w.active.bg_fill = ACCENT_DARK;
    w.active.weak_bg_fill = ACCENT_DARK;
    w.active.bg_stroke = Stroke::NONE;
    w.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    w.active.rounding = Rounding::same(18.0);
    w.open.bg_fill = SURFACE_VARIANT;
    w.open.rounding = Rounding::same(8.0);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = vec2(8.0, 8.0);
    style.spacing.button_padding = vec2(12.0, 7.0);
    style.text_styles.insert(
        TextStyle::Body,
        FontId::proportional(15.0),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::proportional(15.0),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::proportional(12.5),
    );
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::proportional(22.0),
    );
    ctx.set_style(style);
}

/// Rundes, gefülltes Knopf-Aussehen für Hauptaktionen.
pub fn primary_button(text: &str) -> egui::Button<'static> {
    let text = text.to_string();
    egui::Button::new(
        egui::RichText::new(text)
            .color(ON_ACCENT)
            .strong()
            .size(15.0),
    )
    .fill(ACCENT)
    .stroke(Stroke::NONE)
    .rounding(Rounding::same(20.0))
    .min_size(vec2(0.0, 34.0))
}

pub fn tonal_button(text: &str) -> egui::Button<'static> {
    let text = text.to_string();
    egui::Button::new(egui::RichText::new(text).color(TEXT).size(14.5))
        .fill(SURFACE_VARIANT)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(20.0))
        .min_size(vec2(0.0, 32.0))
}
