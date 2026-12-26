#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use anyhow::{anyhow, bail, Context, Result};
use tabula::config::{parse_hex_color, Config};
use tabula::device::hid::{open_smart_device, HidApiTransport};
use tabula::device::nzxt_sdv2::{self, scale_color, Speed, SmartDevice2};
use tabula::elevate;
use tabula::runner::Runner;
use tabula::sensors::winmutex::NamedMutex;
use tabula::sensors::SensorHub;
use tabula::status::{self, FanLive, StatusFile};
use tabula::{cam_import, info, log, warn};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HELP: &str = "\
tabula - lightweight fan curve + RGB controller for NZXT Smart Device V2

USAGE:
  tabula [run] [--config FILE] [-v] [--no-elevate]
                                        run in the background with a tray icon (fan curves + lighting);
                                        double-clicking the exe does exactly this, and double-clicking
                                        it again opens the settings window
                                        settings.json and tabula.log live next to the exe (portable)
  tabula gui [--config FILE]           open the settings window (curves, sensors, colours)
  tabula sensors                       list available temperature sensors and values
  tabula ramscan                       read-only survey of the RAM SMBus (Administrator prompt)
  tabula update [--check|--no-restart]              download and install the newest release from GitHub
                                        (only tabula.exe is replaced; settings are kept)
  tabula status                        detect the Smart Device, show firmware, accessories, fan RPM
  tabula fan <1|2|3|all> <duty%>       set a fixed fan duty once
  tabula color <1|2|all> <mode> [RRGGBB ...] [--brightness 0-1] [--speed S]
  tabula modes                         list lighting modes
  tabula import-cam <dir> [-o FILE]    build a config from NZXT CAM's JSON files
                                        (dir = %APPDATA%\\NZXT CAM\\DataStorage\\latest\\user)
  tabula init-config [FILE]            write default settings
  tabula autostart <on|off|status>   optional: start at logon (elevated) via Task Scheduler;
                                        run once from an Administrator prompt, no files installed

Close NZXT CAM (and disable its autostart) before using tabula: two programs must not
drive the same controller. Reading the CPU temperature needs the PawnIO driver and an
elevated (Administrator) process.
";

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| PathBuf::from("."))
}

fn default_config_path() -> PathBuf {
    exe_dir().join("settings.json")
}

type Dev = SmartDevice2<HidApiTransport>;

/// Accessories reported by the controller at the last connection (shared with the settings window).
static ACCESSORIES: Mutex<Vec<(u8, String)>> = Mutex::new(Vec::new());

fn connect() -> Result<Dev> {
    let (t, pid) = open_smart_device()?;
    let mut dev = SmartDevice2::new(t);
    let info = dev.initialize()?;
    info!(
        "Smart Device {:04x}:{:04x} connected, firmware {}",
        nzxt_sdv2::VID,
        pid,
        info.firmware.as_deref().unwrap_or("?")
    );
    for (ch, name) in &info.accessories {
        info!("  LED channel {ch}: {name}");
    }
    if let Ok(mut a) = ACCESSORIES.lock() {
        *a = info.accessories.clone();
    }
    Ok(dev)
}

const INSTANCE_MUTEX: &str = "Local\\TabulaSingleInstance";

fn mtime(p: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Launch the settings window as its own process (keeps the resident process tiny).
fn spawn_gui(path: &Path) {
    if status::gui_open() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    if let Err(e) = std::process::Command::new(exe).arg("gui").arg("--config").arg(path).spawn() {
        warn!("cannot open the settings window: {e}");
    }
}

fn parse_config_arg(args: &[String]) -> Result<PathBuf> {
    let mut path = default_config_path();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--config" | "-c" => path = PathBuf::from(it.next().ok_or_else(|| anyhow!("--config needs a path"))?),
            other => bail!("unknown option '{other}'"),
        }
    }
    Ok(path)
}

fn cmd_gui(args: &[String]) -> Result<()> {
    let path = parse_config_arg(args)?;
    log::init(Some(&exe_dir().join("tabula.log")));
    tabula::gui::run(path)
}

