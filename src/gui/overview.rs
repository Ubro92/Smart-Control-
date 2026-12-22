//! Overview page: temperatures, fans and devices at a glance (live values come from the
//! background process; without it the page says so).

use super::{theme, App};
use eframe::egui;

impl App {
    pub(super) fn overview_page(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Panoramica").strong().size(22.0));
        let Some(live) = self.live.clone() else {
            theme::card(ui, None, |ui| {
                ui.label("Il programma in background non è attivo: avvia CamLite (doppio clic sull'exe) per vedere i valori in tempo reale.");
            });
            return;
        };
        theme::card(ui, Some("Temperature"), |ui| {
            ui.horizontal_wrapped(|ui| {
                for (id, label) in [("cpu.tctl", "CPU (Tctl)"), ("gpu.0.temp", "GPU")] {
                    if let Some(v) = live.sensors.get(id) {
                        ui.label(egui::RichText::new(format!("{label}: {v:.0} °C")).size(18.0));
                        ui.add_space(16.0);
                    }
                }
                for (k, v) in live.sensors.iter().filter(|(k, _)| k.starts_with("mobo.temp.")) {
                    ui.label(format!("{}: {v:.0} °C", k.trim_start_matches("mobo.temp.")));
                }
            });
        });
        theme::card(ui, Some("Ventole"), |ui| {
            if live.fans.is_empty() {
                ui.weak("Nessuna ventola gestita da CamLite.");
            }
            egui::Grid::new("ov_fans").num_columns(4).spacing([28.0, 6.0]).show(ui, |ui| {
                for f in &live.fans {
                    ui.label(&f.name);
                    ui.label(f.temp.map_or("-".into(), |t| format!("{t:.0} °C")));
                    ui.label(format!("{}%", f.duty));
                    let rpm = (f.kind == crate::config::FanKind::Mobo).then(|| live.sensors.get(&format!("fan.mobo.{}.rpm", f.channel))).flatten();
                    ui.label(rpm.map_or(String::new(), |r| format!("{r:.0} giri/min")));
                    ui.end_row();
                }
            });
        });
        theme::card(ui, Some("Dispositivi"), |ui| {
            let line = |ui: &mut egui::Ui, ok: bool, name: &str, note: &str| {
                ui.horizontal(|ui| {
                    ui.colored_label(if ok { theme::OK } else { egui::Color32::from_gray(120) }, "●");
                    ui.label(name);
                    ui.weak(note);
                });
            };
            line(ui, live.connected, "Hub NZXT Smart Device V2", if live.connected { "connesso" } else { "non trovato (NZXT CAM è chiuso?)" });
            line(ui, self.cfg.mobo_fans || self.cfg.board_led.enabled, "Scheda madre", if self.cfg.mobo_fans || self.cfg.board_led.enabled { "gestita da CamLite" } else { "non gestita (BIOS / Armoury Crate)" });
            line(ui, self.cfg.ram_led.enabled, "Memoria RAM", if self.cfg.ram_led.enabled { "LED gestiti da CamLite" } else { "LED non gestiti" });
        });
        theme::card(ui, Some("Profilo ventole"), |ui| {
            ui.label(format!("Attivo: {}", self.cfg.active_profile));
            ui.weak("Si cambia nelle pagine Ventole di ogni dispositivo.");
        });
    }
}
