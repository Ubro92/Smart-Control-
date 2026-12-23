//! Overview page: temperatures, fans and devices at a glance (live values come from the
//! background process; without it the page says so).

use super::{theme, App};
use crate::config::FanKind;
use eframe::egui;

fn stat(ui: &mut egui::Ui, title: &str, value: String, sub: &str) {
    theme::card(ui, None, |ui| {
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_min_height(92.0);
            ui.label(egui::RichText::new(title).strong().size(13.0).color(theme::MUTED));
            ui.label(egui::RichText::new(value).strong().size(26.0));
            ui.label(egui::RichText::new(sub).color(theme::MUTED));
        });
    });
}

impl App {
    pub(super) fn overview_page(&mut self, ui: &mut egui::Ui) {
        let Some(live) = self.live.clone() else {
            theme::card(ui, None, |ui| {
                ui.label("Il programma in background non è attivo: avvia Tabula (doppio clic sull'exe) per vedere i valori in tempo reale.");
            });
            return;
        };
        let temp = |id: &str| live.sensors.get(id).map_or("-".to_string(), |v| format!("{v:.0} °C"));
        let nzxt: Vec<f32> = live.fans.iter().filter(|f| f.kind == FanKind::Nzxt).filter_map(|f| live.sensors.get(&format!("fan.nzxt.{}.rpm", f.channel)).copied()).collect();
        let cpu_fan = live.sensors.get("fan.mobo.1.rpm").map_or("-".to_string(), |r| format!("{r:.0} rpm"));
        let hub_avg = if nzxt.is_empty() { "-".to_string() } else { format!("{:.0} rpm", nzxt.iter().sum::<f32>() / nzxt.len() as f32) };
        let mobo_managed = self.cfg.mobo_fans;

        ui.columns(4, |c| {
            stat(&mut c[0], "CPU (Tctl)", temp("cpu.tctl"), "processore");
            stat(&mut c[1], "GPU", temp("gpu.0.temp"), "scheda video");
            stat(&mut c[2], "Ventola CPU", cpu_fan, if mobo_managed { "comandata da Tabula" } else { "gestita dal BIOS" });
            stat(&mut c[3], "Ventole hub NZXT", hub_avg, &format!("media di {} ventole", nzxt.len()));
        });
        ui.add_space(4.0);
        let board_on = self.cfg.mobo_fans || self.cfg.board_led.enabled;
        let ram_on = self.cfg.ram_led.enabled;
        let nzxt_fans = live.fans.iter().filter(|f| f.kind == FanKind::Nzxt).count();
        ui.columns(2, |c| {
            theme::card(&mut c[0], None, |ui| {
                ui.label(egui::RichText::new("Ventole").strong().size(13.0).color(theme::MUTED));
                if live.fans.is_empty() {
                    ui.weak("Nessuna ventola gestita da Tabula.");
                }
                for f in &live.fans {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(egui::vec2(100.0, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.set_min_width(100.0);
                            ui.add(egui::Label::new(&f.name).truncate())
                        });
                        theme::bar(ui, f.duty as f32 / 100.0, (ui.available_width() - 150.0).max(40.0));
                        let key = if f.kind == FanKind::Mobo { "mobo" } else { "nzxt" };
                        let rpm = live.sensors.get(&format!("fan.{key}.{}.rpm", f.channel));
                        ui.label(egui::RichText::new(match rpm {
                            Some(r) => format!("{} % · {r:.0} giri/min", f.duty),
                            None => format!("{} %", f.duty),
                        }).color(theme::MUTED));
                    });
                }
            });
            theme::card(&mut c[1], None, |ui| {
                ui.label(egui::RichText::new("Dispositivi").strong().size(13.0).color(theme::MUTED));
                let line = |ui: &mut egui::Ui, ok: bool, name: &str, sub: &str, state: &str| {
                    ui.separator();
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.0, if ok { theme::OK } else { egui::Color32::from_gray(110) });
                        ui.vertical(|ui| {
                            ui.label(name);
                            ui.label(egui::RichText::new(sub).size(13.0).color(theme::MUTED));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(egui::RichText::new(state).color(theme::MUTED)));
                    });
                };
                line(ui, live.connected, "Hub NZXT Smart Device V2", &format!("{nzxt_fans} ventole, {} accessori LED", live.accessories.len()), if live.connected { "Connesso" } else { "Non trovato" });
                line(ui, board_on, "Scheda madre", "LED scheda, striscia ARGB, ventola CPU", if board_on { "Gestita" } else { "BIOS / Armoury Crate" });
                line(ui, ram_on, "Memoria RAM", "LED dei moduli DDR5", if ram_on { "Gestita" } else { "Non gestita" });
            });
        });
        ui.add_space(4.0);
        theme::card(ui, None, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Profilo rapido").strong().size(13.0).color(theme::MUTED));
                ui.add_space(12.0);
                let active = self.cfg.active_profile.clone();
                let mut pick = None;
                for n in self.cfg.profile_names() {
                    if theme::chip(ui, n == active, n.clone()).clicked() {
                        pick = Some(n);
                    }
                }
                if let Some(n) = pick.filter(|n| *n != active) {
                    self.cfg.select_profile(&n);
                    self.rebuild_sources();
                    self.mark_dirty();
                }
                ui.label(egui::RichText::new("Vale per tutte le ventole.").color(theme::MUTED));
            });
        });
    }
}