fn cmd_run(args: &[String]) -> Result<()> {
    let mut path = default_config_path();
    let mut verbose = false;
    let mut no_elevate = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--config" | "-c" => path = PathBuf::from(it.next().ok_or_else(|| anyhow!("--config needs a path"))?),
            "-v" | "--verbose" => verbose = true,
            "--no-elevate" => no_elevate = true,
            other => bail!("unknown option '{other}'"),
        }
    }
    log::init(Some(&exe_dir().join("tabula.log")));

    // Already running (even elevated, which a normal process cannot open): show the settings instead.
    if NamedMutex::open_unique(INSTANCE_MUTEX).is_none() {
        info!("Tabula is already running: opening the settings window");
        spawn_gui(&path);
        return Ok(());
    }

    // The CPU temperature needs administrator rights: ask for them (UAC) instead of failing.
    if !no_elevate && !elevate::is_elevated() {
        let exe = std::env::current_exe()?;
        let mut fwd: Vec<String> = vec!["run".into()];
        fwd.extend(args.iter().cloned());
        if elevate::relaunch_elevated(&exe.to_string_lossy(), &elevate::quote_args(&fwd)) {
            info!("not elevated: restarted with administrator rights, this window can be closed");
            return Ok(());
        }
        warn!("administrator rights declined: the CPU temperature will not be readable (use --no-elevate to skip this prompt)");
    }
    // Held for the whole run (the check above released its handle at once).
    let _instance = NamedMutex::open_unique(INSTANCE_MUTEX);

    let (cfg, created) = Config::load_or_create(&path)?;
    if created {
        info!("first run: wrote default settings to {}", path.display());
    }
    info!("Tabula {} started, settings {}", env!("CARGO_PKG_VERSION"), path.display());

    let channels: Vec<u8> = cfg.fans.iter().filter(|f| f.kind == tabula::config::FanKind::Nzxt).map(|f| f.channel).collect();
    let failsafe = cfg.failsafe_duty.round() as u8;

    // If the process panics (release builds abort) leave the fans at a safe speed.
    {
        let channels = channels.clone();
        std::panic::set_hook(Box::new(move |p| {
            warn!("panic: {p}");
            tabula::sensors::superio::emergency_restore();
            if let Ok(mut d) = connect() {
                for ch in &channels {
                    let _ = d.set_duty(*ch, failsafe);
                }
            }
        }));
    }

    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = stop.clone();
        ctrlc::set_handler(move || stop.store(true, Ordering::SeqCst)).context("cannot install Ctrl+C handler")?;
    }
    let tooltip = Arc::new(Mutex::new(String::from("Tabula")));

    #[cfg(windows)]
    {
        let (s2, t2, p2) = (stop.clone(), tooltip.clone(), path.clone());
        let worker = std::thread::spawn(move || {
            if let Err(e) = engine_loop(&p2, cfg, &s2, &t2, verbose) {
                log::write("ERROR", &format!("{e:#}"));
            }
            s2.store(true, Ordering::SeqCst); // if the loop ended, take the tray down with it
        });
        let p3 = path.clone();
        tabula::tray::run(stop.clone(), tooltip, move || spawn_gui(&p3));
        stop.store(true, Ordering::SeqCst);
        let _ = worker.join();
        Ok(())
    }
    #[cfg(not(windows))]
    {
        info!("running: stop with Ctrl+C");
        engine_loop(&path, cfg, &stop, &tooltip, verbose)
    }
}

fn tooltip_text(readings: &std::collections::HashMap<String, f32>, outcomes: &[tabula::engine::FanOutcome], connected: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(t) = readings.get("cpu.tctl") {
        parts.push(format!("CPU {t:.0}°C"));
    }
    if let Some(t) = readings.get("gpu.0.temp") {
        parts.push(format!("GPU {t:.0}°C"));
    }
    let fans: Vec<String> = outcomes.iter().map(|o| format!("{} {}%", o.name, o.duty)).collect();
    parts.push(fans.join(" "));
    if !connected {
        parts.push("controller non trovato".into());
    }
    let mut text = format!("Tabula - {}", parts.join(" | "));
    while text.encode_utf16().count() > 120 {
        text.pop();
    }
    text
}

type Rgb = (u8, u8, u8);
/// How often the Windows accent colour is read (a registry read, very cheap).
const ACCENT_POLL: Duration = Duration::from_millis(300);
/// Pause between the steps of a colour fade.
const FADE_STEP: Duration = Duration::from_millis(40);

