//! Motherboard and RAM pages: fan headers (Super I/O), Aura LEDs, ENE RAM LEDs.

use super::{theme, App};
use crate::config::FanKind;
use crate::sensors::superio::HEADER_NAMES;
use eframe::egui;

impl App {
    /// Motherboard fan headers (opt-in) and their live state.
    pub(super) fn board_fans(&mut self, ui: &mut egui::Ui) {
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
            ui.weak("Disattivato: le ventole restano sotto il controllo del BIOS. Attivo: Tabula imposta la velocità secondo le curve della scheda Ventole e restituisce il controllo al BIOS quando si chiude.");
            ui.weak("Per sicurezza CPU Fan e CPU OPT non scendono sotto il 20% e la pompa AIO sotto il 50%.");
            if self.cfg.mobo_fans {
                ui.weak("Le curve di ogni intestazione si modificano nella scheda Ventole (voci «scheda madre»).");
            }
        });
        if self.cfg.mobo_fans {
            theme::card(ui, Some("Chi comanda ogni intestazione"), |ui| {
                ui.weak("Se non è spuntata, l'intestazione resta sotto la curva del BIOS (Tabula non la tocca). Spunta solo quelle con una ventola collegata.");
                for ch in 1..=7u8 {
                    if let Some(f) = self.cfg.fans.iter_mut().find(|f| f.kind == FanKind::Mobo && f.channel == ch) {
                        let mut on = f.enabled;
                        if ui.checkbox(&mut on, format!("{}: controlla Tabula", f.name)).changed() {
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
        if changed {
            self.mark_dirty();
        }
    }

    /// Motherboard LEDs (Aura).
    pub(super) fn board_lights(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        theme::card(ui, Some("LED della scheda madre (ASUS Aura)"), |ui| {
            let b = &mut self.cfg.board_led;
            changed |= ui.checkbox(&mut b.enabled, "Gestisci i LED della scheda madre con Tabula").changed();
            ui.weak("Controller USB Aura 0B05:19AF. Chiudi Armoury Crate / Aura Sync, altrimenti si contendono i LED. Spenta = i LED restano come li lascia la scheda.");
            if b.enabled {
                let pick = |ui: &mut egui::Ui, label: &str, hex: &mut String| -> bool {
                    let (r, g, bl) = crate::config::parse_hex_color(hex).unwrap_or((255, 80, 0));
                    let mut rgb = [r, g, bl];
                    ui.label(label);
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        *hex = format!("{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
                        return true;
                    }
                    false
                };
                ui.horizontal(|ui| {
                    changed |= pick(ui, "LED sulla scheda / header RGB 12 V:", &mut b.rgb_color);
                    changed |= pick(ui, "Header indirizzabile (ARGB):", &mut b.argb_color);
                });
                ui.label("Effetto (animato da Tabula)");
                use super::theme::Glyph as G;
                if let Some(m) = theme::effect_grid(ui, &b.mode, &[("static", "Fisso", G::Dot), ("breathing", "Respiro", G::Pulse), ("cycle", "Ciclo colore", G::Cycle), ("rainbow", "Arcobaleno", G::Rainbow), ("wave", "Onda", G::Wave)]) {
                    b.mode = m.to_string();
                    changed = true;
                }
                if b.mode != "static" {
                    changed |= ui.add(egui::Slider::new(&mut b.speed, 0.1..=5.0).text("Velocità")).changed();
                }
                changed |= ui.add(egui::Slider::new(&mut b.brightness, 0.0..=1.0).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)).custom_parser(|t| t.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0)).trailing_fill(true).text("Luminosità")).changed();
                let mut n = b.argb_leds as u32;
                if ui.add(egui::Slider::new(&mut n, 1..=120).text("LED sull'header indirizzabile")).changed() {
                    b.argb_leds = n as u8;
                    changed = true;
                }
                let mut h = b.argb_headers as u32;
                if ui.add(egui::Slider::new(&mut h, 1..=3).text("Header ARGB con LED")).changed() {
                    b.argb_headers = h as u8;
                    changed = true;
                }
                changed |= ui.checkbox(&mut b.off, "Spegni tutti i LED").changed();
            }
        });
        if changed {
            self.mark_dirty();
        }
    }

    /// RAM LEDs (ENE) and the read-only scan.
    pub(super) fn ram_lights(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        theme::card(ui, Some("LED delle RAM (ENE, DDR5)"), |ui| {
            let r = &mut self.cfg.ram_led;
            changed |= ui.checkbox(&mut r.enabled, "Gestisci i LED delle RAM con Tabula").changed();
            ui.weak("Per ora colore fisso. Solo controller ENE verificati (AUDA0-E6K5-0101); scrive solo i registri LED, mai l'SPD. Chiudi Armoury Crate / Aura Sync / HWiNFO.");
            if r.enabled {
                let (cr, cg, cb) = crate::config::parse_hex_color(&r.color).unwrap_or((255, 80, 0));
                let mut rgb = [cr, cg, cb];
                ui.horizontal(|ui| {
                    ui.label("Colore:");
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        r.color = format!("{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
                        changed = true;
                    }
                });
                if r.module_colors.len() < 2 {
                    r.module_colors.resize(2, String::new());
                }
                for i in 0..2 {
                    ui.horizontal(|ui| {
                        let mut own = !r.module_colors[i].is_empty();
                        if ui.checkbox(&mut own, format!("Modulo {} colore proprio", i + 1)).changed() {
                            r.module_colors[i] = if own { r.color.clone() } else { String::new() };
                            changed = true;
                        }
                        if own {
                            let (mr, mg, mb) = crate::config::parse_hex_color(&r.module_colors[i]).unwrap_or((255, 80, 0));
                            let mut m = [mr, mg, mb];
                            if ui.color_edit_button_srgb(&mut m).changed() {
                                r.module_colors[i] = format!("{:02X}{:02X}{:02X}", m[0], m[1], m[2]);
                                changed = true;
                            }
                        }
                    });
                }
                if r.mode == "static" {
                    if r.module_leds.len() < 2 {
                        r.module_leds.resize(2, vec![]);
                    }
                    for i in 0..2 {
                        r.module_leds[i].resize(8, String::new());
                        egui::CollapsingHeader::new(format!("Modulo {}: colore dei singoli LED", i + 1)).id_salt(("ramleds", i)).show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                for l in 0..8 {
                                    let base = if r.module_colors[i].is_empty() { r.color.clone() } else { r.module_colors[i].clone() };
                                    let cur = if r.module_leds[i][l].is_empty() { base } else { r.module_leds[i][l].clone() };
                                    let (cr, cg, cb) = crate::config::parse_hex_color(&cur).unwrap_or((255, 80, 0));
                                    let mut c = [cr, cg, cb];
                                    if ui.color_edit_button_srgb(&mut c).changed() {
                                        r.module_leds[i][l] = format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2]);
                                        changed = true;
                                    }
                                }
                            });
                            if ui.button("Azzera (usa il colore del modulo)").clicked() {
                                r.module_leds[i] = vec![String::new(); 8];
                                changed = true;
                            }
                        });
                    }
                }
                ui.label("Effetto (hardware, sperimentale)");
                use super::theme::Glyph as G;
                if let Some(m) = theme::effect_grid(ui, &r.mode, &[("static", "Fisso", G::Dot), ("breathing", "Respiro", G::Pulse), ("flashing", "Lampeggio", G::Flash), ("spectrum", "Spettro", G::Cycle), ("rainbow", "Arcobaleno", G::Rainbow)]) {
                    r.mode = m.to_string();
                    changed = true;
                }
                if r.mode != "static" {
                    let mut sp = r.speed as i32;
                    if ui.add(egui::Slider::new(&mut sp, 0..=4).text("Velocità")).changed() {
                        r.speed = sp as u8;
                        changed = true;
                    }
                }
                changed |= ui.add(egui::Slider::new(&mut r.brightness, 0.0..=1.0).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)).custom_parser(|t| t.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0)).trailing_fill(true).text("Luminosità")).changed();
                changed |= ui.checkbox(&mut r.off, "Spegni i LED delle RAM").changed();
            }
        });
        theme::card(ui, Some("RAM (diagnostica, sola lettura)"), |ui| {
            ui.weak("Cerca i moduli RAM e il loro controller LED sul bus SMBus senza scrivere nulla. Chiede i permessi di amministratore e salva il risultato in ramscan.txt accanto all'exe.");
            if ui.button("Scansiona le RAM").clicked() {
                if let Ok(exe) = std::env::current_exe() {
                    crate::elevate::relaunch_elevated(&exe.to_string_lossy(), "ramscan");
                }
            }
        });
        if changed {
            self.mark_dirty();
        }
    }
}
