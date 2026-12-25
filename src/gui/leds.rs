//! Per-device LED editing: keeping `segments` in step with the connected accessories, and the
//! ring / strip widgets used to paint individual LEDs.

use crate::config::{default_led_count, LedCfg, Segment};
use eframe::egui::{self, Color32, Pos2, Sense, Stroke, Vec2};

/// Make `led.segments` match the accessories of its channel (names and order), keeping the
/// colours and LED counts of devices that are still there. Returns true if anything changed.
pub fn sync_segments(led: &mut LedCfg, accessories: &[(u8, String)]) -> bool {
    let wanted: Vec<&String> = accessories.iter().filter(|a| a.0 == led.channel).map(|a| &a.1).collect();
    if wanted.is_empty() {
        return false; // no information: leave what the user has
    }
    let same = wanted.len() == led.segments.len() && wanted.iter().zip(&led.segments).all(|(w, s)| **w == s.name);
    if same {
        return false;
    }
    let base = led.colors.first().cloned().unwrap_or_else(|| "FF5000".into());
    let old = std::mem::take(&mut led.segments);
    led.segments = wanted
        .iter()
        .enumerate()
        .map(|(i, name)| match old.get(i).filter(|s| &s.name == *name) {
            Some(s) => s.clone(),
            None => Segment { name: (*name).clone(), leds: default_led_count(name), colors: vec![base.clone()] },
        })
        .collect();
    true
}

/// Expand to one colour per LED (so single LEDs can be edited).
pub fn expand(seg: &mut Segment) {
    let full: Vec<String> = (0..seg.leds).map(|i| seg.color_at(i)).collect();
    seg.colors = full;
}

/// Shrink back to one colour when every LED is the same.
pub fn collapse(seg: &mut Segment) {
    if let Some(first) = seg.colors.first() {
        if seg.colors.iter().all(|c| c == first) {
            let f = first.clone();
            seg.colors = vec![f];
        }
    }
}

/// Change the LED count, keeping the colours that still exist (new LEDs copy the last one).
pub fn resize(seg: &mut Segment, leds: usize) {
    expand(seg);
    let last = seg.colors.last().cloned().unwrap_or_else(|| "000000".into());
    seg.colors.resize(leds, last);
    seg.leds = leds;
    collapse(seg);
}

/// Linear gradient from `a` to `b` over the segment's LEDs.
pub fn gradient(seg: &mut Segment, a: [u8; 3], b: [u8; 3]) {
    let n = seg.leds.max(1);
    seg.colors = (0..n)
        .map(|i| {
            let k = if n == 1 { 0.0 } else { i as f32 / (n - 1) as f32 };
            let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
            hex([mix(a[0], b[0]), mix(a[1], b[1]), mix(a[2], b[2])])
        })
        .collect();
}