fn engine_loop(path: &Path, cfg: Config, stop: &AtomicBool, tooltip: &Mutex<String>, verbose: bool) -> Result<()> {
    let failsafe = cfg.failsafe_duty.round() as u8;
    let mut hub = SensorHub::detect(cfg.pawnio_module.as_deref(), cfg.mobo_fans);
    if hub.is_empty() {
        warn!("no sensor provider available: fans will run at the failsafe duty ({failsafe}%)");
    }
    let mut poll = Duration::from_millis(cfg.poll_ms);
    // `base` is what the settings file says; `effective` adds the Windows accent colour when
    // the lights are set to follow it.
    let mut base = cfg.clone();
    let mut accent: Option<(u8, u8, u8)> = if base.follow_windows.enabled { tabula::accent::windows_accent() } else { None };
    // `accent` is what Windows says; `shown` is what the lights use (they differ during a fade).
    let mut shown = accent;
    let mut fade: Option<(Rgb, Rgb, Instant)> = None;
    let mut accent_next = Instant::now() + ACCENT_POLL;
    let mut fade_next = Instant::now();
    // Connections kept open while the colour fades, so the lights change without flashing.
    let mut live_board: Option<tabula::board_led::Live> = None;
    let mut live_ram: Option<tabula::ram_led::Live> = None;
    let effective = |b: &Config, a: Option<(u8, u8, u8)>| -> Config { a.map_or_else(|| b.clone(), |rgb| b.with_accent(rgb)).calibrated(tabula::status::gui_open()) };
    let cfg = effective(&base, shown);
    let mut runner = Runner::new(cfg.clone(), Box::new(connect));
    if cfg.mobo_fans {
        if let Some(s) = hub.sio() {
            runner.set_mobo_sink(Some(Box::new(s)));
        }
    }
    let mut cfg_mtime = mtime(path);
    let mut board_cfg = cfg.board_led.clone();
    let mut board_applied: Option<tabula::config::BoardLedCfg> = None;
    let mut board_next = Instant::now();
    let mut board_last_err = String::new();
    let mut ram_cfg = cfg.ram_led.clone();
    let mut ram_applied: Option<tabula::config::RamLedCfg> = None;
    let mut ram_next = Instant::now();
    let mut ram_last_err = String::new();
    // The Aura/ENE controllers can be reset by other software (Armoury Crate services) or
    // not be ready right after logon: send the settings again a little later, once per start.
    let mut settle: Vec<Instant> = Vec::new();
    let mut settle_armed = false;

    let mut readings = hub.read_all();
    let mut last_read = Instant::now();
    let start = Instant::now();
    let mut last_summary = Instant::now() - Duration::from_secs(3600);
    let mut last_duty: Vec<(u8, u8)> = Vec::new();

    let mut last_wall = std::time::SystemTime::now();
    while !stop.load(Ordering::SeqCst) {
        // Back from standby (the wall clock jumped; `Instant` may not count the sleep) or asked by
        // hand: the devices may have lost their state, so send everything again, a few times
        // because USB and SMBus devices are not always ready right after waking up.
        let wall = std::time::SystemTime::now();
        let gap = wall.duration_since(last_wall).unwrap_or_default();
        last_wall = wall;
        let resumed = gap > Duration::from_secs(8).max(poll * 5);
        if resumed || tabula::status::take_resync_request() {
            info!("{}: sending the lights again", if resumed { format!("resume from standby detected ({}s gap)", gap.as_secs()) } else { "resync requested".to_string() });
            runner.resync();
            live_board = None;
            live_ram = None;
            board_applied = None;
            ram_applied = None;
            board_next = Instant::now();
            ram_next = Instant::now();
            let now = Instant::now();
            settle = [4, 12, 30].iter().map(|s| now + Duration::from_secs(*s)).collect();
            settle_armed = true;
        }
        if tabula::status::take_stop_request() {
            info!("stop requested (update): quitting");
            stop.store(true, Ordering::SeqCst);
            break;
        }
        // Settings edited (by the window or by hand): apply them live.
        let m = mtime(path);
        if m != cfg_mtime {
            cfg_mtime = m;
            match Config::load(path) {
                Ok(loaded) => {
                    base = loaded;
                    accent = if base.follow_windows.enabled { tabula::accent::windows_accent() } else { None };
                    shown = accent;
                    fade = None;
                    tabula::log::set_quiet(false);
                    let c = effective(&base, shown);
                    poll = Duration::from_millis(c.poll_ms);
                    board_cfg = c.board_led.clone();
                    ram_cfg = c.ram_led.clone();
                    if c.mobo_fans {
                        hub.enable_mobo();
                        if let Some(s) = hub.sio() {
                            runner.set_mobo_sink(Some(Box::new(s)));
                        }
                    } else {
                        runner.set_mobo_sink(None);
                    }
                    runner.reload(c);
                }
                Err(e) => warn!("settings not reloaded, keeping the previous ones: {e:#}"),
            }
        }

        let mut live_step = false;
        if base.follow_windows.enabled {
            let mut dirty = false;
            if Instant::now() >= accent_next {
                accent_next = Instant::now() + ACCENT_POLL;
                let now = tabula::accent::windows_accent();
                if now.is_some() && now != accent {
                    if let Some((r, g, b)) = now {
                        info!("Windows accent colour is now #{r:02X}{g:02X}{b:02X}: updating the lights");
                    }
                    accent = now;
                    match (base.follow_windows.smooth, shown, now) {
                        (true, Some(from), Some(to)) => fade = Some((from, to, Instant::now())),
                        _ => {
                            shown = accent;
                            fade = None;
                            dirty = true;
                        }
                    }
                }
            }
            if let Some((from, to, t0)) = fade {
                let t = (t0.elapsed().as_secs_f32() / base.follow_windows.fade_s.max(0.2)).min(1.0);
                shown = Some(if base.follow_windows.fade_hue { tabula::accent::blend(from, to, t) } else { tabula::accent::mix(from, to, t) });
                fade_next = Instant::now() + FADE_STEP;
                if t >= 1.0 {
                    fade = None;
                    shown = Some(to);
                }
                dirty = true;
                live_step = true;
            }
            if dirty {
                tabula::log::set_quiet(fade.is_some());
                let c = effective(&base, shown);
                board_cfg = c.board_led.clone();
                ram_cfg = c.ram_led.clone();
                runner.reload(c);
            }
        }

        if settle.first().is_some_and(|t| Instant::now() >= *t) {
            settle.remove(0);
            board_applied = None;
            ram_applied = None;
        }
        if live_step && board_cfg.enabled && board_cfg.mode == "static" && board_applied.as_ref() != Some(&board_cfg) {
            let sent = match live_board.as_mut() {
                Some(l) => l.send(&board_cfg),
                None => tabula::board_led::Live::open().and_then(|mut l| {
                    let r = l.send(&board_cfg);
                    live_board = Some(l);
                    r
                }),
            };
            match sent {
                Ok(()) => board_applied = Some(board_cfg.clone()),
                Err(e) => {
                    warn!("motherboard LEDs (fade): {e:#}");
                    live_board = None;
                }
            }
        }
        if board_cfg.enabled && board_applied.as_ref() != Some(&board_cfg) && Instant::now() >= board_next && fade.is_none() {
            live_board = None;
            match tabula::board_led::apply(&board_cfg) {
                Ok(()) => {
                    board_applied = Some(board_cfg.clone());
                    board_last_err.clear();
                    if !settle_armed {
                        settle_armed = true;
                        settle = vec![Instant::now() + Duration::from_secs(6), Instant::now() + Duration::from_secs(25)];
                    }
                }
                Err(e) => {
                    let m = format!("{e:#}");
                    if m != board_last_err {
                        warn!("motherboard LEDs: {m}");
                        board_last_err = m;
                    }
                    board_next = Instant::now() + Duration::from_secs(15);
                }
            }
        }

        if live_step && ram_cfg.enabled && tabula::ram_led::effect_id(&ram_cfg.mode).is_none() && ram_applied.as_ref() != Some(&ram_cfg) {
            let sent = match live_ram.as_mut() {
                Some(l) => l.send(&ram_cfg),
                None => tabula::ram_led::Live::open().and_then(|mut l| {
                    let r = l.send(&ram_cfg);
                    live_ram = Some(l);
                    r
                }),
            };
            match sent {
                Ok(()) => ram_applied = Some(ram_cfg.clone()),
                Err(e) => {
                    warn!("RAM LEDs (fade): {e:#}");
                    live_ram = None;
                }
            }
        }
        if ram_cfg.enabled && ram_applied.as_ref() != Some(&ram_cfg) && Instant::now() >= ram_next && fade.is_none() {
            live_ram = None;
            match tabula::ram_led::apply(&ram_cfg) {
                Ok(()) => {
                    ram_applied = Some(ram_cfg.clone());
                    ram_last_err.clear();
                    if !settle_armed {
                        settle_armed = true;
                        settle = vec![Instant::now() + Duration::from_secs(6), Instant::now() + Duration::from_secs(25)];
                    }
                }
                Err(e) => {
                    let m = format!("{e:#}");
                    if m != ram_last_err {
                        warn!("RAM LEDs: {m}");
                        ram_last_err = m;
                    }
                    ram_next = Instant::now() + Duration::from_secs(15);
                }
            }
        }

        // while fading only the lights need frequent updates: keep sensor reads at the normal rate
        if fade.is_none() || last_read.elapsed() >= poll {
            readings = hub.read_all();
            last_read = Instant::now();
        }
        let report = runner.step(start.elapsed().as_secs_f64(), &readings);

        if let Ok(mut t) = tooltip.lock() {
            *t = tooltip_text(&readings, &report.outcomes, report.connected);
        }
        if status::gui_open() {
            status::write_status(&StatusFile {
                connected: report.connected,
                accessories: ACCESSORIES.lock().map(|a| a.clone()).unwrap_or_default(),
                sensors: readings
                    .iter()
                    .map(|(k, v)| (k.clone(), *v))
                    .chain(report.nzxt_rpm.iter().enumerate().map(|(i, r)| (format!("fan.nzxt.{}.rpm", i + 1), *r as f32)))
                    .collect(),
                fans: report
                    .outcomes
                    .iter()
                    .map(|o| FanLive {
                        kind: o.kind,
                        channel: o.channel,
                        name: o.name.clone(),
                        temp: o.smoothed_temp,
                        target: o.target_duty,
                        duty: o.duty,
                        failsafe: o.failsafe,
                    })
                    .collect(),
            });
        }

        let current: Vec<(u8, u8)> = report.outcomes.iter().map(|o| (o.channel, o.duty)).collect();
        let now = Instant::now();
        if verbose || (now.duration_since(last_summary) >= Duration::from_secs(60) && current != last_duty) {
            last_summary = now;
            let line: Vec<String> = report
                .outcomes
                .iter()
                .map(|o| {
                    format!(
                        "{} raw={} smooth={} target={:.0}% duty={}%{}",
                        o.name,
                        o.raw_temp.map_or("-".into(), |t| format!("{t:.1}")),
                        o.smoothed_temp.map_or("-".into(), |t| format!("{t:.1}")),
                        o.target_duty,
                        o.duty,
                        if o.failsafe { " FAILSAFE" } else { "" }
                    )
                })
                .collect();
            info!("{}", line.join(" | "));
        }
        last_duty = current;

        // sleep in small slices so a stop request is handled promptly
        // (also wake up for the accent colour: a fade needs a step every FADE_STEP, and a new
        // colour should show up within ACCENT_POLL, not after the whole poll interval)
        let deadline = Instant::now() + poll;
        while Instant::now() < deadline && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(50));
            if base.follow_windows.enabled && (Instant::now() >= accent_next || (fade.is_some() && Instant::now() >= fade_next)) {
                break;
            }
        }
    }

    info!("stopping (fans keep their last speed; motherboard headers go back to the BIOS)");
    runner.shutdown();
    Ok(())
}

