//! "Calibra colori": LEDs of different controllers render the same colour a little differently.
//! For every device you set, by eye, what must be sent to get a pure red, a pure green and a
//! pure blue; every other colour is the same mix, so it holds for all colours and effects (see
//! `Config::calibrated`).

use super::{theme, App};
use crate::config::{apply_matrix, Matrix, IDENTITY};
use eframe::egui::{self, Color32};

const TESTS: [(&str, [u8; 3]); 5] = [("Rosso", [255, 0, 0]), ("Verde", [0, 255, 0]), ("Blu", [0, 0, 255]), ("Bianco", [255, 255, 255]), ("Arancione", [255, 80, 0])];
const PRIMARIES: [(&str, [u8; 3]); 3] = [("Rosso puro", [255, 0, 0]), ("Verde puro", [0, 255, 0]), ("Blu puro", [0, 0, 255])];

const DEVICES: [(&str, &str, &str); 6] = [
    ("hub1", "Ventole, canale 1", "Hub NZXT · canale LED 1"),
    ("hub2", "Striscia, canale 2", "Hub NZXT · canale LED 2"),
    ("board", "LED scheda madre", "ASUS Aura"),
    ("argb", "Striscia ARGB", "ASUS Aura · connettore ARGB"),
    ("ram1", "RAM, modulo 1", "TEAMGROUP · SMBus 0x71"),
    ("ram2", "RAM, modulo 2", "TEAMGROUP · SMBus 0x73"),
];

fn swatch(ui: &mut egui::Ui, rgb: [u8; 3], size: egui::Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, 6.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
}

impl App {
    pub(super) fn calibra_page(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("I LED di dispositivi diversi non rendono lo stesso colore allo stesso modo. Accendi un colore di prova su tutti i dispositivi e, per quello che si discosta, regola cosa inviare per il rosso, il verde e il blu puri finché sembrano uguali agli altri. La correzione vale per tutti i colori e gli effetti, anche quando le luci seguono il colore di Windows.").color(theme::MUTED));
        let mut changed = false;
        let mut test_on = self.cfg.calibration.test.is_some();
        let cur = self.cfg.calibration.test.unwrap_or(TESTS[0].1);
        theme::card(ui, None, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Colore di prova").strong().size(13.0).color(theme::MUTED));
                    ui.add_space(8.0);
                    for (name, rgb) in TESTS {
                        swatch(ui, rgb, egui::vec2(14.0, 14.0));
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

        // which device is being tuned (kept in egui's memory: no need for a field)
        let sel_id = egui::Id::unique("calibra-device");
        let mut sel: usize = ui.data(|d| d.get_temp(sel_id)).unwrap_or(0).min(DEVICES.len() - 1);
        ui.horizontal_wrapped(|ui| {
            for (i, (key, name, _)) in DEVICES.iter().enumerate() {
                let edited = self.cfg.calibration.matrix(key) != IDENTITY;
                if theme::chip(ui, sel == i, if edited { format!("{name} •") } else { name.to_string() }).clicked() {
                    sel = i;
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(sel_id, sel));

        let (key, name, sub) = DEVICES[sel];
        let managed = match key {
            "hub1" | "hub2" => true,
            "board" | "argb" => self.cfg.board_led.enabled,
            _ => self.cfg.ram_led.enabled,
        };
        let mut m: Matrix = self.cfg.calibration.matrix(key);
        let before = m;
        theme::card(ui, None, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.label(egui::RichText::new(name).strong().size(16.0));
                ui.label(egui::RichText::new(if managed { sub } else { "non gestito da Tabula: attiva il dispositivo nella sua pagina" }).size(13.0).color(theme::MUTED));
                ui.add_space(6.0);
                for (row, (label, pure)) in PRIMARIES.iter().enumerate() {
                    ui.separator();
                    let active = test_on && cur == *pure;
                    ui.horizontal_wrapped(|ui| {
                        swatch(ui, apply_matrix(*pure, &m), egui::vec2(44.0, 30.0));
                        ui.vertical(|ui| {
                            ui.set_width(90.0);
                            let t = egui::RichText::new(*label).strong();
                            ui.label(if active { t.color(theme::ACCENT) } else { t });
                            ui.label(egui::RichText::new("colore inviato").size(12.0).color(theme::MUTED));
                        });
                        ui.spacing_mut().slider_width = 110.0;
                        for (idx, (l, c)) in [("R", Color32::from_rgb(255, 106, 106)), ("G", Color32::from_rgb(95, 224, 138)), ("B", Color32::from_rgb(106, 160, 255))].into_iter().enumerate() {
                            ui.label(egui::RichText::new(l).color(c).strong());
                            ui.add(egui::Slider::new(&mut m[row][idx], 0..=255).show_value(false).trailing_fill(true));
                            ui.add_sized([30.0, 18.0], egui::Label::new(egui::RichText::new(m[row][idx].to_string()).color(theme::MUTED)));
                        }
                    });
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Azzera questo dispositivo").clicked() {
                        m = IDENTITY;
                    }
                    if ui.button("Azzera tutto").clicked() {
                        self.cfg.calibration.matrix.clear();
                        self.cfg.calibration.gains.clear();
                        m = IDENTITY;
                        changed = true;
                    }
                });
            });
        });
        ui.label(egui::RichText::new("Esempio: se il rosso di un dispositivo tira all'arancione, nella riga «Rosso puro» aggiungi un po' di B. Controlla a occhio, con la luminosità che usi di solito. Si salva da solo.").color(theme::MUTED));

        if m != before {
            let cal = &mut self.cfg.calibration;
            cal.gains.remove(key);
            if m == IDENTITY {
                cal.matrix.remove(key);
            } else {
                cal.matrix.insert(key.to_string(), m);
            }
            changed = true;
        }
        if changed {
            self.mark_dirty();
        }
    }
}