pub fn hex(c: [u8; 3]) -> String {
    format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

pub fn unhex(s: &str) -> [u8; 3] {
    crate::config::parse_hex_color(s).map(|(r, g, b)| [r, g, b]).unwrap_or([0, 0, 0])
}

/// Space taken by `led_widget`: a square for a fan, a strip as wide as its LEDs need.
pub fn widget_size(leds: usize, ring: bool) -> Vec2 {
    if ring {
        Vec2::splat(160.0)
    } else {
        Vec2::new((leds as f32 * 22.0).clamp(160.0, 420.0), 36.0)
    }
}

/// Draw one device and let the user click / drag over LEDs to paint them with `brush`.
/// Returns true when a colour changed. `ring` = circular fan, otherwise a straight strip.
pub fn led_widget(ui: &mut egui::Ui, seg: &mut Segment, ring: bool, brush: [u8; 3], highlight: Option<usize>) -> bool {
    let n = seg.leds.max(1);
    let size = widget_size(n, ring);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let radius = rect.width().min(rect.height()) / 2.0 - 10.0;
    let led_r = if ring { (std::f32::consts::PI * radius / n as f32).clamp(4.0, 10.0) } else { (rect.width() / n as f32 / 2.0 - 1.0).clamp(3.0, 9.0) };

    if ring {
        painter.circle_stroke(center, radius + 6.0, Stroke::new(1.0, Color32::from_gray(50)));
    }
    let pos = |i: usize| -> Pos2 {
        if ring {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * i as f32 / n as f32;
            center + Vec2::new(a.cos(), a.sin()) * radius
        } else {
            let step = (rect.width() - 2.0 * led_r) / (n.max(2) - 1) as f32;
            Pos2::new(rect.left() + led_r + step * i as f32, center.y)
        }
    };

    let mut changed = false;
    if resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on() {
        if let Some(p) = resp.interact_pointer_pos() {
            let nearest = (0..n).min_by(|a, b| pos(*a).distance(p).partial_cmp(&pos(*b).distance(p)).unwrap_or(std::cmp::Ordering::Equal));
            if let Some(i) = nearest {
                if pos(i).distance(p) < led_r * 2.5 + 8.0 {
                    if seg.colors.len() != seg.leds {
                        expand(seg);
                    }
                    let new = hex(brush);
                    if seg.colors[i] != new {
                        seg.colors[i] = new;
                        changed = true;
                    }
                }
            }
        }
    }
    if changed {
        collapse(seg);
    }
    for i in 0..n {
        let c = unhex(&seg.color_at(i));
        let col = Color32::from_rgb(c[0], c[1], c[2]);
        painter.circle_filled(pos(i), led_r, col);
        let edge = if highlight == Some(i) { Stroke::new(2.5, Color32::WHITE) } else { Stroke::new(1.0, Color32::from_gray(70)) };
        painter.circle_stroke(pos(i), led_r, edge);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn led(names: &[&str]) -> LedCfg {
        let mut l = LedCfg::fixed(1, "00FF00", 1.0);
        l.segments = names.iter().map(|n| Segment { name: n.to_string(), leds: 8, colors: vec!["112233".into()] }).collect();
        l
    }

    fn acc(names: &[&str]) -> Vec<(u8, String)> {
        names.iter().map(|n| (1u8, n.to_string())).collect()
    }

    #[test]
    fn sync_creates_and_keeps_segments() {
        let mut l = LedCfg::fixed(1, "00FF00", 1.0);
        assert!(sync_segments(&mut l, &acc(&["AER RGB 2 120 mm", "F140 RGB"])));
        assert_eq!(l.segments.len(), 2);
        assert_eq!(l.segments[0].leds, 8);
        assert_eq!(l.segments[0].colors, vec!["00FF00".to_string()]);
        l.segments[0].colors = vec!["AABBCC".into()];
        assert!(!sync_segments(&mut l, &acc(&["AER RGB 2 120 mm", "F140 RGB"])), "unchanged");
        assert!(sync_segments(&mut l, &acc(&["AER RGB 2 120 mm", "AER RGB 2 140 mm"])));
        assert_eq!(l.segments[0].colors, vec!["AABBCC".to_string()], "first device kept its colours");
    }

    #[test]
    fn sync_without_information_is_a_noop() {
        let mut l = led(&["A"]);
        assert!(!sync_segments(&mut l, &[]));
        assert!(!sync_segments(&mut l, &[(2, "X".into())]));
        assert_eq!(l.segments.len(), 1);
    }

    #[test]
    fn expand_collapse_resize_gradient() {
        let mut s = Segment { name: "A".into(), leds: 4, colors: vec!["FF0000".into()] };
        expand(&mut s);
        assert_eq!(s.colors.len(), 4);
        s.colors[1] = "00FF00".into();
        collapse(&mut s);
        assert_eq!(s.colors.len(), 4, "not uniform, stays expanded");
        resize(&mut s, 6);
        assert_eq!((s.leds, s.colors.len()), (6, 6));
        assert_eq!(s.colors[5], "FF0000");
        resize(&mut s, 2);
        assert_eq!(s.colors, vec!["FF0000".to_string(), "00FF00".to_string()]);
        gradient(&mut s, [0, 0, 0], [255, 255, 255]);
        assert_eq!(s.colors, vec!["000000".to_string(), "FFFFFF".to_string()]);
        let mut u = Segment { name: "A".into(), leds: 3, colors: vec!["010101".into(), "010101".into(), "010101".into()] };
        collapse(&mut u);
        assert_eq!(u.colors.len(), 1);
    }
}
