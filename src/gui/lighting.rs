//! "Illuminazione" tab: effects per channel, or a colour for every device / LED.

use super::{leds, theme, App};
use crate::config::{parse_hex_color, LedCfg};
use crate::device::nzxt_sdv2::{is_per_led_mode, MAX_LEDS_PER_CHANNEL, MODES};
use eframe::egui;

const SPEEDS: [(&str, &str); 5] =
    [("slowest", "Molto lenta"), ("slower", "Lenta"), ("normal", "Normale"), ("faster", "Veloce"), ("fastest", "Molto veloce")];
const PALETTE: [[u8; 3]; 9] = [
    [255, 80, 0],
    [255, 255, 255],
    [255, 0, 0],
    [255, 200, 0],
    [0, 255, 0],
    [0, 255, 255],
    [0, 80, 255],
    [160, 0, 255],
    [0, 0, 0],
];

fn mode_label(name: &str) -> String {
    match name {
        "off" => "Spento".into(),
        "fixed" => "Colore fisso".into(),
        "fading" => "Dissolvenza".into(),
        "spectrum-wave" => "Onda spettro".into(),
        "pulse" => "Impulso".into(),
        "breathing" => "Respiro".into(),
        "candle" => "Candela".into(),
        "starry-night" => "Notte stellata".into(),
        "rainbow-flow" => "Flusso arcobaleno".into(),
        "super-rainbow" => "Super arcobaleno".into(),
        "rainbow-pulse" => "Impulso arcobaleno".into(),
        other => other.replace('-', " "),
    }
}

fn is_fan(name: &str) -> bool {
    name.contains("AER") || name.starts_with('F') && name.contains("RGB")
}