fn cmd_sensors() -> Result<()> {
    let cfg = default_config_path().is_file().then(|| Config::load(&default_config_path()).ok()).flatten();
    let mut hub = SensorHub::detect(cfg.as_ref().and_then(|c| c.pawnio_module.as_deref()), true);
    if hub.is_empty() {
        bail!("no sensors available");
    }
    let r = hub.read_all();
    let mut v: Vec<_> = r.into_iter().collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    for (id, t) in v {
        println!("{id:<16} {t:6.1} C");
    }
    Ok(())
}

/// Read-only survey of the SMBus (RAM SPD and RGB controllers). Needs Administrator rights
/// (it asks for them) and writes the result to `ramscan.txt` next to the exe.
fn cmd_ramscan() -> Result<()> {
    if !elevate::is_elevated() {
        let exe = std::env::current_exe()?;
        if elevate::relaunch_elevated(&exe.to_string_lossy(), "ramscan") {
            return Ok(());
        }
        bail!("Administrator rights are needed to read the SMBus");
    }
    let report = match tabula::sensors::smbus::survey() {
        Ok(lines) => {
            let mut t = lines.join("\n");
            if lines.len() <= 1 {
                t.push_str("\nno device answered");
            }
            t
        }
        Err(e) => format!("ramscan failed: {e:#}"),
    };
    let path = exe_dir().join("ramscan.txt");
    let _ = std::fs::write(&path, &report);
    println!("{report}");
    tabula::console::message_box("Tabula - ramscan", &format!("{report}\n\n(saved to {})", path.display()));
    Ok(())
}

