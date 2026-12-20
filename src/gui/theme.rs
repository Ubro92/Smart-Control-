//! Look & feel: dark, orange accent, rounded cards.

use eframe::egui::{self, Color32, CornerRadius, FontId, Margin, Stroke, TextStyle};

pub const ACCENT: Color32 = Color32::from_rgb(255, 80, 0);
pub const OK: Color32 = Color32::from_rgb(80, 200, 120);
pub const WARN: Color32 = Color32::from_rgb(240, 190, 60);
pub const BAD: Color32 = Color32::from_rgb(235, 100, 100);
const BG: Color32 = Color32::from_rgb(18, 20, 24);
const CARD: Color32 = Color32::from_rgb(28, 31, 38);
const CARD_EDGE: Color32 = Color32::from_rgb(44, 48, 58);

pub fn apply(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::dark());
    ctx.global_style_mut(|style| {
        use TextStyle::*;
        style.text_styles = [
            (Heading, FontId::proportional(22.0)),
            (Body, FontId::proportional(15.0)),
            (Button, FontId::proportional(15.0)),
            (Small, FontId::proportional(12.5)),
            (Monospace, FontId::monospace(13.5)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size.y = 28.0;
        style.spacing.slider_width = 220.0;
        let v = &mut style.visuals;
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.extreme_bg_color = Color32::from_rgb(12, 13, 16);
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.hyperlink_color = ACCENT;
        let r = CornerRadius::same(8);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = r;
        }
        v.widgets.inactive.bg_fill = Color32::from_rgb(40, 44, 54);
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(40, 44, 54);
        v.widgets.hovered.bg_fill = Color32::from_rgb(58, 63, 76);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(58, 63, 76);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, CARD_EDGE);
    });
}

/// A rounded panel with an optional title.
pub fn card<R>(ui: &mut egui::Ui, title: Option<&str>, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, CARD_EDGE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(t) = title {
                ui.label(egui::RichText::new(t).strong().size(16.5));
                ui.add_space(2.0);
            }
            add(ui)
        })
        .inner
}

/// Pill-shaped toggle used for profiles, fans and sensors.
pub fn chip(ui: &mut egui::Ui, selected: bool, text: impl Into<String>) -> egui::Response {
    let text: String = text.into();
    let label = if selected { egui::RichText::new(text).color(Color32::WHITE).strong() } else { egui::RichText::new(text) };
    ui.add(egui::Button::new(label).selected(selected).corner_radius(CornerRadius::same(16)).min_size(egui::vec2(0.0, 30.0)))
}
