//! "Sincronizza luci": one effect applied to several devices at once. Each device keeps its
//! own, richer settings on its page; this only maps a common effect onto them.

use super::{theme, App};
use crate::config::Config;
use eframe::egui;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Effect {
    Fixed,
    Breathing,
    Cycle,
    Rainbow,
    Off,
}

pub const EFFECTS: [(Effect, &str); 5] = [
    (Effect::Fixed, "Fisso"),
    (Effect::Breathing, "Respiro"),
    (Effect::Cycle, "Ciclo colore"),
    (Effect::Rainbow, "Arcobaleno"),
    (Effect::Off, "Spento"),
];

#[derive(Clone, Debug)]
pub struct SyncState {
    pub hub: bool,
    pub board: bool,
    pub ram: bool,
    pub effect: Effect,
    pub color: [u8; 3],
    pub brightness: f32,
    /// 0 (slow) ..= 1 (fast)
    pub speed: f32,
    pub done: Option<String>,
}

impl Default for SyncState {
    fn default() -> Self {
        SyncState { hub: true, board: true, ram: true, effect: Effect::Fixed, color: [255, 80, 0], brightness: 1.0, speed: 0.5, done: None }
    }
}

fn hex(c: [u8; 3]) -> String {
    format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

/// Map the common effect onto each selected device. Returns how many devices were changed.
pub fn apply(cfg: &mut Config, s: &SyncState) -> usize {
    let mut n = 0;
    if s.hub {
        let speed = ["slowest", "slower", "normal", "faster", "fastest"][((s.speed * 4.0).round() as usize).min(4)];
        let mode = match s.effect {
            Effect::Fixed => "fixed",
            Effect::Breathing => "breathing",
            Effect::Cycle => "spectrum-wave",
            Effect::Rainbow => "rainbow-flow",
            Effect::Off => "off",
        };
        let def = crate::device::nzxt_sdv2::find_mode(mode);
        for l in cfg.lighting.iter_mut() {
            l.mode = mode.into();
            l.speed = speed.into();
            l.brightness = s.brightness;
            l.colors = if def.is_some_and(|d| d.max_colors >= 1) { vec![hex(s.color)] } else { vec![] };
            l.segments.clear();
            l.test_led = None;
            n += 1;
        }
    }
    if s.board {
        let b = &mut cfg.board_led;
        b.enabled = true;
        b.off = s.effect == Effect::Off;
        b.mode = match s.effect {
            Effect::Breathing => "breathing",
            Effect::Cycle => "cycle",
            Effect::Rainbow => "rainbow",
            _ => "static",
        }
        .into();
        b.rgb_color = hex(s.color);
        b.argb_color = hex(s.color);
        b.brightness = s.brightness;
        b.speed = 0.3 + s.speed * 3.7;
        n += 1;
    }
    if s.ram {
        let r = &mut cfg.ram_led;
        r.enabled = true;
        r.off = s.effect == Effect::Off;
        r.mode = match s.effect {
            Effect::Breathing => "breathing",
            Effect::Cycle => "spectrum",
            Effect::Rainbow => "rainbow",
            _ => "static",
        }
        .into();
        r.color = hex(s.color);
        r.module_colors.clear();
        r.module_leds.clear();
        r.brightness = s.brightness;
        r.speed = (s.speed * 4.0).round() as u8;
        n += 1;
    }
    n
}

impl App {
    pub(super) fn sync_page(&mut self, ui: &mut egui::Ui) {
        ui.weak("Scegli i dispositivi e un effetto: viene applicato a tutti insieme. Ogni dispositivo si rifinisce poi nella sua pagina.");
        let s = &mut self.sync;
        theme::card(ui, Some("Dispositivi"), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut s.hub, "Hub NZXT (ventole e striscia)");
                ui.checkbox(&mut s.board, "Scheda madre (LED e striscia ARGB)");
                ui.checkbox(&mut s.ram, "Memoria RAM");
            });
        });
        theme::card(ui, Some("Effetto"), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                let glyphs = [theme::Glyph::Dot, theme::Glyph::Pulse, theme::Glyph::Cycle, theme::Glyph::Rainbow, theme::Glyph::Off];
                for ((e, label), g) in EFFECTS.into_iter().zip(glyphs) {
                    if theme::effect_tile(ui, s.effect == e, label, g).clicked() {
                        s.effect = e;
                        s.done = None;
                    }
                }
            });
            if s.effect != Effect::Off {
                if matches!(s.effect, Effect::Fixed | Effect::Breathing) {
                    ui.horizontal(|ui| {
                        ui.label("Colore:");
                        ui.color_edit_button_srgb(&mut s.color);
                    });
                }
                ui.add(egui::Slider::new(&mut s.brightness, 0.0..=1.0).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)).custom_parser(|t| t.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0)).trailing_fill(true).text("Luminosità"));
                if s.effect != Effect::Fixed {
                    ui.add(egui::Slider::new(&mut s.speed, 0.0..=1.0).text("Velocità"));
                }
            }
        });
        let any = s.hub || s.board || s.ram;
        let mut go = false;
        ui.horizontal(|ui| {
            go = ui.add_enabled(any, egui::Button::new("Applica ai dispositivi selezionati")).clicked();
            if ui.button("Risincronizza luci").on_hover_text("Rimanda i colori a tutti i dispositivi: utile se dopo lo standby qualche LED non è tornato a posto").clicked() {
                crate::status::request_resync();
                s.done = Some("Luci rimandate ai dispositivi".into());
            }
            if let Some(m) = &s.done {
                ui.colored_label(theme::OK, m);
            }
        });
        self.follow_card(ui);
        if go {
            let st = self.sync.clone();
            let n = apply(&mut self.cfg, &st);
            self.sync.done = Some(format!("Applicato a {n} dispositivi"));
            self.mark_dirty();
        }
    }
}