fn cmd_update(args: &[String]) -> Result<()> {
    let rel = tabula::update::latest()?;
    println!("installed: {}   latest: {}", tabula::update::CURRENT, rel.tag);
    if !tabula::update::is_newer(rel.version, tabula::update::CURRENT) {
        println!("already up to date");
        return Ok(());
    }
    if args.iter().any(|a| a == "--check") {
        println!("a newer version is available (run `tabula update` to install it)");
        return Ok(());
    }
    println!("downloading {} ...", rel.url);
    let exe = tabula::update::install(&rel)?;
    if args.iter().any(|a| a == "--no-restart") {
        println!("updated: restart Tabula to use the new version");
    } else {
        println!("updated: restarting");
        tabula::update::restart(&exe)?;
    }
    Ok(())
}

fn cmd_status() -> Result<()> {
    let mut dev = connect()?;
    match dev.read_status(2000)? {
        Some(s) => {
            for (i, f) in s.fans.iter().enumerate() {
                let mode = ["not connected", "DC", "PWM"].get(f.mode as usize).copied().unwrap_or("?");
                println!("Fan {}: {:>5} rpm, duty {:>3}%, {}", i + 1, f.rpm, f.duty, mode);
            }
            println!("Noise level: {} dB", s.noise_db);
        }
        None => println!("(no status report received)"),
    }
    Ok(())
}

