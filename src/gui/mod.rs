//! The settings window (`camlite gui`). It only edits `settings.json`; the background
//! process notices the change and applies it live. Live temperatures/duties come from the
//! status file the background process publishes while this window is open.

mod curve_editor;
mod source_ui;

use crate::autostart;
use crate::config::{parse_hex_color, Config, FanCfg, LedCfg};
use crate::device::nzxt_sdv2::MODES;
use crate::status::{self, StatusFile};
use anyhow::{anyhow, Result};
use eframe::egui;
use source_ui::{sensor_label, Combine, SrcUi};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const SAVE_DELAY: Duration = Duration::from_millis(350);
const SPEEDS: [(&str, &str); 5] =
    [("slowest", "Molto lenta"), ("slower", "Lenta"), ("normal", "Normale"), ("faster", "Veloce"), ("fastest", "Molto veloce")];

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Fans,
    Lighting,
    General,
}

pub fn run(path: PathBuf) -> Result<()> {
    let (cfg, _) = Config::load_or_create(&path)?;
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([820.0, 640.0]).with_min_inner_size([560.0, 420.0]).with_title("CamLite"),
        ..Default::default()
    };
    eframe::run_native("CamLite", opts, Box::new(move |_cc| Ok(Box::new(App::new(path, cfg)))))
        .map_err(|e| anyhow!("cannot open the window: {e}"))
}

struct App {
    path: PathBuf,
    cfg: Config,
    srcs: Vec<Option<SrcUi>>,
    tab: Tab,
    selected_fan: usize,
    dirty_since: Option<Instant>,
    save_msg: Result<String, String>,
    live: Option<StatusFile>,
    last_flag: Instant,
    autostart_on: bool,
    autostart_err: Option<String>,
}

impl App {
    fn new(path: PathBuf, cfg: Config) -> Self {
        let srcs = cfg.fans.iter().map(|f| SrcUi::from_source(&f.source)).collect();
        status::touch_gui_flag();
        App {
            path,
            cfg,
            srcs,
            tab: Tab::Fans,
            selected_fan: 0,
            dirty_since: None,
            save_msg: Ok("Impostazioni caricate".into()),
            live: None,
            last_flag: Instant::now(),
            autostart_on: autostart::is_enabled(),
            autostart_err: None,
        }
    }

    fn mark_dirty(&mut self) {
        self.dirty_since = Some(Instant::now());
    }

    fn maybe_save(&mut self) {
        let Some(t) = self.dirty_since else { return };
        if t.elapsed() < SAVE_DELAY {
            return;
        }
        self.dirty_since = None;
        self.save_msg = match self.cfg.validate().and_then(|_| self.cfg.save(&self.path)) {
            Ok(()) => Ok("Salvato e applicato".into()),
            Err(e) => Err(format!("Non salvato: {e:#}")),
        };
    }

    /// Sensors offered in the selectors: everything the background process sees, plus what
    /// the config already uses, plus the usual ones when the background process is not running.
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

    fn live_for(&self, channel: u8) -> Option<(f32, f32)> {
        let f = self.live.as_ref()?.fans.iter().find(|f| f.channel == channel)?;
        Some((f.temp?, f.duty as f32))
    }

