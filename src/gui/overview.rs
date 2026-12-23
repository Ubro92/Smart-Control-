//! Overview page: temperatures, fans and devices at a glance (live values come from the
//! background process; without it the page says so).

use super::{theme, App};
use eframe::egui;

impl App {
    pub(super) fn overview_page(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Panoramica").strong().size(22.0));
        let Some(live) = self.live.clone() else {
            theme::card(ui, None, |ui| {
                ui.label("Il programma in background non è attivo: avvia Tabula (doppio clic sull'exe) per vedere i valori in tempo reale.");
            });
            return;
        };
        ui.add_space(6.0);
        // Temperature tiles.
        ui.horizontal_wrapped(|ui| {
            let mut tiles: Vec<(String, f32)> = Vec::new();
            for (id, label) in [("cpu.tctl", "CPU"), ("gpu.0.temp", "GPU")] {
                if let Some(v) = live.sensors.get(id) {
                    tiles.push((label.into(), *v as f32));
                }
            }
            for (k, v) in live.sensors.iter().filter(|(k, _)| k.starts_with("mobo.temp.")) {
                tiles.push((k.trim_start_matches("mobo.temp.").to_string(), *v as f32));
            }
            for (label, v) in tiles {
                let col = if v >= 80.0 { theme::BAD } else if v >= 65.0 { theme::WARN } else { theme::OK };
                theme::card(ui, None, |ui| {
                    ui.set_width(110.0);
                    ui.label(egui::RichText::new(label).size(12.0).color(egui::Color32::from_gray(140)));
                    ui.label(egui::RichText::new(format!("{v:.0}\u{b0}")).size(30.0).strong().color(col));
                });
            }
        });
        ui.add_space(8.0);
        // Device rows.
        let hub_note = if live.connected { "connesso" } else { "non trovato (NZXT CAM è chiuso?)" };
        let board_on = self.cfg.mobo_fans || self.cfg.board_led.enabled;
        let ram_on = self.cfg.ram_led.enabled;
        theme::card(ui, Some("Dispositivi"), |ui| {
            let line = |ui: &mut egui::Ui, ok: bool, name: &str, note: &str| {
                ui.horizontal(|ui| {
                    ui.colored_label(if ok { theme::OK } else { egui::Color32::from_gray(120) }, "\u{25cf}");
                    ui.label(egui::RichText::new(name).strong());
                    ui.weak(note);
                });
                ui.add_space(2.0);
            };
            line(ui, live.connected, "Hub NZXT Smart Device V2", hub_note);
            line(ui, board_on, "Scheda madre", if board_on { "gestita da Tabula" } else { "non gestita (BIOS / Armoury Crate)" });
            line(ui, ram_on, "Memoria RAM", if ram_on { "LED gestiti da Tabula" } else { "LED non gestiti" });
        });
        ui.add_space(8.0);
        theme::card(ui, Some("Ventole"), |ui| {
            if live.fans.is_empty() {
                ui.weak("Nessuna ventola gestita da Tabula.");
            }
            egui::Grid::new("ov_fans").num_columns(4).spacing([24.0, 10.0]).show(ui, |ui| {
                for f in &live.fans {
                    ui.label(egui::RichText::new(&f.name).strong());
                    ui.add(egui::ProgressBar::new(f.duty as f32 / 100.0).desired_width(160.0).fill(theme::ACCENT).text(format!("{}%", f.duty)));
                    ui.label(f.temp.map_or("-".into(), |t| format!("{t:.0} \u{b0}C")));
                    let rpm = (f.kind == crate::config::FanKind::Mobo).then(|| live.sensors.get(&format!("fan.mobo.{}.rpm", f.channel))).flatten();
                    ui.weak(rpm.map_or(String::new(), |r| format!("{r:.0} giri/min")));
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            ui.weak(format!("Profilo attivo: {}", self.cfg.active_profile));
        });
    }
}
