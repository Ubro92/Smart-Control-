//! RAM LEDs: ENE RGB controllers (e.g. "AUDA0-E6K5-0101" on TEAMGROUP T-Force Delta RGB DDR5)
//! reached over the AMD SMBus. Register map confirmed in Armoury Crate's ENE HAL (direct colour
//! block at 0x8100, direct-mode flag 0x8020, apply 0x80A0) and OpenRGB. Only LED registers are
//! written - never the SPD hubs (0x50-0x57).

use crate::config::{parse_hex_color, RamLedCfg};
use crate::sensors::smbus::Smbus;
use crate::{info, warn};
use anyhow::{bail, Result};

const REG_NAME: u16 = 0x1000;
const REG_LED_COUNT: u16 = 0x1C03;
const REG_DIRECT: u16 = 0x8020;
const REG_COLORS_DIRECT_V2: u16 = 0x8100;
const REG_APPLY: u16 = 0x80A0;
/// Controllers whose register layout has been verified.
const KNOWN: [&str; 1] = ["AUDA0-E6K5-0101"];

pub const MODES: [&str; 5] = ["static", "breathing", "flashing", "spectrum", "rainbow"];
const REG_MODE: u16 = 0x8021;
const REG_SPEED: u16 = 0x8022;
const REG_COLORS_EFFECT_V2: u16 = 0x8160;

/// ENE hardware effect id for a mode name (None = static/direct).
pub fn effect_id(mode: &str) -> Option<u8> {
    match mode {
        "breathing" => Some(2),
        "flashing" => Some(3),
        "spectrum" => Some(4),
        "rainbow" => Some(5),
        _ => None,
    }
}

/// ENE colour order is R, B, G.
pub fn color_bytes(cfg: &RamLedCfg, module: usize, leds: usize) -> Result<Vec<u8>> {
    let hex = cfg.module_colors.get(module).filter(|c| !c.is_empty()).unwrap_or(&cfg.color);
    let (r, g, b) = if cfg.off { (0, 0, 0) } else { parse_hex_color(hex)? };
    let k = cfg.brightness.clamp(0.0, 1.0);
    let f = |v: u8| (v as f32 * k).round() as u8;
    let mut v = Vec::with_capacity(leds * 3);
    for i in 0..leds {
        let own = cfg.module_leds.get(module).and_then(|m| m.get(i)).filter(|c| !c.is_empty());
        let (r, g, b) = match (own, cfg.off) {
            (Some(h), false) if effect_id(&cfg.mode).is_none() => parse_hex_color(h)?,
            _ => (r, g, b),
        };
        v.extend_from_slice(&[f(r), f(b), f(g)]);
    }
    Ok(v)
}

pub fn apply(cfg: &RamLedCfg) -> Result<()> {
    let mut s = Smbus::open()?;
    let n = s.locked(|s| -> Result<usize> {
        let original = s.select_port(-1).unwrap_or(0);
        let mut done = 0;
        let mut module = 0usize;
        for port in 0..=1i64 {
            if s.select_port(port).is_err() {
                continue;
            }
            for addr in 0x70u8..=0x77 {
                if s.read_byte(addr, 0x00).is_none() {
                    continue;
                }
                let name: String = (0u16..15).filter_map(|i| s.ene_read(addr, REG_NAME + i)).map(|b| b as char).collect();
                if !KNOWN.contains(&name.as_str()) {
                    if name.starts_with("AUDA") {
                        warn!("RAM LEDs: unverified ENE controller '{name}' at 0x{addr:02X}: skipped");
                    }
                    continue;
                }
                let leds = s.ene_read(addr, REG_LED_COUNT).filter(|n| (1..=20).contains(n)).unwrap_or(8) as usize;
                let bytes = color_bytes(cfg, module, leds)?;
                module += 1;
                let ok = match effect_id(&cfg.mode).filter(|_| !cfg.off) {
                    None => s.ene_write(addr, REG_DIRECT, 1) && s.ene_write_block(addr, REG_COLORS_DIRECT_V2, &bytes) && s.ene_write(addr, REG_APPLY, 1),
                    Some(id) => {
                        s.ene_write(addr, REG_DIRECT, 0)
                            && s.ene_write_block(addr, REG_COLORS_EFFECT_V2, &bytes)
                            && s.ene_write(addr, REG_MODE, id)
                            && s.ene_write(addr, REG_SPEED, cfg.speed.min(4))
                            && s.ene_write(addr, REG_APPLY, 1)
                    }
                };
                if !ok {
                    bail!("write to the RAM LED controller at 0x{addr:02X} failed");
                }
                info!("RAM LEDs: {name} at port {port} addr 0x{addr:02X}: {leds} LEDs set");
                done += 1;
            }
        }
        let _ = s.select_port(original);
        Ok(done)
    })??;
    if n == 0 {
        bail!("no supported RAM LED controller found");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ene_colour_order_is_rbg() {
        let c = RamLedCfg { color: "FF5000".into(), brightness: 1.0, ..Default::default() };
        assert_eq!(color_bytes(&c, 0, 2).unwrap(), vec![0xFF, 0x00, 0x50, 0xFF, 0x00, 0x50]);
        let off = RamLedCfg { off: true, ..c };
        assert!(color_bytes(&off, 0, 8).unwrap().iter().all(|b| *b == 0));
        let two = RamLedCfg { module_colors: vec![String::new(), "0000FF".into()], ..Default::default() };
        assert_eq!(&color_bytes(&two, 0, 1).unwrap(), &[0xFF, 0x00, 0x50]);
        assert_eq!(&color_bytes(&two, 1, 1).unwrap(), &[0x00, 0xFF, 0x00]);
        let per = RamLedCfg { module_leds: vec![vec![String::new(), "00FF00".into()]], ..Default::default() };
        assert_eq!(&color_bytes(&per, 0, 2).unwrap(), &[0xFF, 0x00, 0x50, 0x00, 0x00, 0xFF]);
        assert_eq!(effect_id("rainbow"), Some(5));
        assert_eq!(effect_id("static"), None);
    }
}