    fn fans_tab(&mut self, ui: &mut egui::Ui) {
        if self.cfg.fans.is_empty() {
            ui.label("Nessuna ventola configurata in settings.json.");
            return;
        }
        ui.horizontal(|ui| {
            for (i, f) in self.cfg.fans.iter().enumerate() {
                ui.selectable_value(&mut self.selected_fan, i, format!("{} (canale {})", f.name, f.channel));
            }
        });
        ui.separator();
        let i = self.selected_fan.min(self.cfg.fans.len() - 1);
        let sensors = self.known_sensors();
        let live = self.live_for(self.cfg.fans[i].channel);
        let live_fan = self.live.as_ref().and_then(|s| s.fans.iter().find(|f| f.channel == self.cfg.fans[i].channel)).cloned();
        let mut changed = false;

        egui::ScrollArea::vertical().show(ui, |ui| {
            if let Some(f) = &live_fan {
                ui.horizontal(|ui| {
                    match f.temp {
                        Some(t) => ui.label(format!("Ora: {t:.1} °C → {}% (obiettivo {:.0}%)", f.duty, f.target)),
                        None => ui.colored_label(egui::Color32::YELLOW, format!("Nessun sensore valido: modalità sicura {}%", f.duty)),
                    };
                });
            } else {
                ui.weak("Valori live non disponibili (il programma in background non è in esecuzione?)");
            }
            ui.add_space(4.0);

            let fan: &mut FanCfg = &mut self.cfg.fans[i];
            ui.horizontal(|ui| {
                ui.label("Nome:");
                changed |= ui.text_edit_singleline(&mut fan.name).changed();
            });

            ui.add_space(6.0);
            ui.strong("Curva di velocità");
            ui.weak("Trascina i punti · doppio clic per aggiungerne · clic destro su un punto per toglierlo");
            changed |= curve_editor::curve_editor(ui, egui::Id::unique(("curve", i)), &mut fan.curve, live);

            ui.add_space(8.0);
            ui.strong("Sensore di temperatura");
            match &mut self.srcs[i] {
                None => {
                    ui.label("Sorgente avanzata (definita a mano in settings.json): non modificabile da qui.");
                    if ui.button("Sostituisci con la CPU (Tctl)").clicked() {
                        fan.source = crate::config::Source::Sensor("cpu.tctl".into());
                        self.srcs[i] = SrcUi::from_source(&fan.source);
                        changed = true;
                    }
                }
                Some(src) => {
                    ui.horizontal(|ui| {
                        ui.label("Come combinare:");
                        egui::ComboBox::from_id_salt(("combine", i)).selected_text(src.combine.label()).show_ui(ui, |ui| {
                            for c in Combine::ALL {
                                if ui.selectable_label(src.combine == c, c.label()).clicked() {
                                    src.set_combine(c);
                                    changed = true;
                                }
                            }
                        });
                    });
                    for id in &sensors {
                        ui.horizontal(|ui| {
                            let picked = src.is_picked(id);
                            let label = sensor_label(id);
                            let clicked = if src.combine == Combine::Single {
                                ui.radio(picked, label).clicked()
                            } else {
                                let mut p = picked;
                                ui.checkbox(&mut p, label).clicked()
                            };
                            if clicked {
                                src.toggle(id);
                                changed = true;
                            }
                            if let Some((_, w)) = src.picks.iter_mut().find(|p| &p.0 == id) {
                                if src.combine == Combine::Weighted {
                                    changed |= ui.add(egui::DragValue::new(w).range(0.05..=10.0).speed(0.05).prefix("peso ")).changed();
                                }
                            }
                            if let Some(v) = self.live.as_ref().and_then(|s| s.sensors.get(id)) {
                                ui.weak(format!("{v:.1} °C"));
                            }
                        });
                    }
                    if changed {
                        if let Some(s) = src.to_source() {
                            fan.source = s;
                        }
                    }
                    if src.picks.is_empty() {
                        ui.colored_label(egui::Color32::YELLOW, "Seleziona almeno un sensore (finché non lo fai resta quello precedente).");
                    }
                }
            }

            ui.add_space(8.0);
            egui::CollapsingHeader::new("Avanzate (limiti e filtri)").id_salt(("adv", i)).show(ui, |ui| {
                changed |= ui.add(egui::Slider::new(&mut fan.min_duty, 0.0..=100.0).text("velocità minima %")).changed();
                changed |= ui.add(egui::Slider::new(&mut fan.max_duty, 0.0..=100.0).text("velocità massima %")).changed();
                changed |= ui
                    .add(egui::Slider::new(&mut fan.filter.smooth_s, 0.0..=60.0).text("media temperatura (s)"))
                    .on_hover_text("Più alto = ignora meglio i picchi di boost della CPU")
                    .changed();
                changed |= ui.add(egui::Slider::new(&mut fan.filter.rise_pct_s, 1.0..=100.0).text("salita max %/s")).changed();
                changed |= ui.add(egui::Slider::new(&mut fan.filter.fall_pct_s, 0.2..=50.0).text("discesa max %/s")).changed();
                changed |= ui.add(egui::Slider::new(&mut fan.filter.min_step, 1.0..=10.0).text("passo minimo %")).changed();
            });
        });
        if changed {
            fan_min_max_fix(&mut self.cfg.fans[i]);
            self.mark_dirty();
        }
    }