impl App {
    pub(super) fn lighting_tab(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        if self.cfg.lighting.is_empty() {
            self.cfg.lighting.push(LedCfg::fixed(1, "FF5000", 1.0));
            changed = true;
        }
        let accessories = self.live.as_ref().map(|s| s.accessories.clone()).unwrap_or_default();
        let have_live = self.live.as_ref().is_some_and(|s| s.connected);

        for idx in 0..self.cfg.lighting.len() {
            // keep per-device segments in step with what is plugged in
            if is_per_led_mode(&self.cfg.lighting[idx].mode) {
                changed |= leds::sync_segments(&mut self.cfg.lighting[idx], &accessories);
            }
            let channel = self.cfg.lighting[idx].channel;
            let names: Vec<&str> = accessories.iter().filter(|(c, _)| *c == channel).map(|(_, n)| n.as_str()).collect();
            let title = if names.is_empty() {
                format!("Canale LED {channel}")
            } else if names.iter().all(|n| is_fan(n)) {
                "Ventole".to_string() + &if names.len() > 1 { format!(" ({})", names.len()) } else { String::new() }
            } else {
                names[0].to_string()
            };
            let subtitle = format!("Canale {channel} · {} dispositivi", names.len());
            theme::card(ui, None, |ui| {
                let per_led = is_per_led_mode(&self.cfg.lighting[idx].mode);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(&title).strong().size(16.0));
                        ui.label(egui::RichText::new(&subtitle).size(13.0).color(theme::MUTED));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let led = &mut self.cfg.lighting[idx];
                        let mut pct = led.brightness * 100.0;
                        ui.spacing_mut().slider_width = 130.0;
                        if ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).show_value(false).trailing_fill(true)).changed() {
                            led.brightness = (pct / 100.0).clamp(0.0, 1.0);
                            changed = true;
                        }
                        ui.label(egui::RichText::new("Luminosità").size(12.0).color(theme::MUTED));
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    let mut on = per_led;
                    if theme::toggle(ui, &mut on).changed() {
                        let l = &mut self.cfg.lighting[idx];
                        if on {
                            l.mode = "super-fixed".into();
                            leds::sync_segments(l, &accessories);
                        } else {
                            l.mode = "fixed".into();
                            l.test_led = None;
                            self.calibrating = None;
                        }
                        changed = true;
                    }
                    ui.label("Colori per singolo LED");
                });
                if per_led {
                    changed |= self.per_led_card(ui, idx, have_live);
                } else {
                    changed |= self.effect_card(ui, idx);
                }
            });
        }
        if changed {
            self.mark_dirty();
        }
    }

    fn effect_card(&mut self, ui: &mut egui::Ui, idx: usize) -> bool {
        let mut changed = false;
        let led = &mut self.cfg.lighting[idx];
        use super::theme::Glyph as G;
        if let Some(m) = theme::effect_grid(
            ui,
            &led.mode,
            &[("fixed", "Fisso", G::Dot), ("breathing", "Respiro", G::Pulse), ("pulse", "Pulsazione", G::Flash), ("spectrum-wave", "Ciclo colore", G::Cycle), ("rainbow-flow", "Arcobaleno", G::Rainbow), ("covering-marquee", "Inseguimento", G::Chase), ("off", "Spento", G::Off)],
        ) {
            led.mode = m.to_string();
            changed = true;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Tutti gli effetti:");
            egui::ComboBox::from_id_salt(("mode", led.channel)).selected_text(mode_label(&led.mode)).show_ui(ui, |ui| {
                for m in MODES {
                    if ui.selectable_label(led.mode == m.name, mode_label(m.name)).clicked() {
                        led.mode = m.name.to_string();
                        changed = true;
                    }
                }
            });
            ui.label("Velocità:");
            egui::ComboBox::from_id_salt(("speed", led.channel))
                .selected_text(SPEEDS.iter().find(|s| s.0 == led.speed).map_or("Normale", |s| s.1))
                .show_ui(ui, |ui| {
                    for (v, l) in SPEEDS {
                        if ui.selectable_label(led.speed == v, l).clicked() {
                            led.speed = v.to_string();
                            changed = true;
                        }
                    }
                });
        });
        let def = MODES.iter().find(|m| m.name == led.mode).unwrap_or(&MODES[1]);
        while led.colors.len() < def.min_colors {
            led.colors.push("FF5000".into());
            changed = true;
        }
        if led.colors.len() > def.max_colors {
            led.colors.truncate(def.max_colors);
            changed = true;
        }
        if def.max_colors == 0 {
            ui.weak("Questo effetto non usa colori.");
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label("Colori:");
                let removable = led.colors.len() > def.min_colors;
                let mut remove = None;
                for (ci, c) in led.colors.iter_mut().enumerate() {
                    let (r, g, b) = parse_hex_color(c).unwrap_or((255, 80, 0));
                    let mut rgb = [r, g, b];
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        *c = leds::hex(rgb);
                        changed = true;
                    }
                    if removable && ui.small_button("×").clicked() {
                        remove = Some(ci);
                    }
                }
                if let Some(ci) = remove {
                    led.colors.remove(ci);
                    changed = true;
                }
                if led.colors.len() < def.max_colors && ui.small_button("+ colore").clicked() {
                    led.colors.push("FFFFFF".into());
                    changed = true;
                }
            });
        }
        changed
    }

    fn per_led_card(&mut self, ui: &mut egui::Ui, idx: usize, have_live: bool) -> bool {
        let mut changed = false;
        let channel = self.cfg.lighting[idx].channel;
        let mut brush = self.brush;
        let mut grad = self.grad;

        ui.horizontal_wrapped(|ui| {
            let led = &mut self.cfg.lighting[idx];
            if theme::chip(ui, led.mode == "super-fixed", "Fisso").clicked() {
                led.mode = "super-fixed".into();
                changed = true;
            }
            if theme::chip(ui, led.mode == "super-breathing", "Respiro").clicked() {
                led.mode = "super-breathing".into();
                changed = true;
            }
        });

        ui.horizontal_wrapped(|ui| {
            ui.label("Pennello:");
            ui.color_edit_button_srgb(&mut brush);
            for p in PALETTE {
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
                ui.painter().rect_filled(rect, 6.0, egui::Color32::from_rgb(p[0], p[1], p[2]));
                let sel = p == brush;
                ui.painter().rect_stroke(rect, 6.0, egui::Stroke::new(if sel { 2.5 } else { 1.0 }, if sel { egui::Color32::WHITE } else { egui::Color32::from_gray(80) }), egui::StrokeKind::Outside);
                if resp.clicked() {
                    brush = p;
                }
            }
        });
        ui.weak("Clicca o trascina sui LED per dipingerli con il pennello.");

        let test = self.cfg.lighting[idx].test_led;
        let led = &mut self.cfg.lighting[idx];
        if led.segments.is_empty() {
            ui.colored_label(
                theme::WARN,
                if have_live { "Nessun dispositivo rilevato su questo canale." } else { "Avvia il programma in background con il controller collegato: i dispositivi del canale vengono rilevati da lì." },
            );
        }
        let total: usize = led.segments.iter().map(|s| s.leds).sum();
        // One card per device, side by side while the window is wide enough (like NZXT CAM).
        ui.add_space(8.0);
        let gap = 10.0;
        let card_w = |s: &crate::config::Segment| leds::widget_size(s.leds, is_fan(&s.name)).x.max(190.0) + 24.0;
        let mut rows: Vec<Vec<usize>> = vec![vec![]];
        let mut used = 0.0;
        for (i, s) in led.segments.iter().enumerate() {
            let w = card_w(s);
            if used > 0.0 && used + gap + w > ui.available_width() {
                rows.push(vec![]);
                used = 0.0;
            }
            used += w + gap;
            rows.last_mut().expect("one row exists").push(i);
        }
        let small = |t: &str| egui::Button::new(egui::RichText::new(t).size(13.0)).fill(theme::CARD);
        let mut first = vec![0usize; led.segments.len()];
        for i in 1..first.len() {
            first[i] = first[i - 1] + led.segments[i - 1].leds;
        }
        ui.spacing_mut().item_spacing.y = gap;
        for row in rows {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for si in row {
                    let seg = &mut led.segments[si];
                    let ring = is_fan(&seg.name);
                    let hl = test.and_then(|t| t.checked_sub(first[si])).filter(|i| *i < seg.leds);
                    egui::Frame::new().fill(theme::FILL).corner_radius(10).inner_margin(12).show(ui, |ui| {
                        ui.set_width(card_w(seg) - 24.0);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(format!("{}. {}", si + 1, seg.name)).strong());
                            ui.horizontal(|ui| {
                                let mut n = seg.leds;
                                if ui.add(egui::DragValue::new(&mut n).range(1..=MAX_LEDS_PER_CHANNEL).suffix(" LED")).on_hover_text("Numero di LED del dispositivo (usa la calibrazione se non sei sicuro)").changed() {
                                    leds::resize(seg, n);
                                    changed = true;
                                }
                                if ui.add(small("Pennello")).on_hover_text("Tutti i LED col colore del pennello").clicked() {
                                    seg.colors = vec![leds::hex(brush)];
                                    changed = true;
                                }
                                if ui.add(small("Spegni")).clicked() {
                                    seg.colors = vec!["000000".into()];
                                    changed = true;
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.color_edit_button_srgb(&mut grad.0);
                                ui.label("a");
                                ui.color_edit_button_srgb(&mut grad.1);
                                if ui.add(small("Sfumatura")).clicked() {
                                    leds::gradient(seg, grad.0, grad.1);
                                    changed = true;
                                }
                            });
                            ui.add_space(4.0);
                            changed |= leds::led_widget(ui, seg, ring, brush, hl);
                        });
                    });
                }
            });
        }
        if total > MAX_LEDS_PER_CHANNEL {
            ui.colored_label(theme::BAD, format!("{total} LED configurati: il controller ne pilota al massimo {MAX_LEDS_PER_CHANNEL} per canale."));
        }

        // calibration helper
        ui.separator();
        let mut calibrating = self.calibrating == Some(channel);
        if ui
            .checkbox(&mut calibrating, "Calibrazione: accendi un LED alla volta per contare i LED di ogni dispositivo")
            .changed()
        {
            self.calibrating = calibrating.then_some(channel);
            if !calibrating {
                self.cfg.lighting[idx].test_led = None;
            } else {
                self.cfg.lighting[idx].test_led = Some(0);
            }
            changed = true;
        }
        if calibrating {
            let led = &mut self.cfg.lighting[idx];
            let max = total.clamp(1, MAX_LEDS_PER_CHANNEL) - 1;
            let mut k = led.test_led.unwrap_or(0).min(max.max(1) * 2);
            if ui.add(egui::Slider::new(&mut k, 0..=(MAX_LEDS_PER_CHANNEL - 1)).text("LED acceso (numero)")).changed() {
                led.test_led = Some(k);
                changed = true;
            }
            ui.weak("Sposta il cursore: la luce bianca passa da un dispositivo al successivo. Quando salta alla ventola dopo, il numero di LED del precedente è il valore giusto da impostare sopra.");
        }
        self.brush = brush;
        self.grad = grad;
        changed
    }
}
