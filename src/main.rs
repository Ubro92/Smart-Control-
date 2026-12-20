use anyhow::{anyhow, bail, Context, Result};
use camlite::config::{parse_hex_color, Config};
use camlite::device::hid::{open_smart_device, HidApiTransport};
use camlite::device::nzxt_sdv2::{self, scale_color, Speed, SmartDevice2};
use camlite::elevate;
use camlite::runner::Runner;
use camlite::sensors::SensorHub;
use camlite::{cam_import, info, log, warn};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const HELP: &str = "\
camlite - lightweight fan curve + RGB controller for NZXT Smart Device V2

USAGE:
  camlite [run] [--config FILE] [-v] [--no-elevate]
                                        run the fan-curve loop (applies lighting at start);
                                        double-clicking the exe does exactly this
                                        settings.json and camlite.log live next to the exe (portable)
  camlite sensors                       list available temperature sensors and values
  camlite status                        detect the Smart Device, show firmware, accessories, fan RPM
  camlite fan <1|2|3|all> <duty%>       set a fixed fan duty once
  camlite color <1|2|all> <mode> [RRGGBB ...] [--brightness 0-1] [--speed S]
  camlite modes                         list lighting modes
  camlite import-cam <dir> [-o FILE]    build a config from NZXT CAM's JSON files
                                        (dir = %APPDATA%\\NZXT CAM\\DataStorage\\latest\\user)
  camlite init-config [FILE]            write default settings
  camlite autostart <on|off>            optional: start at logon (elevated) via Task Scheduler;
                                        run once from an Administrator prompt, no files installed

Close NZXT CAM (and disable its autostart) before using camlite: two programs must not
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
    Ok(dev)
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
    log::init(Some(&exe_dir().join("camlite.log")));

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
    let (cfg, created) = Config::load_or_create(&path)?;
    if created {
        info!("first run: wrote default settings to {}", path.display());
    }
    info!("CamLite {} started, settings {}", env!("CARGO_PKG_VERSION"), path.display());
    info!("running: stop with Ctrl+C (fans go to the failsafe duty); closing the window with X leaves them at the last duty");

    let channels: Vec<u8> = cfg.fans.iter().map(|f| f.channel).collect();
    let failsafe = cfg.failsafe_duty.round() as u8;

    // If the process panics (release builds abort) leave the fans at a safe speed.
    {
        let channels = channels.clone();
        std::panic::set_hook(Box::new(move |p| {
            warn!("panic: {p}");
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

    let mut hub = SensorHub::detect(cfg.pawnio_module.as_deref());
    if hub.is_empty() {
        warn!("no sensor provider available: fans will run at the failsafe duty ({failsafe}%)");
    }
    let poll = Duration::from_millis(cfg.poll_ms);
    let mut runner = Runner::new(cfg, Box::new(connect));

    let start = Instant::now();
    let mut last_summary = Instant::now() - Duration::from_secs(3600);
    let mut last_duty: Vec<(u8, u8)> = Vec::new();

    while !stop.load(Ordering::SeqCst) {
        let readings = hub.read_all();
        let report = runner.step(start.elapsed().as_secs_f64(), &readings);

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

        // sleep in small slices so Ctrl+C is handled promptly
        let deadline = Instant::now() + poll;
        while Instant::now() < deadline && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    info!("stopping: setting fans to {failsafe}%");
    runner.shutdown();
    Ok(())
}

fn cmd_sensors() -> Result<()> {
    let cfg = default_config_path().is_file().then(|| Config::load(&default_config_path()).ok()).flatten();
    let mut hub = SensorHub::detect(cfg.as_ref().and_then(|c| c.pawnio_module.as_deref()));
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
        bail!("usage: camlite fan <1|2|3|all> <duty%>");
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
        bail!("usage: camlite color <1|2|all> <mode> [RRGGBB ...] [--brightness 0-1] [--speed S]");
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
    let exe = std::env::current_exe()?;
    let out = match args.first().map(|s| s.as_str()) {
        Some("on") => std::process::Command::new("schtasks")
            .args(["/Create", "/TN", "CamLite", "/SC", "ONLOGON", "/RL", "HIGHEST", "/F", "/TR"])
            .arg(format!("\"{}\" run", exe.display()))
            .output(),
        Some("off") => std::process::Command::new("schtasks").args(["/Delete", "/TN", "CamLite", "/F"]).output(),
        _ => bail!("usage: camlite autostart <on|off>"),
    }
    .context("cannot run schtasks (Windows only)")?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if !out.status.success() {
        bail!("schtasks failed (run from an Administrator prompt): {}", text.trim());
    }
    println!("{}", text.trim());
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
    let dir = dir.ok_or_else(|| anyhow!("usage: camlite import-cam <dir> [-o FILE]"))?;
    let (cfg, warnings) = cam_import::import_dir(&dir)?;
    for w in warnings {
        println!("warning: {w}");
    }
    cfg.save(&out)?;
    println!("wrote {} ({} fans, {} LED channels)", out.display(), cfg.fans.len(), cfg.lighting.len());
    Ok(())
}

/// Keep the console open so the message can be read when launched by double-click.
fn pause_for_enter() {
    eprintln!("\nPremi Invio per chiudere...");
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Double-click (no arguments) starts the controller, like CAM would.
    let launched_plain = args.is_empty();
    let res = match args.first().map(|s| s.as_str()) {
        None => cmd_run(&[]),
        Some("run") => cmd_run(&args[1..]),
        Some("sensors") => cmd_sensors(),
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
        log::write("ERROR", &format!("{e:#}"));
        if launched_plain {
            pause_for_enter();
        }
        std::process::exit(1);
    }
}
