//! The settings window (`tabula gui`). It only edits `settings.json`; the background
//! process notices the change and applies it live. Live temperatures/duties come from the
//! status file the background process publishes while this window is open.

mod curve_editor;
mod board;
mod calibra;
mod overview;
mod sync;
mod fans;
mod leds;
mod lighting;
mod source_ui;
mod theme;

use crate::autostart;
use crate::config::Config;
use crate::status::{self, StatusFile};
use anyhow::{anyhow, Result};
use eframe::egui;
use source_ui::SrcUi;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone)]
enum UpdState {
    Idle,
    Busy(&'static str),
    Available(crate::update::Release),
    Done(String),
    Failed(String),
}

static UPDATE: std::sync::Mutex<UpdState> = std::sync::Mutex::new(UpdState::Idle);

fn upd_set(s: UpdState) {
    *UPDATE.lock().unwrap() = s;
}

const SAVE_DELAY: Duration = Duration::from_millis(350);

/// Left-hand navigation: one page per device, plus overview and settings.
#[derive(PartialEq, Clone, Copy)]
enum Page {
    Overview,
    Hub,
    Board,
    Ram,
    Sync,
    Calibra,
    Settings,
}

/// Tabs inside a device page.
#[derive(PartialEq, Clone, Copy)]
enum Sub {
    Fans,
    Lights,
}

pub fn run(path: PathBuf) -> Result<()> {
    let (cfg, _) = Config::load_or_create(&path)?;
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1040.0, 720.0])
            .with_min_inner_size([600.0, 460.0])
            .with_title("Tabula"),
        ..Default::default()
    };
    eframe::run_native(
        "Tabula",
        opts,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(App::new(path, cfg)))
        }),
    )
    .map_err(|e| anyhow!("cannot open the window: {e}"))
}

type Rgb = (u8, u8, u8);

struct App {
    path: PathBuf,
    cfg: Config,
    srcs: Vec<Option<SrcUi>>,
    page: Page,
    sub: Sub,
    sync: sync::SyncState,
    accent_seen: Option<(Instant, Option<Rgb>)>,
    selected_fan: usize,
    dirty_since: Option<Instant>,
    save_msg: Result<String, String>,
    live: Option<StatusFile>,
    last_flag: Instant,
    autostart_on: bool,
    autostart_err: Option<String>,
    /// Text box content while naming a new profile.
    new_profile: Option<String>,
    profile_err: Option<String>,
    /// Colour used to paint LEDs.
    brush: [u8; 3],
    grad: ([u8; 3], [u8; 3]),
    /// LED channel being calibrated.
    calibrating: Option<u8>,
}

impl App {
    fn new(path: PathBuf, cfg: Config) -> Self {
        status::touch_gui_flag();
        let mut app = App {
            path,
            srcs: Vec::new(),
            cfg,
            page: Page::Overview,
            sub: Sub::Fans,
            sync: sync::SyncState::default(),
            accent_seen: None,
            selected_fan: 0,
            dirty_since: None,
            save_msg: Ok("Impostazioni caricate".into()),
            live: None,
            last_flag: Instant::now(),
            autostart_on: autostart::is_enabled(),
            autostart_err: None,
            new_profile: None,
            profile_err: None,
            brush: [255, 80, 0],
            grad: ([255, 80, 0], [80, 0, 255]),
            calibrating: None,
        };
        // a leftover calibration LED from a crashed session must not stay lit
        for l in app.cfg.lighting.iter_mut() {
            l.test_led = None;
        }
        app.rebuild_sources();
        // handy for screenshots / tests: CAMLITE_GUI_TAB=hub|board|ram|settings
        match std::env::var("CAMLITE_GUI_TAB").as_deref() {
            Ok("hub") => app.page = Page::Hub,
            Ok("board") => app.page = Page::Board,
            Ok("ram") => {
                app.page = Page::Ram;
                app.sub = Sub::Lights;
            }
            Ok("settings") => app.page = Page::Settings,
            Ok("sync") => app.page = Page::Sync,
            Ok("calibra") => app.page = Page::Calibra,
            _ => {}
        }
        if std::env::var("CAMLITE_GUI_SUB").as_deref() == Ok("lights") {
            app.sub = Sub::Lights;
        }
        app
    }

