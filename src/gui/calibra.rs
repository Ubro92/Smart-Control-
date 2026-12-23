//! "Calibra colori": LEDs of different controllers render the same colour a little
//! differently. Each device gets a red/green/blue gain, tuned by eye against a test colour
//! shown on every device, and applied to every colour that is sent (see `Config::calibrated`).

use super::{theme, App};
use eframe::egui;

const TESTS: [(&str, [u8; 3]); 5] = [("Rosso", [255, 0, 0]), ("Verde", [0, 255, 0]), ("Blu", [0, 0, 255]), ("Bianco", [255, 255, 255]), ("Arancione", [255, 80, 0])];

const DEVICES: [(&str, &str, &str); 6] = [
    ("hub1", "Ventole sul canale 1", "Hub NZXT · canale LED 1"),
    ("hub2", "Striscia sul canale 2", "Hub NZXT · canale LED 2"),
    ("board", "LED scheda madre", "ASUS Aura"),
    ("argb", "Striscia ARGB", "ASUS Aura · connettore ARGB"),
    ("ram1", "RAM, modulo 1", "TEAMGROUP · SMBus 0x71"),
    ("ram2", "RAM, modulo 2", "TEAMGROUP · SMBus 0x73"),
];

impl App {
    pub(super) fn calibra_page(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("I LED di dispositivi diversi non rendono lo stesso colore allo stesso modo. Qui imposti, per ogni dispositivo, quanto rosso, verde e blu inviare, finché tutti sembrano uguali. La correzione vale per tutti i colori e gli effetti, anche quando le luci seguono il colore di Windows.").color(theme::MUTED));
        let mut changed = false;
        let mut test_on = self.cfg.calibration.test.is_some();
        let cur = self.cfg.calibration.test.unwrap_or(TESTS[0].1);
        theme::card(ui, None, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Colore di prova").strong().size(13.0).color(theme::MUTED));
                    ui.add_space(8.0);
                    for (name, rgb) in TESTS {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 4.0, egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                        if theme::chip(ui, test_on && cur == rgb, name).clicked() {
                            self.cfg.calibration.test = Some(rgb);
                            test_on = true;
                            changed = true;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    if theme::toggle(ui, &mut test_on).changed() {
                        self.cfg.calibration.test = test_on.then_some(cur);
                        changed = true;
                    }
                    ui.label(egui::RichText::new("Mostra il colore di prova su tutti i dispositivi").color(theme::MUTED));
                });
            });
        });
        let cal = &mut self.cfg.calibration;
        let shown = cal.test.unwrap_or(cur);
        for (key, name, sub) in DEVICES {
            let managed = match key {
                "hub1" | "hub2" => true,
                "board" | "argb" => self.cfg.board_led.enabled,
                _ => self.cfg.ram_led.enabled,
            };
            let mut g = cal.gain(key);
            let before = g;
            theme::card(ui, None, |ui| {
                ui.horizontal(|ui| {
                    let sent = [0, 1, 2].map(|i| (shown[i] as u32 * g[i] as u32 / 100) as u8);
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(56.0, 40.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 8.0, egui::Color32::from_rgb(sent[0], sent[1], sent[2]));
                    ui.vertical(|ui| {
                        ui.set_width(190.0);
                        ui.label(egui::RichText::new(name).strong());
                        ui.label(egui::RichText::new(if managed { sub } else { "non gestito da Tabula" }).size(13.0).color(theme::MUTED));
                    });
                    ui.spacing_mut().slider_width = 90.0;
                    for (idx, (l, c)) in [("R", egui::Color32::from_rgb(255, 106, 106)), ("G", egui::Color32::from_rgb(95, 224, 138)), ("B", egui::Color32::from_rgb(106, 160, 255))].into_iter().enumerate() {
                        ui.label(egui::RichText::new(l).color(c).strong());
                        ui.add(egui::Slider::new(&mut g[idx], 20..=100).show_value(false).trailing_fill(true));
                        ui.add_sized([38.0, 18.0], egui::Label::new(egui::RichText::new(format!("{}%", g[idx])).color(theme::MUTED)));
                    }
                });
            });
            if g != before {
                if g == [100; 3] {
                    cal.gains.remove(key);
                } else {
                    cal.gains.insert(key.to_string(), g);
                }
                changed = true;
            }
        }
        ui.horizontal(|ui| {
            if ui.button("Prossimo colore di prova").clicked() {
                let i = TESTS.iter().position(|t| t.1 == cur).map_or(0, |i| (i + 1) % TESTS.len());
                self.cfg.calibration.test = Some(TESTS[i].1);
                changed = true;
            }
            if ui.button("Azzera tutto").clicked() {
                self.cfg.calibration.gains.clear();
                changed = true;
            }
            ui.label(egui::RichText::new("Controlla a occhio, con la luminosità che usi di solito. Si salva da solo. 100 % = nessuna correzione.").color(theme::MUTED));
        });
        if changed {
            self.mark_dirty();
        }
    }
}