    fn lighting_tab(&mut self, ui: &mut egui::Ui) {
        ui.weak("Ogni canale LED colora tutti i dispositivi collegati a quel canale. Il colore singolo per ogni ventola arriverà in seguito.");
        let mut changed = false;
        if self.cfg.lighting.is_empty() {
            self.cfg.lighting.push(LedCfg { channel: 1, mode: "fixed".into(), colors: vec!["FF5000".into()], brightness: 1.0, speed: "normal".into() });
            changed = true;
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for led in self.cfg.lighting.iter_mut() {
                ui.group(|ui| {
                    ui.strong(format!("Canale LED {}", led.channel));
                    let def = MODES.iter().find(|m| m.name == led.mode).unwrap_or(&MODES[1]);
                    ui.horizontal(|ui| {
                        ui.label("Effetto:");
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
                    let def = MODES.iter().find(|m| m.name == led.mode).unwrap_or(def);
                    // keep the number of colours within what the effect accepts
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
                            let mut remove = None;
                            let removable = led.colors.len() > def.min_colors && def.max_colors > def.min_colors;
                            for (ci, c) in led.colors.iter_mut().enumerate() {
                                let (r, g, b) = parse_hex_color(c).unwrap_or((255, 80, 0));
                                let mut rgb = [r, g, b];
                                if ui.color_edit_button_srgb(&mut rgb).changed() {
                                    *c = format!("{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
                                    changed = true;
                                }
                                if removable && ui.small_button("✕").clicked() {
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
                    let mut pct = led.brightness * 100.0;
                    if ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).suffix(" %").text("Luminosità")).changed() {
                        led.brightness = (pct / 100.0).clamp(0.0, 1.0);
                        changed = true;
                    }
                });
                ui.add_space(6.0);
            }
        });
        if changed {
            self.mark_dirty();
        }
    }

    fn general_tab(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        ui.strong("Avvio");
        let mut on = self.autostart_on;
        if ui.checkbox(&mut on, "Avvia CamLite all'accesso a Windows (come amministratore, senza richiesta UAC)").changed() {
            match autostart::set_enabled(on) {
                Ok(_) => {
                    self.autostart_on = on;
                    self.autostart_err = None;
                }
                Err(e) => self.autostart_err = Some(format!("{e:#}")),
            }
        }
        if let Some(e) = &self.autostart_err {
            ui.colored_label(egui::Color32::LIGHT_RED, e);
        }
        ui.add_space(10.0);
        ui.strong("Sicurezza");
        changed |= ui
            .add(egui::Slider::new(&mut self.cfg.failsafe_duty, 20.0..=100.0).suffix(" %").text("Velocità se manca il sensore o all'uscita"))
            .changed();
        ui.add_space(10.0);
        ui.strong("Controllo");
        let mut poll = self.cfg.poll_ms as f32 / 1000.0;
        if ui.add(egui::Slider::new(&mut poll, 0.5..=5.0).suffix(" s").text("Intervallo di lettura")).changed() {
            self.cfg.poll_ms = (poll * 1000.0) as u64;
            changed = true;
        }
        ui.add_space(10.0);
        ui.weak(format!("File impostazioni: {}", self.path.display()));
        if changed {
            self.mark_dirty();
        }
    }
}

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

/// min must not exceed max.
fn fan_min_max_fix(f: &mut FanCfg) -> bool {
    if f.min_duty > f.max_duty {
        f.min_duty = f.max_duty;
        return true;
    }
    false
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.last_flag.elapsed() > Duration::from_secs(2) {
            status::touch_gui_flag();
            self.last_flag = Instant::now();
        }
        self.live = status::read_status();

        egui::Panel::top("tabs").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Fans, "Ventole");
                ui.selectable_value(&mut self.tab, Tab::Lighting, "Illuminazione");
                ui.selectable_value(&mut self.tab, Tab::General, "Generale");
            });
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                match &self.save_msg {
                    Ok(m) => ui.label(if self.dirty_since.is_some() { "Modifiche in corso…" } else { m.as_str() }),
                    Err(m) => ui.colored_label(egui::Color32::LIGHT_RED, m),
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match &self.live {
                    Some(s) if s.connected => ui.colored_label(egui::Color32::from_rgb(80, 200, 120), "● Controller connesso"),
                    Some(_) => ui.colored_label(egui::Color32::YELLOW, "● Controller non trovato (NZXT CAM è chiuso?)"),
                    None => ui.weak("● Programma in background non attivo"),
                });
            });
        });
        egui::CentralPanel::default().show(ui, |ui| match self.tab {
            Tab::Fans => self.fans_tab(ui),
            Tab::Lighting => self.lighting_tab(ui),
            Tab::General => self.general_tab(ui),
        });

        self.maybe_save();
        ctx.request_repaint_after(Duration::from_millis(if self.dirty_since.is_some() { 100 } else { 500 }));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // flush a pending edit, then tell the background process the window is gone
        if self.dirty_since.is_some() {
            self.dirty_since = Some(Instant::now() - SAVE_DELAY);
            self.maybe_save();
        }
        status::clear_gui_flag();
    }
}