fn parse_fan_channels(s: &str) -> Result<Vec<u8>> {
    if s == "all" {
        return Ok(vec![1, 2, 3]);
    }
    let n: u8 = s.parse().map_err(|_| anyhow!("fan channel must be 1, 2, 3 or all"))?;
    if !(1..=3).contains(&n) {
        bail!("fan channel must be 1, 2, 3 or all");
    }
    Ok(vec![n])
}

fn cmd_fan(args: &[String]) -> Result<()> {
    if args.len() != 2 {
        bail!("usage: tabula fan <1|2|3|all> <duty%>");
    }
    let chans = parse_fan_channels(&args[0])?;
    let duty: u8 = args[1].trim_end_matches('%').parse().map_err(|_| anyhow!("duty must be 0..100"))?;
    if duty > 100 {
        bail!("duty must be 0..100");
    }
    let mut dev = connect()?;
    for c in chans {
        dev.set_duty(c, duty)?;
        println!("fan {c} -> {duty}%");
    }
    Ok(())
}

fn cmd_color(args: &[String]) -> Result<()> {
    if args.len() < 2 {
        bail!("usage: tabula color <1|2|all> <mode> [RRGGBB ...] [--brightness 0-1] [--speed S]");
    }
    let chans: Vec<u8> = match args[0].as_str() {
        "all" => vec![1, 2],
        s => vec![s.parse().map_err(|_| anyhow!("LED channel must be 1, 2 or all"))?],
    };
    let mode = args[1].clone();
    let (mut brightness, mut speed) = (1.0f32, Speed::Normal);
    let mut colors = Vec::new();
    let mut it = args[2..].iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--brightness" => brightness = it.next().ok_or_else(|| anyhow!("--brightness needs a value"))?.parse()?,
            "--speed" => speed = Speed::parse(it.next().ok_or_else(|| anyhow!("--speed needs a value"))?)?,
            c => colors.push(scale_color(parse_hex_color(c)?, 1.0)),
        }
    }
    let colors: Vec<_> = colors.into_iter().map(|c| scale_color(c, brightness)).collect();
    let mut dev = connect()?;
    for c in chans {
        dev.set_color(c, &mode, &colors, speed)?;
        println!("LED channel {c}: {mode}");
    }
    Ok(())
}

