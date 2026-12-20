//! Interactive fan-curve plot: drag points, double-click to add, right-click to remove.

use crate::curve::Curve;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};

pub const T_MIN: f32 = 20.0;
pub const T_MAX: f32 = 100.0;

/// Move point `i` to (t, d), keeping the curve strictly increasing in temperature.
pub fn move_point(curve: &mut Curve, i: usize, t: f32, d: f32) {
    let pts = &mut curve.0;
    let lo = if i == 0 { T_MIN } else { pts[i - 1].0 + 1.0 };
    let hi = if i + 1 == pts.len() { T_MAX } else { pts[i + 1].0 - 1.0 };
    pts[i] = (t.round().clamp(lo, hi.max(lo)), d.round().clamp(0.0, 100.0));
}

/// Insert a point keeping the order; refuses if one already exists within 1 °C.
pub fn add_point(curve: &mut Curve, t: f32, d: f32) -> bool {
    let t = t.round().clamp(T_MIN, T_MAX);
    if curve.0.iter().any(|p| (p.0 - t).abs() < 1.0) {
        return false;
    }
    curve.0.push((t, d.round().clamp(0.0, 100.0)));
    curve.0.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    true
}

/// Returns true when the curve was modified. `live` = (current smoothed temp, current duty).
pub fn curve_editor(ui: &mut egui::Ui, id: egui::Id, curve: &mut Curve, live: Option<(f32, f32)>, height: f32) -> bool {
    let mut changed = false;
    let width = ui.available_width().max(260.0);
    let (resp, painter) = ui.allocate_painter(Vec2::new(width, height), Sense::click());
    let outer = resp.rect;
    let plot = Rect::from_min_max(outer.min + Vec2::new(34.0, 8.0), outer.max - Vec2::new(10.0, 22.0));

    let to_screen = |t: f32, d: f32| {
        Pos2::new(
            plot.left() + (t - T_MIN) / (T_MAX - T_MIN) * plot.width(),
            plot.bottom() - d / 100.0 * plot.height(),
        )
    };
    let from_screen = |p: Pos2| {
        (
            T_MIN + (p.x - plot.left()) / plot.width() * (T_MAX - T_MIN),
            (plot.bottom() - p.y) / plot.height() * 100.0,
        )
    };

    let visuals = ui.visuals().clone();
    let grid = visuals.widgets.noninteractive.bg_stroke.color;
    let text = visuals.text_color();
    painter.rect_filled(plot, 4.0, visuals.extreme_bg_color);

    for d in (0..=100).step_by(20) {
        let y = to_screen(T_MIN, d as f32).y;
        painter.line_segment([Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)], Stroke::new(1.0, grid));
        painter.text(Pos2::new(plot.left() - 4.0, y), egui::Align2::RIGHT_CENTER, format!("{d}%"), egui::FontId::proportional(11.0), text);
    }
    for t in (T_MIN as i32..=T_MAX as i32).step_by(10) {
        let x = to_screen(t as f32, 0.0).x;
        painter.line_segment([Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())], Stroke::new(1.0, grid));
        painter.text(Pos2::new(x, plot.bottom() + 3.0), egui::Align2::CENTER_TOP, format!("{t}°"), egui::FontId::proportional(11.0), text);
    }

    // The line (flat before the first and after the last point, like the engine does).
    let accent = Color32::from_rgb(255, 80, 0);
    let mut line: Vec<Pos2> = Vec::new();
    if let (Some(first), Some(last)) = (curve.0.first(), curve.0.last()) {
        line.push(to_screen(T_MIN, first.1));
        line.extend(curve.0.iter().map(|p| to_screen(p.0, p.1)));
        line.push(to_screen(T_MAX, last.1));
    }
    painter.add(egui::Shape::line(line, Stroke::new(2.0, accent)));

    // Live marker: where the fan is right now.
    if let Some((t, d)) = live {
        let p = to_screen(t.clamp(T_MIN, T_MAX), d.clamp(0.0, 100.0));
        painter.line_segment([Pos2::new(p.x, plot.top()), Pos2::new(p.x, plot.bottom())], Stroke::new(1.0, Color32::from_rgb(80, 200, 120)));
        painter.circle_filled(p, 5.0, Color32::from_rgb(80, 200, 120));
    }

    // Points: drag to move, right click to delete.
    let n = curve.0.len();
    let mut remove = None;
    for i in 0..n {
        let (t, d) = curve.0[i];
        let center = to_screen(t, d);
        let hit = Rect::from_center_size(center, Vec2::splat(18.0));
        let r = ui.interact(hit, id.with(("pt", i)), Sense::click_and_drag());
        if r.dragged() {
            if let Some(p) = r.interact_pointer_pos() {
                let (nt, nd) = from_screen(p);
                move_point(curve, i, nt, nd);
                changed = true;
            }
        }
        if r.secondary_clicked() && n > 2 {
            remove = Some(i);
        }
        let hot = r.hovered() || r.dragged();
        painter.circle_filled(center, if hot { 7.0 } else { 5.0 }, accent);
        painter.circle_stroke(center, if hot { 7.0 } else { 5.0 }, Stroke::new(1.5, Color32::WHITE));
        if hot {
            painter.text(
                center + Vec2::new(0.0, -12.0),
                egui::Align2::CENTER_BOTTOM,
                format!("{}°C: {}%", t as i32, d as i32),
                egui::FontId::proportional(12.0),
                text,
            );
        }
    }
    if let Some(i) = remove {
        curve.0.remove(i);
        changed = true;
    }

    // Double click on empty space adds a point.
    if resp.double_clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            if plot.contains(p) {
                let (t, d) = from_screen(p);
                changed |= add_point(curve, t, d);
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c() -> Curve {
        Curve(vec![(30.0, 10.0), (50.0, 30.0), (80.0, 100.0)])
    }

    #[test]
    fn move_keeps_order_and_bounds() {
        let mut cv = c();
        move_point(&mut cv, 1, 200.0, 250.0);
        assert_eq!(cv.0[1], (79.0, 100.0));
        move_point(&mut cv, 0, -5.0, -5.0);
        assert_eq!(cv.0[0], (T_MIN, 0.0));
        assert!(cv.validate().is_ok());
    }

    #[test]
    fn add_inserts_sorted_and_rejects_duplicates() {
        let mut cv = c();
        assert!(add_point(&mut cv, 65.0, 60.0));
        assert_eq!(cv.0.iter().map(|p| p.0).collect::<Vec<_>>(), vec![30.0, 50.0, 65.0, 80.0]);
        assert!(!add_point(&mut cv, 65.4, 10.0));
        assert!(cv.validate().is_ok());
    }
}
