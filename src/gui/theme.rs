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

/// Small pictures for lighting effects, painted with plain shapes (no image files).
#[derive(Clone, Copy, PartialEq)]
pub enum Glyph {
    Dot,
    Pulse,
    Flash,
    Cycle,
    Rainbow,
    Wave,
    Chase,
    Off,
}

fn arc_points(c: egui::Pos2, r: f32, from: f32, to: f32) -> Vec<egui::Pos2> {
    let n = 18;
    (0..=n)
        .map(|i| {
            let a = from + (to - from) * i as f32 / n as f32;
            c + egui::vec2(a.cos(), a.sin()) * r
        })
        .collect()
}

fn paint_glyph(p: &egui::Painter, c: egui::Pos2, g: Glyph, col: Color32) {
    let st = Stroke::new(2.2, col);
    match g {
        Glyph::Dot => {
            p.circle_filled(c, 9.0, ACCENT);
        }
        Glyph::Pulse => {
            let pts = [(-16.0, 4.0), (-8.0, 4.0), (-4.0, -10.0), (2.0, 12.0), (6.0, 0.0), (16.0, 0.0)];
            p.add(egui::Shape::line(pts.iter().map(|(x, y)| c + egui::vec2(*x, *y)).collect(), st));
        }
        Glyph::Flash => {
            let pts = [(0.0, -14.0), (3.0, -3.0), (14.0, 0.0), (3.0, 3.0), (0.0, 14.0), (-3.0, 3.0), (-14.0, 0.0), (-3.0, -3.0), (0.0, -14.0)];
            p.add(egui::Shape::line(pts.iter().map(|(x, y)| c + egui::vec2(*x, *y)).collect(), st));
        }
        Glyph::Cycle => {
            for k in 0..4 {
                let a = k as f32 * std::f32::consts::TAU / 4.0;
                p.add(egui::Shape::line(arc_points(c, 12.0, a, a + 1.1), st));
            }
        }
        Glyph::Rainbow => {
            for (r, col2) in [(14.0, Color32::from_rgb(255, 80, 0)), (9.5, Color32::from_rgb(240, 200, 60)), (5.0, Color32::from_rgb(80, 160, 255))] {
                p.add(egui::Shape::line(arc_points(c + egui::vec2(0.0, 7.0), r, std::f32::consts::PI, std::f32::consts::TAU), Stroke::new(2.4, col2)));
            }
        }
        Glyph::Wave => {
            let pts: Vec<_> = (0..=20).map(|i| c + egui::vec2(-16.0 + i as f32 * 1.6, (i as f32 * 0.55).sin() * 7.0)).collect();
            p.add(egui::Shape::line(pts, st));
        }
        Glyph::Chase => {
            for k in 0..6 {
                let a = k as f32 * std::f32::consts::TAU / 6.0;
                let alpha = (60 + k * 38) as u8;
                p.circle_filled(c + egui::vec2(a.cos(), a.sin()) * 12.0, 2.6, Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), alpha));
            }
        }
        Glyph::Off => {
            p.circle_stroke(c, 11.0, st);
            p.line_segment([c + egui::vec2(-8.0, 8.0), c + egui::vec2(8.0, -8.0)], st);
        }
    }
}

/// Selectable tile with a painted picture and a label: one per lighting effect.
pub fn effect_tile(ui: &mut egui::Ui, selected: bool, label: &str, glyph: Glyph) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(92.0, 76.0), egui::Sense::click());
    let hovered = resp.hovered();
    let p = ui.painter();
    let fill = if selected { Color32::from_rgb(44, 30, 22) } else if hovered { Color32::from_rgb(40, 44, 54) } else { CARD };
    p.rect_filled(rect, CornerRadius::same(10), fill);
    p.rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.0, if selected { ACCENT } else { CARD_EDGE }), egui::StrokeKind::Inside);
    let col = if selected { Color32::WHITE } else { Color32::from_gray(190) };
    paint_glyph(p, rect.center_top() + egui::vec2(0.0, 26.0), glyph, col);
    p.text(rect.center_bottom() - egui::vec2(0.0, 8.0), egui::Align2::CENTER_BOTTOM, label, FontId::proportional(13.0), col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Row of effect tiles; returns the id of the one clicked.
pub fn effect_grid<'a>(ui: &mut egui::Ui, current: &str, options: &[(&'a str, &str, Glyph)]) -> Option<&'a str> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        for (id, label, g) in options {
            if effect_tile(ui, current == *id, label, *g).clicked() {
                picked = Some(*id);
            }
        }
    });
    picked
}

/// Full-width entry of the left navigation, with an accent bar when selected and, for
/// devices, a status dot (`Some(true)` = connected / managed).
pub fn nav_item(ui: &mut egui::Ui, selected: bool, label: &str, dot: Option<bool>) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(9), Color32::from_rgb(38, 42, 52));
        p.rect_filled(egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 8.0), egui::vec2(3.0, 20.0)), CornerRadius::same(2), ACCENT);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(9), Color32::from_rgb(28, 31, 38));
    }
    let col = if selected { Color32::WHITE } else { Color32::from_gray(185) };
    let mut x = 16.0;
    if let Some(on) = dot {
        p.circle_filled(rect.left_center() + egui::vec2(20.0, 0.0), 4.0, if on { OK } else { Color32::from_gray(90) });
        x = 36.0;
    }
    p.text(rect.left_center() + egui::vec2(x, 0.0), egui::Align2::LEFT_CENTER, label, FontId::proportional(15.0), col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Small muted heading above a group of navigation entries.
pub fn nav_group(ui: &mut egui::Ui, text: &str) {
    ui.add_space(14.0);
    ui.label(egui::RichText::new(text.to_uppercase()).size(11.0).color(Color32::from_gray(120)));
    ui.add_space(2.0);
}

/// Dashed placeholder entry ("+ Aggiungi dispositivo").
pub fn nav_add(ui: &mut egui::Ui, text: &str, hint: &str) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::hover());
    let r = rect.shrink(1.0);
    let st = Stroke::new(1.0, Color32::from_gray(75));
    let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    ui.painter().extend(egui::Shape::dashed_line(&pts, st, 4.0, 3.0));
    ui.painter().text(rect.left_center() + egui::vec2(14.0, 0.0), egui::Align2::LEFT_CENTER, text, FontId::proportional(14.0), Color32::from_gray(130));
    resp.on_hover_text(hint);
}