fn cmd_autostart(args: &[String]) -> Result<()> {
    match args.first().map(|s| s.as_str()) {
        Some("on") => println!("{}", tabula::autostart::set_enabled(true)?),
        Some("off") => println!("{}", tabula::autostart::set_enabled(false)?),
        Some("status") => println!("{}", if tabula::autostart::is_enabled() { "on" } else { "off" }),
        _ => bail!("usage: tabula autostart <on|off|status>"),
    }
    Ok(())
}

fn cmd_import(args: &[String]) -> Result<()> {
    let mut dir = None;
    let mut out = default_config_path();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" | "--output" => out = PathBuf::from(it.next().ok_or_else(|| anyhow!("-o needs a path"))?),
            d => dir = Some(PathBuf::from(d)),
        }
    }
    let dir = dir.ok_or_else(|| anyhow!("usage: tabula import-cam <dir> [-o FILE]"))?;
    let (cfg, warnings) = cam_import::import_dir(&dir)?;
    for w in warnings {
        println!("warning: {w}");
    }
    cfg.save(&out)?;
    println!("wrote {} ({} fans, {} LED channels)", out.display(), cfg.fans.len(), cfg.lighting.len());
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The release exe has no console: borrow the terminal's one for command-line commands.
    let windowed = matches!(args.first().map(|s| s.as_str()), None | Some("run") | Some("gui") | Some("--after-update") | Some("--migrated"));
    if !windowed {
        tabula::console::attach_parent_console();
    }
    let mut args = args;
    if args.first().map(|s| s.as_str()) == Some("--migrated") && args.len() >= 2 {
        let old = PathBuf::from(args.remove(1));
        args.remove(0);
        tabula::update::finish_migration(&old);
    } else if args.first().map(|s| s.as_str()) != Some("--migrated") && tabula::update::migrate_from_camlite() {
        return;
    }
    if args.first().map(|s| s.as_str()) == Some("--after-update") {
        args.remove(0);
        tabula::update::finish_update();
    }
    tabula::update::cleanup();
    let res = match args.first().map(|s| s.as_str()) {
        None => cmd_run(&[]),
        Some("run") => cmd_run(&args[1..]),
        Some("gui") => cmd_gui(&args[1..]),
        Some("sensors") => cmd_sensors(),
        Some("ramscan") => cmd_ramscan(),
        Some("status") => cmd_status(),
        Some("fan") => cmd_fan(&args[1..]),
        Some("color") => cmd_color(&args[1..]),
        Some("modes") => {
            for m in nzxt_sdv2::MODES {
                println!("{:<22} colors: {}..{}", m.name, m.min_colors, m.max_colors);
            }
            Ok(())
        }
        Some("autostart") => cmd_autostart(&args[1..]),
        Some("update") => cmd_update(&args[1..]),
        Some("import-cam") => cmd_import(&args[1..]),
        Some("init-config") => {
            let p = args.get(1).map(Path::new).map(|p| p.to_path_buf()).unwrap_or_else(default_config_path);
            Config::default().save(&p).map(|_| println!("wrote {}", p.display()))
        }
        Some("-h") | Some("--help") | Some("help") => {
            print!("{HELP}");
            Ok(())
        }
        Some(other) => Err(anyhow!("unknown command '{other}'\n\n{HELP}")),
    };
    if let Err(e) = res {
        let text = format!("{e:#}");
        log::write("ERROR", &text);
        if windowed {
            // no console to read: show the problem in a dialog
            tabula::console::message_box("Tabula", &text);
        }
        std::process::exit(1);
    }
}