impl App {
    /// "Segui il colore di Windows": the lights take the accent colour (and so follow the wallpaper).
    fn follow_card(&mut self, ui: &mut egui::Ui) {
        if self.accent_seen.is_none_or(|(t, _)| t.elapsed() > std::time::Duration::from_secs(3)) {
            self.accent_seen = Some((std::time::Instant::now(), crate::accent::windows_accent()));
        }
        let now = self.accent_seen.and_then(|(_, c)| c);
        let mut changed = false;
        theme::card(ui, Some("Segui il colore di Windows"), |ui| {
            let f = &mut self.cfg.follow_windows;
            changed |= ui.checkbox(&mut f.enabled, "Le luci prendono il colore in risalto di Windows").changed();
            ui.weak("Con «Colore in risalto: Automatico» in Impostazioni di Windows › Personalizzazione › Colori, cambiando lo sfondo cambiano anche le luci. Modalità ed effetti restano quelli scelti; cambia solo il colore.");
            if f.enabled {
                ui.horizontal_wrapped(|ui| {
                    changed |= ui.checkbox(&mut f.hub, "Hub NZXT").changed();
                    changed |= ui.checkbox(&mut f.board, "Scheda madre").changed();
                    changed |= ui.checkbox(&mut f.ram, "Memoria RAM").changed();
                });
                let mut on = f.vivid > 0;
                if ui.checkbox(&mut on, "Colore più netto (meno pastello)").on_hover_text("Mantiene la tinta scelta da Windows ma la rende più pura e luminosa, così sui LED non appare slavata").changed() {
                    f.vivid = if on { 100 } else { 0 };
                    changed = true;
                }
                if on {
                    ui.horizontal(|ui| {
                        ui.label("Intensità");
                        let mut v = f.vivid;
                        if ui.add(egui::Slider::new(&mut v, 10..=100).suffix(" %").trailing_fill(true)).changed() {
                            f.vivid = v;
                            changed = true;
                        }
                    });
                }
                ui.horizontal(|ui| {
                    ui.label("Tono");
                    ui.label(egui::RichText::new("più freddo").size(12.0).color(theme::MUTED));
                    changed |= ui.add(egui::Slider::new(&mut f.tone, -100..=100).show_value(false).trailing_fill(false)).on_hover_text("Se il colore di Windows è una via di mezzo (per esempio tra verde e giallo) scegli verso quale tono spingerlo").changed();
                    ui.label(egui::RichText::new("più caldo").size(12.0).color(theme::MUTED));
                    if f.tone != 0 && ui.small_button("0").on_hover_text("Nessuna preferenza").clicked() {
                        f.tone = 0;
                        changed = true;
                    }
                });
                changed |= ui.checkbox(&mut f.smooth, "Passaggio graduale tra i colori").on_hover_text("Quando l'accent cambia, le luci sfumano dal vecchio colore al nuovo invece di scattare").changed();
                if f.smooth {
                    ui.horizontal(|ui| {
                        ui.label("Durata");
                        changed |= ui.add(egui::Slider::new(&mut f.fade_s, 0.5..=6.0).suffix(" s").trailing_fill(true)).changed();
                        changed |= ui.checkbox(&mut f.fade_hue, "Passa per le tinte intermedie").on_hover_text("Invece di dissolvere un colore nell'altro, percorre la ruota dei colori (rosso, giallo, verde...)").changed();
                    });
                }
                match now {
                    Some((r, g, b)) => {
                        let (lr, lg, lb) = f.adjust((r, g, b));
                        ui.horizontal(|ui| {
                            ui.label("Colore di Windows:");
                            ui.add_enabled(false, egui::Button::new("      ").fill(egui::Color32::from_rgb(r, g, b)));
                            ui.label(format!("#{r:02X}{g:02X}{b:02X}"));
                            if (lr, lg, lb) != (r, g, b) {
                                ui.label("→ sui LED:");
                                ui.add_enabled(false, egui::Button::new("      ").fill(egui::Color32::from_rgb(lr, lg, lb)));
                                ui.label(format!("#{lr:02X}{lg:02X}{lb:02X}"));
                            }
                        });
                    }
                    None => {
                        ui.colored_label(theme::WARN, "Non riesco a leggere il colore di Windows.");
                    }
                }
            }
        });
        if changed {
            self.mark_dirty();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_effect_to_every_device() {
        let mut cfg = Config::default();
        let s = SyncState { effect: Effect::Rainbow, ..Default::default() };
        let n = apply(&mut cfg, &s);
        assert!(n >= 3);
        assert!(cfg.lighting.iter().all(|l| l.mode == "rainbow-flow" && l.colors.is_empty()));
        assert_eq!(cfg.board_led.mode, "rainbow");
        assert_eq!(cfg.ram_led.mode, "rainbow");
        assert!(cfg.board_led.enabled && cfg.ram_led.enabled);
        cfg.validate().unwrap();
    }

    #[test]
    fn fixed_sets_colour_and_off_turns_off() {
        let mut cfg = Config::default();
        let s = SyncState { effect: Effect::Fixed, color: [0, 128, 255], hub: true, board: true, ram: false, ..Default::default() };
        apply(&mut cfg, &s);
        assert_eq!(cfg.lighting[0].colors, vec!["0080FF".to_string()]);
        assert_eq!(cfg.board_led.argb_color, "0080FF");
        assert!(!cfg.ram_led.enabled);
        apply(&mut cfg, &SyncState { effect: Effect::Off, ..s });
        assert!(cfg.board_led.off);
        assert_eq!(cfg.lighting[0].mode, "off");
        cfg.validate().unwrap();
    }
}
