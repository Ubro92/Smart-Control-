//! "Scheda madre" tab: opt-in control of the motherboard fan headers (Super I/O).

use super::{theme, App};
use crate::config::FanKind;
use crate::sensors::superio::HEADER_NAMES;
use eframe::egui;

impl App {
    pub(super) fn board_tab(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        theme::card(ui, Some("Ventole della scheda madre"), |ui| {
            let mut on = self.cfg.mobo_fans;
            if ui.checkbox(&mut on, "Gestisci le ventole collegate alla scheda madre (CPU Fan, Chassis, AIO Pump)").changed() {
                self.cfg.mobo_fans = on;
                if on {
                    self.cfg.add_mobo_fans();
                    self.rebuild_sources();
                }
                changed = true;
            }
            ui.weak("Disattivato: le ventole restano sotto il controllo del BIOS. Attivo: CamLite imposta la velocità secondo le curve della scheda Ventole e restituisce il controllo al BIOS quando si chiude.");
            ui.weak("Per sicurezza CPU Fan e CPU OPT non scendono sotto il 20% e la pompa AIO sotto il 50%.");
            if self.cfg.mobo_fans {
                ui.weak("Le curve di ogni intestazione si modificano nella scheda Ventole (voci «scheda madre»).");
            }
        });
        if self.cfg.mobo_fans {
            theme::card(ui, Some("Chi comanda ogni intestazione"), |ui| {
                ui.weak("Se non è spuntata, l'intestazione resta sotto la curva del BIOS (CamLite non la tocca). Spunta solo quelle con una ventola collegata.");
                for ch in 1..=7u8 {
                    if let Some(f) = self.cfg.fans.iter_mut().find(|f| f.kind == FanKind::Mobo && f.channel == ch) {
                        let mut on = f.enabled;
                        if ui.checkbox(&mut on, format!("{}: controlla CamLite", f.name)).changed() {
                            f.enabled = on;
                            changed = true;
                        }
                    }
                }
            });
        }
        theme::card(ui, Some("Stato attuale"), |ui| {
            let Some(live) = &self.live else {
                ui.weak("Valori live non disponibili (programma in background non attivo).");
                return;
            };
            let mut any = false;
            egui::Grid::new("mobo_live").num_columns(3).spacing([24.0, 6.0]).show(ui, |ui| {
                ui.strong("Intestazione");
                ui.strong("Giri/min");
                ui.strong("Duty");
                ui.end_row();
                for (i, name) in HEADER_NAMES.iter().enumerate() {
                    let rpm = live.sensors.get(&format!("fan.mobo.{}.rpm", i + 1));
                    let duty = live.sensors.get(&format!("fan.mobo.{}.duty", i + 1));
                    if rpm.is_none() && duty.is_none() {
                        continue;
                    }
                    any = true;
                    ui.label(*name);
                    ui.label(rpm.map_or("-".into(), |v| format!("{v:.0}")));
                    ui.label(duty.map_or("-".into(), |v| format!("{v:.0}%")));
                    ui.end_row();
                }
            });
            if !any {
                ui.weak("Chip Super I/O non rilevato: attiva l'opzione sopra e verifica che PawnIO sia installato.");
            }
            let temps: Vec<_> = live.sensors.iter().filter(|(k, _)| k.starts_with("mobo.temp.")).collect();
            if !temps.is_empty() {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    for (k, v) in temps {
                        ui.label(format!("{}: {v:.0} °C", k.trim_start_matches("mobo.temp.")));
                    }
                });
            }
        });
        let _ = FanKind::Mobo;
        if changed {
            self.mark_dirty();
        }
    }
}
