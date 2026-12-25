//! Applies the motherboard LED settings through the Aura USB controller.

use crate::config::{parse_hex_color, BoardLedCfg};
use crate::device::aura_usb::{AuraUsb, MAINBOARD_CHANNEL};
use crate::device::hid::open_aura;
use crate::device::HidTransport;
use crate::{info, warn};
use anyhow::Result;

pub const MODES: [&str; 5] = ["static", "breathing", "cycle", "rainbow", "wave"];

fn hsv(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i as u8 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    ((r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8)
}

fn scale(c: (u8, u8, u8), k: f32) -> (u8, u8, u8) {
    let f = |v: u8| (v as f32 * k.clamp(0.0, 1.0)).round() as u8;
    (f(c.0), f(c.1), f(c.2))
}

/// Colour of LED `i` of `n` at time `t` seconds for an animated mode, before brightness.
pub fn animated(mode: &str, base: (u8, u8, u8), speed: f32, t: f32, i: usize, n: usize) -> (u8, u8, u8) {
    let sp = speed.clamp(0.1, 5.0);
    let pos = i as f32 / n.max(1) as f32;
    match mode {
        "breathing" => scale(base, 0.5 + 0.5 * (std::f32::consts::TAU * t * sp * 0.25).sin()),
        "cycle" => hsv(t * sp * 0.1, 1.0, 1.0),
        "rainbow" => hsv(pos + t * sp * 0.1, 1.0, 1.0),
        "wave" => scale(base, 0.5 + 0.5 * (std::f32::consts::TAU * (pos - t * sp * 0.25)).sin()),
        _ => base,
    }
}

type ChannelColors = Vec<(u8, Vec<(u8, u8, u8)>)>;

/// Colours per channel for a configuration: (channel, LED colours).
pub fn plan(cfg: &BoardLedCfg, mainboard_leds: usize) -> Result<ChannelColors> {
    plan_at(cfg, mainboard_leds, 0.0)
}

/// Same as `plan` for an animation frame at time `t` (seconds).
pub fn plan_at(cfg: &BoardLedCfg, mainboard_leds: usize, t: f32) -> Result<ChannelColors> {
    let rgb = parse_hex_color(&cfg.rgb_color)?;
    let argb = parse_hex_color(&cfg.argb_color)?;
    let k = if cfg.off { 0.0 } else { cfg.brightness };
    let strip = |base: (u8, u8, u8), n: usize| -> Vec<(u8, u8, u8)> {
        (0..n).map(|i| scale(animated(&cfg.mode, base, cfg.speed, t, i, n), k)).collect()
    };
    let m = mainboard_leds.max(1);
    let mut v = vec![(MAINBOARD_CHANNEL, strip(rgb, m))];
    for h in 0..cfg.argb_headers.clamp(1, 3) {
        v.push((h, strip(argb, cfg.argb_leds.clamp(1, 120) as usize)));
    }
    Ok(v)
}

/// Animated modes are streamed by a background thread (about 15 frames per second).
mod animator {
    use super::*;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    static CFG: Mutex<Option<BoardLedCfg>> = Mutex::new(None);
    static STARTED: OnceLock<()> = OnceLock::new();

    pub fn set(cfg: Option<BoardLedCfg>) {
        *CFG.lock().unwrap() = cfg;
        STARTED.get_or_init(|| {
            std::thread::spawn(run);
        });
    }

    fn run() {
        let t0 = Instant::now();
        let mut dev: Option<AuraUsb<crate::device::hid::HidApiTransport>> = None;
        let mut warned = false;
        loop {
            std::thread::sleep(Duration::from_millis(66));
            let Some(cfg) = CFG.lock().unwrap().clone() else {
                dev = None;
                continue;
            };
            if dev.is_none() {
                match open_aura() {
                    Ok(h) => {
                        let mut d = AuraUsb::new(h);
                        let ok = [MAINBOARD_CHANNEL, 0, 1, 2].iter().all(|c| d.enter_direct(*c).is_ok());
                        if ok {
                            dev = Some(d);
                            warned = false;
                        }
                    }
                    Err(e) => {
                        if !warned {
                            warn!("motherboard LED animation: {e:#}");
                            warned = true;
                        }
                        std::thread::sleep(Duration::from_secs(5));
                    }
                }
            }
            if let Some(d) = dev.as_mut() {
                let frames = plan_at(&cfg, 3, t0.elapsed().as_secs_f32());
                let r = frames.and_then(|f| f.iter().try_for_each(|(ch, c)| d.send_frame(*ch, c)));
                if r.is_err() {
                    dev = None;
                }
            }
        }
    }
}

pub fn apply_with<T: HidTransport>(dev: &mut AuraUsb<T>, cfg: &BoardLedCfg, mainboard_leds: usize) -> Result<()> {
    for (ch, colors) in plan(cfg, mainboard_leds)? {
        dev.set_direct(ch, &colors)?;
    }
    Ok(())
}

/// A connection kept open for fast colour changes (the Windows-colour fade): the channels enter
/// direct mode once and then only colour frames are sent, so nothing flashes between steps.
pub struct Live {
    dev: AuraUsb<crate::device::hid::HidApiTransport>,
}

impl Live {
    pub fn open() -> Result<Self> {
        animator::set(None);
        let mut dev = AuraUsb::new(open_aura()?);
        for c in [MAINBOARD_CHANNEL, 0, 1, 2] {
            dev.enter_direct(c)?;
        }
        Ok(Live { dev })
    }

    pub fn send(&mut self, cfg: &BoardLedCfg) -> Result<()> {
        for (ch, colors) in plan(cfg, 3)? {
            self.dev.send_frame(ch, &colors)?;
        }
        Ok(())
    }
}

/// Open the controller, log what it reports and apply `cfg`.
pub fn apply(cfg: &BoardLedCfg) -> Result<()> {
    if cfg.mode != "static" && !cfg.off {
        animator::set(Some(cfg.clone()));
        info!("motherboard LEDs: animated mode '{}' (speed {:.1})", cfg.mode, cfg.speed);
        return Ok(());
    }
    animator::set(None);
    std::thread::sleep(std::time::Duration::from_millis(150));
    let mut dev = AuraUsb::new(open_aura()?);
    match dev.identify() {
        Ok((name, table)) => {
            let hex: Vec<String> = table.iter().take(64).map(|b| format!("{b:02X}")).collect();
            info!("Aura controller: {name}; config table: {}", hex.join(" "));
        }
        Err(e) => warn!("Aura controller did not answer the identify request: {e:#}"),
    }
    apply_with(&mut dev, cfg, 3)?;
    info!(
        "motherboard LEDs: {} (rgb {}, argb {} x{} on {} header(s), {:.0}%)",
        if cfg.off { "off" } else { "on" },
        cfg.rgb_color,
        cfg.argb_color,
        cfg.argb_leds,
        cfg.argb_headers,
        cfg.brightness * 100.0
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_scales_and_offs() {
        let mut c = BoardLedCfg { brightness: 0.5, ..Default::default() };
        let p = plan(&c, 3).unwrap();
        assert_eq!(p[0].0, MAINBOARD_CHANNEL);
        assert_eq!(p[0].1[0], (128, 40, 0));
        assert_eq!(p[1].0, 0);
        assert_eq!(p[1].1.len(), 30);
        c.mode = "rainbow".into();
        let r = plan_at(&c, 3, 0.0).unwrap();
        assert_ne!(r[1].1[0], r[1].1[10], "rainbow varies along the strip");
        c.mode = "static".into();
        c.off = true;
        assert!(plan(&c, 3).unwrap().iter().all(|(_, v)| v.iter().all(|x| *x == (0, 0, 0))));
    }
}
