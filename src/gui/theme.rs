//! Look & feel: dark, orange accent, rounded cards.

use eframe::egui::{self, Color32, CornerRadius, FontId, Margin, Stroke, TextStyle};

pub const ACCENT: Color32 = Color32::from_rgb(255, 106, 26);
pub const OK: Color32 = Color32::from_rgb(80, 200, 120);
pub const WARN: Color32 = Color32::from_rgb(240, 190, 60);
pub const BAD: Color32 = Color32::from_rgb(235, 100, 100);
pub const BG: Color32 = Color32::from_rgb(15, 16, 19);
pub const NAV: Color32 = Color32::from_rgb(21, 22, 26);
pub const CARD: Color32 = Color32::from_rgb(22, 23, 28);
const CARD_EDGE: Color32 = Color32::from_rgb(36, 38, 45);
pub const FILL: Color32 = Color32::from_rgb(35, 37, 44);
const FILL_HOVER: Color32 = Color32::from_rgb(51, 54, 63);
pub const MUTED: Color32 = Color32::from_rgb(154, 158, 170);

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
        v.extreme_bg_color = Color32::from_rgb(12, 13, 15);
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.hyperlink_color = ACCENT;
        let r = CornerRadius::same(8);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = r;
        }
        v.widgets.inactive.bg_fill = FILL;
        v.widgets.inactive.weak_bg_fill = FILL;
        v.widgets.hovered.bg_fill = FILL_HOVER;
        v.widgets.hovered.weak_bg_fill = FILL_HOVER;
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
    let fill = if selected { Color32::from_rgb(28, 23, 19) } else if hovered { FILL } else { CARD };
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
        p.rect_filled(rect, CornerRadius::same(9), FILL);
        p.rect_filled(egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 8.0), egui::vec2(3.0, 20.0)), CornerRadius::same(2), ACCENT);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(9), Color32::from_rgb(28, 30, 36));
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


/// On/off switch.
pub fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(38.0, 22.0), egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool(resp.id, *on);
    let mix = |a: Color32, b: Color32| Color32::from_rgb((a.r() as f32 + (b.r() as f32 - a.r() as f32) * t) as u8, (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t) as u8, (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t) as u8);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(11), mix(FILL_HOVER, ACCENT));
    let x = rect.left() + 11.0 + (rect.width() - 22.0) * t;
    p.circle_filled(egui::pos2(x, rect.center().y), 8.0, mix(MUTED, Color32::WHITE));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Thin progress bar with the accent colour.
pub fn bar(ui: &mut egui::Ui, frac: f32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 6.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(3), Color32::from_rgb(42, 44, 52));
    if frac > 0.0 {
        let mut r = rect;
        r.set_width((rect.width() * frac.clamp(0.0, 1.0)).max(6.0));
        p.rect_filled(r, CornerRadius::same(3), ACCENT);
    }
}

/// Underlined tab strip; returns true when the selection changed.
pub fn tabs<T: PartialEq + Copy>(ui: &mut egui::Ui, current: &mut T, items: &[(T, &str)]) -> bool {
    let mut changed = false;
    let start = ui.cursor().min;
    let width = ui.available_width();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (v, label) in items {
            let sel = *current == *v;
            let col = if sel { Color32::WHITE } else { MUTED };
            let font = FontId::proportional(15.0);
            let galley = ui.painter().layout_no_wrap((*label).to_string(), font, col);
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(galley.size().x + 32.0, 38.0), egui::Sense::click());
            ui.painter().galley(egui::pos2(rect.left() + 16.0, rect.center().y - galley.size().y / 2.0), galley, col);
            if sel {
                ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(rect.left(), rect.bottom() - 2.0), egui::vec2(rect.width(), 2.0)), CornerRadius::ZERO, ACCENT);
            }
            if resp.clicked() && !sel {
                *current = *v;
                changed = true;
            }
            resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
    });
    ui.painter().line_segment([egui::pos2(start.x, start.y + 38.0), egui::pos2(start.x + width, start.y + 38.0)], Stroke::new(1.0, CARD_EDGE));
    ui.add_space(6.0);
    changed
}
