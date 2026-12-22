//! "Ventole" tab: profiles, curve, sensors, limits.

use super::source_ui::{sensor_label, Combine, SrcUi};
use super::{curve_editor, theme, App};
use crate::config::Source;
use crate::profiles;
use eframe::egui;

impl App {
    fn known_sensors(&self) -> Vec<String> {
        let mut v: Vec<String> = self.live.as_ref().map(|s| s.sensors.keys().cloned().collect()).unwrap_or_default();
        for f in &self.cfg.fans {
            f.source.sensor_ids(&mut v);
        }
        if self.live.is_none() {
            v.extend(["cpu.tctl".to_string(), "gpu.0.temp".to_string()]);
        }
        v.sort();
        v.dedup();
        v
    }

    fn profile_bar(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, Some("Profilo ventole"), |ui| {
            let active = self.cfg.active_profile.clone();
            let modified = self.cfg.preset_modified();
            let mut pick: Option<String> = None;
            ui.horizontal_wrapped(|ui| {
                for name in self.cfg.profile_names() {
                    let label = if name == active && modified { format!("{name} (modificato)") } else { name.clone() };
                    if theme::chip(ui, name == active, label).clicked() && name != active {
                        pick = Some(name);
                    }
                }
            });
            if let Some(name) = pick {
                self.cfg.select_profile(&name);
                self.rebuild_sources();
                self.profile_err = None;
                self.mark_dirty();
            }
            ui.weak(match active.as_str() {
                profiles::QUIET => "Ventole ferme finché la CPU è fresca, salita dolce: priorità al silenzio.",
                profiles::BALANCED => "Compromesso: velocità minima bassa, sale in modo progressivo.",
                profiles::PERFORMANCE => "Raffreddamento deciso e rapido: priorità alle temperature.",
                _ => "Profilo personale: le modifiche vengono salvate qui.",
            });
            ui.horizontal_wrapped(|ui| {
                match &mut self.new_profile {
                    None => {
                        let label = if modified { "Salva le modifiche come profilo…" } else { "+ Nuovo profilo dalle impostazioni attuali" };
                        if ui.button(label).clicked() {
                            self.new_profile = Some(String::new());
                        }
                    }
                    Some(name) => {
                        ui.add(egui::TextEdit::singleline(name).hint_text("Nome del profilo").desired_width(200.0));
                        let (ok, cancel) = (ui.button("Salva").clicked(), ui.button("Annulla").clicked());
                        if ok {
                            let n = name.clone();
                            match self.cfg.save_profile_as(&n) {
                                Ok(()) => {
                                    self.new_profile = None;
                                    self.profile_err = None;
                                    self.mark_dirty();
                                }
                                Err(e) => self.profile_err = Some(e),
                            }
                        } else if cancel {
                            self.new_profile = None;
                            self.profile_err = None;
                        }
                    }
                }
                if !profiles::is_builtin(&active) && ui.button("Elimina questo profilo").clicked() {
                    self.cfg.delete_profile(&active);
                    self.rebuild_sources();
                    self.mark_dirty();
                }
            });
            if let Some(e) = &self.profile_err {
                ui.colored_label(theme::BAD, e);
            }
        });
    }

    /// Fan editor for one kind of fan (the hub's, or the motherboard's).
    pub(super) fn fans_tab(&mut self, ui: &mut egui::Ui, kind: crate::config::FanKind) {
        self.profile_bar(ui);
        let visible: Vec<usize> = self.cfg.fans.iter().enumerate().filter(|(_, f)| f.kind == kind && f.enabled).map(|(i, _)| i).collect();
        if visible.is_empty() {
            ui.label(if kind == crate::config::FanKind::Mobo {
                "Nessuna intestazione attiva: accendi l'interruttore di quelle con una ventola collegata (sopra)."
            } else {
                "Nessuna ventola configurata in settings.json."
            });
            return;
        }
        if !visible.contains(&self.selected_fan) {
            self.selected_fan = visible[0];
        }
        ui.horizontal_wrapped(|ui| {
            for &i in &visible {
                let f = &self.cfg.fans[i];
                let label = if kind == crate::config::FanKind::Mobo { f.name.clone() } else { format!("{} · canale {}", f.name, f.channel) };
                if theme::chip(ui, self.selected_fan == i, label).clicked() {
                    self.selected_fan = i;
                }
            }
        });
        let i = self.selected_fan;
        ui.horizontal_wrapped(|ui| {
            ui.label("Profilo di questa ventola:");
            let current = self.cfg.fans[i].clone();
            let matching = [profiles::QUIET, profiles::BALANCED, profiles::PERFORMANCE]
                .into_iter()
                .find(|n| profiles::preset_fans(n, std::slice::from_ref(&current)).is_some_and(|p| p[0] == current));
            for name in [profiles::QUIET, profiles::BALANCED, profiles::PERFORMANCE] {
                if theme::chip(ui, matching == Some(name), name).clicked() {
                    if let Some(p) = profiles::preset_fans(name, std::slice::from_ref(&self.cfg.fans[i])) {
                        self.cfg.fans[i] = p[0].clone();
                        self.rebuild_sources();
                        self.mark_dirty();
                    }
                }
            }
            theme::chip(ui, matching.is_none(), "Personalizzato").on_hover_text("Si attiva da solo quando modifichi curva, limiti o filtro");
        });
        let sensors: Vec<String> = self.known_sensors().into_iter().filter(|s| !s.starts_with("fan.")).collect();
        let (channel, kind) = (self.cfg.fans[i].channel, self.cfg.fans[i].kind);
        let live_fan = self.live.as_ref().and_then(|s| s.fans.iter().find(|f| f.channel == channel && f.kind == kind)).cloned();
        let live = live_fan.as_ref().and_then(|f| Some((f.temp?, f.duty as f32)));
        let curve_h = (ui.available_height() * 0.42).clamp(220.0, 420.0);
        let mut changed = false;

        theme::card(ui, Some("Curva di velocità"), |ui| {
            match &live_fan {
                Some(f) => match f.temp {
                    Some(t) => ui.colored_label(theme::OK, format!("Ora: {t:.1} °C, ventola al {}% (obiettivo {:.0}%)", f.duty, f.target)),
                    None => ui.colored_label(theme::WARN, format!("Nessun sensore valido: modalità sicura {}%", f.duty)),
                },
                None => ui.weak("Valori live non disponibili (programma in background non attivo)"),
            };
            ui.weak("Trascina i punti · doppio clic per aggiungerne · clic destro su un punto per toglierlo");
            let fan = &mut self.cfg.fans[i];
            changed |= curve_editor::curve_editor(ui, egui::Id::unique(("curve", i)), &mut fan.curve, live, curve_h);
        });

        theme::card(ui, Some("Sensore di temperatura"), |ui| {
            let fan = &mut self.cfg.fans[i];
            match &mut self.srcs[i] {
                None => {
                    ui.label("Sorgente avanzata (definita a mano in settings.json): non modificabile da qui.");
                    if ui.button("Sostituisci con la CPU (Tctl)").clicked() {
                        fan.source = Source::Sensor("cpu.tctl".into());
                        self.srcs[i] = SrcUi::from_source(&fan.source);
                        changed = true;
                    }
                }
                Some(src) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Come combinare:");
                        for c in Combine::ALL {
                            if theme::chip(ui, src.combine == c, c.label()).clicked() {
                                src.set_combine(c);
                                changed = true;
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        for id in &sensors {
                            let picked = src.is_picked(id);
                            let mut text = sensor_label(id);
                            if let Some(v) = self.live.as_ref().and_then(|s| s.sensors.get(id)) {
                                text = format!("{text}  {v:.0}°");
                            }
                            if theme::chip(ui, picked, text).clicked() {
                                src.toggle(id);
                                changed = true;
                            }
                        }
                    });
                    if src.combine == Combine::Weighted {
                        for p in src.picks.iter_mut() {
                            ui.horizontal(|ui| {
                                ui.label(sensor_label(&p.0));
                                changed |= ui.add(egui::DragValue::new(&mut p.1).range(0.05..=10.0).speed(0.05).prefix("peso ")).changed();
                            });
                        }
                    }
                    if changed {
                        if let Some(s) = src.to_source() {
                            fan.source = s;
                        }
                    }
                    if src.picks.is_empty() {
                        ui.colored_label(theme::WARN, "Seleziona almeno un sensore (finché non lo fai resta quello precedente).");
                    }
                }
            }
        });

        theme::card(ui, None, |ui| {
            egui::CollapsingHeader::new("Avanzate: limiti e filtri").id_salt(("adv", i)).show(ui, |ui| {
                let fan = &mut self.cfg.fans[i];
                changed |= ui.add(egui::Slider::new(&mut fan.min_duty, 0.0..=100.0).text("velocità minima %")).changed();
                changed |= ui.add(egui::Slider::new(&mut fan.max_duty, 0.0..=100.0).text("velocità massima %")).changed();
                changed |= ui
                    .add(egui::Slider::new(&mut fan.filter.smooth_s, 0.0..=60.0).text("media temperatura (s)"))
                    .on_hover_text("Più alto = ignora meglio i picchi di boost della CPU")
                    .changed();
                changed |= ui.add(egui::Slider::new(&mut fan.filter.rise_pct_s, 1.0..=100.0).text("salita max %/s")).changed();
                changed |= ui.add(egui::Slider::new(&mut fan.filter.fall_pct_s, 0.2..=50.0).text("discesa max %/s")).changed();
                changed |= ui.add(egui::Slider::new(&mut fan.filter.min_step, 1.0..=10.0).text("passo minimo %")).changed();
                if fan.min_duty > fan.max_duty {
                    fan.min_duty = fan.max_duty;
                }
            });
            let fan = &mut self.cfg.fans[i];
            ui.horizontal(|ui| {
                ui.label("Nome:");
                changed |= ui.text_edit_singleline(&mut fan.name).changed();
            });
        });

        if changed {
            self.cfg.sync_active_profile();
            self.mark_dirty();
        }
    }
}