    fn rebuild_sources(&mut self) {
        self.srcs = self.cfg.fans.iter().map(|f| SrcUi::from_source(&f.source)).collect();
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

    fn general_tab(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        theme::card(ui, Some("Aggiornamenti"), |ui| {
            let st = UPDATE.lock().unwrap().clone();
            ui.label(format!("Versione installata: {}", crate::update::CURRENT));
            match st {
                UpdState::Idle => {
                    if ui.button("Controlla aggiornamenti").clicked() {
                        upd_set(UpdState::Busy("Controllo in corso…"));
                        std::thread::spawn(|| match crate::update::latest() {
                            Ok(r) if crate::update::is_newer(r.version, crate::update::CURRENT) => upd_set(UpdState::Available(r)),
                            Ok(_) => upd_set(UpdState::Done("Sei già all'ultima versione.".into())),
                            Err(e) => upd_set(UpdState::Failed(format!("{e:#}"))),
                        });
                    }
                }
                UpdState::Busy(m) => {
                    ui.label(m);
                }
                UpdState::Available(r) => {
                    ui.label(egui::RichText::new(format!("Disponibile: {}", r.tag)).strong());
                    if !r.notes.is_empty() {
                        ui.weak(&r.notes);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Scarica e installa").clicked() {
                            upd_set(UpdState::Busy("Download e installazione in corso, poi Tabula si riavvia da solo…"));
                            std::thread::spawn(move || {
                                let res = crate::update::install(&r).and_then(|exe| crate::update::restart(&exe));
                                match res {
                                    // the new version is starting: this window and the old process go away
                                    Ok(()) => std::process::exit(0),
                                    Err(e) => upd_set(UpdState::Failed(format!("{e:#}"))),
                                }
                            });
                        }
                        if ui.button("Annulla").clicked() {
                            upd_set(UpdState::Idle);
                        }
                    });
                }
                UpdState::Done(m) => {
                    ui.label(m);
                    if ui.button("OK").clicked() {
                        upd_set(UpdState::Idle);
                    }
                }
                UpdState::Failed(m) => {
                    ui.colored_label(theme::BAD, m);
                    if ui.button("Riprova").clicked() {
                        upd_set(UpdState::Idle);
                    }
                }
            }
        });
        theme::card(ui, Some("Avvio"), |ui| {
            let mut on = self.autostart_on;
            if ui.checkbox(&mut on, "Avvia Tabula all'accesso a Windows (come amministratore, senza richiesta UAC)").changed() {
                match autostart::set_enabled(on) {
                    Ok(_) => {
                        self.autostart_on = on;
                        self.autostart_err = None;
                    }
                    Err(e) => self.autostart_err = Some(format!("{e:#}")),
                }
            }
            if let Some(e) = &self.autostart_err {
                ui.colored_label(theme::BAD, e);
            }
        });
        theme::card(ui, Some("Sicurezza"), |ui| {
            changed |= ui
                .add(egui::Slider::new(&mut self.cfg.failsafe_duty, 20.0..=100.0).suffix(" %").text("Velocità se manca il sensore o all'uscita"))
                .changed();
        });
        theme::card(ui, Some("Controllo"), |ui| {
            let mut poll = self.cfg.poll_ms as f32 / 1000.0;
            if ui.add(egui::Slider::new(&mut poll, 0.5..=5.0).suffix(" s").text("Intervallo di lettura")).changed() {
                self.cfg.poll_ms = (poll * 1000.0) as u64;
                changed = true;
            }
            ui.weak(format!("File impostazioni: {}", self.path.display()));
        });
        if changed {
            self.mark_dirty();
        }
    }

    /// Tab strip of a device page (the title is in the top bar).
    fn device_header(&mut self, ui: &mut egui::Ui, _title: &str, _subtitle: &str, tabs: &[(Sub, &str)]) {
        if !tabs.iter().any(|(s, _)| *s == self.sub) {
            self.sub = tabs[0].0;
        }
        let mut sub = self.sub;
        theme::tabs(ui, &mut sub, tabs);
        self.sub = sub;
    }

    fn page_title(&self) -> &'static str {
        match self.page {
            Page::Overview => "Panoramica",
            Page::Hub => "Hub NZXT Smart Device V2",
            Page::Board => "ASUS TUF GAMING B650-PLUS WIFI",
            Page::Ram => "Memoria RAM",
            Page::Sync => "Sincronizza luci",
            Page::Calibra => "Calibra colori",
            Page::Settings => "Impostazioni",
        }
    }

    fn page_ui(&mut self, ui: &mut egui::Ui) {
        use crate::config::FanKind;
        match self.page {
            Page::Overview => self.overview_page(ui),
            Page::Hub => {
                self.device_header(ui, "Hub NZXT Smart Device V2", "Ventole e luci collegate all'hub", &[(Sub::Fans, "Ventole"), (Sub::Lights, "Illuminazione")]);
                match self.sub {
                    Sub::Fans => self.fans_tab(ui, FanKind::Nzxt),
                    Sub::Lights => self.lighting_tab(ui),
                }
            }
            Page::Board => {
                self.device_header(ui, "ASUS TUF GAMING B650-PLUS WIFI", "Ventole e LED della scheda madre", &[(Sub::Fans, "Ventole"), (Sub::Lights, "Illuminazione")]);
                match self.sub {
                    Sub::Fans => {
                        self.board_fans(ui);
                        self.fans_tab(ui, FanKind::Mobo);
                    }
                    Sub::Lights => self.board_lights(ui),
                }
            }
            Page::Ram => {
                self.device_header(ui, "Memoria RAM", "Moduli con controller LED ENE", &[(Sub::Lights, "Illuminazione")]);
                self.ram_lights(ui);
            }
            Page::Sync => self.sync_page(ui),
            Page::Calibra => self.calibra_page(ui),
            Page::Settings => self.general_tab(ui),
        }
    }

    fn connection_label(&self, ui: &mut egui::Ui) {
        let (color, text) = match &self.live {
            Some(s) if s.connected => (theme::OK, "Controller connesso"),
            Some(_) => (theme::WARN, "Controller non trovato (NZXT CAM è chiuso?)"),
            None => (egui::Color32::from_gray(120), "Programma in background non attivo"),
        };
        // right-to-left layout: text first, then the dot to its left
        ui.label(egui::RichText::new(text).color(color));
        let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 5.0, color);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.last_flag.elapsed() > Duration::from_secs(2) {
            status::touch_gui_flag();
            self.last_flag = Instant::now();
        }
        self.live = status::read_status();
        let narrow = ui.available_width() < 760.0;

        let dots = [
            self.live.as_ref().is_some_and(|l| l.connected),
            self.cfg.mobo_fans || self.cfg.board_led.enabled,
            self.cfg.ram_led.enabled,
        ];
        let version = crate::update::CURRENT;
        let nav = |ui: &mut egui::Ui, page: &mut Page| {
            let mut entry = |ui: &mut egui::Ui, p: Page, label: &str, dot: Option<bool>| {
                if theme::nav_item(ui, *page == p, label, dot).clicked() {
                    *page = p;
                }
            };
            ui.spacing_mut().item_spacing.y = 3.0;
            entry(ui, Page::Overview, "Panoramica", None);
            theme::nav_group(ui, "Dispositivi");
            entry(ui, Page::Hub, "Hub NZXT", Some(dots[0]));
            entry(ui, Page::Board, "Scheda madre", Some(dots[1]));
            entry(ui, Page::Ram, "Memoria RAM", Some(dots[2]));
            theme::nav_group(ui, "Strumenti");
            entry(ui, Page::Sync, "Sincronizza luci", None);
            entry(ui, Page::Calibra, "Calibra colori", None);
        };
        let footer = |ui: &mut egui::Ui, page: &mut Page| {
            ui.label(egui::RichText::new(format!("Versione {version}")).size(11.5).color(egui::Color32::from_gray(110)));
            if theme::nav_item(ui, *page == Page::Settings, "Impostazioni", None).clicked() {
                *page = Page::Settings;
            }
        };

        if narrow {
            egui::Panel::top("nav").frame(egui::Frame::new().fill(theme::NAV).inner_margin(egui::Margin::same(8))).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Tabula").strong().color(theme::ACCENT).size(18.0));
                    nav(ui, &mut self.page);
                    footer(ui, &mut self.page);
                });
            });
        } else {
            egui::Panel::left("nav").exact_size(220.0).resizable(false).frame(egui::Frame::new().fill(theme::NAV).inner_margin(egui::Margin::same(12))).show(ui, |ui| {
                ui.add_space(10.0);
                ui.label(egui::RichText::new("Tabula").strong().color(theme::ACCENT).size(28.0));
                ui.label(egui::RichText::new("Ventole e luci del PC").size(12.5).color(egui::Color32::from_gray(120)));
                ui.add_space(8.0);
                ui.vertical(|ui| nav(ui, &mut self.page));
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.add_space(6.0);
                    footer(ui, &mut self.page);
                });
            });
        }
        egui::Panel::top("profilebar").exact_size(46.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(self.page_title()).strong().size(18.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let active = self.cfg.active_profile.clone();
                    let mut pick = None;
                    egui::ComboBox::from_id_salt("global_profile").selected_text(&active).show_ui(ui, |ui| {
                        for n in self.cfg.profile_names() {
                            if ui.selectable_label(n == active, &n).clicked() {
                                pick = Some(n);
                            }
                        }
                    });
                    ui.label("Profilo ventole:");
                    if let Some(n) = pick.filter(|n| *n != active) {
                        self.cfg.select_profile(&n);
                        self.rebuild_sources();
                        self.mark_dirty();
                    }
                });
            });
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                match &self.save_msg {
                    Ok(m) => ui.label(if self.dirty_since.is_some() { "Modifiche in corso…" } else { m.as_str() }),
                    Err(m) => ui.colored_label(theme::BAD, m),
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| self.connection_label(ui));
            });
        });
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(4.0);
                self.page_ui(ui);
                ui.add_space(8.0);
            });
        });

        if self.page != Page::Calibra && self.cfg.calibration.test.is_some() {
            self.cfg.calibration.test = None;
            self.mark_dirty();
        }
        self.maybe_save();
        ctx.request_repaint_after(Duration::from_millis(if self.dirty_since.is_some() { 100 } else { 500 }));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // calibration must never outlive the window; flush a pending edit
        for l in self.cfg.lighting.iter_mut() {
            l.test_led = None;
        }
        self.cfg.calibration.test = None;
        self.dirty_since = Some(Instant::now() - SAVE_DELAY);
        self.maybe_save();
        status::clear_gui_flag();
    }
}
